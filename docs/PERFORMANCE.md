# Performance: how Saanru is fast, and the numbers

Saanru is designed for fast compilation and native execution. The timings on this page
were recorded before the rename with Krait. The commands use the current Saanru spelling.

For measured comparisons with Blood, C++, Node and Python, including the cost of foreign calls and a database-backed web application, see [External validation of Krait 0.2.3](EXTERNAL_VALIDATION.md).

## 1. Compile speed

- **Single small binary, no build system.** The compiler is a Rust program with
  no third-party dependencies. `saanru check file.snru` runs the whole Saanru
  pipeline in one process. Foreign package installation is a separate CLI command.
- **Pipeline order**: lex -> parse -> module load and name resolution ->
  `impl` desugaring -> monomorphization -> checking -> (interpreter or C codegen).
  Each stage is a straightforward pass over the AST.
- **Measured**: `saanru check benchmarks/sieve.snru` takes **~2.5 ms** end to end
  (process start included), as reported by `benchmarks/bench.py`:
  `compile_check_seconds`.
- **Watch mode for edit loops**: `saanru check --watch file.snru` re-checks on change and
  reports edit-to-diagnostic latency; measured on this machine at **~7.6 ms**
  (dominated by the 20 ms poll interval; the check itself is 0.08-0.2 ms for a
  small file).

For comparison, Rattle's published README says bootstrapping its compiler takes
4-6 hours on 12 cores / 32 GiB and its incremental target is under 100 ms.
These numbers are not measured against each other here (Rattle only runs on
x86-64 Linux), but the order of magnitude of Saanru's compile step is
milliseconds.

## 2. Run-time speed

### The backend

`saanru build` emits C11 and hands it to the system C compiler at `-O2` by
default. That means Saanru inherits the C compiler's optimizations (inlining,
register allocation, vectorization) for free, and the generated C maps Saanru
values directly to C values:

- integers and floats -> `int64_t`/`uint64_t`/`float`/`double` (no boxing)
- structs/arrays -> C structs (value semantics = C struct assignment)
- enums -> tag + union
- `Vec<T>` -> struct with a heap `Buffer<T>`
- strings -> `{char*, len}`, two words that functions take and return in registers. A
  header in front of the bytes has the reference count and how much room there is

`--opt-level 3 --native --lto` are available when you want more from the C
compiler; in the benchmark suite they did not beat `-O2` by more than noise, so
the default stays portable `-O2`.

On Linux the C compiler also gets `-fstack-protector`. The GCC of Ubuntu guards the
stack of every function that has a variable with an address, which is most functions
that return a text. With this flag it does so for those with an array of bytes, as the
compiler on macOS does. `--cc-flags "-fstack-protector-strong"` brings the other back.

### Checked by default, and at C parity

The default build keeps bounds checks, overflow checks and contract checks. The
range analysis (`src/range.rs`) removes the checks it can prove unnecessary:

- **Bounds-check elimination**: if an index's interval lies inside the array's
  static length, no bounds check is emitted. `tests/pass/bounds.snru` compiles to
  zero bounds checks; an unprovable index keeps its check. An index into a `Buffer` or
  a text goes without when it is proved to be below the length. A `requires` helps
  there: it is checked once per call, and no longer in the loop.
- **Overflow-check elimination**: if an arithmetic operation's result interval is
  exact and bounded, plain C arithmetic is emitted instead of the checked
  helper. `tests/pass/checked_arith.snru` compiles to zero overflow or bounds
  helpers.
- **Loop invariants** (`while c invariant { P }`) let the analysis prove
  properties about loops, and therefore about contracts on loop results.

The measured cost of keeping the remaining checks: see the table below - on the
benchmark suite the checked build is at C parity except for the call-heavy
`fib` benchmark (1.4x), whose assembly has exactly one extra branch-on-overflow
per call (the C version omits that check and would have undefined behaviour if
it ever overflowed).

`--no-check` removes checks (and adds `-fwrapv` so signed overflow wraps
instead of being undefined); it is for benchmarks and trusted input only.

What is left of the checks in the five workloads of `benchmarks/audit`: a sum over a
loop (`total += b[i] as i64`) is bounded by the rounds so far, which is proved, so it
needs no overflow check and the C compiler can vectorize it. `fib` takes about 1.4
times as long as C, and as long as C that checks its additions: without checks a C
compiler adds in another order and saves half of the calls, but then an overflow
would not be found where it happens.

