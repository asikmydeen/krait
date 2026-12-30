// Texts that the browser keeps, for `std::settings` in a page. `runtime/web_store.c` is the other half.

/** Gives the functions that a program with settings needs. `host` is what `start` in `web.js` has. */
export function store(host) {
  let found = new Uint8Array(0);
  return {
    // Where the user wants nothing kept, even asking for `localStorage` is an error.
    store_read(at, n) {
      let text = '';
      try { text = localStorage.getItem(host.text(at, n)) ?? ''; } catch { /* nothing is kept */ }
      found = new TextEncoder().encode(text);
      return found.length;
    },
    store_copy(to) { new Uint8Array(host.memory().buffer).set(found, to); },
    store_write(at, n, from, count) {
      try { localStorage.setItem(host.text(at, n), host.text(from, count)); return 1; } catch { return 0; }
    },
  };
}
