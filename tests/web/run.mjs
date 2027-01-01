// Runs a module that `saanru build --target web` made in Node.js, with the output of a native program.
//
// usage: node --experimental-wasm-jspi --experimental-wasm-exnref --no-warnings tests/web/run.mjs app.wasm [argument...]
// SAANRU_PAGE is the address of the page that it is in, for requests to its server.
import { readFileSync, writeSync } from 'node:fs';
import { start } from '../../runtime/web.js';
import { net } from '../../runtime/web_net.js';
import { store } from '../../runtime/web_store.js';

const [file, ...more] = process.argv.slice(2);
const put = (to, bytes) => { for (let at = 0; at < bytes.length;) { try { at += writeSync(to, bytes, at); } catch (e) { if (e.code !== 'EAGAIN') throw e; } } };
process.exitCode = 13; // for a program that nothing wakes any more
process.exit(await start(readFileSync(file), host => { host.args = [file, ...more]; host.write = put; host.page = process.env.SAANRU_PAGE; return {}; }, net, store));
