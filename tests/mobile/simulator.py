"""Programs of Saanru on an iPhone of Xcode's simulator, which this makes for itself and takes away again.
usage: python3 -B tests/mobile/simulator.py SAANRU [--bundle | --touch | --plays [NAME ..]]
Without more, the library of pixels in an app of UIKit. --bundle: what `saanru new --ui` makes, bundled and installed. --touch: XCUITest uses
`touch/main.snru` as fingers do. --plays: programs of `tests/ui/window` with the same steps as in a window of a Mac print the same, and their
pictures are right."""
import argparse
import contextlib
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


def run(*args, timeout=120, **more):
    result = subprocess.run(list(map(str, args)), text=True, stdout=subprocess.PIPE, timeout=timeout, **more)
    if result.returncode:
        raise RuntimeError(f"{args[0]} exited {result.returncode}\n{result.stdout[-4000:]}")
    return result.stdout.strip()


def sim(*args, timeout=120):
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
    try:
        sim("boot", udid)
        sim("bootstatus", udid, "-b", timeout=300)
        # No program hears of the first change of this on a new phone, also none that is only UIKit.
        for look in ("dark", "light"):
            sim("ui", udid, "appearance", look)
            time.sleep(1)
        yield udid, f"{device['name']}, iOS {runtime['version']}"
    finally:
        subprocess.run(["xcrun", "simctl", "shutdown", udid], capture_output=True, timeout=90)
        sim("delete", udid)


def pixels(tmp, saanru):
    app = build(tmp, saanru)
    with phone() as (udid, what):
        sim("install", udid, app)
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
        print(f"{what}: UIKit input, text, accessibility and disposal passed")


def xcuitest(udid, tmp, name):
    run("xcodebuild", "-project", repo / "tests/mobile/BundleUI.xcodeproj", "-scheme", "BundleUI", "-destination", f"id={udid}", "-derivedDataPath", tmp / "xcode",
        "-parallel-testing-enabled", "NO", f"-only-testing:BundleUI/BundleUI/{name}", "test", timeout=480)


def bundle(tmp, saanru):
    project = tmp / "notebook"
    run(saanru, "new", "--ui", project)
    app, = json.loads(run(saanru, "bundle", project, "--target", "ios-simulator", "-o", tmp / "dist", "--json"))["made"]
    run("codesign", "--verify", "--strict", app)
    with phone() as (udid, what):
        sim("install", udid, app)
        xcuitest(udid, tmp, "testNotebook")
        print(f"{what}: installed notebook accepted input, added a note, resumed and passed the accessibility audit")


def touch(tmp, saanru):
    said = tmp / "said.txt"
    with phone() as (udid, what), said.open("w") as out:
        program = subprocess.Popen([saanru, "run", repo / "tests/mobile/touch", "--target", "ios-simulator", "--device", udid], stdout=out, stderr=subprocess.DEVNULL)
        try:
            # Otherwise XCUITest would start it by itself, and nobody would see what it prints.
            for _ in range(600):
                if "UIKitApplication:org.saanrulang.tests.touch" in sim("spawn", udid, "launchctl", "list"):
                    break
                assert program.poll() is None, "it does not start"
                time.sleep(0.2)
            xcuitest(udid, tmp, "testTouch")
        finally:
            subprocess.run(["xcrun", "simctl", "terminate", udid, "org.saanrulang.tests.touch"], capture_output=True)
            program.wait(30)
        want = (repo / "tests/mobile/touch/expected.txt").read_text()
        assert said.read_text() == want, f"the program heard\n{said.read_text()}"
        print(f"{what}: fingers, the keyboard, menus, questions, a sheet, rotation and the accessibility audit passed")


def plays(tmp, saanru, names):
    windows = repo / "tests/ui/window"
    (tmp / "pictures").mkdir()
    run("python3", "-B", windows / "graphics.py", "make", tmp / "pictures")
    wrong = []
    with phone() as (udid, what):
        for name in names or PLAYS:
            steps, other, check, pictures = (*PLAYS[name], None, None, None)[:4]
            lines = (windows / f"{steps}.txt").read_text().split("\n")
            shot = tmp / steps.replace("/", "-")
            # As `play_of` in tests/run.sh has it.
            if not steps.startswith("controls/") and steps != "worker" and not any(l.startswith("settle") for l in lines):
                lines = [x for l in lines if l for x in ([l] if l == "quit" else [l, "settle"])]
            play = ";".join(lines).replace("SHOT", str(shot))
            r = subprocess.run([saanru, "run", windows / f"{name}.snru", "--target", "ios-simulator", "--device", udid, "--", *([tmp / "pictures"] if name == "graphics" else [])],
                               capture_output=True, text=True, timeout=180, env={**os.environ, "SAANRU_UI_PLAY": play})
            want = (windows / (other or f"{steps}_expected.txt")).read_text()
            if r.stdout != want or r.returncode:
                wrong.append(f"{name}: status {r.returncode}\n{r.stdout}{r.stderr[-1000:]}")
            elif check:
                of = [f"{shot}{i + 1}.png" for i in range(pictures)] or [shot]
                c = subprocess.run(["python3", "-B", windows / check.split()[0], *check.split()[1:], *of], capture_output=True, text=True)
                if c.returncode:
                    wrong.append(f"{name}: its pictures\n{c.stdout}{c.stderr}")
        assert not wrong, "\n".join(wrong)
        print(f"{what}: {len(names or PLAYS)} programs print and show what they do on a Mac")


parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
parser.add_argument("compiler", type=Path)
parser.add_argument("--bundle", action="store_true")
parser.add_argument("--touch", action="store_true")
parser.add_argument("--plays", nargs="*", metavar="NAME")
args = parser.parse_args()
with tempfile.TemporaryDirectory(prefix="saanru mobile ") as folder:
    tmp, saanru = Path(folder).resolve(), args.compiler.resolve()
    if args.bundle:
        bundle(tmp, saanru)
    elif args.touch:
        touch(tmp, saanru)
    elif args.plays is not None:
        plays(tmp, saanru, args.plays)
    else:
        pixels(tmp, saanru)
