use alloy_rlp::{Encodable, Header};
use serde_json::Value;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum RlpDslError {
    #[error("invalid RLP DSL syntax (expected JSON-like expression): {0}")]
    Parse(#[from] serde_json::Error),
    #[error("invalid hex literal '{0}': {1}")]
    InvalidHex(String, hex::FromHexError),
    #[error("unsupported JSON value in RLP DSL: {0}")]
    UnsupportedValue(String),
}

/// Encode a JSON-like RLP DSL expression into RLP bytes.
///
/// Mapping rules:
/// - `[a, b, ...]` -> RLP list
/// - unsigned integer (`0`, `1`, `42`) -> minimal big-endian RLP uint (`0` -> `0x80`)
/// - boolean (`true` -> `0x01`, `false` -> `0x80`)
/// - `"0x..."` / `"0X..."` -> hex-decoded byte string
/// - `"other string"` -> UTF-8 byte string
/// - `null` -> empty byte string (`0x80`)
pub fn encode_rlp_dsl(input: &str) -> Result<Vec<u8>, RlpDslError> {
    let val: Value = serde_json::from_str(input)?;
    let mut out = Vec::new();
    encode_value(&val, &mut out)?;
    Ok(out)
}

fn encode_value(val: &Value, out: &mut Vec<u8>) -> Result<(), RlpDslError> {
    match val {
        Value::Null => {
            "".as_bytes().encode(out);
            Ok(())
        }
        Value::Bool(b) => {
            b.encode(out);
            Ok(())
        }
        Value::Number(n) => {
            if let Some(u) = n.as_u64() {
                u.encode(out);
                Ok(())
            } else {
                Err(RlpDslError::UnsupportedValue(format!(
                    "only non-negative integers up to u64 are supported directly (got {n}; use 0x hex for larger ints)"
                )))
            }
        }
        Value::String(s) => {
            if let Some(hex_part) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
                let normalized = if hex_part.len() % 2 == 1 {
                    format!("0{hex_part}")
                } else {
                    hex_part.to_string()
                };
                let bytes = hex::decode(&normalized)
                    .map_err(|e| RlpDslError::InvalidHex(s.clone(), e))?;
                bytes.as_slice().encode(out);
            } else {
                s.as_bytes().encode(out);
            }
            Ok(())
        }
        Value::Array(items) => {
            let mut payload = Vec::new();
            for item in items {
                encode_value(item, &mut payload)?;
            }
            Header {
                list: true,
                payload_length: payload.len(),
            }
            .encode(out);
            out.extend_from_slice(&payload);
            Ok(())
        }
        Value::Object(_) => Err(RlpDslError::UnsupportedValue(
            "JSON objects are not valid RLP structures; use arrays [...]".to_string(),
        )),
    }
}

/// Best-effort human-readable formatter for arbitrary RLP bytes (used by `splice watch`).
pub fn format_rlp(bytes: &[u8]) -> String {
    let mut slice = bytes;
    match format_item(&mut slice, 0) {
        Ok(s) if slice.is_empty() => s,
        Ok(s) => format!("{s} <+{} trailing bytes>", slice.len()),
        Err(_) => format!("0x{}", hex::encode(bytes)),
    }
}

fn format_item(buf: &mut &[u8], depth: usize) -> Result<String, alloy_rlp::Error> {
    if depth > 16 {
        return Ok("...".to_string());
    }
    let header = Header::decode(buf)?;
    if buf.len() < header.payload_length {
        return Err(alloy_rlp::Error::InputTooShort);
    }
    let (mut payload, rest) = buf.split_at(header.payload_length);
    *buf = rest;

    if header.list {
        let mut parts = Vec::new();
        while !payload.is_empty() {
            parts.push(format_item(&mut payload, depth + 1)?);
        }
        Ok(format!("[{}]", parts.join(", ")))
    } else if payload.is_empty() {
        Ok("0x".to_string())
    } else if payload.len() <= 32
        && payload.iter().all(|b| b.is_ascii_graphic() || *b == b' ')
        && payload.iter().any(|b| b.is_ascii_alphabetic())
    {
        Ok(format!("\"{}\"", String::from_utf8_lossy(payload)))
    } else {
        Ok(format!("0x{}", hex::encode(payload)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_rlp_dsl_basic() {
        assert_eq!(encode_rlp_dsl("[]").unwrap(), vec![0xc0]);
        assert_eq!(encode_rlp_dsl("[1, 2]").unwrap(), vec![0xc2, 0x01, 0x02]);
        assert_eq!(
            encode_rlp_dsl(r#"[0, "0xabcd", "eth"]"#).unwrap(),
            vec![0xc8, 0x80, 0x82, 0xab, 0xcd, 0x83, b'e', b't', b'h']
        );
    }

    #[test]
    fn test_format_rlp() {
        let encoded = encode_rlp_dsl(r#"[1, ["0xdeadbeef", "eth"]]"#).unwrap();
        assert_eq!(format_rlp(&encoded), r#"[0x01, [0xdeadbeef, "eth"]]"#);
    }
}
