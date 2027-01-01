#!/usr/bin/env python3
"""Files that a program of GTK drags over a window on Linux: with the pointer of a real desktop, under X11 (Xvfb and openbox) and under
Wayland (sway without a screen). `drop/events.txt` has the same without either.

usage: python3 -B tests/ui/window/dragged.py [SAANRU] [--only x11|wayland]
It needs Xvfb, openbox, xdotool, sway and libgtk-3.so.0, and says which of them is missing.
"""
import argparse
import ctypes
import json
import os
import shutil
import socket
import struct
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
bad = 0


def expect(what, want, got):
    global bad
    if want != got:
        bad += 1
        print(f"FAIL ({what}): it is\n  {got}\nand should be\n  {want}")


class Desk:
    """Programs on a desktop, which all end with it."""

    def __init__(self, tmp, env):
        self.tmp, self.all = tmp, []
        self.env = {k: v for k, v in os.environ.items() if k not in ("DISPLAY", "WAYLAND_DISPLAY", "SAANRU_UI_PLAY")} | env

    def start(self, name, *command):
        log = open(self.tmp / f"{name}.log", "w")
        p = subprocess.Popen(command, env=self.env, stdout=log, stderr=subprocess.STDOUT)
        self.all.append(p)
        return p

    def said(self, name):
        return (self.tmp / f"{name}.log").read_text()

    def wait(self, what, is_there, seconds=30):
        until = time.monotonic() + seconds
        while time.monotonic() < until:
            found = is_there()
            if found:
                return found
            time.sleep(0.05)
        print(f"nothing came of: {what}\n" + "\n".join(f"{p.name}: {p.read_text()[-600:]}" for p in self.tmp.glob("*.log")))
        return None

    def run(self, *command):
        return subprocess.run(command, env=self.env, capture_output=True, text=True).stdout

    def end(self):
        for p in reversed(self.all):
            p.kill()
            p.wait()


class X11(Desk):
    needs = ["Xvfb", "openbox", "xdotool"]

    def __init__(self, tmp):
        super().__init__(tmp, {"DISPLAY": ":97", "GDK_BACKEND": "x11"})
        self.start("Xvfb", "Xvfb", ":97", "-screen", "0", "1400x900x24")
        self.wait("Xvfb", lambda: self.run("xdotool", "getdisplaygeometry"))
        self.start("openbox", "openbox")
        time.sleep(0.5)

    def place(self, title):
        """Where the inside of the window begins."""
        ids = self.run("xdotool", "search", "--onlyvisible", "--name", f"^{title}$").split()
        if not ids:
            return None
        # `xdotool getwindowgeometry` counts the frame of openbox twice.
        x, X = ctypes.CDLL("libX11.so.6"), ctypes.c_void_p
        x.XOpenDisplay.restype = X
        d = X(x.XOpenDisplay(self.env["DISPLAY"].encode()))
        x.XDefaultRootWindow.restype = ctypes.c_ulong
        at, child = (ctypes.c_int * 2)(), ctypes.c_ulong()
        x.XTranslateCoordinates(d, ctypes.c_ulong(int(ids[-1])), ctypes.c_ulong(x.XDefaultRootWindow(d)), 0, 0, ctypes.byref(at, 0), ctypes.byref(at, 4), ctypes.byref(child))
        x.XCloseDisplay(d)
        return tuple(at)

    def arrange(self):
        for title, x, y in (("Source", 20, 40), ("Drop", 300, 40)):
            self.run("xdotool", "search", "--onlyvisible", "--name", f"^{title}$", "windowmove", str(x), str(y))
        time.sleep(0.5)

    def move(self, x, y):
        self.run("xdotool", "mousemove", str(x), str(y))

    def button(self, is_down):
        self.run("xdotool", "mousedown" if is_down else "mouseup", "1")


class Pointer:
    """A mouse for sway, which has none without a screen: `zwlr_virtual_pointer_v1`, in the bytes that go over the socket."""

    def __init__(self, path):
        self.socket = socket.socket(socket.AF_UNIX)
        self.socket.connect(path)
        self.socket.settimeout(5)
        self.send(1, 1, struct.pack("=I", 2))           # wl_display.get_registry
        self.send(1, 0, struct.pack("=I", 3))           # and wl_display.sync, so that all of it is there
        got, name = b"", None
        while True:
            got += self.socket.recv(65536)
            while len(got) >= 8 and len(got) >= struct.unpack("=I", got[4:8])[0] >> 16:
                of, word = struct.unpack("=II", got[:8])
                body, got = got[8:word >> 16], got[word >> 16:]
                if of == 2 and body[8:].startswith(b"zwlr_virtual_pointer_manager_v1\0"):
                    name = struct.unpack("=I", body[:4])[0]
                if of == 3:
                    kind = b"zwlr_virtual_pointer_manager_v1\0"
                    self.send(2, 0, struct.pack("=II", name, len(kind)) + kind + struct.pack("=II", 1, 4))
                    self.send(4, 0, struct.pack("=II", 0, 5))
                    return

    def send(self, to, what, body):
        self.socket.sendall(struct.pack("=II", to, (8 + len(body)) << 16 | what) + body)

    def move(self, x, y):
        self.send(5, 1, struct.pack("=IIIII", 0, x, y, 1400, 900))
        self.send(5, 4, b"")

    def button(self, is_down):
        self.send(5, 2, struct.pack("=III", 0, 0x110, is_down))
        self.send(5, 4, b"")


