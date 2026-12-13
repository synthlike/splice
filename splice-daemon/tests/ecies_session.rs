use alloy_primitives::{B256, FixedBytes, U256};
use alloy_rlp::{Decodable, Encodable};
use bytes::Bytes;
use futures::{SinkExt, StreamExt};
use reth_ecies::stream::ECIESStream;
use splice_core::{
    eth::{
        BlockHashOrNumber, ETH_BLOCK_HEADERS_MSG_ID, ETH_GET_BLOCK_BODIES_MSG_ID,
        ETH_GET_BLOCK_HEADERS_MSG_ID, ETH_STATUS_MSG_ID, EthStatus, ForkId, GetBlockBodies,
        GetBlockHeaders, GetBlockHeadersRequest, decode_request_id,
    },
    ipc::{CompressionMode, IpcRequest, IpcResponse, MessageTarget, PeerEvent},
    p2p::{
        Capability, DISCONNECT_MSG_ID, Disconnect, DisconnectReason, EMPTY_RLP_LIST, HELLO_MSG_ID,
        Hello, PING_MSG_ID, PONG_MSG_ID,
    },
    peer_id::PeerId,
};
use splice_daemon::manager::{Manager, ManagerCommand};
use std::time::Duration;
use tokio::{
    net::TcpListener,
    sync::{mpsc, oneshot},
    time,
};

fn encode_frame(msg_id: u8, payload: &[u8], compress: bool) -> Bytes {
    let mut out = Vec::new();
    msg_id.encode(&mut out);
    if compress {
        let compressed = snap::raw::Encoder::new().compress_vec(payload).unwrap();
        out.extend_from_slice(&compressed);
    } else {
        out.extend_from_slice(payload);
    }
    Bytes::from(out)
}

fn decode_frame(frame: &[u8], decompress: bool) -> (u8, Vec<u8>) {
    let mut slice = frame;
    let msg_id = u8::decode(&mut slice).expect("valid msg_id");
    let payload = if decompress {
        snap::raw::Decoder::new()
            .decompress_vec(slice)
            .expect("valid snappy payload")
    } else {
        slice.to_vec()
    };
    (msg_id, payload)
}

async fn send_ipc(tx: &mpsc::Sender<ManagerCommand>, req: IpcRequest) -> IpcResponse {
    let (resp_tx, resp_rx) = oneshot::channel();
    tx.send(ManagerCommand::HandleIpc { req, resp_tx })
        .await
        .expect("manager channel open");
    resp_rx.await.expect("manager replied")
}

