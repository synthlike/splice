use alloy_rlp::{BufMut, Decodable, Encodable, Header, RlpDecodable, RlpEncodable};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

pub const HELLO_MSG_ID: u8 = 0x00;
pub const DISCONNECT_MSG_ID: u8 = 0x01;
pub const PING_MSG_ID: u8 = 0x02;
pub const PONG_MSG_ID: u8 = 0x03;
pub const BASE_PROTOCOL_MAX_MSG_ID: u8 = 0x10;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, RlpEncodable, RlpDecodable)]
pub struct Capability {
    pub name: String,
    pub version: u64,
}

impl Capability {
    pub fn new(name: impl Into<String>, version: u64) -> Self {
        Self {
            name: name.into(),
            version,
        }
    }

    /// Number of message IDs allocated to this subprotocol per devp2p specs.
    pub fn msg_id_length(&self) -> Option<u8> {
        match (self.name.as_str(), self.version) {
            ("eth", 66..=68) => Some(17),
            ("eth", 69) => Some(18),
            ("snap", 1) => Some(8),
            _ => None,
        }
    }
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.name, self.version)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NegotiatedCapability {
    pub capability: Capability,
    pub offset: u8,
    pub length: u8,
}

/// Negotiate shared subprotocol capabilities and compute devp2p message ID offsets.
///
/// Per the devp2p RLPx specification:
/// - Shared capabilities are matched by name, choosing the highest mutually supported version.
/// - Matched capabilities are sorted alphabetically by protocol name.
/// - Offsets start at `0x10` and advance by each protocol's message space length.
pub fn negotiate_capabilities(
    local: &[Capability],
    remote: &[Capability],
) -> Vec<NegotiatedCapability> {
    let mut best: BTreeMap<&str, u64> = BTreeMap::new();

    for l in local {
        for r in remote {
            if l.name == r.name && l.version == r.version {
                best.entry(l.name.as_str())
                    .and_modify(|v| {
                        if l.version > *v {
                            *v = l.version;
                        }
                    })
                    .or_insert(l.version);
            }
        }
    }

    let mut offset = BASE_PROTOCOL_MAX_MSG_ID;
    let mut negotiated = Vec::new();

    for (name, version) in best {
        let cap = Capability::new(name, version);
        let Some(length) = cap.msg_id_length() else {
            continue;
        };
        if offset.checked_add(length).is_none() {
            break;
        }
        negotiated.push(NegotiatedCapability {
            capability: cap,
            offset,
            length,
        });
        offset += length;
    }

    negotiated
}

pub fn resolve_outgoing_msg_id(
    negotiated: &[NegotiatedCapability],
    proto: &str,
    relative_id: u8,
) -> Option<u8> {
    negotiated
        .iter()
        .find(|n| n.capability.name == proto)
        .and_then(|n| n.offset.checked_add(relative_id))
}

pub fn resolve_incoming_msg_id(
    negotiated: &[NegotiatedCapability],
    msg_id: u8,
) -> Option<(String, u8)> {
    if msg_id < BASE_PROTOCOL_MAX_MSG_ID {
        return Some(("p2p".to_string(), msg_id));
    }
    for n in negotiated {
        if msg_id >= n.offset && msg_id < n.offset.saturating_add(n.length) {
            return Some((n.capability.name.clone(), msg_id - n.offset));
        }
    }
    None
}

#[derive(Debug, Clone, PartialEq, Eq, RlpEncodable, RlpDecodable)]
pub struct Hello {
    pub protocol_version: u64,
    pub client_id: String,
    pub capabilities: Vec<Capability>,
    pub listen_port: u16,
    pub node_id: bytes::Bytes,
}

