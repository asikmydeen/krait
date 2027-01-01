#!/usr/bin/env python3
"""Measure the model, Metal host and first displayed frame of the two Fieldnotes implementations."""
import argparse
import ctypes
import fcntl
import json
import os
from pathlib import Path
import platform
import re
import shutil
import statistics
import subprocess
import sys
import tempfile

from run import EXPECTED, HERE, ROOT

FRAMEWORKS = ["AppKit", "CoreText", "Metal", "QuartzCore", "CoreGraphics", "UniformTypeIdentifiers", "ImageIO"]
# An app-initiated change and two event changes. This list drives the assertions for both models.
SAANRU_MODEL = """
fn main() {
    let mut m = start(10000);
    let begin = monotonic_ms();
    for i in 0..64 {
        update(&mut m, Msg::Query(str_from("")));
        update(&mut m, Msg::Select(1));
        update(&mut m, Msg::Query(str_from("9999")));
        update(&mut m, Msg::Toggle);
        assert(m.shown.len() == 1 && m.selected == 9998 && m.saved[m.selected] == (i % 2 == 0), "model trace");
    }
    println("model-ms", monotonic_ms() - begin);
}
"""
BLOOD_MODEL = """
pub fn main() -> u8 {
    provide { std.sys.SystemStdio } {
        let s = start()
        let t = std.perf.now_ns()
        for i in 0..64u64 {
            let _ = on(mut s, .Query(""), ui.Cmds.new())
            let _ = on(mut s, .Select(1), ui.Cmds.new())
            let _ = on(mut s, .Query("9999"), ui.Cmds.new())
            let _ = on(mut s, .Toggle, ui.Cmds.new())
            if s.shown.len() != 1u64 || s.selected != 9998u64 || s.saved[s.selected] != (i % 2u64 == 0u64) { return 3 }
        }
        let dt = std.perf.now_ns() - t
        try { std.sys.Stdio.write_out("model-ns $dt\\n")?; 0u8 } catch { std.sys.IoError { .. } => 9u8 }
    }
}
"""


def changed(text, old, new):
    if text.count(old) != 1:
        raise ValueError(f"expected one source anchor {old!r}")
    return text.replace(old, new)


def cmd(args, **kwargs):
    return subprocess.run(list(map(str, args)), check=True, text=True, **kwargs)


def build_saanru(saanru, work, header):
    project = work / "gallery"
    shutil.copytree(ROOT / "examples/ui/gallery", project)
    manifest = project / "saanru.toml"
    manifest.write_text(manifest.read_text().replace("../../../registry-saanru/", str(ROOT / "registry-saanru") + "/"))
    app = project / "src/main.snru"
    source = app.read_text()
    entry = 'fn main() { std::ui::run("Fieldnotes", start(10000), update, view); }'
    # The initial drawable itself has the requested viewport.
    app.write_text(changed(source, entry, '''fn main() {
        let mut opt = std::ui::options("Fieldnotes");
        opt.width = 900; opt.height = 560;
        std::ui::run_as(opt, start(10000), std::ui::Inbox::new<Msg>(), |m: &mut Model, msg: Msg, inbox: &std::ui::Inbox<Msg>| { update(m, msg); }, view);
    }'''))
    c = work / "gallery.c"
    exe = work / "saanru-window"
    cmd([saanru, "build", app, "--emit-c", c, "-o", exe], cwd=project)
    runtime = work / "runtime"
    shutil.copytree(ROOT / "runtime", runtime)
    metal = runtime / "window/metal.m"
    metal.write_text(header + changed(metal.read_text(), "    [d present];", "    gallery_first_present(d);\n    [d present];"))
    obj = work / "window.o"
    cmd(["cc", "-fobjc-arc", "-O2", "-w", "-c", runtime / "window.m", "-o", obj])
    libs = [arg for name in FRAMEWORKS for arg in ("-framework", name)]
    cmd(["cc", "-std=c11", "-O2", "-w", c, obj, *libs, "-o", exe])
    app.write_text(changed(source, entry, SAANRU_MODEL))
    model = work / "saanru-model"
    cmd([saanru, "build", app, "-o", model], cwd=project)
    return exe, model


