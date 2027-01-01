"""Replay one-shot program repairs against local compilers, without a model provider."""
import argparse
from collections import Counter
from contextlib import redirect_stderr
from functools import lru_cache
from hashlib import sha256
import io
import json
import os
from pathlib import Path
import re
import runpy
import shutil
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
TASKS = ("tsv-widest", "status-streak")
ARMS = ("saanru", "saanru-typed", "blood", "rust")
GRADE = runpy.run_path(str(HERE / "tsv-widest" / "grade.py"))
SEED = 9274103
FENCE = re.compile(r"(?m)^[ \t]*```([^\r\n]*)\r?$")


def digest(data):
    return sha256(data).hexdigest()


def strict_parse(raw):
    """Mirror the collection protocol, including a whole-answer Markdown fence."""
    raw = raw.strip()
    if raw.startswith("```") and raw.endswith("```"):
        if "\n" not in raw:
            raise ValueError("missing fenced JSON")
        raw = raw.split("\n", 1)[1].rsplit("```", 1)[0].strip()
    return json.loads(raw)


def fenced_parse(raw):
    fences = list(FENCE.finditer(raw))
    if len(fences) != 2 or fences[0][1].strip().lower() not in ("", "json") or fences[1][1].strip():
        raise ValueError("expected a single JSON code block")
    return json.loads(raw[fences[0].end():fences[1].start()])


def agent(saanru, src, env, *args):
    result = subprocess.run([saanru, "agent", *args], cwd=src, env=env, capture_output=True, timeout=60)
    if result.returncode:
        detail = (result.stdout or result.stderr).decode(errors="replace").strip().splitlines()
        raise ValueError("typed edit protocol refused: " + (detail[-1][:380] if detail else str(result.returncode)))
    return json.loads(result.stdout.splitlines()[-1])


def slot_tokens(symbols):
    if not isinstance(symbols, list):
        raise ValueError("missing recorded symbols")
    slots = {}
    for item in symbols:
        if not isinstance(item, dict) or not all(isinstance(item.get(k), str) for k in ("file", "symbol", "revision")):
            raise ValueError("malformed recorded symbol")
        key = item["file"], item["symbol"]
        if key in slots:
            raise ValueError("duplicate recorded symbol")
        slots[key] = item["revision"]
    return slots


def typed_edits(edits, record, src, files, saanru, env):
    # Tokens include paths. Bind the original offered tokens to these exact starter bytes,
    # then get a local precondition for each approved body immediately before applying it.
    slots = slot_tokens(record.get("symbols"))
    if "prompt" in record:
        # The captured prompt embeds the public sources and each offered slot as JSON lines.
        embedded = []
        for line in record["prompt"].splitlines():
            if line.startswith("{"):
                try:
                    embedded.append(json.loads(line))
                except ValueError:
                    continue
        sources = {name: (src / name).read_text(encoding="utf-8") for name in files}
        offered = [item for item in embedded if isinstance(item, dict) and {"file", "symbol", "revision"} <= item.keys()]
        if sources not in embedded or slot_tokens(offered) != slots:
            raise ValueError("provided sources or revisions disagree with archived prompt")
    local = set()
    for name in files:
        query = agent(saanru, src, env, "symbols", name)
        local.update((name, s["name"]) for s in query["symbols"])
    if slots.keys() != local:
        raise ValueError("archived symbols disagree with the untouched project")
    if not isinstance(edits, list):
        raise ValueError("expected a JSON array of body edits")
    seen = set()
    for edit in edits:
        if not isinstance(edit, dict) or not all(isinstance(edit.get(k), str) for k in ("file", "symbol", "body", "revision")):
            raise ValueError("malformed body edit")
        key = edit["file"], edit["symbol"]
        if key in seen or key not in slots or edit["revision"] != slots[key]:
            raise ValueError("invalid initial revision, file or symbol")
        seen.add(key)
    for edit in edits:
        name, symbol = edit["file"], edit["symbol"]
        current = agent(saanru, src, env, "symbol", name, symbol)
        agent(saanru, src, env, "edit", name, symbol, "--revision", current["revision"], "--body", edit["body"], "--apply")


@lru_cache(maxsize=None)
def oracle_cases(task, seed):
    spec = GRADE if task == "tsv-widest" else runpy.run_path(str(HERE / task / "cases.py"))
    return [(data, spec["expected"](data)) for data in spec["corpus"](seed)]


