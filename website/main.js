import { benchmarkGroups } from './benchmarks.js?rev=packages';
import { install, interop, proposals, signal } from './demos.js';
import { drawProofField } from './proof-field.js';
import { packageRecipes } from './package-recipes.js';
import { packageGroups, packages } from './packages.js';

const element = (tag, className, text) => {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
};

const link = (label, href, className = 'text-link') => {
  const node = element('a', className, label + ' ↗');
  node.href = href;
  return node;
};

function tabs(listId, panelId, entries, render, initial = entries[0].id) {
  const list = document.getElementById(listId);
  const panel = document.getElementById(panelId);
  list.setAttribute('role', 'tablist');
  panel.setAttribute('role', 'tabpanel');
  panel.tabIndex = 0;
  let buttons;
  const select = (id, focus = false) => {
    const index = entries.findIndex((entry) => entry.id === id);
    if (index < 0) return;
    buttons.forEach((button, item) => {
      button.setAttribute('aria-selected', String(item === index));
      button.tabIndex = item === index ? 0 : -1;
    });
    panel.setAttribute('aria-labelledby', buttons[index].id);
    panel.replaceChildren();
    render(panel, entries[index]);
    if (focus) buttons[index].focus();
  };
  buttons = entries.map((entry, index) => {
    const button = element('button', 'tab', entry.label);
    button.type = 'button';
    button.id = `${listId}-${entry.id}`;
    button.setAttribute('role', 'tab');
    button.setAttribute('aria-controls', panelId);
    button.addEventListener('click', () => select(entry.id));
    button.addEventListener('keydown', (event) => {
      const next = {
        ArrowLeft: (index + entries.length - 1) % entries.length,
        ArrowRight: (index + 1) % entries.length,
        Home: 0,
        End: entries.length - 1,
      }[event.key];
      if (next === undefined) return;
      event.preventDefault();
      select(entries[next].id, true);
    });
    list.append(button);
    return button;
  });
  select(initial);
  return select;
}

const prettyNumber = new Intl.NumberFormat('en-US', { maximumFractionDigits: 5 });
function chart(card) {
  const figure = element('article', 'bench-card');
  const metric = element('div', 'bench-metric');
  metric.append(
    element('span', '', `${card.metric} (${card.unit})`),
    element('span', '', card.better === 'lower' ? '↓ Lower is better' : '↑ Higher is better'),
  );
  const rows = element('ul', 'bench-rows');
  const maximum = Math.max(...card.series.map(({ value }) => value));
  for (const row of card.series) {
    const item = element('li', row.primary ? 'bench-row is-primary' : 'bench-row');
    const meta = element('div', 'bench-row-meta');
    meta.append(
      element('span', '', row.label),
      element('strong', '', row.display ?? prettyNumber.format(row.value)),
    );
    const track = element('span', 'bar-track');
    track.setAttribute('aria-hidden', 'true');
    const bar = element('span', 'bar-fill');
    bar.style.setProperty('--measure', `${(100 * row.value) / maximum}%`);
    track.append(bar);
    item.append(meta, track);
    rows.append(item);
  }
  const sources = element('div', 'bench-sources');
  for (const source of card.sources) sources.append(link(source.label, source.url, ''));
  figure.append(
    element('h3', '', card.title),
    element('p', 'bench-subtitle', card.subtitle),
    metric,
    rows,
    element('p', 'bench-note', card.note),
    sources,
  );
  return figure;
}

const measuredNames = benchmarkGroups
  .find(({ id }) => id === 'packages')
  .charts.filter(({ id }) => id.endsWith('-time'))
  .map(({ id }) => id.slice(0, -5));
