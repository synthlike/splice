use alloy_primitives::{B256, Bytes, FixedBytes, U256};
use alloy_rlp::Encodable;
use anyhow::{Context, Result, anyhow, bail};
use clap::{Args, Parser, Subcommand};
use futures::{SinkExt, StreamExt};
use splice_core::{
    codec::LengthDelimitedCodec,
    eth::{
        BlockHashOrNumber, ETH_GET_BLOCK_BODIES_MSG_ID, ETH_GET_BLOCK_HEADERS_MSG_ID,
        ETH_GET_POOLED_TRANSACTIONS_MSG_ID, ETH_GET_RECEIPTS_MSG_ID,
        ETH_NEW_POOLED_TX_HASHES_MSG_ID, ETH_STATUS_MSG_ID, EthStatus, ForkId, GetBlockBodies,
        GetBlockHeaders, GetBlockHeadersRequest, GetPooledTransactions, GetReceipts,
        NewPooledTransactionHashes, eth_msg_name,
    },
    ipc::{
        CompressionMode, Direction, IPC_PATH, IpcRequest, IpcResponse, MessageTarget, PeerEvent,
    },
    p2p::{
        Capability, DISCONNECT_MSG_ID, Disconnect, DisconnectReason, EMPTY_RLP_LIST, HELLO_MSG_ID,
        Hello, PING_MSG_ID, PONG_MSG_ID, p2p_msg_name,
    },
    rlp_dsl::{encode_rlp_dsl, format_rlp},
};
use std::str::FromStr;
use tokio::net::UnixStream;
use tokio_util::codec::Framed;

#[derive(Parser)]
#[command(name = "splice")]
#[command(about = "Ethereum devp2p security testing client", long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Connect the daemon to a remote peer
    Connect {
        /// Target Enode URL (enode://<pubkey>@<ip>:<port>)
        target: String,
        /// Capabilities to advertise in Hello (e.g. eth/68,snap/1)
        #[arg(long = "cap", value_delimiter = ',')]
        capabilities: Option<Vec<String>>,
        /// Disable automatic mirroring of the peer's eth Status message
        #[arg(long)]
        no_eth_status: bool,
        /// Disable automatic empty replies to incoming eth request messages
        #[arg(long)]
        no_auto_reply: bool,
    },
    /// Check the status of the daemon
    Status,
    /// Disconnect from the active peer
    Disconnect {
        /// Optional devp2p disconnect reason (name or code, e.g. useless-peer or 0x03)
        reason: Option<String>,
    },
    /// Watch live incoming/outgoing P2P traffic from the daemon
    Watch {
        /// Print raw hex payloads instead of formatted RLP
        #[arg(long)]
        hex: bool,
    },
    /// Craft and send a raw message by hand (hex or RLP DSL)
    Raw(RawArgs),
    /// Build and send structured base p2p messages (0x00..0x0f)
    P2p {
        #[command(subcommand)]
        command: P2pCommands,
    },
    /// Build and send structured eth/68 subprotocol messages
    Eth {
        #[command(subcommand)]
        command: EthCommands,
    },
}

#[derive(Args)]
struct RawArgs {
    /// Message ID (decimal or 0x-prefixed hex; relative if --proto is set)
    #[arg(value_parser = parse_u8)]
    msg_id: u8,
    /// Pre-encoded hex payload (mutually exclusive with --rlp)
    payload_hex: Option<String>,
    /// Resolve msg_id relative to a negotiated subprotocol (e.g. eth, snap)
    #[arg(long)]
    proto: Option<String>,
    /// Encode payload from a JSON-like RLP DSL expression, e.g. '[2, ["0xabcd"]]'
    #[arg(long)]
    rlp: Option<String>,
    /// Send without Snappy compression
    #[arg(long)]
    no_snappy: bool,
    /// Send payload bytes directly as a raw ECIES frame (bypasses msg_id and Snappy)
    #[arg(long)]
    raw_frame: bool,
    /// Print the encoded message without sending it to the daemon
    #[arg(long)]
    dry_run: bool,
}

