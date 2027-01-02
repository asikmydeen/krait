#!/usr/bin/env python3
"""`saanru bundle`: what users install starts from another folder with an empty environment, has its
files and libraries with it, and says to the system what `[app]` says. bundle_test.py [SAANRU] [--window]
With --window also the example `notes`, which opens a window. On a Mac with Xcode also what is for a phone, where
something else stands in for the signature of Apple and for the phone."""
import json
import os
import plistlib
import shutil
import struct
import subprocess
import sys
import tarfile
import tempfile
import time
import zipfile
import zlib
from pathlib import Path

args = [a for a in sys.argv[1:] if not a.startswith("--")]
SAANRU = os.path.abspath(args[0] if args else "target/release/saanru")
ROOT = Path(__file__).resolve().parent.parent
MAC = sys.platform == "darwin"
failures = []
checks = 0

MANIFEST = """[package]
name = "player"
version = "1.2.0-beta"
description = "Plays & shows"
%s
[app]
id = "com.example.my-player"
name = "Mein Spieler & Co"
icon = "icon.png"
category = "music"
opens = ["mp3", "krt"]
schemes = ["player"]
resources = ["assets/covers", "words.txt"]

[app.macos]
info = "more.plist"
minimum = "14.2"
"""
PROGRAM = """mod std;
%s
fn main() {
    println(std::ui::app::id());
    print(file_read(std::ui::app::resource("words.txt")));
    print(file_read(std::ui::app::resource("covers/deep/a.txt")));
    println(%s);
    if arg_count() > 1 { println(std::ui::app::resource(arg(1))); }
}
"""
SAYS = "com.example.my-player\nwords\ncover\n42\n"


def expect(what, want, got):
    global checks
    checks += 1
    if want != got:
        failures.append(f"{what}\n    want {want!r}\n    got  {got!r}")


def run(*command, env=None, cwd=None):
    r = subprocess.run([str(c) for c in command], capture_output=True, text=True, env=env, cwd=cwd, timeout=1200)
    return r.returncode, r.stdout, r.stderr


def png(width, height):
    def part(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    rows = (b"\0" + b"\x30\x80\xc0\xff" * width) * height
    return b"\x89PNG\r\n\x1a\n" + part(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)) + part(b"IDAT", zlib.compress(rows)) + part(b"IEND", b"")


def project(at):
    """A program with files, and on macOS with a library that needs another one next to it."""
    (at / "src").mkdir(parents=True)
    (at / "assets/covers/deep").mkdir(parents=True)
    (at / "words.txt").write_text("words\n")
    (at / "assets/covers/deep/a.txt").write_text("cover\n")
    (at / "assets/covers/.DS_Store").write_text("")
    (at / "icon.png").write_bytes(png(1024, 1024))
    (at / "more.plist").write_bytes(plistlib.dumps({"NSMicrophoneUsageDescription": "To hear", "CFBundleName": "Short"}))
    if not MAC:
        (at / "saanru.toml").write_text(MANIFEST % "")
        (at / "src/main.snru").write_text(PROGRAM % ("", "42"))
        return []
    (at / "saanru.toml").write_text(MANIFEST % '\n[link]\nlibs = "deep"\n')
    (at / "src/main.snru").write_text(PROGRAM % ("extern fn deep_number() -> i32;", "deep_number()"))
    lib = at / "lib"
    lib.mkdir()
    (lib / "inner.c").write_text("int inner(void) { return 41; }\n")
    (lib / "deep.c").write_text("int inner(void);\nint deep_number(void) { return inner() + 1; }\n")
    both = ["clang", "-arch", "arm64", "-arch", "x86_64", "-dynamiclib"]
    subprocess.run([*both, "inner.c", "-o", "libinner.dylib", "-install_name", "@rpath/libinner.dylib"], cwd=lib, check=True)
    subprocess.run([*both, "deep.c", "-o", "libdeep.dylib", "-L.", "-linner", "-install_name", str(lib / "libdeep.dylib"), "-Wl,-rpath,@loader_path"], cwd=lib, check=True)
    return ["--cc-flags", f"-L{lib}"]