let measuredPackage = measuredNames[0];
const selectBenchmark = tabs('bench-tabs', 'bench-panel', benchmarkGroups, (panel, group) => {
  if (group.description) panel.append(element('p', 'bench-description', group.description));
  if (group.id === 'packages') {
    const selector = element('div', 'package-chart-selector');
    selector.id = 'package-chart-tabs';
    selector.setAttribute('aria-label', 'Measured packages');
    const comparisons = element('div', 'package-chart-panel');
    comparisons.id = 'package-chart-panel';
    panel.append(selector, comparisons);
    tabs(
      selector.id,
      comparisons.id,
      measuredNames.map((id) => ({ id, label: id })),
      (target, current) => {
        measuredPackage = current.id;
        target.append(
          ...group.charts.filter((card) => card.id.startsWith(current.id + '-')).map(chart),
        );
      },
      measuredPackage,
    );
  } else {
    panel.append(...group.charts.map(chart));
  }
});
function openPackageBenchmark(name) {
  measuredPackage = name;
  selectBenchmark('packages', true);
}
const featured = document.getElementById('featured-benchmarks');
const highlights = [
  ['programs', 'commonmark', 'CommonMark render'],
  ['web', 'sqlite-read', 'SQLite row lookup'],
  ['native-ui', 'fieldnotes-event', 'Fieldnotes event to draw'],
];
for (const [groupId, chartId, label] of highlights) {
  const group = benchmarkGroups.find(({ id }) => id === groupId);
  const card = group?.charts.find(({ id }) => id === chartId);
  const measured = card?.series.find(({ primary }) => primary);
  if (!measured) continue;
  const stat = element('a', 'stat');
  stat.href = '#benchmarks';
  stat.addEventListener('click', () => selectBenchmark(groupId));
  const value = element('span', 'stat-value', prettyNumber.format(measured.value));
  value.append(element('span', '', ' ' + card.unit));
  const detail = element('span', 'stat-detail', card.subtitle);
  const arrow = element('i', '', '↗');
  arrow.setAttribute('aria-hidden', 'true');
  detail.append(arrow);
  stat.append(value, element('span', 'stat-label', label), detail);
  featured.append(stat);
}
featured.hidden = !featured.childElementCount;

const syntax =
  /(\/\/[^\n]*|"(?:[^"\\]|\\.)*"|\b(?:fn|let|if|else|return|mod|use|requires|ensures|extern|as)\b|\b(?:i64|i32|u32|f64|str|String)\b|\b(?:\d+(?:\.\d+)?)\b)/g;
function decorateCode(pre, source, focus = [], warning = []) {
  const code = element('code', 'code-lines');
  source.split('\n').forEach((line, index) => {
    const number = index + 1;
    const row = element('span', 'code-line');
    if (focus.includes(number)) row.classList.add('is-highlighted');
    if (warning.includes(number)) row.classList.add('is-warning');
    const count = element('span', 'code-number', String(number));
    count.setAttribute('aria-hidden', 'true');
    const text = element('span', 'code-text');
    for (const [part, value] of line.split(syntax).entries()) {
      if (part % 2 === 0) text.append(value);
      else {
        const style = value.startsWith('//')
          ? 'comment'
          : value.startsWith('"')
            ? 'string'
            : /^\d/.test(value)
              ? 'number'
              : /^(?:i64|i32|u32|f64|str|String)$/.test(value)
                ? 'type'
                : 'key';
        text.append(element('span', `token-${style}`, value));
      }
    }
    row.append(count, text);
    code.append(row, '\n');
  });
  pre.replaceChildren(code);
}

function codeBlock(value, className) {
  const pre = element('pre', className);
  pre.append(element('code', '', value));
  return pre;
}

function verdicts(entries) {
  const list = element('ul', 'verdict-list');
  for (const [label, status, warning] of entries) {
    const line = element('li');
    line.append(
      element('span', '', label),
      element('span', `verdict${warning ? ' warning' : ''}`, status),
    );
    list.append(line);
  }
  return list;
}

