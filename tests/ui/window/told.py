#!/usr/bin/env python3
"""What a program and its desktop say to each other over D-Bus on Linux: this is the desktop, under X11 (Xvfb and openbox) and under Wayland
(sway without a screen), on a bus of its own. It shows notifications and the icon beside the clock as data, chooses in the menu of that, and
starts the program a second time. On macOS it opens files with the program as the Finder does, which nobody sees, since the program is played. That
is all that needs a bundle there and asks the user nothing. `told/events.txt` has what needs no desktop.

usage: python3 -B tests/ui/window/told.py [SAANRU] [--only x11|wayland]
On Linux it needs Xvfb, openbox, xdotool, xprop, sway, dbus-run-session and gi of Python, and says which of them is missing.
"""
import argparse
import json
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent.parent
sys.path.insert(0, str(HERE))
import dragged
from dragged import Desk, expect

ID = "com.example.saanru-told"
NOTES, WATCHER, ICON, MENU = "org.freedesktop.Notifications", "org.kde.StatusNotifierWatcher", "org.kde.StatusNotifierItem", "com.canonical.dbusmenu"
XML = f"""<node><interface name='{NOTES}'>
<method name='Notify'><arg direction='in' type='s'/><arg direction='in' type='u'/><arg direction='in' type='s'/><arg direction='in' type='s'/><arg direction='in' type='s'/><arg direction='in' type='as'/>
<arg direction='in' type='a{{sv}}'/><arg direction='in' type='i'/><arg direction='out' type='u'/></method>
<signal name='ActionInvoked'><arg type='u'/><arg type='s'/></signal><signal name='ActivationToken'><arg type='u'/><arg type='s'/></signal></interface>
<interface name='{WATCHER}'><method name='RegisterStatusNotifierItem'><arg direction='in' type='s'/></method></interface></node>"""


