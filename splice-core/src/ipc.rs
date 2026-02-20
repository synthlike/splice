use crate::peer_id::PeerId;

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
