#!/bin/sh
# Saanru installer for Linux and macOS.
#
#   curl -fsSL https://raw.githubusercontent.com/asikmydeen/saanru/main/install.sh | sh
#
# Downloads the prebuilt `saanru` compiler for this platform from GitHub
# Releases into $HOME/.local/bin (override with --dir or SAANRU_INSTALL_DIR),
# adds that directory to PATH in your shell profile, and verifies the
# download's SHA-256.
# If no prebuilt binary is available (or --from-source is given) it builds
# the compiler with cargo instead.
#
# Options:
#   --dir <path>        install directory (default: $SAANRU_INSTALL_DIR, or ~/.local/bin; /usr/local/bin when run as root)
#   --version <x.y.z>   release version to install (default: latest)
#   --from-source       build with cargo instead of downloading a binary
#   --source-dir <dir>  build from this checkout (implies --from-source)
#   --base-url <url>    download release assets from this URL instead of GitHub
#   --target <name>     override the detected platform (linux-x86_64, linux-arm64, macos-x86_64, macos-arm64, or a Rust triple)
#   --no-modify-path    do not add the install directory to PATH in your shell profile
#   -h, --help           show this help
set -eu

REPO="${SAANRU_REPO:-asikmydeen/saanru}"
REPO_URL="${SAANRU_REPO_URL:-https://github.com/$REPO}"
INSTALL_DIR="${SAANRU_INSTALL_DIR:-}"
VERSION="${SAANRU_VERSION:-}"
BASE_URL="${SAANRU_BASE_URL:-}"
TARGET=""
FROM_SOURCE=0
MODIFY_PATH=1
SOURCE_DIR="${SAANRU_SOURCE_DIR:-}"

usage() {
    cat <<'EOF'
Saanru installer for Linux and macOS

usage: install.sh [options]

  --dir <path>        install directory (default: $SAANRU_INSTALL_DIR, or
                        ~/.local/bin; /usr/local/bin when run as root)
  --version <x.y.z>   release version to install (default: latest)
  --from-source       build with cargo instead of downloading a binary
  --source-dir <dir>  build from this checkout (implies --from-source)
  --base-url <url>    download release assets from this URL instead of GitHub
  --target <name>     override the detected platform (linux-x86_64, linux-arm64,
                        macos-x86_64, macos-arm64) or a Rust target triple
  --no-modify-path    do not add the install directory to PATH in your shell profile
  -h, --help           show this help

Examples:
  curl -fsSL https://raw.githubusercontent.com/asikmydeen/saanru/main/install.sh | sh
  curl -fsSL https://raw.githubusercontent.com/asikmydeen/saanru/main/install.sh | sh -s -- --dir /usr/local/bin
  ./install.sh --from-source --dir ~/.local/bin
EOF
}

die() {
    echo "saanru install: error: $*" >&2
    exit 1
}

need_value() {
    [ "$#" -ge 2 ] || die "$1 needs a value"
}

while [ "$#" -gt 0 ]; do
    case "$1" in
        --dir)
            need_value "$@"
            INSTALL_DIR="$2"
            shift 2
            ;;
        --dir=*)
            INSTALL_DIR="${1#--dir=}"
            shift
            ;;
        --version)
            need_value "$@"
            VERSION="${2#v}"
            shift 2
            ;;
        --version=*)
            VERSION="${1#--version=}"
            VERSION="${VERSION#v}"
            shift
            ;;
        --from-source)
            FROM_SOURCE=1
            shift
            ;;
        --source-dir)
            need_value "$@"
            SOURCE_DIR="$2"
            FROM_SOURCE=1
            shift 2
            ;;
        --source-dir=*)
            SOURCE_DIR="${1#--source-dir=}"
            FROM_SOURCE=1
            shift
            ;;
        --base-url)
            need_value "$@"
            BASE_URL="$2"
            shift 2
            ;;
        --base-url=*)
            BASE_URL="${1#--base-url=}"
            shift
            ;;
        --target)
            need_value "$@"
            TARGET="$2"
            shift 2
            ;;
        --target=*)
            TARGET="${1#--target=}"
            shift
            ;;
        --no-modify-path)
            MODIFY_PATH=0
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            die "unknown argument: $1 (try --help)"
            ;;
    esac
done

if [ "$VERSION" = "latest" ]; then
    VERSION=""
fi

if [ -z "$INSTALL_DIR" ]; then
    if [ "$(id -u)" = "0" ] && [ -d /usr/local/bin ] && [ -w /usr/local/bin ]; then
        INSTALL_DIR="/usr/local/bin"
    else
        INSTALL_DIR="$HOME/.local/bin"
    fi