impl Default for Hello {
    fn default() -> Self {
        Self {
            protocol_version: 5,
            client_id: format!("splice/v{}", env!("CARGO_PKG_VERSION")),
            capabilities: vec![Capability::new("eth", 68), Capability::new("eth", 69)],
            listen_port: 0,
            node_id: bytes::Bytes::from(vec![0u8; 64]),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DisconnectReason {
    DisconnectRequested,
    TcpSubsystemError,
    ProtocolBreach,
    UselessPeer,
    TooManyPeers,
    AlreadyConnected,
    IncompatibleP2pProtocolVersion,
    NullNodeIdentity,
    ClientQuitting,
    UnexpectedIdentity,
    ConnectedToSelf,
    PingTimeout,
    SubprotocolSpecific,
    Unknown(u8),
}

impl DisconnectReason {
    pub fn as_u8(self) -> u8 {
        match self {
            Self::DisconnectRequested => 0x00,
            Self::TcpSubsystemError => 0x01,
            Self::ProtocolBreach => 0x02,
            Self::UselessPeer => 0x03,
            Self::TooManyPeers => 0x04,
            Self::AlreadyConnected => 0x05,
            Self::IncompatibleP2pProtocolVersion => 0x06,
            Self::NullNodeIdentity => 0x07,
            Self::ClientQuitting => 0x08,
            Self::UnexpectedIdentity => 0x09,
            Self::ConnectedToSelf => 0x0a,
            Self::PingTimeout => 0x0b,
            Self::SubprotocolSpecific => 0x10,
            Self::Unknown(v) => v,
        }
    }

    pub fn from_u8(v: u8) -> Self {
        match v {
            0x00 => Self::DisconnectRequested,
            0x01 => Self::TcpSubsystemError,
            0x02 => Self::ProtocolBreach,
            0x03 => Self::UselessPeer,
            0x04 => Self::TooManyPeers,
            0x05 => Self::AlreadyConnected,
            0x06 => Self::IncompatibleP2pProtocolVersion,
            0x07 => Self::NullNodeIdentity,
            0x08 => Self::ClientQuitting,
            0x09 => Self::UnexpectedIdentity,
            0x0a => Self::ConnectedToSelf,
            0x0b => Self::PingTimeout,
            0x10 => Self::SubprotocolSpecific,
            other => Self::Unknown(other),
        }
    }
}

impl fmt::Display for DisconnectReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::DisconnectRequested => "disconnect-requested",
            Self::TcpSubsystemError => "tcp-subsystem-error",
            Self::ProtocolBreach => "protocol-breach",
            Self::UselessPeer => "useless-peer",
            Self::TooManyPeers => "too-many-peers",
            Self::AlreadyConnected => "already-connected",
            Self::IncompatibleP2pProtocolVersion => "incompatible-p2p-protocol-version",
            Self::NullNodeIdentity => "null-node-identity",
            Self::ClientQuitting => "client-quitting",
            Self::UnexpectedIdentity => "unexpected-identity",
            Self::ConnectedToSelf => "connected-to-self",
            Self::PingTimeout => "ping-timeout",
            Self::SubprotocolSpecific => "subprotocol-specific",
            Self::Unknown(v) => return write!(f, "unknown(0x{v:02x})"),
        };
        write!(f, "{name} (0x{:02x})", self.as_u8())
    }
}

impl FromStr for DisconnectReason {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let lower = s.trim().to_ascii_lowercase();
        if let Some(hex_str) = lower.strip_prefix("0x") {
            let v = u8::from_str_radix(hex_str, 16)
                .map_err(|e| format!("invalid hex disconnect reason: {e}"))?;
            return Ok(Self::from_u8(v));
        }
        if let Ok(v) = lower.parse::<u8>() {
            return Ok(Self::from_u8(v));
        }
        match lower.as_str() {
            "disconnect-requested" | "requested" => Ok(Self::DisconnectRequested),
            "tcp-subsystem-error" | "tcp" => Ok(Self::TcpSubsystemError),
            "protocol-breach" | "breach" => Ok(Self::ProtocolBreach),
            "useless-peer" | "useless" => Ok(Self::UselessPeer),
            "too-many-peers" => Ok(Self::TooManyPeers),
            "already-connected" => Ok(Self::AlreadyConnected),
            "incompatible-p2p-protocol-version" => Ok(Self::IncompatibleP2pProtocolVersion),
            "null-node-identity" => Ok(Self::NullNodeIdentity),
            "client-quitting" | "quitting" => Ok(Self::ClientQuitting),
            "unexpected-identity" => Ok(Self::UnexpectedIdentity),
            "connected-to-self" => Ok(Self::ConnectedToSelf),
            "ping-timeout" => Ok(Self::PingTimeout),
            "subprotocol-specific" | "subprotocol" => Ok(Self::SubprotocolSpecific),
            _ => Err(format!("unknown disconnect reason: {s}")),
        }
    }
}

