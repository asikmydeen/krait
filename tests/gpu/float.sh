#!/bin/sh
# Run from the repository root. --metal requires an accessible Apple GPU.
set -eu
compiler=$1
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
"$compiler" build tests/gpu/float.snru -o "$tmp/cpu"
"$tmp/cpu" > "$tmp/want"
"$compiler" build tests/gpu/float.snru --gpu tree,pair,series,divide,scale,residue -o "$tmp/gpu"
for mode in off host auto metal; do
    SAANRU_GPU=$mode SAANRU_GPU_FIRST=4 SAANRU_GPU_REPORT=1 "$tmp/gpu" > "$tmp/got" 2> "$tmp/$mode"
    diff -u "$tmp/want" "$tmp/got"
done
test "$(grep -c 'done by the host' "$tmp/host")" -eq 10
if [ "${2:-}" = --metal ]; then
    for mode in auto metal; do
        grep -q 'tree: done by the GPU' "$tmp/$mode"
    done
    test "$(grep -c 'done by the GPU' "$tmp/metal")" -eq 5
    test "$(grep -c 'needs CPU floating point' "$tmp/metal")" -eq 5
fi
