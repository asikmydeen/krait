// What a page needs of `runtime/web.js` beyond the output of the program.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { start } from '../../runtime/web.js';

const bytes = readFileSync(process.argv[2]), shown = [], written = [], told = [];
const print = console.log;
console.log = text => shown.push(text);
console.error = text => shown.push(text);

// A page has its turn while the program is busy, and sees each line of the console once.
let last = performance.now(), longest = 0, turns = 0;
const clock = setInterval(() => { const now = performance.now(); longest = Math.max(longest, now - last); last = now; turns++; }, 1);
let host;
const status = await start(new Response(bytes, { headers: { 'content-type': 'application/wasm' } }), h => {
  host = h;
  h.files.set('given.txt', new TextEncoder().encode('from the page'));
  h.onwrite = path => written.push(path);
  h.fail = text => told.push(text);
  return {};
});
clearInterval(clock);
assert.equal(status, 2);
assert.equal(shown[0], 'busy true');
assert.equal(shown[1], 'no end of a linefile 11 false from the page');
assert.deepEqual(written, ['notes/a.txt', 'notes/a.txt']);
assert.equal(new TextDecoder().decode(host.files.get('notes/a.txt')), 'one\ntwo ä\n');
// The error is what a terminal shows, and whoever wants to show it in the page has it once.
assert.equal(told.length, 1);
assert.match(told[0], /^runtime error\[E_RUNTIME_BOUNDS\] \(bounds\) in `main`: index \d+ out of bounds for array of length 3\n  --> .*host\.snru:\d+:\d+$/);
assert.ok(turns > 10, `the page had ${turns} turns`);

// Without what keeps the stacks there is one message, and nothing runs.
const { Suspending } = WebAssembly;
delete WebAssembly.Suspending;
shown.length = told.length = 0;
assert.equal(await start(bytes, h => { h.fail = text => told.push(text); }), 1);
assert.deepEqual(shown, told);
assert.deepEqual(told, ['this program needs a newer browser: Chrome or Edge 137, Firefox 153, Safari 27, or a later one']);
WebAssembly.Suspending = Suspending;

// Nor for what is not there.
told.length = 0;
assert.equal(await start(Promise.resolve(new Response('', { status: 404 })), h => { h.fail = text => told.push(text); }), 1);
assert.match(told[0], /^the program did not arrive: .*404/);
print(`the page had ${turns} turns, ${longest.toFixed(1)} ms apart at most`);
process.exit(0);
