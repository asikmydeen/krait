#!/usr/bin/env python3
"""Makes shaders.h, the shaders of the window on Linux as the words that Vulkan takes.

    python3 runtime/window/shaders/make.py            needs glslangValidator (apt install glslang-tools)
    python3 runtime/window/shaders/make.py --check    fails if shaders.h was made from other sources

Each version of glslangValidator writes other words, so the check compares a hash of the sources, and
needs no tool. If there is one, it also compiles them, and spirv-val reads the words of shaders.h."""
import hashlib, os, re, shutil, struct, subprocess, sys, tempfile

here = os.path.dirname(os.path.abspath(__file__))
SHADERS = [("shapes_vert", "shapes.vert", []), ("shapes_frag", "shapes.frag", []), ("shapes_rare", "shapes.frag", ["-DRARE"]), ("put_vert", "put.vert", []), ("put_frag", "put.frag", []), ("put_cut", "put.frag", ["-DCUT"]),
           ("glass", "glass.frag", []), ("glass_cover", "glass.frag", ["-DCOVER"]), ("glass_color", "glass.frag", ["-DCOLOR"]), ("pass", "pass.frag", []), ("blend", "blend.frag", [])]


def sources():
    h = hashlib.sha256()
    for f in sorted(os.listdir(here)):
        if f.endswith((".glsl", ".vert", ".frag")) and not f.startswith("."):
            with open(os.path.join(here, f), "rb") as r:
                text = r.read()
            h.update(f"{f} {len(text)}\n".encode() + text)
    h.update(repr(SHADERS).encode())
    return h.hexdigest()


def compiled(folder):
    out = {}
    for name, file, flags in SHADERS:
        to = os.path.join(folder, name)
        # Vulkan 1.0 takes only SPIR-V 1.0. Without names (-g0) it is half as large.
        r = subprocess.run(["glslangValidator", "-V", "--target-env", "vulkan1.0", "-g0", *flags, "-o", to, os.path.join(here, file)], capture_output=True, text=True)
        if r.returncode:
            sys.exit(f"{file}: {r.stdout}{r.stderr}")
        with open(to, "rb") as f:
            data = f.read()
        out[name] = struct.unpack(f"<{len(data) // 4}I", data)
    return out


def valid(words, folder):
    if not shutil.which("spirv-val"):
        return
    for name, w in words.items():
        to = os.path.join(folder, name + ".words")
        with open(to, "wb") as f:
            f.write(struct.pack(f"<{len(w)}I", *w))
        r = subprocess.run(["spirv-val", "--target-env", "vulkan1.0", to], capture_output=True, text=True)
        if r.returncode:
            sys.exit(f"{name}: {r.stdout}{r.stderr}")


def main():
    path = os.path.join(here, "shaders.h")
    has_tool = shutil.which("glslangValidator")
    with tempfile.TemporaryDirectory() as folder:
        if "--check" in sys.argv:
            with open(path) as f:
                text = f.read()
            if f"sources: {sources()}" not in text:
                sys.exit("runtime/window/shaders/shaders.h is older than the shaders; run runtime/window/shaders/make.py")
            words = {name: [int(x, 16) for x in re.findall(r"0x[0-9a-f]+", body)] for name, body in re.findall(r"kw_spv_(\w+)\[\] = \{(.*?)\};", text, re.S)}
            if set(words) != {s[0] for s in SHADERS}:
                sys.exit("shaders.h does not have each of the shaders")
            valid(words, folder)
            if has_tool:
                compiled(folder)
            return
        if not has_tool:
            sys.exit("needs glslangValidator; install it with `apt install glslang-tools` or `brew install glslang`")
        words = compiled(folder)
        valid(words, folder)
    lines = ["/* Made by make.py from the shaders in this folder, so do not edit it.", f"   sources: {sources()} */", "#ifndef SAANRU_WINDOW_SHADERS", "#define SAANRU_WINDOW_SHADERS", "#include <stdint.h>"]
    for name, w in words.items():
        lines.append(f"static const uint32_t kw_spv_{name}[] = {{")
        lines += ["".join(f"0x{x:x}," for x in w[i:i + 24]) for i in range(0, len(w), 24)]
        lines.append("};")
    with open(path, "w") as f:
        f.write("\n".join(lines + ["#endif", ""]))


main()
