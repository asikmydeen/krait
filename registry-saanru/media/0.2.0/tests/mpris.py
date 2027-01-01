#!/usr/bin/env python3
"""The package on Linux, as desktops and `playerctl` see it: a bus of its own, the player of `player.snru`, and
a client that calls its methods, reads its properties and hears its signals. It needs `dbus-daemon` and the
module `gi` for Python (`python3-gi`), and uses `playerctl` too if it is there, and `Xvfb` for a window.
mpris.py [SAANRU] [--cc-flags FLAGS] [--under COMMAND]"""
import argparse
import atexit
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
import xml.etree.ElementTree as ET
from pathlib import Path
from urllib.parse import unquote, urlparse

from gi.repository import Gio, GLib

HERE = Path(__file__).resolve().parent
ROOT = "org.mpris.MediaPlayer2"
PLAYER = ROOT + ".Player"
PATH = "/org/mpris/MediaPlayer2"
ID = "org.example.player"
PNG = bytes.fromhex("89504e470d0a1a0a0000000d49484452000000010000000108060000001f15c4890000000d49444154789c63386164f41f00051e022c2547f9700000000049454e44ae426082")
failures = []
checks = 0


def expect(what, want, got):
    global checks
    checks += 1
    if want != got:
        failures.append(f"{what}\n    want {want!r}\n    got  {got!r}")


class Bus:
    """A `dbus-daemon` for this test alone."""

    def __init__(self):
        self.daemon = subprocess.Popen(["dbus-daemon", "--session", "--nofork", "--print-address"], stdout=subprocess.PIPE, text=True)
        self.address = self.daemon.stdout.readline().strip()
        atexit.register(self.end)

    def connect(self):
        flags = Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION
        c = Gio.DBusConnection.new_for_address_sync(self.address, flags, None, None)
        c.set_exit_on_close(False)
        return c

    def end(self):
        self.daemon.kill()
        self.daemon.wait()


class Player:
    def __init__(self, program, under, env, id=ID):
        self.p = subprocess.Popen([*under, program, id], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, env=env)
        self.said = []
        threading.Thread(target=self.read, daemon=True).start()
        self.hears("open")

    def read(self):
        for line in self.p.stdout:
            self.said.append(line.rstrip("\n"))

    def hears(self, *lines, within=10):
        """The next lines of the player."""
        end = time.time() + within
        while len(self.said) < len(lines) and time.time() < end and self.p.poll() is None:
            time.sleep(0.002)
        time.sleep(0.02 if not lines else 0)
        got, self.said = self.said, []
        return got

    def does(self, *lines):
        for line in lines:
            self.p.stdin.write(line + "\n")
        self.p.stdin.flush()
        return self.hears(*lines)

    def ends(self):
        self.p.stdin.close()
        status = self.p.wait(30)
        return status, self.p.stderr.read()


class Client:
    """What a panel of a desktop does."""

    def __init__(self, bus, name=f"{ROOT}.{ID}"):
        self.c, self.name, self.heard = bus.connect(), name, []
        self.c.signal_subscribe(None, None, None, PATH, None, Gio.DBusSignalFlags.NONE, lambda c, who, path, interface, what, args: self.heard.append((what, args.unpack())))
        self.call("org.freedesktop.DBus", "/", "org.freedesktop.DBus", "GetId")

    def call(self, name, path, interface, what, args=None):
        """The answer, or the name of the error."""
        try:
            got = self.c.call_sync(name, path, interface, what, args, None, Gio.DBusCallFlags.NO_AUTO_START, 5000, None)
            return got.unpack()
        except GLib.Error as e:
            return Gio.DBusError.get_remote_error(e)

    def does(self, what, args=None):
        return self.call(self.name, PATH, PLAYER, what, args)

    def get(self, what, interface=PLAYER):
        got = self.call(self.name, PATH, "org.freedesktop.DBus.Properties", "Get", GLib.Variant("(ss)", (interface, what)))
        return got[0] if isinstance(got, tuple) else got

    def all(self, interface=PLAYER):
        return self.call(self.name, PATH, "org.freedesktop.DBus.Properties", "GetAll", GLib.Variant("(s)", (interface,)))[0]

    def names(self):
        return sorted(n for n in self.call("org.freedesktop.DBus", "/", "org.freedesktop.DBus", "ListNames")[0] if n.startswith(ROOT))

    def signals(self, wait=0.15, count=99):
        """What came: the properties that changed, together, and where it jumped to."""
        end = time.time() + wait
        while time.time() < end and len(self.heard) < count:
            GLib.MainContext.default().iteration(False)
            time.sleep(0.001)
        heard, self.heard = self.heard, []
        changed, jumps = {}, []
        for what, args in heard:
            if what == "PropertiesChanged":
                expect("whose properties changed", (PLAYER, []), (args[0], args[2]))
                changed.update(args[1])
            else:
                jumps.append((what, args[0] / 1e6))
        return changed, jumps


