use alloy_primitives::{B256, Bytes, FixedBytes, U256};
use alloy_rlp::{BufMut, Decodable, Encodable, Header, RlpDecodable, RlpEncodable};

pub use crate::p2p::{Capability, Hello};

// Relative message IDs within the `eth` subprotocol (offset is negotiated, typically 0x10).
pub const ETH_STATUS_MSG_ID: u8 = 0x00;
pub const ETH_NEW_BLOCK_HASHES_MSG_ID: u8 = 0x01;
pub const ETH_TRANSACTIONS_MSG_ID: u8 = 0x02;
pub const ETH_GET_BLOCK_HEADERS_MSG_ID: u8 = 0x03;
pub const ETH_BLOCK_HEADERS_MSG_ID: u8 = 0x04;
pub const ETH_GET_BLOCK_BODIES_MSG_ID: u8 = 0x05;
pub const ETH_BLOCK_BODIES_MSG_ID: u8 = 0x06;
pub const ETH_NEW_BLOCK_MSG_ID: u8 = 0x07;
pub const ETH_NEW_POOLED_TX_HASHES_MSG_ID: u8 = 0x08;
pub const ETH_GET_POOLED_TRANSACTIONS_MSG_ID: u8 = 0x09;
pub const ETH_POOLED_TRANSACTIONS_MSG_ID: u8 = 0x0a;
pub const ETH_GET_RECEIPTS_MSG_ID: u8 = 0x0f;
pub const ETH_RECEIPTS_MSG_ID: u8 = 0x10;

pub fn eth_msg_name(relative_id: u8) -> &'static str {
    match relative_id {
        ETH_STATUS_MSG_ID => "Status",
        ETH_NEW_BLOCK_HASHES_MSG_ID => "NewBlockHashes",
        ETH_TRANSACTIONS_MSG_ID => "Transactions",
        ETH_GET_BLOCK_HEADERS_MSG_ID => "GetBlockHeaders",
        ETH_BLOCK_HEADERS_MSG_ID => "BlockHeaders",
        ETH_GET_BLOCK_BODIES_MSG_ID => "GetBlockBodies",
        ETH_BLOCK_BODIES_MSG_ID => "BlockBodies",
        ETH_NEW_BLOCK_MSG_ID => "NewBlock",
        ETH_NEW_POOLED_TX_HASHES_MSG_ID => "NewPooledTransactionHashes",
        ETH_GET_POOLED_TRANSACTIONS_MSG_ID => "GetPooledTransactions",
        ETH_POOLED_TRANSACTIONS_MSG_ID => "PooledTransactions",
        ETH_GET_RECEIPTS_MSG_ID => "GetReceipts",
        ETH_RECEIPTS_MSG_ID => "Receipts",
        _ => "UnknownEth",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, RlpEncodable, RlpDecodable)]
pub struct ForkId {
    pub hash: FixedBytes<4>,
    pub next: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, RlpEncodable, RlpDecodable)]
pub struct EthStatus {
    pub protocol_version: u64,
    pub network_id: u64,
    pub total_difficulty: U256,
    pub blockhash: B256,
    pub genesis: B256,
    pub fork_id: ForkId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockHashOrNumber {
    Hash(B256),
    Number(u64),
}

impl Encodable for BlockHashOrNumber {
    fn encode(&self, out: &mut dyn BufMut) {
        match self {
            Self::Hash(h) => h.encode(out),
            Self::Number(n) => n.encode(out),
        }
    }

    fn length(&self) -> usize {
        match self {
            Self::Hash(h) => h.length(),
            Self::Number(n) => n.length(),
        }
    }
}

impl Decodable for BlockHashOrNumber {
    fn decode(buf: &mut &[u8]) -> alloy_rlp::Result<Self> {
        let mut peek = *buf;
        let header = Header::decode(&mut peek)?;
        if header.list {
            return Err(alloy_rlp::Error::UnexpectedList);
        }
        if header.payload_length == 32 {
            Ok(Self::Hash(B256::decode(buf)?))
        } else {
            Ok(Self::Number(u64::decode(buf)?))
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, RlpEncodable, RlpDecodable)]
pub struct GetBlockHeadersRequest {
    pub origin: BlockHashOrNumber,
    pub amount: u64,
    pub skip: u64,
    pub reverse: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, RlpEncodable, RlpDecodable)]
pub struct GetBlockHeaders {
    pub request_id: u64,
    pub request: GetBlockHeadersRequest,
}

#[derive(Debug, Clone, PartialEq, Eq, RlpEncodable, RlpDecodable)]
pub struct GetBlockBodies {
    pub request_id: u64,
    pub hashes: Vec<B256>,
}

/// eth/68 `NewPooledTransactionHashes`: `[types: B, sizes: [P, ...], hashes: [B_32, ...]]`
#[derive(Debug, Clone, PartialEq, Eq, RlpEncodable, RlpDecodable)]
pub struct NewPooledTransactionHashes {
    pub types: Bytes,
    pub sizes: Vec<u64>,
    pub hashes: Vec<B256>,
}

#[derive(Debug, Clone, PartialEq, Eq, RlpEncodable, RlpDecodable)]
pub struct GetPooledTransactions {
    pub request_id: u64,
    pub hashes: Vec<B256>,
}

#[derive(Debug, Clone, PartialEq, Eq, RlpEncodable, RlpDecodable)]
pub struct GetReceipts {
    pub request_id: u64,
    pub hashes: Vec<B256>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_eth_status_roundtrip() {
        let status = EthStatus {
            protocol_version: 68,
            network_id: 1,
            total_difficulty: U256::from(58750003716598352816469u128),
            blockhash: B256::repeat_byte(0x11),
            genesis: B256::repeat_byte(0x22),
            fork_id: ForkId {
                hash: FixedBytes([0xfc, 0x64, 0xec, 0x04]),
                next: 1920000,
            },
        };

        let mut buf = Vec::new();
        status.encode(&mut buf);
        let decoded = EthStatus::decode(&mut buf.as_slice()).unwrap();
        assert_eq!(status, decoded);
    }

    #[test]
    fn test_get_block_headers_roundtrip() {
        let msg = GetBlockHeaders {
            request_id: 42,
            request: GetBlockHeadersRequest {
                origin: BlockHashOrNumber::Number(123456),
                amount: 10,
                skip: 0,
                reverse: false,
            },
        };
        let mut buf = Vec::new();
        msg.encode(&mut buf);
        let decoded = GetBlockHeaders::decode(&mut buf.as_slice()).unwrap();
        assert_eq!(msg, decoded);

        let msg_hash = GetBlockHeaders {
            request_id: 43,
            request: GetBlockHeadersRequest {
                origin: BlockHashOrNumber::Hash(B256::repeat_byte(0xAB)),
                amount: 1,
                skip: 2,
                reverse: true,
            },
        };
        buf.clear();
        msg_hash.encode(&mut buf);
        let decoded_hash = GetBlockHeaders::decode(&mut buf.as_slice()).unwrap();
        assert_eq!(msg_hash, decoded_hash);
    }

    #[test]
    fn test_get_block_bodies_roundtrip() {
        let msg = GetBlockBodies {
            request_id: 2,
            hashes: vec![B256::repeat_byte(0xaa), B256::repeat_byte(0xbb)],
        };
        let mut buf = Vec::new();
        msg.encode(&mut buf);
        let decoded = GetBlockBodies::decode(&mut buf.as_slice()).unwrap();
        assert_eq!(msg, decoded);
    }
}