#[derive(Subcommand)]
enum P2pCommands {
    /// Send P2P Ping (0x02)
    Ping {
        #[arg(long)]
        dry_run: bool,
    },
    /// Send P2P Pong (0x03)
    Pong {
        #[arg(long)]
        dry_run: bool,
    },
    /// Send P2P Disconnect (0x01)
    Disconnect {
        /// Reason name or code (default: disconnect-requested)
        #[arg(long, default_value = "disconnect-requested")]
        reason: String,
        #[arg(long)]
        dry_run: bool,
    },
    /// Send a custom P2P Hello (0x00) frame
    Hello {
        #[arg(long, default_value_t = 5)]
        protocol_version: u64,
        #[arg(long, default_value = "splice/custom")]
        client_id: String,
        #[arg(long = "cap", value_delimiter = ',', default_value = "eth/68")]
        capabilities: Vec<String>,
        #[arg(long, default_value_t = 0)]
        listen_port: u16,
        /// 64-byte node ID hex (defaults to 64 zero bytes)
        #[arg(long)]
        node_id: Option<String>,
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Subcommand)]
enum EthCommands {
    /// Send eth/68 Status (eth:0x00)
    Status {
        #[arg(long, default_value_t = 68)]
        version: u64,
        #[arg(long, default_value_t = 1)]
        network_id: u64,
        #[arg(long, default_value = "0")]
        td: String,
        #[arg(long)]
        blockhash: B256,
        #[arg(long)]
        genesis: B256,
        /// 4-byte fork hash (e.g. 0xfc64ec04)
        #[arg(long)]
        fork_hash: FixedBytes<4>,
        #[arg(long, default_value_t = 0)]
        fork_next: u64,
        #[arg(long)]
        dry_run: bool,
    },
    /// Send eth GetBlockHeaders (eth:0x03)
    GetBlockHeaders {
        #[arg(long, default_value_t = 1)]
        request_id: u64,
        /// Block number (decimal) or 32-byte block hash (0x...)
        #[arg(long)]
        origin: String,
        #[arg(long, default_value_t = 1)]
        amount: u64,
        #[arg(long, default_value_t = 0)]
        skip: u64,
        #[arg(long)]
        reverse: bool,
        #[arg(long)]
        dry_run: bool,
    },
    /// Send eth GetBlockBodies (eth:0x05)
    GetBlockBodies {
        #[arg(long, default_value_t = 1)]
        request_id: u64,
        hashes: Vec<B256>,
        #[arg(long)]
        dry_run: bool,
    },
    /// Send eth/68 NewPooledTransactionHashes (eth:0x08)
    NewPooledTxHashes {
        /// Hex-encoded transaction type bytes (one byte per tx, e.g. 0x0202)
        #[arg(long)]
        types: String,
        /// Comma-separated transaction sizes in bytes
        #[arg(long, value_delimiter = ',')]
        sizes: Vec<u64>,
        hashes: Vec<B256>,
        #[arg(long)]
        dry_run: bool,
    },
    /// Send eth GetPooledTransactions (eth:0x09)
    GetPooledTxs {
        #[arg(long, default_value_t = 1)]
        request_id: u64,
        hashes: Vec<B256>,
        #[arg(long)]
        dry_run: bool,
    },
    /// Send eth GetReceipts (eth:0x0f)
    GetReceipts {
        #[arg(long, default_value_t = 1)]
        request_id: u64,
        hashes: Vec<B256>,
        #[arg(long)]
        dry_run: bool,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();

    match cli.command {
        Commands::Connect {
            target,
            capabilities,
            no_eth_status,
            no_auto_reply,
        } => {
            let caps = match capabilities {
                Some(list) => Some(parse_capabilities(&list)?),
                None => None,
            };
            send_ipc_command(IpcRequest::Connect {
                target,
                capabilities: caps,
                auto_eth_status: !no_eth_status,
                auto_reply: !no_auto_reply,
            })
            .await?;
        }
        Commands::Status => {
            send_ipc_command(IpcRequest::Status).await?;
        }
        Commands::Disconnect { reason } => {
            let reason_code = match reason {
                Some(r) => Some(
                    DisconnectReason::from_str(&r)
                        .map_err(|e| anyhow!(e))?
                        .as_u8(),
                ),
                None => None,
            };
            send_ipc_command(IpcRequest::Disconnect {
                reason: reason_code,
            })
            .await?;
        }
        Commands::Watch { hex } => {
            watch_events(hex).await?;
        }
        Commands::Raw(args) => {
            handle_raw(args).await?;
        }
        Commands::P2p { command } => {
            handle_p2p(command).await?;
        }
        Commands::Eth { command } => {
            handle_eth(command).await?;
        }
    }

    Ok(())
}

async fn handle_raw(args: RawArgs) -> Result<()> {
    if args.payload_hex.is_some() && args.rlp.is_some() {
        bail!("provide either positional hex payload or --rlp, not both");
    }

    let payload = if let Some(expr) = args.rlp {
        encode_rlp_dsl(&expr)?
    } else if let Some(hex_str) = args.payload_hex {
        decode_hex_bytes(&hex_str)?
    } else {
        Vec::new()
    };

    let target = match args.proto {
        Some(name) => MessageTarget::Subprotocol {
            name,
            relative_id: args.msg_id,
        },
        None => MessageTarget::Absolute(args.msg_id),
    };

    let compression = if args.raw_frame {
        CompressionMode::RawFrame
    } else if args.no_snappy {
        CompressionMode::None
    } else {
        CompressionMode::Auto
    };

    dispatch_send(target, payload, compression, args.dry_run).await
}

async fn handle_p2p(cmd: P2pCommands) -> Result<()> {
    match cmd {
        P2pCommands::Ping { dry_run } => {
            dispatch_send(
                MessageTarget::Absolute(PING_MSG_ID),
                EMPTY_RLP_LIST.to_vec(),
                CompressionMode::Auto,
                dry_run,
            )
            .await
        }
        P2pCommands::Pong { dry_run } => {
            dispatch_send(
                MessageTarget::Absolute(PONG_MSG_ID),
                EMPTY_RLP_LIST.to_vec(),
                CompressionMode::Auto,
                dry_run,
            )
            .await
        }
        P2pCommands::Disconnect { reason, dry_run } => {
            let reason = DisconnectReason::from_str(&reason).map_err(|e| anyhow!(e))?;
            let payload = rlp_encode(&Disconnect(reason));
            dispatch_send(
                MessageTarget::Absolute(DISCONNECT_MSG_ID),
                payload,
                CompressionMode::Auto,
                dry_run,
            )
            .await
        }
        P2pCommands::Hello {
            protocol_version,
            client_id,
            capabilities,
            listen_port,
            node_id,
            dry_run,
        } => {
            let caps = parse_capabilities(&capabilities)?;
            let node_id_bytes = match node_id {
                Some(h) => Bytes::from(decode_hex_bytes(&h)?),
                None => Bytes::from(vec![0u8; 64]),
            };
            let hello = Hello {
                protocol_version,
                client_id,
                capabilities: caps,
                listen_port,
                node_id: node_id_bytes.into(),
            };
            let payload = rlp_encode(&hello);
            dispatch_send(
                MessageTarget::Absolute(HELLO_MSG_ID),
                payload,
                CompressionMode::Auto,
                dry_run,
            )
            .await
        }
    }
}

async fn handle_eth(cmd: EthCommands) -> Result<()> {
    match cmd {
        EthCommands::Status {
            version,
            network_id,
            td,
            blockhash,
            genesis,
            fork_hash,
            fork_next,
            dry_run,
        } => {
            let total_difficulty = parse_u256(&td)?;
            let msg = EthStatus {
                protocol_version: version,
                network_id,
                total_difficulty,
                blockhash,
                genesis,
                fork_id: ForkId {
                    hash: fork_hash,
                    next: fork_next,
                },
            };
            dispatch_eth(ETH_STATUS_MSG_ID, rlp_encode(&msg), dry_run).await
        }
        EthCommands::GetBlockHeaders {
            request_id,
            origin,
            amount,
            skip,
            reverse,
            dry_run,
        } => {
            let origin = if origin.starts_with("0x") || origin.starts_with("0X") {
                BlockHashOrNumber::Hash(
                    B256::from_str(&origin).context("invalid 32-byte block hash")?,
                )
            } else {
                BlockHashOrNumber::Number(
                    origin.parse::<u64>().context("invalid block number")?,
                )
            };
            let msg = GetBlockHeaders {
                request_id,
                request: GetBlockHeadersRequest {
                    origin,
                    amount,
                    skip,
                    reverse,
                },
            };
            dispatch_eth(ETH_GET_BLOCK_HEADERS_MSG_ID, rlp_encode(&msg), dry_run).await
        }
        EthCommands::GetBlockBodies {
            request_id,
            hashes,
            dry_run,
        } => {
            let msg = GetBlockBodies { request_id, hashes };
            dispatch_eth(ETH_GET_BLOCK_BODIES_MSG_ID, rlp_encode(&msg), dry_run).await
        }
        EthCommands::NewPooledTxHashes {
            types,
            sizes,
            hashes,
            dry_run,
        } => {
            let type_bytes = Bytes::from(decode_hex_bytes(&types)?);
            let msg = NewPooledTransactionHashes {
                types: type_bytes,
                sizes,
                hashes,
            };
            dispatch_eth(ETH_NEW_POOLED_TX_HASHES_MSG_ID, rlp_encode(&msg), dry_run).await
        }
        EthCommands::GetPooledTxs {
            request_id,
            hashes,
            dry_run,
        } => {
            let msg = GetPooledTransactions { request_id, hashes };
            dispatch_eth(
                ETH_GET_POOLED_TRANSACTIONS_MSG_ID,
                rlp_encode(&msg),
                dry_run,
            )
            .await
        }
        EthCommands::GetReceipts {
            request_id,
            hashes,
            dry_run,
        } => {
            let msg = GetReceipts { request_id, hashes };
            dispatch_eth(ETH_GET_RECEIPTS_MSG_ID, rlp_encode(&msg), dry_run).await
        }
    }
}

async fn dispatch_eth(relative_id: u8, payload: Vec<u8>, dry_run: bool) -> Result<()> {
    dispatch_send(
        MessageTarget::Subprotocol {
            name: "eth".to_string(),
            relative_id,
        },
        payload,
        CompressionMode::Auto,
        dry_run,
    )
    .await
}

async fn dispatch_send(
    target: MessageTarget,
    payload: Vec<u8>,
    compression: CompressionMode,
    dry_run: bool,
) -> Result<()> {
    if dry_run {
        let target_str = match &target {
            MessageTarget::Absolute(id) => format!("0x{id:02x}"),
            MessageTarget::Subprotocol { name, relative_id } => {
                format!("{name}:0x{relative_id:02x}")
            }
        };
        println!("target={target_str} compression={compression:?}");
        println!("hex=0x{}", hex::encode(&payload));
        println!("rlp={}", format_rlp(&payload));
        return Ok(());
    }

    send_ipc_command(IpcRequest::Send {
        target,
        payload,
        compression,
    })
    .await
}

async fn send_ipc_command(req: IpcRequest) -> Result<()> {
    let stream = UnixStream::connect(IPC_PATH)
        .await
        .context("Could not connect to daemon. Is 'splice-daemon' running?")?;

    let mut framed = Framed::new(stream, LengthDelimitedCodec);

    let req_bytes = serde_json::to_vec(&req)?;
    framed.send(req_bytes).await?;

    if let Some(res) = framed.next().await {
        match res {
            Ok(bytes) => {
                let response: IpcResponse = serde_json::from_slice(&bytes)?;
                handle_response(response);
            }
            Err(e) => eprintln!("Error reading frame: {e}"),
        }
    } else {
        eprintln!("Daemon closed connection without response");
    }

    Ok(())
}

async fn watch_events(raw_hex: bool) -> Result<()> {
    let stream = UnixStream::connect(IPC_PATH)
        .await
        .context("Could not connect to daemon. Is 'splice-daemon' running?")?;

    let mut framed = Framed::new(stream, LengthDelimitedCodec);
    let req_bytes = serde_json::to_vec(&IpcRequest::Watch)?;
    framed.send(req_bytes).await?;

    println!("Watching P2P events on {IPC_PATH} (Ctrl+C to stop)...");

    while let Some(res) = framed.next().await {
        match res {
            Ok(bytes) => {
                let response: IpcResponse = serde_json::from_slice(&bytes)?;
                if let IpcResponse::Event(ev) = response {
                    print_event(ev, raw_hex);
                }
            }
            Err(e) => {
                eprintln!("Watch stream error: {e}");
                break;
            }
        }
    }

    Ok(())
}

fn print_event(event: PeerEvent, raw_hex: bool) {
    match event {
        PeerEvent::Connected {
            peer,
            remote_client_id,
            negotiated,
        } => {
            let caps = negotiated
                .iter()
                .map(|n| format!("{}@0x{:02x}", n.capability, n.offset))
                .collect::<Vec<_>>()
                .join(", ");
            println!("[CONNECTED] peer={peer} client=\"{remote_client_id}\" caps=[{caps}]");
        }
        PeerEvent::Message {
            direction,
            msg_id,
            protocol,
            relative_id,
            payload,
        } => {
            let dir = match direction {
                Direction::In => "<< IN ",
                Direction::Out => ">> OUT",
            };
            let label = match (protocol.as_deref(), relative_id) {
                (Some("p2p"), Some(rel)) => format!("p2p:{} (0x{msg_id:02x})", p2p_msg_name(rel)),
                (Some("eth"), Some(rel)) => format!("eth:{} (0x{msg_id:02x})", eth_msg_name(rel)),
                (Some(proto), Some(rel)) => format!("{proto}:0x{rel:02x} (0x{msg_id:02x})"),
                (Some(proto), None) => format!("{proto} (0x{msg_id:02x})"),
                _ => format!("0x{msg_id:02x}"),
            };
            let body = if raw_hex {
                format!("0x{}", hex::encode(&payload))
            } else {
                format_rlp(&payload)
            };
            println!("{dir} {label} ({} bytes): {body}", payload.len());
        }
        PeerEvent::Disconnected { reason, detail } => {
            let code = reason
                .map(|r| format!("0x{r:02x}"))
                .unwrap_or_else(|| "none".to_string());
            println!("[DISCONNECTED] reason={code} detail=\"{detail}\"");
        }
    }
}

fn handle_response(resp: IpcResponse) {
    match resp {
        IpcResponse::Ok => println!("OK"),
        IpcResponse::Error(e) => eprintln!("Error: {e}"),
        IpcResponse::Status {
            connected,
            peer,
            remote_client_id,
            negotiated,
        } => {
            println!("Status:");
            println!("  Connected: {connected}");
            if let Some(p) = peer {
                println!("  Peer: {p}");
            }
            if let Some(cid) = remote_client_id {
                println!("  Client: {cid}");
            }
            if !negotiated.is_empty() {
                let caps = negotiated
                    .iter()
                    .map(|n| format!("{} (offset 0x{:02x})", n.capability, n.offset))
                    .collect::<Vec<_>>()
                    .join(", ");
                println!("  Capabilities: {caps}");
            }
        }
        IpcResponse::Event(ev) => print_event(ev, false),
    }
}

fn rlp_encode<T: Encodable>(val: &T) -> Vec<u8> {
    let mut buf = Vec::new();
    val.encode(&mut buf);
    buf
}

fn parse_u8(s: &str) -> Result<u8, String> {
    let trimmed = s.trim();
    if let Some(hex_part) = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
    {
        u8::from_str_radix(hex_part, 16).map_err(|e| format!("invalid hex u8 '{s}': {e}"))
    } else {
        trimmed
            .parse::<u8>()
            .map_err(|e| format!("invalid u8 '{s}': {e}"))
    }
}

fn parse_u256(s: &str) -> Result<U256> {
    let trimmed = s.trim();
    if let Some(hex_part) = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
    {
        U256::from_str_radix(hex_part, 16).context("invalid hex U256")
    } else {
        U256::from_str_radix(trimmed, 10).context("invalid decimal U256")
    }
}

fn decode_hex_bytes(s: &str) -> Result<Vec<u8>> {
    let clean = s
        .trim()
        .strip_prefix("0x")
        .or_else(|| s.trim().strip_prefix("0X"))
        .unwrap_or(s.trim());
    if clean.is_empty() {
        return Ok(Vec::new());
    }
    let normalized = if clean.len() % 2 == 1 {
        format!("0{clean}")
    } else {
        clean.to_string()
    };
    hex::decode(&normalized).with_context(|| format!("invalid hex string '{s}'"))
}

fn parse_capabilities(list: &[String]) -> Result<Vec<Capability>> {
    list.iter()
        .map(|entry| {
            let (name, ver) = entry
                .split_once('/')
                .ok_or_else(|| anyhow!("invalid capability '{entry}', expected <name>/<version>"))?;
            let version = ver
                .parse::<u64>()
                .with_context(|| format!("invalid capability version in '{entry}'"))?;
            Ok(Capability::new(name, version))
        })
        .collect()
}