### Semantic optimizations a C compiler cannot do

Saanru knows its own semantics - no global mutable state, no pointer aliasing,
functions that do not print are deterministic - so the native build can do
things a C compiler cannot:

**Purity-driven memoization (`--memoize`)**. A function is memoized when it is
pure (never prints, reads files or env, calls an impure function), self-recursive,
takes 1-4 integer/bool parameters, returns an integer/bool, and has no
contracts. Purity is provable because Saanru has no global mutable state. Each
memoized function gets a 4096-entry direct-mapped cache keyed by all parameters
(exact key comparison, so collisions recompute, never return a wrong value).

```saanru
fn fib(n: i64) -> i64 {
    if n < 2 {
        return n;
    }
    return fib(n - 1) + fib(n - 2);
}

fn main() {
    println(fib(35));
}
```

With `--memoize`, `fib(35)` drops from 15.3 ms to 1.8 ms (best of 3 runs) - about
10x faster than the C version of the same algorithm.

**Auto-parallelization (`--parallel`)**. A `while` loop is split across pthreads when
the analysis proves it independent:

- the condition is `i < bound` with `i` an integer local,
- `i` is written exactly once in the body, as `i = i + 1`,
- every other written variable is declared inside the loop body, or is an
  integer reduction `acc = acc <op> e` with `+ * & |`, where every read of
  `acc` is inside such a statement,
- writes `a[i] = v` (and `a[i] = a[i] + ...`) are allowed when `a` is a
  `&mut` array or `Buffer`, `i` is the induction variable, and no other access
  to `a` exists,
- there are no effects (`print`, I/O, `exec`, `spawn`, calls through function
  values), no `break`/`continue`/`return`, no shadowing of outer names, and no
  owning values captured.

Anything the analysis cannot prove runs serially. The thread count is
`SAANRU_THREADS` or the online CPU count (max 64). Loops with fewer than 64
iterations run serially.

Measured scaling on a 4096x4096 mandelbrot (512x512 is the benchmark), best of 5:

| threads | time | speedup |
|---|---|---|
| 1 | 272.3 ms | 1.00x |
| 2 | 144.8 ms | 1.87x |
| 4 | 108.7 ms | 2.50x |
| 8 | 64.8 ms | 4.19x |
| 16 | 37.9 ms | 7.17x |

against 272.5 ms for the C `-O2` version. The test machine (Apple M5 Max) has 6
performance and 12 efficiency cores, which is why 16 threads give 7.2x rather
than 16x.

**Contract proving** does not make programs faster by itself, but proved
clauses are exactly the checks that can be removed.

### `saanru run`

`saanru run` compiles a program once and then starts the cached binary. Median
wall time on the machine of the table below:

| Program | interpreter | first run | later runs |
|---|---|---|---|
| `examples/hello.snru` | 2.3 ms | 87 ms | 3.4 ms |
| `examples/json.snru` | 6.9 ms | 172 ms | 9.2 ms |
| `benchmarks/fib.snru` | 2050 ms | 111 ms | 25 ms |
| `benchmarks/loop_sum.snru` | 1002 ms | 152 ms | 65 ms |
| `benchmarks/mandelbrot.snru` | 794 ms | 95 ms | 8.2 ms |
| `benchmarks/sieve.snru` | 945 ms | 99 ms | 10.4 ms |

### Interpreter speed

The tree-walking interpreter (`saanru run --interp`) is the reference semantics, used
for testing and fast iteration. It is roughly 19-153x slower than C: `fib(35)`
takes about 2.4 s, `loop_sum` about 1.3 s. It has had modest optimization work
(flat slot-stack environments with borrowed names, no per-call allocation for
environments, FNV hashing for name maps, inline short-name comparison in
`Env`, one function-map lookup per call, direct user-function dispatch without
builtin-name matching, a numeric fast path for binary operators, a fast path
for variable assignment, scalar fast arms for variable reads, an inline manual
`Clone` for `Value`, `coerce` only for float/str parameters and returns, and
32-byte `Value` values with boxed struct/enum payloads); the native backend is
the fast path. It is still 1.0-2.2x slower than CPython 3 on the benchmark
programs.

## 3. Benchmarks

The ones below are small and test one thing each. [REAL_TASKS.md](REAL_TASKS.md) has whole
programs: a JSON API with SQLite, a gzip decompressor, and statistics over 50 million lines.