fi
case "$INSTALL_DIR" in
    "~") INSTALL_DIR="$HOME" ;;
    \~/*) INSTALL_DIR="$HOME/${INSTALL_DIR#\~/}" ;;
    /*) ;;
    *) INSTALL_DIR="$(pwd)/$INSTALL_DIR" ;;
esac

# --- Platform detection ---------------------------------------------------
if [ -z "$TARGET" ]; then
    os="$(uname -s)"
    arch="$(uname -m)"
    case "$os" in
        Darwin) os_part="macos" ;;
        Linux) os_part="linux" ;;
        MINGW*|MSYS*|CYGWIN*) die "Windows detected: use install.ps1 (PowerShell) instead" ;;
        *) die "unsupported operating system: $os (supported: Linux, macOS)" ;;
    esac
    case "$arch" in
        x86_64|amd64) arch_part="x86_64" ;;
        arm64|aarch64) arch_part="arm64" ;;
        *) die "unsupported architecture: $arch (supported: x86_64, arm64/aarch64)" ;;
    esac
    TARGET="$os_part-$arch_part"
fi

case "$TARGET" in
    *windows*)
        die "Windows target $TARGET: use install.ps1 (PowerShell) instead"
        ;;
    # Short platform names and Rust target triples are both accepted.
    linux-x86_64|x86_64-unknown-linux-gnu|x86_64-unknown-linux-musl)
        PLATFORM="linux-x86_64"
        ;;
    linux-arm64|aarch64-unknown-linux-gnu|aarch64-unknown-linux-musl)
        PLATFORM="linux-arm64"
        ;;
    macos-x86_64|x86_64-apple-darwin)
        PLATFORM="macos-x86_64"
        ;;
    macos-arm64|aarch64-apple-darwin)
        PLATFORM="macos-arm64"
        ;;
    *)
        die "unsupported target: $TARGET (supported: linux-x86_64, linux-arm64, macos-x86_64, macos-arm64; Rust triples such as aarch64-apple-darwin are accepted too)"
        ;;
esac

WORK="$(mktemp -d "${TMPDIR:-/tmp}/saanru-install.XXXXXX")"
staged_binary=""
cleanup() {
    if [ -n "$staged_binary" ]; then
        rm -f "$staged_binary"
    fi
    rm -rf "$WORK"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM

ARCHIVE="saanru-$PLATFORM.tar.gz"

download() {
    # download <url> <dest>: exit status 0 on success.
    if command -v curl >/dev/null 2>&1; then
        curl -fsSL "$1" -o "$2" 2>/dev/null
    elif command -v wget >/dev/null 2>&1; then
        wget -q -O "$2" "$1"
    else
        die "need curl or wget to download"
    fi
}

sha256_of() {
    if command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$1" | awk '{print $1}'
    elif command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | awk '{print $1}'
    else
        echo ""
    fi
}

verify_checksum() {
    file="$1"
    sums="$2"
    name="$3"
    if [ ! -s "$sums" ]; then
        echo "saanru install: warning: SHA256SUMS not available; skipping checksum verification" >&2
        return 0
    fi
    expected="$(awk -v n="$name" '{ f = $2; sub(/^\*/, "", f); if (f == n) { print tolower($1); exit } }' "$sums")"
    if [ -z "$expected" ]; then
        echo "saanru install: warning: $name not listed in SHA256SUMS; skipping checksum verification" >&2
        return 0
    fi
    actual="$(sha256_of "$file")"
    if [ -z "$actual" ]; then
        echo "saanru install: warning: no sha256 tool found (shasum/sha256sum); skipping checksum verification" >&2
        return 0
    fi
    if [ "$expected" != "$actual" ]; then
        die "checksum mismatch for $name (expected $expected, got $actual)"
    fi
    echo "==> Checksum verified ($name)"
}

install_binary() {
    src="$1"
    [ -f "$src" ] || die "no saanru binary was produced"
    mkdir -p "$INSTALL_DIR" || die "cannot create install directory $INSTALL_DIR"
    dest="$INSTALL_DIR/saanru"
    [ ! -d "$dest" ] || die "cannot replace directory $dest"
    staged_binary="$(mktemp "$INSTALL_DIR/.saanru-install.XXXXXX")" || die "cannot stage a binary in $INSTALL_DIR"
    cp "$src" "$staged_binary" || die "cannot write to $INSTALL_DIR"
    chmod 755 "$staged_binary" || die "cannot make the staged compiler executable"
    installed_version="$("$staged_binary" version)" || die "cannot run the staged compiler for $PLATFORM"
    case "$installed_version" in
        "saanru "?*) ;;
        *) die "the staged compiler for $PLATFORM did not report a Saanru version" ;;
    esac
    mv -f "$staged_binary" "$dest" || die "cannot install into $INSTALL_DIR"
    staged_binary=""
    echo "==> Installed $installed_version to $dest"
    ensure_on_path
}

path_hint() {
    echo ""
    echo "Note: $INSTALL_DIR is not on your PATH. Add this line to your shell profile:"
    echo "  $1"
}