def wrong(at, flags):
    """What cannot become a bundle says why, and an older one stays."""
    def refused(what, message, *more, path="saanru.toml", text=None, start="error: "):
        old = (at / path).read_bytes()
        (at / path).write_bytes(text if isinstance(text, bytes) else (text or old.decode()).encode())
        status, out, err = run(SAANRU, "bundle", *flags, *more, cwd=at)
        (at / path).write_bytes(old)
        expect(what, (1, True), (status, err.startswith(start + message)))
        if not err.startswith(start + message):
            failures.append(f"    it says {err!r}")
    manifest = (at / "saanru.toml").read_text()
    refused("no [app]", "saanru.toml says nothing about the program; add `[app]`", text=manifest.split("[app]")[0])
    refused("a wrong key", "saanru.toml:", text=manifest.replace("category =", "categorie ="))
    refused("a resource that is not there", "`resources` in `[app]` names `assets/cover`", text=manifest.replace("assets/covers", "assets/cover"))
    refused("a small icon", f"the icon {at.resolve() / 'icon.png'} has 256 x 256 pixels", path="icon.png", text=png(256, 256))
    refused("an icon that is no picture", f"the icon {at.resolve() / 'icon.png'} is no PNG", path="icon.png", text=b"no")
    refused("a program that does not compile", "[E_", path="src/main.snru", text="fn main() { println(x); }\n", start="error")
    if MAC:
        refused("notarizing without a signature", "Apple only takes what is signed", "--notarize", "me")
        refused("a signature that nobody has", "`codesign` failed", "--sign", "Nobody has this one")
    else:
        refused("a flag of macOS", "`--sign` is for macOS; leave it out", "--sign", "me")
        refused("a flag of macOS", "`--universal` is for macOS; leave it out", "--universal")
    status, out, err = run(SAANRU, "bundle", "--json", "-o", "other", *flags, cwd=at)
    made = json.loads(out)["made"] if status == 0 else err
    expect("the paths as JSON", True, isinstance(made, list) and made[0].startswith("other/"))
    (at / "src/bad.snru").write_text("fn main() { println(x); }\n")
    status, out, err = run(SAANRU, "bundle", "src/bad.snru", "--json", "-o", "other", *flags, cwd=at)
    expect("errors as JSON", (1, "E_UNKNOWN_NAME"), (status, json.loads(out.splitlines()[0]).get("code") if out else err))


def mac(at, flags):
    expect("bundle", (0, "made dist/Mein Spieler & Co.app\n", ""), run(SAANRU, "bundle", "--universal", *flags, cwd=at))
    wrong(at, flags)
    app = at / "dist/Mein Spieler & Co.app"
    moved = at.parent / "elsewhere"
    shutil.move(app, moved / "Moved.app")
    # What it was made of is gone, so it cannot come from there.
    shutil.move(at, at.parent / "gone")
    app = moved / "Moved.app"
    expect("the files", ["Contents/Frameworks/libdeep.dylib", "Contents/Frameworks/libinner.dylib", "Contents/Info.plist", "Contents/MacOS/player", "Contents/Resources/AppIcon.icns",
                         "Contents/Resources/covers/deep/a.txt", "Contents/Resources/words.txt", "Contents/_CodeSignature/CodeResources"],
           sorted(str(f.relative_to(app)) for f in app.rglob("*") if f.is_file()))
    program = app / "Contents/MacOS/player"
    expect("starts with nothing around it", (0, SAYS, ""), run(program, env={}, cwd="/"))
    for path in ("covers/../words.txt", "cover/x", "/etc/passwd"):
        status, out, err = run(program, path, env={}, cwd="/")
        expect(f"{path} is no resource", (2, True), (status, f"`{path}` is not in the `resources` of `[app]`" in err))
    expect("valid keys", 0, run("plutil", "-lint", app / "Contents/Info.plist")[0])
    info = plistlib.loads((app / "Contents/Info.plist").read_bytes())
    want = {"CFBundleIdentifier": "com.example.my-player", "CFBundleDisplayName": "Mein Spieler & Co", "CFBundleName": "Short", "CFBundleExecutable": "player", "CFBundleIconFile": "AppIcon",
            "CFBundleShortVersionString": "1.2.0", "LSMinimumSystemVersion": "14.2", "LSApplicationCategoryType": "public.app-category.music", "NSMicrophoneUsageDescription": "To hear",
            "NSHighResolutionCapable": True}
    expect("Info.plist", want, {k: info.get(k) for k in want})
    expect("files it opens", ["mp3", "krt"], info["CFBundleDocumentTypes"][0]["CFBundleTypeExtensions"])
    expect("links it opens", ["player"], info["CFBundleURLTypes"][0]["CFBundleURLSchemes"])
    expect("signed", 0, run("codesign", "--verify", "--strict", "--deep", app)[0])
    expect("both processors", ["arm64", "x86_64"], sorted(run("lipo", "-archs", program)[1].split()))
    expect("the oldest system", 2, run("vtool", "-show-build", program)[1].count("minos 14.2"))
    expect("no path of this machine", False, str(at.parent).encode() in program.read_bytes())
    expect("an icon of all sizes", 0, run("iconutil", "-c", "iconset", "-o", moved / "icon.iconset", app / "Contents/Resources/AppIcon.icns")[0])
    expect("ten of them", 10, len(list((moved / "icon.iconset").iterdir())))


