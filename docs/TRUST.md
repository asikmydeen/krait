# Trusted base

What Saanru's guarantees actually rest on, and what they do not cover.
Written to be read before trusting a Saanru program with something important.

## The short version

Saanru is not a verified compiler. Its assurance comes from a checker that
rejects classes of bugs, a reference interpreter, differential testing between
two backends, and a sound-but-incomplete range analysis. That is much weaker
than a machine-checked proof, and it is the honest description.

## What is trusted

| Component | Why it is trusted | Mitigation |
|---|---|---|
| The Saanru compiler (front end, checker, C backend) | It is not verified | It is small, has no dependencies, and every backend output is diffed against the interpreter by `tests/run.sh` |
| The C compiler and libc | All native binaries are C | Standard toolchains; `-fwrapv` in fast mode so signed overflow stays defined |
| The interpreter (`saanru run --interp`) | It defines the language's meaning | It is the reference for the C backend; the two must agree byte for byte |
| The proof checker (`src/proof.rs`, `src/logic.rs`) | It decides which checks are removed and what is called proved | About 3,000 lines: see "How a proof is checked" |
| z3 or cvc5, if installed, and the facts that `src/range.rs` gives it | A contract that only the solver proves is marked `smt`, and has no evidence. An invariant that only it proves is accepted | No other proof rests on one of these, and no check is left out because of them; not needed |
| `saanru audit` (`src/audit.rs`) | `--no-traps` and `--allow-effects` rest on it | It reads the generated C and reports what it does not know; `tests/audit_check.py` checks that every run-time error the tests hit was listed |
| Contract checks at run time | They are the default assurance for `ensures` not proved statically | `saanru contracts` reports which clauses are proved and which run |

## What the language guarantees today

- **Memory safety by construction**: no raw pointer arithmetic in Saanru code,
  array indexing bounds-checked (unless the range analysis proved the index),
  ownership with moves, and lexical borrow checking.
- **No silent undefined behaviour in checked builds**: integer overflow,
  division by zero and out-of-bounds indexing are runtime errors.
- **Contracts**: `requires` is checked at entry and `ensures` at exit unless
  their checks are disabled or a clause is proved statically.

## Known holes and limits

- **Fast mode (`saanru build --no-check`)** removes contract and overflow checks
  and the bounds checks of arrays (`Vec` and `Buffer` keep theirs), and makes
  overflow wrap. Programs built that way can corrupt memory; they are for
  benchmarks and trusted input only.
- **The borrow checker is shallow and NLL-style**: references can be stored in
  struct fields, but they cannot be returned or given explicit lifetimes. A
  borrow held by a local reference ends at that variable's last use (or scope
  end); a struct literal containing `&x` borrows `x` for the enclosing scope.
- **Trait objects (`dyn Trait`) are a closed-world tagged union** in the C
  backend: only types implementing the trait in the same program can be stored
  in one. They cannot be compared. `&dyn Trait` parameters and locals coerce a
  concrete value into a temporary union; for `&mut dyn` the union is copied
  back after the call.
- **C FFI is unchecked**: an `extern fn` declaration is trusted to match the
  real C signature, except for functions of the C library, which are called through
  their header. C code can do anything.
- **The C ABI edge** trusts the declared widths. Saanru computes with 64-bit
  integers; a `Buffer` or `Vec` stores `i8`..`u32` at their own width, and
  variables, struct fields and arrays use 64 bits.
- **Heap memory is reference-counted**: named values and expression temporaries
  are dropped deterministically at scope exit, on assignment and on return,
  including temporaries on the right-hand side of `&&`/`||`.
- **`--parallel` proves loop independence, not thread safety of extern calls**:
  a parallelized loop never contains an extern call or a call through a
  function value (both count as effects), but the proof is by construction of
  the analysis rules.
- **Code of other languages is unchecked**: `extern python fn` and `extern js fn` are trusted to do what
  their types say no more than the call checks, which is every value that comes back. Their
  `ensures` is checked when the program runs. Python code can write to any memory, with `ctypes`
  for example. `saanru audit` lists the effects `python` and `javascript`, not what happens behind them.
- **Rust is as safe as rustc makes it**, plus the code between it and Saanru: `runtime/glue.rs` is `unsafe`,
  and reads and writes values of Saanru with the layout that `codegen_c.rs` gives them. What a result
  refers to has the lifetime `'static` for rustc, and the runtime keeps it: a value cannot be changed or given
  away while something refers to it, which is checked when the program runs. Crates can have `unsafe` code of
  their own. `saanru audit` lists the functions that are used, with the effect `extern`.
- **Tasks switch stacks** with a few lines of assembly for each kind of processor, in `runtime/task.c`. No
  task runs between two waits of another, and a value that a task borrows cannot end before it,
  which rests on the borrow checker.
- **Errors that `std::task::attempt` catches** go up the stack with the unwinder of the C compiler, which
  calls the cleanup of each variable that owns something. That a value is in such a variable whenever
  an error can come up rests on `codegen_c.rs`. `tests/fault_test.py` lets the checks, calls and
  waits of the test programs fail one at a time, and looks for what is left or given back twice.
- **Handles of C** (`extern type`) are freed once by the function that the program names. That this is
  the right one, and that C keeps no copy of the pointer, is up to the declaration.
- **Threads**: `spawn(f: fn()) -> Thread`, `join(t)` and `t.await` are pthreads in the C backend, and
  the interpreter runs the closure immediately. Threads do not share storage that anyone
  writes (see "Concurrency" in SPEC.md); this rests on the borrow checker, on
  `src/share.rs` and on the separation of storage in `spawn`, which are tested with
  ThreadSanitizer on random programs (`tests/race_fuzz.py`), not proved. Values between threads go through
  `runtime/port.c`, which runs with 8 threads under the same tool (`tests/native/port_many.snru`).

