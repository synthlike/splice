use alloy_primitives::B512;
use alloy_rlp::{Decodable, Encodable};
use anyhow::{Context, Result, anyhow};
use bytes::Bytes;
use futures::{SinkExt, StreamExt};
use reth_ecies::stream::ECIESStream;
use splice_core::{
    enode::Enode,
    eth::{ETH_STATUS_MSG_ID, auto_reply_for_eth_request, eth_msg_name},
    ipc::{CompressionMode, Direction, MessageTarget, PeerEvent},
    p2p::{
        Capability, DISCONNECT_MSG_ID, Disconnect, DisconnectReason, EMPTY_RLP_LIST, HELLO_MSG_ID,
        Hello, NegotiatedCapability, PING_MSG_ID, PONG_MSG_ID, negotiate_capabilities,
        resolve_incoming_msg_id, resolve_outgoing_msg_id,
    },
    peer_id::PeerId,
};
use std::time::Duration;
use tokio::{
    net::TcpStream,
    sync::{broadcast, mpsc, oneshot},
    time,
};
use tracing::{debug, info, warn};

const PING_INTERVAL: Duration = Duration::from_secs(15);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug)]
pub enum SessionCommand {
    Send {
        target: MessageTarget,
        payload: Vec<u8>,
        compression: CompressionMode,
        resp_tx: oneshot::Sender<Result<(), String>>,
    },
    Disconnect {
        reason: Option<u8>,
        resp_tx: oneshot::Sender<Result<(), String>>,
    },
}

#[derive(Debug, Clone)]
pub struct SessionInfo {
    pub peer: PeerId,
    pub remote_client_id: String,
    pub negotiated: Vec<NegotiatedCapability>,
}

pub struct PeerSession {
    ecies: ECIESStream<TcpStream>,
    info: SessionInfo,
    use_snappy: bool,
    auto_eth_status: bool,
    auto_reply: bool,
    eth_status_sent: bool,
    cmd_rx: mpsc::Receiver<SessionCommand>,
    events_tx: broadcast::Sender<PeerEvent>,
    on_close: oneshot::Sender<PeerId>,
}

impl PeerSession {
    pub async fn connect(
        enode: Enode,
        capabilities: Vec<Capability>,
        auto_eth_status: bool,
        auto_reply: bool,
        cmd_rx: mpsc::Receiver<SessionCommand>,
        events_tx: broadcast::Sender<PeerEvent>,
        on_close: oneshot::Sender<PeerId>,
    ) -> Result<(Self, SessionInfo)> {
        info!(address = %enode.address, peer = %enode.id, "Connecting TCP + ECIES");

        let stream = time::timeout(HANDSHAKE_TIMEOUT, TcpStream::connect(enode.address))
            .await
            .context("TCP connect timed out")??;

        let (secret_key, public_key) = secp256k1::generate_keypair(&mut secp256k1::rand::rng());
        let uncompressed = public_key.serialize_uncompressed();
        let local_node_id = Bytes::copy_from_slice(&uncompressed[1..65]);

        let remote_id = B512::from(enode.id.0);
        let mut ecies = time::timeout(
            HANDSHAKE_TIMEOUT,
            ECIESStream::connect(stream, secret_key, remote_id),
        )
        .await
        .context("ECIES handshake timed out")??;

        // Send P2P Hello (uncompressed per RLPx v5 spec)
        let local_hello = Hello {
            capabilities: capabilities.clone(),
            node_id: local_node_id,
            ..Default::default()
        };
        let mut hello_payload = Vec::new();
        local_hello.encode(&mut hello_payload);
        let hello_frame = encode_wire_frame(HELLO_MSG_ID, &hello_payload, false)?;
        ecies
            .send(Bytes::from(hello_frame))
            .await
            .context("failed to send P2P Hello")?;
        debug!(caps = ?local_hello.capabilities, "Sent P2P Hello");

        // Receive peer's Hello (or Disconnect)
        let first_frame = time::timeout(HANDSHAKE_TIMEOUT, ecies.next())
            .await
            .context("waiting for remote Hello timed out")?
            .ok_or_else(|| anyhow!("peer closed connection before Hello"))?
            .context("failed reading remote Hello frame")?;

        let mut slice = first_frame.as_ref();
        let msg_id = u8::decode(&mut slice).context("invalid msg_id in first frame")?;

        if msg_id == DISCONNECT_MSG_ID {
            let reason = Disconnect::decode(&mut slice)
                .map(|d| d.0.to_string())
                .unwrap_or_else(|_| format!("0x{}", hex::encode(slice)));
            return Err(anyhow!("peer disconnected during handshake: {reason}"));
        }
        if msg_id != HELLO_MSG_ID {
            return Err(anyhow!(
                "expected Hello (0x00) as first message, got 0x{msg_id:02x}"
            ));
        }

        let remote_hello = Hello::decode(&mut slice).context("failed to decode remote Hello")?;
        let use_snappy = remote_hello.protocol_version >= 5;
        let negotiated = negotiate_capabilities(&capabilities, &remote_hello.capabilities);

        info!(
            remote_client = %remote_hello.client_id,
            p2p_version = remote_hello.protocol_version,
            snappy = use_snappy,
            negotiated = ?negotiated,
            "P2P handshake completed"
        );

        let info = SessionInfo {
            peer: enode.id,
            remote_client_id: remote_hello.client_id.clone(),
            negotiated: negotiated.clone(),
        };

        let _ = events_tx.send(PeerEvent::Connected {
            peer: enode.id,
            remote_client_id: remote_hello.client_id,
            negotiated,
        });

        let session = Self {
            ecies,
            info: info.clone(),
            use_snappy,
            auto_eth_status,
            auto_reply,
            eth_status_sent: false,
            cmd_rx,
            events_tx,
            on_close,
        };

        Ok((session, info))
    }

