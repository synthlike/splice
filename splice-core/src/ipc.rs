use crate::peer_id::PeerId;
use serde::{Deserialize, Serialize};

pub const IPC_PATH: &str = "/tmp/splice.ipc";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum IpcRequest {
    /// Connect to a remote Ethereum Node
    Connect { target: String },
    /// Send a RPL encoded P2P message to the connected peer
    Send { msg_id: u8, payload: Vec<u8> },
    /// Check daemon status
    Status,
    /// Disconnect from a node
    Disconnect,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum IpcResponse {
    /// Generic success
    Ok,
    /// Generic error
    Error(String),
    /// Status
    Status {
        connected: bool,
        peer: Option<PeerId>,
    },
    /// Incoming P2P message from the network
    Message { msg_id: u8, payload: Vec<u8> },
}
