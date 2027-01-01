// `run.mjs` with the storage of a browser, which is the file SAANRU_STORE here. One that is a folder keeps nothing.
import { readFileSync, writeFileSync } from 'node:fs';

const at = process.env.SAANRU_STORE;
const read = () => { try { return JSON.parse(readFileSync(at, 'utf8')); } catch (e) { if (e.code === 'ENOENT') return {}; throw e; } };
Object.defineProperty(globalThis, 'localStorage', { value: {
  getItem: name => read()[name] ?? null,
  setItem: (name, text) => writeFileSync(at, JSON.stringify({ ...read(), [name]: text })),
} });
await import('./run.mjs');
