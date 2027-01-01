#!/bin/sh
# Replay from a prepared example with locally installed dependencies and built React assets.
set -eu
if [ "$#" -lt 2 ] || [ "$#" -gt 4 ]; then
    echo "usage: sh replay_dispatch.sh /absolute/path/to/dispatch/project /absolute/path/to/release/saanru [fixture-directory [--original-sqlite-settings]]" >&2
    exit 2
fi
DISPATCH=$(cd "$1" && pwd)
SAANRU=$2
DRIVERS=$(CDPATH= cd "$(dirname "$0")" && pwd)
FIXTURE=$(CDPATH= cd "${3:-$DRIVERS}" && pwd)
if [ "$#" -eq 4 ] && [ "$4" != "--original-sqlite-settings" ]; then
    echo "unknown replay option: $4" >&2
    exit 2
fi
scratch=$(mktemp -d -t saanru-web-repeat)
if [ ! -x "$SAANRU" ] || [ "$(uname -s)" != Darwin ] || [ "$(uname -m)" != arm64 ]; then
    echo "This replay needs macOS arm64 and an absolute path to an executable Saanru compiler." >&2
    exit 2
fi
echo "Evidence directory: $scratch"
cd "$scratch"
python3 -B "$DRIVERS/snapshot_dispatch.py" "$DISPATCH" --verify "$FIXTURE/dispatch-source-sha256.json"
mkdir -p dispatch/web
rsync -a --exclude data --exclude interop-demo --exclude target "$DISPATCH"/app dispatch/
rsync -a "$DISPATCH"/benchmarks "$DISPATCH"/labels dispatch/
rsync -a "$DISPATCH"/web/dist "$DISPATCH"/web/package.json "$DISPATCH"/web/package-lock.json dispatch/web/
if [ "$#" -eq 4 ]; then
    (cd dispatch && patch -p1 < "$FIXTURE/sqlite-settings.patch")
    python3 -B "$DRIVERS/snapshot_dispatch.py" dispatch --verify "$FIXTURE/controlled-source-sha256.json"
fi
curl -fLsS -o k6.zip https://github.com/grafana/k6/releases/download/v2.4.0/k6-v2.4.0-macos-arm64.zip
echo '5715745adf4e5ebc92965b26b7785e54e685a370466448cb587b383330a24f20  k6.zip' | shasum -a 256 --check
unzip -q k6.zip
(cd dispatch/app && SAANRU_CACHE="$scratch/cache" CARGO_NET_OFFLINE=true "$SAANRU" build src/server.snru -o "$scratch/dispatch-bin")
for phase in check measure; do
    python3 -B "$DRIVERS/web_probe.py" --project dispatch --exe "$scratch/dispatch-bin" --k6 "$scratch/k6-v2.4.0-macos-arm64/k6" --phase "$phase" --output "$scratch/$phase.json"
done
