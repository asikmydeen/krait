# Check the emitted WebAssembly in Wasmtime and Node

The driver needs Python 3.9+, two Krait release binaries, Blood 0.0.24, Node, wasm-tools 1.264.0, Wasmtime 52.0.1, Clang targeting wasm32 and wasm-ld. Every module is compiled fresh into a temporary directory. No dependency installation is performed by the runner.

Fetch the pinned WebAssembly input file referenced by Wasmtime's test submodule. Its SHA-256 is enforced by the driver. Obtain the two CLI binaries from the Bytecode Alliance release links below. The official aarch64 macOS wasm-tools tar.gz used here had SHA-256 `d62e818727b3ee2d7c90835ab8cf6f0c5aea3eb14e02ea883dc8332b8ee6a3f1`. The Wasmtime aarch64 macOS tar.xz had SHA-256 `3b4db97627b6f58737f9fda994a861a49a38044382eaf357625233361fa57ef3`.

```sh
curl -fsSL https://raw.githubusercontent.com/WebAssembly/testsuite/92a3d806c7d70f5b63f125e6155b8d76304509f1/i32.wast -o i32.wast
# Make a wasm32-capable clang and a matching wasm-ld available on PATH,
# or set KRAIT_WASM_CC, KRAIT_WASM_LD, BLOOD_CC and BLOOD_WASM_LD.
python3 -B wasm_quality.py --main /path/to/krait-main/target/release/krait \
  --ports /path/to/krait-blood-ports/target/release/krait --blood /path/to/blood \
  --wasm-tools /path/to/wasm-tools --wasmtime /path/to/wasmtime --node /path/to/node \
  --pixels /path/to/krait-blood-ports/examples/compute/pixels.kr --i32-wast i32.wast
```

The positive subset covers `and`, `or`, `xor`, unsigned right shift, equality, inequality and four unsigned comparisons. The wrappers implement comparisons as 0/1 and mask shift counts modulo 32 to reproduce that Wasm operation's semantics within each source language. All upstream operand and expected-result bits are preserved. For each of the ten operations a separate binary is compiled with each frontend. Two additional modules use the existing Krait green-channel and squared-intensity pixel maps and independent Python/integer reference values. Node checks that each module is import-free and checks the callable's arity. Wasm-tools validates the module, Wasmtime loads its exact binary via WAST, and Node instantiates the same bytes.

Apple M5 Pro, macOS 27.3 arm64, Rust 1.98.1, Clang 21.0.0, Node 24.22.2. Main `cf101a7c7728c897df436581ae5634a72eee7a2b` (0.2.3) refused the scalar-export flag and produced no artifact. The current-main native serial compute backend separately matched the exact bytes for all 273 vectors. Krait ports `daa2fa7ef584a7b4ab0384cc4293fe4926e0db70` (0.2.2) and Blood 0.0.24 (store vintage e480e909) each emitted 12 valid modules. Each emitted set passed 127 upstream vectors and 146 project vectors per engine. Across both compilers and both engines, that is 1,092 invocation checks. No execution time was measured. Coverage is limited to selected u32 operations, checked compute export and scalar host ABI. It does not cover whole-program Wasm, WASI, foreign imports, malformed input acceptance or complete VM/compiler conformance.

As a separate control, the stock Wasmtime release's CLI exits 1 on `wasmtime wast i32.wast`. The line 979 check expected the diagnostic substring “unexpected token”, whereas the CLI reported “expected a i32” for an invalid text literal. It never runs any Krait or Blood code in this control. The fixture file is identical in the Wasmtime release's pinned submodule and WebAssembly/testsuite commit 8e2554a5.

Sources: [Wasmtime test submodule](https://github.com/bytecodealliance/wasmtime/tree/v52.0.1/tests), [upstream vectors](https://github.com/WebAssembly/testsuite/blob/92a3d806c7d70f5b63f125e6155b8d76304509f1/i32.wast), [Wasmtime](https://github.com/bytecodealliance/wasmtime/releases/tag/v52.0.1), [wasm-tools](https://github.com/bytecodealliance/wasm-tools/releases/tag/v1.264.0), [Blood target support](https://github.com/anomalyco/blood/blob/3933fa0983e784924c031f257abf0c252341f927/docs/targets.md).

## Exercise Blood features and Krait equivalents

```sh
python3 -B blood_features.py --main /path/to/krait-main/target/release/krait \
  --ports /path/to/krait-blood-ports/target/release/krait \
  --port-checkout /path/to/krait-blood-ports --blood /path/to/blood
```

The feature runner creates new local projects and isolated per-project caches. It checks a real LSP initialize response, test listing and selection, compiler-stage reporting, the two Krait property/model fixtures in both modes, and the failure and recovery of a caller when its dependency changes. An ordinary pure two-test Blood project executes two tests fresh, zero unchanged (two cached), one after changing a helper (one failure and one cached pass), and zero after repair (two cached). Both Krait versions report both test verdicts each run. In a second Blood project an injected fixed clock, in-memory filesystem and virtual-scheduler race execute successfully. Its deliberately false property shrinks 535 to 1, and invoking the generated token reproduces the expected diagnostic. These checks use the exit status plus observed verdict and counts.