def build_blood(blood, source, work, header):
    ref = work / "reference"
    ref.mkdir()
    for name in ("pkg", "std"):
        shutil.copytree(source / name, ref / name)
    shutil.copytree(HERE / "blood", ref / "gallery")
    (ref / "workspace.blood").write_text('Workspace { members: ["std", "pkg/**", "gallery"] }\n')
    metal = ref / "pkg/ui/mac/metal_mac.m"
    old = "        if (!use_offscreen) {\n            release_windowed_offscreen"
    metal.write_text(header + changed(metal.read_text(), old, old.replace("release_windowed_offscreen", "gallery_first_present(drawable);\n            release_windowed_offscreen")))
    program = ref / "gallery/main.blood"
    src = program.read_text()
    entry = src.index("pub fn main()")
    exe, model = work / "blood-window", work / "blood-model"
    build = [blood, "--db", work / "blood-db", "build", "--release", "fieldnotes_trace.main", "-o"]
    program.write_text(src[:entry] + BLOOD_MODEL)
    cmd([*build, model], cwd=ref)
    visible = changed(src, ".Headless {}", "ui.SurfaceMode.Standard { unified_toolbar: false, min_w_pt: 300.0, min_h_pt: 250.0 }")
    visible = changed(visible, "shell.present_offscreen(mut scene, kind, false)", "shell.present(mut scene, kind, false)")
    visible = changed(visible, "    let kind = scene.step_host_with(state, mut shell, draw)", """    poll_events(mut shell, mut scene)
    let kind = scene.step_host_with(state, mut shell, draw)""")
    visible = changed(visible, "fn frame(mut scene:", """fn poll_events(mut shell: ui.Window, mut scene: ui.Scene<Msg>) needs { ui.WindowHost } {
        let ev: buf<ui.engine.HostEvent> = std.buf.filled<ui.engine.HostEvent>(32, ui.engine.HostEvent { kind: 0u32, mods: 0u32, a: 0, b: 0, t_ns: 0u64 })
        let text = ui.OutlineText { advance: 8.0 }
        let into: [ui.engine.HostEvent] = std.buf.slice_mut<ui.engine.HostEvent>(mut ev, 0, 32)
        let _ = shell.poll_window(0u64, mut into, mut scene, text)
    }

    fn frame(mut scene:""")
    visible = changed(visible, "if !snapshot(scene, state) { return 3 }", """if !snapshot(scene, state) { return 3 }
        let table = root.child("recordings")
        let .Some(bounds) = scene.rect_of(table) else { return 11 }
        let visible_rows = 0u64
        for i in 0..16u64 {
            if scene.rect_of(table.child("row$i")) is .Some(r) {
                if r.y < bounds.y + bounds.h && r.y + r.h > bounds.y { visible_rows += 1u64 }
            }
        }
        try { std.sys.Stdio.write_out("gallery-rows $visible_rows\\n")? } catch { std.sys.IoError { .. } => return 12 }""")
    visible = changed(visible, "if !click(mut scene, mut state, root.child(\"recordings\")", "let t_select = std.perf.now_ns()\n        if !click(mut scene, mut state, root.child(\"recordings\")")
    visible = changed(visible, "if !snapshot(scene, state) { return 5 }", "let select_ns = std.perf.now_ns() - t_select\n        if !snapshot(scene, state) { return 5 }")
    visible = changed(visible, "scene.input_with(mut state, .Commit", "let t_search = std.perf.now_ns()\n        scene.input_with(mut state, .Commit")
    visible = changed(visible, "if !snapshot(scene, state) { return 7 }", "let search_ns = std.perf.now_ns() - t_search\n        if !snapshot(scene, state) { return 7 }")
    visible = changed(visible, 'if !click(mut scene, mut state, root.child("Save recording"))', 'let t_save = std.perf.now_ns()\n        if !click(mut scene, mut state, root.child("Save recording"))')
    visible = changed(visible, "if !snapshot(scene, state) { return 9 }", """let save_ns = std.perf.now_ns() - t_save
        if !snapshot(scene, state) { return 9 }
        try { std.sys.Stdio.write_out("submit-ns $select_ns $search_ns $save_ns\\n")? } catch { std.sys.IoError { .. } => return 10 }
        let ev: buf<ui.engine.HostEvent> = std.buf.filled<ui.engine.HostEvent>(32, ui.engine.HostEvent { kind: 0u32, mods: 0u32, a: 0, b: 0, t_ns: 0u64 })
        let text = ui.OutlineText { advance: 8.0 }
        let until = std.perf.now_ns() + 250000000u64
        while std.perf.now_ns() < until {
            let into: [ui.engine.HostEvent] = std.buf.slice_mut<ui.engine.HostEvent>(mut ev, 0, 32)
            let _ = shell.poll_window(12u64, mut into, mut scene, text)
        }""")
    program.write_text(visible)
    cmd([*build, exe], cwd=ref)
    return exe, model


