"""Quest of D's player IC card (2048 bytes): read and edit its saved character.

Layout (card byte offsets; observed behaviour, nothing of the game is shipped here):
  0x00..0x3f   plain: the card's serial and header (never written by the game)
  0x40..0x397  triple-DES (EDE, ECB, three keys) when the u32 at 0x380 reads MARKER; the keys
               are read from the player's own project_d.xbe
  CRC-16/XMODEM, little-endian:  0x48 over 0x4a..0x53 (copy of 0x48..0x53 at 0x5c),
                                 0x68 over 0x6a..0x7b (copy at 0x384),
                                 0x7c over 0x7e..0x383 (includes the marker: set it first)
  The game restores a region from its copy when the CRC fails, so both are always written.

Level and EXP are not kept on the card: they last one game. Rank points are recounted from the
card's dungeon records after every game, and the rank then moves at most one step toward them.
"""
import shutil
import struct
import time
from pathlib import Path

from qod_cards import xbe_reader

SIZE = 0x800
SECURE = slice(0x40, 0x398)
MARKER = 0xDEADBEAF
KEY_VAS = (0x521E44, 0x521E4C, 0x521E54)  # project_d.xbe Ver. 1.01c
MAX_USES = 100
NAME_BYTES = 15  # 7 full-width characters

# name: (offset, struct format, low, high); the ranges are what the game's own screens offer
FIELDS = {
    "plays_used": (0x70, "<H", 0, MAX_USES - 1),
    "gold": (0xBC, "<I", 0, 99_999_999),
    "dani": (0x324, "<b", 0, 19),
    "dani_point": (0x320, "<I", 0, 32767),
    "sex": (0xAE, "<B", 0, 1),
    "job": (0xAF, "<B", 0, 2),  # 3 is a thief class the game never finished: its screen keeps it disabled
    "height": (0xB2, "<B", 0, 2),
    "build": (0xB3, "<B", 0, 2),
    "skin": (0xB0, "<B", 0, 2),
    "hairstyle": (0xB4, "<B", 0, 2),
    "hair_colour": (0xB1, "<B", 0, 2),
}
_STYLE = ["1", "2", "3"]
# Names for each value of a field with a fixed list (as the game's screens show them).
CHOICES = {
    "dani": [f"{n}級" for n in "十九八七六五四三二一"] + ["初段"] + [f"{n}段" for n in "二三四五六七八九十"],
    "sex": ["男性 male", "女性 female"],
    "job": ["戦士 Fighter", "僧侶 Priest", "魔法使い Wizard"],
    "height": _STYLE, "build": _STYLE, "skin": _STYLE, "hairstyle": _STYLE, "hair_colour": _STYLE,
}

# --- DES (FIPS 46-3), enough for the card's 0x358 bytes -------------------------------------
_IP = [58, 50, 42, 34, 26, 18, 10, 2, 60, 52, 44, 36, 28, 20, 12, 4, 62, 54, 46, 38, 30, 22, 14, 6,
       64, 56, 48, 40, 32, 24, 16, 8, 57, 49, 41, 33, 25, 17, 9, 1, 59, 51, 43, 35, 27, 19, 11, 3,
       61, 53, 45, 37, 29, 21, 13, 5, 63, 55, 47, 39, 31, 23, 15, 7]
_FP = [_IP.index(i) + 1 for i in range(1, 65)]
_E = [32, 1, 2, 3, 4, 5, 4, 5, 6, 7, 8, 9, 8, 9, 10, 11, 12, 13, 12, 13, 14, 15, 16, 17,
      16, 17, 18, 19, 20, 21, 20, 21, 22, 23, 24, 25, 24, 25, 26, 27, 28, 29, 28, 29, 30, 31, 32, 1]
_P = [16, 7, 20, 21, 29, 12, 28, 17, 1, 15, 23, 26, 5, 18, 31, 10,
      2, 8, 24, 14, 32, 27, 3, 9, 19, 13, 30, 6, 22, 11, 4, 25]
