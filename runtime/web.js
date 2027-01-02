// What a program for the web finds around it: its start, its output, its clock and the stacks of its
// tasks, for a page and for Node.js. `src/wasi.rs` makes the module and `runtime/task.c` says who goes on.
// Each task is a promise of JavaScript whose stack the browser keeps (JavaScript Promise Integration).

const NEEDS = 'this program needs a newer browser: Chrome or Edge 137, Firefox 153, Safari 27, or a later one';
const NO_CALL = 52, BAD_FILE = 8, NO_FILE = 44, BAD_SEEK = 28, READ_ONLY = 69;

/** Runs `source`: a compiled module, bytes, a `Response` or a promise of any of those. Each of `more` gets the host, which it
    may change, and gives other functions of `saanru_web`. Resolves with the exit status. */
export async function start(source, ...more) {
  let program = {}, ring = null, status = null, over, error = '';
  const ended = new Promise(resolve => { over = resolve; });
  const seats = [];              // for the number of each stack that rests, what lets it go on
  const read = new TextDecoder();
  const lines = [null, consoleLines(console.log), consoleLines(console.error)];
  let view = new DataView(new ArrayBuffer(0)), all = new Uint8Array(view.buffer);
  // A memory that grew has another buffer.
  const data = () => { if (view.buffer !== program.memory.buffer) see(); return view; };
  const bytes = () => { if (all.buffer !== program.memory.buffer) see(); return all; };
  const see = () => { view = new DataView(program.memory.buffer); all = new Uint8Array(view.buffer); };

  const host = {
    exports: null, args: ['app'], files: new Map(), page: globalThis.location?.href,
    readOnlyFiles: false,
    memory: () => program.memory,
    /** Ends the wait of the program, if every task of it waits. */
    ring() { const r = ring; ring = null; r?.(); },
    text: (at, length) => read.decode(bytes().subarray(at, at + length)),
    write: (to, part) => lines[to](part),
    onwrite() {},
    /** Is told of an error that ended the program. The console has it already. */
    fail() {},
  };
  const others = more.map(one => one(host));
  const failed = message => { console.error(message); host.fail(message); return 1; };

  // The program is over. What it would do next is an instruction that no `try` in it can catch, as nothing
  // else that comes from here is.
  const exit = code => {
    if (status !== null) return;
    status = code;
    lines[1](), lines[2]();
    const last = error.slice(Math.max(0, error.lastIndexOf('runtime error'))).trimEnd();
    if (code && last) host.fail(last);
    over(code);
  };
  const broke = e => {
    if (status !== null) return;
    // The stack of the browser is full: the program says so itself, as it does for its own.
    if (/call stack|recursion/.test(e?.message)) try { program.saanru_web_over(); } catch { if (status !== null) return; }
    // Firefox keeps somewhat more than 1,000.
    const full = /too many continuation stacks/.test(e?.message);
    failed(full ? 'runtime error[E_RUNTIME_UNSUPPORTED] (unsupported) in `async`: the browser keeps no more stacks for tasks'
      : `runtime error: ${e?.message ?? e}${e?.stack ? `\n${e.stack}` : ''}`);
    status = full ? 2 : 134;
    over(status);
  };

  const enter = () => { program.saanru_web_enter().then(go, broke); };
  // The name of a stack is twice its number, and one more if it has yet to begin.
  const go = to => {
    if (to & 1) return enter();
    const goes = seats[to >> 1];
    seats[to >> 1] = null;
    goes();
  };
  const imports = {
    now: () => performance.now(),
    switch: (from, to) => new Promise(resolve => {
      seats[from >> 1] = resolve;
      // This stack has to rest before another one begins.
      if (to & 1) queueMicrotask(enter); else go(to);
    }),
    // Until `host.ring`, and at most `ms` unless that is negative.
    wait: ms => new Promise(resolve => {
      ring = resolve;
      if (ms === 0) soon(resolve);
      else if (ms > 0) {
        const timer = setTimeout(host.ring, Math.min(Math.ceil(ms), 0x7fffffff));
        ring = () => { clearTimeout(timer); resolve(); };
      }
    }),
  };

  let module;
  try {
    module = await compile(source = await source);
    // Whoever puts new files on the server does that while somebody loads the page, and caches keep old ones.
    if (isOther(module, source)) {
      module = await compile(source = await fetch(source.url, { cache: 'reload' }));
      if (isOther(module, source)) {
        if (sessionStorage.saanru_mark === source.url) throw new Error('app.js and app.wasm on the server are not of one build');
        sessionStorage.saanru_mark = source.url;
        location.reload();
        return ended;
      }
    }
  } catch (e) { return failed(e instanceof WebAssembly.CompileError ? `${NEEDS} (${e.message})` : `the program did not arrive: ${e.message}`); }
  const waits = WebAssembly.Module.imports(module).some(i => i.module === 'saanru_web' && (i.name === 'switch' || i.name === 'wait'));
  if (waits && !('Suspending' in WebAssembly)) return failed(NEEDS);
  if (waits) for (const name of ['switch', 'wait']) imports[name] = new WebAssembly.Suspending(imports[name]);
  Object.assign(imports, ...others);
  if (waits) for (const name in imports) if (imports[name].waits) imports[name] = new WebAssembly.Suspending(imports[name]);
  const system = wasi(host, data, bytes, exit, part => { error = (error + read.decode(part)).slice(-4000); });
  const instance = await WebAssembly.instantiate(module, {
    saanru_web: imports,
    wasi_snapshot_preview1: new Proxy(system, { get: (all, name) => all[name] ?? (() => NO_CALL) }),
  });
  program = host.exports = { ...instance.exports };
  if (waits) for (const name of ['_start', 'saanru_web_enter']) if (program[name]) program[name] = WebAssembly.promising(program[name]);
  try { Promise.resolve(program._start()).then(() => exit(0), broke); } catch (e) { broke(e); }
  return ended;
}

