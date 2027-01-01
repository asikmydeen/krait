"""Profile Saanru CommonMark on sixteen copies of the official cmark 0.31.2 spec."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
INPUT = "cd9c1113e1139b0654316a456bd0189c9e9e0923bdbcc96bda3d73dd4262747a"
HTML = "ebe2ba436364d76f350ceb0047126542e91923657730d5f9931cb525189a17c1"

# Anchor only to this compiler's C output. Recheck anchors when its lowering changes.
def instrument(source):
    result = []

    def before(marker, code):
        if source.count(marker) != 1:
            raise ValueError(f"expected one emitted-C anchor: {marker!r}")
        result.append((source.index(marker), code + "\n"))

    def after(marker, code):
        if source.count(marker) != 1:
            raise ValueError(f"expected one emitted-C anchor: {marker!r}")
        result.append((source.index(marker) + len(marker), "\n" + code + "\n"))

    def count(marker, code):
        after(marker, "#ifdef COUNT_WORK\n" + code + "\n#endif")

    after("#include <time.h>", (HERE / "mark_probe.h").read_text())
    after(" saanru_f_main() {", 'snapshot("entry");')
    before("        if (((int64_t)(saanru_f_String_3a__3a_valid_5f_up_5f_to((&v_input)))",
           'snapshot("read_and_args");')
    normalize = re.findall(r"^ +saanru_string \w+ = saanru_f_text_3a__3a_normalize_5f_input", source, re.MULTILINE)
    if len(normalize) != 1:
        raise ValueError("expected one input normalization")
    before(normalize[0], 'snapshot("validate");')
    batched = "saanru_f_blocks_3a__3a_write(" in source
    parse = ("        saanru_s_blocks_3a__3a_Document v_doc = saanru_f_blocks_3a__3a_parse"
             if batched else "            saanru_string __t_7 = saanru_f_blocks_3a__3a_render")
    before(parse,
           'snapshot("normalize");')
    after("        (void)(saanru_f_blocks_3a__3a_close_5f_to((&v_doc), INT64_C(1)));",
          'snapshot("parse_blocks");')
    tree_ready = ("        return v_doc;" if batched else
                  "        int64_t v_id = ((*saanru_at_std_3a__3a_vec_3a__3a_Vec_3c_blocks_3a__3a_Node_3e_(&((v_doc).v_nodes)")
    before(tree_ready, r"""
snapshot("list_tightness");
#ifdef COUNT_WORK
long long content = 0, info = 0, content_cap = 0, info_cap = 0;
for (int64_t i = 0; i < v_doc.v_nodes.v_len; i++) {
    saanru_s_blocks_3a__3a_Node node = v_doc.v_nodes.v_buf.data[i];
    content += node.v_content.len;
    info += node.v_info.len;
    content_cap += saanru_string_own(node.v_content.ptr);
    info_cap += saanru_string_own(node.v_info.ptr);
}
fprintf(stderr, "counts lines %lld nodes %lld cap %lld node_size %zu ref_entries %lld "
                "content_bytes %lld info_bytes %lld unique_content_cap %lld unique_info_cap %lld open_stack_bytes %zu\n",
        (long long)v_line, (long long)v_doc.v_nodes.v_len, (long long)v_doc.v_nodes.v_cap,
        sizeof(saanru_s_blocks_3a__3a_Node), (long long)v_doc.v_refs.v_keys.v_len,
        content, info, content_cap, info_cap, (size_t)v_doc.v_open.v_cap * sizeof(*v_doc.v_open.v_buf.data));
#endif
""")
    if batched:
        count("static inline void saanru_put(saanru_str s) {", "written += s.len;")
        before("        saanru_drop_blocks_3a__3a_Document(&v_tree);", r"""
snapshot("render_and_write");
#ifdef COUNT_WORK
fprintf(stderr, "counts inline_calls %lld inline_input_bytes %lld piece_calls %lld output_bytes %lld\n",
        inlines, inline_bytes, pieces, written);
#endif
""")
        after("        saanru_drop_blocks_3a__3a_Document(&v_tree);", 'snapshot("doc_drop");\nreport();')
    else:
        before("            saanru_drop_blocks_3a__3a_Document(&v_doc);", r"""
snapshot("render_inlines_and_blocks");
#ifdef COUNT_WORK
fprintf(stderr, "counts inline_calls %lld inline_input_bytes %lld piece_calls %lld "
                "output_bytes %lld unique_out_cap %lld\n",
        inlines, inline_bytes, pieces, (long long)v_out.len, (long long)saanru_string_own(v_out.ptr));
