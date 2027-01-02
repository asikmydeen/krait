#!/bin/sh
set -eu

if [ "$#" -gt 1 ]; then
    echo 'Usage: tools/build-playground.sh [output-directory]' >&2
    exit 2
fi

root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
output=${1:-"$root/website/try/assets"}
mkdir -p -- "$output"
output=$(CDPATH= cd -- "$output" && pwd)
cd "$root"

version=$(sed -n 's/^version = "\([0-9A-Za-z.+-]*\)"$/\1/p' Cargo.toml)
test -n "$version"
target=wasm32-wasip1
build=${CARGO_TARGET_DIR:-target}

# Keep this linear-memory stack large enough to leave the interpreter's guard room.
cargo rustc --offline --locked --release --target "$target" --target-dir "$build" --bin saanru -- \
    -C strip=symbols -C link-arg=-zstack-size=8388608 -C link-arg=--max-memory=134217728

module="$build/$target/release/saanru.wasm"
if command -v sha256sum >/dev/null 2>&1; then
    digest=$(sha256sum < "$module")
else
    digest=$(shasum -a 256 < "$module")
fi
hash=$(printf '%.12s' "$digest")
name="saanru-$version-$hash.wasm"

staging=$(mktemp -d "$output/.build.XXXXXX")
trap 'rm -rf -- "$staging"' EXIT
cp "$module" "$staging/$name"
printf '{"version":"%s","wasm":"%s"}\n' "$version" "$name" > "$staging/compiler.json"
mv -f -- "$staging/$name" "$output/$name"
mv -f -- "$staging/compiler.json" "$output/compiler.json"
printf 'Built %s\n' "$output/$name"
