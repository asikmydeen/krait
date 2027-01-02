"""Programs of Saanru on an iPhone of Xcode's simulator, which this makes for itself and takes away again.
usage: python3 -B tests/mobile/simulator.py SAANRU [--bundle | --touch | --plays [NAME ..] | --all]
Without more, the library of pixels in an app of UIKit. --bundle: what `saanru new --ui` makes, bundled and installed. --touch: XCUITest uses
`touch/main.snru` as fingers do. --plays: programs of `tests/ui/window` with the same steps as in a window of a Mac print the same, and their
pictures are right. --all: one after the other on one phone, since a Mac of CI needs minutes to turn on a new one."""
import argparse
import contextlib
import functools
import json
import os
import platform
import plistlib
import subprocess
import tempfile
import time
from pathlib import Path

repo = Path(__file__).resolve().parents[2]
bundle_id = "org.saanrulang.tests.pixels"
# What is played, with what it prints if that has another name, and what looks at its pictures. What needs a menu bar, the pointer or the icons beside the clock is not here.
PLAYS = {
    "main": ("events",), "edit": ("edit",), "looks": ("looks",), "dialog": ("dialog",), "pointer": ("pointer",), "rows": ("rows",), "sticky": ("sticky",), "quit": ("quit", "quit_expected.linux.txt"), "bidi": ("bidi",),
    "tasks": ("tasks",), "worker": ("worker",), "controls/main": ("controls/events", None, "controls/controls.py", 4), "windows": ("windows", None, "windows.py", 3), "letters/main": ("letters/events", None, "letters/letters.py", 2),
    "surfaces/main": ("surfaces/events", None, "surfaces/surfaces.py check", 0), "graphics": ("graphics", None, "graphics.py check", 4), "canvas": ("canvas", None, "canvas.py", 2),
}

# Two taps, a name and the key that ends it, with the touch program on a phone as it is, and what that prints.
TAPS, TAPPED = "wait 300;click 50 100;click 50 100;click 100 160;type Ada;key 1;wait 900", "tap 1\ntap 2\nname Ada\ndone Ada\n"


def run(*args, timeout=600, **more):
    since = time.monotonic()
    result = subprocess.run(list(map(str, args)), text=True, stdout=subprocess.PIPE, timeout=timeout, **more)
    if time.monotonic() - since > 60:
        print(f"{time.monotonic() - since:.0f} s for {' '.join(map(str, args))[:150]}", flush=True)
    if result.returncode:
        raise RuntimeError(f"{args[0]} exited {result.returncode}\n{result.stdout[-4000:]}")
    return result.stdout.strip()


def sim(*args, timeout=600):
    return run("xcrun", "simctl", *args, timeout=timeout)


def build(tmp, saanru):
    app = tmp / "PixelHost.app"
    app.mkdir()
    info = {"CFBundleIdentifier": bundle_id, "CFBundleVersion": "1", "CFBundleName": "PixelHost",
            "CFBundleExecutable": "PixelHost", "CFBundlePackageType": "APPL", "CFBundleShortVersionString": "1",
            "MinimumOSVersion": "17.0", "CFBundleSupportedPlatforms": ["iPhoneSimulator"],
            "UIDeviceFamily": [1], "UILaunchScreen": {}}
    info["UIApplicationSceneManifest"] = {
        "UIApplicationSupportsMultipleScenes": False,
        "UISceneConfigurations": {"UIWindowSceneSessionRoleApplication": [
            {"UISceneConfigurationName": "Pixels", "UISceneDelegateClassName": "PixelScene"}]}}
    (app / "Info.plist").write_bytes(plistlib.dumps(info))
    run(saanru, "build", repo / "examples/compute/pixels.snru", "--lib", "--strict-exports",
        "--emit-c", tmp / "pixels.c", "-o", tmp / "pixels.dylib")
    clang = ["xcrun", "--sdk", "iphonesimulator", "clang", "-target",
             f"{platform.machine()}-apple-ios17.0-simulator", "-O2"]
    run(*clang, "-std=c11", "-c", tmp / "pixels.c", "-o", tmp / "pixels.o")
    run(*clang, "-I", tmp, "-fobjc-arc", repo / "tests/mobile/host.m", tmp / "pixels.o",
        "-framework", "UIKit", "-framework", "Foundation", "-o", app / "PixelHost")
    run("codesign", "--force", "--sign", "-", app)
    return app


