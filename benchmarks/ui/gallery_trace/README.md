# Replay Fieldnotes on Blood and Saanru

From the Saanru checkout on a Mac with Metal, use the Blood 0.0.29 binary and source tree from the same release.

```sh
cargo build --release --locked
python3 benchmarks/ui/gallery_trace/run.py \
  --blood /path/to/blood --blood-source /path/to/blood-0.0.29
```

Both applications start with the same 10,000 numbered recordings and initial saved flags. The replay selects the second row, searches for `9999`, and saves the result. It checks the displayed count, the inspector's selected title and the save button label after each action.

Saanru runs the bundled Fieldnotes app and reads its macOS accessibility tree. Blood runs a smaller view of the same recording table, search field and inspector using `pkg/fuzzy`, `ui.VList`, host font measurement and a Metal offscreen window. The driver routes pointer and text inputs through the Blood scene. Different hosts and event drivers make this a functional comparison. The timing driver below opens separate onscreen windows.

The runner copies Blood's `std` and `pkg` trees to a temporary workspace with its own build cache. [Blood v0.0.29](https://github.com/anomalyco/blood/releases/tag/v0.0.29)


## Native timing

```sh
python3 -B benchmarks/ui/gallery_trace/timing.py \
  --blood /path/to/blood --blood-source /path/to/blood-0.0.29 \
  --saanru target/release/saanru --rounds 6 --output /tmp/fieldnotes.json
```

Both windows use a 900 × 560 point viewport, 38-point rows and system text rendering. Each run checks seven initially visible rows and all four count, selection and saved-label states. The Saanru application includes its styled navigation sidebar, command palette and inspector. The smaller Blood view has the search field, table and save control. Text styles, fonts, horizontal layout and accessibility trees differ.

Each application runs its normal model update functions for 64 repetitions of the same four operations: clear the query, select the second record, filter to `9999` and toggle the matched record. The benchmark checks the result on every repetition. Each measured process reports the average time per sequence and excludes construction of its initial recording model.

For startup, the driver starts the Core Animation clock before spawning the executable. A handler receives `MTLDrawable.presentedTime` from the first onscreen drawable with a nonzero timestamp. The probe is compiled into temporary copies of both macOS renderers. Each host gets one warmup and six measured launches. Launch order alternates and the macOS screen lock covers each pair.

| Median on an 18-core Apple M5 Pro, macOS 27.3 | Krait 0.5.1 | Blood 0.0.29 |
|---|---:|---:|
| Model updates per four-operation sequence | 0.445 ms | 0.194 ms |
| Launch to first displayed frame | 362 ms | 324 ms |
| Range across six launches | 331–787 ms | 263–1,286 ms |

Krait’s native timer reported **0.72 ms median / 1.53 ms p99** from event dispatch to drawing, taking the median of the six run-level statistics. The trace generated seven measured frames per run. Blood measured **43.65 ms for selection, 2.35 ms for search, and 2.03 ms for save** from scene input to the return of `Window.present`, including a nonblocking window event poll before stepping the scene. These endpoints and event drivers differ. The host also ran other work, with one-minute load averages of 60 before and 65 after the run. [Raw observations](2026-12-31-macos-arm64.json)

## Edit a visible label and rerun

```sh
python3 -B benchmarks/ui/gallery_trace/edits.py --rounds 4 --output /tmp/fieldnotes-edits.json
```

This test edits a brand label in a temporary copy of the 10,000-record gallery. Each
sample times `saanru run` until the window settles, reports the new revision through
macOS accessibility and quits. The two modes use separate, initially empty caches.
Each sees exactly the same revisions, with launch order alternating across rounds.

On an 18-core M5 Pro running macOS 27.3, four one-line edits had median times of
**11.99 s with one C file and 2.52 s with cached C sections**. The first builds took
20.73 s and 9.46 s respectively. The sectioned build created 22 objects on the first
launch and one or two new objects per edit. The machine also ran compiler tests and
other workloads. The one-minute load average ranged from 67 to 83 at the two sampling
points. This comparison times edit and launch on one host. The native timing section
measures presentation in already-built applications. [Individual samples](2026-12-31-macos-arm64-edits.json)

After the compiler began grouping functions with their only caller, the same replay ran
six more edits per mode. The median was **15.47 s with one C file and 4.26 s with cached
sections**. The sectioned build initially created 18 objects and created **one new object
on each of the six edits**. The one-minute system load was 161 before the run and 73
afterward. Compare the two modes within each run. [Six-round samples](2026-12-31-macos-arm64-edits-final.json)
