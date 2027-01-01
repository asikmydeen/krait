# Working on this Saanru project

Run `saanru version` and `saanru guide` before changing a `.snru` file. Use the project's compiler version and read the manifest and nearby tests. Run `saanru install` when the checkout has dependencies to restore.

## Contracts and tests

- State call requirements with `requires` and observable guarantees with `ensures`. Add an `invariant` to a `while` loop when a proof needs a fact to hold across iterations. Preserve existing contracts and law assertions unless the task changes the specification.
- From the project root, run `saanru check --json`, `saanru contracts`, and `saanru test` against the entry point in `saanru.toml`. For a separate library root, pass its file path and add `--lib` to check, contracts, proofs, and audit.
- Report proved and runtime-checked clauses by name. A declared `requires` is an assumption within its function. Check the call-site obligations to see whether callers satisfy it. Cover boundary inputs in `test_*` functions.
- Run `saanru audit` when changing code that may trap or have effects. If the project gates a module on proofs, use its `--require-proved` check or named `saanru laws` command. Use `saanru proofs -o evidence.json` and `saanru proofs --verify evidence.json` to save and replay evidence when the project tracks it.

## Builds and interop

- Start performance work with a checked `saanru build`. Measure the built executable on fixed inputs, check its output against the baseline, and record the compiler, flags, host, and median. Keep run-time checks enabled. Try targeted options such as `--parallel` for independent work only after measuring the default build.
- Read `saanru guide packages` for Python, Node.js, and Rust integration, `saanru guide ffi` for C, or `saanru guide lib` when exporting a library. Test calls and conversions through the native host or a native Saanru test, including input and error cases at the boundary. Run pure Saanru tests with `saanru test --interp` too when they support it.

For structured edit feedback, use `saanru agent symbol FILE NAME` to inspect a function and `saanru agent edit` to preview a body replacement. Preserve project tests and independently reviewed laws as checks on the proposed change.
