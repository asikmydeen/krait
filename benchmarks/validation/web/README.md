# Dispatch HTTP validation with Grafana k6

The [2026-12-27 follow-up](2026-12-27/README.md) reruns the same workload on the
upgraded Dispatch dependencies and integrated release build.

This exercise uses the installed copy of the Dispatch full-stack project in
`/Users/ammydeen/projects/krait-interop-example`. The main compiler's web and SQLite benchmarks
have Node baselines; Dispatch supplies matching Krait, Node and Python implementations plus
a shared React build and Pydantic, Chrono, decimal.js and SQLite integration. The application is a
separate sibling project without a Git revision. Raw output records hashes of its key sources.

The functional check invokes the project's `benchmarks/parity.py` on three private, empty databases.
It compares 40 order API cases and the served HTML, JavaScript and CSS against fixture files.
The separate Grafana k6 workload uses ordinary order detail reads from the project's 1,000-order
fixture. Every completed request checks HTTP status, protocol and content type, then all fields
of the order and its three dated history events against a constructed oracle. Eight closed-loop
virtual users issue sequential HTTP/1.1 GETs with keep-alive, identity encoding and no redirects.
All engines receive requests from the same per-VU ID sequence, cycling over the same fixture.
Each timed trial uses a newly started application and copied database, 24 untimed warm-up
requests, then a separate k6 process with eight new connections for a three-second window.
The driver verifies exactly eight connections with nonzero socket-connect time in each process.
Each engine runs once in each of the three positions. The rate uses the k6 request count and
elapsed run time. The p95 covers request send/wait/receive. The driver checks zero HTTP
failures, all body validations, eight established connections, and counts unchanged in SQLite.

This measures one read endpoint on one machine. It does not time browser rendering, asset
transfers, list queries, writes, disk durability, proof checking or server startup.
By endpoint design the measured Krait read calls the Python SQLite bridge; Rust date
validation and npm price calculations are exercised by parity writes outside timed windows.
Latency statistics are medians of per-trial percentiles. Server, database and k6 share
the same machine, and only one application carries timed traffic at a time.

## Results on this Mac

Current Krait main `cf101a7`, Node 24.22.2 and Python 3.9.6 on an 18-core Apple M5 Pro,
macOS 27.3. Python's SQLite was 3.54.0 and Node's was 3.53.4. All 40 API cases passed on
all backends, and all 39,136 timed reads returned the expected values. Each trial used eight
connections and all 17 process groups and loopback listeners were confirmed closed. Host
load averaged around 11 just before the runs; the machine was shared. Values below are the
medians of three 3-second trials each.

| Backend | Requests/s | Trial range, requests/s | p95 ms | p99 ms |
|---|---:|---:|---:|---:|
| Krait | 1,332 | 1,260–1,366 | 9.28 | 13.46 |
| Node | 808 | 589–847 | 17.64 | 22.67 |
| Python | 2,241 | 2,124–2,457 | 5.13 | 5.94 |

## Reproduce on this Mac

Run `sh replay_dispatch.sh /path/to/prepared/dispatch/project /absolute/path/to/release/krait`
from the extracted bundle on macOS arm64. The script verifies the example manifest, makes a
temporary copy, builds the app, runs parity, runs the rotated k6 trials, and prints the evidence
directory. The fully expanded commands follow.

Use the release Krait you wish to check by setting `KRAIT` to its absolute path.
Use a prepared, trusted Dispatch example with all dependencies installed and `web/dist`
built. Use `snapshot_dispatch.py` and `dispatch-source-sha256.json` to check the exact
44 source, dependency-declaration and built-asset files from this run. Before entering the new temporary directory set `DRIVERS` to the directory of
`web_probe.py` and `web_probe.js`. The k6 release asset and integrity digest below are
specific to macOS arm64. The initial build uses the user's already-populated Cargo cache
in offline mode. No demo database or existing server process is used.

```sh
KRAIT=/Users/ammydeen/projects/krait/target/release/krait
DISPATCH=/Users/ammydeen/projects/krait-interop-example
DRIVERS=/absolute/path/to/saved/drivers
scratch=$(mktemp -d -t krait-web-repeat)
cd "$scratch"
cp "$DRIVERS"/web_probe.py "$DRIVERS"/web_probe.js "$DRIVERS"/snapshot_dispatch.py "$DRIVERS"/dispatch-source-sha256.json .
python3 -B snapshot_dispatch.py "$DISPATCH" --verify dispatch-source-sha256.json
mkdir -p dispatch/web
rsync -a --exclude data --exclude interop-demo --exclude target "$DISPATCH"/app dispatch/
rsync -a "$DISPATCH"/benchmarks "$DISPATCH"/labels dispatch/
rsync -a "$DISPATCH"/web/dist dispatch/web/
curl -fLsS -o k6.zip https://github.com/grafana/k6/releases/download/v2.4.0/k6-v2.4.0-macos-arm64.zip
echo '5715745adf4e5ebc92965b26b7785e54e685a370466448cb587b383330a24f20  k6.zip' | shasum -a 256 --check
unzip -q k6.zip
(cd dispatch/app && KRAIT_CACHE="$scratch"/cache CARGO_NET_OFFLINE=true "$KRAIT" build src/server.kr -o "$scratch"/dispatch-bin)
python3 -B web_probe.py --project dispatch --exe ./dispatch-bin --k6 ./k6-v2.4.0-macos-arm64/k6 --phase check --output check.json
python3 -B web_probe.py --project dispatch --exe ./dispatch-bin --k6 ./k6-v2.4.0-macos-arm64/k6 --phase measure --output measure.json
```

`check.json` and `measure.json` record the child group and port of every private listener,
whether it was owned by the child group and bound to loopback during use (enforced by the
runner), and whether the process group and listener had both gone away afterwards. Each trial
refers to its raw Grafana k6 output in the same directory.

[Grafana k6 v2.4.0](https://github.com/grafana/k6/releases/tag/v2.4.0) ·
[Constant VUs](https://grafana.com/docs/k6/latest/using-k6/scenarios/executors/constant-vus/) ·
[HTTP request metrics](https://grafana.com/docs/k6/latest/using-k6/metrics/reference/)
