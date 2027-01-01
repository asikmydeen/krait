# Offline locks and adapter manifests

Run from the same working directory you use for the build. With no entry
argument, Saanru searches upward for `saanru.toml` and uses its package entry.
You can also supply a package directory or a single `.snru` file.

```sh
saanru lock
saanru lock --verify --json
saanru lock examples/demo.snru --out demo.lock
saanru lock examples/demo.snru --out demo.lock --verify
```

The default destination is `saanru.lock` beside the package manifest or, for
a standalone file, beside the entry. Generation replaces an existing v1
lock by renaming a temporary file. Review changes before committing the lock.
Keep the inputs stable during generation and verification.

## Pinning a host adapter

Supply the same inputs on both invocations. Paths passed on the command line
are relative to the working directory. Each adapter, native file, tool and
link option can appear multiple times.

```sh
set -- --target aarch64-apple-darwin --link demo \
  --native vendor/libdemo.a --adapter c=include/demo.h \
  --adapter python=bindings/demo.py --tool generator=tools/generate.py
saanru lock "$@"
saanru lock "$@" --verify --json
```

Adapter labels are caller-defined, so C++, Rust and Node projects can also
pin their wrappers, headers and package-manager locks. Use `--cc-flags "-O2 -g"`
to record a flag string. A target is a recorded label, defaulting to the
host architecture, OS and environment. Locking does not test target support.

## What verification covers

The lock is UTF-8 JSON with schema `saanru.lock.v1`.

- `package` records the name, version and SHA-256 of the whole root manifest,
  or null for standalone sources. `entry` and `sources` identify the entry
  and the loader's complete module list in resolution order. Files have
  SHA-256 digests over their original bytes. Canonical paths are relative
  to the package or standalone entry directory and may contain `..`.
  Embedded standard modules retain their virtual `<saanru>/std/` paths.
  The compiler's normal module search includes the working directory,
  local path dependencies and `SAANRU_PATH`. Unused dependency trees are omitted.
- `links` preserves manifest libraries followed by CLI libraries, including
  duplicates. `frameworks` and `link_flags` are those of `[link]`, for the system
  that the target names. The files of `sources` appear in `artifacts` under
  `kind: source` with the name of their package. Use `--native` for the headers that they
  include, and to pin actual library bytes. Saanru does not
  resolve linker search paths, SDKs or shared library dependencies.
- `externs` records imported C symbols and Saanru signatures.
  `adapter_candidates` lists non-generic root functions excluding main and
  tests. These source signatures precede type checking and ABI filtering.
  Use the generated header for the actual exported ABI. `artifacts` records
  explicit adapter, tool and native file hashes sorted by kind, name and file.
- Project files managed by `saanru install` also appear in `artifacts` under
  `kind: package`. These cover npm's manifest and lock, Python's requirements,
  and the Cargo manifest, lock and adapter entry files. Use `--native` for
  additional Rust sources, wheels, local dependencies or compiled libraries
  whose bytes you need to pin. Restoring a Python requirements file can resolve
  different transitive versions unless you pin them as well.
- `version`, `compiler`, `host`, `target`, `cc` and `cc_flags` identify the
  build inputs. Saanru hashes its own executable and the local `CC` driver
  (default `cc` on PATH). A rebuilt compiler can require regeneration even
  at the same version. A driver shim only pins the shim. Pin additional tools
  explicitly when needed.

Verification regenerates the document and compares every byte, including
formatting. It never rewrites the lock, executes listed tools or fetches
packages. Offline operation is unconditional. `--offline` is accepted and
`--check` aliases `--verify`. Run verification explicitly before building.
It checks pinned inputs and leaves compilation and adapter conformance
to the build and test commands.

Success exits 0. Missing inputs, malformed arguments, read/write errors and
mismatches exit 1. With `--json`, stdout contains one object with `ok`,
`action` (`wrote` or `verified`), `path` and `manifest` on success, or
`ok: false` and `error` on failure.

Run the offline regression suite with
`python3 tests/locks/check.py target/debug/saanru`.