def score(edits, record, args, log):
    task, arm = record["task"], record["arm"]
    language = "saanru" if arm == "saanru-typed" else arm
    # Artifacts that the compiler or executable creates stay with this temporary build.
    with tempfile.TemporaryDirectory(dir=args.output) as directory:
        work = Path(directory)
        src = work / "source"
        shutil.copytree(HERE / task / "starter" / language, src)
        originals = {p.name: digest(p.read_bytes()) for p in src.iterdir()}
        files = {name: hashed for name, hashed in originals.items() if name != "package.blood"}
        env = dict(os.environ, SAANRU_CACHE=str(work / "cache"))
        if arm == "saanru-typed" or "source_sha256" in record:
            if record.get("source_sha256") not in (files, originals):
                raise ValueError("starting source digests differ from the archive")
        if arm == "saanru-typed":
            typed_edits(edits, record, src, files, args.saanru, env)
        else:
            if not isinstance(edits, dict) or edits.keys() - files.keys() or not all(isinstance(v, str) for v in edits.values()):
                raise ValueError("expected a JSON object mapping allowed source filenames to source text")
            for name, contents in edits.items():
                (src / name).write_text(contents, encoding="utf-8")
        binary = work / "program"
        with redirect_stderr(log):
            GRADE["build"](language, src, binary, args, env=env)
        cases = oracle_cases(task, args.seed)
        passed = 0
        for data, want in cases:
            result = subprocess.run([binary], cwd=src, env=env, input=data, capture_output=True, timeout=4)
            passed += (result.returncode, result.stdout, result.stderr) == (0, want, b"")
        return {"grade": "pass" if passed == len(cases) else "wrong output", "passed": passed, "cases": len(cases)}


def run_score(edits, record, args):
    log = io.StringIO()
    try:
        return score(edits, record, args, log)
    except (ValueError, OSError, subprocess.TimeoutExpired, SystemExit) as exc:
        return {"grade": "failed", "reason": (log.getvalue().strip() or str(exc))[:520]}


def replay(record, args):
    raw = record["response"]
    if record.get("provider_error"):
        failed = {"grade": "failed", "reason": "provider did not return a successful submission"}
        return failed, failed
    try:
        edits = strict_parse(raw)
    except ValueError as exc:
        strict = {"grade": "failed", "reason": "response format: " + str(exc)}
        try:
            recovered = fenced_parse(raw)
        except ValueError as err:
            return strict, {"grade": "failed", "reason": "response format: " + str(err)}
        return strict, run_score(recovered, record, args)
    strict = run_score(edits, record, args)
    return strict, strict


def records(path):
    attempts, seen = [], set()
    for line_no, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if not line.strip():
            continue
        try:
            record = json.loads(line)
            task, arm, rep = record["task"], record["arm"], record["replicate"]
            if task not in TASKS or arm not in ARMS or type(rep) is not int or rep < 1 or not isinstance(record["response"], str):
                raise ValueError("invalid task, arm, replicate or response")
            if (task, arm, rep) in seen:
                raise ValueError("duplicate attempt")
            seen.add((task, arm, rep))
            if "prompt" in record and digest(record["prompt"].encode()) != record.get("prompt_sha256"):
                raise ValueError("recorded prompt digest differs")
        except (ValueError, KeyError, TypeError, AttributeError) as exc:
            raise SystemExit(f"{path}:{line_no}: {exc}") from None
        attempts.append(record)
    if not attempts:
        raise SystemExit("no attempts to replay")
    return attempts


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("responses", type=Path, help="archived JSONL attempts")
    parser.add_argument("--output", type=Path, required=True, help="new replay output directory")
    parser.add_argument("--seed", type=int, default=SEED)
    for lang, default in (("saanru", "saanru"), ("blood", "blood"), ("rust", "rustc")):
        parser.add_argument("--" + lang, default=default, metavar="COMPILER")
    args = parser.parse_args()
    attempts = records(args.responses)
    languages = {"saanru" if item["arm"] == "saanru-typed" else item["arm"] for item in attempts}
    versions = {}
    for lang in sorted(languages):
        binary = shutil.which(getattr(args, lang))
        if not binary:
            parser.error(f"missing {lang} compiler")
        path = str(Path(binary).absolute())
        setattr(args, lang, path)
        versions[lang] = subprocess.check_output([path, "--version"], text=True).strip()
    args.output = args.output.resolve()
    args.output.mkdir(parents=True, exist_ok=False)
    counts = {mode: Counter() for mode in ("strict", "format_tolerant")}
    with (args.output / "scores.jsonl").open("w", encoding="utf-8") as out:
        for record in attempts:
            result = {key: record[key] for key in ("task", "arm", "replicate")}
            result["response_sha256"] = digest(record["response"].encode())
            result["strict"], result["format_tolerant"] = replay(record, args)
            print(json.dumps(result), file=out, flush=True)
            for mode in counts:
                counts[mode][result[mode]["grade"]] += 1
    summary = dict(seed=args.seed, attempts=len(attempts), grades=counts, compilers=versions,
                   responses_sha256=digest(args.responses.read_bytes()))
    (args.output / "summary.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(counts))


if __name__ == "__main__":
    main()
