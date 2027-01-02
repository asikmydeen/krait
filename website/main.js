import { start } from './wasi.js?rev=saanru-site';
import { drawProofField } from './proof-field.js?rev=saanru-site';

async function moduleFor(path) {
  const response = await fetch(new URL(path, import.meta.url));
  if (!response.ok) throw new Error('Could not load ' + path);
  return WebAssembly.compile(await response.arrayBuffer());
}

let compiledBehavior;
async function behavior(...args) {
  compiledBehavior ??= moduleFor('./behavior.wasm');
  const module = await compiledBehavior;
  const decoder = new TextDecoder();
  let output = '';
  const code = await start(module, (host) => {
    host.args = ['site', ...args];
    host.write = (fd, bytes) => {
      if (fd === 1) output += decoder.decode(bytes, { stream: true });
    };
    return {};
  });
  if (code) throw new Error('Saanru site action failed with status ' + code);
  return (output + decoder.decode()).trim();
}

const activate = new Map();
function tabs(listId, panelId, onSelect = () => {}) {
  const list = document.getElementById(listId);
  const container = document.getElementById(panelId);
  const buttons = [...list.querySelectorAll('[data-tab]')];
  const panels = [...container.children].filter((panel) => panel.hasAttribute('data-panel'));
  const targets = new Map(panels.map((panel) => [panel.dataset.panel, panel]));
  let request = 0;

  const select = (id, focus = false) => {
    const panel = targets.get(id);
    if (!panel) return;
    request++;
    for (const button of buttons) {
      const selected = button.dataset.tab === id;
      button.setAttribute('aria-selected', String(selected));
      button.tabIndex = selected ? 0 : -1;
      if (selected && focus) button.focus({ preventScroll: true });
    }
    for (const candidate of panels) candidate.hidden = candidate !== panel;
    onSelect(panel);
  };

  list.setAttribute('role', 'tablist');
  list.hidden = false;
  buttons.forEach((button, index) => {
    const panel = targets.get(button.dataset.tab);
    button.setAttribute('role', 'tab');
    panel.setAttribute('role', 'tabpanel');
    panel.setAttribute('aria-labelledby', button.id);
    panel.tabIndex = 0;
    activate.set(panel, () => select(button.dataset.tab));
    button.addEventListener('click', () => select(button.dataset.tab));
    button.addEventListener('keydown', async (event) => {
      if (!['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key)) return;
      event.preventDefault();
      const revision = ++request;
      try {
        const at = Number(await behavior('tab', String(index), String(buttons.length), event.key));
        if (request === revision && buttons[at]) select(buttons[at].dataset.tab, true);
      } catch (error) {
        console.error(error);
      }
    });
  });

  select(buttons[0].dataset.tab);
  return select;
}

const selectBenchmark = tabs('bench-tabs', 'bench-panel');
const selectPackageChart = tabs('package-chart-tabs', 'package-chart-panel');
const selectRecipe = tabs('package-recipe-tabs', 'package-recipe-panel');
const selectInstall = tabs('start-tabs', 'start-panel');
tabs('interop-tabs', 'interop-panel');

function showSource(id) {
  const display = document.getElementById(id);
  return (panel) => {
    const source = panel.querySelector('[data-source] code');
    if (source) display.replaceChildren(source.cloneNode(true));
  };
}

tabs('contract-tabs', 'contract-panel', showSource('signal-code'));
tabs('agent-tabs', 'agent-panel', showSource('agent-code'));

for (const link of document.querySelectorAll('[data-bench-group]')) {
  link.addEventListener('click', () => selectBenchmark(link.dataset.benchGroup));
}
function openPackageChart(name) {
  selectBenchmark('packages');
  selectPackageChart(name);
}
for (const link of document.querySelectorAll('[data-benchmark]')) {
  link.addEventListener('click', () => openPackageChart(link.dataset.benchmark));
}
for (const link of document.querySelectorAll('[data-package-recipe]')) {
  link.addEventListener('click', () => selectRecipe(link.dataset.packageRecipe));
}

function showAnchor() {
  const target = document.getElementById(location.hash.slice(1));
  if (!target) return;
  const ancestors = [];
  for (let parent = target; parent; parent = parent.parentElement) {
    if (activate.has(parent)) ancestors.push(activate.get(parent));
  }
  for (const reveal of ancestors.reverse()) reveal();
  target.scrollIntoView({ behavior: 'instant' });
}
window.addEventListener('hashchange', showAnchor);
if (location.hash) requestAnimationFrame(showAnchor);

const choices = [...document.querySelectorAll('[data-contract-input]')];
const results = [...document.querySelectorAll('[data-contract-result]')];
function selectInput(value) {
  for (const choice of choices) {
    choice.setAttribute('aria-pressed', String(choice.dataset.contractInput === value));
  }
  for (const result of results) result.hidden = result.dataset.contractResult !== value;
}
for (const choice of choices) {
  choice.parentElement.hidden = false;
  choice.addEventListener('click', () => selectInput(choice.dataset.contractInput));
}
selectInput(choices[0].dataset.contractInput);

const catalog = [...document.querySelectorAll('[data-package]')];
const catalogArgs = catalog.flatMap((row) => [row.dataset.packageGroup, row.dataset.packageText]);
const packageSearch = document.getElementById('package-search');
const packageCategory = document.getElementById('package-category');
const packageCount = document.getElementById('package-count');
const packageEmpty = document.getElementById('package-empty');
const clipboardStatus = document.getElementById('package-clipboard-status');
let lastSearch = 0;

async function filterPackages() {
  const revision = ++lastSearch;
  const query = packageSearch.value;
  const category = packageCategory.value;
  let visible;
  try {
    visible = await behavior('catalog', query, category, ...catalogArgs);
    if (visible.length !== catalog.length || /[^01]/.test(visible)) {
      throw new Error('Saanru returned an invalid catalog selection');
    }
  } catch (error) {
    if (revision === lastSearch)
      packageCount.textContent = 'Package search is temporarily unavailable.';
    console.error(error);
    return;
  }
  if (revision !== lastSearch) return;
  catalog.forEach((row, index) => {
    row.hidden = visible[index] !== '1';
  });
  const count = catalog.filter((row) => !row.hidden).length;
  packageCount.textContent = count + ' of ' + catalog.length + ' packages';
  packageEmpty.hidden = count !== 0;
  clipboardStatus.textContent = '';
}

document.querySelector('.package-toolbar').hidden = false;
packageSearch.addEventListener('input', filterPackages);
packageCategory.addEventListener('change', filterPackages);
if (packageSearch.value || packageCategory.value) filterPackages();

const copyTimers = new WeakMap();
function copyFrom(button, findCode, status) {
  const label = button.textContent.trim();
  button.hidden = false;
  button.addEventListener('click', async () => {
    const code = findCode();
    if (!code) return;
    try {
      await navigator.clipboard.writeText(code.textContent);
      button.textContent = 'Copied ✓';
      if (status) status.textContent = 'Copied ' + code.textContent;
    } catch {
      const range = document.createRange();
      range.selectNodeContents(code);
      const selection = window.getSelection();
      selection.removeAllRanges();
      selection.addRange(range);
      button.textContent = 'Selected';
      if (status) status.textContent = 'Command selected. Copy it to your clipboard.';
    }
    window.clearTimeout(copyTimers.get(button));
    copyTimers.set(
      button,
      setTimeout(() => {
        button.textContent = label;
      }, 1900),
    );
  });
}

for (const button of document.querySelectorAll('[data-copy-package]')) {
  copyFrom(
    button,
    () => button.closest('[data-package]').querySelector('.package-tools code'),
    clipboardStatus,
  );
}
copyFrom(document.getElementById('copy-start'), () =>
  document.querySelector('#start-panel > [data-panel]:not([hidden]) code'),
);
behavior('platform', navigator.userAgent).then(selectInstall).catch(console.error);

const pixel = document.querySelector('[data-pixel-demo]');
const pixelInput = pixel.querySelector('[data-pixel-input]');
const pixelOutput = pixel.querySelector('[data-pixel-output]');
const pixelSwatch = pixel.querySelector('[data-pixel-swatch]');
pixel.hidden = false;
moduleFor('./examples/intensity.wasm')
  .then((module) => WebAssembly.instantiate(module))
  .then(({ exports }) => {
    const update = () => {
      const green = Number(pixelInput.value);
      pixelSwatch.style.backgroundColor = 'rgb(18, ' + green + ', 120)';
      pixelOutput.value = green + '² = ' + (exports.saanru_scalar(0x120078 | (green << 8)) >>> 0);
    };
    pixelInput.disabled = false;
    pixelInput.addEventListener('input', update);
    update();
  })
  .catch(() => {
    pixelOutput.value = 'Wasm unavailable';
  });

const mobileNav = document.querySelector('.mobile-nav');
for (const link of mobileNav.querySelectorAll('a')) {
  link.addEventListener('click', () => {
    mobileNav.open = false;
  });
}

moduleFor('./trace.wasm')
  .then((module) => WebAssembly.instantiate(module))
  .then(({ exports }) =>
    drawProofField(document.getElementById('proof-field'), exports.saanru_scalar),
  )
  .catch(console.error);
