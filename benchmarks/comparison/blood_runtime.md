# Native reservoir simulation

Each program generates the same 16-bit meter readings, updates stored energy subject to a fixed capacity, and sums imported and spilled energy. The loop is sequential because the stored energy at one step determines the balance at the next. A Python reference independently clamps the balance at each step. It skips a full sensor period only when both the sensor and storage state repeat.

From the Krait repository, with both compilers installed locally:

```sh
python3 -B benchmarks/comparison/blood_runtime.py \
  --krait /path/to/krait --blood /path/to/blood \
  --steps 30000000 --seed 7 --rounds 8
```

The driver builds fresh native executables with `krait build --opt-level 3` and `blood build --release --opt 3`. Both use their default checked arithmetic. The step count and seed are command-line arguments. Every execution must print the reference checksum. Each binary runs once on the full input before measurement. The language that runs first alternates by round.

Each executable measures the simulation with its monotonic clock at millisecond resolution. A separate host timer surrounds process launch through exit, including argument parsing and output. Each round also launches a zero-step process to measure that overhead. Compilation is outside all timers.

## Observed results

Apple M5 Pro, macOS 27.3 arm64, Apple Clang 21.0.0. Krait 0.2.2 was built with `cargo build --release --locked` from commit `371b588e4f4ab4f0a186cfc53e4546f70b196cf8`. Blood used the official 0.0.24 macOS arm64 binary, store vintage `#e480e909`. Both returned **444595307398** for 30 million samples at seed 7.

| Milliseconds, median (min–max), 8 runs | Krait | Blood |
|---|---:|---:|
| Simulation | 69 (60–83) | 72 (61–78) |
| Full process | 80.854 (66.579–94.408) | 83.895 (67.475–89.133) |
| Zero-step process | 10.566 (6.729–17.425) | 10.111 (6.573–20.656) |

Both series slowed over these runs and the ranges overlap. This measures one scalar loop on one host. [Raw samples](blood_runtime_results.json)
