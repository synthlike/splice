use crate::p2p::{Capability, NegotiatedCapability};
use crate::peer_id::PeerId;
use serde::{Deserialize, Serialize};

pub const IPC_PATH: &str = "/tmp/splice.ipc";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum MessageTarget {
    /// Raw wire message ID (e.g. `0x02` for Ping, `0x15` for eth GetBlockBodies).
    Absolute(u8),
    /// Subprotocol name + relative message ID (resolved against negotiated offsets).
    Subprotocol { name: String, relative_id: u8 },
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum CompressionMode {
    /// Standard RLPx v5 behavior: Snappy-compress after Hello, uncompressed for Hello.
    #[default]
    Auto,
    /// Never Snappy-compress the payload (for testing peer Snappy enforcement).
    None,
    /// Send payload bytes directly as the raw ECIES frame without msg_id prefix or Snappy.
    RawFrame,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum Direction {
    In,
    Out,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum IpcRequest {
    /// Connect to a remote Ethereum Node
    Connect {
        target: String,
        #[serde(default)]
        capabilities: Option<Vec<Capability>>,
        /// Automatically mirror the peer's `eth` Status message when received.
        #[serde(default = "default_true")]
        auto_eth_status: bool,
        /// Automatically reply with empty responses to incoming `eth` request messages.
        #[serde(default = "default_true")]
        auto_reply: bool,
    },
    /// Send a P2P/subprotocol message to the connected peer
    Send {
        target: MessageTarget,
        payload: Vec<u8>,
        #[serde(default)]
        compression: CompressionMode,
    },
    /// Check daemon status
    Status,
    /// Disconnect from the connected node (optionally with a devp2p Disconnect reason)
    Disconnect {
        #[serde(default)]
        reason: Option<u8>,
    },
    /// Subscribe to live peer events (incoming/outgoing messages, disconnects).
    Watch,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum PeerEvent {
    Connected {
        peer: PeerId,
        remote_client_id: String,
        negotiated: Vec<NegotiatedCapability>,
    },
    Message {
        direction: Direction,
        msg_id: u8,
        protocol: Option<String>,
        relative_id: Option<u8>,
        payload: Vec<u8>,
    },
    Disconnected {
        reason: Option<u8>,
        detail: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum IpcResponse {
    /// Generic success
    Ok,
    /// Generic error
    Error(String),
    /// Daemon session status
    Status {
        connected: bool,
        peer: Option<PeerId>,
        remote_client_id: Option<String>,
        negotiated: Vec<NegotiatedCapability>,
    },
    /// Streamed event (used by `Watch`)
    Event(PeerEvent),
}
