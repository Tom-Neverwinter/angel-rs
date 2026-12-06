//! The 16-byte header in front of every ANGEL packet (`angelMessage_t`), big-endian on the wire,
//! and the 4-byte protocol token that ends every UDP datagram.

pub const HEADER_LEN: usize = 16;
/// Low 10 bits of `flg_and_len`: total packet length, header included.
pub const LEN_MASK: u16 = 0x03ff;
/// Reliable: carries a `send_seq` that the receiver acknowledges.
pub const FLAG_RUDP: u16 = 0x8000;
/// `ack_seq` is valid (an acknowledgement rides along).
pub const FLAG_ACK: u16 = 0x4000;
/// Several reliable messages packed back to back in one datagram.
pub const FLAG_MULTI: u16 = 0x0800;
/// Set on everything the servers send (meaning unknown; receivers never test them).
pub const FLAGS_SERVER: u16 = 0x3000;

/// Datagram trailer: `0xba4766` protocol magic + version byte `0x10`, big-endian.
pub const TOKEN: u32 = 0xba47_6610;

/// Append the protocol token to a packet.
pub fn seal(mut packet: Vec<u8>) -> Vec<u8> {
    packet.extend_from_slice(&TOKEN.to_be_bytes());
    packet
}

/// Split a datagram into packet bytes and token version; `None` if the magic doesn't match.
pub fn unseal(datagram: &[u8]) -> Option<(&[u8], u8)> {
    let (packet, token) = datagram.split_last_chunk::<4>()?;
    let token = u32::from_be_bytes(*token);
    (token >> 8 == TOKEN >> 8).then_some((packet, token as u8))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Header {
    pub flg_and_len: u16,
    /// `(cont_seq << 8) | command`; `cont_seq` numbers the pieces of a split message.
    pub seq_and_command: u16,
    pub from_ip: u32,
    pub send_seq: u32,
    pub ack_seq: u32,
}

impl Header {
    pub fn parse(b: &[u8]) -> Option<Self> {
        let b: &[u8; HEADER_LEN] = b.get(..HEADER_LEN)?.try_into().ok()?;
        let u16_at = |i: usize| u16::from_be_bytes([b[i], b[i + 1]]);
        let u32_at = |i: usize| u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        Some(Self {
            flg_and_len: u16_at(0),
            seq_and_command: u16_at(2),
            from_ip: u32_at(4),
            send_seq: u32_at(8),
            ack_seq: u32_at(12),
        })
    }

    pub fn to_bytes(&self) -> [u8; HEADER_LEN] {
        let mut b = [0; HEADER_LEN];
        b[0..2].copy_from_slice(&self.flg_and_len.to_be_bytes());
        b[2..4].copy_from_slice(&self.seq_and_command.to_be_bytes());
        b[4..8].copy_from_slice(&self.from_ip.to_be_bytes());
        b[8..12].copy_from_slice(&self.send_seq.to_be_bytes());
        b[12..16].copy_from_slice(&self.ack_seq.to_be_bytes());
        b
    }

    /// Total packet length including this header.
    pub fn total_len(&self) -> usize {
        (self.flg_and_len & LEN_MASK) as usize
    }

    pub fn flags(&self) -> u16 {
        self.flg_and_len & !LEN_MASK
    }

    /// The daemons mask the command to 7 bits.
    pub fn command(&self) -> u8 {
        self.seq_and_command as u8 & 0x7f
    }

    pub fn cont_seq(&self) -> u8 {
        (self.seq_and_command >> 8) as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_fields() {
        // Shape of Cherubim's login reply: flags 0xb000, 0x148-byte encrypted body, command 0x2d.
        let h = Header {
            flg_and_len: 0xb000 | (0x148 + HEADER_LEN as u16),
            seq_and_command: 0x2d,
            from_ip: 0xc0a8_1408,
            send_seq: 7,
            ack_seq: 9,
        };
        let b = h.to_bytes();
        assert_eq!(&b[..8], &[0xb1, 0x58, 0x00, 0x2d, 192, 168, 20, 8]);
        assert_eq!(Header::parse(&b), Some(h));
        assert_eq!(h.total_len(), 0x158);
        assert_eq!(h.flags(), 0xb000);
        assert_eq!(h.command(), 0x2d);
        assert_eq!(Header::parse(&b[..15]), None);
        assert_eq!(
            Header {
                seq_and_command: 0x03ad,
                ..h
            }
            .command(),
            0x2d
        );
        assert_eq!(
            Header {
                seq_and_command: 0x03ad,
                ..h
            }
            .cont_seq(),
            3
        );
    }

    #[test]
    fn token_framing() {
        let d = seal(vec![1, 2, 3]);
        assert_eq!(d, [1, 2, 3, 0xba, 0x47, 0x66, 0x10]);
        assert_eq!(unseal(&d), Some((&[1u8, 2, 3][..], 0x10)));
        assert_eq!(unseal(&[0xba, 0x47, 0x66, 0x11]), Some((&[][..], 0x11)));
        assert_eq!(unseal(&[0, 0xba, 0x47, 0x67, 0x10]), None);
        assert_eq!(unseal(&[0x47, 0x66, 0x10]), None);
    }
}
