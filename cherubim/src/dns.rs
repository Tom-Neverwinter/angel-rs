//! A one-answer name server. The cabinet finds Cherubim by name
//! (`cherubim.questofd.net`) and that domain is gone, so every IPv4 lookup
//! gets this server's address. Other query types get an empty answer.

use std::net::{Ipv4Addr, UdpSocket};

/// The reply to the DNS query `q`, every A record pointing at `ip`; `None`
/// for anything that is not a well-formed query with one question.
pub fn answer(q: &[u8], ip: Ipv4Addr) -> Option<Vec<u8>> {
    if q.len() < 12 || q[2] & 0x80 != 0 || q[4..6] != [0, 1] {
        return None;
    }
    // The question: labels up to the root, then type and class.
    let mut i = 12;
    loop {
        let n = *q.get(i)? as usize;
        if n == 0 {
            break;
        }
        if n & 0xC0 != 0 {
            return None; // no compression in a question
        }
        i += 1 + n;
    }
    let end = i + 5;
    let question = q.get(12..end)?;
    let is_a = question[question.len() - 4..] == [0, 1, 0, 1];

    let mut r = Vec::with_capacity(end + 16);
    r.extend_from_slice(&q[0..2]); // id
    r.extend_from_slice(&[0x80 | (q[2] & 0x01), 0x80]); // answer, recursion desired echoed, available
    r.extend_from_slice(&[0, 1, 0, is_a as u8, 0, 0, 0, 0]);
    r.extend_from_slice(question);
    if is_a {
        // name: pointer to the question; A, IN, TTL 60, 4 bytes
        r.extend_from_slice(&[0xC0, 0x0C, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4]);
        r.extend_from_slice(&ip.octets());
    }
    Some(r)
}

/// Answer queries on `sock` forever.
pub fn serve(sock: UdpSocket, ip: Ipv4Addr) {
    let mut buf = [0u8; 512];
    loop {
        let Ok((n, from)) = sock.recv_from(&mut buf) else {
            continue;
        };
        if let Some(r) = answer(&buf[..n], ip) {
            crate::log!("dns: {from} asked, answered {ip}");
            let _ = sock.send_to(&r, from);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // id 1234, RD, one question: cherubim.questofd.net A IN
    const QUERY: &[u8] = b"\x12\x34\x01\x00\x00\x01\x00\x00\x00\x00\x00\x00\
        \x08cherubim\x08questofd\x03net\x00\x00\x01\x00\x01";

    #[test]
    fn answers_a_with_our_address() {
        let r = answer(QUERY, Ipv4Addr::new(192, 168, 20, 8)).unwrap();
        assert_eq!(&r[0..4], b"\x12\x34\x81\x80");
        assert_eq!(&r[4..12], b"\x00\x01\x00\x01\x00\x00\x00\x00");
        assert_eq!(&r[12..QUERY.len()], &QUERY[12..]);
        assert_eq!(&r[r.len() - 6..], b"\x00\x04\xc0\xa8\x14\x08");
    }

    #[test]
    fn empty_answer_for_other_types_and_none_for_garbage() {
        let mut aaaa = QUERY.to_vec();
        let n = aaaa.len();
        aaaa[n - 3] = 28;
        let r = answer(&aaaa, Ipv4Addr::LOCALHOST).unwrap();
        assert_eq!(&r[6..8], b"\x00\x00");
        assert_eq!(r.len(), aaaa.len());
        assert!(answer(&QUERY[..20], Ipv4Addr::LOCALHOST).is_none());
        assert!(answer(b"\x00", Ipv4Addr::LOCALHOST).is_none());
    }
}
