const byId = id => document.getElementById(id);
const source = byId('source');
const args = byId('args');
const example = byId('example');
const lineNumbers = byId('line-numbers');
const status = byId('status');
const summary = byId('result-summary');
const findings = byId('findings');
const streams = byId('streams');
const reset = byId('reset');
const stop = byId('stop');
const actions = ['check', 'contracts', 'run'];
const samples = new Map([
  ['signal', { source: source.defaultValue, args: '80', note: ' Try 80, then 140 to trigger the postcondition.' }],
  ['hello', { source: byId('sample-hello').content.textContent, args: '', note: '' }],
  ['sum', { source: byId('sample-sum').content.textContent, args: '', note: '' }],
]);

let active;
let engine;
let hasResults = false;

function setStatus(text, tone = '') {
  status.textContent = text;
  status.dataset.tone = tone;
}

function controls(busy) {
  for (const control of [example, reset, ...actions.map(byId)]) control.disabled = busy;
  stop.disabled = !busy;
  source.readOnly = args.readOnly = busy;
}

function updateLines() {
  const count = source.value.split('\n').length;
  lineNumbers.textContent = Array.from({ length: count }, (_, i) => i + 1).join('\n');
  lineNumbers.style.transform = `translateY(${-source.scrollTop}px)`;
}

function clearResults(text) {
  hasResults = false;
  summary.textContent = text;
  findings.replaceChildren();
  findings.hidden = streams.hidden = true;
}

function loadSample() {
  const sample = samples.get(example.value);
  source.value = sample.source;
  args.value = sample.args;
  byId('args-help').textContent = `One per line.${sample.note}`;
  source.setSelectionRange(0, 0);
  source.scrollTop = source.scrollLeft = 0;
  updateLines();
  clearResults('Run the example or inspect its contracts to get started.');
  setStatus('Ready');
}

function markEdited() {
  if (hasResults) setStatus('Edited since last result');
}

async function asset(url, signal) {
  const response = await fetch(url, { signal });
  if (!response.ok) throw new Error(`Could not load ${url.pathname.split('/').pop()} (${response.status}).`);
  return response;
}

async function loadEngine() {
  const signal = AbortSignal.timeout(20_000);
  const manifestURL = new URL('./assets/compiler.json', import.meta.url);
  const manifest = await (await asset(manifestURL, signal)).json();
  if (typeof manifest.version !== 'string' || !/^saanru-[\w.-]+\.wasm$/.test(manifest.wasm)) {
    throw new Error('The compiler manifest is invalid.');
  }
  const [wasm, script] = await Promise.all([
    asset(new URL(manifest.wasm, manifestURL), signal),
    asset(new URL('./worker.js', import.meta.url), signal),
  ]);
  const [module, workerSource] = await Promise.all([
    wasm.headers.get('Content-Type')?.split(';')[0] === 'application/wasm'
      ? WebAssembly.compileStreaming(wasm)
      : wasm.arrayBuffer().then(WebAssembly.compile),
    script.text(),
  ]);
  const url = URL.createObjectURL(new Blob([workerSource], { type: 'text/javascript' }));
  byId('engine-version').textContent = `Saanru ${manifest.version} · WebAssembly`;
  return { module, url };
}

function finish(job) {
  clearTimeout(job.timer);
  job.worker?.terminate();
  active = undefined;
  controls(false);
}

function stopJob(message, tone = '') {
  if (!active) return;
  finish(active);
  setStatus(message, tone);
  summary.textContent = 'You can edit the program or start another action.';
}

function showOutput(stdout, stderr) {
  byId('stdout').textContent = stdout;
  byId('stderr').textContent = stderr;
  byId('stdout-panel').hidden = !stdout;
  byId('stderr-panel').hidden = !stderr;
  streams.hidden = !stdout && !stderr;
}

function records(text) {
  const data = [];
  const rest = [];
  for (const line of text.split('\n')) {
    if (!line.trim()) continue;
    try {
      const value = JSON.parse(line);
      if (value?.event === 'summary' || Number.isInteger(value?.line)) {
        data.push(value);
        continue;
      }
    } catch {
      // Compiler startup messages may be plain text.
    }
    rest.push(line);
  }
  return { data, rest: rest.join('\n') };
}

function goToLine(line, column) {
  const lines = source.value.split('\n');
  const prefix = lines.slice(0, line - 1).reduce((sum, text) => sum + text.length + 1, 0);
  const selected = lines[line - 1];
  const before = [...selected].slice(0, Math.max(0, column - 1)).join('').length;
  source.focus();
  source.setSelectionRange(prefix + before, prefix + selected.length);
  const height = parseFloat(getComputedStyle(source).lineHeight);
  source.scrollTop = Math.max(0, (line - 3) * height);
  source.scrollLeft = 0;
}

