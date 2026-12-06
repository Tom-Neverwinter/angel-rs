//! Seat status ("VACANT") between a store's cabinets, kept by the store server.
//!
//! Each cabinet in SATELLITE mode posts `/cgi-bin/upload.cgi` (`command=VACANT_ST_START_A|B|C`,
//! `VACANT_ST_GAME`, `VACANT_ST_END`) with its `satellite_id`, `status` (`ON` seated, `GAME` in a
//! dungeon, `OFF` free) and its player: `job`, `dani`, `MultiplayType`, `character_name`,
//! `guild_name`, `guild_emblem`, `floor_level`, `floor_class`, `stage_id`. The reply body is not read.
//!
//! A cabinet in LIVE mode (the store's monitor screen) posts `/cgi-bin/download.cgi` with
//! `command=VACANT_LV&request_id=<n>` about every 10 s and shows every seat from the reply:
//! `command=VACANT_LV&request_id=<n>&n_satellites=12` then `<key><seat>=<value>` for each seat
//! seen (seats 1..12). The game keeps at most 128 pairs of a reply. Both directions are plain
//! forms (no `Pragma: DFI`); values stay %-encoded as the cabinets sent them.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

pub const SEATS: u32 = 12;
/// The per-seat keys a monitor reads (`level` is in the game's list but never read: left out to
/// stay under the 128-pair limit).
const KEYS: [&str; 10] = [
    "status", "MultiplayType", "job", "dani", "character_name", "guild_name", "guild_emblem",
    "stage_id", "floor_level", "floor_class",
];

static SEATS_SEEN: Mutex<BTreeMap<u32, HashMap<String, String>>> = Mutex::new(BTreeMap::new());

/// Record one cabinet's upload; false if it is not a seat status.
pub fn upload(fields: &HashMap<String, String>) -> bool {
    let seat = fields.get("satellite_id").and_then(|v| v.parse::<u32>().ok());
    let (Some(seat), Some(true)) = (seat, fields.get("command").map(|c| c.starts_with("VACANT_ST_"))) else {
        return false;
    };
    if !(1..=SEATS).contains(&seat) {
        return false;
    }
    SEATS_SEEN.lock().unwrap().insert(seat, fields.clone());
    true
}

/// The monitor's reply to `VACANT_LV`, or None for another command.
pub fn download(fields: &HashMap<String, String>) -> Option<String> {
    if fields.get("command")? != "VACANT_LV" {
        return None;
    }
    let id: i64 = fields.get("request_id")?.parse().ok()?;
    let mut r = format!("command=VACANT_LV&request_id={id}&n_satellites={SEATS}");
    for (seat, f) in SEATS_SEEN.lock().unwrap().iter() {
        for k in KEYS {
            // A seat's END upload carries only its status: the rest reads as empty.
            let none = if k.ends_with("_name") { "NODATA" } else { "-1" };
            r += &format!("&{k}{seat}={}", f.get(k).map_or(none, |v| v.as_str()));
        }
    }
    Some(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(s: &str) -> HashMap<String, String> {
        crate::netdata::parse_body(s.as_bytes(), false).unwrap()
    }

    #[test]
    fn a_monitor_sees_the_seats_uploaded() {
        assert!(!upload(&form("command=NetDataInitRequest&satellite_id=1")));
        assert!(!upload(&form("command=VACANT_ST_END&satellite_id=13&status=OFF")));
        assert!(upload(&form(
            "command=VACANT_ST_GAME&request_id=0&satellite_id=3&status=GAME&job=1&dani=4&MultiplayType=0\
             &character_name=%82%A0&guild_name=NODATA&guild_emblem=-1&floor_level=2&floor_class=1&stage_id=5"
        )));
        assert!(upload(&form("command=VACANT_ST_END&request_id=0&satellite_id=2&status=OFF")));
        assert!(download(&form("command=VACANT_XX&request_id=1")).is_none());
        let r = download(&form("command=VACANT_LV&request_id=77")).unwrap();
        assert!(r.starts_with("command=VACANT_LV&request_id=77&n_satellites=12&status2=OFF&"), "{r}");
        assert!(r.contains("&character_name2=NODATA&job2=-1") || r.contains("&job2=-1&"), "{r}");
        assert!(r.contains("&status3=GAME&MultiplayType3=0&job3=1&dani3=4&character_name3=%82%A0&"), "{r}");
        assert!(r.ends_with("&floor_class3=1"), "{r}");
        assert!(r.matches('&').count() + 1 <= 128);
    }
}
