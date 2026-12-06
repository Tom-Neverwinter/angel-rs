//! TCP 80 on the server IP. The cabinet's network board signs in here with an
//! ALL.Net PowerOn request; that is answered locally. Any other request is
//! logged so its shape can be read.
//!
//! PowerOn, as documented by the arcade-preservation community: an HTTP POST
//! of `key=value&...` fields; with `Pragma: DFI` the body is zlib-deflated then
//! base64-encoded, and the reply must come back the same way. The reply is the
//! same kind of field list ending in a newline; `stat=1` means signed in.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The request as one log line: its lines joined by " | ", other bytes as \xNN.
pub fn describe(req: &[u8]) -> String {
    let mut out = String::new();
    for &b in req {
        match b {
            b'\r' => {}
            b'\n' => out.push_str(" | "),
            0x20..=0x7E => out.push(b as char),
            _ => out.push_str(&format!("\\x{b:02X}")),
        }
    }
    out.trim_end_matches(" | ").to_string()
}

/// zlib format with stored (uncompressed) blocks: valid for any inflater.
pub fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let mut chunks = data.chunks(0xFFFF).peekable();
    if chunks.peek().is_none() {
        out.extend([1, 0, 0, 0xFF, 0xFF]);
    }
    while let Some(c) = chunks.next() {
        let len = c.len() as u16;
        out.push(chunks.peek().is_none() as u8);
        out.extend(len.to_le_bytes());
        out.extend((!len).to_le_bytes());
        out.extend(c);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    out.extend(((b << 16) | a).to_be_bytes());
    out
}

