# Agent edits, protocol v1

Use `saanru agent` to inspect symbols, compare package declarations or replace one
top-level function body. Edits default to a dry run. All commands emit JSON Lines on stdout,
including when `--json` is omitted. Read through the final record. It has
`version: 1` and `ok`. Exit status is 0 on success or 1 on rejection.
Compiler diagnostics can precede the final record and carry the usual
`file`, `line`, `col`, `phase`, `code` and `message` fields.

For a file `example.snru` containing `fn twice(x: i64) -> i64 { x }`, preview
and apply a correction using the same revision and policy flags.

```sh
saanru agent symbols example.snru
rev=$(saanru agent symbol example.snru twice | jq -ser 'last | select(.ok) | .revision')
saanru agent edit example.snru twice --revision "$rev" --body '{ x + x }' \
    --allow-effects none --dry-run
# Review the candidate and its possible overflow before applying.
saanru agent edit example.snru twice --revision "$rev" --body '{ x + x }' \
    --allow-effects none --apply
```

## Queries

- `symbols FILE` lists root function definitions in source order.
- `symbol FILE NAME` requires exactly one match. Both queries return
  `file`, `revision`, `checked` and a `symbols` array. An unknown or
  ambiguous name fails with code `symbol`.
- Each function includes its parameter names and types, return type, docs,
  requires and ensures expressions, edit eligibility, and exact braced body.
  Line and character columns start at 1. The half-open range
  `[body_start, body_end)` uses zero-based UTF-8 byte offsets.
- `analysis` reports the compiler audit's effects and possible traps for
  the function, plus contract rules and statuses (`assumed`, `proved`,
  `runtime-checked`). A parseable file with type errors still yields a
  revision with `checked: false` and diagnostics so an agent can repair it.
  Analysis is null for unchecked files and generic definitions.

## Comparing package APIs

```sh
saanru agent api ./old-package > baseline.json
saanru agent api-diff baseline.json ./new-package --deny-breaking
```

Pass a package directory to inspect its published `src/lib.snru` entry, or pass
a `.snru` file to select a library root. Each comparison input can also be a
saved `.json` from `saanru agent api`. Source inputs pass the same front end
as `check --lib`. A rejected input emits a diagnostic and exits 1. A snapshot
is a portable record of the declarations at capture time. It contains no file
paths or code to execute. Keep the baseline under version control.

The final diff record has a `breaking` flag and a sorted `changes` array.
Each change gives the symbol, `added`, `removed` or `changed`, and the
declarations before and after. Standalone additions pass the gate. A removed
symbol or changed declaration sets `breaking`. The default command reports
the changes and exits 0. With `--deny-breaking` it also exits 1 and sets
`code` to `breaking_api`. The same record contains the full diff.

When a package declares `exports` in `saanru.toml`, the snapshot includes the
listed functions, constants, types and traits. It also includes each type and
trait of the package that these lead to: a consumer can receive a value of a type that
the list leaves out, and use its fields, variants and methods. Without a list,
the snapshot covers named
declarations under the root source directory, excluding the entry-point
`main`, `test_*` functions, dependencies, standard library and generated Rust
bindings. Snapshot a dependency separately to check its API.

Signatures include resolved types, generics, bounds, async declarations, trait
method signatures and default availability. The v2 snapshot also records each
public function or method's ordered `requires`, `ensures` and `decreases`
clauses and its parameter and result refinements. The expression uses `$1`
for the first parameter, `$2` for the second, and so on. Expressions with
nested binders retain their names. A fingerprint also covers any abbreviated
subexpressions. Comments, formatting and ordinary body changes preserve the
snapshot. A changed clause sets `breaking` and the diff includes
`contracts_before` and `contracts_after`.

The gate tests declaration equality. A logically equivalent expression, or
even a weaker precondition, can trigger it. Helper implementations, constant
values, effects, binary layout, and semantic compatibility need independent
checks. Generic bodies are checked on instantiation. A v1 snapshot can still
supply a declaration diff. Its report sets `contracts_compared` to false and
the strict gate exits 1. Capture the original source with the new compiler to
upgrade a baseline before enabling the gate.

## Edits

`edit FILE NAME --revision REV (--body BLOCK | --body-file PATH) [--dry-run | --apply]`

Supply exactly one braced Saanru block. For `fn twice(x: i64) -> i64`,
pass `--body '{ x + x }'`. If a complete function declaration is submitted,
the command returns code `body` with a hint to omit the signature.
Outer whitespace is trimmed.
The parser locates the original block and verifies the replacement occupies
exactly that block in the candidate. Signatures, contracts, and neighboring
declarations stay byte-for-byte intact. Only regular, non-symlink `.snru`
roots are accepted. Extern declarations and methods are outside the query
surface. Generic functions, `test_*` functions, `LAWS.snru` and `PROOFS.snru`
are protected. Other project-specific oracles require separate review.

Both modes check the in-memory candidate with module resolution, type and
move checking, contract classification and the compiler audit. A library
needs no main. Add any of the standard whole-program policies
`--require-proved`, `--require-contracts`, `--no-traps`, or
`--allow-effects none|print,files,...`. Supply required policies on every
invocation. By default runtime-checked obligations are allowed. This command
does not execute tests, prove arbitrary laws, or estimate backend costs.

Success includes the original `revision`, `candidate_revision`, candidate
`symbol`, `changed` (bytes differ) and `applied` (apply mode succeeded).
A no-op skips the write. On failure inspect the final `code` and `message`.
For `stale_revision`, query again and reconsider the change against the
new source. Never retry blindly with a refreshed token.

The opaque token fingerprints the root path and bytes, manifest and module
search inputs observed by the loader. Keep the same compiler, working
directory and path spelling. This is an optimistic freshness check, not
an authorization mechanism. Apply exclusively creates a sibling
`FILE.agent-tmp`, preserves file permissions, syncs the candidate, rechecks
inputs and renames it over the root. A busy sibling blocks apply. After a
crash, inspect it before cleanup. Independent editors and dependency writers
can still race the final check and rename. Rename replaces the inode and
does not preserve hard-link relationships or extended metadata.

Run the black-box checks with
`python3 tests/agent_edits/check.py target/debug/saanru` after building.

## Protecting a proposed edit with project laws

Pass `--laws examples/laws/LAWS.snru --require floor_zero,keep_positive` to
an edit of `examples/laws/numbers.snru` targeting `clamp`. The compiler loads
the law root with the proposed module in memory. It verifies the complete
law program before any write and requires a named law to call the edited
function directly. Changes to observed law input stamps during checking
reject the edit. Keep the law root and required names under independent
review. Repeat the check in CI because this option is explicit.

For bounded repair, the following command previews the existing body and
a small search over i64 constants, projections, min and max. Pass
`--candidates FILE` to try one braced agent proposal per line first.
The default budget of 32 includes the current body. An accepted body is
rechecked before applying when `--apply` is supplied. No tests are run and
there is no claim that these candidates cover all implementations.

```sh
python3 tools/repair.py target/release/saanru examples/laws/numbers.snru clamp \
  --laws examples/laws/LAWS.snru --require floor_zero,keep_positive
```