def near(what, want, got, by=0.15):
    expect(f"{what}: about {want}", True, want - 0.001 <= got <= want + by or f"{got}")


def cover_of(metadata):
    return Path(unquote(urlparse(metadata["mpris:artUrl"]).path))


def test_player(bus, start, runtime, slow):
    p = start()
    c = Client(bus)
    expect("its name", [f"{ROOT}.{ID}"], c.names())
    expect("the program", {"CanQuit": False, "CanRaise": False, "HasTrackList": False, "Identity": "A Player", "DesktopEntry": ID, "SupportedUriSchemes": [], "SupportedMimeTypes": []}, c.all(ROOT))
    no_track = {"mpris:trackid": PATH + "/TrackList/NoTrack"}
    keys = ("CanGoNext", "CanGoPrevious", "CanPlay", "CanPause", "CanSeek")
    expect("before anything plays", {"PlaybackStatus": "Stopped", "Rate": 1.0, "MinimumRate": 1.0, "MaximumRate": 1.0, "Metadata": no_track, "Volume": 1.0, "Position": 0,
                                     **dict.fromkeys(keys, False), "CanControl": True}, c.all())

    # Each property that it describes is there, with that type. Tools find it from the top.
    for path, child in (("/", "org"), ("/org", "mpris"), ("/org/mpris", "MediaPlayer2")):
        xml = c.call(c.name, path, "org.freedesktop.DBus.Introspectable", "Introspect")[0]
        expect(f"below {path}", [child], [n.get("name") for n in ET.fromstring(xml).findall("node")])
    about = ET.fromstring(c.call(c.name, PATH, "org.freedesktop.DBus.Introspectable", "Introspect")[0])
    for i in about.findall("interface"):
        if not i.get("name").startswith(ROOT):
            continue
        described = {x.get("name"): x.get("type") for x in i.findall("property")}
        got = c.c.call_sync(c.name, PATH, "org.freedesktop.DBus.Properties", "GetAll", GLib.Variant("(s)", (i.get("name"),)), None, 0, 5000, None).get_child_value(0)
        types = {got.get_child_value(n).get_child_value(0).get_string(): got.get_child_value(n).get_child_value(1).get_variant().get_type_string() for n in range(got.n_children())}
        expect(f"the types of {i.get('name')}", described, types)

    # Nobody is asked for what the program does not take.
    for what in ("Play", "Pause", "PlayPause", "Stop", "Next", "Previous"):
        expect(f"{what} that it does not take", (), c.does(what))
    expect("no command", [], p.hears())
    p.does("take|next|on", "take|next|on", "take|seek|on")
    expect("a key that it takes", ({**dict.fromkeys(keys, False), "CanGoNext": True}, []), c.signals())
    p.does("take all")
    expect("all keys", ({**dict.fromkeys(keys, True), "CanSeek": False}, []), c.signals())

    # A track with all that it can have.
    (runtime / "in.png").write_bytes(PNG)
    expect("shows", ["done"], p.does(f"show|Só Wh\"at|Miles Davis|Kind of Blue|100|{runtime / 'in.png'}"))
    changed, jumps = c.signals()
    first = changed["Metadata"]
    cover = cover_of(first)
    expect("a track", ({"xesam:title": "Só Wh\"at", "xesam:artist": ["Miles Davis"], "xesam:album": "Kind of Blue", "mpris:length": 100_000_000}, "Paused", True, []),
           ({k: v for k, v in first.items() if k not in ("mpris:trackid", "mpris:artUrl")}, changed["PlaybackStatus"], changed["CanSeek"], jumps))
    expect("its cover", (PNG, 0o600, runtime), (cover.read_bytes(), cover.stat().st_mode & 0o777, cover.parent))
    expect("the same when asked", first, c.get("Metadata"))

    # Time goes on by itself.
    p.does("playing|0|1")
    expect("plays", ({"PlaybackStatus": "Playing"}, []), c.signals(0.5))
    near("where it is", 0.5, c.get("Position") / 1e6, 0.3 * slow)
    p.does("playing|40|2")
    began = time.time()
    changed, jumps = c.signals(0.5)
    expect("faster", {"Rate": 2.0, "MinimumRate": 1.0, "MaximumRate": 2.0}, changed)
    expect("one jump", ["Seeked"], [j[0] for j in jumps])
    near("where to", 40, jumps[0][1], 0.2 * slow)
    near("twice as fast", 40 + 2 * (time.time() - began), c.get("Position") / 1e6, 0.3 * slow)
    p.does("paused|50")
    expect("stands still", ({"PlaybackStatus": "Paused"}, [("Seeked", 50.0)]), c.signals())
    expect("and stays there", [50_000_000] * 2, [c.get("Position"), time.sleep(0.1) or c.get("Position")])
    p.does("playing|50.05|1", "playing|50.1|1", "playing|50|1")
    expect("the clocks differ a little", [], c.signals()[1])
    p.does("playing|99.9|1")
    c.signals(0.4)
    expect("not beyond the end", 100_000_000, c.get("Position"))
    p.does("paused|1e300")
    expect("a time that is none", 0, c.get("Position"))
    p.does("paused|-5")
    expect("nor is one before the beginning", 0, c.get("Position"))
    c.signals()

    # What the user presses.
    for what, want in (("Play", "Play"), ("Pause", "Pause"), ("PlayPause", "Toggle"), ("Stop", "Stop"), ("Next", "Next"), ("Previous", "Previous")):
        expect(what, ((), [f"media::Command::{want}"]), (c.does(what), p.hears(want)))
    p.does("paused|30")
    track = first["mpris:trackid"]
    seek = lambda x: c.does("Seek", GLib.Variant("(x)", (int(x * 1e6),)))
    go = lambda t, x: c.does("SetPosition", GLib.Variant("(ox)", (t, int(x * 1e6))))
    for what, got, want in (("forward", lambda: seek(5.25), "SeekTo(35.250000)"), ("back", lambda: seek(-10), "SeekTo(20.000000)"), ("before the beginning", lambda: seek(-40), "SeekTo(0.000000)"),
                            ("beyond the end", lambda: seek(71), "Next"), ("to a place", lambda: go(track, 12.5), "SeekTo(12.500000)"), ("to the start", lambda: go(track, 0), "SeekTo(0.000000)")):
        expect(f"seek {what}", ((), [f"media::Command::{want}"]), (got(), p.hears(want)))
    expect("places that are none", [(), (), ()], [go(track, 101), go(track, -1), go("/org/saanru/media/track/99", 5)])
    expect("nor commands", [], p.hears())
    expect("a wrong argument", ["org.freedesktop.DBus.Error.InvalidArgs"] * 2, [c.does("Seek", GLib.Variant("(s)", ("x",))), c.does("Seek")])
    expect("other errors", ["org.freedesktop.DBus.Error.UnknownMethod", "org.freedesktop.DBus.Error.UnknownProperty", "org.freedesktop.DBus.Error.PropertyReadOnly", "org.freedesktop.DBus.Error.UnknownMethod"],
           [c.does("Dance"), c.get("Mood"), c.call(c.name, PATH, "org.freedesktop.DBus.Properties", "Set", GLib.Variant("(ssv)", (PLAYER, "Volume", GLib.Variant("d", 0.5)))),
            c.call(c.name, "/other", PLAYER, "Play")])

    # A program that takes less gets what it can do instead.
    p.does("take|play|off", "take|pause|off", "take|stop|off")
    p.hears()
    expect("only a toggle: play", ["media::Command::Toggle"], (c.does("Play"), p.hears(1))[1])
    expect("it is paused already", [], (c.does("Pause"), c.does("Stop"), p.hears())[2])
    p.does("playing|0|1", "take|toggle|off", "take|pause|on")
    expect("only a pause", ["media::Command::Pause"] * 2, (c.does("PlayPause"), c.does("Stop"), p.hears(1, 1))[2])
    c.signals()

    # The next track is another one, and goes on playing. A text that is no UTF-8 is repaired.
    p.p.stdin.flush()
    p.p.stdin.buffer.write(b"show|\xff a\xc3|\xed\xa0\x80\xf0\x9f\x8e\xb5||0|\n")
    p.p.stdin.buffer.flush()
    p.hears("done")
    changed, jumps = c.signals()
    expect("the next track", ({"xesam:title": "� a�", "xesam:artist": ["���🎵"]}, True, []),
           ({k: v for k, v in changed["Metadata"].items() if k != "mpris:trackid"}, changed["Metadata"]["mpris:trackid"] != track, jumps))
    expect("it goes on", ("Playing", False), (c.get("PlaybackStatus"), cover.exists()))
    (runtime / "in.gif").write_bytes(b"GIF89a")
    expect("a cover that is none", ["error: the cover is neither a JPEG nor a PNG"], p.does(f"show|Third|||10|{runtime / 'in.gif'}"))
    expect("the rest is shown", "Third", c.get("Metadata")["xesam:title"])

    # Another program with the same id, and one that is slow.
    c.signals()
    q = start()
    expect("two of them", [f"{ROOT}.{ID}", f"{ROOT}.{ID}.instance{q.p.pid}"], c.names())
    expect("the second ends", (0, ""), q.ends())
    expect("one is left", [f"{ROOT}.{ID}"], c.names())
    if shutil.which("playerctl"):
        env = {**os.environ, "DBUS_SESSION_BUS_ADDRESS": bus.address}
        ctl = lambda *a: subprocess.run(["playerctl", "-p", ID, *a], env=env, capture_output=True, text=True).stdout.strip()
        p.does("take all", "show|Song|Band|Record|200|", "paused|30")
        expect("playerctl reads", ("Paused", "Band - Song (Record) 200000000", "30.000000"), (ctl("status"), ctl("metadata", "--format", "{{artist}} - {{title}} ({{album}}) {{mpris:length}}"), ctl("position")))
        p.hears()
        for args, want in ((["play"], "Play"), (["next"], "Next"), (["play-pause"], "Toggle"), (["position", "45"], "SeekTo(45.000000)"), (["position", "10-"], "SeekTo(20.000000)")):
            ctl(*args)
            expect(f"playerctl {args}", [f"media::Command::{want}"], p.hears(want))
        c.signals()
    else:
        print("playerctl is not here, so it was not tried")

    p.does("clear")
    changed, jumps = c.signals()
    expect("nothing plays", ("Stopped", no_track, False, []), (changed["PlaybackStatus"], changed["Metadata"], changed["CanSeek"], jumps))
    p.does("playing|5|1")
    expect("without a track there is nothing to play", (({}, []), "Stopped"), (c.signals(), c.get("PlaybackStatus")))
    p.does(f"show|Last|||0|{runtime / 'in.png'}")
    c.signals()
    expect("the end", (0, ""), p.ends())
    expect("its name is gone", [], c.names())
    expect("no file is left", ["in.gif", "in.png"], sorted(f.name for f in runtime.iterdir() if f.name.startswith(("in.", "saanru"))))