### Methodology

`benchmarks/bench.py` runs each benchmark in equal-algorithm implementations in
Saanru (interpreter, checked native, fast native, optimized native), Python 3 and
C:

- every implementation must print **the same result** - a benchmark that
  disagrees is reported as a mismatch and never counted;
- one warm-up round, then `--runs N` timed rounds (default 7) in changing order,
  reported as the **median**; every single output is checked;
- programs are built afresh each time;
- process startup is included in every time (fair across implementations);
- results are written to `benchmarks/results.json` with a timestamp and platform
  string.

### The benchmarks

| Benchmark | Workload | What it stresses |
|---|---|---|
| `fib` | recursive `fib(35)` | function calls |
| `loop_sum` | 20,000,000 iterations of an LCG `x = (x * 31 + 7) % 1000003` | loop and branch overhead, integer arithmetic |
| `mandelbrot` | 512x512 grid, 50 iterations | floating point |
| `sieve` | sieve of Eratosthenes to 4,000,000 | array access and writes |

### Results

`python3 benchmarks/bench.py --runs 9` on Darwin arm64, Apple M5 Max. `checked`
is the default native build, `unchecked` adds `--no-check`. `rewritten` is checked
with `--memoize --parallel`: it no longer runs the same algorithm as C, so its
ratio says nothing about code quality.

```
median time, and how many times that of C
benchmark            interpreter             checked           unchecked           rewritten              python                   c
fib             2155.5 ms 134.0x      22.9 ms   1.4x      15.1 ms   0.9x       2.2 ms   0.1x    1083.9 ms  67.4x      16.1 ms   1.0x
loop_sum        1039.2 ms  16.2x      63.9 ms   1.0x      63.8 ms   1.0x      63.8 ms   1.0x    1032.3 ms  16.1x      64.1 ms   1.0x
mandelbrot       810.8 ms 113.1x       7.3 ms   1.0x       6.9 ms   1.0x       2.9 ms   0.4x     871.2 ms 121.5x       7.2 ms   1.0x
sieve            993.4 ms 103.6x       8.8 ms   0.9x       9.2 ms   1.0x       8.3 ms   0.9x     750.5 ms  78.3x       9.6 ms   1.0x

compile latency (krait check benchmarks/sieve.kr): 2.2 ms
```

In `fib` the run-time checks (overflow and stack depth in every call) are the whole
difference to C; without them it is as fast.

### How to run and add benchmarks

```sh
cargo build --release
python3 benchmarks/bench.py                 # all benchmarks, 7 rounds
python3 benchmarks/bench.py --runs 5 --json /tmp/results.json
python3 benchmarks/bench.py fib sieve
```

To add a benchmark, create `benchmarks/<name>.snru`, `<name>.py` and `<name>.c`
that implement the same algorithm and print the same value, add `<name>` to
`BENCHES` in `benchmarks/bench.py`, and run it.
Keep the workload long enough that process startup is negligible, and
make sure the result cannot be constant-folded by the C compiler (the original
`loop_sum` was, until an LCG dependency chain was used).

### Tasks, other languages and the web

What a task costs, in nanoseconds:

| Operation | Time |
|---|---|
| start a task that does not wait, and await it | 128 |
| start a task that waits once, and await it | 185 |
| switch to another task and back | 36 |
| send a number to another task through a channel with 64 places | 5 |

`krait run benchmarks/tasks.kr` on an Apple M5 Pro with macOS 27.3, December 2026: the best of five
rounds of 5,000,000, and of three runs. The runs were up to 1.7 times apart.

[INTEROP.md](INTEROP.md#what-a-call-costs) has the cost of a call to Python, JavaScript and
[Rust](INTEROP.md#what-a-call-to-rust-costs), and
[WEB.md](WEB.md) the requests that a server answers in a second.

## 4. Where the speed claims stop

- The C backend inherits the C compiler's quality; it is not a novel code
  generator.
- Optimized results rely on `--memoize --parallel`; plain Saanru is at C parity
  (checked) or better only on `fib` with memoization.
- Rattle's own README claims a verified O3 backend "competitive with LLVM O3".
That has not been measured against Saanru here, because Rattle requires
x86-64 Linux and a multi-hour bootstrap to build.
- The interpreter is not fast; it is the semantics oracle.
