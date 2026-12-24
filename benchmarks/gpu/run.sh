#!/bin/sh
# benchmarks/gpu/run.sh [krait]: times recursion on the CPU and the GPU.
set -e
krait=${1:-target/release/krait}
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
here=$(dirname "$0")/recursion.kr
"$krait" build "$here" -o "$dir/serial" >/dev/null
"$krait" build "$here" --parallel -o "$dir/parallel" >/dev/null
"$krait" build "$here" --gpu fib,queens,trees,longest -o "$dir/gpu" >/dev/null
for how in serial parallel gpu; do echo "== $how"; "$dir/$how"; done
