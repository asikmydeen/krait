// The site build prefixes the shared WASI host. This module makes no requests.
const sourceLimit = 64 * 1024;
const argumentLimit = 4096;
const outputLimit = 48 * 1024;

globalThis.onmessage = async ({ data: { module, command, source, args } }) => {
  try {
    const encode = new TextEncoder();
    const file = encode.encode(source);
    if (file.length > sourceLimit) throw new Error('The source limit is 64 KiB.');
    if (args.length > 64 || encode.encode(args.join('\n')).length > argumentLimit) {
      throw new Error('Use up to 64 arguments and 4 KiB of argument text.');
    }
    if (args.some(arg => arg.includes('\0'))) throw new Error('Arguments cannot contain a NUL character.');

    const commands = {
      check: ['check', '/main.snru', '--json'],
      contracts: ['contracts', '/main.snru', '--json'],
      run: ['run', '--interp', '/main.snru', '--json', '--', ...args],
    };
    const decoders = [null, new TextDecoder(), new TextDecoder()];
    const streams = ['', '', ''];
    let bytesLeft = outputLimit;
    let failure = '';
    let truncated = false;
    const code = await start(module, host => {
      host.args = ['saanru', ...commands[command]];
      host.files.set('/main.snru', file);
      host.readOnlyFiles = true;
      host.write = (fd, part) => {
        if (truncated) return;
        const slice = part.subarray(0, bytesLeft);
        streams[fd] += decoders[fd].decode(slice, { stream: true });
        bytesLeft -= slice.length;
        if (slice.length !== part.length) {
          truncated = true;
          postMessage({ kind: 'output-limit', stdout: streams[1] + decoders[1].decode(), stderr: streams[2] + decoders[2].decode() });
        }
      };
      host.fail = message => { failure = message; };
    });
    if (truncated) return;
    const stdout = streams[1] + decoders[1].decode();
    const stderr = streams[2] + decoders[2].decode();
    postMessage({ kind: 'result', code, stdout, stderr: stderr || failure });
  } catch (error) {
    postMessage({ kind: 'error', message: error.message });
  }
};