_PC1 = [57, 49, 41, 33, 25, 17, 9, 1, 58, 50, 42, 34, 26, 18, 10, 2, 59, 51, 43, 35, 27, 19, 11, 3,
        60, 52, 44, 36, 63, 55, 47, 39, 31, 23, 15, 7, 62, 54, 46, 38, 30, 22, 14, 6, 61, 53, 45, 37,
        29, 21, 13, 5, 28, 20, 12, 4]
_PC2 = [14, 17, 11, 24, 1, 5, 3, 28, 15, 6, 21, 10, 23, 19, 12, 4, 26, 8, 16, 7, 27, 20, 13, 2,
        41, 52, 31, 37, 47, 55, 30, 40, 51, 45, 33, 48, 44, 49, 39, 56, 34, 53, 46, 42, 50, 36, 29, 32]
_SHIFTS = [1, 1, 2, 2, 2, 2, 2, 2, 1, 2, 2, 2, 2, 2, 2, 1]
_S = [
    "e4d12fb83a6c5907 0f74e2d1a6cb9538 41e8d62bfc973a50 fc8249175b3ea06d",
    "f18e6b34972dc05a 3d47f28ec01a69b5 0e7ba4d158c6932f d8a13f42b67c05e9",
    "a09e63f51dc7b428 d709346a285ecbf1 d6498f30b12c5ae7 1ad069874fe3b52c",
    "7de3069a1285bc4f d8b56f03472c1ae9 a690cb7df13e5284 3f06a1d8945bc72e",
    "2c417ab6853fd0e9 eb2c47d150fa3986 421bad78f9c5630e b8c71e2d6f09a453",
    "c1af92680d34e75b af427c9561de0b38 9ef528c3704a1db6 432c95fabe17608d",
    "4b2ef08d3c975a61 d0b7491ae35c2f86 14bdc37eaf680592 6bd814a7950fe23c",
    "d2846fb1a93e50c7 1fd8a374c56b0e92 7b419ce206adf358 21e74a8dfc90356b",
]
_SBOX = [[[int(c, 16) for c in row] for row in s.split()] for s in _S]


def _perm(v, table, width):
    out = 0
    for p in table:
        out = out << 1 | (v >> (width - p)) & 1
    return out


def _subkeys(key):
    cd = _perm(int.from_bytes(key, "big"), _PC1, 64)
    c, d, keys = cd >> 28, cd & 0xFFFFFFF, []
    for s in _SHIFTS:
        c = (c << s | c >> (28 - s)) & 0xFFFFFFF
        d = (d << s | d >> (28 - s)) & 0xFFFFFFF
        keys.append(_perm(c << 28 | d, _PC2, 56))
    return keys


def _des(block, keys):
    v = _perm(int.from_bytes(block, "big"), _IP, 64)
    l, r = v >> 32, v & 0xFFFFFFFF
    for k in keys:
        x, f = _perm(r, _E, 32) ^ k, 0
        for i in range(8):
            six = x >> (42 - 6 * i) & 0x3F
            f = f << 4 | _SBOX[i][(six & 0x20) >> 4 | six & 1][six >> 1 & 0xF]
        l, r = r, l ^ _perm(f, _P, 32)
    return _perm(r << 32 | l, _FP, 64).to_bytes(8, "big")


def _ede(data, k1, k2, k3, decrypt):
    """OpenSSL DES_ecb3: encrypt E_k3(D_k2(E_k1(x))), decrypt the reverse."""
    e1, e2, e3 = (_subkeys(k) for k in (k1, k2, k3))
    steps = [e3[::-1], e2, e1[::-1]] if decrypt else [e1, e2[::-1], e3]
    out = bytearray()
    for i in range(0, len(data), 8):
        b = data[i:i + 8]
        for ks in steps:
            b = _des(b, ks)
        out += b
    return bytes(out)


def crc16(data):
    c = 0
    for x in data:
        c ^= x << 8
        for _ in range(8):
            c = ((c << 1) ^ 0x1021 if c & 0x8000 else c << 1) & 0xFFFF
    return c