async function compile(source) {
  if (source instanceof WebAssembly.Module) return source;
  if (typeof Response === 'undefined' || !(source instanceof Response)) return WebAssembly.compile(source);
  if (!source.ok) throw new Error(`${source.url}: ${source.status}`);
  // Compiled while it arrives, if the server says what it is.
  if (source.headers.get('content-type')?.startsWith('application/wasm')) return WebAssembly.compileStreaming(source);
  return WebAssembly.compile(await source.arrayBuffer());
}

/** Whether it is not the module that the address names: `src/web.rs` writes the mark into both. */
function isOther(module, source) {
  const wanted = /\?v=(\w+)$/.exec(source.url ?? ''), is = WebAssembly.Module.customSections(module, 'saanru_mark')[0];
  return !!wanted && !!is && new TextDecoder().decode(is) !== wanted[1];
}

// After what the page has to do now. A timer of 0 ms takes 4 in a browser.
let soon = then => {
  if (typeof setImmediate === 'function') { soon = setImmediate; soon(then); return; }
  const channel = new MessageChannel(), waiting = [];
  channel.port1.onmessage = () => waiting.shift()();
  soon = next => { waiting.push(next); channel.port2.postMessage(0); };
  soon(then);
};

/** Bytes as lines of the console, which has no other output. Without any, what is left of the last line. */
function consoleLines(print) {
  const reads = new TextDecoder();
  let rest = '';
  return part => {
    if (!part) { if (rest) print(rest); rest = ''; return; }
    const lines = (rest + reads.decode(part, { stream: true })).split('\n');
    rest = lines.pop();
    if (lines.length) print(lines.join('\n'));
  };
}

