# ANGEL protocol notes

Everything here was worked out from the behaviour of the original daemons. All integers are big-endian on the wire unless noted.

## Datagram

```
+----------------------+-----------------+------------------+
| header (16 bytes)    | body            | token (4 bytes)  |
+----------------------+-----------------+------------------+
```

The **token** ends every UDP datagram: `0xba4766` magic plus a version byte, `0x10`. Receivers check only the top 24 bits and drop anything else.

### Header (`angelMessage_t`)

| Offset | Field | Notes |
|---|---|---|
| 0x0 | `FlgAndLen` u16 | flags in the top 6 bits; low 10 bits = header + body length (the token is not counted) |
| 0x2 | `SeqAndCommand` u16 | `(ContSeq << 8) \| Command`. Receivers mask the command to 7 bits. |
| 0x4 | `FromIPAddr` u32 | sender's IP. In pure ACKs, the client's bootstrap port number. |
| 0x8 | `SendSeq` u32 | reliable sequence number |
| 0xc | `AckSeq` u32 | valid when flag `0x4000` is set |

### Flags

| Bit | Meaning |
|---|---|
| `0x8000` | Reliable. The receiver ACKs this packet's `SendSeq`. |
| `0x4000` | `AckSeq` carries an acknowledgement. It can ride on any packet. |
| `0x2000`, `0x1000` | Always set by the servers (`0xb000` reliable, `0x3000` plain, `0x6010` pure ACK). No receiver tests them. |
| `0x0800` | Multi-packet: several reliable messages back to back in one datagram |

## Reliable UDP

- **Windows:** each side keeps a 16-slot send window and a 16-slot receive window. Sequence numbers start at 0 for every session.
- **ACKs:** every reliable packet that lands in the receive window, or that was already delivered, is ACKed individually with its `SendSeq`. ACKs are not cumulative.
- **Pure ACK:** a pure ACK is a header-only packet: `FlgAndLen = 0x6010`, command 0.
- **Delivery:** messages are delivered strictly in order.
- **Retransmit wait:** `max(150, Delay + (len + perf + 0x397) / len + 0x37c)` ms.
  - `len` is the packet length.
  - `perf` is the client's declared speed.
  - `Delay` starts at 3 × the smoothed round-trip time (clamped to 80–300 ms), and grows by 200 ms per retry.
- **Give up:** after 5 transmissions the peer is dropped.
- **Idle timeout:** a peer that is silent for 10 s is dropped.

## Cherubim (login), UDP 30010

1. **Request.** The cabinet sends command `0x2c`, plain (not reliable), with a 0x78-byte body:

   | Offset | Field |
   |---|---|
   | 0x00 | `LoginName` char[40] |
   | 0x28 | `UniqName` char[60] |
   | 0x64 | `GameClass` i32 |
   | 0x68 | `Service` |
   | 0x6c | `ClientIPAddr` |
   | 0x70 | `ClientPort` |
   | 0x74 | `Speed` u32 (the low 16 bits become `perf`) |

2. **Per-client port.** Cherubim binds a per-client UDP port, counting up from 30051 (the "bootstrap port").

3. **Reply.** It answers **from port 30010** with command `0x2d`, flags `0xb000`, `SendSeq` 0. The body is a 0x144-byte struct, Blowfish-encrypted (see below):

   | Offset | Field |
   |---|---|
   | 0x000 | `UserName` char[40] |
   | 0x028 | KICS IP (4 bytes, wire order) |
   | 0x02c | KICS port u32 = 30050 |
   | 0x030 | bootstrap port u32 |
   | 0x034 | token size u32 = 0x70 |
   | 0x038 | `AgeFlg` i32 (0x17 if a registered user is under 14) |
   | 0x03c | KICS token (0x70 encrypted bytes, rest of 256 zero) |
   | 0x13c | Dominions IP |
   | 0x140 | Dominions port u32 = 30030 |

   - **Encryption key:** the user's password, or the global `PASS` for unknown users and users whose password is `*`.
   - **`ON` (GUMS) path:** the password is cut to 16 bytes. Then, because the original copies it into a `char[16]` with no terminator, the key continues into the following `AgeFlg` field. In practice, a 16+ byte password of an under-14 user gets a trailing `0x17` byte.

4. **KICS token.** The token is 0x6c bytes: `KICSTokenName` char[40], `UniqName` char[60], `0x009a2112` (u32 LE), `0x01344224` (u32 LE). It is encrypted with the token name as the key.

5. **Retransmit.** The reply is retransmitted on the timer above, 5 times in all. Cherubim never reads the cabinet's ACKs: cabinet ports aren't polled, and ACKs sent to 30010 are dropped as "illegal command 0".

**Refusals.** An unregistered name with `BNUM` (default 3) or more numerals is refused with command `0x2e`, body `[bootstrap port u32][0x16 u32]`. Numerals count ASCII digits, plus EUC-JP fullwidth digits and the kanji `一二三四五六七八九零十百千万`.

**Ignored requests:**
- an unknown game class;
- a login from an IP:port that is already logged in.

**Echo.** Command `0x40` is answered once, with flags `0x3000`. The body is the first 8 request bytes followed by the server's time (`tv_sec`, `tv_usec`).

**Finding the server.** The cabinet finds Cherubim by DNS (`cherubim.questofd.net`) or by a remembered IP, then logs in to Virtues (KICS) and Dominions with what Cherubim returned.

## Config files (`.angel_*`)

- A line ends at `\n` or `\r`; `;` starts a comment.
- Every byte ≤ 0x20 and every `"` is removed, even inside values.
- The key is everything before the first `=`. Daemons dispatch on its first 4 bytes.

Cherubim keys:

| Key | Value |
|---|---|
| `PASS` | global password |
| `DOMS` | Dominions IP |
| `GSMA` | Seraphim IP |
| `KICS` | `class:ip:token:ON\|OFF`. Prepended to a list, so the *last* entry for a class wins. |
| `USER` | `name:password:age`. Password `*` means use the global one; age defaults to 1000. |
| `BNUM` | numeral limit |
| `BADN` | bad-word file |
| `MEMS` | memory sizes |
