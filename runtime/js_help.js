// The part of `js.c` that is easier said in JavaScript. What it gives has the order of the
// names in `saanru_js_helper` there.
(settle, write, idle, root, guests, name) => {
  'use strict';
  const get = process.getBuiltinModule ?? require;
  const path = get('node:path'), url = get('node:url'), vm = get('node:vm'), fs = get('node:fs'), modules = get('node:module');
  const { inspect, types } = get('node:util');
  const anchor = path.join(root, 'package.json'), found = modules.createRequire(anchor);
  // `import()` in this code works as in a file with its name.
  const dynamic = { importModuleDynamically: vm.constants?.USE_MAIN_CONTEXT_DEFAULT_LOADER };
  const load = vm.compileFunction('return import(name)', ['name'], { filename: path.join(root, 'saanru.js'), ...dynamic });

  // Libraries expect the name of the script there.
  process.argv.splice(1, 0, name);
  const warn = process.emitWarning;
  process.emitWarning = (text, kind, ...rest) => (kind?.type ?? kind) === 'ExperimentalWarning' ? undefined : warn.call(process, text, kind, ...rest);

  // The installed packages are there for every file of the program.
  const elsewhere = (name, e) => /^(\.|\/|[a-z]+:)/.test(name) || !/MODULE_NOT_FOUND$/.test(e?.code);
  if (modules.registerHooks) {
    modules.registerHooks({
      resolve(name, context, next) {
        try { return next(name, context); }
        catch (e) {
          if (elsewhere(name, e) || context.parentURL?.includes('/node_modules/') || context.parentURL === url.pathToFileURL(anchor).href) throw e;
          if (context.conditions.includes('require')) return { url: url.pathToFileURL(found.resolve(name)).href, shortCircuit: true };
          return next(name, { ...context, parentURL: url.pathToFileURL(anchor).href });
        }
      },
    });
  } else {
    const before = process.env.NODE_PATH;
    process.env.NODE_PATH = [path.join(root, 'node_modules'), before].filter(Boolean).join(path.delimiter);
    modules.Module._initPaths();
    if (before === undefined) delete process.env.NODE_PATH; else process.env.NODE_PATH = before;
  }

  // One buffer for what the program and JavaScript write, so that it comes out in order. A
  // stream of Node would also make a pipe one that does not block, for everybody.
  for (const [stream, fd] of [['stdout', 1], ['stderr', 2]]) {
    const old = Object.getOwnPropertyDescriptor(process, stream);
    let made;
    const make = () => {
      let kind;
      try { kind = fs.fstatSync(fd); } catch { return old.get.call(process); }
      if (!kind.isFIFO() && !kind.isSocket()) {
        const own = old.get.call(process), put = own.write;
        own.write = function (...a) { write(fd); return put.apply(this, a); };
        return own;
      }
      const { Writable } = get('node:stream');
      const own = new Writable({ decodeStrings: true, write(bytes, _, done) { write(fd, bytes); done(); }, destroy(e, done) { done(e); } });
      return Object.assign(own, { fd, _isStdio: true, _type: 'pipe', destroySoon: own.destroy });
    };
    Object.defineProperty(process, stream, { configurable: true, enumerable: true, get: () => made ??= make() });
  }
  process.on('beforeExit', idle);

  // `import x from 'x'` and `import * as x from 'x'` in one.
  const whole = m => {
    if (m === null || typeof m !== 'object' || !(types.isModuleNamespaceObject(m) || m.__esModule) || !('default' in m)) return m;
    const main = m.default;
    if (main === null || typeof main !== 'object' && typeof main !== 'function') return m;
    const others = Object.keys(m).filter(k => k !== 'default' && k !== 'module.exports');
    if (others.every(k => k in main)) return main;
    return new Proxy(main, { get: (t, k) => k in t ? t[k] : m[k], has: (t, k) => k in t || k in m });
  };
  const missing = (e, name) => {
    const [pkg] = /^(@[^/]+\/)?[^/]*/.exec(name);
    if (e instanceof Error && !elsewhere(name, e)) {
      e.message = e.message.split('\n')[0];
      if (e.message.includes(`'${name}'`) || e.message.includes(`'${pkg}'`)) e.message += `; \`saanru install npm ${pkg}\` adds it`;
    }
    return e;
  };
  const only_import = ['ERR_REQUIRE_ESM', 'ERR_REQUIRE_ASYNC_MODULE', 'ERR_PACKAGE_PATH_NOT_EXPORTED'];
  const known = new Map();
  const module = way => {
    const at = way.indexOf(':'), kind = way.slice(0, at), name = way.slice(at + 1);
    if (kind === 'js') {
      if (!(name in globalThis)) throw new ReferenceError(`${name} is not defined`);
      return globalThis[name];
    }
    if (kind === 'own') return own(guests[name]);
    if (known.has(way)) return known.get(way);
    let m;
    try { m = whole(found(kind === 'node' ? 'node:' + name : name)); }
    catch (e) {
      if (!only_import.includes(e?.code)) throw missing(e, name);
      m = load(path.isAbsolute(name) ? url.pathToFileURL(name).href : name).then(m => (known.set(way, whole(m)), whole(m)));
    }
    known.set(way, m);
    return m;
  };
  // The code that a file of the program has in JavaScript.
  const own = g => {
    if (!g.exports) {
      const full = path.join(g.dir, path.basename(g.file)), exports = {};
      const run = vm.compileFunction(g.code, ['exports', 'require', '__filename', '__dirname', 'saanru'], { filename: full, ...dynamic });
      // The standard library has no folder.
      run(exports, path.isAbsolute(full) ? modules.createRequire(full) : found, full, g.dir, module);
      g.exports = exports;
    }
    return g.exports;
  };

  const site = (source, names, file, line, col) => {
    const make = new vm.Script(source, { filename: file, lineOffset: line - 1, columnOffset: col - 1, ...dynamic }).runInThisContext();
    const all = JSON.parse(names).map(module);
    return all.some(types.isPromise) ? Promise.all(all).then(all => make(...all)) : make(...all);
  };
  const wait = (p, w) => {
    if (p === null || typeof p !== 'object' && typeof p !== 'function' || typeof p.then !== 'function') return false;
    p.then(v => settle(w, v, false), e => settle(w, e, true));
    return true;
  };
  const items = x => typeof x === 'object' && x !== null && typeof x[Symbol.iterator] === 'function' && !(x instanceof Map) ? [...x] : undefined;
  const pairs = x => typeof x !== 'object' || x === null || Array.isArray(x) ? undefined : (x instanceof Map ? [...x] : Object.entries(x)).flat(1);
  const numbers = a => {
    const n = a.length, out = new Float64Array(n);
    for (let i = 0; i < n; i++) {
      if (typeof a[i] !== 'number') return undefined;
      out[i] = a[i];
    }
    return out;
  };
  const list = a => Array.from(a);
  const show = x => typeof x === 'string' ? x : inspect(x);
  const say = e => {
    if (!(e instanceof Error)) return show(e);
    let text = String(e);
    if (!e.message && e.errors) text += ': ' + e.errors.map(say).join('; ');
    return e.cause === undefined ? text : `${text} (${say(e.cause)})`;
  };
  const explain = (e, last) => {
    if (last && e instanceof Error) {
      const lines = String(e.stack).split('\n').filter(l => /^\s+at /.test(l) && !/node:internal|\[eval\]/.test(l));
      if (lines.length > 1) process.stderr.write([String(e), ...lines, ''].join('\n'));
    }
    // The caller has it as a text of C.
    return say(e).replaceAll('\0', '\\0');
  };
  const exit = code => process.exit(code);
  // What a value is, for whom it is not the right one.
  const kind = x => {
    if (x === null || x === undefined) return String(x);
    if (types.isPromise(x)) return 'a Promise, whose value `.await` gives';
    if (typeof x === 'number' || typeof x === 'bigint') return String(x);
    if (typeof x !== 'object') return `a ${typeof x}`;
    const type = x.constructor?.name ?? 'object';
    return `${/^[AEIOU]/i.test(type) ? 'an' : 'a'} ${type}`;
  };
  return [site, wait, items, pairs, numbers, list, show, explain, exit, kind];
}
