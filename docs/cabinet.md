# Running a Quest of D cabinet against angel-rs

Notes from bringing the game up in xemu Chihiro with angel-rs as its only network.
Everything here is observed behaviour and wire format, not code from the game.

## Emulator keys (xemu Chihiro defaults)

| Cabinet button | Key |
|---|---|
| Test (enter test mode / select) | `0` |
| Service (move down in menus) | `9` |
| Coin | `5` |
| Start | Enter |

Change them in xemu's settings (F1), Chihiro input, *System* tab. Menus move down
only and wrap from the last item to the first.

## Test mode

`0` opens the **System Menu** (the Chihiro's own). Its arrow starts on *EXIT*:
pressing `0` there restarts the game, startup checks included. Move with `9` to
**ENTER GAME TEST** and press `0` for the game's own menu.

The game first checks its devices and lists each as OK:
media board, touch panel, IC reader, deck reader, IO, network.

Game test menu:

| Item | Use |
|---|---|
| INPUT TEST | Live state of every switch: Test, Service, SW1/2, Start, Guard/Slide, Attack, View change, Use; the deck-reader door (DK DOOR), the IC-card inlet, and the four card-dispenser sensors (DS OUTLET, DS STANDBY, DS ERROR, DS EMPTY); analogue stick; touch panel |
| OUTPUT TEST | LED test, DISPENSER PAYOUT, DISPENSER RESET, IC R/W lock, deck reader door open, coin 1 inhibit |
| GAME ASSIGNMENTS | Start-up mode (default SATELLITE, satellite ID 1), advertise sound, free play |
| CLOSE SETTING | Opening hours (default: daily, 24 h) |
| IC R/W TEST, DECK READER TEST, DECK READER BASIC TEST | Card devices |
| CAMERA SETTING | Shutter times for the cabinet camera ("Checking Now..." with no camera) |
| FIRMWARE UPDATE | Shows the firmware version the game carries for a cabinet device and can flash it: leave alone |
| ANALOG STICK / TOUCH PANEL ADJUSTMENT | Calibration |
| NETWORK TEST | Checks four servers: nationwide game, in-house game, nationwide upload, in-house upload (ALIVE / DEAD) |
| BOOKKEEPING | 14 pages: coins and credits, play time, per-mode and per-dungeon totals, characters, billing and total cards paid out |
| BACKUP DATA CLEAR | Erases settings and bookkeeping: avoid unless you mean it |

## Card dispenser

After a game the cabinet pays out paper cards. The game watches four dispenser
sensors (named as in INPUT TEST):

| Sensor | Idle, ready | Card being paid out |
|---|---|---|
| DS STANDBY | on | on |
| DS OUTLET | on | off while the card passes the exit |
| DS ERROR | off | off |
| DS EMPTY | off | off |

If **DS STANDBY** stays off for a few seconds the game calls the dispenser
broken and shows a "card payout exit error, call staff" banner over the attract
and mode-select screens. Cards owed to a player are kept in backup memory and
paid out once the dispenser works again.

In xemu Chihiro the sensors are player 1's buttons 3–6 on the JVS I/O board, and
the dispenser motor is general-purpose output 2 (bank 0, mask `0x20`).

The game reads these sensors only from an I/O board reporting exactly 22
general-purpose outputs, as its own does; with any other count they all read
off and the banner shows. xemu Chihiro reports 22 for Quest of D.

## Network start-up, in order

The cabinet's network board and the game each talk to the store's server at
`192.168.20.8` (the PC, with the emulator's store LAN). angel-rs's `cherubim`
answers all of it.

1. **DNS** (UDP 53): every name resolves to the server.
2. **ALL.Net PowerOn** (network board, TCP 80, `POST /sys/servlet/PowerOn`,
   `Pragma: DFI`): the arcade sign-in. Answered `stat=1` with the server's
   address and the date and time. Without it the board refuses to go online.
3. **Billing** (network board, `POST /game.php`, encrypted `SDF=` body): not
   answered yet; the board logs a billing error and carries on.
4. **Game server** (the game, TCP 80, `POST /`): the `NetData` requests below.
5. **Cherubim login** (UDP 30010): the address comes from the Init reply.

### `Pragma: DFI`

A body with this header is zlib-compressed, then base64-encoded (with line
breaks). A reply is unpacked by the game only if it carries the same header, so
plain replies work too.

### NetData requests (game → server)

A `key=value&…` form. Every request has `command`, `protocol_version`,
`request_id`, `chihiro_serial`, `place_id`, `ver` and `flag`.

| Command | Extra fields | When |
|---|---|---|
| `NetDataInitRequest` | — | Start-up |
| `NetDataAttendRequest` | `bookkeep` (the cabinet's play and time counters, one per line) | Start-up |
| `NetDataDanirankRequest` | `zenkoku_or_tempo` (0 national, 1 store) | Rankings screen |
| `NetDataNewsRequest` | — | News screen |
| `NetDataStartRequest` | the IC card's `card_id`, `access_code`, `character_name` (Shift-JIS), its D.NET mailbox counters and quest/event state | A carded game starts |
| `NetDataEndRequest` | the same plus the game's results: gold, items, rank (`dani`), equipment, statistics | A carded game ends |
| `NetDataVerifyRequest` | the card's `card_id`, `access_code` and mailbox receive counters | A card is checked before a game |

### Replies (server → game)

Every reply starts

```
command=<Name>Response&request_id=<same as the request>&status=0&init_count=<n>&flag=0
```

and the game drops it unless `command` matches, `request_id` is echoed and
`status` is 0. Every listed field must be present. Lists end each item with
the letter `d` (`0d0d0d…`, `1.5d2.0d…`); an empty name is `NODATA`.

| Reply | Fields after the common ones |
|---|---|
| Init | `place_name`, `prefecture` (`NODATA` to skip), `cherubim_ip` (where the login server is) |
| Attend | `statistics_avg`, `statistics_stddev`: 7 numbers each |
| News | `news` |
| Danirank | 20 rows each of `r_rank`, `r_dani`, `r_dani_point`, `r_character_name`, `r_job`, `r_guild_id`, `r_guild_name`, `r_guild_emblem` |
| Start | `card_id`, `character_name`, `pr`, `my_place_id`, `user_id`, `user_name`, `guild_name`, `guild_id`, `guild_emblem`, `guild_chat`, then the sync block |
| End | `card_id`, then the sync block |
| Verify | `card_id` |

The sync block is the card's D.NET mailbox and quest state: `db_send_item_id` and
`db_send_item_sub` (3 items each), `db_item_send_counter`, `db_item_receive_counter`,
`db_send_gold_amount`, `db_gold_send_counter`, `db_gold_receive_counter`,
`quest_status`, `quest_counter`, `quest_history_id`, `quest_id`, `quest_parameter`
(3 items), `quest_deadline`, `quest_prize_item_id`, `quest_prize_item_sub`,
`event_status`, `event_data`. angel-rs echoes the card's own counters and state
back, with nothing waiting (no items, no gold). Without an answer the game says it
cannot reach D.NET and keeps the data on the card until it can.

Values are kept byte for byte: a character name is Shift-JIS, and the reply sends
the same bytes back.

In the Start reply, `user_id=-1` and `guild_id=-1` mean no D.NET user or guild:
with an id the game keeps the user or guild name on the card, `NODATA` included.

`pr` is the player's profile line, shown to party members: Shift-JIS, at most 15
full-width characters, %-encoded (so at most 90 bytes on the wire). The game never
sends it and does not keep it on the card; `NODATA` means none. angel-rs reads it per
character name from a file (`--pr`), which the launcher's IC card tab edits.

### Seat status between cabinets (`VACANT`)

Plain forms over HTTP to the store server, no `Pragma: DFI`. A cabinet's test menu
sets its start-up mode (SATELLITE, a player seat, or LIVE, a monitor screen) and
its satellite ID.

A SATELLITE posts `/cgi-bin/upload.cgi` with `command`, `request_id=0`,
`satellite_id` and `status`, and for a seated player `job`, `dani`,
`MultiplayType` (the play mode chosen), `character_name`, `guild_name`,
`guild_emblem`, `floor_level`, `floor_class`, `stage_id`:

| Command | When | `status` |
|---|---|---|
| `VACANT_ST_END` | Start-up and game end | `OFF` |
| `VACANT_ST_START_B` | Seated, no card | `ON` |
| `VACANT_ST_START_A` | Card read | `ON` |
| `VACANT_ST_START_C` | Mode select | `ON` |
| `VACANT_ST_GAME` | Each floor or stage | `GAME` |

The reply's body is not read. The `x-rd2-*` request headers are diagnostics (a
CRC-32 of the body and the previous request's sizes and timings); replies need none.

A LIVE cabinet posts `/cgi-bin/download.cgi` with `command=VACANT_LV&request_id=<n>`
about every 10 seconds and shows up to 12 seats from the reply:
`command=VACANT_LV&request_id=<n>&n_satellites=12`, then for each seat `i`
`status<i>` (`OFF` vacant, `ON` seated, `GAME` playing; absent = not shown) and
`MultiplayType<i>`, `job<i>`, `dani<i>`, `character_name<i>`, `guild_name<i>`,
`guild_emblem<i>`, `stage_id<i>`, `floor_level<i>`, `floor_class<i>`. The game keeps
at most 128 pairs of a reply. angel-rs keeps each seat's last upload and answers
with them. Matchmaking between seats does not use this.

## Known issues

- **NETWORK TEST**: with cherubim running, *nationwide game server* reads DEAD;
  the in-house game server and both upload servers read ALIVE.
- **Port 10775** on the store server: the game's version / update service. The
  game sends one command byte (1 = status, answered by 1 and a 32-byte block
  with a date; 2 and 3 set the update mode on the test menu's GAME VERSION
  CONFIG page, AUTO or DVD). Unanswered, the game waits about a minute at
  start-up and carries on.
- Billing (`/game.php`) has no reply yet.

## Logs

The launcher keeps the server's log at `%APPDATA%\angel-launcher\server.log`,
each line stamped with the local date and time, and every game request shown
decoded. xemu writes `xemu.log` beside its executable.
