# angel-rs

A clean Rust reimplementation of **A.N.G.E.L.**, SEGA-AM2's in-store network server stack from the mid-2000s, aimed first at reviving **Quest of D** (Sega Chihiro, 2004) local co-op.

Each Quest of D arcade had a small Linux server. The cabinets logged in to it, got matched, and ran co-op dungeons through it. Those servers are long gone. This project rebuilds them so the game can be played on emulated or real hardware.

**Status: early.** The wire layer and the login server (Cherubim) work and are tested over real UDP. Not yet tested against a real or emulated cabinet.

## Running Cherubim

Write a `.angel_cherubim` config (format in [docs/protocol.md](docs/protocol.md#config-files-angel_)), then:

```sh
cargo run --release -p cherubim -- --ip <this machine's LAN IP> --config .angel_cherubim
```

It also answers DNS on UDP 53, giving its own address for every name, because the cabinet looks
the server up as `cherubim.questofd.net`. With the emulator's store LAN (`chihiro.link.store_lan`),
this machine is `192.168.20.8` to the game: pass that as `--ip`.

It listens on UDP 30010. Point the cabinet's `cherubim.questofd.net` lookup at this machine.

Or use the launcher: double-click `launcher/angel_launcher.pyw` (Python 3, nothing to install). Point it at xemu Chihiro, your decrypted game image and your config once, then press **Play** to start the server and the emulator together and watch both logs.

Its **Cards** tab manages Quest of D's cards per player: the cards you own (from booster packs, and from the
cabinet's payouts after a game) and the deck of up to 35 on the emulated deck reader. Point Settings at your
own `project_d.xbe` and press *Build card list*; the list is read from your copy of the game and never shipped.

Its **IC card** tab edits a player's saved IC card (the emulator's card file): character name, uses left,
gold, rank and rank points. The card's encryption keys are read from your own `project_d.xbe`; each save keeps
the old file as a `.bak`. Level and EXP are not on the card.

## Layout

| Path | What |
|---|---|
| `angel-proto/` | Shared wire pieces: the packet header and token, ANGEL's Blowfish "cript", and the `.angel_*` config reader |
| `cherubim/` | The login / bootstrap server |
| `launcher/` | One-window launcher for the server + xemu Chihiro |
| `docs/protocol.md` | Everything known about the protocol so far |
| `docs/cabinet.md` | Running Quest of D against it: test mode, the dispenser, the network start-up and the game-server protocol |
| `tools/` | Python helpers for working with your own dump (see below) |

## Roadmap

1. `angel-proto`: header, crypto, config ✅
2. **Cherubim**: login / bootstrap ✅ (Seraphim link and bad-word filter still to do)
3. **Ofanim**, **Seraphim**, **Dominions**: game-server launcher, routing, matchmaking
4. **PrjdGameServer**: the co-op dungeon instance
5. **Virtues**: lobby, rooms, chat

| Original daemon | Role (from the original config files) |
|---|---|
| Cherubim | Login. Hands the client the KICS and Dominions addresses. |
| Seraphim | Routing between the daemons |
| Dominions | Matchmaking |
| Ofanim | Launches game servers per game class |
| Virtues | Lobby, rooms, text chat |
| PrjdGameServer | One co-op dungeon session |

## Protocol notes

See [docs/protocol.md](docs/protocol.md).

## What is *not* in this repo

No SEGA code, binaries, keys, game data or decompiled output. Everything here is written from scratch. To follow along you need your own legally obtained dump. With it, the tools let you:

```sh
# list / extract an install disc (2048-byte-sector image from `chdman extractcd`)
python tools/iso_extract.py disc.bin out/
# decrypt a Net-DIMM image (e.g. DATA/PRJD.IMG) with the game's PIC key
python tools/decrypt_img.py disc.bin <lba> <size> key.pic image.img
# list / extract the FATX filesystem inside
python tools/fatx_extract.py image.img fs/
# dump struct / function layouts from an ELF's DWARF debug info
python tools/dwarf_dump.py SomeDaemon SomeDaemon.h
```

`decrypt_img.py` needs `pycryptodome` and `numpy`. `dwarf_dump.py` needs `pyelftools`.

## License

MIT. SEGA, Quest of D and A.N.G.E.L. are trademarks of their respective owners. This project is not affiliated with or endorsed by SEGA.
