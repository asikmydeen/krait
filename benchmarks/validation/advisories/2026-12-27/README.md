# Dispatch dependency update

The original 199 public package versions matched 15 distinct package/advisory pairs in
four installed or locked versions. The updated 173 versions matched zero. Both offline
scans used OSV-Scanner 2.8.1 and the same three [database snapshots](../snapshot.json).
The original SBOM and results remain in the parent directory.

| Dispatch dependency | Original | Updated |
|---|---|---|
| Backend npm | Lodash 4.17.21 | 4.18.1, pinned in the manifest and npm lock. The name formatter calls it. |
| Rust calendar | Chrono 0.4.42, maintenance advisory with no fixed version | Jiff 1.1.1 with its `std` feature. Date validation uses its Gregorian civil date parser. The crates.io lock shrank from 42 versions to 17. |
| Python environment | CPython 3.9.6, pip 21.2.4, setuptools 58.0.4 | CPython 3.12.14, pip 26.3.1, no setuptools. The two application requirements and their four transitive dependencies have exact version pins. |

The updated inventory covers 149 npm versions (including the frontend build lock), 17
crates.io versions, and seven installed Python distributions. The Krait compiler's
Cargo lock still has zero external crates. This scan measures published version matches.
Reachability, system libraries and advisories absent from the pinned snapshots remain
outside its coverage. [Updated findings](findings.json) · [Original findings](../findings.json)

On an Apple M5 Pro running macOS 27.3, all eight native Krait tests, five frontend
tests and the HTTP create/restart lifecycle test passed. The 40 API parity cases passed
across Krait, Node and Python. The k6 correctness check completed 24 validated requests
per backend. All seven owned process groups and listeners closed. The existing database,
its sidecar files and the orders fixture retained their original digests. The sample report
returned four accepted orders and USD 94.08. The Lodash example returned `serviceHttp203`.
The earlier throughput numbers used the original dependencies. [Run details](verification.json)

An independent Gregorian model checked both calendar implementations across years 0000
through 0399, six additional boundary years, invalid months and days, and noncanonical
spellings. Each produced the expected month key or rejection for all 187,587 inputs.
Both accepted 148,289 dates and their output digests matched. [Calendar check](calendar_check.py)

## Reproduce

From the compiler root, set `app_project` to the Dispatch example and `k6` to a Grafana
k6 v2.4.0 executable. The Python setup creates a fresh project-local CPython 3.12+
environment. For a checkout with an older venv, move it aside before running setup.

```sh
app_project=../krait-interop-example
app_project=$(cd "$app_project" && pwd)
advisories="$PWD/benchmarks/validation/advisories"
scratch=$(mktemp -d)
(cd "$app_project" && ./dispatch setup && ./dispatch test)
python3.12 -B "$advisories/2026-12-27/calendar_check.py" "$app_project/app"
(cd "$app_project/app" && krait build src/server.kr -o "$scratch/dispatch")
python3.12 -B benchmarks/validation/web/web_probe.py --project "$app_project" \
  --exe "$scratch/dispatch" --k6 "$k6" --phase check --output "$scratch/web/check.json"
python3.12 -B "$advisories/inventory.py" "$app_project" "$PWD" "$scratch/inventory"
cmp "$scratch/inventory/public.cdx.json" "$advisories/2026-12-27/public.cdx.json"
python3.12 -B "$advisories/replay_advisories.py" --cache "$scratch/osv-cache"
python3.12 -B "$advisories/replay_advisories.py" --cache "$scratch/osv-cache" \
  --evidence "$advisories/2026-12-27"
```

The replay adapter downloads missing scanner and database files on macOS arm64 and verifies
their hashes before scanning offline. A populated cache replays without network access.