def linux(at, flags):
    arch = os.uname().machine
    name = f"player-1.2.0-beta-linux-{arch}"
    expect("bundle", (0, f"made dist/{name}\nmade dist/{name}.tar.gz\n", ""), run(SAANRU, "bundle", cwd=at))
    wrong(at, flags)
    moved = at.parent / "else where"
    moved.mkdir()
    with tarfile.open(at / f"dist/{name}.tar.gz") as pack:
        pack.extractall(moved, filter="data")
    shutil.move(at, at.parent / "gone")
    root = moved / name
    # Without installing it, and installed in a folder with a space in its name.
    expect("starts from the folder", (0, SAYS, ""), run(root / "bin/player", env={}, cwd="/"))
    home = at.parent / "a home"
    home.mkdir()
    env = {"HOME": str(home), "PATH": os.environ["PATH"]}
    expect("installs", (0, "", ""), run(root / "install.sh", env=env, cwd="/"))
    local = home / ".local"
    expect("starts when installed", (0, SAYS, ""), run(local / "bin/player", env={}, cwd="/"))
    entry = local / "share/applications/com.example.my-player.desktop"
    text = entry.read_text().splitlines()
    for line in ("Name=Mein Spieler & Co", "Comment=Plays & shows", f'Exec="{local}/bin/player" %U', "Icon=com.example.my-player", "Categories=AudioVideo;Audio;Player;",
                 "MimeType=audio/mpeg;application/x-player-krt;x-scheme-handler/player;"):
        expect("the entry has " + line, True, line in text)
    if shutil.which("desktop-file-validate"):
        expect("the entry is valid", (0, "", ""), run("desktop-file-validate", entry))
        expect("the entry in the archive is valid", (0, "", ""), run("desktop-file-validate", root / "share/applications/com.example.my-player.desktop"))
    expect("an icon", True, (local / "share/icons/hicolor/512x512@2/apps/com.example.my-player.png").is_file())
    if shutil.which("update-mime-database"):
        found = (local / "share/mime/globs2").read_text()
        expect("the kind of its files", True, "application/x-player-krt:*.krt" in found)
    expect("installs over itself", (0, "", ""), run(root / "install.sh", env=env, cwd="/"))
    expect("goes away", (0, "", ""), run(root / "install.sh", "--remove", env=env, cwd="/"))
    left = [str(f.relative_to(local)) for f in local.rglob("*") if f.is_file() and not f.is_relative_to(local / "share/mime") and f.name not in ("mimeinfo.cache", "icon-theme.cache")]
    expect("leaves nothing", [], left)
    expect("no path of this machine", False, str(at.parent).encode() in (root / "bin/player").read_bytes())


