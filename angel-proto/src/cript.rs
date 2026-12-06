//! ANGEL "cript": Blowfish-ECB over big-endian 32-bit halves (`angel_cript.c`).
//!
//! The original is Kocher's reference Blowfish with the standard P/S tables; blocks are
//! loaded with `ntohl`, so it is byte-compatible with standard big-endian Blowfish.

use blowfish::Blowfish;
use blowfish::cipher::{Block, BlockCipherDecrypt, BlockCipherEncrypt, KeyInit};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CriptError {
    /// Key must be 1..=56 bytes (the original accepts up to 72; not seen in practice).
    BadKeyLength(usize),
    /// Ciphertext length must be a multiple of 8.
    NotBlockAligned(usize),
    /// Asked for more plaintext than the ciphertext holds.
    TooShort { have: usize, want: usize },
}

fn cipher(key: &[u8]) -> Result<Blowfish, CriptError> {
    // The original cycles key bytes over the 72-byte P array. Repeating a short key up to a
    // multiple of its length keeps that cycle identical, and fits the crate's 4..=56 limit.
    let n = key.len();
    if n == 0 || n > 56 {
        return Err(CriptError::BadKeyLength(n));
    }
    let k: Vec<u8> = key.iter().copied().cycle().take(56 / n * n).collect();
    Blowfish::new_from_slice(if n >= 4 { key } else { &k }).map_err(|_| CriptError::BadKeyLength(n))
}

/// `angelCriptEncodeDataIntoMessageBuffer`: encrypt `data`, padded up to whole 8-byte blocks.
/// The original pads with whatever follows the struct in memory; we pad with zeros.
pub fn encode(data: &[u8], key: &[u8]) -> Result<Vec<u8>, CriptError> {
    let c = cipher(key)?;
    let mut buf = data.to_vec();
    buf.resize(data.len().div_ceil(8) * 8, 0);
    for chunk in buf.as_chunks_mut::<8>().0 {
        let mut b = Block::<Blowfish>::from(*chunk);
        c.encrypt_block(&mut b);
        *chunk = b.into();
    }
    Ok(buf)
}

/// `angelCriptDecodeMessageToTarget`: decrypt `msg` and keep the first `struct_size` bytes.
pub fn decode(msg: &[u8], key: &[u8], struct_size: usize) -> Result<Vec<u8>, CriptError> {
    if !msg.len().is_multiple_of(8) {
        return Err(CriptError::NotBlockAligned(msg.len()));
    }
    if struct_size > msg.len() {
        return Err(CriptError::TooShort {
            have: msg.len(),
            want: struct_size,
        });
    }
    let c = cipher(key)?;
    let mut buf = msg.to_vec();
    for chunk in buf.as_chunks_mut::<8>().0 {
        let mut b = Block::<Blowfish>::from(*chunk);
        c.decrypt_block(&mut b);
        *chunk = b.into();
    }
    buf.truncate(struct_size);
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schneier_vector() {
        // Bruce Schneier's published Blowfish test vector.
        let ct = encode(b"BLOWFISH", b"abcdefghijklmnopqrstuvwxyz").unwrap();
        assert_eq!(ct, [0x32, 0x4e, 0xd0, 0xfe, 0xf4, 0x13, 0xa2, 0x03]);
    }

    #[test]
    fn eric_young_vector() {
        // Eric Young's set, first entry: key 0x00*8, plaintext 0x00*8.
        let ct = encode(&[0; 8], &[0; 8]).unwrap();
        assert_eq!(ct, [0x4e, 0xf9, 0x97, 0x45, 0x61, 0x98, 0xdd, 0x78]);
    }

    #[test]
    fn short_key_matches_its_repetition() {
        // The original's key schedule only sees the key cyclically.
        assert_eq!(
            encode(b"12345678", b"ab").unwrap(),
            encode(b"12345678", b"abababab").unwrap()
        );
        assert_eq!(
            encode(b"12345678", b"abc").unwrap(),
            encode(b"12345678", b"abcabc").unwrap()
        );
    }

    #[test]
    fn round_trip_pads_and_truncates() {
        let data: Vec<u8> = (0..0x144u32).map(|i| i as u8).collect(); // CherubimToClient size
        let ct = encode(&data, b"PASSWORD").unwrap();
        assert_eq!(ct.len(), 0x148);
        assert_eq!(decode(&ct, b"PASSWORD", data.len()).unwrap(), data);
    }

    #[test]
    fn rejects_bad_input() {
        assert_eq!(encode(b"x", b""), Err(CriptError::BadKeyLength(0)));
        assert_eq!(
            decode(&[0; 7], b"key!", 7),
            Err(CriptError::NotBlockAligned(7))
        );
        assert_eq!(
            decode(&[0; 8], b"key!", 9),
            Err(CriptError::TooShort { have: 8, want: 9 })
        );
    }
}
