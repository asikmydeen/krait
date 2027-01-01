# Saanru

**A native systems language with checkable contracts.**

[Explore the language](https://asikmydeen.com/saanru/) · [Benchmarks](https://asikmydeen.com/saanru/#benchmarks) · [Download v0.7.1](https://github.com/asikmydeen/saanru/releases/tag/v0.7.1)

Saanru is named for **சான்று**, the Tamil word for evidence, proof, or witness.
Write what a function requires and guarantees. The compiler records which
claims it can prove and keeps run-time checks for ordinary contracts it cannot
prove. Save the evidence and replay it in CI. [Contracts and proofs](docs/guide/contracts.md) · [Meaning of சான்று](https://en.wiktionary.org/wiki/சான்று)

## Get started

On macOS or Linux, install the prebuilt compiler and run a new project.

```sh
curl -fsSL https://raw.githubusercontent.com/asikmydeen/saanru/main/install.sh | sh
saanru new hello
cd hello
saanru run
```

On Windows, use the PowerShell installer. `saanru run` uses the interpreter on
Windows. On macOS and Linux it caches native builds when a C compiler is
available. `saanru build` produces a standalone native executable on those
systems. [Windows, prebuilt downloads, and source builds](docs/INSTALL.md) · [Migrating from Krait](docs/INSTALL.md#migrating-a-krait-project)

Save this as `clamp.snru`.

```saanru proved
fn clamp(value: i64, low: i64, high: i64) -> i64
    requires { low <= high }
    ensures { low <= result && result <= high }
{
    if value < low { low } else if value > high { high } else { value }
}

fn main() {
    println(clamp(12, 0, 9));
}
```

```sh
saanru run clamp.snru                                # 9
saanru contracts clamp.snru                          # show the status of each clause
saanru proofs clamp.snru -o evidence.json
saanru proofs clamp.snru --verify evidence.json      # replay both proofs
```

## Build with Saanru

- **Use the libraries you already have.** Call C libraries, link Rust crates,
  or call Python and npm packages from Saanru. Export a C ABI for other hosts,
  or load a compiled Saanru module from Python. [Interop](docs/INTEROP.md) · [C bindings](docs/FFI.md)
- **Give coding agents facts they can check.** Agents can inspect symbols,
  contracts, effects, and possible traps as structured data. Preview a function
  body edit against those facts and require named project laws before writing
  the edit. [Agent commands](docs/AGENT_EDITS.md) · [Project laws](docs/LAWS.md) · [Agent skill](skills/saanru/SKILL.md)
- **Make a tool, server, or app.** Start with a desktop notebook, a terminal
  picker, or a browser app. Saanru has async tasks, channels, and HTTP and
  WebSocket libraries. Install native Saanru packages with `saanru install`.
  [Examples](examples) · [Web and app targets](docs/WEB.md) · [Explore packages and usage](https://asikmydeen.com/saanru/#packages)
- **See where the time and memory go.** The benchmarks include a SQLite-backed
  HTTP API, a gzip reader, and a streaming aggregation over 50 million rows.
  See results with the workloads and measurement setup. [Benchmark dashboard](https://asikmydeen.com/saanru/#benchmarks) · [Real programs and source](docs/REAL_TASKS.md)

## Documentation

| Start here | Reference |
| --- | --- |
| [Tutorial](docs/GUIDE.md) and [language in one page](docs/AGENT.md) | [Language specification](docs/SPEC.md) and [standard library](docs/STDLIB.md) |
| [Commands and flags](docs/CLI.md) and [package management](docs/PACKAGES.md) | [Proof trust model](docs/TRUST.md) and [build inputs](docs/LOCK.md) |
| [Compute on CPU and GPU](docs/COMPUTE.md) and [host adapters](docs/COMPUTE_HOSTS.md) | [Compiler development](docs/DEVELOPING.md) and [roadmap](docs/ROADMAP.md) |

The compiler and standard library are licensed under Apache 2.0. [License](LICENSE)
