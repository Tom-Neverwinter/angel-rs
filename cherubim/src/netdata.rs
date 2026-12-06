//! The game's own HTTP requests to its server ("NetData…Request"), answered
//! locally. A request is a `key=value&…` form, packed (zlib, then base64)
//! when it carries `Pragma: DFI`. A reply is the same kind of form, sent
//! plain: the game unpacks only replies that say `Pragma: DFI`.
//!
//! Every reply starts `command=<name>Response&request_id=<echoed>&status=0
//! &init_count=…&flag=0`; the game drops a reply whose command, request_id
//! or status (0 = ok) does not match. Lists end each item with `d`; an
//! empty name is `NODATA`.

use std::collections::HashMap;
use std::net::Ipv4Addr;

/// Rows in a ranking reply.
const RANK_ROWS: usize = 20;

pub fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let mut bits = 0u32;
    let mut n = 0;
    let mut out = vec![];
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\r' | b'\n' | b' ' => continue,
            _ => return None,
        };
        bits = bits << 6 | v as u32;
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
        }
    }
    Some(out)
}

fn url_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        let hex = b.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        match (b[i], hex) {
            (b'%', Some(v)) => {
                out.push(v);
                i += 2;
            }
            (b'+', _) => out.push(b' '),
            (c, _) => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The fields of a request body; `dfi` when its headers said `Pragma: DFI`.
pub fn parse_body(body: &[u8], dfi: bool) -> Option<HashMap<String, String>> {
    let plain = if dfi {
        let packed = base64_decode(std::str::from_utf8(body).ok()?)?;
        miniz_oxide::inflate::decompress_to_vec_zlib(&packed).ok()?
    } else {
        body.to_vec()
    };
    let text = String::from_utf8_lossy(&plain);
    Some(
        text.split('&')
            .filter_map(|kv| kv.split_once('='))
            .map(|(k, v)| (k.to_string(), url_decode(v)))
            .collect(),
    )
}

/// The reply body for a request, or None for a command not answered yet.
pub fn reply(req: &HashMap<String, String>, cherubim: Ipv4Addr) -> Option<String> {
    let command = req.get("command")?;
    let name = command.strip_suffix("Request")?;
    let id: i64 = req.get("request_id")?.parse().ok()?;
    let list = |item: &str| item.repeat(RANK_ROWS);
    let extra = match name {
        "NetDataInit" => format!("&place_name=NODATA&prefecture=NODATA&cherubim_ip={cherubim}"),
        "NetDataAttend" => "&statistics_avg=0.0d0.0d0.0d0.0d0.0d0.0d0.0d\
                            &statistics_stddev=0.0d0.0d0.0d0.0d0.0d0.0d0.0d"
            .to_string(),
        "NetDataNews" => "&news=NODATA".to_string(),
        "NetDataDanirank" => format!(
            "&r_rank={z}&r_dani={z}&r_dani_point={z}&r_character_name={n}&r_job={z}\
             &r_guild_id={z}&r_guild_name={n}&r_guild_emblem={z}",
            z = list("0d"),
            n = list("NODATAd")
        ),
        // shortcut: player-card commands (Verify/Start/End) not answered yet; add when the game sends them.
        _ => return None,
    };
    Some(format!("command={name}Response&request_id={id}&status=0&init_count=1&flag=0{extra}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(s: &str) -> HashMap<String, String> {
        parse_body(s.as_bytes(), false).unwrap()
    }

    #[test]
    fn unpacks_a_dfi_body() {
        // base64(zlib.compress(b"command=NetDataNewsRequest&request_id=99&flag=0", 9)) from
        // Python, with a line break, as the game wraps its base64.
        let f = parse_body(b"eNpLzs/NTcxLsfVLLXFJ
LEn0Sy0vDkotLE0tLlErgtDxmSm2lpZqaTmJ6bYGALOIEXs=", true).unwrap();
        assert_eq!((f["command"].as_str(), f["request_id"].as_str()), ("NetDataNewsRequest", "99"));
        let packed = crate::http::base64(&crate::http::zlib_stored(b"command=X&request_id=7&name=a%20b"));
        let f = parse_body(packed.as_bytes(), true).unwrap();
        assert_eq!(f["command"], "X");
        assert_eq!(f["request_id"], "7");
        assert_eq!(f["name"], "a b");
    }

    #[test]
    fn answers_init_with_the_server_ip() {
        let r = reply(&form("command=NetDataInitRequest&request_id=42"), Ipv4Addr::new(192, 168, 20, 8)).unwrap();
        assert!(r.starts_with("command=NetDataInitResponse&request_id=42&status=0&"), "{r}");
        assert!(r.contains("&cherubim_ip=192.168.20.8"), "{r}");
    }

    #[test]
    fn ranking_has_twenty_rows() {
        let r = reply(&form("command=NetDataDanirankRequest&request_id=1"), Ipv4Addr::LOCALHOST).unwrap();
        let names = r.split("&r_character_name=").nth(1).unwrap().split('&').next().unwrap();
        assert_eq!(names.matches("NODATAd").count(), 20);
    }

    #[test]
    fn unknown_commands_are_not_answered() {
        assert!(reply(&form("command=NetDataStartRequest&request_id=1"), Ipv4Addr::LOCALHOST).is_none());
        assert!(reply(&form("request_id=1"), Ipv4Addr::LOCALHOST).is_none());
    }
}
