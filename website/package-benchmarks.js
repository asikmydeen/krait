const registry = 'https://github.com/asikmydeen/saanru/tree/v0.7.1/registry-saanru';
const sources = [
  { label: 'Raw samples', url: './data/packages-0.7.1.json' },
  { label: 'Replay script', url: './data/packages-replay.py' },
  {
    label: 'Benchmark fixtures',
    url: 'https://github.com/asikmydeen/saanru/tree/v0.7.1/benchmarks/packages',
  },
];

const fixtures = [
  {
    id: 'json',
    label: 'JSON',
    version: '0.3.0',
    title: 'Read and filter orders',
    subtitle: '200,000 orders · 51 MB of nested JSON',
    note: 'Each program calculates order totals and writes high-value orders. The tree variants build generic JSON values. The struct variants use typed records for the same result.',
    rows: [
      ['Saanru JSON tree', 203.6, 469.8],
      ['Saanru JSON structs', 124.5, 110.3],
      ['Rust serde_json Value', 318.6, 779.1],
      ['Rust serde_json structs', 144.3, 175.1],
      ['Node.js JSON', 319.1, 574.4],
      ['CPython json', 743.7, 533.2],
    ],
  },
  {
    id: 'csv',
    label: 'CSV',
    version: '0.2.0',
    title: 'Filter and project CSV rows',
    subtitle: '1,000,000 rows · 37 MB of quoted CSV',
    note: 'Each program filters by price and writes three columns. Saanru’s direct projection and per-field paths produce the same bytes. Papa Parse loads this fixture into memory as one input.',
    rows: [
      ['Saanru CSV projection', 54.4, 1.9],
      ['Saanru CSV per field', 76.2, 1.9],
      ['Rust csv', 83.9, 1.9],
      ['Node.js Papa Parse', 564.7, 771.5],
      ['CPython csv', 466.1, 15.4],
    ],
  },
  {
    id: 'args',
    label: 'Args',
    version: '0.2.0',
    title: 'Start a CLI and parse arguments',
    subtitle: 'One process · options, flag and positional files',
    note: '33 timed starts per implementation. Includes process startup and argument parsing. The Saanru and Rust time ranges overlap.',
    rows: [
      ['Saanru args', 5.1, 1.8],
      ['Rust clap', 5.3, 2.2],
      ['Node.js parseArgs', 29.0, 49.7],
      ['CPython argparse', 22.3, 16.1],
    ],
  },
  {
    id: 'dates',
    label: 'Dates',
    version: '0.2.0',
    title: 'Parse and shift timestamps',
    subtitle: '1,000,000 timestamps · six UTC offsets',
    note: 'Each program adds 90 minutes, formats every timestamp and counts Sundays. Timings include reading and formatting the whole input.',
    rows: [
      ['Saanru dates', 148.9, 1.9],
      ['Rust chrono', 233.6, 4.0],
      ['Node.js Day.js', 2421.7, 129.1],
      ['CPython datetime', 1442.8, 14.2],
    ],
  },
  {
    id: 'sqlite',
    label: 'SQLite',
    version: '0.2.0',
    title: 'Insert and query SQLite rows',
    subtitle: '500,000 rows · in-memory database',
    note: 'Each program writes one transaction, queries selected rows and prints three aggregates. Saanru and Rust link SQLite 3.54.0 on macOS. Node.js uses 3.53.4 and CPython uses 3.53.1.',
    rows: [
      ['Saanru sqlite', 173.8, 19.1],
      ['Rust rusqlite', 215.0, 19.3],
      ['Node.js node:sqlite', 462.6, 115.2],
      ['CPython sqlite3', 469.9, 36.0],
    ],
  },
];

function chart(fixture, metric, unit, field, suffix) {
  return {
    id: `${fixture.id}-${suffix}`,
    title: fixture.title,
    subtitle: fixture.subtitle,
    metric,
    unit,
    better: 'lower',
    series: fixture.rows.map(([label, ms, mb], index) => ({
      label,
      value: field === 'ms' ? ms : mb,
      primary: index === 0,
    })),
    note: fixture.note,
    sources: [
      ...sources,
      {
        label: `${fixture.label} ${fixture.version}`,
        url: `${registry}/${fixture.id}/${fixture.version}`,
      },
    ],
  };
}

export const packagesGroup = {
  id: 'packages',
  label: 'Packages',
  description:
    'Five registry packages built with Saanru 0.7.1 and compared on a shared Apple M5 Pro with macOS 27.3. Each implementation matches output byte for byte before timing. Medians cover 11 fresh processes per implementation, or 33 for CLI startup.',
  charts: fixtures.flatMap((fixture) => [
    chart(fixture, 'Median elapsed time', 'ms', 'ms', 'time'),
    chart(fixture, 'Median peak RSS', 'MB', 'mb', 'rss'),
  ]),
};