def keys_from_xbe(xbe_path):
    read = xbe_reader(Path(xbe_path).read_bytes())
    return tuple(read(va, 8) for va in KEY_VAS)


class Card:
    """A card file decrypted in memory; `save` writes it back as the game would."""

    def __init__(self, path, keys):
        self.path, self.keys = Path(path), keys
        raw = self.path.read_bytes()
        if len(raw) != SIZE:
            raise ValueError(f"{self.path.name}: not a 2048-byte card")
        self.mtime = self.path.stat().st_mtime_ns
        self.raw = raw
        p = bytearray(raw)
        p[SECURE] = _ede(raw[SECURE], *keys, decrypt=True)
        if struct.unpack_from("<I", p, 0x380)[0] != MARKER:
            if any(raw[0x48:0x398]):
                raise ValueError("card data does not decrypt: is this project_d.xbe Ver. 1.01c?")
            raise ValueError("this card is blank: play a game with it first to create a character")
        self.p = p

    def get(self, name):
        off, fmt, *_ = FIELDS[name]
        return struct.unpack_from(fmt, self.p, off)[0]

    def set(self, name, value):
        off, fmt, lo, hi = FIELDS[name]
        if not lo <= value <= hi:
            raise ValueError(f"{name} must be {lo}..{hi}")
        struct.pack_into(fmt, self.p, off, value)

    @property
    def name(self):
        return bytes(self.p[0x99:0x99 + NAME_BYTES + 1]).split(b"\0")[0].decode("cp932", "replace")

    @name.setter
    def name(self, text):
        b = text.encode("cp932")
        if not 0 < len(b) <= NAME_BYTES:
            raise ValueError("a name is 1 to 7 full-width (15 half-width) characters")
        self.p[0x99:0x99 + NAME_BYTES + 1] = b.ljust(NAME_BYTES + 1, b"\0")

    def bytes(self):
        p = self.p
        struct.pack_into("<I", p, 0x380, MARKER)
        struct.pack_into("<H", p, 0x48, crc16(p[0x4A:0x54]))
        p[0x5C:0x68] = p[0x48:0x54]
        struct.pack_into("<H", p, 0x68, crc16(p[0x6A:0x7C]))
        p[0x384:0x398] = p[0x68:0x7C]
        struct.pack_into("<H", p, 0x7C, crc16(p[0x7E:0x384]))
        return self.raw[:0x40] + _ede(bytes(p[SECURE]), *self.keys, decrypt=False) + self.raw[0x398:]

    def save(self):
        """Write the card, keeping the old file as <name>.<time>.bak; refuse if it changed on disk."""
        if self.path.stat().st_mtime_ns != self.mtime:
            raise ValueError("the card file changed since it was opened (the emulator saved it): reopen it")
        out = self.bytes()
        backup = self.path.with_name(f"{self.path.stem}.{time.strftime('%Y%m%d-%H%M%S')}.bak")
        shutil.copy2(self.path, backup)
        self.path.write_bytes(out)
        self.raw, self.mtime = out, self.path.stat().st_mtime_ns
        return backup


# PR (the profile line party members see) is not on the card: the server sends it at each game
# start from a file of "<character name>\t<PR>" lines in Shift-JIS, as the game's names are.
PR_BYTES = 30  # 15 full-width characters


def read_pr(path):
    """{character name: PR} from the server's PR file (empty if there is none)."""
    try:
        lines = Path(path).read_bytes().decode("cp932").splitlines()
    except FileNotFoundError:
        return {}
    return dict(line.split("\t", 1) for line in lines if "\t" in line)


