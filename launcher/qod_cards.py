"""Quest of D cards for the launcher: the game's card list, and each player's cards and deck.

The emulator (xemu Chihiro, Quest of D) keeps three files in `questofd/` beside xemu.exe:
  cards.txt  every card the game knows, "<number> <name>" a line (written here, from the game)
  owned.txt  the cards this player owns, one number a line (the emulator appends payouts)
  deck.txt   the deck on the reader, up to 35 numbers from owned.txt
and, if the player has one, cards_en.txt: "<number>\t<name>\t<effect>\t<description>" a line, an
English text for each card (kept with the player's files, as it is the game's text translated).
Other players' owned/deck files wait in `questofd/profiles/<name>/`.

The card list is read from the player's own project_d.xbe (Ver. 1.01c): nothing of the game is
shipped here. Card numbers 2001..4000 and 201..400 are the two kinds the deck reader takes.
"""
import random
import re
import shutil
import struct
from collections import Counter
from pathlib import Path

DECK_MAX = 35
CARD_TABLE = 0x2CBA00  # project_d.xbe: 8 bytes a card number, item id and kind (bit 0)
CARD_COUNT = 0x910
ITEM_TABLE = 0x5CEA78  # 80-byte item records: item id at +0, a pointer to its ITEMID_ name at +12
ITEM_COUNT = 1542


def readable(number, kind):
    return (kind == 0 and 2001 <= number <= 4000) or (kind == 1 and 201 <= number <= 400)


def rare(number):
    # The game has no rarity value; the 201..400 series holds all its top-end cards.
    return 201 <= number <= 400


def xbe_reader(data):
    """A function reading `n` bytes at a virtual address of the XBE image `data`."""
    if data[:4] != b"XBEH":
        raise ValueError("not an XBE file")
    base, = struct.unpack_from("<I", data, 0x104)
    count, headers = struct.unpack_from("<II", data, 0x11C)
    sections = []
    for i in range(count):
        _, vaddr, vsize, raw, raw_size = struct.unpack_from("<5I", data, headers - base + i * 0x38)
        sections.append((vaddr, vsize, raw, raw_size))

    def read(va, n):
        for vaddr, vsize, raw, raw_size in sections:
            if vaddr <= va and va + n <= vaddr + vsize:
                off = va - vaddr
                return data[raw + off:raw + off + n].ljust(n, b"\0") if off < raw_size else b"\0" * n
        raise ValueError(f"address {va:#x} is not in the image")

    return read


def build_catalog(xbe_path):
    """[(number, name)] of every card the game's deck reader accepts."""
    data = Path(xbe_path).read_bytes()
    read = xbe_reader(data)
    names = {}
    for i in range(ITEM_COUNT):
        item, _, _, at = struct.unpack("<iIII", read(ITEM_TABLE + i * 80, 16))
        try:
            name = read(at, 64).split(b"\0")[0]
        except ValueError:
            continue
        if name.startswith(b"ITEMID_"):
            names[item] = name[7:].decode("ascii", "replace")
    table = read(CARD_TABLE, (CARD_COUNT + 1) * 8)
    cards = []
    for number in range(1, CARD_COUNT + 1):
        item, kind = struct.unpack_from("<iI", table, number * 8)
        if item >= 0 and readable(number, kind & 1):
            cards.append((number, names.get(item, f"ITEM_{item}")))
    if not cards:
        raise ValueError("no cards found: is this project_d.xbe Ver. 1.01c?")
    return cards


def read_numbers(path):
    """The card numbers in a file, one a line (anything after the number is a note)."""
    try:
        lines = Path(path).read_text(encoding="utf-8", errors="replace").splitlines()
    except OSError:
        return []
    out = []
    for line in lines:
        m = re.match(r"\s*(\d+)", line)
        if m:
            out.append(int(m.group(1)))
    return out


