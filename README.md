# angel-rs

A clean Rust reimplementation of **A.N.G.E.L.**, SEGA-AM2's in-store network server stack from the mid-2000s, aimed first at reviving **Quest of D** (Sega Chihiro, 2004) local co-op.

Each Quest of D arcade had a small Linux server. The cabinets logged in to it, got matched, and ran co-op dungeons through it. Those servers are long gone. This project rebuilds them so the game can be played on emulated or real hardware.

**Status: early.** Only the shared wire layer exists so far. Nothing talks to a cabinet yet.

## Layout

| Path | What |
|---|---|
| `angel-proto/` | Shared wire pieces: the packet header, ANGEL's Blowfish "cript" and the `.angel_*` config reader |
| `tools/` | Python helpers for working with your own dump (see below) |

## Roadmap

1. `angel-proto`: header, crypto, config ✅
2. **Cherubim**: login / bootstrap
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

- **Header:** every packet starts with a 16-byte big-endian header: `FlgAndLen u16`, `SeqAndCommand u16`, `FromIPAddr u32`, `SendSeq u32`, `AckSeq u32`. The low 10 bits of `FlgAndLen` are the total length, header included. Bit `0x8000` marks the reliable-UDP window. The low byte of `SeqAndCommand` is the command.
- **Crypto:** standard Blowfish-ECB (standard P/S tables) over big-endian halves, zero-padded to 8-byte blocks.
  - Cherubim's login reply (command `0x2d`, a 0x144-byte struct) is encrypted with the user's password, or the global `PASS` if the user has none.
  - Inside it, the KICS token (0x6c bytes) is encrypted with the token name.
- **Ports:** the login reply points the client at KICS on port 30050 and Dominions on port 30030.
- **Config files:** read line by line.
  - `;` starts a comment.
  - All whitespace and `"` are dropped, even inside values.
  - `KEY=value`; daemons dispatch on the key's first 4 bytes.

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
