# Dispatch public dependency advisories

The [2026-12-27 dependency update](2026-12-27/README.md) reran this snapshot after the
Dispatch example changed its npm, Cargo and Python packages.

OSV-Scanner 2.8.1 (OSV-SCALIBR 0.5.4) scanned a local CycloneDX inventory offline on
2026-12-26 UTC. Only whole, public OSV ecosystem databases and the public scanner binary
were fetched for the scan. The standalone SBOM contains only public names and versions.
The collector checked npm registry origins and integrity fields, crates.io registry origins and
checksums, and the local Python environment against a public distribution allowlist.

| Source | Distinct package versions | Versions with a match | Distinct package/advisory pairs |
|---|---:|---:|---:|
| Dispatch backend npm lock | 2 | 1 | 2 |
| React frontend npm lock including build, dev and optional targets | 147 | 0 | 0 |
| Cargo.lock entries from crates.io, including target-specific dependencies | 42 | 1 | 1 maintenance notice |
| Installed Python dependencies including the 2 direct requirements | 6 | 0 | 0 |
| Installed Python package management tools | 2 | 2 | 12 |
| Total | 199 | 4 | 15 |
| Krait 0.2.3 compiler Cargo.lock, third-party crates | 0 | — | — |

Lodash 4.17.21 in the backend npm lock matches GHSA-r5fr-rjxr-66jc (fixed in 4.18.0)
and GHSA-xxjr-mmjv-4gpg (fixed in 4.17.23). Chrono 0.4.42 matches the unmaintained-crate
notice RUSTSEC-2026-0543, which lists no fixed version. The installed Python 3.9.6 environment
contains pip 21.2.4 (seven distinct advisories) and setuptools 58.0.4 (five).
The highest first-fixed versions among those advisories are pip 26.2.0 and setuptools 84.1.0.
The published wheel metadata for each of those versions requires Python >=3.10, so bringing
the environment up to those versions entails a Python upgrade. Compatibility remains untested.
The named packages' upstream advisory IDs and individual listed fixes are in `findings.json`.

This is a version inventory. Occurrence in a lockfile includes packages that may never ship
or run on this target. The local virtual environment supplies concrete Python versions for this
machine: requirements.txt pins two direct packages and omits the complete transitive lock.
Project code, local packages, executables and system libraries (including Node, CPython,
SQLite, the Krait compiler and OS packages), other projects such as Gridshift, reachability,
and advisories missing from these datasets are outside coverage.

## Reproduce

Python 3.11+ and macOS arm64 are required by the replay adapter. From this directory run `python3.12 -B replay_advisories.py`. The adapter checks the SHA-256 of each downloaded
file. It calls `osv-scanner scan source --offline --all-packages --format json --output-file raw.json public.cdx.json`
with `OSV_SCANNER_LOCAL_DB_CACHE_DIRECTORY` set to the local snapshot directory.
OSV-Scanner exit status 1 means it returned findings. The adapter compares all 199 package
identities and the grouped output against the saved evidence. Pass `--cache /path/to/cache`
to reuse the published scanner and the three downloaded zip files, about 270 MB in total
for the databases. The original evidence directory on this host can serve as that cache.

The saved normalized public inventory is sufficient to repeat the scan. To rebuild the inventory
from a locally prepared Dispatch example, run `python3.12 -B inventory.py /path/to/dispatch /path/to/krait /tmp/new-inventory`
and compare its two JSON files with the saved versions. The downloaded OSV database generations,
timestamps and digests are in `snapshot.json`. The immutable generation URLs worked at the time
of the run. Their lifetime is controlled by the upstream bucket.

[OSV offline scan](https://google.github.io/osv-scanner/usage/offline-mode/) ·
[Scanner release](https://github.com/google/osv-scanner/releases/tag/v2.8.1) ·
[Chrono notice](https://osv.dev/vulnerability/RUSTSEC-2026-0543) ·
[Lodash fix 4.18.0](https://osv.dev/vulnerability/GHSA-r5fr-rjxr-66jc) ·
[Lodash fix 4.17.23](https://osv.dev/vulnerability/GHSA-xxjr-mmjv-4gpg) ·
[pip distribution metadata](https://pypi.org/pypi/pip/26.2.0/json) ·
[setuptools distribution metadata](https://pypi.org/pypi/setuptools/84.1.0/json)
