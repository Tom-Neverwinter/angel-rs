"""ANGEL launcher: start the angel-rs login server and xemu Chihiro together, and watch both logs.

Double-click to run (Windows), or `python launcher/angel_launcher.pyw`. Standard library only.
Settings are kept in %APPDATA%/angel-launcher/settings.json (~/.config/angel-launcher elsewhere).
"""
import json
import os
import queue
import shutil
import subprocess
import sys
import threading
import time
import tkinter as tk
from pathlib import Path
from tkinter import filedialog, simpledialog, ttk

import qod_cards
import qod_icard

APP = "ANGEL Launcher"
CFG_DIR = Path(os.environ.get("APPDATA") or Path.home() / ".config") / "angel-launcher"
CFG_FILE = CFG_DIR / "settings.json"
SERVER_LOG = CFG_DIR / "server.log"
PR_FILE = CFG_DIR / "players_pr.txt"  # each character's PR, sent by the server at every game start
REPO = Path(__file__).resolve().parent.parent

# (key, label, kind, default)
FIELDS = [
    ("xemu", "xemu Chihiro (xemu.exe)", "file", ""),
    ("game", "Game image (decrypted .img/.bin)", "file", ""),
    ("server_config", "Server config (.angel_cherubim)", "file", ""),
    ("repo", "angel-rs folder", "dir", str(REPO)),
    ("server_ip", "Server IP the game should use", "text", "192.168.20.8"),
    ("translator", "Translator (optional, e.g. interpreter-v2)", "file", shutil.which("interpreter-v2") or ""),
    ("game_xbe", "Game program (project_d.xbe, for the card list)", "file", ""),
    ("game_en", "English game image (optional)", "file", ""),
]
OPTIONAL = {"translator", "game_xbe", "game_en"}
# Not path fields: kept in the same settings file.
EXTRA_DEFAULTS = {"english": False, "debug_log": False, "profile": "Player 1", "card_sort": "Rarity"}
CARD_SORTS = ("Rarity", "Type", "Name", "Number")

BG, CARD, FG, DIM, ACCENT = "#14161c", "#1e2129", "#e6e8ee", "#8a90a0", "#e0a526"
GREEN, RED, GREY = "#3ecf6e", "#e5534b", "#555b68"
NO_WINDOW = getattr(subprocess, "CREATE_NO_WINDOW", 0)


def load_settings():
    s = {k: d for k, _, _, d in FIELDS} | EXTRA_DEFAULTS
    try:
        s.update(json.loads(CFG_FILE.read_text(encoding="utf-8")))
    except (OSError, ValueError):
        pass
    return s


def save_settings(s):
    CFG_DIR.mkdir(parents=True, exist_ok=True)
    CFG_FILE.write_text(json.dumps(s, indent=2), encoding="utf-8")