def rests():
    """A phone that is new has much to do for itself after it says that it is on: on our Mac that was 400 s of one core. Where there are few of them, no program and no tool of Xcode gets
    anywhere meanwhile, so this waits for it."""
    since, quiet = time.monotonic(), 0
    while quiet < 3 and time.monotonic() - since < 1200:
        time.sleep(5)
        busy = sum(float(l.split()[0].replace(",", ".")) for l in run("ps", "-axo", "pcpu=,comm=").splitlines() if ".simruntime/" in l)
        quiet = quiet + 1 if busy < 50 else 0
    print(f"the new phone {'rests' if quiet else 'is still busy'} after {time.monotonic() - since:.0f} s", flush=True)


@contextlib.contextmanager
def phone():
    """The newest iPhone that Xcode has a system for, turned on: its identifier and what it is."""
    runtimes = json.loads(sim("list", "runtimes", "--json"))["runtimes"]
    pairs = [(r, d) for r in runtimes if r.get("isAvailable") and r.get("platform") == "iOS"
             for d in r.get("supportedDeviceTypes", []) if d["name"].startswith("iPhone ") and d["name"][7:].isdigit()]
    if not pairs:
        raise RuntimeError("install an iOS simulator runtime in Xcode")
    runtime, device = max(pairs, key=lambda p: (tuple(map(int, p[0]["version"].split("."))), int(p[1]["name"][7:])))
    udid = sim("create", f"Saanru test {os.getpid()}", device["identifier"], runtime["identifier"])
    # With a keyboard for words that are put together. Only a phone that is turned on for the first time reads this.
    settings = Path.home() / "Library/Developer/CoreSimulator/Devices" / udid / "data/Library/Preferences/.GlobalPreferences.plist"
    settings.parent.mkdir(parents=True, exist_ok=True)
    settings.write_bytes(plistlib.dumps({"AppleKeyboards": ["en_US@sw=QWERTY;hw=Automatic", "ja_JP-Romaji@sw=QWERTY-Japanese;hw=Automatic"], "AppleKeyboardsExpanded": 1}))
    try:
        sim("boot", udid)
        sim("bootstatus", udid, "-b", timeout=1200)
        if os.cpu_count() < 8:
            rests()
        # No program hears of the first change of this on a new phone, also none that is only UIKit.
        for look in ("dark", "light"):
            sim("ui", udid, "appearance", look)
            time.sleep(1)
        yield udid, f"{device['name']}, iOS {runtime['version']}"
    finally:
        with contextlib.suppress(subprocess.TimeoutExpired):
            subprocess.run(["xcrun", "simctl", "shutdown", udid], capture_output=True, timeout=300)
        sim("delete", udid)


# Each of these tests one part on the phone `udid`, and returns what it has shown.

def pixels(tmp, saanru, udid):
    sim("install", udid, build(tmp, saanru))
    log = tmp / "simulator.log"
    sim("launch", f"--stderr={log}", udid, bundle_id)
    result = Path(sim("get_app_container", udid, bundle_id, "data")) / "Documents/result.json"
    for _ in range(180):
        if result.exists():
            break
        time.sleep(0.5)
    if not result.exists():
        raise RuntimeError("UIKit host produced no report: " + (log.read_text() if log.exists() else "no console output"))
    report = json.loads(result.read_text())
    assert report["events"] == [[s, "Green channel", s, True] for s in ("86", "255", "Invalid pixel")], report
    assert report["disposed"], report
    return "UIKit input, text, accessibility and disposal passed"


def xcuitest(udid, tmp, name):
    run("xcodebuild", "-project", repo / "tests/mobile/BundleUI.xcodeproj", "-scheme", "BundleUI", "-destination", f"id={udid}", "-derivedDataPath", tmp / "xcode",
        "-parallel-testing-enabled", "NO", f"-only-testing:BundleUI/BundleUI/{name}", "test", timeout=1200)