ensure_on_path() {
    case ":$PATH:" in
        *":$INSTALL_DIR:"*) return 0 ;;
    esac
    shell_name="$(basename "${SHELL:-sh}")"
    export_line="export PATH=\"$INSTALL_DIR:\$PATH\""
    fish_line="fish_add_path \"$INSTALL_DIR\""
    line="$export_line"
    rc=""
    case "$shell_name" in
        zsh) rc="$HOME/.zshrc" ;;
        bash)
            if [ "$(uname -s)" = "Darwin" ]; then
                if [ -f "$HOME/.bash_profile" ]; then
                    rc="$HOME/.bash_profile"
                elif [ -f "$HOME/.bashrc" ]; then
                    rc="$HOME/.bashrc"
                else
                    rc="$HOME/.bash_profile"
                fi
            else
                if [ -f "$HOME/.bashrc" ]; then
                    rc="$HOME/.bashrc"
                else
                    rc="$HOME/.profile"
                fi
            fi
            ;;
        fish)
            rc="${XDG_CONFIG_HOME:-$HOME/.config}/fish/config.fish"
            line="$fish_line"
            ;;
        *) rc="$HOME/.profile" ;;
    esac
    if [ "$MODIFY_PATH" -ne 1 ]; then
        path_hint "$line"
        return 0
    fi
    if [ -f "$rc" ] && grep -Fq "$line" "$rc" 2>/dev/null; then
        echo "==> $INSTALL_DIR is already added to PATH in $rc"
        echo "    Open a new terminal to use saanru."
        return 0
    fi
    if mkdir -p "$(dirname "$rc")" 2>/dev/null &&
        printf '\n# Added by the Saanru installer\n%s\n' "$line" >>"$rc" 2>/dev/null; then
        echo "==> Added $INSTALL_DIR to PATH in $rc"
        echo "    Open a new terminal (or run: . \"$rc\") to use saanru."
    else
        path_hint "$line"
    fi
}

build_from_source() {
    if ! command -v cargo >/dev/null 2>&1; then
        die "cargo not found; install Rust from https://rustup.rs and retry, or wait for a prebuilt release"
    fi
    src="$SOURCE_DIR"
    if [ -z "$src" ]; then
        if ! command -v git >/dev/null 2>&1; then
            die "git not found; install git or pass --source-dir <path to a saanru checkout>"
        fi
        src="$WORK/src"
        echo "==> Cloning $REPO_URL"
        if [ -n "$VERSION" ]; then
            git clone --depth 1 --branch "v$VERSION" "$REPO_URL.git" "$src" >/dev/null 2>&1 ||
                die "cannot clone $REPO_URL at v$VERSION"
        else
            git clone --depth 1 "$REPO_URL.git" "$src" >/dev/null 2>&1 ||
                die "cannot clone $REPO_URL"
        fi
    fi
    [ -f "$src/Cargo.toml" ] || die "$src is not a Saanru source checkout (no Cargo.toml)"
    echo "==> Building saanru from source with cargo (this can take a minute)"
    cargo build --release --manifest-path "$src/Cargo.toml" >&2 ||
        die "cargo build failed"
    install_binary "$src/target/release/saanru"
}

if [ "$FROM_SOURCE" -eq 0 ]; then
    if [ -n "$BASE_URL" ]; then
        base="${BASE_URL%/}"
        asset_url="$base/$ARCHIVE"
        sums_url="$base/SHA256SUMS"
    elif [ -n "$VERSION" ]; then
        asset_url="$REPO_URL/releases/download/v$VERSION/$ARCHIVE"
        sums_url="$REPO_URL/releases/download/v$VERSION/SHA256SUMS"
    else
        asset_url="$REPO_URL/releases/latest/download/$ARCHIVE"
        sums_url="$REPO_URL/releases/latest/download/SHA256SUMS"
    fi

    echo "==> Downloading $asset_url"
    if download "$asset_url" "$WORK/$ARCHIVE"; then
        download "$sums_url" "$WORK/SHA256SUMS" || true
        verify_checksum "$WORK/$ARCHIVE" "$WORK/SHA256SUMS" "$ARCHIVE"
        mkdir -p "$WORK/extract"
        tar -xzf "$WORK/$ARCHIVE" -C "$WORK/extract" || die "cannot extract $ARCHIVE"
        built="$(find "$WORK/extract" -type f -name saanru 2>/dev/null | head -n 1)"
        install_binary "$built"
        exit 0
    fi

    if command -v cargo >/dev/null 2>&1; then
        echo "==> No prebuilt binary for $PLATFORM at $asset_url; building from source instead" >&2
        FROM_SOURCE=1
    else
        die "could not download $asset_url, and cargo is not installed; install Rust from https://rustup.rs or try again once a release is published"
    fi
fi

build_from_source