class Cards:
    """One player's cards, in the emulator's questofd/ folder."""

    def __init__(self, folder):
        self.dir = Path(folder)

    def catalog(self):
        names = {}
        try:
            for line in (self.dir / "cards.txt").read_text(encoding="utf-8").splitlines():
                num, _, name = line.partition(" ")
                if num.isdigit():
                    names[int(num)] = name
        except OSError:
            pass
        return names

    def english(self):
        """{number: (name, effect, description)} from cards_en.txt, if there is one."""
        out = {}
        try:
            for line in (self.dir / "cards_en.txt").read_text(encoding="utf-8").splitlines():
                num, *rest = line.split("\t")
                if num.isdigit():
                    out[int(num)] = tuple((rest + ["", "", ""])[:3])
        except OSError:
            pass
        return out

    def save_catalog(self, cards):
        self.dir.mkdir(parents=True, exist_ok=True)
        (self.dir / "cards.txt").write_text("".join(f"{n} {name}\n" for n, name in cards), encoding="utf-8")

    def owned(self):
        return Counter(read_numbers(self.dir / "owned.txt"))

    def deck(self):
        return read_numbers(self.dir / "deck.txt")

    def _write(self, name, numbers):
        self.dir.mkdir(parents=True, exist_ok=True)
        (self.dir / name).write_text("".join(f"{n}\n" for n in numbers), encoding="utf-8")

    def set_deck(self, numbers):
        """Put `numbers` on the reader: no more than 35, and no more copies than owned."""
        if len(numbers) > DECK_MAX:
            raise ValueError(f"a deck holds at most {DECK_MAX} cards")
        short = Counter(numbers) - self.owned()
        if short:
            raise ValueError(f"not owned: {sorted(short)}")
        self._write("deck.txt", numbers)

    def add_owned(self, numbers):
        self._write("owned.txt", [*read_numbers(self.dir / "owned.txt"), *numbers])

    def booster(self, size=5, rng=random):
        """A pack of `size` random cards from the game's list, added to the collection."""
        numbers = list(self.catalog())
        if not numbers:
            raise ValueError("build the card list first")
        pack = [rng.choice(numbers) for _ in range(size)]
        self.add_owned(pack)
        return pack

    # --- profiles: one player's owned.txt and deck.txt are live, the others wait in profiles/ ---

    def profiles(self):
        d = self.dir / "profiles"
        return sorted(p.name for p in d.iterdir() if p.is_dir()) if d.is_dir() else []

    def switch(self, current, new):
        """Put `current`'s files away and bring `new`'s in (an unknown profile starts empty)."""
        if current == new:
            return
        away, back = self.dir / "profiles" / current, self.dir / "profiles" / new
        away.mkdir(parents=True, exist_ok=True)
        back.mkdir(parents=True, exist_ok=True)
        for f in ("owned.txt", "deck.txt"):
            if (self.dir / f).exists():
                shutil.move(str(self.dir / f), str(away / f))
            if (back / f).exists():
                shutil.move(str(back / f), str(self.dir / f))


def self_check():
    import tempfile

    # A tiny XBE: a section at 0x2C0000 with two names and the card table, one with item records.
    base, vaddr = 0x10000, 0x2C0000
    names = b"ITEMID_SECOND\0ITEMID_FIRST\0"
    table = bytearray(b"\xff" * ((CARD_COUNT + 1) * 8))
    struct.pack_into("<iI", table, 2001 * 8, 1100, 0)    # card 2001: item 1100, kind 0
    struct.pack_into("<iI", table, 300 * 8, 7, 1)        # card 300: item 7, kind 1
    struct.pack_into("<iI", table, 300 * 8 + 8, 7, 0)    # card 301, kind 0: the reader would refuse it
    section = names + bytes(CARD_TABLE - vaddr - len(names)) + bytes(table)
    records = bytearray(ITEM_COUNT * 80)                 # items are found by id, not by position
    struct.pack_into("<iIII", records, 0, 1100, 0, 0, vaddr)        # item 1100: SECOND
    struct.pack_into("<iIII", records, 80, 7, 0, 0, vaddr + 14)     # item 7: FIRST
    head = bytearray(0x400)
    head[:4] = b"XBEH"
    struct.pack_into("<I", head, 0x104, base)
    struct.pack_into("<II", head, 0x11C, 2, base + 0x180)
    struct.pack_into("<5I", head, 0x180, 0, vaddr, len(section), 0x400, len(section))
    struct.pack_into("<5I", head, 0x1B8, 0, ITEM_TABLE, len(records), 0x400 + len(section), len(records))
    data = bytes(head) + section + bytes(records)

    with tempfile.TemporaryDirectory() as tmp:
        xbe = Path(tmp) / "project_d.xbe"
        xbe.write_bytes(data)
        cards = build_catalog(xbe)
        assert cards == [(300, "FIRST"), (2001, "SECOND")], cards
        assert rare(300) and not rare(2001)

        c = Cards(Path(tmp) / "questofd")
        c.save_catalog(cards)
        assert c.catalog() == {300: "FIRST", 2001: "SECOND"}
        assert c.english() == {}
        (c.dir / "cards_en.txt").write_text("300\tFirst\tDoes a thing\n", encoding="utf-8")
        assert c.english() == {300: ("First", "Does a thing", "")}
        pack = c.booster(3, random.Random(1))
        assert len(pack) == 3 and c.owned() == Counter(pack)
        c.set_deck(pack[:2])
        assert c.deck() == pack[:2]
        for bad in ([pack[0]] * 4, [999]):
            try:
                c.set_deck(bad)
                raise AssertionError("accepted " + str(bad))
            except ValueError:
                pass

        c.switch("Alice", "Bob")
        assert c.owned() == Counter() and c.deck() == [] and c.profiles() == ["Alice", "Bob"]
        c.add_owned([2001])
        c.switch("Bob", "Alice")
        assert c.owned() == Counter(pack) and c.deck() == pack[:2]
        c.switch("Alice", "Bob")
        assert c.owned() == Counter([2001])
    print("ok")


if __name__ == "__main__":
    self_check()