# Of Xcode only the signature is left out, for which it wants an account of Apple.
XCODEBUILD = r"""#!/bin/bash
echo "xcodebuild $*" >>"$CALLS"
# The teams of an account that is new are written down when one is to sign that Xcode does not know.
if [ "$1" = -project ] && grep -q "DEVELOPMENT_TEAM = 0000000000;" "$2/project.pbxproj"; then
    printf %s "$LEARNS" >"$TEAMS"
    echo "/x/p.xcodeproj: error: No Account for Team \"0000000000\". (in target 'p' from project 'p')"
    exit 65
fi
if [ "$REFUSES" ]; then
    echo "/x/p.xcodeproj: error: No Accounts: Add a new account in Accounts settings. (in target 'p' from project 'p')"
    exit 65
fi
args=() export= archive= out= last=
for a in "$@"; do
    case "$a" in -allowProvisioning*) continue ;; id=*) a=generic/platform=iOS ;; -exportArchive) export=yes ;; esac
    case "$last" in -archivePath) archive=$a ;; -exportPath) out=$a ;; -exportOptionsPlist) cp "$a" "$CALLS.plist" ;; esac
    last=$a args+=("$a")
done
if [ "$export" ]; then
    mkdir -p "$out/Payload" && cp -R "$archive"/Products/Applications/*.app "$out/Payload/" && cd "$out" && zip -qr app.ipa Payload && rm -r Payload
    exit
fi
exec /usr/bin/xcodebuild "${args[@]}" CODE_SIGNING_ALLOWED=NO
"""
# A phone that says what it was started with, through a terminal as the real tool does.
XCRUN = r"""#!/bin/bash
[ "$1" = devicectl ] || exec /usr/bin/xcrun "$@"
echo "xcrun $*" >>"$CALLS"
case "$*" in
*" list devices "*) for to in "$@"; do :; done; cp "$PHONES" "$to" ;;
*" install app "*) for app in "$@"; do :; done; rm -rf "$CALLS.app"; cp -R "$app" "$CALLS.app" ;;
*" launch "*)
    if [ "$SLEEPS" ]; then echo $$ >"$SLEEPS"; exec sleep 100; fi
    while [ "$1" != -- ]; do shift; done
    shift
    printf 'heard %s\r\n' "$@"
    printf 'and an error\r\n' >&2
    exit 7 ;;
esac
"""