pub fn base64(data: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= c.len() { T[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

/// (year, month, day, hour, minute, second) of a Unix time.
pub fn civil(secs: u64) -> (u64, u64, u64, u64, u64, u64) {
    let (days, rem) = (secs / 86400, secs % 86400);
    // Howard Hinnant's days-to-civil, for days since 1970-01-01.
    let z = days + 719468;
    let (era, doe) = (z / 146097, z % 146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + (month <= 2) as u64;
    (year, month, day, rem / 3600, rem / 60 % 60, rem % 60)
}

/// The PowerOn answer: signed in, at a made-up location, with Japan's clock.
pub fn power_on_reply(server_ip: Ipv4Addr, now: SystemTime) -> String {
    let jst = now.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() + 9 * 3600;
    let (y, mo, d, h, mi, s) = civil(jst);
    format!(
        "stat=1&uri=http://{server_ip}/&host={server_ip}&place_id=123&name=angel-rs&nickname=angel-rs\
         &region0=1&region_name0=W&region_name1=X&region_name2=Y&region_name3=Z&setting=1\
         &year={y}&month={mo}&day={d}&hour={h}&minute={mi}&second={s}\n"
    )
}

fn read_request(s: &mut TcpStream) -> Vec<u8> {
    let mut req = vec![];
    let mut buf = [0u8; 4096];
    while let Ok(n) = s.read(&mut buf) {
        if n == 0 {
            break;
        }
        req.extend(&buf[..n]);
        // Done once the headers and Content-Length bytes of body are in.
        if let Some(end) = req.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&req[..end]).to_ascii_lowercase();
            let len = head
                .lines()
                .find_map(|l| l.strip_prefix("content-length:"))
                .and_then(|v| v.trim().parse::<usize>().ok())
                .unwrap_or(0);
            if req.len() >= end + 4 + len {
                break;
            }
        }
        if req.len() > 64 * 1024 {
            break;
        }
    }
    req
}

/// The game's own server requests: decoded, logged and, when known, answered.
fn answer_game(s: &mut TcpStream, req: &[u8], dfi: bool, server_ip: Ipv4Addr) {
    let body = req.windows(4).position(|w| w == b"\r\n\r\n").map_or(&req[..0], |e| &req[e + 4..]);
    let Some(fields) = crate::netdata::parse_body(body, dfi) else {
        crate::log!("http: game request body did not unpack");
        return;
    };
    let mut shown: Vec<_> = fields.iter().map(|(k, v)| format!("{k}={v}")).collect();
    shown.sort();
    crate::log!("http: game request: {}", shown.join(" "));
    let Some(reply) = crate::netdata::reply(&fields, server_ip) else {
        crate::log!("http: no answer for this command yet");
        return;
    };
    let bytes = crate::netdata::to_bytes(&reply);
    let head = format!(
        "HTTP/1.0 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        bytes.len()
    );
    let _ = s.write_all(head.as_bytes()).and_then(|_| s.write_all(&bytes));
    crate::log!("http: answered: {reply}");
}

/// Seat status between the store's cabinets: uploads are kept, a monitor's download gets them all.
fn answer_seats(s: &mut TcpStream, req: &[u8]) {
    let body = req.windows(4).position(|w| w == b"\r\n\r\n").map_or(&req[..0], |e| &req[e + 4..]);
    let Some(fields) = crate::netdata::parse_body(body, false) else { return };
    let reply = if req.starts_with(b"POST /cgi-bin/upload.cgi") {
        if !crate::vacant::upload(&fields) {
            crate::log!("http: upload.cgi: not a seat status");
        }
        String::new()
    } else {
        let Some(r) = crate::vacant::download(&fields) else {
            crate::log!("http: download.cgi: no answer for this command yet");
            return;
        };
        crate::log!("http: answered seats: {r}");
        r
    };
    let bytes = crate::netdata::to_bytes(&reply);
    let head = format!(
        "HTTP/1.0 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        bytes.len()
    );
    let _ = s.write_all(head.as_bytes()).and_then(|_| s.write_all(&bytes));
}

pub fn serve(listener: TcpListener, server_ip: Ipv4Addr) {
    for conn in listener.incoming() {
        let Ok(mut s) = conn else { continue };
        let peer = s.peer_addr().map(|p| p.to_string()).unwrap_or_default();
        let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
        let req = read_request(&mut s);
        crate::log!("http: {peer} asked: {}", describe(&req));
        let dfi = String::from_utf8_lossy(&req).to_ascii_lowercase().contains("pragma: dfi");
        if req.starts_with(b"POST / ") {
            answer_game(&mut s, &req, dfi, server_ip);
            continue;
        }
        if req.starts_with(b"POST /cgi-bin/upload.cgi") || req.starts_with(b"POST /cgi-bin/download.cgi") {
            answer_seats(&mut s, &req);
            continue;
        }
        if !req.starts_with(b"POST /sys/servlet/PowerOn") {
            // shortcut: other requests (billing) get no answer yet; reply once their shape is known.
            continue;
        }
        let reply = power_on_reply(server_ip, SystemTime::now());
        let body = if dfi { base64(&zlib_stored(reply.as_bytes())) } else { reply.clone() };
        let head = format!(
            "HTTP/1.0 200 OK\r\nContent-Type: text/plain\r\n{}Content-Length: {}\r\nConnection: close\r\n\r\n",
            if dfi { "Pragma: DFI\r\n" } else { "" },
            body.len()
        );
        let _ = s.write_all(head.as_bytes()).and_then(|_| s.write_all(body.as_bytes()));
        crate::log!("http: answered PowerOn: {}", reply.trim_end());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_on_one_line() {
        assert_eq!(
            describe(b"GET /cgi-bin/x HTTP/1.0\r\nHost: a\r\n\r\n\x01"),
            "GET /cgi-bin/x HTTP/1.0 | Host: a |  | \\x01"
        );
    }

    #[test]
    fn zlib_and_base64_known_values() {
        // zlib.compress(b"", 0) and zlib.compress(b"a", 0) in Python.
        assert_eq!(zlib_stored(b""), [0x78, 1, 1, 0, 0, 0xFF, 0xFF, 0, 0, 0, 1]);
        assert_eq!(zlib_stored(b"a"), [0x78, 1, 1, 1, 0, 0xFE, 0xFF, b'a', 0, 0x62, 0, 0x62]);
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
    }

    #[test]
    fn dates() {
        assert_eq!(civil(0), (1970, 1, 1, 0, 0, 0));
        assert_eq!(civil(951_782_400), (2000, 2, 29, 0, 0, 0));
        assert_eq!(civil(1_798_675_200 + 3661), (2026, 12, 31, 1, 1, 1));
    }

    #[test]
    fn power_on_signs_in() {
        let r = power_on_reply(Ipv4Addr::new(192, 168, 20, 8), UNIX_EPOCH);
        assert!(r.starts_with("stat=1&"), "{r}");
        assert!(r.contains("&year=1970&month=1&day=1&hour=9&") && r.ends_with('\n'), "{r}");
    }
}