const steps = [
  { id: 'check', label: 'Check' },
  { id: 'run', label: 'Run' },
  { id: 'proof', label: 'Replay evidence' },
];
const signalCode = document.getElementById('signal-code');
tabs('contract-tabs', 'contract-panel', steps, (panel, step) => {
  if (step.id === 'check') {
    decorateCode(signalCode, signal, [5, 6], [14]);
    panel.append(
      codeBlock('saanru contracts signal.snru', 'command'),
      verdicts([
        ['clamp · result ≥ lo', 'Proved · interval'],
        ['clamp · result ≤ hi', 'Proved · interval'],
        ['percentage · result in 0…100', 'Run-time check', true],
      ]),
      element(
        'p',
        '',
        'The branches establish both bounds. The command-line input is known only when the program runs.',
      ),
    );
  } else if (step.id === 'run') {
    decorateCode(signalCode, signal, [20], [14, 21]);
    const command = codeBlock('', 'command');
    const result = codeBlock('', 'result-block runtime-result');
    result.setAttribute('aria-live', 'polite');
    const choices = element('div', 'action-bar');
    const options = [85, 120].map((value) => {
      const button = element('button', '', `Input ${value}`);
      button.type = 'button';
      choices.append(button);
      return { button, value };
    });
    const run = (selected) => {
      for (const { button, value } of options)
        button.setAttribute('aria-pressed', String(value === selected));
      command.firstChild.textContent = `saanru run signal.snru -- ${selected}`;
      result.firstChild.textContent =
        selected === 85
          ? '100\n85'
          : '100\nE_RUNTIME_CONTRACT\npostcondition violated in percentage';
    };
    for (const { button, value } of options) button.addEventListener('click', () => run(value));
    run(85);
    panel.append(
      choices,
      command,
      result,
      element('p', '', 'Output excerpt from Saanru 0.7.1. Input 120 triggers the retained check.'),
    );
  } else {
    decorateCode(signalCode, signal, [5, 6, 9]);
    panel.append(
      codeBlock(
        'saanru proofs signal.snru -o evidence.json\nsaanru proofs signal.snru --verify evidence.json',
        'command',
      ),
      codeBlock('signal.snru: 3 proofs hold', 'result-block'),
      element(
        'p',
        '',
        'The verifier checks the recorded evidence against the source obligations. Proof steps in the file can also be replayed by the standalone checker.',
      ),
    );
  }
});

const agentCode = document.getElementById('agent-code');
tabs('agent-tabs', 'agent-panel', proposals, (panel, proposal) => {
  decorateCode(
    agentCode,
    proposal.body,
    proposal.warning ? [] : [2, 3],
    proposal.warning ? [3] : [],
  );
  panel.append(
    codeBlock(
      `rev=$(saanru agent symbol clamp.snru clamp | jq -sr 'last.revision')\n` +
        `saanru agent edit clamp.snru clamp --revision "$rev" \\\n` +
        `    --body '${proposal.body}' --dry-run --no-traps`,
      'command',
    ),
    verdicts([
      [
        proposal.summary,
        proposal.warning ? 'Policy failure' : 'Both bounds proved',
        proposal.warning,
      ],
    ]),
    codeBlock(proposal.result, 'result-block'),
    element('p', '', proposal.description),
  );
});

let wasm;
function pixelDemo() {
  const demo = element('div', 'pixel-demo');
  const swatch = element('span', 'pixel-swatch');
  swatch.setAttribute('aria-hidden', 'true');
  const input = element('input');
  input.type = 'range';
  input.min = '0';
  input.max = '255';
  input.value = '86';
  input.disabled = true;
  input.setAttribute('aria-label', 'Green channel');
  const result = element('output', '', '…');
  result.setAttribute('aria-live', 'polite');
  demo.append(swatch, input, result);
  if (!wasm) {
    wasm = fetch(new URL('./examples/intensity.wasm', import.meta.url))
      .then((response) => {
        if (!response.ok) throw new Error('Could not load intensity.wasm');
        return response.arrayBuffer();
      })
      .then((bytes) => WebAssembly.instantiate(bytes));
  }
  wasm
    .then(({ instance }) => {
      const update = () => {
        const green = Number(input.value);
        swatch.style.backgroundColor = `rgb(18, ${green}, 120)`;
        result.value = `${green}² = ${instance.exports.saanru_scalar(0x120078 | (green << 8)) >>> 0}`;
      };
      input.disabled = false;
      input.addEventListener('input', update);
      update();
    })
    .catch(() => {
      result.value = 'Wasm unavailable';
    });
  return demo;
}

