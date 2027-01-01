const source = 'https://github.com/asikmydeen/saanru/blob/v0.7.1/';
const samples = { label: '0.7.1 raw samples and replay commands', url: './data/compute-interop-0.7.1.json' };
const replay = { label: 'Replay script', url: './data/compute-interop-replay.py' };
const computeHarness = { label: 'Compute benchmark harness', url: `${source}benchmarks/compute/compare.py` };

export const parallelGroup = {
  id: 'parallel',
  label: 'Parallel compute',
  description: 'Run the same Saanru 0.7.1 map on serial CPU, a worker pool, and Metal.',
  charts: [
    {
      title: 'Run a fused transform',
      subtitle: '64 stages across 1,048,576 elements',
      metric: 'Median warm library-call time',
      unit: 'ms',
      better: 'lower',
      series: [
        { label: 'Metal', value: 2.0922, primary: true },
        { label: '18 CPU workers', value: 3.1912 },
        { label: 'Serial CPU', value: 27.445 },
      ],
      note: 'Three fresh processes each made 30 timed calls per backend in shuffled order on an Apple M5 Pro. Calls include host copies and synchronization. Every output element matched an independent Python calculation.',
      sources: [samples, replay, computeHarness],
    },
    {
      title: 'Run a simple map',
      subtitle: 'Extract and square one byte · 1,048,576 elements',
      metric: 'Median warm library-call time',
      unit: 'ms',
      better: 'lower',
      series: [
        { label: 'Serial CPU', value: 0.081479, primary: true },
        { label: '18 CPU workers', value: 0.11077 },
        { label: 'Metal', value: 1.3996 },
      ],
      note: 'Same host and measurement protocol. Each call starts with a host array and delivers results back to a host array. This test includes Metal dispatch and synchronization costs.',
      sources: [samples, replay, computeHarness],
    },
  ],
};

export const interopGroup = {
  id: 'interop',
  label: 'Interop',
  description: 'Use batches and views to reduce the work at language boundaries.',
  charts: [
    {
      title: 'Call Python with a batch',
      subtitle: 'Sum 1,048,576 integers · matching checksum',
      metric: 'Median elapsed time',
      unit: 'ms',
      better: 'lower',
      series: [
        { label: 'One call with a memoryview', value: 3.6748, primary: true },
        { label: 'One foreign call per number', value: 113.6 },
      ],
      note: 'Five fresh processes on an Apple M5 Pro with CPython 3.12.14. Timing includes conversion and computing the sum of each number plus one. Both paths returned 134,742,016.',
      sources: [
        samples,
        replay,
        { label: 'Equal-result benchmark harness', url: `${source}benchmarks/validation/foreign/batch_checked.py` },
      ],
    },
    {
      title: 'Reuse a Node.js view',
      subtitle: '1,000,000 f64 elements · 8,192 boundary calls',
      metric: 'Median elapsed time per call',
      unit: 'µs',
      better: 'lower',
      series: [
        { label: 'Reuse one typed-array view', value: 0.098, primary: true },
        { label: 'Create a fresh wrapper per call', value: 40.1139 },
      ],
      note: 'Three fresh processes per path on an Apple M5 Pro with Node.js 24.22.2. Both paths read the same length and verify the sum. In the measured loops of separate traced runs, reuse recorded zero collections and fresh wrappers recorded 523–535.',
      sources: [
        samples,
        replay,
        { label: 'View benchmark harness', url: `${source}benchmarks/validation/foreign/js_view_control.py` },
        { label: 'Numeric views', url: `${source}docs/INTEROP.md#numbers-without-a-copy` },
      ],
    },
  ],
};
