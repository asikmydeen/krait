#!/bin/sh
# benchmarks/gpu/run.sh [saanru]: times recursion on the CPU and the GPU.
set -e
saanru=${1:-target/release/saanru}
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
here=$(dirname "$0")/recursion.snru
"$saanru" build "$here" -o "$dir/serial" >/dev/null
"$saanru" build "$here" --parallel -o "$dir/parallel" >/dev/null
"$saanru" build "$here" --gpu fib,queens,trees,longest -o "$dir/gpu" >/dev/null
for how in serial parallel gpu; do echo "== $how"; "$dir/$how"; done
