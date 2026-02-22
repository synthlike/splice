use crate::peer_id::PeerId;
use serde::{Deserialize, Serialize};
use std::{net::SocketAddr, str::FromStr};
use thiserror::Error;
use url::Url;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Enode {
    pub id: PeerId,
    pub address: SocketAddr,
}

#[derive(Debug, Error)]
pub enum EnodeError {
    #[error("invalid URL format: {0}")]
    UrlError(#[from] url::ParseError),
    #[error("Scheme must be 'enode://'")]
    InvalidScheme,
    #[error("Missing Node ID (username in URL)")]
    MissingId,
    #[error("Invalid Node ID hex: {0}")]
    InvalidId(#[from] crate::peer_id::PeerIdError),
    #[error("Missing or invalid socket address")]
    InvalidAddress,
    #[error("Could not resolve hostname")]
    ResolutionError,
}

impl std::fmt::Display for Enode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "enode://{}@{}", self.id, self.address)
    }
}

impl FromStr for Enode {
    type Err = EnodeError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let url = Url::parse(s)?;

        if url.scheme() != "enode" {
            return Err(EnodeError::InvalidScheme);
        }

        // extract node ID
        let id_str = url.username();
        if id_str.is_empty() {
            return Err(EnodeError::MissingId);
        }
        let id = PeerId::from_str(id_str)?;

        // extract IP and port
        let addrs = url
            .socket_addrs(|| None)
            .map_err(|_| EnodeError::ResolutionError)?;
        let address = addrs.first().ok_or(EnodeError::InvalidAddress)?;

        Ok(Enode {
            id,
            address: *address,
        })
    }
}