OPENS = """mod std;
use std::ui::{Inbox, Ui};
use std::vec::Vec;

struct Model { said: String }
enum Msg { Here, Open(Vec<String>) }

fn update(m: &mut Model, msg: Msg, inbox: &Inbox<Msg>) { match msg { Msg::Here => println("here"), Msg::Open(all) => { for p in all { m.said = file_read(p); print(m.said); } } } }

fn view(m: &Model) -> Ui<Msg> { ui { text(m.said) } }

fn main() {
    let inbox = Inbox::new<Msg>();
    std::ui::app::on_open(&inbox, |all: Vec<String>| -> Msg { Msg::Open(all) });
    inbox.send(Msg::Here);
    std::ui::run_as(std::ui::options("Opens"), Model { said: str_new() }, inbox, update, view);
}
"""


def bundle(tmp, saanru, udid):
    project = tmp / "notebook"
    run(saanru, "new", "--ui", project)
    app, = json.loads(run(saanru, "bundle", project, "--target", "ios-simulator", "-o", tmp / "dist", "--json"))["made"]
    run("codesign", "--verify", "--strict", app)
    # One without a window runs as in a terminal, also if it has the library of the system for views.
    plain = tmp / "plain"
    plain.mkdir()
    (plain / "saanru.toml").write_text('[package]\nname = "plain"\nentry = "main.snru"\n\n[link.ios]\nframeworks = ["UIKit"]\n')
    (plain / "main.snru").write_text('fn main() -> i64 { println(arg(1)); 3 }\n')
    opens = tmp / "opens"
    opens.mkdir()
    (opens / "saanru.toml").write_text('[package]\nname = "opens"\nentry = "main.snru"\n\n[app]\nid = "org.saanrulang.tests.touch"\nopens = ["krt"]\n')
    (opens / "main.snru").write_text(OPENS)
    (opens / "a.krt").write_text("what is in it\n")
    r = subprocess.run([saanru, "run", plain, "--target", "ios-simulator", "--device", udid, "--", "two words"], capture_output=True, text=True, timeout=600)
    assert (r.returncode, r.stdout) == (3, "two words\n"), r
    # A kind of files that the system does not know is opened with the program that says so.
    said = tmp / "said.txt"
    def says(text):
        until = time.monotonic() + 60
        while said.read_text() != text and time.monotonic() < until:
            time.sleep(0.2)
        assert said.read_text() == text, said.read_text()
    with started(saanru, udid, opens, said):
        says("here\n")
        sim("openurl", udid, (opens / "a.krt").as_uri())
        says("here\nwhat is in it\n")
    sim("install", udid, app)
    xcuitest(udid, tmp, "testNotebook")
    return "installed notebook accepted input, added a note, resumed and passed the accessibility audit"


@contextlib.contextmanager
def started(saanru, udid, name, said):
    """A program of `touch` or with its `id`, as long as it runs: its number. What it prints goes to `said`."""
    with said.open("w") as out:
        program = subprocess.Popen([saanru, "run", repo / "tests/mobile/touch" / name, "--target", "ios-simulator", "--device", udid], stdout=out, stderr=subprocess.DEVNULL)
        try:
            # Otherwise XCUITest would start it by itself, and nobody would see what it prints.
            for _ in range(600):
                found = [l.split()[0] for l in sim("spawn", udid, "launchctl", "list").splitlines() if "UIKitApplication:org.saanrulang.tests.touch" in l]
                if found:
                    break
                assert program.poll() is None, f"{name} does not start"
                time.sleep(0.2)
            yield found[0]
        finally:
            subprocess.run(["xcrun", "simctl", "terminate", udid, "org.saanrulang.tests.touch"], capture_output=True)
            program.wait(120)


