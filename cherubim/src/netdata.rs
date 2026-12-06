//! The game's own HTTP requests to its server ("NetData…Request"), answered
//! locally. A request is a `key=value&…` form, packed (zlib, then base64)
//! when it carries `Pragma: DFI`. A reply is the same kind of form, sent
//! plain: the game unpacks only replies that say `Pragma: DFI`.
//!
//! Every reply starts `command=<name>Response&request_id=<echoed>&status=0
//! &init_count=…&flag=0`; the game drops a reply whose command, request_id
//! or status (0 = ok) does not match. Lists end each item with `d`; an
//! empty name is `NODATA`.
//!
//! Values are kept byte for byte (one char per byte, not URL-decoded): a
//! character name is Shift-JIS, and a reply that echoes it must send the
//! same bytes back (see `to_bytes`).

use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::OnceLock;

/// Players' profile texts (`pr`), shown to party members: a file of `<name>\t<text>` lines,
/// both Shift-JIS, read at each game start so edits apply at once. The game never sends a PR
/// and does not keep one on the card: the server is where it lives.
pub static PR_FILE: OnceLock<PathBuf> = OnceLock::new();
/// The longest PR the game shows: 15 full-width characters.
const PR_MAX: usize = 30;

/// The PR kept for a character (its name as the game's bytes), %-encoded, or NODATA.
fn pr_for(name: &[u8], file: &[u8]) -> String {
    let text = file.split(|&b| b == b'\n').find_map(|line| {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        let tab = line.iter().position(|&b| b == b'\t')?;
        (&line[..tab] == name).then(|| &line[tab + 1..])
    });
    match text {
        Some(t) if !t.is_empty() => t[..t.len().min(PR_MAX)].iter().map(|b| format!("%{b:02X}")).collect(),
        _ => "NODATA".to_string(),
    }
}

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

/// The fields of a request body; `dfi` when its headers said `Pragma: DFI`.
pub fn parse_body(body: &[u8], dfi: bool) -> Option<HashMap<String, String>> {
    let plain = if dfi {
        let packed = base64_decode(std::str::from_utf8(body).ok()?)?;
        miniz_oxide::inflate::decompress_to_vec_zlib(&packed).ok()?
    } else {
        body.to_vec()
    };
    let text: String = plain.iter().map(|&b| b as char).collect();
    Some(
        text.split('&')
            .filter_map(|kv| kv.split_once('='))
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
    )
}

/// A reply's bytes: each char one byte, as `parse_body` read them.
pub fn to_bytes(reply: &str) -> Vec<u8> {
    reply.chars().map(|c| c as u8).collect()
}

