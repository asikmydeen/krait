# Saanru semantics and soundness notes

A precise description of what Saanru programs mean and what the static
analyses guarantee. It is written to make the claims checkable by a reader,
not to be a mechanized proof: the compiler is not verified.

## 1. Values

Saanru values are: integers (`i8`..`u32` and `i64`, held as `int64_t` in the C
backend, and `u64`, held as `uint64_t`), floats (`f32` as `float`, `f64` as `double`; every
`f32` operation rounds to single precision), `bool`, `str` (an immutable
`(pointer, length)` view), `String` (owned heap string), `CStr` (owned,
NUL-terminated), `Ptr` (opaque C pointer), an `extern type` (a C pointer that Saanru
frees), an `extern rust type` (a value that Rust owns, with a count of who holds it),
`Py` and `Js` (a counted reference to an object of Python or JavaScript),
`Buffer<T>` (heap array handle),
fixed-size arrays `[T; N]`, tuples, structs, enums, closures, references
(`&T`, `&mut T`, `dyn Trait` values), and the unit value `()`.

Heap values (`String`, `CStr`, `Buffer`, closure environments, and aggregates
containing them) are reference-counted. Every variable owns one reference;
transferring a value from a place clones it; scope exit, assignment and
`return` drop each owned variable exactly once; fresh temporaries at
borrowing positions and in loop heads are dropped at the end of their
statement or iteration.

## 2. Evaluation

Evaluation is strict, left to right, and short-circuiting for `&&` and `||`. The fields of a struct
literal are evaluated as they are written, not as they are declared.
An operation has checks of its own, such as that a sum fits, after all of its parts, so the first part that
fails gives the error. In `x[a].f[b]`, where `x` is a variable, `a` and `b` are the parts, and the lookups of
`a` and then of `b` come after both. Where a call or another expression gives the value, `e[a][b]` is an
operation on `e[a]`.
`assert(c, m)` evaluates `m` only when `c` is false, for the error that follows.
Statements execute in order inside blocks with lexical scope. `return`
transfers control to the caller with the returned value (or unit). `if` and
`while` conditions must be `bool`. `for i in a..b` and `for x in arr` are
desugared into blocks and `while` loops with the counter advanced before the
body. `let (a, b) = e;` is desugared into a hidden binding plus one `let` per
element, and `let P { x, .. } = e;` in the same way into one per name. `if`, `match` and blocks can be values: the branch that runs ends by
giving the result, or by leaving the expression through `return`, `break` or
`continue`, in which case nothing after it in the statement is evaluated.
`match` evaluates the scrutinee once and tries arms in order; the
first matching arm's block runs. A guard is evaluated each time its pattern
matches, and where it is false the next arm is tried.

Function calls evaluate the arguments, bind the parameters, check each
`requires` clause (in checked builds), run the body, check each `ensures`
clause with `result` bound to the return value (in checked builds), and return.

An operation on a `Py` or `Js` evaluates the object, then the arguments from left to
right, converts them, and does what the other language does. Its effects and its result
are not described here, and nothing is assumed about them: the result is converted with
checks where a type of Saanru is expected. In a chain with `?` the operations after one that throws
are not evaluated, nor are their arguments.

`async { B }` starts a task that evaluates `B`. The evaluation of `B` and of what follows
the expression are interleaved: `B` runs first, until a wait or its end, and control goes from one task of a
thread to another only at a wait. Which of several tasks that can go on is next is not
specified by the language; both backends take the one that has been ready the longest. `t.await` evaluates to the value of
`B` once it has ended.

## 3. Traps

These are the only ways a checked program can fail at run time (exit status 2):

- out-of-bounds array, buffer or string-slice indexing, unless the range
  analysis proved the index in bounds;
- integer overflow (addition, subtraction, multiplication, negation, division
  of `i64::MIN` by `-1`);
- division or remainder by zero;
- a failed `requires`/`ensures` contract or `assert`;
- stack exhaustion (call depth limit in the interpreter; the OS limit
  natively);
- an exception of Python or JavaScript that no `?` or `Result` type takes, or a value from
  there that does not fit its type;
- a panic in Rust, or the use of a value of Rust that was given away or that something else
  still refers to;
- a wait while every other task waits as well (deadlock);
- an unsupported operation (e.g. a pointer builtin in the interpreter).

`std::task::attempt` catches all of these but stack exhaustion, which ends the program, as does a lack
of memory. An error on a thread that was started with `spawn` ends the program too, unless an `attempt` on that
thread catches it. The error leaves the functions that run inside of the `attempt`, the innermost first. First the
tasks and threads that use variables of these functions come to their end: a task stops where it waits
next, and a thread is joined. Then each function gives back what its variables and temporaries own, the
last one first, as at a `return`: memory, connections, handles of C and values of other languages.
A `std::task::finally` on the way runs its cleanup, and an error in that is forgotten.
Code of another language on the way sees an exception or a panic, so its own cleanup runs, and the
error goes on after the operation, whatever that code made of the exception.

What nobody can reach any more is not given back. A task that waits for something that never comes keeps
what it has until the program ends, also when an `attempt` started it.

A run-time error in a task propagates to the program unless something attempts it, whether or not
the task is awaited. In a deadlock the `attempt` that began last has the error, and the other tasks go
on. Inside of an `attempt`, what `--parallel` would spread over threads runs on one, because nobody
could catch an error on another. A loop uses them all the same if every check in it is proved and it
calls no function of the program.

In fast mode (`saanru build --no-check`) contract and overflow checks and the
bounds checks of arrays are removed, and signed overflow wraps (`-fwrapv`).
Division by zero and the bounds of `Vec` and `Buffer` stay checked. An index
outside an array is undefined behaviour in fast mode.

