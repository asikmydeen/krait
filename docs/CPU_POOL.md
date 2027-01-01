# CPU worker pool

Include `runtime/cpu/pool.c` once in the runtime translation unit. Compile and
link with C11 and `-pthread`. Each separately linked copy owns its own pool.

```c
int saanru_cpu_parallel(uint32_t count, uint32_t workers, uint32_t grain, int adaptive,
                void (*run)(void *, uint32_t, uint32_t), void *ctx);
void saanru_cpu_shutdown(void);
```

A successful call returns zero after all callbacks finish and their writes
are visible to the caller. Every index in [0, count) belongs to exactly one
nonempty callback range. Zero count does no work. Workers must be 1 through
64, grain must be positive and run must be non-null even for zero count.
Invalid arguments return EINVAL. Other nonzero pthread errors also precede
any callback for that job. The caller owns ctx, which may be null.

## Scheduling

For positive count, the concurrency limit per call is
`L = min(workers, ceil(count / grain))`. Grain controls the split count.
It is a target size, so individual ranges may be smaller or larger.

- Static mode (adaptive zero) produces L contiguous ranges. Range i starts
  at floor(i × count / L) and ends at the next boundary. Callback order and
  thread identity are unspecified.
- Adaptive mode with L greater than one uses the same boundary formula with
  `min(8 * L, ceil(count / grain))` ranges. Each logical lane owns a contiguous partition
  of up to eight ranges. It claims work from the front and then visits peers
  in cyclic order to steal from their backs. A single atomic update of both
  bounds prevents duplicate claims even when an owner starts late. The
  intervals only shrink, so each lane visits each peer at most once. There
  are at most 512 useful claims and up to L squared partition visits per
  job. The factor eight is a tuning choice pending benchmarks. Stealing is
  confined to the current job and does not schedule recursive tasks.
- Direct nested calls execute all their ranges inline in order. This preserves
  boundaries and avoids waiting on a saturated pool. Single-lane calls also
  run inline when capacity is available and the queue is empty.

The pool grows on demand to 64 reusable pthreads. At most 64 threads execute
callbacks at once, including inline callers. A 64-entry ring rotates jobs
after each assignment. Additional submitters wait for space. Each call uses
one fixed-size stack descriptor. There is no allocation per index or range.
If thread creation fails, existing workers handle the job, or the caller
runs it inline if capacity permits.

Callbacks must return normally, synchronize shared writes and tolerate
serial execution. Avoid barriers between ranges, cancellation, and waiting
on another thread that needs the same pool. Foreign callers must release
any interpreter lock needed by callbacks while waiting.

Call saanru_cpu_shutdown only after all callers finish, from one thread outside
callbacks. It joins workers and permits subsequent reuse or repeated shutdown.
Shut down before unloading a shared library.

## Verification

Run from the repository root with Clang. The saturation test requires the
host to allow 64 workers plus 96 concurrent caller threads during stress.

```sh
set -e
cd tests/cpu_pool
for flags in -O3 -fsanitize=thread -fsanitize=address,undefined; do
    clang -std=c11 -Wall -Wextra -Werror -pedantic -pthread "$flags" test.c -o test-bin
    ./test-bin
done
clang -std=c11 -pthread -shared -fPIC ../../runtime/cpu/pool.c -o pool.so
python3 foreign.py ./pool.so
rm test-bin pool.so
```

The C suite checks exact boundaries through UINT32_MAX, validation, partial
and total worker creation failure, nested joins under saturation, concurrent
submissions, worker reuse and restart. The ctypes test checks reentry from
native worker threads across concurrent Python calls.

## Recursive fork and join

Include [fork.h](../runtime/cpu/fork.h) and [fork.c](../runtime/cpu/fork.c)
after the pool in the same C translation unit. See the [recursive Fibonacci
test](../tests/cpu_pool/fork.c) for a complete example.

- `saanru_cpu_fork_join(workers, root, ctx)` runs the root once and returns zero
  after all descendants finish. Initialization errors precede callbacks.
- Inside a task, call `saanru_cpu_fork(scope, left, a, right, b)` to run two
  non-null callbacks and wait for both. Each receives the same scope and
  its own argument. Child results are visible on return. Stack arguments
  remain valid until the join. Keep parallel writes disjoint or synchronized.
- Only use the scope inside its tasks. Never retain it or pass it to another
  thread. Tasks must return normally and tolerate serial execution. Bound
  recursion depth and choose a cutoff to amortize synchronization.

The first lane starts the root. A fork publishes a right branch and executes
the left locally. The parent reclaims a pending right branch at join or waits
for the helper already executing it, and meanwhile runs pending branches that
were forked inside it. Each scope holds at most twice as many pending branches
as workers. A full queue causes local execution. Nested calls to
`saanru_cpu_fork_join` run serially. Use `saanru_cpu_fork` on the current scope to share
workers across recursive levels. No extra pthreads are created per fork.

`saanru_cpu_settle` is for a task that is about to end the process: it returns once
everything before the task in serial order has returned.

## Recursive Saanru functions

`saanru build --parallel` lowers recursion to these tasks by itself; the
[specification](SPEC.md) says which functions qualify. One M5 Max run of
[the comparison](../benchmarks/recursion/stages.snru), median of 7, in
milliseconds:

| Program | Serial | Parallel | Speedup |
|---|---:|---:|---:|
| fib | 232 | 23 | 10.1x |
| steps | 464 | 50 | 9.3x |
| deepest | 316 | 31 | 10.2x |
| grow | 104 | 18 | 5.8x |
| sum | 43 | 9 | 4.8x |
| sorted | 332 | 81 | 4.1x |
| hanoi | 49 | 12 | 4.1x |

Allocation and the merge at the root limit the ones that build data. All tasks
share one locked queue, which is why more than about 8 threads add little to
work of some milliseconds.

## Scheduler comparison

Run from the root after a release build.

```sh
python3 -B benchmarks/compute/compare.py target/release/saanru --workers 18 --backends serial cpu adaptive fork-join
```

One [M5 Max session](../benchmarks/compute/m5-max-schedulers.json) measured
30 shuffled warm calls per configuration and compared every output against
Python. Median milliseconds at 1,048,576 elements with the default grain
of 16,384 were as follows.

| Map | Serial | Static | Adaptive | Fork-join |
|---|---:|---:|---:|---:|
| intensity | 0.0647 | 0.0812 | 0.0999 | 0.4853 |
| tone (64 stages) | 27.1366 | 3.0348 | 2.3970 | 2.8439 |

These uniform maps measure scheduling overhead and throughput. They do not
predict the best schedule for irregular recursion.