/// RLP-encoded Disconnect message: `[reason]`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Disconnect(pub DisconnectReason);

impl Encodable for Disconnect {
    fn encode(&self, out: &mut dyn BufMut) {
        let reason_byte = self.0.as_u8();
        let payload_len = reason_byte.length();
        Header {
            list: true,
            payload_length: payload_len,
        }
        .encode(out);
        reason_byte.encode(out);
    }

    fn length(&self) -> usize {
        let payload_len = self.0.as_u8().length();
        Header {
            list: true,
            payload_length: payload_len,
        }
        .length()
            + payload_len
    }
}

impl Decodable for Disconnect {
    fn decode(buf: &mut &[u8]) -> alloy_rlp::Result<Self> {
        if buf.is_empty() {
            return Ok(Self(DisconnectReason::DisconnectRequested));
        }
        // Standard devp2p encodes Disconnect as a 1-element list `[reason]`.
        // Some older peers send a bare byte `reason`.
        let header = Header::decode(buf)?;
        if header.list {
            let reason = u8::decode(buf)?;
            Ok(Self(DisconnectReason::from_u8(reason)))
        } else {
            // Re-interpret single byte payload
            let reason = if header.payload_length == 0 {
                0
            } else if buf.len() >= header.payload_length {
                let v = buf[0];
                *buf = &buf[header.payload_length..];
                v
            } else {
                return Err(alloy_rlp::Error::InputTooShort);
            };
            Ok(Self(DisconnectReason::from_u8(reason)))
        }
    }
}

/// Empty RLP list payload (`0xc0`) used for Ping and Pong.
pub const EMPTY_RLP_LIST: [u8; 1] = [0xc0];

pub fn p2p_msg_name(msg_id: u8) -> &'static str {
    match msg_id {
        HELLO_MSG_ID => "Hello",
        DISCONNECT_MSG_ID => "Disconnect",
        PING_MSG_ID => "Ping",
        PONG_MSG_ID => "Pong",
        _ => "UnknownP2P",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hello_roundtrip() {
        let hello = Hello {
            client_id: "splice/test".to_string(),
            node_id: bytes::Bytes::from(vec![0xAA; 64]),
            ..Default::default()
        };

        let mut buf = Vec::new();
        hello.encode(&mut buf);

        let decoded = Hello::decode(&mut buf.as_slice()).expect("Decoding failed");
        assert_eq!(hello, decoded);
    }

    #[test]
    fn test_disconnect_roundtrip() {
        for code in [0x00u8, 0x02, 0x03, 0x08, 0x10, 0x42] {
            let msg = Disconnect(DisconnectReason::from_u8(code));
            let mut buf = Vec::new();
            msg.encode(&mut buf);
            let decoded = Disconnect::decode(&mut buf.as_slice()).unwrap();
            assert_eq!(decoded, msg);
        }
    }

    #[test]
    fn test_negotiate_capabilities_ordering_and_offsets() {
        let local = vec![
            Capability::new("snap", 1),
            Capability::new("eth", 68),
            Capability::new("eth", 67),
        ];
        let remote = vec![
            Capability::new("eth", 67),
            Capability::new("eth", 68),
            Capability::new("snap", 1),
        ];
        let neg = negotiate_capabilities(&local, &remote);
        assert_eq!(neg.len(), 2);
        // Alphabetical: eth comes before snap
        assert_eq!(neg[0].capability, Capability::new("eth", 68));
        assert_eq!(neg[0].offset, 0x10);
        assert_eq!(neg[0].length, 17);

        assert_eq!(neg[1].capability, Capability::new("snap", 1));
        assert_eq!(neg[1].offset, 0x10 + 17);
        assert_eq!(neg[1].length, 8);

        assert_eq!(resolve_outgoing_msg_id(&neg, "eth", 0x05), Some(0x15));
        assert_eq!(
            resolve_incoming_msg_id(&neg, 0x15),
            Some(("eth".to_string(), 0x05))
        );
        assert_eq!(
            resolve_incoming_msg_id(&neg, 0x02),
            Some(("p2p".to_string(), 0x02))
        );
    }
}