## 4. Thin air: what the static checks reject

The checker rejects: unknown names, type mismatches, non-exhaustive matches,
duplicate declarations, arity errors, integer literals that do not fit their
type, use of moved values, borrow conflicts (using or re-borrowing a variable
while it is borrowed), assigning to immutable variables, mutable borrows of
temporaries, and contract `ensures` clauses that are provably false.

Ownership: values of non-`Copy` type move when used as a value; reading
through a place (`a[i]`, `p.x`) borrows instead of moving. Comparisons borrow
their operands.

References: `&T` and `&mut T` can appear in parameters, call arguments, local
`let` bindings and struct fields. A borrow held by a local reference lasts
until that variable's last use in its block (NLL-style), or until the end of its
scope; a borrow stored in a struct field lasts to the end of the enclosing
scope, as does a borrow captured by a closure. Within one call, a mutable
borrow may not overlap another use of the same variable. `impl` methods also
accept `self`, `&self` and `&mut self`.

## 5. Range analysis (`src/range.rs`)

An interval abstract interpretation over `i64`:

- abstract states map variables to intervals with `-inf`/`+inf` bounds, a set of
  non-zero facts, direct relational facts `a <= b`, and known types;
- expressions evaluate to intervals with checked arithmetic: an operation whose
  endpoints would overflow becomes "any value" (top), so nothing false is
  derived from overflow;
- branch conditions refine the state (`x < 0` makes `x <= -1` on the taken
  path, and so on); strict comparisons between variables are kept as strict
  relations (`a < b` means `a - b + 1 <= 0`), and `x != 0` tightens an interval
  that touches zero; a branch that always returns does not widen the join;
- general linear inequalities from conditions (e.g.
`x + y <= 3`) are kept as
  `Lin <= 0` facts and given to the linear prover and the SMT script.
An
  assignment to a variable drops all facts that mention it;
- a loop widens every variable its body writes to "any value", re-applies the
  lower bound of an ascending induction counter, assumes the loop invariants,
  and refines by the condition;
- loop invariants `invariant { P }` are proved by induction: `P` must be true
  on entry, and true again in the state after the body (which assumed `P`);
  both failures are compile errors. After the loop `P` and `!condition` are
  assumed;
- a variable's interval survives a narrowing of its value set; a widening
  drops facts about it.

Each proved clause reports the rule that discharged it: `constant` (the clause
is literally `true`), `interval` (intervals, path refinement and invariants
suffice) or `linear` (the Fourier-Motzkin prover was needed).

What the analysis is used for:

- **Contract proving**: an `ensures` clause is reported as `proved` when
  constant evaluation or the range analysis shows it true on every return path.
  When the interval analysis and the linear prover cannot decide, an optional
  external SMT solver (if `SAANRU_SMT` is set or `z3`/`cvc5` is on `PATH`) is
  asked whether the assumptions together with the negation of the clause are
  unsatisfiable; an `unsat` answer proves it with rule `smt`. Everything else
  is `runtime-checked`.
- **Modular preconditions**: at each call to a function with `requires`, the
  callee's precondition is evaluated in the caller's abstract state with the
  parameters bound to the arguments' intervals. Reported as a `caller -> callee`
  obligation; a precondition that is provably false is a compile error.
- **Check elimination**: an index into an array, a `Buffer` or a text, or integer
  arithmetic, is emitted without its check when `src/proof.rs` accepts a proof that it
  cannot fail. SMT answers do not count here.

When intervals cannot decide a comparison, a small linear-arithmetic prover is
consulted. It encodes the state's interval bounds and `a <= b` facts as linear
inequalities, negates the goal, and checks infeasibility over the rationals by
Fourier-Motzkin elimination (with coefficient and size limits; overflow or
size overruns fall back to "unknown"). Since a system unsatisfiable over the
rationals is unsatisfiable over the integers, every proof it reports is sound.
Whatever either finds is checked again by `src/proof.rs`, which also decides which
run-time checks are left out (TRUST.md, "How a proof is checked").

The analysis is deliberately incomplete: when it cannot prove a fact it widens
to "any value" and reports nothing, so a missing proof costs speed, not
safety. Invariants are the mechanism for loops: without them a loop's written
variables are unknown after the loop.

## 6. Backends

Two implementations, required to agree:

- the **interpreter** (`saanru run --interp`) is the reference semantics;
- the **C backend** (`saanru build`, `saanru run`) emits C11: structs for aggregates, tagged
  unions for enums and `dyn Trait`, pthreads for `spawn`, reference counting
  for heap values, and `_POSIX_C_SOURCE`-guarded POSIX calls.

They agree on programs that the interpreter can run. It has no Python, no JavaScript, no Rust and no C but a few
functions of libm, and stops there. It has no sockets either. Tasks take the same turns in both, and timers
end in the order of their times; what a program prints can only differ where it depends on how long
something takes.

`tests/run.sh` builds every test program with both backends and requires
byte-identical output; `tests/fuzz.py` does the same for randomly generated
programs; `tests/linux_check.sh` does the same for the generated C compiled
with gcc on Linux/aarch64. `tests/prove_fuzz.py` cross-checks the range
analysis: for randomly generated functions with contracts, every clause
reported as `proved` must also hold at run time on random inputs.

## 7. Trusted base

The compiler itself, the C compiler, libc and the OS are trusted, as are the
C declarations in `extern fn` bindings, and CPython, Node.js, and rustc with the crates in programs that use them. See `docs/TRUST.md` for the full list
and the known holes. In contrast, Rattle proves its compiler backend against a
formal x86/Linux model in a proof assistant; Saanru's assurance comes from
static checks plus differential testing, not from a machine-checked proof.
