use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PeerId(pub [u8; 64]);

#[derive(Error, Debug)]
pub enum PeerIdError {
    #[error("Invalid hex string length, expected 128 chars, got {0}")]
    InvalidLength(usize),
    #[error("Invalid hex character: {0}")]
    InvalidHex(#[from] hex::FromHexError),
}

impl FromStr for PeerId {
    type Err = PeerIdError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let clean = s.strip_prefix("0x").unwrap_or(s);

        if clean.len() != 128 {
            return Err(PeerIdError::InvalidLength(clean.len()));
        }

        let mut bytes = [0u8; 64];
        hex::decode_to_slice(clean, &mut bytes)?;
        Ok(PeerId(bytes))
    }
}

impl fmt::Display for PeerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "0x{}", hex::encode(self.0))
    }
}

impl Serialize for PeerId {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for PeerId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let s = String::deserialize(deserializer)?;
        PeerId::from_str(&s).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_peer_id() {
        let val = "FF".repeat(64);
        let peer: PeerId = val.parse().unwrap();
        let str = peer.to_string();
        let recovered: PeerId = str.parse().unwrap();
        assert_eq!(peer, recovered);
    }
}
