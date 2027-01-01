# Replay the one-shot repair trial

The two tasks are the widest TSV row and the longest status streak. Each model
received a task and the starter sources for one language. It submitted one response
with no tools, compiler diagnostics or test feedback. Saanru had two submission
formats: complete source files and function bodies carrying the original revision
tokens. Blood and Rust used complete source files. The status-streak grader can also
check interpreter parity independently of the native-only trial.

The replay uses the recorded response, local compilers and the repository fixtures.
From the repository root, choose a new output directory.

```sh
python3 -B benchmarks/agents/repair_replay.py responses.jsonl \
  --saanru /path/to/saanru --blood /path/to/blood --rust rustc \
  --seed 9274103 --output /tmp/repair-replay
```

The original toolchains were Krait 0.5.0, Blood 0.0.28 and Rust 1.98.1.
The original grading seed was 9274103. With that seed there are 93 TSV cases and
191 status-streak cases. A different seed checks robustness on a different corpus.

## Input

Supply one JSON object per line. Required fields are `task` (`tsv-widest` or
`status-streak`), `arm` (`saanru`, `saanru-typed`, `blood` or `rust`), a positive
integer `replicate`, and `response` containing the exact response text. Each
(task, arm, replicate) must be unique. A truthy `provider_error` records a failed
provider response. An optional `prompt` is checked against `prompt_sha256`.

Typed records also require the evaluator's capture of the public starter in
`source_sha256` (filename to SHA-256) and the offered `symbols` (an array of
objects with `file`, `symbol` and `revision`). For a typed record with a prompt,
the replay checks the captured sources and offered tokens against the prompt
itself. Tokens also depend on the original working directory. The grader validates
every submitted token against the original offers before applying any edit. It
then asks the local compiler for a fresh token immediately before editing each
symbol, including after an earlier edit to a module it depends on.

## Scores

`scores.jsonl` contains one result per attempt. `summary.json` records counts by
score, compiler versions, input digest and seed. A partial input file replays just
the attempts it contains. The tool exits successfully after scoring all well-formed
records, including submissions that fail.

The primary `strict` rule accepts the collection protocol's JSON or a fence around
the whole answer. The secondary `format_tolerant` rule additionally accepts one
JSON or unlabelled fenced block surrounded by prose. Multiple blocks or prose
without a fence fail the secondary rule. Neither score changes the submitted
source text. File replacements may name only public source files. The Blood manifest
and the evaluator are outside the editable set. Duplicate typed targets, unknown
symbols and stale original revisions fail.

Both scores rebuild the submission from a fresh copy of the starter and compare
native stdout bytes, stderr and exit status to the independent oracle. A case has
four seconds. A response that parses under the primary rule uses its primary
execution result for both scores. The grader runs submitted native code with the
invoking account's permissions. Use an isolated environment for untrusted submissions.
Replay measures correctness. Model-side time, costs and token counts come from the
original capture.

## December 31 pilot

Two fresh sessions per task and arm used Claude Haiku 4.5
(`us.anthropic.claude-haiku-4-5-20251001-v1:0`). The tasks, order seed, grading
seed, per-call budget and one-submission limit were fixed before collection.
Each session received only the public task and source texts. The typed arm
also received the compiler's symbol report and revision tokens. Tools were
disabled. Each attempt had one turn and zero diagnostic round trips. The
provider generated independently on each call. The seed controls the hidden
cases and ordering, not model generation.

| Arm | Strict first submissions | With one fenced JSON block extracted | Total list-price USD |
|---|---:|---:|---:|
| Saanru file edits | 0/4 | 4/4 | 0.175655 |
| Saanru typed body edits | 0/4 | 0/4 | 0.245240 |
| Blood file edits | 0/4 | 4/4 | 0.172602 |
| Rust file edits | 0/4 | 4/4 | 0.137060 |

All 16 responses included prose outside the requested JSON. The secondary rule
was added after the first response to distinguish formatting from program
correctness. Each of the 12 accepted file repairs passed every byte-oracle case.
All four typed responses supplied a complete `fn` declaration as the body. The
compiler refused the edit. Total provider-reported list price was $0.730557
including all failures. An initial provider connection timeout returned no
response or usage record. These two tasks measure first submissions on one
model. An interactive repair loop with compiler feedback remains unmeasured.
[Design](results/repairs-2026-12-31-design.json) · [Captured prompts, completed responses and costs](results/repairs-2026-12-31.jsonl) · [Replayed scores](results/repairs-2026-12-31-scores.jsonl)

To collect a fresh set with the same prompt construction, provision a working
Claude CLI provider in the environment. The command makes 16 paid calls with
a cap of $0.20 per call and writes results to a new directory. Offline replay
of the archived responses requires no provider.

```sh
python3 -B benchmarks/agents/repair_collect.py --work /tmp/new-saanru-repairs \
  --saanru /path/to/saanru --claude /path/to/claude --model haiku
```

## Recovery after feedback

A separate design continued replicate one of each task and edit mode on the
published compiler. Each new call received the original task, the immediately
preceding response and a public format, edit or build diagnostic. The same
Haiku model had two additional submissions and no tools or hidden test
feedback. The protocol and spending limits were locked before new responses.

On the original strict scoring rule, five of eight had their first correct
repair on turn two and one on turn three. Both Saanru file-edit tasks and both
Rust tasks passed on turn two. Blood passed one task on turn two and the other
on turn three. The two Saanru typed attempts used all three turns and still
failed. The eight sessions used 19 submissions and 11 diagnostic round trips.
The 11 additional calls cost $0.465309 at list price. Including their eight
originals, the feedback group cost $0.840929. The two experiments together
cost $1.195866 across 27 distinct completed calls.

The new `saanru agent edit` diagnostic for a full function declaration was
added after the first pilot. Both experiments graded submissions using 0.5.0.
[Follow-up design](results/repairs-feedback-2026-12-31-design.json) · [All turns and public feedback](results/repairs-feedback-2026-12-31.jsonl) · [Costs and first correct turn](results/repairs-feedback-2026-12-31-analysis.json)
