# Rename Krait to Saanru

The language is **Saanru**, its executable is `saanru`, and the proposed source suffix is **`.snru`**. The name comes from the Tamil சான்று, meaning evidence, proof, or witness. This plan keeps the original proposal for one breaking release. **Saanru 0.7.0** is the proposed next minor version after Krait 0.6.0. Krait already shipped `v0.4.0`. [Meaning of சான்று](https://en.wiktionary.org/wiki/சான்று) · [Release history](https://github.com/asikmydeen/krait/releases)

A developer should be able to install the release, run `saanru new ledger`, import a second module, install a package, and inspect the evidence for a contract with `saanru proofs src/main.snru`. The interpreter, native compiler, and standalone verification tools must still agree about what a program does and what was proved.

## Names to ship

| Surface | Saanru spelling |
|---|---|
| Language, Rust package and binary | **Saanru**, Cargo package `saanru`, executables `saanru` and `saanru.exe`, proposed version output `saanru 0.7.0` |
| Source and modules | `main.snru`, `lib.snru`, `mod.snru`, `name.snru`, `LAWS.snru` |
| Project files | `saanru.toml` for the manifest, `saanru.lock` for the verified build inventory, `packages.lock` for resolved dependencies |
| Generated state | `.saanru/` in a project, `saanru` in the platform cache path, `<saanru>/std/…` for bundled source locations |
| Configuration | `SAANRU_*` for compiler-owned environment variables and macros. Examples include `SAANRU_CACHE`, `SAANRU_TOOLCHAINS`, `SAANRU_REGISTRY`, and `SAANRU_WASM_CC` |
| Editors and agent tools | `saanru` for the LSP server name, diagnostic source, language ID, and Markdown fence. Use `skills/saanru/` for the agent skill |
| Foreign-language hosts | `saanru_port.h`, `saanru_compute.h`, `saanru_compute.hpp`, `saanru_compute.py`, `saanru_compute.rs`, C++ namespace `saanru::`, Python exception `SaanruError` |
| Repository, registry and sample CLI | `asikmydeen/saanru`, proposed default registry `https://github.com/asikmydeen/saanru#registry-saanru`, CommonMark executable `saanru-mark` |

## Starting point

On 31 December 2026, local `main`, GitHub `main` and the published `v0.6.0` tag pointed to `a07a0b72ae9d`, 177 commits beyond the first draft. The tracked tree contains **2,565 files**, **1,033 `.kr` sources**, **112 `krait.toml` manifests**, and **160 paths containing `krait`**. `git grep -Iic -e krait HEAD` counts **13,780 matching lines in 814 files**. These counts overlap. [Reviewed revision](https://github.com/asikmydeen/krait/tree/a07a0b72ae9df5ca952045bf2fd04781bbdac9e4)

| Tracked area | `.kr` sources | `krait.toml` manifests |
|---|---:|---:|
| Tests | 767 | 12 |
| Published registry versions | 109 | 87 |
| Benchmarks | 55 | 2 |
| Standard library | 54 | 0 |
| Examples | 47 | 11 |
| Formal checks | 1 | 0 |

The compiler repository has ID `1506395584` and had 16 published releases. `v0.6.0` shipped six platform archives, both installers and `SHA256SUMS`. The GitHub API lookup for `asikmydeen/saanru` returned 404. Recheck the destination when performing the direct rename of the compiler repository. [Compiler repository](https://github.com/asikmydeen/krait) · [Published artifacts](https://github.com/asikmydeen/krait/releases/tag/v0.6.0) · [Successful release run](https://github.com/asikmydeen/krait/actions/runs/53085346249)

The published macOS arm64 compiler ran `main.snru` when given the file directly. With an imported `item.snru`, `check main.snru` looked for `item.kr` or `item/mod.kr` and exited 1. With only `saanru.toml`, `check` found no project and exited 2. `schema generate` accepted `models.kr` in a project with its `json` dependency and rejected `models.snru`. Exercise module import, manifest discovery and schema generation on the first Saanru build. [Loader](../src/loader.rs) · [Manifest discovery](../src/manifest.rs) · [Schema generator](../src/schema.rs)

## Implementation order

Work on one candidate branch. Keep each producer, its consumers, and its regression cases in the same change. Users see one cutover and one supported spelling for each Saanru interface. For any maintained project outside this tree, rename its sources and manifest, update entry paths, package pins, scripts and environment settings, then regenerate its dependency lock, local package state and build inventory with Saanru.

### 1. Capture the baseline

The baseline is `v0.6.0`. Its `registry/` Git tree is `52e201505fa096f9bccaa417e74df6cfc74a3e89`. The rebuilt checkout reported `krait 0.6.0`, while the shell installation on the review machine reported `krait 0.5.1`. The published macOS arm64 archive matched the release checksum `793709b3a65a338db6f561d2b4b240643b4e5e440483f0681de86cd13761f1ec`. The pinned Unix installer produced the same executable bytes from an empty install directory. Use absolute binary paths for comparisons. [Release checksums](https://github.com/asikmydeen/krait/releases/download/v0.6.0/SHA256SUMS)

| Baseline check on macOS arm64 | Observed result |
|---|---|
| `cargo test --release --locked`, `tests/cli_test.py`, `tests/guide_check.py` against the checkout | 95 Rust tests, 670 CLI checks and 144 ordinary guide snippets passed |
| `tests/registry_test.py` and `tests/lowering_test.py` against the published compiler | 539 of 539 registry checks passed. The lowering suite passed its operation, inventory and negative controls |
| `tests/run.sh --list` and guide discovery | 3,075 case names enumerated. The guide scan also found four crate-dependent blocks and six fragments. Save the individual case names and snippet identities for comparison |
| Published compiler outside the checkout | All 15 assertions in the release's `tests/try.sh` passed. The two-module `ledger` below printed `7` in native code and the interpreter. One test passed and both the compiler and independent checker verified two proofs |
| Evidence, emitted C and runtime diagnostics | `tests/pass/bounds.kr` gave six proved obligations and one unproved. All six emitted guard annotations matched the independent lowering checker. Changing the unproved status to proved failed replay. `bounds_error.kr` exited 2 with identical JSON on both backends and its bounds trap appeared in the audit |
| Build inventory | An unmodified `krait.lock` verified. Appending a comment to the imported module produced a source mismatch and exit 1 |

Both full CI workflows passed on `a07a0b72ae9d`. The preparatory change to `tests/try.sh` checks the generated filenames and loads `src/model/mod.kr` through `src/shop.kr` from an empty project outside the checkout. It passed locally against the rebuilt binary and the published macOS arm64 binary. Giving only the directory module the future `.snru` suffix made this test fail with `E_LOAD`. [Functional CI run](https://github.com/asikmydeen/krait/actions/runs/53085346309) · [Compute and agent CI run](https://github.com/asikmydeen/krait/actions/runs/53085346319)

Refresh these lists on the integration commit if `main` advances. The `improve/any-size` worktree had local edits in `src/ui/css.rs` and `src/ui/style.rs` during the audit. Coordinate the CSS spelling change with that work. [Fixture runner](../tests/run.sh) · [Release smoke test](../tests/try.sh) · [Independent checkers](../tools)

Inventory both tracked paths and contents. Search for case variants of `krait`, `.kr`, the quoted suffix `"kr"`, `kr_*`, `kg_*`, their uppercase forms, and the old remote URL. Inspect the scripts that generate manifests, source code, temporary projects and archives. Restrict automated replacements to first-party working sources. Historical benchmark JSON/JSONL, the records named in the repository guidelines, original release assets, licenses and third-party notices preserve their provenance. [Repository rules](../AGENTS.md)

For a new baseline, redirect `tests/run.sh --list` to a file, enumerate the same guide blocks as `tests/guide_check.py`, and keep the JSON evidence, emitted C, audit and both runtime reports for the two bounds fixtures. Compare case identities on the same host after applying the intended path changes. Counts alone can hide a lost case behind a new one.

### 2. Make a Saanru project work end to end

**First compiler change.** Put Cargo's executable, `version`, the `new` template, manifest discovery, sibling and directory module lookup, embedded `std`, and the outside-checkout release test in the same candidate change. Make `saanru new ledger` create `saanru.toml` and `src/main.snru`. From the project directory, run `saanru run` with a sibling `item.snru`, a `mod.snru` in a subdirectory and an actual `std` call. Compare the output with Krait 0.6.0 on the equivalent `.kr` project.

Change `Cargo.toml`, regenerate the root `Cargo.lock`, and update the version banner, command help, flag hints, suggestions and project toolchain selection. `toolchain exec` currently opens `<version>/bin/krait[.exe]` and compares the entire version string. Migrate `[toolchain].version` in adopting projects and validate `<version>/bin/saanru[.exe]` with the Saanru banner. Some diagnostic codes are selected by matching human-readable error text. Update the classifier together with the messages. [Cargo manifest](../Cargo.toml) · [CLI and diagnostics](../src/main.rs) · [Flags](../src/flags.rs) · [Toolchain selection](../src/workspace.rs)

Rename active sources and their readers together. Cover explicit paths, arguments after `--` (including non-UTF-8 bytes on Unix), upward manifest discovery, default entry files, dependency roots, workspace members, law files, watch, LSP indexing, formatting, documentation, schema output and diagnostic paths. The loader also selects special web versions of `window`, `link` and `settings_place` by matching the path of `std/mod.kr` or `std/ui/mod.kr`. A build inside the checkout can pick up a local `std/` and conceal a broken embedded table. Use shared suffix and manifest definitions for Rust readers where practical. Package versions follow step 4. [Module loader](../src/loader.rs) · [Workspace indexing](../src/lsp/workspace.rs) · [Watch](../src/watch.rs) · [Schema output dispatch](../src/schema.rs) · [Source API discovery](../src/agent/api.rs)

Update reads, writes and forwarding of configuration in Rust, generated programs, runtimes and scripts. Cover cache and toolchain roots, offline registry selection, module paths, Python, Node, Rustdoc, OpenSSL, thread/GPU settings, Wasm compiler and linker, and test settings. Use fresh Saanru cache roots on Linux/XDG, macOS and Windows. Include the Node launcher's own cache, generated environments, Git cache refs and `.gitignore`. [Compiler cache](../src/cache.rs) · [JS launcher](../runtime/launch.c) · [Package environments](../src/packages/mod.rs) · [Registry cache](../src/registry/git.rs)

**Checkpoint.** Run the two-module smoke test below from outside the checkout. Also test a nested workspace member, a valid and invalid toolchain pin, bundled `std`, watch invalidation, LSP diagnostics, and `saanru schema generate` with a `.snru` output.

### 3. Rename the runtime, host interfaces and evidence formats

| Change together | What to verify |
|---|---|
| Generated C, runtime definitions, standard library externs, audit, split compilation and WASI feature detection | Use `saanru_*` for the current `krait_*` family. Give CPU-pool internals `saanru_cpu_*`, GPU internals `saanru_gpu_*`, and public compute entrypoints `saanru_compute_*`. Assign short-prefix symbols by owner. `krait_take` is a string helper and `kr_take` is a scheduler operation. Collapsing both to `saanru_take` creates a collision. Check literal prefixes, any fixed-length slicing, the emitted `saanru_f_*`, `saanru_clo_*`, `saanru_c_*` and `saanru_fail`, and string-based Metal kernel lookup. Verify traps and effects for known failing/effectful fixtures. [Emitter](../src/codegen_c.rs) · [Audit](../src/audit.rs) · [WASI](../src/wasi.rs) · [CPU scheduler](../runtime/cpu/fork.c) |
| Public C ABI, C++ headers, Rust glue, Python and Node adapters, GPU and browser hosts | Update generated definitions, headers, imports and linker/export lists together. Proposed compute names include `saanru_compute_run`, `saanru_compute_zip`, `saanru_compute_output_bytes` and `saanru_compute_shutdown`. Update the Wasm `saanru_scalar`, `saanru_buffer_base` and `saanru_batch` exports, the Rust `interop/rust/saanru.rs` crate root, build cfg and bindings variable. Compile and call each interface from its host. System symbols and exports derived from a user's own library/function names keep their specified spellings. [Adapters](../runtime/adapters) · [Library exports](../src/export.rs) · [Rust integration](../src/packages/rust.rs) · [Wasm linker](../src/compute/wasm.rs) |
| Proofs, source API snapshots, offline build inventories, incremental caches and lowering markers | Pair each writer with every reader. The current names are `krait_evidence`, `krait.source-api.v2` (also reads declarations-only `v1`), `krait.lock.v1` and `krait-interface-reads-v3`. Give the Saanru formats their own namespace with the corresponding versions. Generate evidence and inventories from migrated sources. Keep the matching Krait verifier available for archived evidence. Compare API declarations and contract coverage, including the v1 unknown-coverage case. Check the lowering inventory's byte offsets and expression digests against the newly emitted C. [Evidence](../src/evidence.rs) · [API snapshots](../src/agent/api.rs) · [Incremental schema](../src/incremental.rs) · [Build inventory](../src/lock.rs) · [Lowering checker](../tools/check_lowering.py) |

The interpreter dispatches several standard-library externs by their C names. The browser builder searches generated C to select the JS host modules and records `krait_mark` in the Wasm. Cover file and port calls in both backends, compile a host that includes the installed port header, and load a page that uses settings. A green Rust build can miss every one of these consumers. [Interpreter dispatch](../src/interp.rs) · [Bundled C headers](../src/objects.rs) · [Web builder](../src/web.rs) · [Browser host](../runtime/web.js)

**Checkpoint.** Compare native and interpreter stdout, stderr and exit status, including `--json`. Compare the baseline and candidate sets of proved obligations, retained checks, effects and trap sites after normalizing expected naming/path differences. Verify an emitted proof, reject a deliberately invalid one, and run the formal checks. Investigate any difference in the trusted proof rules before changing a pinned hash. Run host tests against actual built libraries and Wasm modules. A successful compile cannot detect a consumer that looks up a symbol by string only when it runs.

### 4. Cut over packages, documentation and developer tools

**Give Saanru a separate catalog in the same repository.** Keep the 34 published Krait version directories at `registry/` on the default branch. Publish the 16 Saanru packages under `registry-saanru/` and use `https://github.com/asikmydeen/saanru#registry-saanru` as the Saanru default. The fragment selects a directory. Krait opens the registry at its current Git HEAD. Its registry lock records the registry location, package version and content hash. Only a direct Git dependency records a commit. A cold `krait install` using the default registry has no historical tag to follow. [Registry selection](../src/registry/source.rs) · [Dependency lock](../src/registry/lock.rs) · [Cold restore](../src/registry/project.rs)

The published 0.6.0 binary reproduced this in both a folder registry and a bare Git registry. With Krait `args 0.1.2` present, adding `args/0.2.0/saanru.toml` under the same catalog made `install args` select 0.2.0 and fail for a missing `krait.toml`. `search args` exited 0 and omitted the package. Moving 0.2.0 to the sibling catalog restored search and installation of 0.1.2. A cold install with the old lock also rejected a one-byte change to the published README. The hash covers **each relative path, byte length and contents**. [Package hashing](../src/registry/files.rs) · [Search](../src/registry/project.rs)

Populate each new package from its latest published Krait source and use a new minor version. The proposed pins are below.

| Package | Krait source version | Proposed Saanru version |
|---|---|---|
| `args`, `dates`, `sqlite` | `0.1.2` each | `0.2.0` each |
| `audio`, `csv` | `0.1.4` each | `0.2.0` each |
| `json` | `0.2.3` | `0.3.0` |
| `dsp`, `editor`, `fuzzy`, `git`, `highlight`, `media`, `pty`, `terminal`, `ui_kit`, `vt` | `0.1.0` each | `0.2.0` each |

Update packing, Git and folder discovery, prefetch, installed roots and publishing together. Bump `packages.lock` format 1 to 2 for the change in selected manifest. Generate package hashes through the normal tools. No `packages.lock` or `krait.lock` is tracked at this revision. Active examples and benchmark manifests do pin paths into `registry/`. Point those callers at the new packages and retain the original commit and package pins with past measurements. External applications should save their Krait lock, migrate their manifests and version requirements, run `saanru install` with fresh `.saanru/` state, and generate `saanru.lock` with the candidate compiler. It binds the compiler and inputs by digest. [Publisher](../src/registry/publish.rs) · [Registry tests](../tests/registry_test.py) · [Benchmark pins](../benchmarks/packages/krait.toml)

Afterglow supplies a downstream acceptance case. Its build script invokes `krait install` and `krait bundle`. Its root and local `tunemind` package both have version requirements. A scratch copy of the actual v1 lock restored `audio 0.1.4`, `dsp 0.1.0` and `media 0.1.0` from the local catalog, then repeated the install offline with a byte-identical lock. During the cutover, migrate a copy of the app, generate the new lock, build its signed host with the existing app ID, and check that it can reopen its existing library. The baseline covered package restoration. The Saanru application build and upgrade test belong to the candidate.

Update README, installation docs, language and standard-library references, guide topics, Markdown fences, `AGENTS.md`, the agent skill's directory and front matter, LSP strings, examples and benchmark drivers. Rebuild the binary before checking its embedded guide. Keep the existing guide byte budgets. Update test globs, `.out` pairing, failure-code fixtures, optional path checks and generated test inputs. A stale fence or glob can reduce the number of tests while leaving the run green. Build `saanru-mark` via the new compiler and run its CommonMark corpus. New benchmark runs record Saanru's binary and commit. [Guide checker](../tests/guide_check.py) · [LSP tests](../tests/lsp_test.py) · [Example conformance runner](../examples/commonmark/check.py)

The guide checker also reads `registry/*/` and selects Markdown fences by their literal language name. A substitution of just `Krait` → `Saanru` and `.kr` → `.snru` in the guide text takes the combined language page and skill from **8,968 to 9,008 bytes** against a 9,000-byte limit. Four 2,500-byte topics also overflow (`app`, `contracts`, `ffi`, `ui`). Shorten the prose and compare discovered snippet identities before and after. Source migration reaches beyond `.kr` files. The `highlight` package exposes `highlight::krait`, and user CSS can contain `-krait-refraction`. Migrate their callers and the CSS parser as well. [Guide checker](../tests/guide_check.py) · [Highlight API](../registry/highlight/0.1.0/src/lib.kr) · [CSS parser](../src/ui/style.rs)

**Checkpoint.** All 16 current packages installed together in a fresh Krait project. Repeat with all 16 Saanru packages in the new catalog, including an offline reinstall after priming, update, removal, hash rejection, and package examples and tests where supplied. From a fresh cache the released Krait binary must also search and restore its old lock against the legacy catalog. Compare the full runner listing and the identities of the 666 direct fixtures (**263 pass, 264 compile-fail, 60 runtime-fail, 47 native and 32 native-fail**).

### Application upgrades

A compiler cache can be rebuilt. An installed app's browser profile can contain the user's settings. Windows bundles select both `%LOCALAPPDATA%\Krait\<appId>\WebView` and `https://app.krait.invalid`. The iOS host opens `krait://app/index.html`. Preserve those storage identities for existing app IDs in the first Saanru build, or migrate the data with a tested upgrade. Write a setting with a Krait-built app, install the Saanru build over it, and read it back. Keep each project's declared `[app].id` and signing identity under its owner's control. [Windows host](../runtime/window_host/Program.cs) · [iOS host](../runtime/mobile/ios.m) · [Browser settings keys](../std/settings_page.kr)

Android uses `appassets.androidplatform.net` for its origin. If the Java package or activity name changes, update the generated manifest and its Java source together. On the web, the service worker removes old caches sharing `krait-app:<scope>:`. When introducing a Saanru cache prefix, clear the prior build's cache for that same scope after installing the new assets. Reopen the updated app offline and check settings and a second app under another scope. [Android host](../runtime/mobile/KraitActivity.java) · [Android manifest](../src/bundle/android.rs) · [Service worker](../runtime/web_app/service-worker.js)

### 5. Rehearse distribution

Update the three GitHub workflows, both installers, raw download URLs, release titles, source-build paths, archive names, archive members, checksum inputs and Windows PATH handling. The Unix archives contain `saanru` and the Windows ZIPs contain `saanru.exe`. The release matrix defines six target archives.

| Linux | macOS | Windows |
|---|---|---|
| `saanru-linux-x86_64.tar.gz` | `saanru-macos-x86_64.tar.gz` | `saanru-windows-x64.zip` |
| `saanru-linux-arm64.tar.gz` | `saanru-macos-arm64.tar.gz` | `saanru-windows-arm64.zip` (experimental) |

GitHub redirects a renamed repository. Each installer constructs the archive filename itself. Once Saanru is latest, an unpinned copy of Krait's installer requests `krait-*` assets from the Saanru release. Its fallback can then clone Saanru sources and look for `target/release/krait`. Direct users who need Krait to the installer attached to `v0.6.0` with `--version 0.6.0` (`-Version 0.6.0` on Windows). Test that route and the new latest installer after the repository move. Keep a pinned Krait binary available while migrating downstream projects. [Krait 0.6.0 installers](https://github.com/asikmydeen/krait/releases/tag/v0.6.0)

Dispatch the release workflow on the candidate branch. The existing workflow produces archives on manual dispatch and generates `SHA256SUMS` only in the tagged publish job. For the rehearsal, stage the candidate archives and the exact installer scripts together, generate the checksum manifest with the same release recipe, and serve the directory over HTTP. Install via `--base-url` on Unix and `-BaseUrl` on Windows into empty directories. Verify the downloaded archive and installed program. Exercise source installation separately so an automatic Cargo fallback cannot mask a broken archive. Check the experimental Windows ARM64 job's actual result. [Release workflow](../.github/workflows/release.yml) · [Unix installer](../install.sh) · [Windows installer](../install.ps1) · [Standalone test](../tests/try.sh)

**Checkpoint.** Record which target archives installed and ran. Match the checksums of the shipped files and the bytes of the archived `LICENSE` on each platform. The installers can warn and proceed when a checksum entry is missing, so check that every advertised asset has an entry. Scan generated C, headers, Wasm exports, installed binaries' user-facing output and archive members. Account for old spellings in published packages, historical records, app storage keys, third-party material and this plan. [Release workflow](../.github/workflows/release.yml) · [License checkout rule](../.gitattributes)

### 6. Move the repository and publish

1. Recheck the destination in the owner's account and verify the source repository ID is `1506395584`. Rename that repository to `asikmydeen/saanru` in GitHub. Confirm the same ID, history, tags, issues and prior releases at the new address. Update local remotes and any configured webhooks or workflows that contain the old URL. A fresh clone of the canonical URL verifies the move. Existing linked worktrees can update their remote without moving their local directories. [GitHub repository rename behavior](https://docs.github.com/en/repositories/creating-and-managing-repositories/renaming-a-repository)
2. Merge the tested candidate and confirm that the merged tree matches the tested contents. With separate empty caches and registry overrides unset, have Saanru find all 16 packages via `#registry-saanru` and the released Krait binary restore a pre-rename lock via its original URL and `#registry`. Check the old Git URL, installer and release links after the move. Tag the unused version matching Cargo once CI and packaging pass. The proposal at this baseline is `v0.7.0`.
3. Verify the published release from the canonical URL, including both installer scripts, every advertised archive, and `SHA256SUMS`. Use the published installers in a clean environment. Run the project smoke test, install a first-party package, and verify the version, proof and lock. Record the release URL, commit, checksums and validation results together.

**Recovery.** A failure before tagging is fixed and retested on the candidate. If the repository has already moved, finish the fix at its new address before tagging. If a published artifact is defective, identify the affected target in the release notes and publish a corrected patch version with new checksums. Original published versions and stored measurements retain their identities.

## Acceptance commands

Run these with the installed candidate on PATH in an empty directory on a native-supported host. `saanru new` must create `ledger/saanru.toml` and `ledger/src/main.snru`. The second module exercises discovery. Its contract also provides evidence to verify.

```sh
saanru new ledger
cd ledger
cat > src/item.snru <<'SNRU'
fn answer() -> i64
    ensures { result == 7 }
{ 7 }
SNRU
cat > src/main.snru <<'SNRU'
mod item;
fn main() { println(item::answer()); }
fn test_answer() { assert(item::answer() == 7, "answer"); }
SNRU
saanru check
saanru run --interp
saanru build -o ledger
./ledger
saanru test
saanru proofs src/main.snru -o evidence.json
saanru proofs src/main.snru --verify evidence.json
saanru lock
saanru lock --verify
```

Both executions must print `7`. One test must pass and two proofs must verify. Append a comment to `src/item.snru` and check that `saanru lock --verify` exits 1 with a source mismatch. Run the equivalent interpreted cases on Windows and the native cases on supported native hosts.

From the same scratch project, exercise directory modules, the bundled standard library, the installed catalog and argument forwarding. For a branch rehearsal, point `SAANRU_REGISTRY` at the candidate catalog. For the public-release check, use the built-in default.

```sh
saanru install args
mkdir -p src/amount
cat > src/amount/mod.snru <<'SNRU'
fn value() -> i64 { 7 }
SNRU
cat > src/catalog.snru <<'SNRU'
mod std;
mod args;
mod amount;
use std::result::Result;
fn main() -> Result<(), String> {
    let cli = args::command("ledger", "Checks the install").flag("v", "verbose", "show detail");
    let given = cli.parse()?;
    println(amount::value(), given.has("verbose"));
    Result::Ok(())
}
SNRU
saanru run src/catalog.snru -- --verbose
saanru run --interp src/catalog.snru -- --verbose
```

Both commands must print `7 true`. The published Krait compiler produced that output for both backends using `args 0.1.2` and the corresponding `.kr` files.

Rebuild before running the main suites from the candidate repository.

```sh
cargo build --release --locked
cargo test --release --locked
SAANRU_REQUIRE_ALL=1 tests/run.sh
sh tests/compute/suite.sh target/release/saanru
```

Use the existing Linux sanitizer, macOS leak, formal, WASI/browser, iOS simulator and managed-language host jobs. Run the Metal tests on a supported Mac and report any CUDA hardware coverage actually exercised. Include the independent evidence and lowering tools, registry, CLI, workspace, LSP, guide, schema and CommonMark checks. The tagged release is complete when the published binaries pass the same user workflow as the candidate and the release record identifies every platform exercised. [Functional CI](../.github/workflows/check.yml) · [Formal and compute CI](../.github/workflows/compute.yml) · [Compute and host suite](../tests/compute/suite.sh)