#[tokio::test]
async fn test_full_rlpx_session_lifecycle() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let (server_sk, server_pk) = secp256k1::generate_keypair(&mut secp256k1::rand::rng());
    let server_uncompressed = server_pk.serialize_uncompressed();
    let mut server_id_bytes = [0u8; 64];
    server_id_bytes.copy_from_slice(&server_uncompressed[1..65]);
    let server_peer_id = PeerId(server_id_bytes);
    let enode_url = format!("enode://{}@{}", hex::encode(server_id_bytes), addr);

    let expected_status = EthStatus {
        protocol_version: 68,
        network_id: 1,
        total_difficulty: U256::from(12345u64),
        blockhash: B256::repeat_byte(0x11),
        genesis: B256::repeat_byte(0x22),
        fork_id: ForkId {
            hash: FixedBytes([0xfc, 0x64, 0xec, 0x04]),
            next: 0,
        },
    };
    let expected_status_clone = expected_status.clone();

    let expected_bodies = GetBlockBodies {
        request_id: 7,
        hashes: vec![B256::repeat_byte(0xaa)],
    };
    let expected_bodies_clone = expected_bodies.clone();

    // Spawn mock Ethereum peer
    let server_task = tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        let mut ecies = ECIESStream::incoming(tcp, server_sk).await.unwrap();

        // 1. Receive client's uncompressed Hello
        let frame = ecies.next().await.unwrap().unwrap();
        let (msg_id, payload) = decode_frame(&frame, false);
        assert_eq!(msg_id, HELLO_MSG_ID);
        let client_hello = Hello::decode(&mut payload.as_slice()).unwrap();
        assert_eq!(client_hello.protocol_version, 5);
        assert_eq!(client_hello.node_id.len(), 64);
        assert_ne!(client_hello.node_id.as_ref(), &[0u8; 64]);

        // 2. Reply with mock Hello (eth/68 + snap/1)
        let server_hello = Hello {
            protocol_version: 5,
            client_id: "mock-geth/1.0".to_string(),
            capabilities: vec![Capability::new("eth", 68), Capability::new("snap", 1)],
            listen_port: addr.port(),
            node_id: Bytes::copy_from_slice(&server_id_bytes),
        };
        let mut buf = Vec::new();
        server_hello.encode(&mut buf);
        ecies
            .send(encode_frame(HELLO_MSG_ID, &buf, false))
            .await
            .unwrap();

        // 3. Send Ping (Snappy-compressed) and expect automatic Pong
        ecies
            .send(encode_frame(PING_MSG_ID, &EMPTY_RLP_LIST, true))
            .await
            .unwrap();
        let pong_frame = ecies.next().await.unwrap().unwrap();
        let (pong_id, pong_payload) = decode_frame(&pong_frame, true);
        assert_eq!(pong_id, PONG_MSG_ID);
        assert_eq!(pong_payload, EMPTY_RLP_LIST);

        // 4. Send eth Status (0x10) and expect automatic mirror
        let mut status_buf = Vec::new();
        expected_status_clone.encode(&mut status_buf);
        ecies
            .send(encode_frame(0x10 + ETH_STATUS_MSG_ID, &status_buf, true))
            .await
            .unwrap();
        let mirrored_frame = ecies.next().await.unwrap().unwrap();
        let (mirrored_id, mirrored_payload) = decode_frame(&mirrored_frame, true);
        assert_eq!(mirrored_id, 0x10 + ETH_STATUS_MSG_ID);
        assert_eq!(
            EthStatus::decode(&mut mirrored_payload.as_slice()).unwrap(),
            expected_status_clone
        );

        // 4b. Send eth GetBlockHeaders and expect automatic empty BlockHeaders reply
        let mut hdr_req_buf = Vec::new();
        GetBlockHeaders {
            request_id: 99,
            request: GetBlockHeadersRequest {
                origin: BlockHashOrNumber::Number(0),
                amount: 1,
                skip: 0,
                reverse: false,
            },
        }
        .encode(&mut hdr_req_buf);
        ecies
            .send(encode_frame(
                0x10 + ETH_GET_BLOCK_HEADERS_MSG_ID,
                &hdr_req_buf,
                true,
            ))
            .await
            .unwrap();
        let reply_frame = ecies.next().await.unwrap().unwrap();
        let (reply_id, reply_payload) = decode_frame(&reply_frame, true);
        assert_eq!(reply_id, 0x10 + ETH_BLOCK_HEADERS_MSG_ID);
        assert_eq!(decode_request_id(&reply_payload).unwrap(), 99);
        assert_eq!(reply_payload, vec![0xc2, 0x63, 0xc0]);

        // 5. Receive structured eth GetBlockBodies (resolved to 0x15, Snappy-compressed)
        let bodies_frame = ecies.next().await.unwrap().unwrap();
        let (bodies_id, bodies_payload) = decode_frame(&bodies_frame, true);
        assert_eq!(bodies_id, 0x10 + ETH_GET_BLOCK_BODIES_MSG_ID);
        assert_eq!(
            GetBlockBodies::decode(&mut bodies_payload.as_slice()).unwrap(),
            expected_bodies_clone
        );

        // 6. Receive uncompressed raw frame (CompressionMode::None)
        let raw_frame = ecies.next().await.unwrap().unwrap();
        let (raw_id, raw_payload) = decode_frame(&raw_frame, false);
        assert_eq!(raw_id, 0x15);
        assert_eq!(raw_payload, vec![0xde, 0xad, 0xbe, 0xef]);

        // 7. Send Disconnect(UselessPeer)
        let mut disc_buf = Vec::new();
        Disconnect(DisconnectReason::UselessPeer).encode(&mut disc_buf);
        ecies
            .send(encode_frame(DISCONNECT_MSG_ID, &disc_buf, true))
            .await
            .unwrap();
    });

    // Start Manager
    let (manager, manager_tx) = Manager::new(32);
    tokio::spawn(manager.run());

    // Subscribe to Watch events
    let (watch_tx, watch_rx) = oneshot::channel();
    manager_tx
        .send(ManagerCommand::SubscribeWatch { resp_tx: watch_tx })
        .await
        .unwrap();
    let mut events = watch_rx.await.unwrap();

    // Connect
    let resp = send_ipc(
        &manager_tx,
        IpcRequest::Connect {
            target: enode_url,
            capabilities: None,
            auto_eth_status: true,
            auto_reply: true,
        },
    )
    .await;
    assert!(matches!(resp, IpcResponse::Ok), "connect failed: {resp:?}");

    // Check Status while connected
    let status = send_ipc(&manager_tx, IpcRequest::Status).await;
    match status {
        IpcResponse::Status {
            connected,
            peer,
            remote_client_id,
            negotiated,
        } => {
            assert!(connected);
            assert_eq!(peer, Some(server_peer_id));
            assert_eq!(remote_client_id.as_deref(), Some("mock-geth/1.0"));
            assert_eq!(negotiated.len(), 1);
            assert_eq!(negotiated[0].capability, Capability::new("eth", 68));
            assert_eq!(negotiated[0].offset, 0x10);
        }
        other => panic!("unexpected status response: {other:?}"),
    }

    // Wait until PeerSession has received and auto-replied to GetBlockHeaders (deterministic ordering)
    let mut saw_connected = false;
    let mut saw_mirrored_status = false;
    let mut saw_auto_reply = false;
    while let Ok(Ok(ev)) = time::timeout(Duration::from_secs(3), events.recv()).await {
        match ev {
            PeerEvent::Connected { peer, .. } if peer == server_peer_id => {
                saw_connected = true;
            }
            PeerEvent::Message {
                direction: splice_core::ipc::Direction::Out,
                protocol: Some(ref proto),
                relative_id: Some(ETH_STATUS_MSG_ID),
                ..
            } if proto == "eth" => {
                saw_mirrored_status = true;
            }
            PeerEvent::Message {
                direction: splice_core::ipc::Direction::Out,
                protocol: Some(ref proto),
                relative_id: Some(ETH_BLOCK_HEADERS_MSG_ID),
                ..
            } if proto == "eth" => {
                saw_auto_reply = true;
                break;
            }
            _ => {}
        }
    }
    assert!(saw_connected, "expected Connected event");
    assert!(saw_mirrored_status, "expected auto-mirrored eth Status");
    assert!(saw_auto_reply, "expected auto-reply BlockHeaders");

    // Send structured eth GetBlockBodies
    let mut bodies_payload = Vec::new();
    expected_bodies.encode(&mut bodies_payload);
    let send_resp = send_ipc(
        &manager_tx,
        IpcRequest::Send {
            target: MessageTarget::Subprotocol {
                name: "eth".to_string(),
                relative_id: ETH_GET_BLOCK_BODIES_MSG_ID,
            },
            payload: bodies_payload,
            compression: CompressionMode::Auto,
        },
    )
    .await;
    assert!(matches!(send_resp, IpcResponse::Ok));

    // Send uncompressed raw payload
    let raw_resp = send_ipc(
        &manager_tx,
        IpcRequest::Send {
            target: MessageTarget::Absolute(0x15),
            payload: vec![0xde, 0xad, 0xbe, 0xef],
            compression: CompressionMode::None,
        },
    )
    .await;
    assert!(matches!(raw_resp, IpcResponse::Ok));

    // Wait for mock server to finish
    time::timeout(Duration::from_secs(5), server_task)
        .await
        .expect("server task timed out")
        .expect("server task panicked");

    // Verify Watch stream received Disconnected(UselessPeer)
    let mut saw_useless_peer_disconnect = false;
    while let Ok(Ok(ev)) = time::timeout(Duration::from_millis(500), events.recv()).await {
        if let PeerEvent::Disconnected { reason, .. } = ev
            && reason == Some(DisconnectReason::UselessPeer.as_u8())
        {
            saw_useless_peer_disconnect = true;
            break;
        }
    }
    assert!(
        saw_useless_peer_disconnect,
        "expected Disconnected(UselessPeer) event"
    );

    // Manager should clear active_session once PeerSession exits
    let mut disconnected_in_manager = false;
    for _ in 0..20 {
        if let IpcResponse::Status {
            connected: false, ..
        } = send_ipc(&manager_tx, IpcRequest::Status).await
        {
            disconnected_in_manager = true;
            break;
        }
        time::sleep(Duration::from_millis(25)).await;
    }
    assert!(
        disconnected_in_manager,
        "Manager did not clear closed session"
    );
}

