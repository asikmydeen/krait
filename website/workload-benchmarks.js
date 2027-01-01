const source = 'https://github.com/asikmydeen/saanru/tree/v0.7.1/';
const results = './data/workloads-0.7.1.json';
const method = './data/workloads.py';
const release = 'Saanru 0.7.1';

const replaySources = (label, path) => [
  { label: 'Measurements', url: results },
  { label: 'Replay script', url: method },
  { label, url: `${source}${path}` },
];

const commonmark = replaySources('Renderer source', 'examples/commonmark');
const gzip = replaySources('Gzip fixtures', 'benchmarks/real');
const stations = replaySources('Station fixtures', 'benchmarks/real');
const cowsay = replaySources('Cowsay fixture', 'benchmarks/comparison/cowsay/main.snru');
const sqlite = replaySources('SQLite API fixtures', 'benchmarks/real');
const http = replaySources('HTTP fixtures', 'benchmarks/web');

export const programsGroup = {
  id: 'programs',
  label: 'Real programs',
  description: 'Native programs measured against established tools on the same inputs.',
  charts: [
    {
      id: 'commonmark',
      title: 'Render CommonMark',
      subtitle: '3.28 MB of Markdown · byte-identical HTML',
      metric: 'Median elapsed time',
      unit: 'ms',
      better: 'lower',
      series: [
        { label: release, value: 20.62, primary: true },
        { label: 'cmark 0.31.2', value: 28.91 },
      ],
      note: '24 rounds per renderer on a shared Apple M5 Pro with macOS 27.3. Fresh processes read the same document and write HTML to a file. Every HTML result matches cmark byte for byte.',
      sources: commonmark,
    },
    {
      id: 'commonmark-rss',
      title: 'Markdown memory',
      subtitle: 'Same CommonMark input and output',
      metric: 'Median peak RSS',
      unit: 'MiB',
      better: 'lower',
      series: [
        { label: release, value: 11.03, primary: true },
        { label: 'cmark 0.31.2', value: 26.27 },
      ],
      note: 'macOS reports per-process peak resident memory in the same 24-round session. The Saanru renderer retains offsets into its input for contiguous block text.',
      sources: commonmark,
    },
    {
      id: 'gunzip',
      title: 'Unpack gzip',
      subtitle: '48 MB decoded · identical bytes in every run',
      metric: 'Median elapsed time',
      unit: 'ms',
      better: 'lower',
      series: [
        { label: release, value: 103.45, primary: true },
        { label: 'Apple gzip 487.60.2', value: 56.37 },
        { label: 'C (Clang -O2)', value: 119.69 },
        { label: 'Rust with overflow checks', value: 124.43 },
      ],
      note: '12 interleaved rounds on the Apple M5 Pro. Timings include process startup and file output. Apple gzip leads on this corpus.',
      sources: gzip,
    },
    {
      id: 'stations-serial',
      title: 'Summarize 5 million readings',
      subtitle: 'Station data · min, mean and max · one thread',
      metric: 'Median elapsed time',
      unit: 'ms',
      better: 'lower',
      series: [
        { label: release, value: 107.92, primary: true },
        { label: 'CPython 3.12', value: 1231.86 },
      ],
      note: 'Six whole-process trials on the Apple M5 Pro, with files already in the OS cache. The Python implementation uses a dictionary. Every result matches the C reference.',
      sources: stations,
    },
    {
      id: 'cowsay',
      title: 'Wrap 10 MB of prose',
      subtitle: 'Width-40 ASCII cowsay · 11,579,163 identical output bytes',
      metric: 'Median elapsed time',
      unit: 'ms',
      better: 'lower',
      series: [
        { label: release, value: 12.3, primary: true },
        { label: 'Perl cowsay 3.03', value: 1618.59 },
      ],
      note: 'The native fixture specializes in one ASCII paragraph, the default cow and a fixed width. Ten alternating pairs use file-backed stdin. Each run’s output matches the Perl reference byte for byte.',
      sources: cowsay,
    },
  ],
};

export const webGroup = {
  id: 'web',
  label: 'Web servers',
  description: 'A SQLite-backed API and a separate HTTP/1.1 throughput test on the same Mac.',
  charts: [
    {
      id: 'sqlite-read',
      title: 'Read records over HTTP',
      subtitle: 'SQLite · GET /items/ID · 64 persistent connections',
      metric: 'Median requests per second',
      unit: 'req/s',
      better: 'higher',
      series: [
        { label: release, value: 67221, primary: true },
        { label: 'Node.js 24', value: 50824.5 },
        { label: 'Bun 1.4', value: 53518.5 },
      ],
      note: 'Six two-second rounds on a shared Apple M5 Pro with one process per server. A smoke check verifies the same API responses before timing. The client and server share the Mac.',
      sources: sqlite,
    },
    {
      id: 'sqlite-rss',
      title: 'SQLite API memory',
      subtitle: 'Same application and lookup session',
      metric: 'Median resident memory',
      unit: 'MB',
      better: 'lower',
      series: [
        { label: release, value: 4.65, primary: true },
        { label: 'Node.js 24', value: 89.52 },
        { label: 'Bun 1.4', value: 68.03 },
      ],
      note: 'Resident memory is sampled at the end of each row-lookup load round while the server is still running.',
      sources: sqlite,
    },
    {
      id: 'sqlite-tail',
      title: 'SQLite API tail latency',
      subtitle: 'Same row-lookup session · 64 persistent connections',
      metric: 'Median run-level p99',
      unit: 'ms',
      better: 'lower',
      series: [
        { label: release, value: 2.058, primary: true },
        { label: 'Node.js 24', value: 2.545 },
        { label: 'Bun 1.4', value: 2.478 },
      ],
      note: 'The p99 is the elapsed time within which 99% of successful replies completed in a round. This chart uses the median of six per-round p99 values.',
      sources: sqlite,
    },
    {
      id: 'plaintext',
      title: 'Serve a short response',
      subtitle: 'HTTP/1.1 · 13-byte reply · 64 persistent connections',
      metric: 'Median requests per second',
      unit: 'req/s',
      better: 'higher',
      series: [
        { label: release, value: 76855.5, primary: true },
        { label: 'hyper 1.13 (Rust)', value: 73706 },
        { label: 'Node.js 24', value: 60974 },
        { label: 'Bun 1.4', value: 71327.5 },
      ],
      note: 'Eight two-second rounds with one worker per server. A smoke test checks status, content type and body. Saanru ranged from 49,402 to 98,205 req/s on the shared Mac, and all four ranges overlap.',
      sources: http,
    },
  ],
};

export const stationChart = {
  id: 'stations-parallel',
  title: 'Aggregate 50 million rows',
  subtitle: '712 MB of station data · 18 threads',
  metric: 'Median elapsed time',
  unit: 'ms',
  better: 'lower',
  series: [
    { label: release, value: 82.81, primary: true },
    { label: 'C (Clang -O2)', value: 70.4 },
    { label: 'Rust with overflow checks', value: 76.45 },
  ],
  note: 'Six rounds per implementation on a shared Apple M5 Pro with a warm file cache. All runs match the serial C reference byte for byte. The C fixture leads this parallel run.',
  sources: stations,
};
