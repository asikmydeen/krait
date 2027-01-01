# Check, build, and integrate Saanru changes

## Keep contracts and tests

Preserve call requirements, guarantees, tests, and project laws unless the task
changes the specification. Restore project dependencies with `saanru install`
when needed. Run `saanru check --json` and `saanru test` from the manifest root
or pass the entry file. Use `--lib` to check a library root.

Read `saanru guide contracts` and inspect `saanru contracts --json`. A
declared `requires` is a callee assumption. Check the obligations at call sites
and the postconditions. Report each remaining run-time check. Run the project's
proof or law gates. `saanru proofs -o evidence.json` records evidence and
`saanru proofs --verify evidence.json` checks it against the same source.
`saanru audit` lists possible traps and effects.

`saanru agent symbol FILE NAME` reports the function's revision and the
compiler's analysis as JSON Lines. Use `saanru agent edit --help` for the
body-only edit protocol. Preview with the current revision, the project's
policy flags and any required named laws. Exercise the proposed behavior with
tests.

## Measure native execution

Start with a checked `saanru build`. The default C compiler optimization level
is 2. Build each candidate separately and check its output on identical inputs
before comparing median execution time. Record compiler flags, host, input,
and timing boundary. Try `--parallel` for provably independent loops or
recursive calls when the workload has enough work to share. Keep run-time
checks enabled.

## Test the interop boundary

Use `saanru guide packages` for Python, Node.js, and Rust, `saanru guide ffi`
for C imports, or `saanru guide lib` for exports to C and Python. Commit the
project's dependency declarations and lockfiles. Test native calls, data
conversions, and error paths. Test an exported library from its calling host.
Pure Saanru code can also be tested under `saanru test --interp`.
