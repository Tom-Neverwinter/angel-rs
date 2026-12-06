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
from tkinter import filedialog, ttk

APP = "ANGEL Launcher"
CFG_DIR = Path(os.environ.get("APPDATA") or Path.home() / ".config") / "angel-launcher"
CFG_FILE = CFG_DIR / "settings.json"
REPO = Path(__file__).resolve().parent.parent

# (key, label, kind, default)
FIELDS = [
    ("xemu", "xemu Chihiro (xemu.exe)", "file", ""),
    ("game", "Game image (decrypted .img/.bin)", "file", ""),
    ("server_config", "Server config (.angel_cherubim)", "file", ""),
    ("repo", "angel-rs folder", "dir", str(REPO)),
    ("server_ip", "Server IP the game should use", "text", "192.168.20.8"),
    ("translator", "Translator (optional, e.g. interpreter-v2)", "file", shutil.which("interpreter-v2") or ""),
]
OPTIONAL = {"translator"}
# Not path fields: kept in the same settings file.
EXTRA_DEFAULTS = {"debug_log": False}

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
    return ["cargo", "run", "--release", "-p", "cherubim", "--",
            "--ip", s["server_ip"], "--config", s["server_config"]]


def xemu_cmd(s):
    return [s["xemu"], "-dvd_path", s["game"]]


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
        tabs.add(self._settings_tab(tabs), text="Settings")
        if missing(self.s, [k for k, *_ in FIELDS if k not in OPTIONAL]):
            tabs.select(3)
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
        self.debug = tk.BooleanVar(value=bool(self.s.get("debug_log")))
        self.debug.trace_add("write", lambda *_: self.save())
        ttk.Checkbutton(f, text="Detailed emulator log (slow; only for debugging)", variable=self.debug,
                        style="Card.TCheckbutton").grid(row=len(FIELDS), column=0, columnspan=3, sticky="w", pady=(10, 0))
        f.columnconfigure(1, weight=1)
        ttk.Label(f, style="Dim.TLabel", wraplength=640, justify="left",
                  text="10.0.2.2 is your PC as seen from xemu's NAT network. Settings save as you type.\n"
                       "The server is built and run with cargo, so the first start takes a minute.").grid(
            row=len(FIELDS) + 1, column=0, columnspan=3, sticky="w", pady=(14, 0))
        return f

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
        self.s = {k: v.get() for k, v in self.vars.items()} | {"debug_log": self.debug.get()}
        save_settings(self.s)

    def check(self, keys):
        bad = missing(self.s, keys)
        if bad:
            self.say("Check settings: " + ", ".join(bad))
        return not bad

    def start_server(self):
        if self.server.running() or not self.check(["repo", "server_config", "server_ip"]):
            return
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
        self.after(100, self.tick)


def self_check():
    s = {k: d for k, _, _, d in FIELDS}
    assert server_cmd(s)[-4:] == ["--ip", "192.168.20.8", "--config", ""]
    assert "xemu Chihiro (xemu.exe)" in missing(s, ["xemu"])
    assert missing(s, ["server_ip"]) == []
    print("ok")


if __name__ == "__main__":
    if "--self-check" in sys.argv:
        self_check()
    else:
        Launcher().mainloop()
