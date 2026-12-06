//! The 16-byte header in front of every ANGEL packet (`angelMessage_t`), big-endian on the wire.

pub const HEADER_LEN: usize = 16;
/// Low 10 bits of `flg_and_len`: total packet length, header included.
pub const LEN_MASK: u16 = 0x03ff;
/// Set when the packet travels over the reliable-UDP window.
pub const FLAG_RUDP: u16 = 0x8000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Header {
    pub flg_and_len: u16,
    /// Low byte is the command number; the high byte's use isn't pinned down yet.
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

    pub fn command(&self) -> u8 {
        self.seq_and_command as u8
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
    }
}