    pub async fn run(mut self) {
        let mut ping_interval = time::interval(PING_INTERVAL);
        ping_interval.tick().await; // consume immediate first tick

        loop {
            tokio::select! {
                incoming = self.ecies.next() => {
                    match incoming {
                        Some(Ok(frame)) => {
                            if !self.handle_incoming_frame(&frame).await {
                                break;
                            }
                        }
                        Some(Err(e)) => {
                            warn!(error = %e, "ECIES read error");
                            let _ = self.events_tx.send(PeerEvent::Disconnected {
                                reason: None,
                                detail: format!("stream error: {e}"),
                            });
                            break;
                        }
                        None => {
                            info!("Peer closed TCP stream");
                            let _ = self.events_tx.send(PeerEvent::Disconnected {
                                reason: None,
                                detail: "remote closed connection".to_string(),
                            });
                            break;
                        }
                    }
                }
                cmd = self.cmd_rx.recv() => {
                    match cmd {
                        Some(SessionCommand::Send { target, payload, compression, resp_tx }) => {
                            let res = self.handle_send(target, payload, compression).await;
                            let _ = resp_tx.send(res);
                        }
                        Some(SessionCommand::Disconnect { reason, resp_tx }) => {
                            let reason_code = reason.unwrap_or(DisconnectReason::DisconnectRequested.as_u8());
                            let mut payload = Vec::new();
                            Disconnect(DisconnectReason::from_u8(reason_code)).encode(&mut payload);
                            let res = self.send_frame(DISCONNECT_MSG_ID, &payload, CompressionMode::Auto).await;
                            let _ = self.events_tx.send(PeerEvent::Disconnected {
                                reason: Some(reason_code),
                                detail: format!("local disconnect: {}", DisconnectReason::from_u8(reason_code)),
                            });
                            let _ = resp_tx.send(res);
                            break;
                        }
                        None => break,
                    }
                }
                _ = ping_interval.tick() => {
                    if let Err(e) = self.send_frame(PING_MSG_ID, &EMPTY_RLP_LIST, CompressionMode::Auto).await {
                        warn!(error = %e, "Failed to send keepalive Ping");
                        let _ = self.events_tx.send(PeerEvent::Disconnected {
                            reason: None,
                            detail: format!("ping write failed: {e}"),
                        });
                        break;
                    }
                    debug!("Sent keepalive Ping");
                }
            }
        }

        let _ = self.on_close.send(self.info.peer);
    }

