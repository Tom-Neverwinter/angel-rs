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
| GAME ASSIGNMENTS, CLOSE SETTING | Operator settings |
| IC R/W TEST, DECK READER TEST, DECK READER BASIC TEST | Card devices |
| ANALOG STICK / TOUCH PANEL ADJUSTMENT | Calibration |
| NETWORK TEST | Network |
| BOOKKEEPING | Play and payout counters |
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

**Known issue:** INPUT TEST shows all four sensors off in the emulator, so the
banner is still shown; being tracked in the emulator.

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
| `NetDataVerifyRequest`, `NetDataStartRequest`, `NetDataEndRequest` | player card fields | Around a game (not answered yet) |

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

The game also posts `command=VACANT_ST_END&…` to `/cgi-bin/upload.cgi`
(seat-free status between cabinets); not answered yet.

## Logs

The launcher keeps the server's log at `%APPDATA%\angel-launcher\server.log`,
each line stamped with the local date and time, and every game request shown
decoded. xemu writes `xemu.log` beside its executable.