function finding(record, checkedSource) {
  const item = document.createElement('li');
  const title = document.createElement('p');
  title.className = 'finding-title';
  const label = document.createElement('strong');
  const reason = record.role === 'assumption' ? 'Assumption' : record.status === 'proved'
    ? `Proved · ${record.rule}` : 'Checked at run time';
  label.textContent = record.code || reason;
  label.dataset.tone = record.code ? 'error' : record.status === 'proved' ? 'ok' : '';
  title.append(label);
  if (record.line > 0) {
    const link = document.createElement('button');
    link.type = 'button';
    link.className = 'finding-location';
    link.textContent = `Line ${record.line}`;
    if (record.file === '/main.snru' && record.line <= checkedSource.split('\n').length) {
      link.addEventListener('click', () => {
        if (source.value === checkedSource) goToLine(record.line, record.col);
        else setStatus('Check this edit to refresh source locations');
      });
      title.append(link);
    } else {
      const location = document.createElement('span');
      location.textContent = `${record.file}:${record.line}`;
      title.append(location);
    }
  }
  const text = document.createElement('p');
  text.className = 'finding-text';
  text.textContent = record.message || `${record.fn} · ${record.kind} { ${record.text} }`;
  item.append(title, text);
  findings.append(item);
}

function showResult(job, result) {
  const { command, source: checkedSource } = job;
  const { code, stdout, stderr } = result;
  const ran = command === 'run';
  const { data, rest } = records(ran ? stderr : stdout);
  const report = data.find(record => record.event === 'summary');
  const rows = data.filter(record => record.code || record.role);
  for (const record of rows) finding(record, checkedSource);
  findings.hidden = rows.length === 0;
  showOutput(ran ? stdout : '', ran ? rest : [stderr, rest].filter(Boolean).join('\n'));
  hasResults = true;

  if (ran) {
    setStatus(`Exit ${code}`, code === 0 ? 'ok' : 'error');
    if (rows.some(record => record.phase && record.phase !== 'runtime')) {
      summary.textContent = 'The compiler found a problem before running this program.';
    } else {
      summary.textContent = code === 0 ? 'Program finished.' : 'Program exited with an error.';
    }
  } else if (code !== 0) {
    setStatus('Check failed', 'error');
    summary.textContent = 'The compiler found a problem in this program.';
  } else if (report?.contracts) {
    const { proved, unproved } = report.contracts;
    setStatus('Checked', 'ok');
    summary.textContent = `${proved} proved · ${unproved} checked at run time`;
  } else {
    setStatus('Contracts checked', 'ok');
    const proved = rows.filter(record => record.role !== 'assumption' && record.status === 'proved').length;
    const open = rows.filter(record => record.role !== 'assumption' && record.status === 'runtime-checked').length;
    summary.textContent = rows.length ? `${proved} proved · ${open} checked at run time` : 'This program has no contracts.';
  }
}

async function execute(command) {
  if (active) return;
  const job = { command, source: source.value, args: args.value ? args.value.split('\n') : [] };
  active = job;
  controls(true);
  clearResults('Readying the compiler…');
  setStatus('Loading');
  try {
    engine ??= loadEngine().catch(error => { engine = undefined; throw error; });
    const { module, url } = await engine;
    if (active !== job) return;
    job.worker = new Worker(url, { type: 'module' });
    const progress = { check: 'Checking source…', contracts: 'Checking contracts…', run: 'Running program…' };
    setStatus(progress[command]);
    summary.textContent = 'Saanru is working in this browser.';
    job.timer = setTimeout(() => {
      stopJob('Time limit reached', 'error');
      summary.textContent = 'This action exceeded five seconds.';
    }, 5000);
    job.worker.onmessage = ({ data }) => {
      if (active !== job) return;
      finish(job);
      if (data.kind === 'result') showResult(job, data);
      else if (data.kind === 'output-limit') {
        setStatus('Output limit reached', 'error');
        summary.textContent = 'This action exceeded 48 KiB of output.';
        showOutput(data.stdout, data.stderr);
      } else {
        setStatus('Action failed', 'error');
        summary.textContent = data.message;
      }
    };
    job.worker.onerror = event => {
      if (active !== job) return;
      event.preventDefault();
      stopJob('Worker stopped', 'error');
      summary.textContent = event.message || 'The compiler worker could not start. Try again.';
    };
    job.worker.postMessage({ module, command, source: job.source, args: job.args });
  } catch (error) {
    if (active !== job) return;
    finish(job);
    setStatus('Could not start', 'error');
    summary.textContent = error.message;
  }
}

for (const action of actions) byId(action).addEventListener('click', () => execute(action));
example.addEventListener('change', loadSample);
reset.addEventListener('click', loadSample);
stop.addEventListener('click', () => {
  stopJob('Stopped');
  byId('run').focus();
});
source.addEventListener('input', () => { updateLines(); markEdited(); });
source.addEventListener('scroll', () => {
  lineNumbers.style.transform = `translateY(${-source.scrollTop}px)`;
});
args.addEventListener('input', markEdited);
document.querySelector('.play-editor').addEventListener('keydown', event => {
  if (event.key === 'Enter' && (event.ctrlKey || event.metaKey) && !event.repeat) {
    event.preventDefault();
    execute('run');
  }
});

const initialExample = new URL(location.href).searchParams.get('example');
if (samples.has(initialExample)) example.value = initialExample;
loadSample();
controls(false);
