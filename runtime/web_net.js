// The requests and WebSockets of `std::http` in a page. `runtime/web_net.c` is the other half, and gives each a number.
// What a page may not do ends as an error with words that say so, as far as the browser tells.

// So much may wait here for a program that does not read, or for a server that does not take it.
const NET_MOST = 1 << 20;

/** Gives the functions that a program with requests needs. `host` is what `start` in `web.js` has. */
export function net(host) {
  const all = new Map(), write = new TextEncoder();
  // A text can start with the mark that a decoder leaves out unless it is told.
  const read = new TextDecoder('utf-8', { ignoreBOM: true });
  const bytes = (at, n) => new Uint8Array(host.memory().buffer, at >>> 0, n);
  const text = (at, n) => read.decode(bytes(at, n));
  // Header fields are bytes, and a browser wants a sign for each.
  const signs = (at, n) => { let s = ''; for (const b of bytes(at, n)) s += String.fromCharCode(b); return s; };
  const lines = fields => fields.split('\r\n').filter(Boolean).map(line => { const at = line.indexOf(': '); return [line.slice(0, at), line.slice(at + 2)]; });
  const news = (id, o) => { if (all.get(id) === o) { host.exports.saanru_web_net(id); host.ring(); } };
  const isOffline = () => globalThis.navigator?.onLine === false;

  // The browser gives a reason only to its console. For a request that it could send there are no others.
  function unknown(to) {
    const home = host.page && new URL(host.page).origin;
    if (isOffline()) return 'there is no network';
    if (!home || to.origin === home) return 'the server cannot be reached';
    return `the server cannot be reached, or does not allow pages of ${home} (CORS); the console of the browser says which`;
  }

  async function ask(id, o, body) {
    try {
      const { method, url } = o, to = new URL(url, host.page), given = lines(o.fields);
      if (body && (method === 'GET' || method === 'HEAD')) throw new Error(`a browser sends no body with \`${method}\``);
      let request, answer;
      try {
        request = new Request(to, { method, headers: given, body, redirect: o.follows ? 'follow' : 'manual', signal: o.stop.signal });
      } catch (e) { throw new Error(`the browser does not send this: ${e.message}`); }
      // It takes these from nobody, and does not say so.
      const lost = given.find(([name]) => !request.headers.has(name));
      if (lost) throw new Error(`a page cannot set the header \`${lost[0]}\`, which the browser writes itself`);
      try { answer = await fetch(request); } catch { throw new Error(unknown(to)); }
      if (answer.type === 'opaqueredirect') throw new Error('it is a redirect, and a browser does not show where to; leave out `follow(0)`');
      o.url = answer.redirected || url[0] === '/' ? answer.url : url;
      for (const [name, value] of answer.headers) o.head += `${name}: ${value}\r\n`;
      o.status = answer.status;
      const reader = answer.body?.getReader();
      o.ended = !reader;
      news(id, o);
      if (reader) pump(id, o, reader, answer.headers.has('content-encoding') ? NaN : parseInt(answer.headers.get('content-length')));
    } catch (e) {
      o.status = -1;
      o.why = e.message;
      news(id, o);
    }
  }

  // Reads ahead, but not without an end. When the head says how long it is, nothing has to be asked after that.
  async function pump(id, o, reader, left) {
    try {
      for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        o.parts.push(value);
        o.waits += value.length;
        if ((left -= value.length) === 0) break;
        news(id, o);
        if (o.waits > NET_MOST) await new Promise(resolve => { o.go = resolve; });
      }
      o.ended = true;
    } catch { o.why = isOffline() ? 'there is no network' : 'the connection ended before the answer did'; }
    news(id, o);
  }

  function talk(id, o, url, fields) {
    const fail = why => { o.status = -1; o.why = why; };
    const given = lines(fields), other = given.find(([name]) => name.toLowerCase() !== 'sec-websocket-protocol');
    if (other) return fail(`a page cannot send the header \`${other[0]}\` with it; put what the server has to know into the address or the first message`);
    try {
      const to = new URL(url, host.page);
      to.protocol = to.protocol === 'https:' ? 'wss:' : 'ws:';
      o.ws = new WebSocket(to, given.flatMap(([, value]) => value.split(/\s*,\s*/)));
    } catch (e) { return fail(`the browser does not ask for this: ${e.message}`); }
    o.ws.binaryType = 'arraybuffer';
    o.ws.onopen = () => { o.status = 101; news(id, o); };
    o.ws.onmessage = ({ data }) => {
      const isText = typeof data === 'string';
      o.kinds.push(isText ? 1 : 2);
      o.parts.push(isText ? write.encode(data) : new Uint8Array(data));
      news(id, o);
    };
    o.ws.onclose = e => {
      if (!o.status) o.why = 'the server cannot be reached, or does not answer as a WebSocket; the console of the browser says more';
      o.status = -1;
      o.code = e.code;
      o.reason = e.reason;
      news(id, o);
    };
  }

  return {
    net_new(id, method, methodN, url, urlN, fields, fieldsN, follows) {
      all.set(id, { method: text(method, methodN), url: text(url, urlN), fields: signs(fields, fieldsN), follows, status: 0, head: '', why: '', parts: [], waits: 0, ended: false, stop: new AbortController() });
    },
    net_put(id, at, n) { all.get(id).parts.push(bytes(at, n).slice()); },
    net_ask(id, at, n) {
      const o = all.get(id), written = o.parts;
      o.parts = [];
      ask(id, o, written.length ? new Blob(written) : n ? bytes(at, n) : undefined);
    },
    net_talk(id, url, urlN, fields, fieldsN) {
      const o = { status: 0, why: '', kinds: [], parts: [], code: 0, reason: '', ended: true };
      all.set(id, o);
      talk(id, o, text(url, urlN), signs(fields, fieldsN));
    },
    net_status: id => all.get(id)?.status ?? -1,
    net_text(id, which) {
      const o = all.get(id);
      if (!o) return 0;
      o.out = which === 2 ? Uint8Array.from(o.head, c => c.charCodeAt(0)) : write.encode([o.why, o.url, '', o.reason][which]);
      return o.out.length;
    },
    net_copy(id, to) { const o = all.get(id); if (o) bytes(to, o.out.length).set(o.out); },
    net_waits(id) {
      const o = all.get(id);
      return !o ? -1 : o.ws ? o.parts[0].length : o.waits || (o.ended ? -1 : o.why ? -2 : 0);
    },
    net_take(id, to) {
      const o = all.get(id);
      if (o.ws) { o.kinds.shift(); const part = o.parts.shift(); bytes(to, part.length).set(part); return; }
      const memory = bytes(to, o.waits);
      let at = 0;
      for (const part of o.parts) { memory.set(part, at); at += part.length; }
      o.parts = [];
      o.waits = 0;
      o.go?.();
    },
    net_kind(id) { const o = all.get(id); return !o ? -1 : o.kinds[0] ?? (o.status < 0 ? -1 : 0); },
    net_say(id, at, n, isText) {
      const ws = all.get(id)?.ws;
      if (ws?.readyState !== 1) return 0;
      if (ws.bufferedAmount > NET_MOST) return -1;
      ws.send(isText ? text(at, n) : bytes(at, n));
      return 1;
    },
    net_end(id, code, at, n) {
      // The other codes are not for pages.
      if (code === 1000 || code >= 3000) all.get(id).ws.close(code, text(at, n)); else all.get(id).ws.close();
    },
    net_code: id => all.get(id)?.code ?? 0,
    net_close(id) {
      const o = all.get(id);
      all.delete(id);
      if (o.ws) { o.ws.onopen = o.ws.onmessage = o.ws.onclose = null; o.ws.close(); }
      if (!o.ended) { o.stop.abort(); o.go?.(); }
    },
  };
}