def server_cmd(s):
    # The server stamps its log lines; give it this PC's offset from UTC so they read as local time.
    offset = int(time.localtime().tm_gmtoff // 60)
    return ["cargo", "run", "--release", "-p", "cherubim", "--",
            "--ip", s["server_ip"], "--config", s["server_config"],
            "--log", str(SERVER_LOG), "--utc-offset", str(offset), "--pr", str(PR_FILE)]


def xemu_cmd(s):
    game = s["game_en"] if s.get("english") and s.get("game_en") else s["game"]
    return [s["xemu"], "-dvd_path", game]


def missing(s, keys):
    """Names of settings among `keys` that are empty or point at nothing."""
    out = []
    for k, label, kind, _ in FIELDS:
        if k not in keys:
            continue
        v = s.get(k, "").strip()
        if not v or (kind == "file" and not Path(v).is_file()) or (kind == "dir" and not Path(v).is_dir()):
            out.append(label)
    return out


class Proc:
    """A child process whose output lines go to a queue tagged with `name`."""

    def __init__(self, name, q):
        self.name, self.q, self.p, self.logfile = name, q, None, None

    def running(self):
        return self.p is not None and self.p.poll() is None

    def start(self, cmd, cwd, env=None, logfile=None):
        self.logfile = open(logfile, "w", encoding="utf-8", errors="replace") if logfile else None
        self.q.put((self.name, "> " + subprocess.list2cmdline(cmd) + "\n"))
        try:
            self.p = subprocess.Popen(cmd, cwd=cwd, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                      stdin=subprocess.DEVNULL, creationflags=NO_WINDOW,
                                      text=True, encoding="utf-8", errors="replace", bufsize=1)
        except OSError as e:
            self.q.put((self.name, f"could not start: {e}\n"))
            self.p = None
            return
        threading.Thread(target=self._pump, args=(self.p,), daemon=True).start()

    def _pump(self, p):
        for line in p.stdout:
            self.q.put((self.name, line))
            if self.logfile:
                self.logfile.write(line)
                self.logfile.flush()
        code = p.wait()
        self.q.put((self.name, f"[exited with code {code}]\n"))
        if self.logfile:
            self.logfile.close()

    def stop(self):
        if self.running():
            self.p.terminate()


def tail_newest_log(folder, since, q, name, alive):
    """Follow the newest *.log in `folder` or `folder`/logs written after `since`, while alive() is true."""
    path = None
    while alive() and path is None:
        found = [*Path(folder).glob("*.log"), *Path(folder).glob("logs/*.log")]
        logs = [p for p in found if p.stat().st_mtime >= since - 1 and p.name != "launcher_last_run.log"]
        path = max(logs, key=lambda p: p.stat().st_mtime, default=None)
        time.sleep(0.5)
    if path is None:
        return
    q.put((name, f"[following {path}]\n"))
    with open(path, encoding="utf-8", errors="replace") as f:
        while True:
            line = f.readline()
            if line:
                q.put((name, line))
            elif alive():
                time.sleep(0.2)
            else:
                break


class Launcher(tk.Tk):
    def __init__(self):
        super().__init__()
        self.title(APP)
        self.configure(bg=BG)
        self.minsize(760, 560)
        self.s = load_settings()
        self.q = queue.Queue()
        self.server, self.game = Proc("server", self.q), Proc("game", self.q)
        self.translator = Proc("translator", self.q)
        self._style()
        self._build()
        self.protocol("WM_DELETE_WINDOW", self.on_close)
        self.after(100, self.tick)

    def _style(self):
        st = ttk.Style(self)
        st.theme_use("clam")
        st.configure(".", background=BG, foreground=FG, fieldbackground=CARD, bordercolor=CARD, font=("Segoe UI", 10))
        st.configure("Card.TFrame", background=CARD)
        st.configure("Card.TLabel", background=CARD)
        st.configure("Dim.TLabel", background=CARD, foreground=DIM, font=("Segoe UI", 9))
        st.configure("Title.TLabel", font=("Segoe UI Semibold", 20))
        st.configure("Sub.TLabel", foreground=DIM)
        st.configure("TButton", background=CARD, foreground=FG, padding=(12, 6), borderwidth=0)
        st.map("TButton", background=[("active", "#2a2e39"), ("disabled", BG)], foreground=[("disabled", GREY)])
        st.configure("Play.TButton", background=ACCENT, foreground="#111", font=("Segoe UI Semibold", 13), padding=(28, 10))
        st.map("Play.TButton", background=[("active", "#f0b938"), ("disabled", GREY)])
        st.configure("TEntry", insertcolor=FG, padding=4)
        st.configure("Card.TCheckbutton", background=CARD, foreground=FG)
        st.map("Card.TCheckbutton", background=[("active", CARD)])
        st.configure("TNotebook", background=BG, borderwidth=0)
        st.configure("TNotebook.Tab", background=CARD, foreground=DIM, padding=(14, 5))
        st.map("TNotebook.Tab", background=[("selected", "#2a2e39")], foreground=[("selected", FG)])

    def _build(self):
        head = ttk.Frame(self, padding=(20, 16, 20, 6))
        head.pack(fill="x")
        ttk.Label(head, text="Quest of D", style="Title.TLabel").pack(anchor="w")
        ttk.Label(head, text="angel-rs server + xemu Chihiro", style="Sub.TLabel").pack(anchor="w")

        row = ttk.Frame(self, padding=(20, 8))
        row.pack(fill="x")
        self.dots = {}
        for name, title in (("server", "Login server"), ("game", "Emulator"), ("translator", "Translator")):
            card = ttk.Frame(row, style="Card.TFrame", padding=12)
            card.pack(side="left", fill="x", expand=True, padx=(0, 10))
            dot = tk.Canvas(card, width=14, height=14, bg=CARD, highlightthickness=0)
            dot.create_oval(2, 2, 12, 12, fill=GREY, outline="", tags="d")
            dot.pack(side="left", padx=(0, 8))
            ttk.Label(card, text=title, style="Card.TLabel", font=("Segoe UI Semibold", 11)).pack(side="left")
            lbl = ttk.Label(card, text="stopped", style="Dim.TLabel")
            lbl.pack(side="left", padx=8)
            ttk.Button(card, text="Stop", command=getattr(self, f"stop_{name}")).pack(side="right")
            ttk.Button(card, text="Start", command=getattr(self, f"start_{name}")).pack(side="right", padx=4)
            self.dots[name] = (dot, lbl)
        self.play = ttk.Button(row, text="▶  PLAY", style="Play.TButton", command=self.play_all)
        self.play.pack(side="right")

        self.msg = ttk.Label(self, text="", foreground=ACCENT, padding=(20, 0))
        self.msg.pack(fill="x")

        tabs = ttk.Notebook(self)
        tabs.pack(fill="both", expand=True, padx=20, pady=(6, 16))
        self.logs = {}
        for name, title in (("server", "Server log"), ("game", "Emulator log"), ("translator", "Translator log")):
            t = tk.Text(tabs, bg="#0d0f13", fg="#c9ccd6", insertbackground=FG, relief="flat",
                        font=("Consolas", 9), wrap="none", padx=8, pady=6)
            t.configure(state="disabled")
            tabs.add(t, text=title)
            self.logs[name] = t
        tabs.add(self._cards_tab(tabs), text="Cards")
        tabs.add(self._settings_tab(tabs), text="Settings")
        tabs.add(self._icard_tab(tabs), text="IC card")
        if missing(self.s, [k for k, *_ in FIELDS if k not in OPTIONAL]):
            tabs.select(4)
            self.say("Fill in the settings to get started.")

    def _settings_tab(self, parent):
        f = ttk.Frame(parent, style="Card.TFrame", padding=16)
        self.vars = {}
        for i, (k, label, kind, _) in enumerate(FIELDS):
            ttk.Label(f, text=label, style="Card.TLabel").grid(row=i, column=0, sticky="w", pady=5, padx=(0, 12))
            v = tk.StringVar(value=self.s.get(k, ""))
            v.trace_add("write", lambda *_: self.save())
            self.vars[k] = v
            ttk.Entry(f, textvariable=v).grid(row=i, column=1, sticky="ew", pady=5)
            if kind != "text":
                ttk.Button(f, text="Browse…", command=lambda k=k, kind=kind: self.browse(k, kind)).grid(row=i, column=2, padx=(8, 0))
        self.english = tk.BooleanVar(value=bool(self.s.get("english")))
        self.english.trace_add("write", lambda *_: self.save())
        ttk.Checkbutton(f, text="Play with English text (uses the English game image)", variable=self.english,
                        style="Card.TCheckbutton").grid(row=len(FIELDS), column=0, columnspan=3, sticky="w", pady=(10, 0))
        self.debug = tk.BooleanVar(value=bool(self.s.get("debug_log")))
        self.debug.trace_add("write", lambda *_: self.save())
        ttk.Checkbutton(f, text="Detailed emulator log (slow; only for debugging)", variable=self.debug,
                        style="Card.TCheckbutton").grid(row=len(FIELDS) + 1, column=0, columnspan=3, sticky="w")
        f.columnconfigure(1, weight=1)
        ttk.Label(f, style="Dim.TLabel", wraplength=640, justify="left",
                  text="192.168.20.8 is your PC on the emulator's store network. Settings save as you type.\n"
                       "The server is built and run with cargo, so the first start takes a minute.").grid(
            row=len(FIELDS) + 2, column=0, columnspan=3, sticky="w", pady=(14, 0))
        return f

    def _icard_tab(self, parent):
        f = ttk.Frame(parent, style="Card.TFrame", padding=16)
        top = ttk.Frame(f, style="Card.TFrame")
        top.pack(fill="x")
        ttk.Label(top, text="Card file", style="Card.TLabel").pack(side="left")
        self.icard_file = ttk.Combobox(top, width=50, postcommand=self.icard_list)
        self.icard_file.pack(side="left", padx=8, fill="x", expand=True)
        ttk.Button(top, text="Browse…", command=self.icard_browse).pack(side="left")
        ttk.Button(top, text="Open", command=self.icard_open).pack(side="left", padx=(8, 0))
        form = ttk.Frame(f, style="Card.TFrame")
        form.pack(fill="x", pady=(14, 0))
        self.icard_vars = {}
        rows = (("name", "Character name (up to 7 full-width)"), ("uses_left", f"Uses left (1..{qod_icard.MAX_USES})"),
                ("gold", "Gold"), ("dani", "Rank 段位"), ("dani_point", "Rank points (recounted after each game)"),
                ("sex", "Gender 性別"), ("job", "Class 職業 (items are kept as they are)"),
                ("height", "Body 体: height"), ("build", "Body 体: build"), ("skin", "Body 体: skin colour"),
                ("hairstyle", "Head 頭: hairstyle"), ("hair_colour", "Head 頭: hair colour"))
        for i, (key, label) in enumerate(rows):
            ttk.Label(form, text=label, style="Card.TLabel").grid(row=i % 6, column=i // 6 * 2, sticky="w",
                                                                  pady=4, padx=(0 if i < 6 else 24, 12))
            v = tk.StringVar()
            if key in qod_icard.CHOICES:
                w = ttk.Combobox(form, textvariable=v, state="readonly", width=16,
                                 values=[f"{n} {t}" for n, t in enumerate(qod_icard.CHOICES[key])])
            else:
                w = ttk.Entry(form, textvariable=v, width=18)
            w.grid(row=i % 6, column=i // 6 * 2 + 1, sticky="w", pady=4)
            self.icard_vars[key] = v
        ttk.Label(form, text="PR (profile line party members see; kept by the server, up to 15 full-width)",
                  style="Card.TLabel").grid(row=6, column=0, columnspan=4, sticky="w", pady=(10, 2))
        self.icard_pr = tk.StringVar()
        ttk.Entry(form, textvariable=self.icard_pr).grid(row=7, column=0, columnspan=4, sticky="ew")
        ttk.Button(f, text="Save card", command=self.icard_save).pack(anchor="w", pady=(12, 0))
        ttk.Label(f, style="Dim.TLabel", wraplength=640, justify="left",
                  text="Take the card out of the emulator (Card In again) or close it first: the emulator saves "
                       "the card when it comes out, over any edit made meanwhile. Each save keeps the old file "
                       "as .bak beside it. Level and EXP are not on the card: they last one game.\n"
                       "The card's keys are read from the game program set in Settings.").pack(anchor="w", pady=(12, 0))
        self.icard = None
        return f

    def icard_list(self):
        folder = Path(self.s["xemu"]).parent / "cards" if self.s.get("xemu") else None
        self.icard_file["values"] = sorted(str(p) for p in folder.glob("*.bin")) if folder and folder.is_dir() else []

    def icard_browse(self):
        p = filedialog.askopenfilename(filetypes=[("IC card", "*.bin"), ("All files", "*")])
        if p:
            self.icard_file.set(str(Path(p)))
            self.icard_open()

    def icard_open(self):
        try:
            if missing(self.s, ["game_xbe"]):
                raise ValueError("Set the game program (project_d.xbe) in Settings first.")
            c = qod_icard.Card(self.icard_file.get(), qod_icard.keys_from_xbe(self.s["game_xbe"]))
        except (ValueError, OSError) as e:
            self.say(str(e))
            return
        self.icard = c
        self.icard_vars["name"].set(c.name)
        self.icard_pr.set(qod_icard.read_pr(PR_FILE).get(c.name, ""))
        self.icard_vars["uses_left"].set(str(qod_icard.MAX_USES - c.get("plays_used")))
        for k in qod_icard.FIELDS:
            if k in self.icard_vars:
                v = c.get(k)
                names = qod_icard.CHOICES.get(k)
                self.icard_vars[k].set(f"{v} {names[v]}" if names and 0 <= v < len(names) else str(v))
        self.say(f"Opened {c.path.name}.")

    def icard_save(self):
        c = self.icard
        if c is None:
            self.say("Open a card first.")
            return
        try:
            v = {k: var.get().strip() for k, var in self.icard_vars.items()}
            old_name = c.name
            qod_icard.write_pr(PR_FILE, v["name"], self.icard_pr.get().strip(), old_name)
            c.name = v["name"]
            c.set("plays_used", qod_icard.MAX_USES - int(v["uses_left"]))
            for k in qod_icard.FIELDS:
                if k in v:
                    c.set(k, int(v[k].split()[0]))  # a choice reads "<value> <name>"
            backup = c.save()
        except (ValueError, OSError) as e:
            self.say(f"Not saved: {e}")
            return
        self.say(f"Saved {c.path.name} (old copy: {backup.name}).")

    def _cards_tab(self, parent):
        f = ttk.Frame(parent, style="Card.TFrame", padding=16)
        top = ttk.Frame(f, style="Card.TFrame")
        top.pack(fill="x")
        ttk.Label(top, text="Player", style="Card.TLabel").pack(side="left")
        self.profile = ttk.Combobox(top, state="readonly", width=18)
        self.profile.pack(side="left", padx=8)
        self.profile.bind("<<ComboboxSelected>>", lambda _: self.switch_profile(self.profile.get()))
        ttk.Button(top, text="New player…", command=self.new_profile).pack(side="left")
        ttk.Button(top, text="Build card list", command=self.build_cards).pack(side="right")
        self.card_sort = ttk.Combobox(top, state="readonly", width=8, values=CARD_SORTS)
        self.card_sort.set(self.s["card_sort"])
        self.card_sort.pack(side="right", padx=8)
        self.card_sort.bind("<<ComboboxSelected>>", lambda _: self.sort_cards(self.card_sort.get()))
        ttk.Label(top, text="Sort by", style="Card.TLabel").pack(side="right")
        self.cards_info = ttk.Label(f, text="", style="Dim.TLabel")
        self.cards_info.pack(fill="x", pady=(8, 6))

        lists = ttk.Frame(f, style="Card.TFrame")
        lists.pack(fill="both", expand=True)
        box = dict(bg="#0d0f13", fg="#c9ccd6", selectbackground="#2a2e39", selectforeground=FG, relief="flat",
                   font=("Consolas", 10), activestyle="none", highlightthickness=0, exportselection=False)
        self.owned_title = ttk.Label(lists, text="Owned", style="Card.TLabel")
        self.owned_title.grid(row=0, column=0, sticky="w")
        self.deck_title = ttk.Label(lists, text="Deck on the reader", style="Card.TLabel")
        self.deck_title.grid(row=0, column=2, sticky="w")
        self.owned_box = tk.Listbox(lists, selectmode="extended", **box)
        self.owned_box.grid(row=1, column=0, sticky="nsew")
        self.deck_box = tk.Listbox(lists, selectmode="extended", **box)
        self.deck_box.grid(row=1, column=2, sticky="nsew")
        mid = ttk.Frame(lists, style="Card.TFrame", padding=8)
        mid.grid(row=1, column=1)
        ttk.Button(mid, text="Add →", command=self.deck_add).pack(fill="x", pady=2)
        ttk.Button(mid, text="← Remove", command=self.deck_remove).pack(fill="x", pady=2)
        ttk.Button(mid, text="Clear deck", command=lambda: self.deck_write([])).pack(fill="x", pady=(14, 2))
        lists.columnconfigure(0, weight=1)
        lists.columnconfigure(2, weight=1)
        lists.rowconfigure(1, weight=1)

        self.card_detail = ttk.Label(f, text="", style="Card.TLabel", wraplength=700, justify="left")
        self.card_detail.pack(fill="x", pady=(8, 0))
        for lb, nums in ((self.owned_box, "owned_numbers"), (self.deck_box, "deck_numbers")):
            lb.bind("<<ListboxSelect>>", lambda _, lb=lb, nums=nums: self.show_card(lb, nums))
        bottom = ttk.Frame(f, style="Card.TFrame")
        bottom.pack(fill="x", pady=(8, 0))
        ttk.Button(bottom, text="Open a booster pack (5 cards)", command=self.booster).pack(side="left")
        ttk.Label(bottom, style="Dim.TLabel", text="Cards the cabinet pays out after a game are added here.").pack(
            side="left", padx=12)
        self.cards_seen = None
        self.refresh_cards()
        return f

    def cards(self):
        exe = self.s.get("xemu", "").strip()
        return qod_cards.Cards(Path(exe).parent / "questofd") if exe else None

    def refresh_cards(self):
        c = self.cards()
        if c is None:
            self.cards_info.configure(text="Set xemu.exe in Settings first.")
            return
        names = c.catalog()
        self.card_text = c.english()
        names.update({n: t[0] for n, t in self.card_text.items() if t[0]})
        owned, deck = c.owned(), c.deck()
        self.profile.configure(values=sorted({*c.profiles(), self.s["profile"]}))
        self.profile.set(self.s["profile"])
        label = lambda n: f"{'★' if qod_cards.rare(n) else ' '} {n:>4}  {names.get(n, '?')}"
        kind = lambda n: ("Summon" if (e := self.card_text.get(n, ("", "~"))[1]).startswith("A card to summon") else e.split(" /")[0])
        key = {"Rarity": lambda n: (not qod_cards.rare(n), n),
               "Type": lambda n: (kind(n), not qod_cards.rare(n), names.get(n, "")),
               "Name": lambda n: names.get(n, "~"),
               "Number": lambda n: n}.get(self.s["card_sort"], lambda n: n)
        self.owned_numbers = sorted(owned, key=key)
        self.owned_box.delete(0, "end")
        for n in self.owned_numbers:
            self.owned_box.insert("end", label(n) + (f"  ×{owned[n]}" if owned[n] > 1 else ""))
        self.deck_numbers = deck
        self.deck_box.delete(0, "end")
        for n in deck:
            self.deck_box.insert("end", label(n))
        self.owned_title.configure(text=f"Owned ({sum(owned.values())})")
        self.deck_title.configure(text=f"Deck on the reader ({len(deck)}/{qod_cards.DECK_MAX})")
        self.cards_info.configure(
            text=f"{len(names)} cards in the game's list." if names else
            "No card list yet: set the game program (project_d.xbe) in Settings, then Build card list.")
        self.cards_seen = self.cards_stamp()

    def sort_cards(self, how):
        self.s["card_sort"] = how
        save_settings(self.s)
        self.refresh_cards()

    def show_card(self, lb, nums):
        sel = lb.curselection()
        if not sel:
            return
        n = getattr(self, nums)[sel[-1]]
        name, effect, about = self.card_text.get(n, ("", "", ""))
        grade = "★ Rare" if qod_cards.rare(n) else "Common"
        self.card_detail.configure(text=f"{n}  {name}   ({grade})\n{effect}\n{about}".rstrip() if name else
                                   f"{n}: no English text (cards_en.txt) for this card")

    def cards_stamp(self):
        c = self.cards()
        if c is None:
            return None
        return tuple((c.dir / f).stat().st_mtime if (c.dir / f).exists() else 0
                     for f in ("cards.txt", "cards_en.txt", "owned.txt", "deck.txt"))

    def card_action(self, fn):
        c = self.cards()
        if c is None:
            self.say("Set xemu.exe in Settings first.")
            return
        try:
            self.say("")
            fn(c)
        except (ValueError, OSError) as e:
            self.say(str(e))
        self.refresh_cards()

    def build_cards(self):
        def go(c):
            if missing(self.s, ["game_xbe"]):
                raise ValueError("Set the game program (project_d.xbe) in Settings first.")
            c.save_catalog(qod_cards.build_catalog(self.s["game_xbe"]))
        self.card_action(go)

    def booster(self):
        self.card_action(lambda c: self.say("New cards: " + ", ".join(map(str, c.booster()))))

    def deck_write(self, numbers):
        self.card_action(lambda c: c.set_deck(numbers))

    def deck_add(self):
        picked = [self.owned_numbers[i] for i in self.owned_box.curselection()]
        self.deck_write(self.deck_numbers + picked)

    def deck_remove(self):
        drop = set(self.deck_box.curselection())
        self.deck_write([n for i, n in enumerate(self.deck_numbers) if i not in drop])

    def switch_profile(self, name):
        if not name or name == self.s["profile"]:
            return
        if self.game.running():
            self.say("Close the emulator before changing player.")
            self.profile.set(self.s["profile"])
            return
        def go(c):
            c.switch(self.s["profile"], name)
            self.s["profile"] = name
            self.save()
        self.card_action(go)

    def new_profile(self):
        name = simpledialog.askstring(APP, "Name of the new player:", parent=self)
        if name and name.strip() and all(ch not in name for ch in '\\/:*?"<>|'):
            self.switch_profile(name.strip())

    # --- actions ---

    def say(self, text):
        self.msg.configure(text=text)

    def browse(self, key, kind):
        cur = self.vars[key].get()
        start = str(Path(cur).parent if kind == "file" and cur else cur or Path.home())
        p = (filedialog.askopenfilename(initialdir=start) if kind == "file" else filedialog.askdirectory(initialdir=start))
        if p:
            self.vars[key].set(str(Path(p)))

    def save(self):
        self.s.update({k: v.get() for k, v in self.vars.items()}, debug_log=self.debug.get(),
                      english=self.english.get())
        save_settings(self.s)

    def check(self, keys):
        bad = missing(self.s, keys)
        if bad:
            self.say("Check settings: " + ", ".join(bad))
        return not bad

    def start_server(self):
        if self.server.running() or not self.check(["repo", "server_config", "server_ip"]):
            return
        CFG_DIR.mkdir(parents=True, exist_ok=True)
        self.server.start(server_cmd(self.s), cwd=self.s["repo"])
        self.say("")

    def start_game(self):
        if self.game.running() or not self.check(["xemu", "game"]):
            return
        exe = Path(self.s["xemu"])
        env = dict(os.environ)
        if self.debug.get():
            env["XEMU_CHIHIRO_LOG"] = "all"  # very verbose, slows the emulator down
        else:
            env.pop("XEMU_CHIHIRO_LOG", None)
        since = time.time()
        self.game.start(xemu_cmd(self.s), cwd=exe.parent, env=env)
        threading.Thread(target=tail_newest_log, args=(exe.parent, since, self.q, "game", self.game.running),
                         daemon=True).start()
        self.say("")

    def stop_server(self):
        self.server.stop()

    def stop_game(self):
        self.game.stop()

    def start_translator(self):
        if self.translator.running() or not self.check(["translator"]):
            return
        exe = Path(self.s["translator"])
        self.translator.start([str(exe)], cwd=exe.parent)
        self.say("")

    def stop_translator(self):
        self.translator.stop()

    def play_all(self):
        self.start_server()
        self.start_game()
        if self.s.get("translator", "").strip():
            self.start_translator()

    def on_close(self):
        self.server.stop()
        self.game.stop()
        self.translator.stop()
        self.destroy()

    def tick(self):
        try:
            while True:
                name, line = self.q.get_nowait()
                t = self.logs[name]
                at_end = t.yview()[1] > 0.99
                t.configure(state="normal")
                t.insert("end", line)
                if int(t.index("end-1c").split(".")[0]) > 5000:
                    t.delete("1.0", "1000.0")
                t.configure(state="disabled")
                if at_end:
                    t.see("end")
        except queue.Empty:
            pass
        for name, proc in (("server", self.server), ("game", self.game), ("translator", self.translator)):
            dot, lbl = self.dots[name]
            up = proc.running()
            dot.itemconfigure("d", fill=GREEN if up else (RED if proc.p else GREY))
            lbl.configure(text="running" if up else ("exited" if proc.p else "stopped"))
        self.ticks = getattr(self, "ticks", 0) + 1
        if self.ticks % 20 == 0 and self.cards_stamp() != self.cards_seen:
            self.refresh_cards()  # a payout or another program changed the files
        self.after(100, self.tick)


def self_check():
    s = {k: d for k, _, _, d in FIELDS}
    assert server_cmd(s)[-10:-6] == ["--ip", "192.168.20.8", "--config", ""]
    assert server_cmd(s)[-6:-4] == ["--log", str(SERVER_LOG)] and int(server_cmd(s)[-3]) == time.localtime().tm_gmtoff // 60
    assert server_cmd(s)[-2:] == ["--pr", str(PR_FILE)]
    assert "xemu Chihiro (xemu.exe)" in missing(s, ["xemu"])
    assert missing(s, ["server_ip"]) == []
    s.update(game="jp.img", game_en="en.img")
    assert xemu_cmd(s)[-1] == "jp.img" and xemu_cmd(s | {"english": True})[-1] == "en.img"
    assert xemu_cmd(s | {"english": True, "game_en": ""})[-1] == "jp.img"
    print("ok")


if __name__ == "__main__":
    if "--self-check" in sys.argv:
        self_check()
    else:
        Launcher().mainloop()
