# Agents writing Krait and Rust

Twelve tasks (synthesis, repair, change, ownership, foreign calls, optimizing), three
seeds each, with the same text, tools and limits in both languages. Hidden tests grade the
result. `benchmarks/agents/trial.py` runs and grades it; every run is in
`benchmarks/agents/results/`. December 2026, $21.03 at list price.

**Krait costs agents more than Rust: about 4 times with Haiku, 3 with Sonnet and Opus.**
Nearly every program came out right in both, so these tasks say nothing about which
language gives more correct programs. They are too easy for that.

| Round | Model | Language | Right | Mean cost | Median turns | Runs that met an error code |
|---|---|---|---:|---:|---:|---:|
| 1 | Haiku 5.5 | Krait | 36/36 | $0.0171 | 15.5 | 26 |
| 1 | Haiku 5.5 | Rust | 36/36 | $0.0043 | 6 | not counted |
| 1 | Sonnet 5.5 | Krait | 36/36 | $0.0818 | 8 | 26 |
| 1 | Sonnet 5.5 | Rust | 36/36 | $0.0268 | 3 | not counted |
| 1 | Opus 5.5 | Krait | 36/36 | $0.2740 | 9 | 24 |
| 1 | Opus 5.5 | Rust | 36/36 | $0.0893 | 4 | not counted |
| 2 | Haiku 5.5 | Krait | 35/36 | $0.0180 | 14.5 | 26 |
| 2 | Sonnet 5.5 | Krait | 36/36 | $0.0731 | 6 | 11 |

Between the rounds the compiler learned to accept the spellings that agents had tried in
round 1 (commit `e770631`). Sonnet got 11% cheaper and met errors in 11 runs instead of 26.
Haiku did not get cheaper. Round 2 used the same tasks the changes were made for, and had no
Rust runs of its own, so it is the friendliest possible test of them.

By task, Krait's cost over Rust's in round 1 ranged from 1.5 (`inversions`) and 2.1 (`bank`)
to 5.2 (`topwords`) and 5.3 (`lru`).

## What the runs found in Krait

- The one wrong answer was Krait's fault. A `std::map` that had grown past 8 entries and
  shrunk again no longer found keys added after that. The program was right. The model test
  of the map never shrank one that far; now it does.
- Appending to a string copied all of it each time: 300,000 appends took 5 s. One agent
  spent its 20 minutes finding that out. A string nothing else reads is now handed over.
- Looking for more of the kind: `Vec.sort` was an insertion sort (80,000 strings: 10 s, now
  about 0.1 s), and `map.remove` rebuilt its table each time.
- A method could be given a `str` view of the text it was changing, `d.add(d.text)`, and read
  freed memory. The checker now rejects it, as it did for functions.

These fixes came after round 2. No trial has measured them.

## Limits

An agent has seen a lot of Rust and no Krait; it reads Krait's guide in every run, and that is
part of the cost. Three seeds and twelve small tasks show large differences only. Wall times
of round 2 are not comparable, since the machine was busy.