def write_pr(path, name, text, old_name=None):
    """Set (or with an empty `text`, drop) a character's PR; `old_name` is dropped on a rename."""
    if len(text.encode("cp932")) > PR_BYTES or any(c in text for c in "\t\r\n"):
        raise ValueError("a PR is up to 15 full-width (30 half-width) characters on one line")
    prs = read_pr(path)
    prs.pop(old_name, None)
    prs.pop(name, None)
    if text:
        prs[name] = text
    Path(path).parent.mkdir(parents=True, exist_ok=True)
    Path(path).write_bytes("".join(f"{n}\t{t}\r\n" for n, t in prs.items()).encode("cp932"))


def self_check():
    import tempfile

    # FIPS 81 / textbook DES vector, and triple DES with three equal keys being single DES.
    k = bytes.fromhex("133457799BBCDFF1")
    assert _des(bytes.fromhex("0123456789ABCDEF"), _subkeys(k)).hex() == "85e813540f0ab405"
    assert _ede(bytes.fromhex("0123456789ABCDEF"), k, k, k, False).hex() == "85e813540f0ab405"
    assert crc16(b"123456789") == 0x31C3  # CRC-16/XMODEM check value

    keys = (bytes(range(8)), bytes(range(8, 16)), bytes(range(16, 24)))
    plain = bytearray(SIZE)
    plain[0x20:0x24] = b"\x95\x71\x28\x50"
    plain[0x99:0x9D] = "ああ".encode("cp932")
    struct.pack_into("<I", plain, 0x380, MARKER)
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "card.bin"
        blank = bytearray(plain)
        blank[SECURE] = bytes(0x358)
        path.write_bytes(blank)
        try:
            Card(path, keys)
            raise AssertionError("opened a blank card")
        except ValueError:
            pass
        enc = bytearray(plain)
        enc[SECURE] = _ede(bytes(plain[SECURE]), *keys, decrypt=False)
        path.write_bytes(enc)
        c = Card(path, keys)
        assert c.name == "ああ" and c.get("gold") == 0
        assert all(len(CHOICES[k]) == FIELDS[k][3] + 1 for k in CHOICES), "a name for every value"
        assert CHOICES["dani"][0] == "十級" and CHOICES["dani"][10] == "初段" and CHOICES["dani"][19] == "十段"
        c.set("gold", 1234)
        c.set("plays_used", 0)
        c.name = "てすと"
        for bad in (("plays_used", 100), ("gold", -1), ("job", 3), ("dani", 20), ("skin", 3)):
            try:
                c.set(*bad)
                raise AssertionError(bad)
            except ValueError:
                pass
        backup = c.save()
        assert backup.read_bytes() == enc
        d = Card(path, keys)
        assert (d.get("gold"), d.name) == (1234, "てすと")
        assert d.p[0x20:0x24] == plain[0x20:0x24], "the plain header must be untouched"
        assert struct.unpack_from("<H", d.p, 0x7C)[0] == crc16(d.p[0x7E:0x384])
        assert d.p[0x384:0x398] == d.p[0x68:0x7C] and d.p[0x5C:0x68] == d.p[0x48:0x54]
        path.write_bytes(path.read_bytes())  # the emulator saving it meanwhile
        import os
        os.utime(path, ns=(d.mtime + 10**9, d.mtime + 10**9))
        try:
            d.save()
            raise AssertionError("saved over a newer file")
        except ValueError:
            pass

        pr = Path(tmp) / "server" / "players_pr.txt"
        assert read_pr(pr) == {}
        write_pr(pr, "ああ", "よろしく")
        write_pr(pr, "bob", "hi")
        write_pr(pr, "てすと", "よろしく！", old_name="ああ")
        assert read_pr(pr) == {"bob": "hi", "てすと": "よろしく！"}
        assert pr.read_bytes().startswith(b"bob\thi\r\n") and "てすと".encode("cp932") in pr.read_bytes()
        write_pr(pr, "bob", "")
        assert read_pr(pr) == {"てすと": "よろしく！"}
        for bad in ("あ" * 16, "a\tb"):
            try:
                write_pr(pr, "x", bad)
                raise AssertionError(bad)
            except ValueError:
                pass
    print("ok")


if __name__ == "__main__":
    self_check()