tabs('interop-tabs', 'interop-panel', interop, (panel, example) => {
  const source = element('div', 'lab-source');
  const leftHead = element('div', 'pane-head', example.file);
  const code = element('pre');
  decorateCode(code, example.source);
  source.append(leftHead, code);
  const output = element('div', 'lab-output');
  const content = element('div', 'action-content');
  content.append(
    element('h3', '', example.title),
    element('p', '', example.description),
    codeBlock(example.command, 'command'),
  );
  if (example.result) content.append(codeBlock(example.result, 'result-block'));
  if (example.id === 'wasm') content.append(pixelDemo());
  content.append(link('Read the guide', example.link));
  output.append(
    element('div', 'pane-head', example.id === 'wasm' ? 'Live WebAssembly' : 'Build and run'),
    content,
  );
  panel.append(source, output);
});

const registry = 'https://github.com/asikmydeen/saanru/tree/main/registry-saanru/';
const packageSearch = document.getElementById('package-search');
const packageCategory = document.getElementById('package-category');
const packageList = document.getElementById('package-list');
const packageEmpty = document.getElementById('package-empty');
const packageCount = document.getElementById('package-count');
const clipboardStatus = document.getElementById('package-clipboard-status');
const categoryLabels = new Map(packageGroups.map(({ id, label }) => [id, label]));
const packageDocs = (entry) => registry + (entry.path ?? `${entry.name}/${entry.version}`);
for (const { id, label } of packageGroups) {
  const option = element('option', '', label);
  option.value = id;
  packageCategory.append(option);
}

function packageItem(entry) {
  const row = element('li', 'package-row');
  const identity = element('div', 'package-identity');
  const name = element('h3');
  name.append(link(entry.name, packageDocs(entry), 'package-title'));
  identity.append(
    name,
    element('p', 'package-meta', `${entry.version} · ${categoryLabels.get(entry.group)}`),
  );
  const summary = element('div', 'package-summary');
  summary.append(element('p', 'package-purpose', entry.description));
  if (entry.usage) summary.append(element('p', 'package-use', entry.usage));
  if (entry.note) summary.append(element('p', 'package-note', entry.note));
  const tools = element('div', 'package-tools');
  const copy = element('button', 'package-copy', 'Copy install');
  copy.type = 'button';
  copy.setAttribute('aria-label', `Copy install command for ${entry.name}`);
  const command = element('code', '', `saanru install ${entry.name}`);
  copy.addEventListener('click', async () => {
    try {
      await navigator.clipboard.writeText(command.textContent);
      clipboardStatus.textContent = `Copied ${command.textContent}`;
      copy.textContent = 'Copied ✓';
    } catch {
      const selection = window.getSelection();
      const range = document.createRange();
      range.selectNodeContents(command);
      selection.removeAllRanges();
      selection.addRange(range);
      clipboardStatus.textContent = `Selected ${entry.name}'s install command. Copy it to your clipboard.`;
      copy.textContent = 'Selected';
    }
    window.setTimeout(() => {
      copy.textContent = 'Copy install';
    }, 2000);
  });
  tools.append(command, copy);
  const recipe = packageRecipes.find(({ packages: names }) => names.includes(entry.name));
  if (recipe) {
    const sample = element('a', 'package-measurements', 'Example ↓');
    sample.href = '#package-examples';
    sample.setAttribute('aria-label', `View ${entry.name} package example`);
    sample.addEventListener('click', () => selectPackageRecipe(recipe.id));
    tools.append(sample);
  }
  if (measuredNames.includes(entry.name)) {
    const measurements = element('a', 'package-measurements', 'Benchmarks ↗');
    measurements.href = '#benchmarks';
    measurements.setAttribute('aria-label', `View ${entry.name} package benchmarks`);
    measurements.addEventListener('click', () => openPackageBenchmark(entry.name));
    tools.append(measurements);
  }
  row.append(identity, summary, tools);
  return row;
}