/** What the C library asks a system for. The files are those of `host.files`, and there are no folders. */
function wasi(host, data, bytes, exit, told) {
  const text = new TextEncoder(), open = new Map();
  let last = 3;                  // the folder `/`
  const u32 = (at, n) => data().setUint32(at, n, true), u64 = (at, n) => data().setBigUint64(at, BigInt(n), true);
  // The parts of memory in a list of them, until `each` has no more use for one.
  const parts = (list, count, each) => {
    let sum = 0;
    for (let i = 0; i < count; i++) {
      const at = data().getUint32(list + 8 * i, true), length = data().getUint32(list + 8 * i + 4, true);
      const n = each(bytes().subarray(at, at + length));
      sum += n;
      if (n < length) break;
    }
    return sum;
  };
  const strings = list => ({
    sizes: (count, size) => { u32(count, list().length); u32(size, list().reduce((n, s) => n + text.encode(s).length + 1, 0)); return 0; },
    get: (at, to) => {
      for (const s of list()) {
        const b = text.encode(s + '\0');
        u32(at, to);
        bytes().set(b, to);
        at += 4;
        to += b.length;
      }
      return 0;
    },
  });
  const args = strings(() => host.args), env = strings(() => []);
  const name = (at, length) => host.text(at, length).replace(/^(\.?\/)+/, '');
  const find = path => host.files.get(path) ?? host.files.get('/' + path);
  // Kind 4 is a file, 2 a terminal and 3 a folder.
  const stat = (to, kind, size) => { bytes().fill(0, to, to + 64); data().setUint8(to + 16, kind); u64(to + 24, 1); u64(to + 32, size); return 0; };
  const take = (file, at, list, count, done) => {
    if (!file) return BAD_FILE;
    u32(done, parts(list, count, to => {
      const from = file.data.subarray(at, at + to.length);
      to.set(from);
      at += from.length;
      return from.length;
    }));
    return 0;
  };
  return {
    args_sizes_get: args.sizes, args_get: args.get, environ_sizes_get: env.sizes, environ_get: env.get,
    clock_res_get(id, to) { u64(to, 1000); return 0; },
    clock_time_get(id, precision, to) {
      // Two parts, because all ns since 1970 are more than a number of JavaScript has digits for.
      const ms = id === 0 ? Date.now() : performance.now(), whole = Math.floor(ms);
      u64(to, BigInt(whole) * 1000000n + BigInt(Math.floor((ms - whole) * 1e6)));
      return 0;
    },
    random_get(at, length) {
      // It gives at most 65,536 bytes at once.
      for (let i = 0; i < length; i += 65536) crypto.getRandomValues(bytes().subarray(at + i, at + Math.min(length, i + 65536)));
      return 0;
    },
    proc_exit: exit,
    fd_write(fd, list, count, done) {
      const file = open.get(fd);
      if (!file && fd !== 1 && fd !== 2) return BAD_FILE;
      if (file && host.readOnlyFiles) return READ_ONLY;
      u32(done, parts(list, count, part => {
        if (fd === 2) told(part);
        if (!file) host.write(fd, part);
        else {
          const at = file.adds ? file.data.length : file.at, end = at + part.length;
          if (end > file.data.length) { const more = new Uint8Array(end); more.set(file.data); file.data = more; }
          file.data.set(part, at);
          file.at = end;
          file.written = true;
        }
        return part.length;
      }));
      return 0;
    },
    fd_read(fd, list, count, done) {
      if (fd === 0) { u32(done, 0); return 0; }
      const file = open.get(fd), wrong = take(file, file?.at, list, count, done);
      if (!wrong) file.at += data().getUint32(done, true);
      return wrong;
    },
    fd_pread: (fd, list, count, at, done) => take(open.get(fd), Number(at), list, count, done),
    fd_seek(fd, by, from, to) {
      const file = open.get(fd);
      if (!file) return fd < 3 ? 70 : BAD_FILE; // a terminal has no place in it
      const at = Number(by) + [0, file.at, file.data.length][from];
      if (at < 0) return BAD_SEEK;
      u64(to, file.at = at);
      return 0;
    },
    fd_close(fd) {
      const file = open.get(fd);
      if (file?.written) { host.files.set(file.path, file.data); host.onwrite(file.path); }
      return open.delete(fd) || fd < 4 ? 0 : BAD_FILE;
    },
    fd_fdstat_get(fd, to) {
      if (fd > 3 && !open.has(fd)) return BAD_FILE;
      bytes().fill(0, to, to + 24);
      data().setUint8(to, fd < 3 ? 2 : fd === 3 ? 3 : 4);
      data().setUint16(to + 2, open.get(fd)?.adds ? 1 : 0, true);
      u64(to + 8, 0x1fffffff);
      u64(to + 16, 0x1fffffff);
      return 0;
    },
    fd_fdstat_set_flags: () => 0,
    fd_sync: () => 0,
    // A file can have any path, so each folder is there.
    path_create_directory: () => host.readOnlyFiles ? READ_ONLY : 0,
    fd_filestat_get(fd, to) {
      const file = open.get(fd);
      return file ? stat(to, 4, file.data.length) : fd < 3 ? stat(to, 2, 0) : fd === 3 ? stat(to, 3, 0) : BAD_FILE;
    },
    fd_prestat_get(fd, to) { if (fd !== 3) return BAD_FILE; u32(to, 0); u32(to + 4, 1); return 0; },
    fd_prestat_dir_name(fd, at) { bytes()[at] = 47; return 0; },
    path_filestat_get(fd, follow, at, length, to) {
      const path = name(at, length), found = find(path);
      return found ? stat(to, 4, found.length) : path === '' || path === '.' ? stat(to, 3, 0) : NO_FILE;
    },
    path_unlink_file(fd, at, length) {
      if (host.readOnlyFiles) return READ_ONLY;
      const path = name(at, length);
      return host.files.delete(path) || host.files.delete('/' + path) ? 0 : NO_FILE;
    },
    path_rename(fd, at, length, to, toAt, toLength) {
      if (host.readOnlyFiles) return READ_ONLY;
      const old = [name(at, length)].map(p => host.files.has(p) ? p : '/' + p)[0], data = host.files.get(old);
      if (!data) return NO_FILE;
      const path = name(toAt, toLength), now = host.files.has('/' + path) ? '/' + path : path;
      host.files.delete(old);
      host.files.set(now, data);
      host.onwrite(now);
      return 0;
    },
    path_open(fd, follow, at, length, how, rights, inherited, flags, to) {
      // Create, truncate, append and request write rights, respectively.
      if (host.readOnlyFiles && ((how & 9) || (flags & 1) || (rights & 64n))) return READ_ONLY;
      const path = name(at, length), found = find(path);
      if (!found && !(how & 1)) return NO_FILE;
      if (found && how & 4) return 20; // it had to be new
      const empty = !found || how & 8;
      open.set(++last, { path: host.files.has('/' + path) ? '/' + path : path, data: empty ? new Uint8Array(0) : found, at: 0, adds: !!(flags & 1), written: !!empty });
      u32(to, last);
      return 0;
    },
  };
}