class Bus:
    """The part of the desktop that is on the bus."""

    def __init__(self):
        from gi.repository import Gio, GLib
        self.Gio, self.GLib = Gio, GLib
        self.bus = Gio.bus_get_sync(Gio.BusType.SESSION)
        self.notes, self.icons, self.signals = [], [], []
        info = Gio.DBusNodeInfo.new_for_xml(XML)
        for path, one in (("/org/freedesktop/Notifications", info.interfaces[0]), ("/StatusNotifierWatcher", info.interfaces[1])):
            self.bus.register_object(path, one, self.called, None, None)
        self.bus.signal_subscribe(None, None, None, None, None, 0, lambda c, who, path, interface, name, v: self.signals.append((path, name)))

    def called(self, c, who, path, interface, name, v, call):
        if name == "Notify":
            self.notes.append(v.unpack())
            call.return_value(self.GLib.Variant("(u)", (len(self.notes) + 40,)))
        else:
            self.icons.append(v.unpack()[0])
            call.return_value(None)

    def turn(self):
        while self.GLib.MainContext.default().iteration(False):
            pass

    def ask(self, who, path, interface, name, v=None):
        """What it answers, or the text of the error."""
        out = []
        self.bus.call(who, path, interface, name, v, None, 0, 5000, None, lambda c, r: out.append(r))
        while not out:
            self.turn()
            time.sleep(0.002)
        try:
            return self.bus.call_finish(out[0]).unpack()
        except self.GLib.Error as e:
            return e.message

    def own(self, name, is_on=True):
        self.ask("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "RequestName" if is_on else "ReleaseName", self.GLib.Variant("(su)", (name, 4)) if is_on else self.GLib.Variant("(s)", (name,)))

    def has(self, name):
        return self.ask("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "NameHasOwner", self.GLib.Variant("(s)", (name,)))[0]

    def all(self, who, path, interface):
        return self.ask(who, path, "org.freedesktop.DBus.Properties", "GetAll", self.GLib.Variant("(s)", (interface,)))[0]


class X11(Desk):
    name, needs = "x11", ["Xvfb", "openbox", "xdotool", "xprop"]

    def __init__(self, tmp):
        super().__init__(tmp, {"DISPLAY": ":98"})
        self.start("Xvfb", "Xvfb", ":98", "-screen", "0", "1400x900x24")
        self.wait("Xvfb", lambda: self.run("xdotool", "getdisplaygeometry"))
        self.start("openbox", "openbox")
        time.sleep(0.5)

    def known_as(self):
        ids = self.run("xdotool", "search", "--onlyvisible", "--name", "^Told$").split()
        return self.run("xprop", "-id", ids[0], "WM_CLASS").split("= ")[-1].strip() if ids else None
    known = f'"{ID}", "{ID}"'

    def in_front(self):
        return self.run("xdotool", "getactivewindow", "getwindowpid").strip()


class Wayland(Desk):
    name, needs = "wayland", ["sway", "swaymsg"]

    def __init__(self, tmp):
        at = tmp / "run"
        at.mkdir(mode=0o700)
        (tmp / "sway").write_text("output HEADLESS-1 resolution 1400x900\n")
        super().__init__(tmp, {"XDG_RUNTIME_DIR": str(at), "WLR_BACKENDS": "headless", "WLR_RENDERER": "pixman", "WLR_LIBINPUT_NO_DEVICES": "1"})
        self.start("sway", "sway", "-c", str(tmp / "sway"))
        here = lambda what: next(iter(sorted(p for p in at.glob(what) if not p.name.endswith(".lock"))), None)
        self.env["WAYLAND_DISPLAY"] = str(self.wait("sway", lambda: here("wayland-*")))
        self.env["SWAYSOCK"] = str(self.wait("the socket of sway", lambda: here("sway-ipc.*")))

    def windows(self):
        out, todo = [], [json.loads(self.run("swaymsg", "-r", "-t", "get_tree") or "{}")]
        while todo:
            one = todo.pop()
            out += [one] if one.get("app_id") else []
            todo += one.get("nodes", []) + one.get("floating_nodes", [])
        return out

    def known_as(self):
        return next((w["app_id"] for w in self.windows() if w["name"] == "Told"), None)
    known = ID


def layout(node):
    """The menu as the desktop gets it, a line for each part."""
    out = []

    def go(node, depth):
        id, what, inside = node
        if depth:
            icon = bytes(what["icon-data"])[1:4].decode() if "icon-data" in what else ""
            out.append("  " * (depth - 1) + " ".join(filter(None, [what.get("type", what.get("label")), "on" if what.get("toggle-state") == 1 else "", "" if what.get("enabled", True) else "off", icon, what.get("children-display", "")])))
        for one in inside:
            go(one, depth + 1)
    go(node, 0)
    return out


def find(node, label):
    return node[0] if node[1].get("label") == label else next((id for one in node[2] if (id := find(one, label)) is not None), None)


def session(bus, desk, bundled, plain, tmp):
    V, n = bus.GLib.Variant, desk.name
    bus.icons.clear()
    bus.notes.clear()
    song = tmp / "a b%20é\n.mp3"
    song.write_text("")

    def until(what, is_there, seconds=30):
        def look():
            bus.turn()
            return is_there()
        return desk.wait(f"{n}: {what}", look, seconds)

    def says(name, what, seconds=30):
        until(f"{name} says {what}", lambda: what in desk.said(name).splitlines(), seconds)
    # Stdout of a program that waits for the window is written each time.
    first = desk.start("first", bundled, str(song), "player://list?a=%20", "nothing here")
    says("first", 'opened "player://list?a=%20"')
    expect(f"{n}: what it was started with", ["id " + ID, "opened " + json.dumps(str(song), ensure_ascii=False), 'opened "player://list?a=%20"'], desk.said("first").splitlines())
    until("the window", desk.known_as)
    expect(f"{n}: what the desktop knows it by", desk.known, desk.known_as())

    # The icon and its menu.
    who = until("the icon", lambda: bus.icons and bus.icons[-1])
    is_of = bus.all(who, "/StatusNotifierItem", ICON)
    expect(f"{n}: the icon", (ID, "My_Player", "Active", "ApplicationStatus", False, "/MenuBar", ""), tuple(is_of[k] for k in ("Id", "Title", "Status", "Category", "ItemIsMenu", "Menu", "IconName")))
    expect(f"{n}: its pictures", [(s, s, s * s * 4, True) for s in (22, 32, 64)], [(w, h, len(p), any(p[::4]) and not all(p[::4])) for w, h, p in is_of["IconPixmap"]])
    menu = lambda name, v, of=who: bus.ask(of, "/MenuBar", MENU, name, v)
    tree = lambda of=who: menu("GetLayout", V("(iias)", (0, -1, [])), of)[1]
    press = lambda label, of=who: menu("Event", V("(isvu)", (find(tree(of), label), "clicked", V("s", ""), 0)), of)
    before = ["Play__it", "More submenu", "  Tell PNG", "separator", "Never off", "Hide", "Quit"]
    expect(f"{n}: the menu", before, layout(tree()))
    expect(f"{n}: a part of it", (0, 0), (len(menu("GetLayout", V("(iias)", (0, 0, [])))[1][2]), len(menu("GetLayout", V("(iias)", (find(tree(), "Hide"), -1, [])))[1][2])))
    expect(f"{n}: no such line", "GDBus.Error:org.freedesktop.DBus.Error.InvalidArgs: there is none", menu("GetLayout", V("(iias)", (12345, -1, []))))
    tell = find(tree(), "Tell")
    expect(f"{n}: one line", [(tell, "Tell")], [(i, p["label"]) for i, p in menu("GetGroupProperties", V("(aias)", ([tell], [])))[0]])
    expect(f"{n}: all of them", 7, len(menu("GetGroupProperties", V("(aias)", ([], [])))[0]))
    expect(f"{n}: one property", ("Tell",), menu("GetProperty", V("(is)", (tell, "label"))))
    expect(f"{n}: about to show", ((False,), ([], [])), (menu("AboutToShow", V("(i)", (0,))), menu("AboutToShowGroup", V("(ai)", ([0],)))))
    expect(f"{n}: the menu itself", {"Version": 3, "TextDirection": "ltr", "Status": "normal", "IconThemePath": []}, bus.all(who, "/MenuBar", MENU))
    bus.signals.clear()
    old = find(tree(), "Hide")
    press("Never")
    press("Play__it")
    says("first", "playing true")
    until("a new menu", lambda: ("/MenuBar", "LayoutUpdated") in bus.signals and ("/StatusNotifierItem", "NewIcon") in bus.signals)
    expect(f"{n}: the new menu", ["Play__it on"] + before[1:], layout(tree()))
    expect(f"{n}: a line keeps its number", old, find(tree(), "Hide"))
    bus.ask(who, "/StatusNotifierItem", ICON, "Activate", V("(ii)", (0, 0)))
    says("first", "pressed")
    # What shows icons starts again.
    bus.own(WATCHER, False)
    bus.icons.clear()
    bus.own(WATCHER)
    expect(f"{n}: the icon after a new start of what shows it", who, until("the icon again", lambda: bus.icons and bus.icons[-1]))

    # Notifications.
    menu("EventGroup", V("(a(isvu))", ([(tell, "clicked", V("s", ""), 0)],)))
    says("first", "told true false false")
    app, replaces, icon, title, body, actions, hints, wait = bus.notes[-1]
    expect(f"{n}: the notification", (ID, 0, ID, "Next <1>", 'a &amp; "b"', ["default", ""], {"desktop-entry": ID}, -1), (app, replaces, icon, title, body, actions, hints, wait))
    say = lambda name, *v: bus.bus.emit_signal(None, "/org/freedesktop/Notifications", NOTES, name, V("(us)", v))
    say("ActionInvoked", 7, "default")
    say("ActivationToken", 41, "some-token")
    say("ActionInvoked", 41, "default")
    says("first", "started again")
    expect(f"{n}: a notification without words", ("", ""), bus.notes[-1][3:5])
    expect(f"{n}: only for its own", 1, desk.said("first").count("started again"))

    # A second start. The first one gets all of it, and comes to the front.
    other = desk.start("other", plain)
    says("other", "id " + ID)
    theirs = until("the icon of the other one", lambda: bus.icons[-1] != who and bus.icons[-1])
    if n == "x11":
        until("the other window in front", lambda: desk.in_front() == str(other.pid))
    second = desk.start("second", bundled, "a b", str(song), "http://x.y/%41", "zażółć:x")
    expect(f"{n}: the second one ends", 0, until("the end of the second one", lambda: second.poll() is not None and [second.returncode]) and second.returncode)
    says("first", 'opened "http://x.y/%41"')
    expect(f"{n}: it says nothing", "id " + ID, desk.said("second").strip())
    expect(f"{n}: the first one has its files", ["opened " + json.dumps(str(song), ensure_ascii=False), 'opened "http://x.y/%41"'], desk.said("first").splitlines()[-2:])
    if n == "x11":
        expect(f"{n}: the first one in front", str(first.pid), until("the first one in front", lambda: desk.in_front() == str(first.pid)) and desk.in_front())
    third = desk.start("third", bundled)
    until("the end of the third one", lambda: third.poll() is not None)
    until("it is started again", lambda: desk.said("first").count("started again") == 2)
    expect(f"{n}: one that is not in a bundle goes on", None, other.poll())
    # The first one hangs, so this one opens a window of its own.
    first.send_signal(signal.SIGSTOP)
    fourth = desk.start("fourth", bundled, str(song))
    says("fourth", "opened " + json.dumps(str(song), ensure_ascii=False))
    until("its icon", lambda: bus.icons[-1] not in (who, theirs))
    expect(f"{n}: instead of one that hangs", None, fourth.poll())
    fourth.kill()
    first.send_signal(signal.SIGCONT)

    press("Hide")
    says("first", "no tray")
    until("no icon", lambda: not bus.has(who))
    expect(f"{n}: the icon is gone", False, bus.has(who))
    # Quit in the menu of the icon.
    press("Tell", theirs)
    says("other", "told true false false")
    press("Quit", theirs)
    until("the end of the other one", lambda: other.poll() is not None)
    expect(f"{n}: quit", (0, "end"), (other.poll(), desk.said("other").splitlines()[-1]))
    first.kill()


def opened(tmp):
    """macOS starts the program for a file, and tells the one that runs of the next one and of a second start."""
    song, second, said = tmp / "s é%.txt", tmp / "b.txt", tmp / "said"
    song.write_text("")
    second.write_text("")
    app = tmp / "told/dist/told.app"
    line = lambda path: "opened " + json.dumps(str(path), ensure_ascii=False)

    def until(*want):
        end = time.monotonic() + 60
        while time.monotonic() < end and not (said.exists() and len(said.read_text().splitlines()) >= len(want)):
            time.sleep(0.05)
        expect("what it hears", list(want), said.read_text().splitlines() if said.exists() else None)
    try:
        subprocess.run(["open", "--env", "SAANRU_UI_PLAY=wait 600000", "--stdout", said, "-a", app, song], check=True)
        until("id " + ID, line(song))
        subprocess.run(["open", "-a", app], check=True)
        until("id " + ID, line(song), "notify: : ", "started again")
        subprocess.run(["open", "-a", app, second], check=True)
        until("id " + ID, line(song), "notify: : ", "started again", line(second))
    finally:
        subprocess.run(["pkill", "-f", str(app)])
        # The system forgets the app, which is gone after this.
        subprocess.run(["/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister", "-u", app])


def main():
    ask = argparse.ArgumentParser()
    ask.add_argument("saanru", nargs="?", default=str(ROOT / "target/release/saanru"))
    ask.add_argument("--only", choices=["x11", "wayland"])
    args = ask.parse_args()
    saanru = os.path.abspath(args.saanru)
    if sys.platform == "darwin":
        with tempfile.TemporaryDirectory() as folder:
            tmp = Path(folder).resolve()
            shutil.copytree(HERE / "told", tmp / "told")
            made = subprocess.run([saanru, "bundle", "main.snru"], cwd=tmp / "told", capture_output=True, text=True)
            if made.returncode:
                sys.exit(made.stderr)
            opened(tmp)
        print(f"told: {dragged.bad} wrong")
        return 1 if dragged.bad else 0
    try:
        import gi
        gi.require_version("Gio", "2.0")
    except ImportError:
        print("skipped: it needs gi of Python: apt install python3-gi")
        return 0
    if not shutil.which("dbus-run-session"):
        print("skipped: it needs dbus-run-session")
        return 0
    if "TOLD_BUS" not in os.environ:
        env = os.environ | {"TOLD_BUS": "1"}
        # Nothing starts by itself on this bus, so it is the same on every machine.
        with tempfile.NamedTemporaryFile("w", suffix=".conf") as config:
            config.write("""<busconfig><type>session</type><listen>unix:tmpdir=/tmp</listen><policy context="default"><allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/></policy></busconfig>""")
            config.flush()
            return subprocess.run(["dbus-run-session", "--config-file", config.name, "--", sys.executable, "-B", __file__, saanru, *(["--only", args.only] if args.only else [])], env=env).returncode
    done, bus = 0, Bus()
    bus.own(NOTES)
    bus.own(WATCHER)
    with tempfile.TemporaryDirectory() as folder:
        tmp = Path(folder).resolve()
        shutil.copytree(HERE / "told", tmp / "told")
        for command in (["bundle", "main.snru"], ["build", "main.snru", "-o", "plain"]):
            made = subprocess.run([saanru, *command], cwd=tmp / "told", capture_output=True, text=True)
            if made.returncode:
                sys.exit(made.stderr)
        bundled = str(next((tmp / "told/dist").glob("*/bin/told")))
        for kind in (X11, Wayland):
            if args.only not in (None, kind.name):
                continue
            missing = [p for p in kind.needs if not shutil.which(p)]
            if missing:
                print(f"skipped {kind.name}: it needs {', '.join(missing)}")
                continue
            at = tmp / kind.name
            at.mkdir()
            desk = kind(at)
            try:
                session(bus, desk, bundled, str(tmp / "told/plain"), at)
            finally:
                desk.end()
            done += 1
    print(f"told: {done} desktops, {dragged.bad} wrong")
    return 1 if dragged.bad else 0


if __name__ == "__main__":
    sys.exit(main())