def test_without_bus(start, env):
    for more, want in (({"DBUS_SESSION_BUS_ADDRESS": "", "XDG_RUNTIME_DIR": "/nowhere"}, "there is no session bus"), ({"DBUS_SESSION_BUS_ADDRESS": "unix:path=/nowhere"}, "cannot join the session bus: "),
                       ({"DBUS_SESSION_BUS_ADDRESS": "x"}, "cannot join the session bus: ")):
        r = start(env={**env, **more}, wait=False)
        expect(f"without a bus: {more}", (1, "", True), (r.returncode, r.stdout, want in r.stderr or r.stderr))
    bus = Bus()
    p = start(env={**env, "DBUS_SESSION_BUS_ADDRESS": bus.address})
    p.does("take all", "show|a|||10|", "playing|0|1")
    bus.end()
    time.sleep(0.05)
    expect("the bus goes away", ["done"] * 3, p.does("show|b|||10|", "paused|1", "clear"))
    ticks = lambda: sum(map(int, Path(f"/proc/{p.p.pid}/stat").read_text().rsplit(")", 1)[1].split()[11:13]))
    before = ticks()
    time.sleep(0.5)
    expect("it does not wait in circles", True, ticks() - before < 10)
    expect("and it ends as always", (0, ""), p.ends())


