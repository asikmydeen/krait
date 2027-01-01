const source = 'https://github.com/asikmydeen/saanru/blob/v0.7.1/';
const legacy = 'Saanru (as Krait)';

export const benchmarkGroups = [
  {
    id: 'programs',
    label: 'Real programs',
    description: 'Native programs measured against established tools on the same inputs.',
    charts: [
      {
        title: 'Render CommonMark',
        subtitle: '3.28 MB of Markdown · byte-identical HTML',
        metric: 'Median elapsed time',
        unit: 'ms',
        better: 'lower',
        series: [
          { label: legacy, value: 22.92, primary: true },
          { label: 'cmark 0.31.2', value: 30.24 },
        ],
        note: 'A fresh process reads 16 copies of the CommonMark spec and writes HTML. 24 runs per implementation on an Apple M5 Pro with macOS 27.3. The renderer also passes all 652 official examples.',
        sources: [
          { label: 'Raw samples', url: `${source}benchmarks/commonmark/2026-12-31-block-memory-macos-arm64.json` },
          { label: 'Renderer and method', url: `${source}examples/commonmark/README.md#compare-performance` },
        ],
      },
      {
        title: 'Markdown memory',
        subtitle: 'Same CommonMark input and output',
        metric: 'Median peak RSS',
        unit: 'MiB',
        better: 'lower',
        series: [
          { label: legacy, value: 11.66, primary: true },
          { label: 'cmark 0.31.2', value: 26.29 },
        ],
        note: 'macOS reports each process’s peak resident memory. The renderer retains byte offsets into its input to avoid copying contiguous block text.',
        sources: [
          { label: 'Raw samples', url: `${source}benchmarks/commonmark/2026-12-31-block-memory-macos-arm64.json` },
          { label: 'Renderer and method', url: `${source}examples/commonmark/README.md#compare-performance` },
        ],
      },
      {
        title: 'Unpack gzip',
        subtitle: '48 MB decoded · output digest checked per run',
        metric: 'Median elapsed time',
        unit: 'ms',
        better: 'lower',
        series: [
          { label: legacy, value: 111.6, primary: true },
          { label: 'C (Clang -O2)', value: 123.1 },
          { label: 'Rust with overflow checks', value: 136.2 },
          { label: 'Earlier decoder (0.5.0)', value: 136.4 },
        ],
        note: '16 interleaved rounds including startup and file output on an Apple M5 Pro. Apple’s system gzip led a separate run on the same corpus at 72.4 ms against 126.6 ms for this decoder.',
        sources: [
          { label: 'Four-way samples', url: `${source}benchmarks/real/gunzip-match-solver-free-macos-arm64.json` },
          { label: 'System gzip comparison', url: `${source}benchmarks/real/gunzip-system-frozen-macos-arm64.json` },
          { label: 'Method', url: `${source}docs/REAL_TASKS.md#copying-matches-in-chunks` },
        ],
      },
      {
        title: 'Summarize 5 million readings',
        subtitle: 'Station data · min, mean and max · one thread',
        metric: 'Median elapsed time',
        unit: 'ms',
        better: 'lower',
        series: [
          { label: legacy, value: 107.1, primary: true },
          { label: 'CPython 3.12', value: 1160.4 },
        ],
        note: 'The two programs produced the same output before the timer ran. Two timed rounds per tool on an Apple M5 Pro. The Python implementation uses a dictionary.',
        sources: [
          { label: 'Recorded results', url: `${source}benchmarks/real/results.json` },
          { label: 'Method', url: `${source}docs/REAL_TASKS.md#statistics-over-50-million-lines` },
        ],
      },
      {
        title: 'Wrap 10 MB of prose',
        subtitle: 'Width-40 ASCII cowsay · 11,579,163 identical output bytes',
        metric: 'Median elapsed time',
        unit: 'ms',
        better: 'lower',
        series: [
          { label: 'Saanru (Krait 0.4.0)', value: 15.49, primary: true },
          { label: 'Perl cowsay 3.03', value: 1526.98 },
        ],
        note: 'The restricted native renderer implements one ASCII paragraph, the default cow and a fixed width. Ten alternating pairs on an Apple M5 Pro. Each command starts a fresh process and reads stdin.',
        sources: [
          { label: 'Raw samples', url: `${source}benchmarks/comparison/cowsay/macos-arm64.json` },
          { label: 'Input and comparison driver', url: `${source}benchmarks/comparison/cowsay/measure.py` },
        ],
      },
    ],
  },
  {
    id: 'build',
    label: 'Build & iterate',
    description: 'Check before building and reuse compiled work when source changes.',
    charts: [
      {
        title: 'Check a 2,085-function project',
        subtitle: '32 generated modules · generics and a checked contract',
        metric: 'Median elapsed time',
        unit: 'ms',
        better: 'lower',
        series: [
          { label: 'Unchanged check', value: 29.23, primary: true },
          { label: 'Fresh check', value: 33.76 },
          { label: 'First signature rejection', value: 38.26 },
        ],
        note: 'Nine paired trials on a shared Apple M5 Pro. Each command starts a fresh CLI process. The driver verifies the complete JSON report and requires both broken call sites to be diagnosed.',
        sources: [
          { label: 'Raw samples', url: `${source}benchmarks/validation/compiler/signature-mixed-macos-arm64.json` },
          { label: 'Workload and method', url: `${source}benchmarks/validation/compiler/README.md#first-rejection-and-repair-in-krait` },
        ],
      },
      {
        title: 'From source to first run',
        subtitle: 'Small hello-world program · whole command',
        metric: 'Median elapsed time',
        unit: 'ms',
        better: 'lower',
        series: [
          { label: 'Cached native run', value: 3.4, primary: true },
          { label: 'First native run', value: 87 },
        ],
        note: 'The first run emits C and invokes the system compiler. The later command starts a cached executable. The archived runs used the Krait name.',
        sources: [
          { label: 'Run timings', url: `${source}docs/PERFORMANCE.md#saanru-run` },
        ],
      },
      {
        title: 'Make an edit and relaunch',
        subtitle: 'Fieldnotes desktop gallery · 10,000 records',
        metric: 'Median edit-to-launch',
        unit: 's',
        better: 'lower',
        series: [
          { label: 'Cached C sections', value: 4.25, primary: true },
          { label: 'One C file', value: 15.47 },
        ],
        note: 'Each launch verifies the new label through macOS accessibility. Six alternating edits on a shared Apple M5 Pro. Krait 0.5.1 compiled one new object per edit with sections enabled.',
        sources: [
          { label: 'Raw samples', url: `${source}benchmarks/ui/gallery_trace/2026-12-31-macos-arm64-edits-final.json` },
          { label: 'Replay driver', url: `${source}benchmarks/ui/gallery_trace/edits.py` },
        ],
      },
    ],
  },
  {
    id: 'web',
    label: 'Web servers',
    description: 'A SQLite-backed JSON API and a separate HTTP/1.1 throughput test.',
    charts: [
      {
        title: 'Read records over HTTP',
        subtitle: 'SQLite · GET /items/ID · 64 connections',
        metric: 'Median requests per second',
        unit: 'req/s',
        better: 'higher',
        series: [
          { label: legacy, value: 84169, primary: true },
          { label: 'Node.js 24', value: 65052 },
          { label: 'Bun 1.4', value: 63743 },
        ],
        note: 'Matching API results, one server process, three 3-second rounds on an Apple M5 Pro. The Saanru HTTP implementation in this benchmark has a small feature surface.',
        sources: [
          { label: 'Recorded results', url: `${source}benchmarks/real/results.json` },
          { label: 'API workload', url: `${source}docs/REAL_TASKS.md#a-json-api-with-sqlite` },
        ],
      },
      {
        title: 'SQLite API memory',
        subtitle: 'Same application and benchmark session',
        metric: 'Median resident memory',
        unit: 'MB',
        better: 'lower',
        series: [
          { label: legacy, value: 8.3, primary: true },
          { label: 'Node.js 24', value: 124.9 },
          { label: 'Bun 1.4', value: 98 },
        ],
        note: 'Resident memory was sampled after the API load. The served response and connection count match across tools.',
        sources: [
          { label: 'Recorded results', url: `${source}benchmarks/real/results.json` },
          { label: 'API benchmark driver', url: `${source}benchmarks/real/bench.py` },
        ],
      },
      {
        title: 'Serve a short response',
        subtitle: 'Linux arm64 VM · one worker per core · 256 connections',
        metric: 'Median requests per second',
        unit: 'req/s',
        better: 'higher',
        series: [
          { label: legacy, value: 983166, primary: true },
          { label: 'hyper (Rust)', value: 787265 },
          { label: 'Node.js 24', value: 685599 },
          { label: 'Bun 1.5', value: 961416 },
        ],
        note: '13-byte responses over persistent connections in three 2-second rounds. A nine-core VM and its load generator share an Apple M5 Pro. The reference table also includes single-worker and JSON cases.',
        sources: [
          { label: 'Recorded results', url: `${source}benchmarks/web/results.json` },
          { label: 'HTTP benchmark method', url: `${source}docs/WEB.md#how-fast-it-is` },
        ],
      },
      {
        title: 'SQLite API on Saanru 0.7.1',
        subtitle: 'Release replay · GET /items/ID · 64 connections',
        metric: 'Median requests per second',
        unit: 'req/s',
        better: 'higher',
        series: [
          { label: 'Saanru 0.7.1', value: 29209, primary: true },
          { label: 'Node.js 24', value: 20418 },
          { label: 'Bun 1.4', value: 16195 },
        ],
        note: 'January 2027 replay on the same Apple M5 Pro under sustained shared load. All three passed the API smoke check before three 2-second rounds. Compare the implementations within this session.',
        sources: [
          { label: 'Release replay report', url: './data/release-0.7.1.json' },
          { label: 'API benchmark driver', url: `${source}benchmarks/real/bench.py` },
        ],
      },
    ],
  },
  {
    id: 'parallel',
    label: 'Parallel compute',
    description: 'Measure a CPU worker pool and Metal on the same checked map output.',
    charts: [
      {
        title: 'Run a fused transform',
        subtitle: '64 stages across 1,048,576 elements',
        metric: 'Median library-call time',
        unit: 'ms',
        better: 'lower',
        series: [
          { label: 'Metal', value: 1.714, primary: true },
          { label: '18 CPU workers', value: 2.947 },
          { label: 'Serial CPU', value: 25.012 },
        ],
        note: 'Three processes each made 30 warm calls per configuration on an Apple M5 Max. Calls include host copies and synchronization. The simpler intensity kernel on the same host favors serial CPU.',
        sources: [
          { label: 'Repeat measurements', url: `${source}docs/COMPUTE.md#repeat-measurements-on-m5-max` },
          { label: 'Harness', url: `${source}benchmarks/compute/compare.py` },
        ],
      },
      {
        title: 'Run a simple map',
        subtitle: 'Extract and square one byte · 1,048,576 elements',
        metric: 'Median library-call time',
        unit: 'ms',
        better: 'lower',
        series: [
          { label: 'Serial CPU', value: 0.0637, primary: true },
          { label: '18 CPU workers', value: 0.0974 },
          { label: 'Metal', value: 0.7926 },
        ],
        note: 'Same repeat protocol and host. A short serial loop has less work than dispatching and synchronizing this small amount of computation per element.',
        sources: [
          { label: 'Repeat measurements', url: `${source}docs/COMPUTE.md#repeat-measurements-on-m5-max` },
          { label: 'Harness', url: `${source}benchmarks/compute/compare.py` },
        ],
      },
      {
        title: 'Aggregate 50 million rows',
        subtitle: '712 MB of station data · 18 threads',
        metric: 'Median elapsed time',
        unit: 'ms',
        better: 'lower',
        series: [
          { label: legacy, value: 86.0, primary: true },
          { label: 'Rust with overflow checks', value: 84.1 },
          { label: 'C (Clang -O2)', value: 75.1 },
        ],
        note: 'Seven whole-process runs per tool on an Apple M5 Pro and a warm file cache. One-thread times for the same implementations were 921.4, 899.0 and 792.4 ms respectively.',
        sources: [
          { label: 'Recorded results', url: `${source}benchmarks/real/results.json` },
          { label: 'Data workload', url: `${source}docs/REAL_TASKS.md#statistics-over-50-million-lines` },
        ],
      },
    ],
  },
  {
    id: 'interop',
    label: 'Interop',
    description: 'Measure the work at language boundaries and amortize it with batches and views.',
    charts: [
      {
        title: 'Call Python with a batch',
        subtitle: 'Sum 1,048,576 integers · matching checksum',
        metric: 'Median elapsed time',
        unit: 'ms',
        better: 'lower',
        series: [
          { label: 'One call with a memoryview', value: 3.706, primary: true },
          { label: 'One foreign call per number', value: 123.626 },
        ],
        note: 'Five processes on an Apple M5 Pro. The timed paths include the loops, boundary conversions and actual sum of each number plus one. Both return 134,742,016. The driver also measures JS and Rust.',
        sources: [
          { label: 'Raw samples', url: `${source}benchmarks/validation/foreign/batch_checked_results.json` },
          { label: 'Equal-result control', url: `${source}benchmarks/validation/foreign/README.md#equal-result-control` },
        ],
      },
      {
        title: 'Reuse a Node.js view',
        subtitle: '1,000,000 f64 elements · 8,192 boundary calls',
        metric: 'Median elapsed time per call',
        unit: 'µs',
        better: 'lower',
        series: [
          { label: 'Reuse one typed-array view', value: 0.1169, primary: true },
          { label: 'Create a fresh wrapper per call', value: 51.2205 },
        ],
        note: 'Three processes on an Apple M5 Pro with Node.js 24.22.2. Each path reads the length with equal checksums. The reused view yielded zero collections in the separate traced runs.',
        sources: [
          { label: 'Raw samples', url: `${source}benchmarks/validation/foreign/std_node_view_results.json` },
          { label: 'Interop guide', url: `${source}docs/INTEROP.md#what-a-call-costs` },
        ],
      },
    ],
  },
  {
    id: 'native-ui',
    label: 'Native UI',
    description: 'A real Metal window, rendered text and a replay that checks the visible result.',
    charts: [
      {
        title: 'Respond to UI events',
        subtitle: 'Fieldnotes · 10,000 records · Metal window',
        metric: 'Event to drawing',
        unit: 'ms',
        better: 'lower',
        series: [
          { label: 'Median frame', value: 0.72, primary: true },
          { label: 'p99 frame', value: 1.53 },
        ],
        note: 'Medians of six per-run statistics, seven measured frames per run. The timer covers event dispatch through drawing. The shared Apple M5 Pro ran other work during the replay.',
        sources: [
          { label: 'Raw observations', url: `${source}benchmarks/ui/gallery_trace/2026-12-31-macos-arm64.json` },
          { label: 'Timing driver', url: `${source}benchmarks/ui/gallery_trace/timing.py` },
        ],
      },
      {
        title: 'Show the first frame',
        subtitle: 'Fieldnotes · native process launch to Metal presentation',
        metric: 'Time to first frame',
        unit: 'ms',
        better: 'lower',
        series: [
          { label: 'Median of six launches', value: 362, primary: true },
          { label: 'Fastest launch', value: 331 },
          { label: 'Slowest launch', value: 787 },
        ],
        note: 'Measured from before spawn to the first presented drawable with a nonzero timestamp. Seven visible rows and each replay state were verified. This session used Krait 0.5.1.',
        sources: [
          { label: 'Raw observations', url: `${source}benchmarks/ui/gallery_trace/2026-12-31-macos-arm64.json` },
          { label: 'Gallery source', url: `${source}examples/ui/gallery/src/main.snru` },
        ],
      },
    ],
  },
];