#endif
""")
        before("        (void)(((saanru_put(((saanru_str){ (__t_7).ptr, (__t_7).len })), (saanru_unit)0)));",
               'snapshot("doc_drop");')
        before("            saanru_drop_String(&__t_7);", 'snapshot("write");\nreport();')
    count("static inline saanru_string saanru_string_alloc(int64_t n) {", "allocations[current]++;")
    count("static char* saanru_string_room(char* ptr, int64_t len, int64_t n) {", "growths[current]++;")
    count("static inline void saanru_string_add(saanru_string* s, const char* p, int64_t n) {",
          "if (n > 0) { adds[current]++; appended[current] += n; }")
    count("static inline saanru_s_inlines_3a__3a_Piece saanru_f_inlines_3a__3a_piece(saanru_string v_body, saanru_string v_alt) {",
          "pieces++;")
    count("const saanru_s_std_3a__3a_map_3a__3a_Map_3c_String_2c__20_syntax_3a__3a_Target_3e_* v_refs, bool v_raw) {",
          "inlines++; inline_bytes += v_s.len;")
    for index, inserted in sorted(result, reverse=True):
        source = source[:index] + inserted + source[index:]
    return source


def run(exe, fixture, dest, reference):
    with dest.open("wb") as output:
        result = subprocess.run([exe, "--commonmark", "--unsafe-html", fixture],
                                stdout=output, stderr=subprocess.PIPE, text=True, check=True)
    if dest.read_bytes() != reference:
        raise ValueError(f"HTML differs from cmark for {exe}")
    return result.stderr


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for flag in ("saanru", "cmark", "spec-text"):
        parser.add_argument("--" + flag, type=Path, required=True)
    parser.add_argument("--rounds", type=int, default=5)
    args = parser.parse_args()
    if args.rounds < 1:
        parser.error("--rounds must be positive")
    if platform.system() not in ("Darwin", "Linux"):
        parser.error("getrusage units are defined here for macOS and Linux")
    compiler = args.saanru.resolve(strict=True)
    spec = b"\n\n".join([args.spec_text.read_bytes()] * 16)
    if hashlib.sha256(spec).hexdigest() != INPUT:
        raise ValueError("expected cmark 0.31.2 test/spec.txt")
    cc = os.environ.get("CC", "cc")
    with tempfile.TemporaryDirectory() as directory:
        tmp = Path(directory)
        fixture, c, dest = tmp / "spec-16.md", tmp / "mark.c", tmp / "out.html"
        fixture.write_bytes(spec)
        cmark = args.cmark.resolve(strict=True)
        reference = subprocess.check_output([cmark, "--unsafe", fixture])
        if hashlib.sha256(reference).hexdigest() != HTML:
            raise ValueError("unexpected reference HTML")
        control = tmp / "mark"
        # Use the compiler's bundled std. A local copy can load unrelated modules with native hosts.
        project = tmp / "renderer"
        project.mkdir()
        for module in (ROOT / "examples/commonmark").glob("*.snru"):
            shutil.copyfile(module, project / module.name)
        subprocess.run([compiler, "build", project / "main.snru", "-o", control,
                        "--emit-c", c], cwd=tmp, check=True, stdout=subprocess.DEVNULL)
        if run(control, fixture, dest, reference):
            raise ValueError("unexpected stderr from control binary")
        c.write_text(instrument(c.read_text()))
        print(json.dumps(dict(host=platform.platform(), input_sha256=INPUT, html_sha256=HTML,
                              input_bytes=len(spec), output_bytes=len(reference),
                              saanru=subprocess.check_output([compiler, "version"], text=True).strip(),
                              cc=subprocess.check_output([cc, "--version"], text=True).splitlines()[0])))
        for name, flags, rounds in (("clock", [], args.rounds), ("work", ["-DCOUNT_WORK"], 1)):
            exe = tmp / name
            subprocess.run([cc, "-std=c11", "-O2", "-w", *flags, "-o", exe, c], check=True)
            for i in range(rounds):
                row = {"mode": name, "round": i + 1, "stages": {}}
                for line in run(exe, fixture, dest, reference).splitlines():
                    fields = line.split()
                    if fields[0] in ("stage", "work"):
                        row["stages"][fields[1]] = list(map(int, fields[2:]))
                    elif fields[0] == "counts":
                        row.update({fields[j]: int(fields[j + 1]) for j in range(1, len(fields), 2)})
                    else:
                        raise ValueError(f"unexpected probe output: {line}")
                expected_stages = 7 if "render_and_write" in row["stages"] else 8
                if len(row["stages"]) != expected_stages:
                    raise ValueError("incomplete profile")
                print(json.dumps(row))


if __name__ == "__main__":
    main()
