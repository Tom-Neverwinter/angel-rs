//! TCP 80 on the server IP. The cabinet calls an HTTP server there that is not
//! rebuilt yet; until it is, each request is logged so its shape can be read.

use std::io::Read;
use std::net::TcpListener;
use std::time::Duration;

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

pub fn serve(listener: TcpListener) {
    for conn in listener.incoming() {
        let Ok(mut s) = conn else { continue };
        let peer = s.peer_addr().map(|p| p.to_string()).unwrap_or_default();
        let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
        let mut buf = [0u8; 4096];
        let n = s.read(&mut buf).unwrap_or(0);
        // shortcut: no answer yet, the connection is closed; reply once the requests are known.
        eprintln!("http: {peer} asked: {}", describe(&buf[..n]));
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
}
