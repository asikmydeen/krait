# Status streak repair

Each agent receives the same task and a two-file starter in one language. Blood also
receives its package manifest. Run these commands from the repository root. The shared
grader accepts `--saanru`, `--blood` and `--rust` to select local compilers.

```sh
python3 -B benchmarks/agents/tsv-widest/grade.py --task status-streak stage saanru /tmp/streak-saanru
python3 -B benchmarks/agents/tsv-widest/grade.py --task status-streak --seed 18503 grade saanru /tmp/streak-saanru
python3 -B benchmarks/agents/tsv-widest/grade.py --task status-streak --seed 18503 smoke
```

`stage` creates a new directory with the prompt and public source files. Use `blood`
or `rust` for the other languages. For a blind attempt, give the agent only that
directory and record a fresh evaluator seed before collecting submissions.

`grade` compiles a copy and compares stdout byte for byte with an independent Python
oracle. It requires exit status zero, empty stderr and completion within five seconds
per invocation. It runs Saanru both natively and with `run --interp` and checks the
two agree. Blood and Rust run their native binaries. Cases include exhaustive inputs
of up to three records over a four-record alphabet, a long streak, UTF-8 and NUL
records, and seeded mixtures with and without a final newline. The oracle groups
consecutive successful rows and selects the maximum (length, starting row).

`smoke` applies the evaluator's reference patch to a temporary copy and grades both
versions in each language. It requires each starter to fail the two separate controls
for prefix matching and ties and each repair to pass the whole corpus. On macOS
arm64, Krait 0.5.0, Blood 0.0.28 and Rust 1.98.1 had the same scores. The starter
passed 67 of 190 cases at seed 18503 and 68 of 190 at seed 991479. The repair passed
all 190 cases at each seed.
