#!/usr/bin/env python3
"""`saanru bundle`: what users install starts from another folder with an empty environment, has its
files and libraries with it, and says to the system what `[app]` says. bundle_test.py [SAANRU] [--window]
With --window also the example `notes`, which opens a window."""
import json
import os
import plistlib
import shutil
import struct
import subprocess
import sys
import tarfile
import tempfile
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
    r = subprocess.run([str(c) for c in command], capture_output=True, text=True, env=env, cwd=cwd, timeout=600)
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
    if "--window" in sys.argv:
        window(tmp / "notes")
if failures:
    print("\n".join(failures))
    sys.exit(1)
print(f"bundle: {checks} checks ok")