def test_window(bus, program, env):
    """The example: a window hears what the user presses elsewhere, and its button shows there."""
    if not shutil.which("Xvfb"):
        print("Xvfb is not here, so the window was not tried")
        return
    read, write = os.pipe()
    screen = subprocess.Popen(["Xvfb", "-displayfd", str(write), "-screen", "0", "800x600x24"], pass_fds=[write], stderr=subprocess.DEVNULL)
    os.close(write)
    try:
        env = {**env, "DISPLAY": ":" + os.read(read, 20).decode().strip(), "SAANRU_UI_PLAY": "wait 300;click 60 150;wait 3000;quit"}
        env.pop("WAYLAND_DISPLAY", None)
        p = subprocess.Popen([program], env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        name = ROOT + ".com.example.player"
        c = Client(bus, name)
        end = time.time() + 20
        while name not in c.names() and time.time() < end and p.poll() is None:
            time.sleep(0.01)

        def becomes(what, want):
            end = time.time() + 5
            got = None
            while got != want and time.time() < end:
                got = (c.get("PlaybackStatus"), c.get("Metadata")["xesam:title"], c.get("CanGoPrevious"), c.get("CanGoNext"))
                time.sleep(0.005)
            expect(what, want, got)

        becomes("the button of the window", ("Playing", "So What", False, True))
        c.does("Next")
        becomes("next", ("Playing", "Naima", True, True))
        c.does("PlayPause")
        becomes("pause", ("Paused", "Naima", True, True))
        c.does("Seek", GLib.Variant("(x)", (300_000_000,)))
        becomes("beyond the end of a song", ("Paused", "Epistrophy", True, False))
        c.does("Seek", GLib.Variant("(x)", (60_000_000,)))
        time.sleep(0.2)
        expect("seek", 60_000_000, c.get("Position"))
        out, err = p.communicate(timeout=30)
        expect("the window ends", (0, "", ""), (p.returncode, out, err))
        expect("and its player with it", [], c.names())
    finally:
        os.close(read)
        screen.kill()
        screen.wait()


def main():
    a = argparse.ArgumentParser()
    a.add_argument("saanru", nargs="?", default="saanru")
    a.add_argument("--cc-flags", default="")
    a.add_argument("--under", default="", help="valgrind and its flags")
    args = a.parse_args()
    saanru = os.path.abspath(args.saanru) if "/" in args.saanru else args.saanru
    signal.alarm(300)
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        runtime = tmp / "run é"
        runtime.mkdir()
        flags = ["--cc-flags", args.cc_flags] if args.cc_flags else []
        for name, path in (("player", HERE / "player.snru"), ("again", HERE / "again.snru"), ("window", HERE.parent / "examples" / "player.snru")):
            subprocess.run([saanru, "build", str(path), "-o", str(tmp / name), *flags], check=True, stdout=subprocess.DEVNULL)
        under = args.under.split()
        bus = Bus()
        base = {**os.environ, "DBUS_SESSION_BUS_ADDRESS": bus.address, "XDG_RUNTIME_DIR": str(runtime)}

        def start(env=base, wait=True):
            if wait:
                return Player(str(tmp / "player"), under, env)
            return subprocess.run([*under, str(tmp / "player"), ID], env=env, capture_output=True, text=True, stdin=subprocess.DEVNULL)

        try:
            test_player(bus, start, runtime, 5 if under else 1)
        except (OSError, KeyError, IndexError, TypeError) as e:
            # A step before it went wrong, and says more.
            failures.append(f"the test stopped with {e!r}")
        test_without_bus(start, base)
        (tmp / "cover.png").write_bytes(PNG)
        r = subprocess.run([*under, str(tmp / "again"), str(tmp / "cover.png"), "20" if under else "300"], env=base, capture_output=True, text=True)
        expect("a session again and again leaves no thread and no file", (0, "0 0\n", "", []), (r.returncode, r.stdout, r.stderr, [f.name for f in runtime.iterdir() if f.name.startswith("saanru")]))
        if not under and not flags:
            test_window(bus, str(tmp / "window"), base)
        bus.end()
    if failures:
        print("FAIL (media):")
        for f in failures:
            print("  " + f)
        sys.exit(1)
    print(f"media on Linux: {checks} of {checks} checks passed")


main()