#[tokio::test]
async fn test_handshake_disconnect_returns_error() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let (server_sk, server_pk) = secp256k1::generate_keypair(&mut secp256k1::rand::rng());
    let server_uncompressed = server_pk.serialize_uncompressed();
    let enode_url = format!(
        "enode://{}@{}",
        hex::encode(&server_uncompressed[1..65]),
        addr
    );

    let server_task = tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        let mut ecies = ECIESStream::incoming(tcp, server_sk).await.unwrap();
        let _ = ecies.next().await; // read Hello

        let mut disc_buf = Vec::new();
        Disconnect(DisconnectReason::TooManyPeers).encode(&mut disc_buf);
        ecies
            .send(encode_frame(DISCONNECT_MSG_ID, &disc_buf, false))
            .await
            .unwrap();
    });

    let (manager, manager_tx) = Manager::new(16);
    tokio::spawn(manager.run());

    let resp = send_ipc(
        &manager_tx,
        IpcRequest::Connect {
            target: enode_url,
            capabilities: None,
            auto_eth_status: true,
            auto_reply: true,
        },
    )
    .await;

    server_task.await.unwrap();

    match resp {
        IpcResponse::Error(msg) => {
            assert!(
                msg.contains("too-many-peers"),
                "expected too-many-peers error, got: {msg}"
            );
        }
        other => panic!("expected Error response, got: {other:?}"),
    }
}
