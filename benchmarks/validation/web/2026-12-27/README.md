# Dispatch order reads after the dependency and compiler updates

Each backend answered the same HTTP/1.1 order-detail requests on a private 1,000-order,
3,000-event SQLite fixture. Grafana k6 v2.4.0 used eight concurrent keep-alive clients,
24 warmup requests and one three-second measurement window for each trial. Engine order
rotated across three trials per backend. The driver verified status, protocol, content
type and the complete order and event payload of every timed response.

## Updated application

The updated Krait and Python applications use Python 3.12.14 with SQLite 3.53.1. Node
24.22.2 uses SQLite 3.53.4. The unchanged benchmark driver matched Node's connection
settings to the installed CPython defaults, including WAL, `synchronous=2` and
`checkpoint_fullfsync=0`. The integrated Krait release binary and the updated Dispatch
files are identified by digest. [Build provenance](build-provenance.json) · [Fixture hashes](dispatch-source-sha256.json)

| Backend | Median requests/s | Trial range, requests/s | Median p95, ms | Median p99, ms | Validated timed reads |
|---|---:|---:|---:|---:|---:|
| Krait | 354.7 | 329.3–595.0 | 28.35 | 31.76 | 3,858 |
| Node | 536.3 | 364.7–561.1 | 26.52 | 34.43 | 4,412 |
| Python | 1,645.4 | 1,604.3–1,653.2 | 7.17 | 8.70 | 14,724 |

All 22,994 timed requests and the 40 three-backend API parity cases passed. The one-minute
load average rose from 20.2 to 22.4 during measurement on this shared 18-core Apple M5
Pro running macOS 27.3. [Parity and smoke checks](check.json) · [All nine timed trials and raw files](measure.json)

## Control with the original SQLite settings

The December 26 benchmark used `synchronous=1` and `checkpoint_fullfsync=1`.
In a second private copy, two explicit PRAGMAs per SQLite connection gave the installed
Krait and Python implementations those settings. The Python settings query supplied the
same values to the Node server through its existing benchmark options. The remaining
reported PRAGMAs, application logic, k6 driver, connection count and run order were the
same. The additional per-connection calls and the different SQLite build affect comparison
with the original benchmark. [Exact benchmark-only patch](sqlite-settings.patch) · [Controlled fixture hashes](controlled-source-sha256.json)

| Backend | Median requests/s | Trial range, requests/s | Median p95, ms | Median p99, ms | Validated timed reads |
|---|---:|---:|---:|---:|---:|
| Krait | 402.9 | 400.2–440.7 | 25.64 | 32.49 | 3,758 |
| Node | 462.1 | 432.8–502.8 | 30.24 | 37.80 | 4,215 |
| Python | 1,395.7 | 1,390.1–1,790.1 | 8.02 | 13.48 | 13,745 |

All 21,718 timed requests and the 40 API parity cases passed. The one-minute host load
average ranged from 22.8 at the start to 32.5 at completion. The short runs, shared host
and changed software prevent attributing rate changes to the compiler or SQLite settings.
The timed endpoint reads through Python's SQLite bridge in Krait. Rust date validation
and npm pricing run in the untimed parity suite. The measurements cover this endpoint and
request mix. [Parity and smoke checks](sqlite-control/check.json) · [All nine timed trials and raw files](sqlite-control/measure.json)

Both passes used copied project files and temporary databases. The harness verified its
loopback endpoints and process groups during each trial. All 34 groups and listeners were
rechecked after the runs. The existing Dispatch database, its WAL and shared-memory files,
and `orders.json` matched their pre-run hashes.

## Reproduce

From the compiler root, set `DISPATCH` to the absolute path of the prepared upgraded
example and `KRAIT` to the absolute path of the integrated release executable. The replay
uses the pinned macOS arm64 k6 distribution, a populated Cargo dependency cache, the
built frontend and the example's installed project Python environment. It checks the
fixture hashes, creates a private copy and prints the directory containing the new results.
The fourth argument applies the recorded SQLite patch only inside that temporary copy.

```sh
web=benchmarks/validation/web
sh "$web/replay_dispatch.sh" "$DISPATCH" "$KRAIT" "$web/2026-12-27"
sh "$web/replay_dispatch.sh" "$DISPATCH" "$KRAIT" "$web/2026-12-27" --original-sqlite-settings
```
