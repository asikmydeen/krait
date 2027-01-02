#!/bin/sh
set -eu

if [ "$#" -ne 1 ]; then
    echo 'Usage: tools/build-site.sh output-directory' >&2
    exit 2
fi

root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
mkdir -p -- "$1"
output=$(CDPATH= cd -- "$1" && pwd)
stage=$(mktemp -d "${TMPDIR:-/tmp}/saanru-site.XXXXXX")
trap 'rm -rf -- "$stage"' EXIT
cd "$root"

cargo build --release --locked
saanru=${CARGO_TARGET_DIR:-target}/release/saanru
mkdir -p "$stage/try/assets"
cp -R website/assets website/data website/examples "$stage/"
cp website/styles.css website/main.js website/proof-field.js "$stage/"
cp runtime/web.js "$stage/wasi.js"
cp website/try/*.css website/try/playground.js "$stage/try/"
cat runtime/web.js website/try/worker.js > "$stage/try/worker.js"

"$saanru" run --interp website/src/main.snru > "$stage/index.html"
"$saanru" run --interp website/try/page.snru > "$stage/try/index.html"
"$saanru" build website/src/behavior.snru --target wasm32-wasip1 \
    --cc-flags '-Wl,--strip-all' -o "$stage/behavior.wasm"
if [ -n "${WASI_SDK_PATH:-}" ]; then
    export SAANRU_WASM_CC="$WASI_SDK_PATH/bin/clang"
    export SAANRU_WASM_LD="$WASI_SDK_PATH/bin/wasm-ld"
fi
"$saanru" compute website/src/trace.snru --map trace --emit-wasm -o "$stage/trace.wasm"
tools/build-playground.sh "$stage/try/assets"
cp -R "$stage/." "$output/"
printf 'Built Saanru website at %s\n' "$output"
