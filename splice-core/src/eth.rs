use alloy_rlp::{RlpDecodable, RlpEncodable};

#[derive(Debug, Clone, PartialEq, RlpEncodable, RlpDecodable)]
pub struct Hello {
    pub protocol_version: u64,
    pub client_id: String,
    pub capabilities: Vec<Capability>,
    pub listen_port: u16,
    pub node_id: bytes::Bytes,
}

#[derive(Debug, Clone, PartialEq, RlpEncodable, RlpDecodable)]
pub struct Capability {
    pub name: String,
    pub version: u64,
}

impl Default for Hello {
    fn default() -> Self {
        Self {
            protocol_version: 5,
            client_id: format!("splice/v{}", env!("CARGO_PKG_VERSION")),
            capabilities: vec![Capability {
                name: "eth".to_string(),
                version: 67,
            }],
            listen_port: 30303,
            node_id: bytes::Bytes::from(vec![0u8; 64]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloy_rlp::{Decodable, Encodable};

    #[test]
    fn test_hello() {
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
}
