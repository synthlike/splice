use bytes::{Buf, BufMut, BytesMut};
use std::io;
use tokio_util::codec::{Decoder, Encoder};

/// A codec that frames messages with a 4-byte Big-Endian length prefix.
/// Format: [Len: u32][Payload: N bytes]
pub struct LengthDelimitedCodec;

// Encoder / Decoder based on: https://docs.rs/tokio-util/latest/tokio_util/codec/index.html

impl Encoder<Vec<u8>> for LengthDelimitedCodec {
    type Error = io::Error;

    fn encode(&mut self, item: Vec<u8>, dst: &mut BytesMut) -> Result<(), Self::Error> {
        let len = item.len();

        if len > u32::MAX as usize {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Message too long",
            ));
        }

        // 4 bytes for length + payload
        dst.reserve(4 + len);
        dst.put_u32(len as u32);
        dst.extend_from_slice(&item);
        Ok(())
    }
}

impl Decoder for LengthDelimitedCodec {
    type Item = Vec<u8>;
    type Error = io::Error;

    fn decode(&mut self, src: &mut BytesMut) -> Result<Option<Self::Item>, Self::Error> {
        if src.len() < 4 {
            // Not enough data to read length marker.
            return Ok(None);
        }

        // Read length marker.
        let mut length_bytes = [0u8; 4];
        length_bytes.copy_from_slice(&src[..4]);
        let length = u32::from_be_bytes(length_bytes) as usize;

        if src.len() < 4 + length {
            // The full string has not yet arrived.
            //
            // We reserve more space in the buffer. This is not strictly
            // necessary, but is a good idea performance-wise.
            src.reserve(4 + length - src.len());
            return Ok(None);
        }

        // We have the full message.
        // Advance past the length prefix.
        src.advance(4);

        // Read the payload - split_to returns up to n bytes
        // and removes from src.
        let data = src.split_to(length).to_vec();
        Ok(Some(data))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_codec_full() {
        let mut codec = LengthDelimitedCodec;
        let mut buf = BytesMut::new();

        let msg1 = b"Hello".to_vec();
        let msg2 = b"World".to_vec();

        codec.encode(msg1.clone(), &mut buf).unwrap();
        codec.encode(msg2.clone(), &mut buf).unwrap();

        // buffer: [0,0,0,5][Hello][0,0,0,5][World]
        assert_eq!(buf.len(), 4 + 5 + 4 + 5);

        let dec1 = codec.decode(&mut buf).unwrap().unwrap();
        assert_eq!(dec1, msg1);

        let dec2 = codec.decode(&mut buf).unwrap().unwrap();
        assert_eq!(dec2, msg2);

        // Ensure buffer is empty.
        assert_eq!(codec.decode(&mut buf).unwrap(), None);
    }

    #[test]
    fn test_codec_fragments() {
        let mut codec = LengthDelimitedCodec;
        let mut buf = BytesMut::new();

        buf.put_u32(5); // len
        buf.extend_from_slice(b"Hel"); // partial data

        // Ensure none i.e. not enough data.
        assert!(codec.decode(&mut buf).unwrap().is_none());

        buf.extend_from_slice(b"lo"); // rest of data

        assert_eq!(codec.decode(&mut buf).unwrap(), Some(b"Hello".to_vec()));
    }
}