def measured(programs, samples, clock):
    # Separate processes prevent the model-only measurement from warming either first-frame run.
    windows = {"Saanru": [], "Blood": []}
    models = {"Saanru": [], "Blood": []}
    events = ["light", "settle", "read", "read press Tidal inlet 2", "settle", "read",
              "read focus Search recordings", "type 9999", "settle", "read",
              "read press Save recording", "settle", "read", "wait 250", "quit"]
    with open("/tmp/saanru-window.lock", "a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        for i in range(samples + 1):  # First repetition warms executables and system caches.
            for name in (["Saanru", "Blood"] if i % 2 == 0 else ["Blood", "Saanru"]):
                window, model = programs[name]
                res = cmd([model], capture_output=True, timeout=90)
                m = re.fullmatch(r"model-(ms|ns) (\d+)\n", res.stdout)
                if not m:
                    raise ValueError(res.stdout)
                models[name].append(int(m[2]) / (64 if m[1] == "ms" else 64e6))
                env = dict(os.environ)
                if name == "Saanru":
                    env.update(SAANRU_UI_PLAY=";".join(events), SAANRU_UI_TIMES="1")
                t = clock()
                result = cmd([window], capture_output=True, env=env, timeout=60)
                matches = re.findall(r"^gallery-presented (\S+)$", result.stderr, re.M)
                if len(matches) != 1:
                    raise ValueError(f"{name} did not report one displayed frame: {result.stderr}")
                first = (float(matches[0]) - t) * 1000
                if not 0 < first < 60000:
                    raise ValueError(f"{name} returned invalid display time {first}")
                row = {"launch_to_first_present_ms": first}
                if name == "Blood":
                    if [line for line in result.stdout.splitlines() if "|" in line] != EXPECTED:
                        raise ValueError(result.stdout)
                    row["initial_visible_rows"] = int(re.search(r"^gallery-rows (\d+)$", result.stdout, re.M)[1])
                    m = re.search(r"^submit-ns (\d+) (\d+) (\d+)$", result.stdout, re.M)
                    row["scene_input_to_present_return_ms"] = [int(x) / 1e6 for x in m.groups()]
                else:
                    states = re.findall(r"^AXStaticText Value=(\d+ recordings?) at .*?\n"
                                        r".*?^AXStaticText Value=([^\n]*?) at [^\n]+\n"
                                        r"AXButton Description=(Save recording|Remove from saved) AXPress",
                                        result.stdout, re.M | re.S)
                    if ["|".join(s) for s in states] != EXPECTED:
                        raise ValueError(result.stdout)
                    start = result.stdout.split("AXStaticText Value=10000 recordings", 2)[1]
                    top, height = map(float, re.search(r"AXList Description=Recordings at [^ ]+ (\S+) [^ ]+ (\S+)", start).groups())
                    bounds = re.findall(r"AXPress row \d+ of 10000 at [^ ]+ (\S+) [^ ]+ (\S+)", start)
                    row["initial_visible_rows"] = sum(float(y) < top + height and float(y) + float(h) > top for y, h in bounds)
                    m = re.search(r"(\d+) frames, from event to drawn: median ([\d.]+) ms, 99% ([\d.]+) ms", result.stderr)
                    if not m:
                        raise ValueError(result.stderr)
                    row.update(frames=int(m[1]), event_to_draw_p50_ms=float(m[2]), event_to_draw_p99_ms=float(m[3]))
                if row["initial_visible_rows"] != 7:
                    raise ValueError(f"{name} initial viewport shows {row['initial_visible_rows']} rows")
                windows[name].append(row)
    return {name: {"model_trace_ms": models[name][1:], "window": windows[name][1:]} for name in programs}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--blood", type=Path, required=True)
    parser.add_argument("--blood-source", type=Path, required=True)
    parser.add_argument("--saanru", type=Path, default=ROOT / "target/release/saanru")
    parser.add_argument("--rounds", type=int, default=6)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if sys.platform != "darwin" or args.rounds < 1:
        parser.error("a Mac with Metal and at least one round are required")
    clock = ctypes.CDLL("/System/Library/Frameworks/QuartzCore.framework/QuartzCore").CACurrentMediaTime
    clock.restype = ctypes.c_double
    with tempfile.TemporaryDirectory(prefix="fieldnotes-timing-") as directory:
        work = Path(directory)
        header = (HERE / "presented.h").read_text()
        programs = {"Saanru": build_saanru(args.saanru.resolve(), work, header),
                    "Blood": build_blood(args.blood.resolve(), args.blood_source.resolve(), work, header)}
        load = os.getloadavg()
        data = measured(programs, args.rounds, clock)
        versions = {name: cmd([path, "version" if name == "Saanru" else "--version"], capture_output=True).stdout.strip()
                    for name, path in [("Saanru", args.saanru.resolve()), ("Blood", args.blood.resolve())]}
    report = dict(host=platform.platform(), cpu=cmd(["sysctl", "-n", "machdep.cpu.brand_string"], capture_output=True).stdout.strip(),
                  versions=versions, rounds=args.rounds, load_before=load, load_after=os.getloadavg(), samples=data)
    args.output.write_text(json.dumps(report, indent=2) + "\n")
    for name, values in data.items():
        first = [r["launch_to_first_present_ms"] for r in values["window"]]
        print(f"{name}: first present {statistics.median(first):.2f} ms, model trace {statistics.median(values['model_trace_ms']):.2f} ms")


if __name__ == "__main__":
    main()
