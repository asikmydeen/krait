const source = 'https://github.com/asikmydeen/saanru/tree/v0.7.1/';
const replay = { label: 'Replay script', url: './data/build-ui-replay.py' };
const measurements = suite => ({ label: 'Raw samples', url: `./data/build-ui-${suite}-0.7.1.json` });
const sourceLink = (label, path) => ({ label, url: `${source}${path}` });

export const buildGroup = {
  id: 'build',
  label: 'Build & iterate',
  description: 'Saanru 0.7.1 command latency, native executable caching, and C section reuse.',
  charts: [
    {
      id: 'mixed-check',
      title: 'Check a 2,085-function project',
      subtitle: '32 generated groups · generics and a checked contract',
      metric: 'Median elapsed time',
      unit: 'ms',
      better: 'lower',
      series: [
        { label: 'Repeat, same source', value: 29.454041, display: '29.45', primary: true },
        { label: 'Fresh check', value: 33.975083, display: '33.98' },
        { label: 'First signature rejection', value: 38.249333, display: '38.25' },
      ],
      note: 'Nine rounds on a shared Apple M5 Pro. Each command starts a fresh CLI process. The driver verifies each full JSON report against a separate cold check, including both diagnostics on the first broken signature.',
      sources: [measurements('check'), replay, sourceLink('Generated workload', 'benchmarks/validation/compiler/signature_check.py')],
    },
    {
      id: 'hello-native-cache',
      title: 'From source to first run',
      subtitle: 'Small hello-world program · whole command',
      metric: 'Median elapsed time',
      unit: 'ms',
      better: 'lower',
      series: [
        { label: 'Cached native run', value: 13.544708, display: '13.54', primary: true },
        { label: 'First native run', value: 129.091583, display: '129.09' },
      ],
      note: '15 pairs on a shared Apple M5 Pro. Each pair uses a new cache in a temporary directory. The first run emits C and calls Apple Clang. The next run uses the same native executable, verified by file identity.',
      sources: [measurements('hello'), replay, sourceLink('Hello source', 'examples/hello.snru')],
    },
    {
      id: 'fieldnotes-edit',
      title: 'Make an edit and relaunch',
      subtitle: 'Fieldnotes desktop gallery · 10,000 records',
      metric: 'Median edit to verified run',
      unit: 's',
      better: 'lower',
      series: [
        { label: 'Cached C sections', value: 1.318774083, display: '1.32', primary: true },
        { label: 'One C file', value: 5.726615771, display: '5.73' },
      ],
      note: 'Six alternating one-line edits on a shared Apple M5 Pro. Each mode starts with an empty cache. After the initial build, sectioning compiles one new object per edit. Every run checks the edited label through macOS accessibility and exits cleanly.',
      sources: [measurements('edits'), replay, sourceLink('Gallery source', 'examples/ui/gallery/src/main.snru')],
    },
  ],
};

export const nativeUiGroup = {
  id: 'native-ui',
  label: 'Native UI',
  description: 'A real Metal window and a replay that checks the visible result with Saanru 0.7.1.',
  charts: [
    {
      id: 'fieldnotes-event',
      title: 'Respond to UI events',
      subtitle: 'Fieldnotes · 10,000 records · Metal window',
      metric: 'Event dispatch to drawing',
      unit: 'ms',
      better: 'lower',
      series: [
        { label: 'Median frame', value: 0.445, primary: true },
        { label: 'Median run-level p99', value: 4.18 },
      ],
      note: 'Medians of 12 run-level summaries on a shared Apple M5 Pro, with seven measured frames per replay. The runtime measures event dispatch through drawing. Each replay verifies four accessibility states for selection, search and saving.',
      sources: [measurements('window'), replay, sourceLink('Gallery source', 'examples/ui/gallery/src/main.snru')],
    },
    {
      id: 'fieldnotes-submit',
      title: 'Submit the first frame',
      subtitle: 'Fieldnotes · native process launch to first Metal drawable',
      metric: 'Time to first drawable submission',
      unit: 'ms',
      better: 'lower',
      series: [
        { label: 'Median of 12 launches', value: 128.11981248523807, display: '128.12', primary: true },
        { label: 'Fastest launch', value: 118.90391631459352, display: '118.90' },
        { label: 'Slowest launch', value: 148.656666642637, display: '148.66' },
      ],
      note: '12 launches after one warmup with the program already built. The clock starts just before spawn and stops at the first drawable submission. This interval excludes time to display.',
      sources: [measurements('window'), replay, sourceLink('Gallery source', 'examples/ui/gallery/src/main.snru')],
    },
  ],
};
