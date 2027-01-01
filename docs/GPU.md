# Recursion on the GPU

`saanru build f.snru --gpu fib,trees` runs the named functions on the Apple GPU when the
rest of the program calls them. They stay ordinary Saanru functions: no annotations, no other
result, and the same errors.

```saanru
enum Tree { Leaf(u64), Branch(Tree, Tree) }

fn build(d: u32, x: u64) -> Tree {
    if d == 0 { return Tree::Leaf(x); }
    return Tree::Branch(build(d - 1, 2 * x), build(d - 1, 2 * x + 1));
}
fn sum(t: &Tree) -> u64 {
    match t {
        Tree::Leaf(x) => x,
        Tree::Branch(a, b) => sum(&a) + sum(&b),
    }
}
fn trees(d: u32) -> u64 { let t = build(d, 1); return sum(&t); }

fn main() { println(trees(20)); }
```

This is separate from [`saanru compute`](COMPUTE.md), which maps a function over an array.

## What can run there

A function named with `--gpu`, and all that it calls, may use integers of every size, `f32`, `bool`,
structs, tuples, arrays, enums, enums that contain themselves, `match`, loops, contracts, and
functions that take `&mut`. Functions may call themselves and each other in any way.

Not possible, and an error when building:

- `f64`, text, mutable collections, escaping closures, `dyn`, and effects such as printing;
- `&mut` parameters of functions that call themselves;
- arithmetic between a `u64` and a signed number;
- anything but integers, `f32`, `bool`, and structs and tuples of them as parameters and result of a
  *named* function. Read-only collection parameters are an exception described below. Trees can be built and used on the GPU, but not passed to it.

### Single precision

```saanru
fn split(n: u32, x: f32) -> f32 {
    if n == 0 { return x; }
    return split(n - 1, x * 0.5) + split(n - 1, x / 2.0);
}
```

Each `f32` travels as one word, preserving its bits across calls. Metal runs scalar
comparisons, negation, addition, subtraction and multiplication with fast math disabled.
Each operation rounds separately. A loop that sums floats keeps its original order.

Metal handles division by powers of two when the result is normal or exactly zero.
Other divisions, remainder, subnormal values, non-finite values and possible underflow
cause the whole call to restart on the CPU. With `SAANRU_GPU_REPORT=1` these retries
say `needs CPU floating point`. The host state machine uses the normal compiler's
double intermediates and rounds each result to `f32`.

Use `as f32` for integer variables of up to 32 bits. Wider integer variables, casts
from floats to integers and comparing whole aggregates containing floats are unsupported.
Compare individual fields instead.

## Does it pay?

M5 Max (18 cores), milliseconds, the fastest of four calls after the first, each function in a
program of its own on the GPU; `benchmarks/gpu/recursion.snru`:

| | one thread | `--parallel` | GPU |
|---|---:|---:|---:|
| `fib(44)` | 1671 | 121 | 121 |
| `queens(15)`, a loop with calls in it | 804 | 822 | 91 |
| `trees(22)`, 8 million nodes made and added up | 127 | 83 | 10 |
| `longest(10^7)`, longest Collatz chain | 1462 | 113 | 57 |

The first call takes 10 to 30 ms longer, or 0.1 to 0.2 s where macOS has not seen the
program before: the shader is compiled then. The machine was in use, so take these as rough.

It pays with many independent calls that each do some work, and a lot of work in all. It does not with a single
chain of calls, where one GPU lane is far slower than a CPU. Three things keep that from
costing much: every call starts on the CPU, and what is done after 32,768 steps (about a third of a
millisecond) never goes to the GPU; a run that keeps too few lanes busy for 10 ms is given up;
and only one thread at a time gets the GPU, the others compute for themselves.

All functions named with `--gpu` share one shader, whose frames are as large as the largest
needs. Naming only what pays keeps the others fast: with all four functions of the
benchmark in one program, `fib(44)` takes 230 ms instead of 121.

## How it works

`src/gpu.rs` turns the functions into one state machine, in text that is both C and Metal
(`runtime/gpu/`). Each GPU lane runs it with a stack of its own in memory.

1. Data dependences show which calls do not need each other. These are *siblings*.
2. A lane does the first sibling itself and keeps the others on its stack.
3. When other lanes have nothing to do, or its stack is full, a lane turns its stack into
   records: siblings that have not begun become tasks, and functions that wait for results
   become continuations. The last result to arrive makes the continuation a task again.
4. `total = total + f(..)` in a loop, with `+`, `|` or `^`, becomes one task for each round. Signed sums carry the sum of
   sizes along, so an overflow in the serial order cannot be missed.

Work is cut into epochs. Within one, no lane reads what another wrote, and none waits for
another, because Metal promises neither order between threadgroups nor progress. Between
epochs the finished work of all lanes becomes visible to all.

The result of a GPU run is used only if all of it succeeded. When the program would trap, or
space runs out, it is dropped and the normal version runs, which reports the error. The
functions have no effects, so nobody can tell.

## Settings

| Variable | Meaning |
|---|---|
| `SAANRU_GPU` | `off`: the normal version. `host`: the same state machine on the CPU, for tests. `metal`: do not start on the CPU |
| `SAANRU_GPU_REPORT=1` | print to stderr where each call ran, or why the GPU was left |
| `SAANRU_GPU_LANES` | lanes, 16384 |
| `SAANRU_GPU_STACK` | words of stack for each lane, 1024 |
| `SAANRU_GPU_RECORDS` | tasks and continuations at a time, 524288 |
| `SAANRU_GPU_HEAP_MB` | most memory for values such as trees, 512. It is freed when the call ends, not before |
| `SAANRU_GPU_BUDGET`, `SAANRU_GPU_FIRST` | steps of a lane in one epoch, and on the CPU before the GPU is asked |

On Linux the option builds, and calls run the state machine on the CPU for the first steps and
then the normal version. There is no CUDA or Vulkan version.

## Checks

`tests/gpu/fuzz.py SAANRU [runs] [seed] [--metal]` makes random recursive programs and compares
the machine, with limits so small that everything runs out, with the normal build and the
interpreter. CI runs it on the host only. With `--metal` it uses the GPU of the Mac it runs on.

`sh tests/gpu/float.sh SAANRU` compares the normal build with all four execution modes.
Add `--metal` on a Mac to require actual GPU execution, a host-to-GPU handoff and
the expected floating-point retries.

## Borrowed inputs and local closures

[The range sum](../tests/gpu/inputs.snru) takes `&Buffer<u32>` and
`&std::vec::Vec<u32>`. The runtime copies the logical input into its
bounded heap for each top-level call. Recursive calls share that snapshot.
Vector indices use the current length, even if more space was reserved.
An invalid read retries the original function so the normal diagnostic is
preserved. Heap limits can also cause CPU fallback.

[The closure example](../tests/gpu/captures.snru) uses an immutable local
closure that captures scalar values and is called directly. This support
does not extend to passing closures across the host boundary.
