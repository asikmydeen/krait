# Agent edits, protocol v1

Use `krait agent` to inspect symbols, compare package declarations or replace one
top-level function body. Edits default to a dry run. All commands emit JSON Lines on stdout,
including when `--json` is omitted. Read through the final record. It has
`version: 1` and `ok`. Exit status is 0 on success or 1 on rejection.
Compiler diagnostics can precede the final record and carry the usual
`file`, `line`, `col`, `phase`, `code` and `message` fields.

For a file `example.kr` containing `fn twice(x: i64) -> i64 { x }`, preview
and apply a correction using the same revision and policy flags.

```sh
krait agent symbols example.kr
rev=$(krait agent symbol example.kr twice | jq -ser 'last | select(.ok) | .revision')
krait agent edit example.kr twice --revision "$rev" --body '{ x + x }' \
    --allow-effects none --dry-run
# Review the candidate and its possible overflow before applying.
krait agent edit example.kr twice --revision "$rev" --body '{ x + x }' \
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
krait agent api ./old-package > api-v1.json
krait agent api-diff api-v1.json ./new-package --deny-breaking
```

Pass a package directory to inspect its published `src/lib.kr` entry, or pass
a `.kr` file to select a library root. Each comparison input can also be a
saved `.json` from `krait agent api`. Source inputs pass the same front end
as `check --lib`. A rejected input emits a diagnostic and exits 1. A snapshot
is a portable record of the declarations at capture time. It contains no file
paths or code to execute. Keep the baseline under version control.

The final diff record has a `breaking` flag and a sorted `changes` array.
Each change gives the symbol, `added`, `removed` or `changed`, and the
declarations before and after. Standalone additions pass the gate. A removed
symbol or changed declaration sets `breaking`. The default command reports
the changes and exits 0. With `--deny-breaking` it also exits 1 and sets
`code` to `breaking_api`. The same record contains the full diff.

The surface includes the root and loaded modules under its source directory.
Krait has no explicit export list, so a helper declared in those modules also
appears. Signatures include resolved type paths, positional parameter types,
receivers, generic names and bounds, return types and async declarations.
The manifest also records constants' types, ordered fields and variants,
type defaults, trait method signatures and default availability, and impl
methods. Aliases resolving to the same type, comments, ordinary parameter
names and body edits do not affect the snapshot. The entry-point `main`,
`test_*` functions, standard-library modules, dependencies and generated
Rust bindings are excluded. Snapshot a dependency separately to check its API.

This is a conservative source-declaration comparison. Renaming a type parameter
or adding a defaulted trait method can trigger the gate. Coverage excludes
contract and refinement expressions, constant values, function behavior,
effects, binary layout compatibility and foreign bindings. As with normal
checking, generic bodies are type-checked on instantiation. A clean diff
establishes equality only for the declarations in this manifest.

## Edits

`edit FILE NAME --revision REV (--body BLOCK | --body-file PATH) [--dry-run | --apply]`

Supply exactly one braced Krait block. Outer whitespace is trimmed.
The parser locates the original block and verifies the replacement occupies
exactly that block in the candidate. Signatures, contracts, and neighboring
declarations stay byte-for-byte intact. Only regular, non-symlink `.kr`
roots are accepted. Extern declarations and methods are outside the query
surface. Generic functions, `test_*` functions, `LAWS.kr` and `PROOFS.kr`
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
`python3 tests/agent_edits/check.py target/debug/krait` after building.

## Protecting a proposed edit with project laws

Pass `--laws examples/laws/LAWS.kr --require floor_zero,keep_positive` to
an edit of `examples/laws/numbers.kr` targeting `clamp`. The compiler loads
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
python3 tools/repair.py target/release/krait examples/laws/numbers.kr clamp \
  --laws examples/laws/LAWS.kr --require floor_zero,keep_positive
```