## How a proof is checked

Finding a proof and checking it are separate. `src/range.rs` and `src/evidence.rs`
search: ranges, facts between variables, elimination of variables. Nothing they say
is believed. `src/proof.rs` walks the program itself and works out what has to hold
where (*obligations*) and what is known there (*facts*). A proof is a list of facts
with factors. The checker adds them up and compares:

    to show   i <= 3            from  i < n   and   n <= 4
    1 * (i - 3)   =   1 * (i - n + 1)   +   1 * (n - 4)   +   0

Each fact is a sum that is at most 0. If `scale * claim` equals the facts, times
factors that are not negative, plus a constant below `scale`, then the claim is below
1; it is an integer, so it is at most 0. What holds where paths meet, or on every
round of a loop, is offered from outside too and has to be proved on each way in.
Without an accepted proof the check stays in the program, and an invariant is an
error. If a solver believes the invariant it is accepted, but the checker starts over
without it, so that nothing it proves rests on it.

In an arm of a `match` the checker knows what the pattern says about the numbers in the value, and
that the arms before did not take it. That one of those has a guard says only that the guard was
false or the pattern did not fit. Which variant an arm asked for it does not use behind that arm.

Claims about data use the definitions of functions. A call `size(&t)` in a program
or clause stands for one number, the same for the same tree. When it is known that
`t` is `Node(l, v, r)`, the definition gives `size(t) = size(l) + 1 + size(r)`, which
is then a fact like others. For this the function must have a value for every
argument and depend on nothing else: `src/logic.rs` accepts functions without
effects, loops or assignments whose recursion takes a value apart. Numbers have no
limits in these values. A run of the function gives the same number or stops, so
what is proved is that a clause is true *if its evaluation ends*. For a clause that
is evaluated, the checker may also use that the calls in it came back, and with
that what those functions ensure; not for an invariant, which nothing evaluates.
The steps from a definition to a fact are part of the checker and trusted; the
evidence file shows their results as facts "from the definition".

`saanru proofs f.snru` lists every obligation this checker knows, with a stable ID and
the facts its proof uses. `-o evidence.json` writes them to a file, which can be
checked in two ways:

- `saanru proofs f.snru --verify evidence.json` derives the obligations from the program
  again and takes the proofs from the file alone. It fails if one does not hold, or
  if program and file do not match.
- `python3 tools/check_evidence.py evidence.json` adds up every proof without using
  the compiler, and looks whether the invariants it uses are proved. It cannot tell
  whether the claims are the right ones for the program.

For ordinary signed 64-bit addition, a separate Z3 model checks that bounds on
both input intervals suffice for a defined C result equal to the Saanru result.
A fixture checks the operand conversions, operation and retained overflow check
in the C the compiler emits. Other operations and the surrounding program still
rely on the backend. [Scalar addition model and scope](FORMAL.md#scalar-signed-addition-in-emitted-c)

What this does not cover:

- The checker's reading of the program is trusted, and so are the parser, the type
  checker, the rules of borrowing it relies on, code generation and the C compiler.
- Contracts of callees are taken as true, since each is proved or checked when the
  callee returns. Those of `extern` functions are not taken as true.
- Which function a call means is for the type checker to say. A call of a variable is another kind of
  expression when the proof checker reads it (`Rewrite::Indirect` in `src/check.rs`), and it knows nothing of
  what such a call returns. Up to 0.3.2 it went by the name alone, and believed the contract of a
  function that had the name of the variable. `tests/runtime_fail/call_shadowed.snru` shows what that did.
- Operations the checker cannot express, such as an index into a `Vec`, are always
  checked at run time and are not in the list. `saanru audit` lists all that may stop.

How it is tested: unit tests try random proofs and compare each accepted one with all
values of its variables. `tests/proof_fuzz.py` runs random programs with every check
in place, half of them with wrong facts on offer and some with a solver that says yes to
everything, and changes numbers in evidence files. `tests/data_fuzz.py` does the same for
claims about trees: random functions, and random code that builds, changes and copies
trees. The programs in `tests/proofs_must_trap.snru` have to stop. To see that these
notice mistakes, the checker was broken on purpose in many places.

## Compared with Rattle

[Rattle](https://github.com/anthropics/rattle) proves programs. Contracts are
stated and proved in AnTT, a proof assistant with two independent checkers and a
translation of most of Mathlib (all but 88 of its 230,940 theorems), and a proven
backend carries the proofs down to an x86-64 Linux model. **Saanru has none of
this**: no proof assistant, no mathematical library, no formal semantics and no
verified code generation. In their place:

| | Rattle | Saanru |
|---|---|---|
| What a contract can say | mathematics | expressions of the language |
| How it is proved | proofs, checked by a small kernel | ranges and linear facts, found by a search and checked by a small separate checker; optionally z3, which is trusted |
| What is not proved | does not build, except with `--unproved` | checked at run time, or an error with `--require-proved` |
| What the checker itself rests on | a formal logic, and a second kernel | a description in prose of how programs are read; random programs, whose results are compared with what was "proved" |
| The compiler | backend proved, frontend trusted | trusted, with clang or gcc; tested against an interpreter |
| Targets | x86-64 Linux | what the C compiler supports; tested on macOS and Linux |

Rattle's own documentation calls it a research preview that is not for production,
trusts its frontend and the contracts of foreign functions, and does not rule out
running out of stack or memory. Its assurance is still of a different kind than
Saanru's, where "proved" means "follows from ranges and linear facts, if the
checker reads the program correctly and the compiler has no bug". Saanru's bet is short feedback, checks that stay in the
program, and use from C and Python.