def touch(tmp, saanru, udid):
    said = tmp / "said.txt"
    for name, test, want in (("main.snru", "testTouch", "expected.txt"), ("hard.snru", "testHard", "hard.txt")):
        with started(saanru, udid, name, said):
            xcuitest(udid, tmp, test)
        want = (repo / "tests/mobile/touch" / want).read_text()
        assert said.read_text() == want, f"{name} heard\n{said.read_text()}"
    # Nothing is left of windows that are closed. The last one may still be on its way.
    with started(saanru, udid, "windows.snru", said) as number:
        while said.read_text().count("\n") < 16:
            time.sleep(0.2)
        left = [l.split() for l in run("heap", number, stderr=subprocess.DEVNULL).splitlines() if " KWView " in l]
        assert len(left) == 1 and int(left[0][0]) <= 2, f"after eight windows there are {left}"
    return "fingers, the keyboard, menus, questions, sheets, rotation and the accessibility audit passed"


def play_of(steps, shot=None):
    """The steps for SAANRU_UI_PLAY, as `play_of` in tests/run.sh has them. Pictures go to `shot`, or there are none."""
    lines = (repo / f"tests/ui/window/{steps}.txt").read_text().split("\n")
    if not steps.startswith("controls/") and steps != "worker" and not any(l.startswith("settle") for l in lines):
        lines = [x for l in lines if l for x in ([l] if l == "quit" else [l, "settle"])]
    return ";".join(l.replace("SHOT", str(shot)) for l in lines if shot or not l.startswith("shot "))


def plays(tmp, saanru, udid, names=()):
    windows = repo / "tests/ui/window"
    (tmp / "pictures").mkdir()
    run("python3", "-B", windows / "graphics.py", "make", tmp / "pictures")
    wrong = []
    for name in names or PLAYS:
        steps, other, check, pictures = (*PLAYS[name], None, None, None)[:4]
        shot = tmp / steps.replace("/", "-")
        r = subprocess.run([saanru, "run", windows / f"{name}.snru", "--target", "ios-simulator", "--device", udid, "--", *([tmp / "pictures"] if name == "graphics" else [])],
                           capture_output=True, text=True, timeout=600, env={**os.environ, "SAANRU_UI_PLAY": play_of(steps, shot), "SAANRU_UI_DESKTOP": "1"})
        want = (windows / (other or f"{steps}_expected.txt")).read_text()
        if r.stdout != want or r.returncode:
            wrong.append(f"{name}: status {r.returncode}\n{r.stdout}{r.stderr[-1000:]}")
        elif check:
            of = [f"{shot}{i + 1}.png" for i in range(pictures)] or [shot]
            c = subprocess.run(["python3", "-B", windows / check.split()[0], *check.split()[1:], *of], capture_output=True, text=True)
            if c.returncode:
                wrong.append(f"{name}: its pictures\n{c.stdout}{c.stderr}")
    if not names:
        # Without SAANRU_UI_DESKTOP all is as a user has it: the whole screen, what lies over it, and fingers.
        shot, screen = tmp / "own.png", tmp / "screen.png"
        r = subprocess.run([saanru, "run", repo / "tests/mobile/touch/main.snru", "--target", "ios-simulator", "--device", udid], capture_output=True, text=True, timeout=600, env={**os.environ, "SAANRU_UI_PLAY": f"{TAPS};shot {shot};quit"})
        sim("io", udid, "screenshot", screen)
        if (r.returncode, r.stdout) != (0, TAPPED) or shot.read_bytes()[16:24] != screen.read_bytes()[16:24]:
            wrong.append(f"a play on the whole screen: status {r.returncode}\n{r.stdout}{r.stderr[-1000:]}")
    assert not wrong, "\n".join(wrong)
    return f"{len(names or PLAYS)} programs print and show what they do on a Mac"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("compiler", type=Path)
    parser.add_argument("--bundle", action="store_true")
    parser.add_argument("--touch", action="store_true")
    parser.add_argument("--plays", nargs="*", metavar="NAME")
    parser.add_argument("--all", action="store_true")
    args = parser.parse_args()
    chosen = [part for part, is_asked in ((bundle, args.bundle), (touch, args.touch), (functools.partial(plays, names=args.plays), args.plays is not None)) if is_asked]
    with tempfile.TemporaryDirectory(prefix="saanru mobile ") as folder, phone() as (udid, what):
        for part in [pixels, bundle, touch, plays] if args.all else chosen or [pixels]:
            print(f"{what}: {part(Path(folder).resolve(), args.compiler.resolve(), udid)}", flush=True)