def phone(at, tools):
    if run("xcrun", "--sdk", "iphoneos", "--show-sdk-path")[0]:
        print("bundle: nothing for a phone was made, as there is no Xcode with its SDK")
        return
    project(at)
    shutil.rmtree(at / "lib")
    (at / "ios").mkdir()
    (at / "ios/info.plist").write_bytes(plistlib.dumps({"NSCameraUsageDescription": "To see"}))
    (at / "ios/privacy.plist").write_bytes(plistlib.dumps({"NSPrivacyTracking": False}))
    section = '\n[app.ios]\nminimum = "18.0"\ninfo = "ios/info.plist"\nprivacy = "ios/privacy.plist"\n'
    (at / "saanru.toml").write_text(MANIFEST % "" + section)
    (at / "src/main.snru").write_text(PROGRAM % ("", "42"))
    (at / "src/shell.snru").write_text('fn main() { println(exec("ls")); }\n')
    tools.mkdir()
    for name, text in (("xcodebuild", XCODEBUILD), ("xcrun", XCRUN), ("defaults", '#!/bin/bash\ncat "$TEAMS"\n')):
        (tools / name).write_text(text)
        (tools / name).chmod(0o755)
    calls, teams, phones = tools / "calls", tools / "teams", tools / "phones"
    one = "{\n    A = (\n {\n teamID = A1B2C3D4E5;\n teamName = \"My Company\";\n }%s );\n}\n"
    phones.write_text(json.dumps({"result": {"devices": [{"identifier": "ID-1", "hardwareProperties": {"platform": "iOS", "reality": "physical", "udid": "0000-1"}, "deviceProperties": {"name": "Robins iPhone"},
                                                          "connectionProperties": {"pairingState": "paired", "tunnelState": "disconnected"}}]}}))
    env = {**os.environ, "PATH": f"{tools}:{os.environ['PATH']}", "CALLS": str(calls), "TEAMS": str(teams), "PHONES": str(phones), "SAANRU_CACHE": str(tools / "cache")}

    def saanru(*args, **more):
        calls.write_text("")
        return run(SAANRU, *args, cwd=at, env={**env, **more})

    def refused(what, message, *args, **more):
        status, out, err = saanru(*args, **more)
        expect(what, (1, True), (status, err.startswith("error: " + message) or err))

    teams.write_text("")
    app = at / "my dist/ios-simulator/Mein Spieler & Co.app"
    expect("for the simulator", (0, "made my dist/ios-simulator/Mein Spieler & Co.app\n", ""), saanru("bundle", "--target", "ios-simulator", "-o", "my dist"))
    files = ["AppIcon60x60@2x.png", "AppIcon76x76@2x~ipad.png", "Assets.car", "Info.plist", "PrivacyInfo.xcprivacy", "files/covers/deep/a.txt", "files/words.txt", "player"]
    found = lambda root: sorted(str(f.relative_to(root)) for f in root.rglob("*") if f.is_file())
    expect("its files", sorted([*files, "_CodeSignature/CodeResources"]), found(app))
    expect("its signature", 0, run("codesign", "--verify", "--strict", app)[0])
    info = plistlib.loads((app / "Info.plist").read_bytes())
    want = {"CFBundleIdentifier": "com.example.my-player", "CFBundleName": "Mein Spieler & Co", "CFBundleExecutable": "player", "CFBundleShortVersionString": "1.2.0", "MinimumOSVersion": "18.0", "UIDeviceFamily": [1, 2],
            "CFBundleSupportedPlatforms": ["iPhoneSimulator"], "NSCameraUsageDescription": "To see", "LSSupportsOpeningDocumentsInPlace": True}
    expect("its Info.plist", want, {k: info.get(k) for k in want})
    opens = ["public.mp3", "com.example.my-player.krt"]
    expect("the files that it opens", (opens, [(opens[1], ["krt"])]), (info["CFBundleDocumentTypes"][0]["LSItemContentTypes"], [(t["UTTypeIdentifier"], t["UTTypeTagSpecification"]["public.filename-extension"]) for t in info["UTImportedTypeDeclarations"]]))
    expect("its icon", "AppIcon", info["CFBundleIcons"]["CFBundlePrimaryIcon"]["CFBundleIconName"])
    privacy = plistlib.loads((app / "PrivacyInfo.xcprivacy").read_bytes())
    expect("what Apple asks about", (False, ["NSPrivacyAccessedAPICategoryFileTimestamp"]), (privacy.get("NSPrivacyTracking"), [x["NSPrivacyAccessedAPIType"] for x in privacy["NSPrivacyAccessedAPITypes"]]))

    refused("a version that others have too", "Apple sees only 1.2.0 of the version `1.2.0-beta`, and takes each only once; add `build = 1`", "bundle", "--target", "ios")
    whole = (MANIFEST % "").replace('category =', 'build = 7\ncategory =') + section
    manifest = at / "saanru.toml"
    manifest.write_text(whole)
    refused("nobody signs", "Apple has to know who signs a program for a phone, and Xcode has no account", "bundle", "--target", "ios")
    both, several = one % ", {\n teamID = F6G7H8I9J0;\n teamName = Robin;\n }", "Xcode has accounts of several teams: `A1B2C3D4E5` (My Company), `F6G7H8I9J0` (Robin); name the one that signs with `team`"
    refused("the teams of a new account", several, "bundle", "--target", "ios", LEARNS=both)
    expect("those of a new account are asked for once", 1, calls.read_text().count("xcodebuild "))
    refused("several could sign", several, "bundle", "--target", "ios")
    expect("those that are known are not asked for", 0, calls.read_text().count("xcodebuild "))
    teams.write_text(one % "")
    refused("Xcode does not", "Xcode cannot sign it: No Accounts: Add a new account in Accounts settings.\nadd your Apple account", "bundle", "--target", "ios", REFUSES="1")
    refused("a flag of macOS", "`--universal` and `--notarize` are for a Mac", "bundle", "--target", "ios", "--universal")
    refused("who signs for a Mac", "for a phone `--sign` takes the ten letters and numbers that Apple has for a team", "bundle", "--target", "ios", "--sign", "Apple Distribution: Me (A1B2C3D4E5)")

    # What Apple refuses after the upload is refused here before that.
    manifest.write_text(whole.replace("1.2.0-beta", "v1"))
    refused("a version without numbers", "Apple takes one to three numbers for a version, and not `v1`", "bundle", "--target", "ios")
    manifest.write_text(whole.replace('icon = "icon.png"\n', ""))
    refused("no icon", "Apple takes no program without an icon", "bundle", "--target", "ios")
    # Xcode would look for variables in such a name.
    manifest.write_text(whole.replace("Mein Spieler & Co", "Pay $(NOW) & $$"))
    (at / "ios/info.plist").write_bytes(plistlib.dumps({"NSCameraUsageDescription": "To see $(HOME)"}))
    (at / "ios/privacy.plist").write_bytes(plistlib.dumps({"NSPrivacyAccessedAPITypes": [{"NSPrivacyAccessedAPIType": "NSPrivacyAccessedAPICategoryUserDefaults", "NSPrivacyAccessedAPITypeReasons": ["CA92.1"]}]}))
    refused("a phone starts no programs", "the program uses `exec`, and a phone starts no other programs", "bundle", "src/shell.snru", "--target", "ios")
    expect("for the store", (0, "made dist/Pay $(NOW) & $$.ipa\n", ""), saanru("bundle", "--target", "ios"))
    how = plistlib.loads(Path(f"{calls}.plist").read_bytes())
    expect("how it is signed", ("app-store-connect", "A1B2C3D4E5"), (how["method"], how["teamID"]))
    with zipfile.ZipFile(at / "dist/Pay $(NOW) & $$.ipa") as pack:
        pack.extractall(at / "ipa")
    app = at / "ipa/Payload/App.app"
    expect("the files for the store", sorted([*files, "PkgInfo"]), found(app))
    info = plistlib.loads((app / "Info.plist").read_bytes())
    want = {**want, "CFBundleName": "Pay $(NOW) & $$", "CFBundleVersion": "7", "NSCameraUsageDescription": "To see $(HOME)", "CFBundleSupportedPlatforms": ["iPhoneOS"], "DTPlatformName": "iphoneos"}
    expect("the Info.plist for the store", want, {k: info.get(k) for k in want})
    privacy = plistlib.loads((app / "PrivacyInfo.xcprivacy").read_bytes())
    expect("what Apple asks about, with what the project says", ["NSPrivacyAccessedAPICategoryFileTimestamp", "NSPrivacyAccessedAPICategoryUserDefaults"], [x["NSPrivacyAccessedAPIType"] for x in privacy["NSPrivacyAccessedAPITypes"]])
    built = run("vtool", "-show-build", app / "player")[1]
    expect("what it is for", (True, True), ("platform IOS\n" in built, "minos 18.0\n" in built))
    expect("no path of this machine on a phone", False, str(at).encode() in (app / "player").read_bytes())

    # What was killed with all that belongs to it is left until the next run.
    old = tools / "cache/tmp-phone-old"
    old.mkdir(parents=True)
    (old / "lock").write_text("")
    os.utime(old, (time.time() - 100,) * 2)
    expect("on a phone", (7, "heard one\nheard two three\n", "putting it on `Robins iPhone`\nand an error\n"), saanru("run", "--target", "ios", "--", "one", "two three"))
    said = calls.read_text()
    expect("for that phone only", (True, True), ("-destination id=0000-1" in said, " install app --device ID-1 " in said))

    # Programs that say nothing of themselves have files of their own all the same.
    ids = []
    for name in ("one", "two"):
        (at.parent / name / "src").mkdir(parents=True)
        (at.parent / name / "saanru.toml").write_text(f'[package]\nname = "{name}"\nversion = "0.1.0"\nentry = "src/main.snru"\n')
        (at.parent / name / "src/main.snru").write_text("extern fn sqlite3_libversion_number() -> i32;\nfn half(x: i64) -> i64 requires { x > 0 } { x / 2 }\nfn main() { println(half(arg_count() - 1), sqlite3_libversion_number()); }\n")
        for more in ([], ["--no-check"]):
            expect(f"flags for the compiler {more}", (7, "putting it on `Robins iPhone`\nand an error\n"), saanru("run", at.parent / name, "--target", "ios", "--link", "sqlite3", *more)[::2])
            app = Path(f"{calls}.app")
            expect(f"what they do {more}", (True, not more), ("libsqlite3" in run("otool", "-L", app / name)[1], b"precondition violated" in (app / name).read_bytes()))
        ids.append(plistlib.loads((app / "Info.plist").read_bytes())["CFBundleIdentifier"])
        expect("the one that is started", True, f" {ids[-1]} --" in calls.read_text())
    expect("each has an identifier", (True, True, True), (ids[0].startswith("org.saanrulang.run.one-"), ids[1].startswith("org.saanrulang.run.two-"), ids[0][-8:] != ids[1][-8:]))

    # Nothing of a run is left, also if something else ends it without a word.
    def soon(test):
        until = time.monotonic() + 60
        while not test() and time.monotonic() < until:
            time.sleep(0.05)
        return test()

    def gone(pid):
        try:
            os.kill(pid, 0)
        except ProcessLookupError:
            return True
        return False
    left = lambda: [p.name for p in (tools / "cache").iterdir() if p.name.startswith("tmp-")]
    expect("nothing is left of a run", True, soon(lambda: not left()) or left())
    started = tools / "started"
    killed = subprocess.Popen([SAANRU, "run", "--target", "ios"], cwd=at, env={**env, "SLEEPS": str(started)}, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    expect("it runs", True, soon(lambda: started.exists() and started.read_text() != ""))
    killed.kill()
    killed.wait()
    expect("nor of one that was killed", (True, True), (soon(lambda: gone(int(started.read_text()))), soon(lambda: not left()) or left()))

    refused("another phone", "there is no iPhone or iPad `Ada`; this Mac knows `Robins iPhone`", "run", "--target", "ios", "--device", "Ada")
    phones.write_text('{ "result": { "devices": [] } }')
    refused("no phone", "no iPhone or iPad is connected; this Mac knows none yet", "run", "--target", "ios")
    refused("an interpreter on a phone", "`--interp` runs the program here in the interpreter", "run", "--target", "ios", "--interp")


def window(at):
    shutil.copytree(ROOT / "examples/ui/notes", at, ignore=shutil.ignore_patterns("dist", ".saanru"))
    status, out, err = run(SAANRU, "bundle", cwd=at)
    expect("the example with a window", (0, ""), (status, err))
    program = at / "dist/Notes of Saanru.app/Contents/MacOS/notes" if MAC else at / out.split()[1] / "bin/notes"
    keep = {k: os.environ[k] for k in ("DISPLAY", "WAYLAND_DISPLAY", "XDG_RUNTIME_DIR") if k in os.environ}
    status, out, err = run(program, env={**keep, "SAANRU_UI_PLAY": "quit"}, cwd="/")
    expect("the window opens and closes", (0, ""), (status, err))


with tempfile.TemporaryDirectory() as tmp:
    tmp = Path(os.path.realpath(tmp))
    (tmp / "elsewhere").mkdir()
    (mac if MAC else linux)(tmp / "project", project(tmp / "project"))
    if MAC:
        phone(tmp / "phone", tmp / "tools")
    if "--window" in sys.argv:
        window(tmp / "notes")
if failures:
    print("\n".join(failures))
    sys.exit(1)
print(f"bundle: {checks} checks ok")