    async fn handle_incoming_frame(&mut self, frame: &[u8]) -> bool {
        let mut slice = frame;
        let msg_id = match u8::decode(&mut slice) {
            Ok(id) => id,
            Err(e) => {
                warn!(error = %e, raw = %hex::encode(frame), "Failed to decode incoming msg_id");
                return true;
            }
        };

        let payload = if self.use_snappy && msg_id != HELLO_MSG_ID {
            match snap::raw::Decoder::new().decompress_vec(slice) {
                Ok(decompressed) => decompressed,
                Err(e) => {
                    warn!(msg_id, error = %e, "Snappy decompression failed; delivering raw bytes");
                    slice.to_vec()
                }
            }
        } else {
            slice.to_vec()
        };

        let resolved = resolve_incoming_msg_id(&self.info.negotiated, msg_id);
        let (protocol, relative_id) = match &resolved {
            Some((proto, rel)) => (Some(proto.clone()), Some(*rel)),
            None => (None, None),
        };

        debug!(
            msg_id = format!("0x{msg_id:02x}"),
            protocol = ?protocol,
            relative_id = ?relative_id,
            len = payload.len(),
            "Received P2P frame"
        );

        let _ = self.events_tx.send(PeerEvent::Message {
            direction: Direction::In,
            msg_id,
            protocol: protocol.clone(),
            relative_id,
            payload: payload.clone(),
        });

        // Handle base P2P messages
        match msg_id {
            PING_MSG_ID => {
                if let Err(e) = self
                    .send_frame(PONG_MSG_ID, &EMPTY_RLP_LIST, CompressionMode::Auto)
                    .await
                {
                    warn!(error = %e, "Failed to send Pong");
                    return false;
                }
                debug!("Replied with Pong");
            }
            DISCONNECT_MSG_ID => {
                let decoded = Disconnect::decode(&mut payload.as_slice()).ok();
                let (reason_code, detail) = match decoded {
                    Some(d) => (Some(d.0.as_u8()), format!("remote disconnect: {}", d.0)),
                    None => (
                        None,
                        format!("remote disconnect (raw: 0x{})", hex::encode(&payload)),
                    ),
                };
                info!(%detail, "Peer sent Disconnect");
                let _ = self.events_tx.send(PeerEvent::Disconnected {
                    reason: reason_code,
                    detail,
                });
                return false;
            }
            _ => {}
        }

        // Auto-mirror `eth` Status message so the peer keeps the session alive
        if self.auto_eth_status
            && !self.eth_status_sent
            && protocol.as_deref() == Some("eth")
            && relative_id == Some(ETH_STATUS_MSG_ID)
        {
            info!(
                msg_id = format!("0x{msg_id:02x}"),
                "Auto-mirroring eth Status"
            );
            if let Err(e) = self
                .send_frame(msg_id, &payload, CompressionMode::Auto)
                .await
            {
                warn!(error = %e, "Failed to mirror eth Status");
            } else {
                self.eth_status_sent = true;
            }
        }

        // Auto-reply with empty responses to incoming `eth` request messages
        if self.auto_reply
            && protocol.as_deref() == Some("eth")
            && let Some(rel_id) = relative_id
            && let Some((reply_rel_id, reply_payload)) =
                auto_reply_for_eth_request(rel_id, &payload)
            && let Some(reply_msg_id) =
                resolve_outgoing_msg_id(&self.info.negotiated, "eth", reply_rel_id)
        {
            info!(
                req = eth_msg_name(rel_id),
                reply = eth_msg_name(reply_rel_id),
                reply_msg_id = format!("0x{reply_msg_id:02x}"),
                "Auto-replying to eth request with empty response"
            );
            if let Err(e) = self
                .send_frame(reply_msg_id, &reply_payload, CompressionMode::Auto)
                .await
            {
                warn!(error = %e, "Failed to send auto-reply");
            }
        }

        true
    }

    async fn handle_send(
        &mut self,
        target: MessageTarget,
        payload: Vec<u8>,
        compression: CompressionMode,
    ) -> Result<(), String> {
        if compression == CompressionMode::RawFrame {
            self.ecies
                .send(Bytes::from(payload.clone()))
                .await
                .map_err(|e| format!("failed to send raw frame: {e}"))?;
            let msg_id = match target {
                MessageTarget::Absolute(id) => id,
                MessageTarget::Subprotocol { relative_id, .. } => relative_id,
            };
            let _ = self.events_tx.send(PeerEvent::Message {
                direction: Direction::Out,
                msg_id,
                protocol: Some("raw".to_string()),
                relative_id: None,
                payload,
            });
            return Ok(());
        }

        let msg_id = match target {
            MessageTarget::Absolute(id) => id,
            MessageTarget::Subprotocol { name, relative_id } => {
                resolve_outgoing_msg_id(&self.info.negotiated, &name, relative_id).ok_or_else(
                    || {
                        format!(
                            "subprotocol '{name}' was not negotiated with peer (negotiated: {:?})",
                            self.info
                                .negotiated
                                .iter()
                                .map(|n| n.capability.to_string())
                                .collect::<Vec<_>>()
                        )
                    },
                )?
            }
        };

        self.send_frame(msg_id, &payload, compression).await
    }

    async fn send_frame(
        &mut self,
        msg_id: u8,
        payload: &[u8],
        compression: CompressionMode,
    ) -> Result<(), String> {
        let compress = match compression {
            CompressionMode::Auto => self.use_snappy && msg_id != HELLO_MSG_ID,
            CompressionMode::None => false,
            CompressionMode::RawFrame => false,
        };

        let wire = encode_wire_frame(msg_id, payload, compress)
            .map_err(|e| format!("failed to encode frame: {e}"))?;

        self.ecies
            .send(Bytes::from(wire))
            .await
            .map_err(|e| format!("failed to send ECIES frame: {e}"))?;

        let resolved = resolve_incoming_msg_id(&self.info.negotiated, msg_id);
        let (protocol, relative_id) = match resolved {
            Some((proto, rel)) => (Some(proto), Some(rel)),
            None => (None, None),
        };

        if protocol.as_deref() == Some("eth") && relative_id == Some(ETH_STATUS_MSG_ID) {
            self.eth_status_sent = true;
        }

        let _ = self.events_tx.send(PeerEvent::Message {
            direction: Direction::Out,
            msg_id,
            protocol,
            relative_id,
            payload: payload.to_vec(),
        });

        Ok(())
    }
}

fn encode_wire_frame(msg_id: u8, payload: &[u8], compress: bool) -> Result<Vec<u8>> {
    let mut frame = Vec::new();
    msg_id.encode(&mut frame);

    if compress {
        let compressed = snap::raw::Encoder::new()
            .compress_vec(payload)
            .context("snappy compression failed")?;
        frame.extend_from_slice(&compressed);
    } else {
        frame.extend_from_slice(payload);
    }

    Ok(frame)
}
