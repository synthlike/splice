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
pub const ETH_BLOCK_RANGE_UPDATE_MSG_ID: u8 = 0x11;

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
        ETH_BLOCK_RANGE_UPDATE_MSG_ID => "BlockRangeUpdate",
        _ => "UnknownEth",
    }
}

/// Extract the leading `request_id` from an eth/66+ RLP-encoded request `[request_id, ...]`.
pub fn decode_request_id(mut payload: &[u8]) -> alloy_rlp::Result<u64> {
    let header = Header::decode(&mut payload)?;
    if !header.list {
        return Err(alloy_rlp::Error::UnexpectedString);
    }
    u64::decode(&mut payload)
}

/// Encode an empty eth/66+ response `[request_id, []]`.
pub fn encode_empty_response(request_id: u64) -> Vec<u8> {
    let empty_list = crate::p2p::EMPTY_RLP_LIST;
    let payload_length = request_id.length() + empty_list.len();
    let mut out = Vec::with_capacity(1 + payload_length);
    Header {
        list: true,
        payload_length,
    }
    .encode(&mut out);
    request_id.encode(&mut out);
    out.extend_from_slice(&empty_list);
    out
}

/// If `relative_id` is an `eth` request message, return `(reply_relative_id, empty_response_rlp)`
/// matching the incoming `request_id`.
pub fn auto_reply_for_eth_request(relative_id: u8, payload: &[u8]) -> Option<(u8, Vec<u8>)> {
    let reply_id = match relative_id {
        ETH_GET_BLOCK_HEADERS_MSG_ID => ETH_BLOCK_HEADERS_MSG_ID,
        ETH_GET_BLOCK_BODIES_MSG_ID => ETH_BLOCK_BODIES_MSG_ID,
        ETH_GET_POOLED_TRANSACTIONS_MSG_ID => ETH_POOLED_TRANSACTIONS_MSG_ID,
        ETH_GET_RECEIPTS_MSG_ID => ETH_RECEIPTS_MSG_ID,
        _ => return None,
    };
    let request_id = decode_request_id(payload).ok()?;
    Some((reply_id, encode_empty_response(request_id)))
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

    #[test]
    fn test_auto_reply_for_eth_requests() {
        let req = GetBlockHeaders {
            request_id: 99,
            request: GetBlockHeadersRequest {
                origin: BlockHashOrNumber::Number(0),
                amount: 1,
                skip: 0,
                reverse: false,
            },
        };
        let mut buf = Vec::new();
        req.encode(&mut buf);

        let (reply_id, reply_payload) =
            auto_reply_for_eth_request(ETH_GET_BLOCK_HEADERS_MSG_ID, &buf).unwrap();
        assert_eq!(reply_id, ETH_BLOCK_HEADERS_MSG_ID);
        // RLP for [99 (0x63), [] (0xc0)] => 0xc2 0x63 0xc0
        assert_eq!(reply_payload, vec![0xc2, 0x63, 0xc0]);
        assert_eq!(decode_request_id(&reply_payload).unwrap(), 99);

        // Non-request message returns None
        assert!(auto_reply_for_eth_request(ETH_STATUS_MSG_ID, &buf).is_none());
        assert!(auto_reply_for_eth_request(ETH_BLOCK_HEADERS_MSG_ID, &buf).is_none());
    }
}
