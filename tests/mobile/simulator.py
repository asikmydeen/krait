"""Run the Saanru pixel library in a real UIKit process on a disposable iOS simulator."""
import argparse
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


def run(*args, timeout=120):
    result = subprocess.run(args, text=True, stdout=subprocess.PIPE, timeout=timeout)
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


def exercise(app, ui_test=False):
    runtimes = json.loads(sim("list", "runtimes", "--json"))["runtimes"]
    pairs = [(r, d) for r in runtimes if r.get("isAvailable") and r.get("platform") == "iOS"
             for d in r.get("supportedDeviceTypes", []) if d["name"].startswith("iPhone")]
    if ui_test:
        pairs = [(r, d) for r, d in pairs if int(r["version"].split(".")[0]) >= 27]
    if not pairs:
        raise RuntimeError("install an iOS simulator runtime in Xcode")
    runtime, device = max(pairs, key=lambda p: tuple(map(int, p[0]["version"].split("."))))
    udid = sim("create", f"Saanru test {os.getpid()}", device["identifier"], runtime["identifier"])
    try:
        sim("boot", udid)
        sim("bootstatus", udid, "-b", timeout=300)
        sim("install", udid, app)
        if ui_test:
            run("xcodebuild", "-project", repo / "tests/mobile/BundleUI.xcodeproj", "-scheme", "BundleUI",
                "-destination", f"id={udid}", "-derivedDataPath", app.parent / "xcode",
                "-parallel-testing-enabled", "NO", "test", timeout=480)
            print(f"{device['name']}, iOS {runtime['version']}: installed notebook accepted input, added a note and resumed")
            return
        log = app.parent / "simulator.log"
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
        print(f"{device['name']}, iOS {runtime['version']}: UIKit input, text, accessibility and disposal passed")
    finally:
        subprocess.run(["xcrun", "simctl", "shutdown", udid], capture_output=True, timeout=90)
        sim("delete", udid)


parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("compiler", type=Path)
parser.add_argument("--bundle", action="store_true", help="build and exercise the std::ui starter in WebKit")
args = parser.parse_args()
with tempfile.TemporaryDirectory(prefix="saanru mobile ") as folder:
    tmp, saanru = Path(folder), args.compiler.resolve()
    if args.bundle:
        project = tmp / "notebook"
        run(saanru, "new", "--ui", project)
        result = json.loads(run(saanru, "bundle", project, "--target", "ios-simulator", "-o", tmp / "dist", "--json"))
        app, = map(Path, result["made"])
        run("codesign", "--verify", "--strict", app)
        exercise(app, ui_test=True)
    else:
        exercise(build(tmp, saanru))
