# Trusted base

What Krait's guarantees actually rest on, and what they do not cover.
Written to be read before trusting a Krait program with something important.

## The short version

Krait is not a verified compiler. Its assurance comes from a checker that
rejects classes of bugs, a reference interpreter, differential testing between
two backends, and a sound-but-incomplete range analysis. That is much weaker
than a machine-checked proof, and it is the honest description.

## What is trusted

| Component | Why it is trusted | Mitigation |
|---|---|---|
| The Krait compiler (front end, checker, C backend) | It is not verified | It is small, has no dependencies, and every backend output is diffed against the interpreter by `tests/run.sh` |
| The C compiler and libc | All native binaries are C | Standard toolchains; `-fwrapv` in fast mode so signed overflow stays defined |
| The interpreter (`krait run --interp`) | It defines the language's meaning | It is the reference for the C backend; the two must agree byte for byte |
| The range analysis (`src/range.rs`) | It decides which checks are removed | Designed to be sound: when unsure it widens to "any value" and proves nothing. A missed proof costs speed, not safety |
| `krait audit` (`src/audit.rs`) | `--no-traps` and `--allow-effects` rest on it | It reads the generated C and reports what it does not know; `tests/audit_check.py` checks that every run-time error the tests hit was listed |
| Contract checks at run time | They are the default assurance for `ensures` not proved statically | `krait contracts` reports which clauses are proved and which run |

## What the language guarantees today

- **Memory safety by construction**: no raw pointer arithmetic in Krait code,
  array indexing bounds-checked (unless the range analysis proved the index),
  ownership with moves, and lexical borrow checking.
- **No silent undefined behaviour in checked builds**: integer overflow,
  division by zero and out-of-bounds indexing are runtime errors.
- **Contracts**: `requires` is checked at entry and `ensures` at exit unless
  their checks are disabled or a clause is proved statically.

## Known holes and limits

- **Fast mode (`--no-check`)** removes bounds, overflow and contract checks
  and makes overflow wrap. Programs built that way can corrupt memory; they
  are for benchmarks and trusted input only.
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
  real C signature, and C code can do anything.
- **The C ABI edge** trusts the declared widths. Krait computes with 64-bit
  integers; a `Buffer` or `Vec` stores `i8`..`u32` at their own width, and
  variables, struct fields and arrays use 64 bits.
- **`u64` stops at `i64::MAX`** in both backends: a larger value traps, and one
  returned by an `extern fn` is a run-time error. A larger value in a `u64`
  field of an `extern struct` is read as negative.
- **`f32` is computed in double precision** and rounded only at the C ABI.
- **Heap memory is reference-counted**: named values and expression temporaries
  are dropped deterministically at scope exit, on assignment and on return,
  including temporaries on the right-hand side of `&&`/`||`.
- **`--parallel` proves loop independence, not thread safety of extern calls**:
  a parallelized loop never contains an extern call or a call through a
  function value (both count as effects), but the proof is by construction of
  the analysis rules.
- **Concurrency is minimal**: `spawn(f: fn()) -> Thread` and `join(t)` exist
  (pthreads in the C backend; the interpreter runs the closure immediately), but
  there are no channels or async. Threads do not share storage that anyone
  writes (see "Concurrency" in SPEC.md); this rests on the borrow checker, on
  `src/share.rs` and on the separation of storage in `spawn`, which are tested with
  ThreadSanitizer on random programs (`tests/race_fuzz.py`), not proved.

## Compared with Rattle

[Rattle](https://github.com/anthropics/rattle) proves programs. Contracts are
stated and proved in AnTT, a proof assistant with two independent checkers and a
translation of most of Mathlib (all but 88 of its 230,940 theorems), and a proven
backend carries the proofs down to an x86-64 Linux model. **Krait has none of
this**: no proof assistant, no mathematical library, no formal semantics and no
verified code generation. In their place:

| | Rattle | Krait |
|---|---|---|
| What a contract can say | mathematics | expressions of the language |
| How it is proved | proofs, checked by a small kernel | ranges and linear facts; optionally z3, which is trusted |
| What is not proved | does not build, except with `--unproved` | checked at run time, or an error with `--require-proved` |
| Who checks the prover | the kernel, and a second one | random programs, whose results are compared with what was "proved" |
| The compiler | backend proved, frontend trusted | trusted, with clang or gcc; tested against an interpreter |
| Targets | x86-64 Linux | what the C compiler supports; tested on macOS and Linux |

Rattle's own documentation calls it a research preview that is not for production,
trusts its frontend and the contracts of foreign functions, and does not rule out
running out of stack or memory. Its assurance is still of a different kind than
Krait's, where "proved" means "follows from ranges and linear facts, if the
compiler has no bug". Krait's bet is short feedback, checks that stay in the
program, and use from C and Python.
