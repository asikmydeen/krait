# Installing Krait

Krait is a single native binary, `krait`, with the standard library in it.
This page
covers the one-line installers for Linux, macOS and Windows, the options they
take, and how to build from source.

What you get depends on the machine:

- **Linux and macOS**: `krait run` and `krait build` make native programs. They need a C
  compiler: `gcc` or `clang`, on a Mac after `xcode-select --install`. Without one,
  `krait build` says how to install it on your system, and `krait run` uses the
  interpreter, which is much slower, and says so.
- **Windows**: `krait run` and `krait test` use the interpreter. Native C builds need
  Unix and can run in WSL. A checkout containing the WebView2 host can also build a
  Windows x64 UI package with `krait bundle --target windows-x64`, a WASI SDK and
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
curl -fsSL https://raw.githubusercontent.com/asikmydeen/krait/main/install.sh | sh
```

Or, from a checkout: `sh install.sh`.

The script:

1.
Detects the operating system and architecture.
2.
Downloads the prebuilt `krait` compiler for this platform from
[GitHub Releases](https://github.com/asikmydeen/krait/releases) (or verifies the
download against `SHA256SUMS` when present).
3.
Installs it to `~/.local/bin/krait` (or `/usr/local/bin/krait` when run as
root), replacing any previous install atomically.
4.
Adds the install directory to `PATH` in your shell profile (`~/.zshrc` for
zsh, `~/.bash_profile` or `~/.bashrc` for bash, `~/.config/fish/config.fish`
for fish, `~/.profile` otherwise) unless the directory is already on `PATH`.
The added block is marked `# Added by the Krait installer`.
5.
Verifies the installed binary with `krait version`.

If no prebuilt binary is published for the platform (or the download fails) and
`cargo` is installed, the script builds Krait from source instead (cloning the
repository into a temporary directory unless `--source-dir` is given).

Options for `install.sh`:

| Option | Meaning |
|---|---|
| `--dir <path>` | Install directory (default: `$KRAIT_INSTALL_DIR`, else `~/.local/bin`, or `/usr/local/bin` as root) |
| `--version <x.y.z>` | Release version to install (default: latest) |
| `--from-source` | Build with `cargo` instead of downloading a binary |
| `--source-dir <dir>` | Build from this checkout (implies `--from-source`) |
| `--base-url <url>` | Download release assets from this base URL instead of GitHub |
| `--target <name>` | Override the detected platform (`linux-x86_64`, `linux-arm64`, `macos-x86_64`, `macos-arm64`) or a Rust target triple |
| `--no-modify-path` | Do not edit your shell profile; print the `export PATH` line instead |
| `-h`, `--help` | Show usage |

Examples:

```sh
curl -fsSL https://raw.githubusercontent.com/asikmydeen/krait/main/install.sh | sh
curl -fsSL https://raw.githubusercontent.com/asikmydeen/krait/main/install.sh | sh -s -- --dir /usr/local/bin
curl -fsSL https://raw.githubusercontent.com/asikmydeen/krait/main/install.sh | sh -s -- --version 0.6.0
sh install.sh --from-source --source-dir .
```

`install.sh` runs under any POSIX `sh` (`dash`, `bash`, `zsh`). The prebuilt Linux
binaries are statically linked (musl), so they run on any Linux distribution,
glibc or musl (including Alpine).

### Windows

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -Command "irm https://raw.githubusercontent.com/asikmydeen/krait/main/install.ps1 | iex"
```

Or, from a checkout:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File install.ps1
```

The script:

1.
Detects the architecture (`x64` or `arm64`).
2.
Downloads `krait-windows-x64.zip` (or `krait-windows-arm64.zip`) from
[GitHub Releases](https://github.com/asikmydeen/krait/releases) and verifies it
against `SHA256SUMS` when present.
3.
Installs `krait.exe` to `%LOCALAPPDATA%\krait\bin` (override with `-Dir` or
`KRAIT_INSTALL_DIR`).
4.
Adds that directory to the **user** `PATH` (and to the current session)
unless it is already there, or `-NoModifyPath` was given.
5.
Verifies the installed binary with `krait version`.

If no prebuilt binary is available (or `-FromSource` is given) and `cargo` is
installed, it builds from source instead.

Parameters for `install.ps1`:

| Parameter | Meaning |
|---|---|
| `-Dir <path>` | Install directory (default: `$env:KRAIT_INSTALL_DIR` or `%LOCALAPPDATA%\krait\bin`) |
| `-Version <x.y.z>` | Release version to install (default: latest) |
| `-FromSource` | Build with `cargo` instead of downloading a binary |
| `-SourceDir <path>` | Build from this checkout (implies `-FromSource`) |
| `-BaseUrl <url>` | Download release assets from this base URL instead of GitHub |
| `-Target <name>` | Override the detected platform (`windows-x64`, `windows-arm64`) or a Rust target triple |
| `-NoModifyPath` | Do not add the install directory to `PATH` |
| `-Help` | Show usage |

Examples:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -Command "irm https://raw.githubusercontent.com/asikmydeen/krait/main/install.ps1 | iex"
powershell -NoProfile -ExecutionPolicy Bypass -File install.ps1 -Dir C:\Tools\krait\bin
powershell -NoProfile -ExecutionPolicy Bypass -File install.ps1 -FromSource -SourceDir .
```

Requires PowerShell 5.1 or PowerShell 7+.

## Release assets and supported targets

Each [release](https://github.com/asikmydeen/krait/releases) publishes one
archive per platform, the installer scripts themselves (`install.sh`, `install.ps1`) and a
`SHA256SUMS` file covering all of them:

| Platform | Archive | Rust target |
|---|---|---|
| Linux x86-64 | `krait-linux-x86_64.tar.gz` | `x86_64-unknown-linux-musl` (static) |
| Linux arm64 | `krait-linux-arm64.tar.gz` | `aarch64-unknown-linux-musl` (static) |
| macOS Intel | `krait-macos-x86_64.tar.gz` | `x86_64-apple-darwin` |
| macOS Apple Silicon (M1/M2/M3/M4/M5) | `krait-macos-arm64.tar.gz` | `aarch64-apple-darwin` |
| Windows x64 | `krait-windows-x64.zip` | `x86_64-pc-windows-msvc` |
| Windows on ARM | `krait-windows-arm64.zip` | `aarch64-pc-windows-msvc` (experimental; falls back to source if no asset is published) |

Archives contain the `krait` binary (`krait.exe` on Windows) and the Apache-2.0 license.
The installers look
for it anywhere inside the extracted archive, so the layout is not significant.

Releases are built by
[`.github/workflows/release.yml`](../.github/workflows/release.yml) when a tag
matching `v*` is pushed:

```sh
git tag v0.6.0
git push origin v0.6.0
```

The workflow builds every target with `cargo build --release --locked`, tries each
binary outside of the repository ([`tests/try.sh`](../tests/try.sh)), packages them,
writes `SHA256SUMS`, and creates (or updates) the GitHub release. Started by hand, with
`gh workflow run release.yml`, it does all of that and publishes nothing.

## Build from source manually

```sh
git clone https://github.com/asikmydeen/krait.git
cd krait
cargo build --release
./target/release/krait version
# optional: install the binary you just built
sh install.sh --source-dir . --dir ~/.local/bin
```

Krait's compiler has no external Rust dependencies, so a stable Rust toolchain
is all that is needed.

## Verify the installation

```sh
krait version     # prints: krait 0.6.0
krait help        # lists every command
```

Open a new terminal first if the installer just changed your `PATH`.

## Uninstall

- **Linux / macOS:** remove the binary (`rm ~/.local/bin/krait`) and delete the
  `# Added by the Krait installer` block from your shell profile.
- **Windows:** remove `%LOCALAPPDATA%\krait\bin\krait.exe` and delete that
  directory from your user `PATH` (System Properties -> Environment
  Variables).
