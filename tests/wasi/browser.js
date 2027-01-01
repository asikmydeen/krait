// WASI Preview 1 descriptors for a browser page with one input buffer and two output streams.
function runCommand(bytes, inputBytes, hostFunctions) {
    let memory, offset = 0;
    const output = [[], [], []];
    const view = () => new DataView(memory.buffer);
    const wasi = {
        args_sizes_get(argc, size) {
            view().setUint32(argc, 0, true);
            view().setUint32(size, 0, true);
            return 0;
        },
        args_get() { return 0; },
        fd_fdstat_get(fd, stat) {
            if (fd < 0 || fd > 2) return 8;
            new Uint8Array(memory.buffer, stat, 24).fill(0);
            view().setUint8(stat, 2); // character device
            return 0;
        },
        fd_read(fd, iov, n, total) {
            if (fd !== 0) return 8;
            const start = offset;
            for (let i = 0; i < n; i++) {
                const dest = view().getUint32(iov + 8*i, true);
                const size = view().getUint32(iov + 8*i + 4, true);
                const part = inputBytes.subarray(offset, offset + size);
                new Uint8Array(memory.buffer, dest, part.length).set(part);
                offset += part.length;
            }
            view().setUint32(total, offset - start, true);
            return 0;
        },
        fd_write(fd, iov, n, total) {
            if (fd !== 1 && fd !== 2) return 8;
            let count = 0;
            for (let i = 0; i < n; i++) {
                const pos = view().getUint32(iov + 8*i, true);
                const size = view().getUint32(iov + 8*i + 4, true);
                output[fd].push(...new Uint8Array(memory.buffer, pos, size));
                count += size;
            }
            view().setUint32(total, count, true);
            return 0;
        },
        fd_close() { return 8; }, fd_seek() { return 70; }, poll_oneoff() { return 58; },
        fd_filestat_get() { return 58; },
        proc_exit(code) { throw new Error("WASI exit " + code); }
    };
    const module = new WebAssembly.Module(bytes);
    const instance = new WebAssembly.Instance(module, {wasi_snapshot_preview1: wasi, saanru_host: hostFunctions});
    memory = instance.exports.memory;
    instance.exports._start();
    return output.slice(1).map(s => new TextDecoder().decode(Uint8Array.from(s)));
}