class Wayland(Desk):
    needs = ["sway", "swaymsg"]

    def __init__(self, tmp):
        run = tmp / "run"
        run.mkdir(mode=0o700)
        (tmp / "sway.conf").write_text("output HEADLESS-1 resolution 1400x900\nfor_window [title=\"Source\"] floating enable, move absolute position 20 40\nfor_window [title=\"Drop\"] floating enable, move absolute position 300 40\n")
        super().__init__(tmp, {"XDG_RUNTIME_DIR": str(run), "WLR_BACKENDS": "headless", "WLR_LIBINPUT_NO_DEVICES": "1", "WLR_RENDERER": "pixman", "GDK_BACKEND": "wayland"})
        self.start("sway", "sway", "-c", tmp / "sway.conf")
        found = self.wait("sway", lambda: [p for p in run.glob("sway-ipc.*")] and [p.name for p in run.glob("wayland-*") if not p.name.endswith(".lock")])
        self.env |= {"WAYLAND_DISPLAY": found[0], "SWAYSOCK": str(next(run.glob("sway-ipc.*")))}
        self.pointer = Pointer(str(run / found[0]))
        self.move, self.button = self.pointer.move, self.pointer.button

    def place(self, title):
        def walk(node):
            if node.get("name") == title and node.get("pid"):
                return node["rect"]["x"] + node["window_rect"]["x"], node["rect"]["y"] + node["window_rect"]["y"]
            return next(filter(None, map(walk, node.get("nodes", []) + node.get("floating_nodes", []))), None)
        said = self.run("swaymsg", "-t", "get_tree")
        return walk(json.loads(said)) if said else None

    def arrange(self):
        time.sleep(0.5)


def drag(d, to, via=()):
    """From the source to a place in the window, as a hand does it."""
    x, y = d.source
    d.move(x + 100, y + 100)
    time.sleep(0.1)
    d.button(True)
    for i in range(1, 6):
        d.move(x + 100 + 8 * i, y + 100)
        time.sleep(0.05)
    for a, b in (*via, to):
        for k in range(2, -1, -1):
            d.move(d.window[0] + a - k, d.window[1] + b)
            time.sleep(0.1)
    time.sleep(0.3)
    d.button(False)


def one(what, make, program, tmp):
    missing = [n for n in make.needs if not shutil.which(n)]
    if missing:
        print(f"skipped {what}: needs {', '.join(missing)}")
        return
    d = make(tmp)
    try:
        d.start("window", program)
        source = d.start("source", sys.executable, HERE / "drag_source.py", "/tmp/a b.txt", "/tmp/ü%41.txt")
        if not d.wait("the windows", lambda: d.place("Source") and d.place("Drop")):
            return expect(what, "two windows", None)
        d.arrange()
        d.source, d.window = d.place("Source"), d.place("Drop")
        said, seen = "", lambda: d.said("window")
        for name, to, via, more in [
            ("the outer zone", (300, 100), (), "outer 2\n  /tmp/a b.txt\n  /tmp/ü%41.txt\n"),
            ("the inner zone, over the outer one", (50, 60), ((300, 100),), "inner 2\n  /tmp/a b.txt\n  /tmp/ü%41.txt\n"),
            ("where nobody takes them", (450, 400), ((50, 60),), ""),
            ("a row", (50, 290), (), "row 1 /tmp/a b.txt+/tmp/ü%41.txt\n"),
        ]:
            drag(d, to, via)
            said += more
            d.wait(name, lambda: seen() == said, 5) if more else time.sleep(1)
            expect(f"{what}: {name}", said, seen())
        expect(f"{what}: what the source hears", 1, d.said("source").count("nobody took it"))
        # So many that they come in pieces.
        source.kill()
        source.wait()
        d.start("many", sys.executable, HERE / "drag_source.py", "/tmp/a longer name for a folder/many", "/20000")
        d.wait("the other source", lambda: d.place("Source"))
        d.arrange()
        d.source = d.place("Source")
        drag(d, (300, 100))
        d.wait("many", lambda: seen().endswith("/19999\n"), 20)
        lines = seen()[len(said):].splitlines()
        expect(f"{what}: many", ("outer 20000", 20001, "  /tmp/a longer name for a folder/many/12345"), (lines[0], len(lines), lines[12346]) if len(lines) > 12346 else lines[:3])
    finally:
        d.end()


def main():
    ask = argparse.ArgumentParser()
    ask.add_argument("saanru", nargs="?", default="target/release/saanru")
    ask.add_argument("--only")
    args = ask.parse_args()
    with tempfile.TemporaryDirectory() as folder:
        program = os.path.join(folder, "drop")
        built = subprocess.run([args.saanru, "build", HERE / "drop/main.snru", "-o", program], capture_output=True, text=True)
        if built.returncode:
            sys.exit(built.stderr)
        for what, make in (("x11", X11), ("wayland", Wayland)):
            if args.only in (None, what):
                tmp = Path(folder) / what
                tmp.mkdir()
                one(what, make, program, tmp)
    print(f"dragged files: {bad} wrong")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
