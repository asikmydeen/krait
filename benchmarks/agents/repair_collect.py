"""Collect fresh, isolated, single-submission repair attempts for repair_replay.py."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import hashlib
from itertools import product
import json
from pathlib import Path
import random
import shutil
import subprocess
import time


HERE = Path(__file__).resolve().parent
TASKS = ["tsv-widest", "status-streak"]
ARMS = ["saanru", "saanru-typed", "rust", "blood"]
GUIDE = ("You are repairing a small program in the indicated language. You have one submission, "
         "no tools, and no hidden-test feedback. Base your answer only on this task and the "
         "supplied sources. Preserve public signatures. Return only the requested JSON.")


def digest(contents):
    return hashlib.sha256(contents).hexdigest()


def public_prompt(task, arm, directory, saanru):
    language = "saanru" if arm == "saanru-typed" else arm
    shutil.copytree(HERE / task / "starter" / language, directory)
    files = sorted(p for p in directory.iterdir() if p.name != "package.blood")
    sources = {p.name: p.read_text() for p in files}
    text = (f"Language: {language}.\n" + (HERE / task / "TASK.md").read_text()
            + "\n" + json.dumps(sources, ensure_ascii=False) + "\n")
    symbols = []
    if arm == "saanru-typed":
        text += ('You are submitting revision-checked Saanru function bodies. For each changed function return one object '
                 'in a JSON array: {"file":"filename","symbol":"function name","revision":"revision shown","body":"complete braced function body"}. '
                 'The evaluator applies them to the exact starting sources.\n')
        for path in files:
            out = subprocess.check_output([saanru, "agent", "symbols", path.name], cwd=directory, text=True)
            header = json.loads(out.splitlines()[-1])
            for item in header["symbols"]:
                slot = dict(file=path.name, symbol=item["name"], revision=header["revision"])
                symbols.append(slot)
                text += json.dumps(dict(**slot, analysis=item["analysis"])) + "\n"
    else:
        text += "Return a JSON object mapping each changed filename to its complete corrected contents."
    return dict(prompt=text, prompt_sha256=digest(text.encode()), symbols=symbols,
                source_sha256={p.name: digest(p.read_bytes()) for p in files})


def collect(job, args):
    task, arm, replicate = job
    folder = args.work / f"{task}-{arm}-{replicate}"
    public = public_prompt(task, arm, folder / "source", args.saanru)
    command = [
        args.claude, "-p", "--model", args.model, "--effort", "low", "--tools", "",
        "--strict-mcp-config", "--mcp-config", '{"mcpServers":{}}', "--safe-mode",
        "--no-session-persistence", "--setting-sources", "", "--system-prompt", GUIDE,
        "--output-format", "json", "--max-budget-usd", str(args.per_call_usd),
    ]
    start = time.monotonic()
    report = dict(task=task, arm=arm, replicate=replicate, **public)
    try:
        run = subprocess.run(command, input=public["prompt"], capture_output=True, text=True,
                             cwd=folder / "source", timeout=args.timeout)
        result = json.loads(run.stdout)
        report.update(response=result.get("result", ""), turns=result.get("num_turns"),
                      cost_usd=result.get("total_cost_usd"), tokens=result.get("usage"),
                      model_usage=result.get("modelUsage"), provider_error=bool(result.get("is_error") or run.returncode))
    except (OSError, ValueError, subprocess.TimeoutExpired) as exc:
        report.update(response="", turns=None, cost_usd=None, tokens=None, model_usage=None,
                      provider_error=True, error_type=type(exc).__name__)
    report["seconds"] = round(time.monotonic() - start, 3)
    (folder / "attempt.json").write_text(json.dumps(report, ensure_ascii=False) + "\n")
    return report


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--work", type=Path, required=True, help="a new directory for the full trial")
    p.add_argument("--saanru", default="saanru")
    p.add_argument("--claude", default="claude")
    p.add_argument("--model", default="haiku")
    p.add_argument("--replicates", type=int, default=2)
    p.add_argument("--order-seed", type=int, default=157)
    p.add_argument("--case-seed", type=int, default=9274103)
    p.add_argument("--jobs", type=int, default=3)
    p.add_argument("--timeout", type=int, default=170)
    p.add_argument("--per-call-usd", type=float, default=0.20)
    args = p.parse_args()
    if min(args.jobs, args.replicates, args.timeout, args.per_call_usd) <= 0:
        p.error("jobs, replicates, timeout and per-call budget must be positive")
    for name in ("saanru", "claude"):
        binary = shutil.which(getattr(args, name))
        if binary is None:
            p.error(f"cannot find {name}")
        setattr(args, name, str(Path(binary).absolute()))
    args.work = args.work.absolute()
    args.work.mkdir(parents=True)
    jobs = list(product(TASKS, ARMS, range(1, args.replicates + 1)))
    random.Random(args.order_seed).shuffle(jobs)
    design = dict(jobs=jobs, model_selector=args.model, task_seed=args.case_seed, order_seed=args.order_seed,
                  replicates=args.replicates, limit_usd_per_call=args.per_call_usd, attempts=1, tools=[],
                  task_content={task: digest((HERE / task / "TASK.md").read_bytes()) for task in TASKS})
    (args.work / "design.json").write_text(json.dumps(design, indent=2) + "\n")
    with (args.work / "attempts.jsonl").open("x") as output, ThreadPoolExecutor(args.jobs) as pool:
        for record in pool.map(lambda job: collect(job, args), jobs):
            print(json.dumps(record, ensure_ascii=False), file=output, flush=True)


if __name__ == "__main__":
    main()