function filterPackages() {
  const terms = packageSearch.value.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const visible = packages.filter((entry) => {
    const text = [
      entry.name,
      entry.version,
      entry.description,
      entry.usage,
      entry.note,
      categoryLabels.get(entry.group),
    ]
      .join(' ')
      .toLowerCase();
    return (
      (!packageCategory.value || entry.group === packageCategory.value) &&
      terms.every((term) => text.includes(term))
    );
  });
  packageList.replaceChildren(...visible.map(packageItem));
  packageCount.textContent = `${visible.length} of ${packages.length} packages`;
  packageEmpty.hidden = visible.length > 0;
  clipboardStatus.textContent = '';
}
packageSearch.addEventListener('input', filterPackages);
packageCategory.addEventListener('change', filterPackages);
filterPackages();
document.getElementById('package-catalog').hidden = false;
document
  .getElementById('package-benchmark-link')
  .addEventListener('click', () => openPackageBenchmark(measuredPackage));

const selectPackageRecipe = tabs(
  'package-recipe-tabs',
  'package-recipe-panel',
  packageRecipes,
  (panel, example) => {
    const source = element('div', 'lab-source');
    const header = element('div', 'pane-head', `src/${example.file}`);
    const download = element('a', 'mini-link', 'Download source ↓');
    download.href = `examples/packages/${example.id}.snru`;
    download.download = example.file;
    header.append(download);
    const code = element('pre');
    decorateCode(code, example.source);
    source.append(header, code);
    const output = element('div', 'lab-output');
    const content = element('div', 'action-content');
    content.append(
      element('h3', '', example.title),
      element('p', '', example.description),
      codeBlock(example.command, 'command'),
      codeBlock(example.result, 'result-block'),
    );
    if (example.note) content.append(element('p', '', example.note));
    for (const packageName of example.packages) {
      const entry = packages.find(({ name }) => name === packageName);
      content.append(link(`${entry.name} documentation`, packageDocs(entry)));
    }
    output.append(element('div', 'pane-head', 'Install and run'), content);
    panel.append(source, output);
  },
);

const copyButton = document.getElementById('copy-start');
let installCommand;
let copyMessage;
const initialInstall = navigator.userAgent.includes('Windows') ? 'windows' : 'unix';
tabs(
  'start-tabs',
  'start-panel',
  install,
  (panel, platform) => {
    installCommand = platform.command;
    panel.append(codeBlock(installCommand));
    copyButton.textContent = 'Copy ⎘';
    window.clearTimeout(copyMessage);
  },
  initialInstall,
);
copyButton.addEventListener('click', async () => {
  try {
    await navigator.clipboard.writeText(installCommand);
    copyButton.textContent = 'Copied ✓';
  } catch {
    const command = document.querySelector('#start-panel code');
    const range = document.createRange();
    range.selectNodeContents(command);
    const selection = window.getSelection();
    selection.removeAllRanges();
    selection.addRange(range);
    copyButton.textContent = 'Selected';
  }
  window.clearTimeout(copyMessage);
  copyMessage = window.setTimeout(() => {
    copyButton.textContent = 'Copy ⎘';
  }, 1900);
});

const mobileNav = document.querySelector('.mobile-nav');
for (const entry of mobileNav.querySelectorAll('a')) {
  entry.addEventListener('click', () => {
    mobileNav.open = false;
  });
}

drawProofField(document.getElementById('proof-field'));
