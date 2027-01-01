#!/bin/sh
set -eu
cd "$(dirname "$0")/../.."
tmp=$(mktemp -d)
trap 'rm -f "$tmp/map" "$tmp/instrumented"; rmdir "$tmp"' EXIT
set -- -O2 -Wall -Wextra -Werror -fobjc-arc -framework Foundation -framework Metal
clang "$@" runtime/metal/saanru_metal.m tests/metal_runtime/map.c -o "$tmp/map"
clang "$@" -DSAANRU_COMPUTE_METAL_TEST -DSAANRU_COMPUTE_RESIDENT_LIMIT=257 -x objective-c tests/metal_runtime/map.c -o "$tmp/instrumented"
"$tmp/map"
"$tmp/instrumented"