/// The card's D.NET mailbox and quest state, echoed: the server has nothing
/// new for it (no items or gold waiting, quests as the card has them).
fn sync_echo(req: &HashMap<String, String>) -> String {
    let get = |k: &str, none: &str| req.get(k).map_or(none, |v| v.as_str()).to_string();
    format!(
        "&db_send_item_id=-1d-1d-1d&db_send_item_sub=0d0d0d\
         &db_item_send_counter={}&db_item_receive_counter={}&db_send_gold_amount=0\
         &db_gold_send_counter={}&db_gold_receive_counter={}\
         &quest_status={}&quest_counter={}&quest_history_id={}&quest_id={}&quest_parameter={}\
         &quest_deadline={}&quest_prize_item_id={}&quest_prize_item_sub={}\
         &event_status={}&event_data={}",
        get("card_item_send_counter", "0"),
        get("card_item_receive_counter", "0"),
        get("card_gold_send_counter", "0"),
        get("card_gold_receive_counter", "0"),
        get("quest_status", "0"),
        get("quest_counter", "0"),
        get("quest_history_id", "0"),
        get("quest_id", "0"),
        get("quest_parameter", "0d0d0d"),
        get("quest_deadline", "0"),
        get("quest_prize_item_id", "0"),
        get("quest_prize_item_sub", "0"),
        get("event_status", "0"),
        get("event_data", "0"),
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
        // A card starting a game: its own name back and its PR; no D.NET user or guild (-1:
        // with an id the game would keep the name, NODATA and all, on the card).
        "NetDataStart" => format!(
            "&card_id={}&character_name={}&pr={}&my_place_id={}&user_id=-1&user_name=NODATA\
             &guild_name=NODATA&guild_id=-1&guild_emblem=-1&guild_chat=NODATA{}",
            req.get("card_id").map_or("0", |v| v.as_str()),
            req.get("character_name").map_or("NODATA", |v| v.as_str()),
            pr_for(
                &to_bytes(req.get("character_name").map_or("", |v| v.as_str())),
                &PR_FILE.get().and_then(|p| std::fs::read(p).ok()).unwrap_or_default()
            ),
            req.get("place_id").map_or("0", |v| v.as_str()),
            sync_echo(req)
        ),
        "NetDataEnd" => format!("&card_id={}{}", req.get("card_id").map_or("0", |v| v.as_str()), sync_echo(req)),
        // A card checked before a game: its id back, as the server knows it.
        "NetDataVerify" => format!("&card_id={}", req.get("card_id").map_or("0", |v| v.as_str())),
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
        assert_eq!(f["name"], "a%20b");
    }

    #[test]
    fn start_echoes_the_card_byte_for_byte() {
        // A Shift-JIS name (\x82\xa0 twice) and the card's mailbox counters.
        let body = b"command=NetDataStartRequest&request_id=5&card_id=0&character_name=\x82\xa0\x82\xa0\
                     &place_id=9&card_item_send_counter=8&quest_parameter=0d0d0d";
        let r = reply(&parse_body(body, false).unwrap(), Ipv4Addr::LOCALHOST).unwrap();
        let bytes = to_bytes(&r);
        assert!(bytes.windows(20).any(|w| w == b"character_name=\x82\xa0\x82\xa0&"), "{r}");
        assert!(r.starts_with("command=NetDataStartResponse&request_id=5&status=0&"), "{r}");
        assert!(r.contains("&db_item_send_counter=8&") && r.contains("&my_place_id=9&"), "{r}");
        assert!(r.contains("&db_send_item_id=-1d-1d-1d&") && r.ends_with("&event_data=0"), "{r}");
    }

    #[test]
    fn pr_is_looked_up_by_name() {
        let file = b"\x82\xa0\t\x82\xa2\x82\xa4\r\nother\t\nlong\t0123456789012345678901234567890123\n";
        assert_eq!(pr_for(b"\x82\xa0", file), "%82%A2%82%A4");
        assert_eq!(pr_for(b"other", file), "NODATA");
        assert_eq!(pr_for(b"nobody", file), "NODATA");
        assert_eq!(pr_for(b"long", file).len(), 3 * PR_MAX);
        let r = reply(&form("command=NetDataStartRequest&request_id=5&character_name=x"), Ipv4Addr::LOCALHOST).unwrap();
        assert!(r.contains("&pr=NODATA&") && r.contains("&user_id=-1&") && r.contains("&guild_id=-1&"), "{r}");
    }

    #[test]
    fn end_echoes_the_quest_state() {
        let r = reply(&form("command=NetDataEndRequest&request_id=3&quest_id=12&card_id=4"), Ipv4Addr::LOCALHOST).unwrap();
        assert!(r.starts_with("command=NetDataEndResponse&request_id=3&status=0&init_count=1&flag=0&card_id=4&"), "{r}");
        assert!(r.contains("&quest_id=12&"), "{r}");
    }

    #[test]
    fn verify_returns_the_card_id() {
        let r = reply(&form("command=NetDataVerifyRequest&request_id=8&card_id=0"), Ipv4Addr::LOCALHOST).unwrap();
        assert_eq!(r, "command=NetDataVerifyResponse&request_id=8&status=0&init_count=1&flag=0&card_id=0");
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
        assert!(reply(&form("command=NetDataFooRequest&request_id=1"), Ipv4Addr::LOCALHOST).is_none());
        assert!(reply(&form("request_id=1"), Ipv4Addr::LOCALHOST).is_none());
    }
}
