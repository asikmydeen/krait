# Installing Saanru

Saanru is a single native binary, `saanru`, with the standard library in it.
This page
covers the one-line installers for Linux, macOS and Windows, the options they
take, and how to build from source.

What you get depends on the machine:

- **Linux and macOS**: `saanru run` and `saanru build` make native programs. They need a C
  compiler: `gcc` or `clang`, on a Mac after `xcode-select --install`. Without one,
  `saanru build` says how to install it on your system, and `saanru run` uses the
  interpreter, which is much slower, and says so.
- **Windows**: `saanru run` and `saanru test` use the interpreter. Native C builds need
  Unix and can run in WSL. A checkout containing the WebView2 host can also build a
  Windows x64 UI package with `saanru bundle --target windows-x64`, a WASI SDK and
  the .NET 10 SDK. The packaged app uses Edge WebView2 and .NET Desktop Runtime. [Bundle targets](CLI.md)

### Windows of a program on Linux

A program with a [window](STDLIB.md#stdui) opens these libraries when it runs. A desktop has most of them. On Ubuntu and
Debian all come with

```sh
sudo apt install mesa-vulkan-drivers libvulkan1 libpangocairo-1.0-0 libgdk-pixbuf-2.0-0 webp-pixbuf-loader \
    libwayland-client0 libwayland-cursor0 libxkbcommon0 libx11-6 libxi6 xdg-desktop-portal
```

`webp-pixbuf-loader` is only for WebP pictures, `libx11-6` and `libxi6` only for desktops without Wayland, and the portal only for
dialogs that ask for a file. With a graphics card of NVIDIA its own driver has Vulkan. To build such a program takes nothing but
the C compiler, and a program with `--static` cannot have a window.

## Quick install

### Linux and macOS

```sh
curl -fsSL https://raw.githubusercontent.com/asikmydeen/saanru/main/install.sh | sh
```

Or, from a checkout: `sh install.sh`.

The script:

1.
Detects the operating system and architecture.
2.
Downloads the prebuilt `saanru` compiler for this platform and verifies it against
`SHA256SUMS` when available. [GitHub Releases](https://github.com/asikmydeen/saanru/releases)
3.
Installs it to `~/.local/bin/saanru` (or `/usr/local/bin/saanru` when run as
root), replacing any previous install atomically.
4.
Adds the install directory to `PATH` in your shell profile (`~/.zshrc` for
zsh, `~/.bash_profile` or `~/.bashrc` for bash, `~/.config/fish/config.fish`
for fish, `~/.profile` otherwise) unless the directory is already on `PATH`.
The added block is marked `# Added by the Saanru installer`.
5.
Reports the version after installing. It runs `saanru version` on the staged
binary before replacing an existing installation.

If no prebuilt binary is published for the platform (or the download fails) and
`cargo` is installed, the script builds Saanru from source instead (cloning the
repository into a temporary directory unless `--source-dir` is given).

Options for `install.sh`:

| Option | Meaning |
|---|---|
| `--dir <path>` | Install directory (default: `$SAANRU_INSTALL_DIR`, else `~/.local/bin`, or `/usr/local/bin` as root) |
| `--version <x.y.z>` | Release version to install (default: latest) |
| `--from-source` | Build with `cargo` instead of downloading a binary |
| `--source-dir <dir>` | Build from this checkout (implies `--from-source`) |
| `--base-url <url>` | Download release assets from this base URL instead of GitHub |
| `--target <name>` | Override the detected platform (`linux-x86_64`, `linux-arm64`, `macos-x86_64`, `macos-arm64`) or a Rust target triple |
| `--no-modify-path` | Do not edit your shell profile; print the `export PATH` line instead |
| `-h`, `--help` | Show usage |

Examples:

```sh
curl -fsSL https://raw.githubusercontent.com/asikmydeen/saanru/main/install.sh | sh
curl -fsSL https://raw.githubusercontent.com/asikmydeen/saanru/main/install.sh | sh -s -- --dir /usr/local/bin
curl -fsSL https://raw.githubusercontent.com/asikmydeen/saanru/main/install.sh | sh -s -- --version 0.7.1
sh install.sh --from-source --source-dir .
```

`install.sh` runs under any POSIX `sh` (`dash`, `bash`, `zsh`). The prebuilt Linux
binaries are statically linked (musl), so they run on any Linux distribution,
glibc or musl (including Alpine).

### Windows

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -Command "irm https://raw.githubusercontent.com/asikmydeen/saanru/main/install.ps1 | iex"
```

Or, from a checkout:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File install.ps1
```

The script:

1.
Detects the architecture (`x64` or `arm64`).
2.
Downloads `saanru-windows-x64.zip` (or `saanru-windows-arm64.zip`) from
[GitHub Releases](https://github.com/asikmydeen/saanru/releases) and verifies it
against `SHA256SUMS` when present.
3.
Installs `saanru.exe` to `%LOCALAPPDATA%\saanru\bin` (override with `-Dir` or
`SAANRU_INSTALL_DIR`).
4.
Adds that directory to the **user** `PATH` (and to the current session)
unless it is already there, or `-NoModifyPath` was given.
5.
Reports the version after installing. It runs `saanru version` on the staged
binary before replacing an existing installation.

If no prebuilt binary is available (or `-FromSource` is given) and `cargo` is
installed, it builds from source instead.

Parameters for `install.ps1`:

| Parameter | Meaning |
|---|---|
| `-Dir <path>` | Install directory (default: `$env:SAANRU_INSTALL_DIR` or `%LOCALAPPDATA%\saanru\bin`) |
| `-Version <x.y.z>` | Release version to install (default: latest) |
| `-FromSource` | Build with `cargo` instead of downloading a binary |
| `-SourceDir <path>` | Build from this checkout (implies `-FromSource`) |
| `-BaseUrl <url>` | Download release assets from this base URL instead of GitHub |
| `-Target <name>` | Override the detected platform (`windows-x64`, `windows-arm64`) or a Rust target triple |
| `-NoModifyPath` | Do not add the install directory to `PATH` |
| `-Help` | Show usage |

Examples:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -Command "irm https://raw.githubusercontent.com/asikmydeen/saanru/main/install.ps1 | iex"
powershell -NoProfile -ExecutionPolicy Bypass -File install.ps1 -Dir C:\Tools\saanru\bin
powershell -NoProfile -ExecutionPolicy Bypass -File install.ps1 -FromSource -SourceDir .
```

Requires PowerShell 5.1 or PowerShell 7+.

## Release assets and supported targets

Each [release](https://github.com/asikmydeen/saanru/releases) publishes one
archive per platform, the installer scripts themselves (`install.sh`, `install.ps1`) and a
`SHA256SUMS` file covering all of them:

| Platform | Archive | Rust target |
|---|---|---|
| Linux x86-64 | `saanru-linux-x86_64.tar.gz` | `x86_64-unknown-linux-musl` (static) |
| Linux arm64 | `saanru-linux-arm64.tar.gz` | `aarch64-unknown-linux-musl` (static) |
| macOS Intel | `saanru-macos-x86_64.tar.gz` | `x86_64-apple-darwin` |
| macOS Apple Silicon (M1/M2/M3/M4/M5) | `saanru-macos-arm64.tar.gz` | `aarch64-apple-darwin` |
| Windows x64 | `saanru-windows-x64.zip` | `x86_64-pc-windows-msvc` |
| Windows on ARM | `saanru-windows-arm64.zip` | `aarch64-pc-windows-msvc` (experimental; falls back to source if no asset is published) |

Archives contain the `saanru` binary (`saanru.exe` on Windows) and the Apache-2.0 license.
The installers look
for it anywhere inside the extracted archive, so the layout is not significant.

Releases are built by
[`.github/workflows/release.yml`](../.github/workflows/release.yml) when a tag
matching `v*` is pushed:

```sh
git tag v0.7.1
git push origin v0.7.1
```

The workflow builds every target with `cargo build --release --locked`, tries each
binary outside the repository, packages it, and rehearses installation over HTTP on
its target runner. It then writes `SHA256SUMS` and publishes the release. A manual run stages the archives,
installers and checksums in the `saanru-release-assets` workflow artifact. Serve
that directory over HTTP and use `--base-url` on Unix or `-BaseUrl` on Windows
with an empty install directory to rehearse the installation. Exercise source
installation separately with `--source-dir` or `-SourceDir`.

## Build from source manually

```sh
git clone https://github.com/asikmydeen/saanru.git
cd saanru
cargo build --release
./target/release/saanru version
# optional: install the binary you just built
sh install.sh --source-dir . --dir ~/.local/bin
```

Saanru's compiler has no external Rust dependencies, so a stable Rust toolchain
is all that is needed.

## Verify the installation

```sh
saanru version     # prints: saanru 0.7.1
saanru help        # lists every command
```

Open a new terminal first if the installer just changed your `PATH`.

## Migrating a Krait project

Install Saanru alongside Krait. Rename project and local dependency sources
from `.kr` to `.snru`, rename each `krait.toml` to `saanru.toml`, and update
explicit source paths and workspace member manifests. Update compiler commands,
`KRAIT_*` settings and any `[toolchain].version` pin. Rename `-krait-refraction`
to `-saanru-refraction` in CSS. If you call a generated C, Rust, Python or Wasm
interface, regenerate its adapters and rebuild callers
against the Saanru interface. [Foreign interfaces](INTEROP.md) · [Compute hosts](COMPUTE_HOSTS.md)

For Saanru's registry, update package requirements to `0.2.0` for the packages
ported from Krait 0.6.0 and `0.3.0` for `json`. Save the Krait lockfile with its
original checkout. In the migrated project remove the old `packages.lock` and
run `saanru install` to generate a new one. Use `saanru lock` and `saanru proofs`
to regenerate build inventories and proof evidence. Verify historical records
with the Krait toolchain that produced them. [Packages](PACKAGES.md) · [Build inventories](LOCK.md)

Keep `[app].id` and the signing identity when updating an installed app so it
can reopen its existing data.

### Installing Krait 0.6.0

Use the installer from the Krait release and pin it to `0.6.0`. [Krait 0.6.0 release](https://github.com/asikmydeen/krait/releases/tag/v0.6.0)

```sh
curl -fsSL https://github.com/asikmydeen/krait/releases/download/v0.6.0/install.sh | sh -s -- --version 0.6.0
```

```powershell
$legacyInstaller = Join-Path ([System.IO.Path]::GetTempPath()) 'krait-0.6.0-install.ps1'
Invoke-WebRequest -UseBasicParsing -Uri 'https://github.com/asikmydeen/krait/releases/download/v0.6.0/install.ps1' -OutFile $legacyInstaller
powershell -NoProfile -ExecutionPolicy Bypass -File $legacyInstaller -Version 0.6.0
```

## Uninstall

- **Linux / macOS:** remove the binary (`rm ~/.local/bin/saanru`) and delete the
  `# Added by the Saanru installer` block from your shell profile.
- **Windows:** remove `%LOCALAPPDATA%\saanru\bin\saanru.exe` and delete that
  directory from your user `PATH` (System Properties -> Environment
  Variables).
