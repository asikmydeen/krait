# CPU worker pool

Include `runtime/cpu/pool.c` once in the runtime translation unit. Compile and
link with C11 and `-pthread`. Each separately linked copy owns its own pool.

```c
int kr_parallel(uint32_t count, uint32_t workers, uint32_t grain, int adaptive,
                void (*run)(void *, uint32_t, uint32_t), void *ctx);
void kr_shutdown(void);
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

Call kr_shutdown only after all callers finish, from one thread outside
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
