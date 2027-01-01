#!/bin/sh
# Run after building Saanru. GPU hardware is required only for explicit device tests.
set -eu
cd "$(dirname "$0")/../.."
bin=${1:-target/release/saanru}
if [ "$#" -gt 0 ]; then shift; fi
sh tests/gpu/float.sh "$bin" "$@"
python3 -B tests/gpu/collection_inputs.py "$bin" "$@"
python3 -B tests/refinements/check.py "$bin"
python3 -B tests/compute/locals.py "$bin" "$@"
python3 -B tests/laws/check.py "$bin"
python3 -B tests/agent_edits/check.py "$bin"
python3 -B tests/agent_edits/api.py "$bin"
python3 -B tests/schema/check.py "$bin"
python3 -B tests/agent_edits/repair.py "$bin"
python3 -B tests/locks/check.py "$bin"
python3 -B tests/compute_evidence/test_replay.py "$bin"
python3 -B tests/compute/check.py "$bin" "$@"
python3 -B tests/compute/wasm.py "$bin"
python3 -B tests/compute/recursive.py "$bin" "$@"
python3 -B tests/compute/branches.py "$bin" "$@"
python3 -B tests/compute/fuzz.py "$bin" "$@"
sh tests/compute_hosts/run.sh "$bin"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
"${CC:-cc}" -std=c11 -pthread -O3 tests/cpu_pool/test.c -o "$tmp/pool"
"$tmp/pool"
"${CC:-cc}" -std=c11 -pthread -O3 tests/cpu_pool/fork.c -o "$tmp/fork"
"$tmp/fork"
"${CC:-cc}" -std=c11 -pthread -shared -fPIC runtime/cpu/pool.c -o "$tmp/pool.so"
python3 -B tests/cpu_pool/foreign.py "$tmp/pool.so"
for arg do
    if [ "$arg" = --metal ]; then
        sh tests/metal_runtime/run.sh
        python3 -B tests/compute/resident.py "$bin"
    fi
done
