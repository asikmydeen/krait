# Calling Saanru compute libraries

Build a native library with a trusted compiler and load it on a 64-bit host.
For macOS use the following command. On Linux use `libpixels.so`.

```sh
saanru compute examples/compute/pixels.snru --map intensity --backend cpu --lib -o libpixels.dylib
```

The selected operation and function are fixed at build time. Intensity
extracts the green byte and squares it. Input `0x12345678` gives
`0x56 * 0x56 = 7396`. Every generated library exports the same symbols.
Link one kernel per executable or addon to avoid symbol collisions.

## Buffer contract

Include [saanru_compute.h](../runtime/adapters/saanru_compute.h) for the ABI.
Pass the input **element count** as a u32 and destination capacity **in
bytes** to `saanru_compute_run`. Query `saanru_compute_output_bytes(n)` before allocating.
The query does not check the compiled element limit. Use native byte order.

| Compiled operation | Destination | Empty input |
| --- | --- | --- |
| map | n aligned u32 values | zero bytes |
| sum | one aligned u64 | writes zero |
| scan | n aligned u64 inclusive prefixes | zero bytes |

Keep input readable and destination exclusively writable until return.
Use separate, nonoverlapping storage for input, output and error text.
A null pointer is allowed for a zero-length buffer. The ABI cannot verify
the actual allocation behind a pointer. Check the return code even when
the error string is empty. Only consume output after a zero return.

After joining callers, call `saanru_compute_shutdown()` before unloading the library.
Keep the library loaded for repeated computations to reuse workers.
Do not race shutdown with another shutdown or computation.

## Map adapters

All helpers write into existing storage and reject short destinations.
They check the one-element output size to distinguish reductions even when
the current byte counts coincide. Output beyond the input length is untouched.
The links below lead to complete runnable examples.

| Host | Call | Failure |
| --- | --- | --- |
| [C11](../tests/compute_hosts/pixels.c) | `saanru_compute_map_into(src, n, dst, capacity, err, sizeof err)` with capacity in **elements** | nonzero status |
| [C++17](../tests/compute_hosts/pixels.cpp) | Include `saanru_compute.hpp` and call `saanru::map_into(src, dst)` with sized u32 vectors | `std::runtime_error` |
| [Rust](../tests/compute_hosts/pixels.rs) | Import `saanru_compute.rs` as a module and call `compute::map_into(&src, &mut dst)` | `Result<(), String>` |
| [Python](../tests/compute_hosts/pixels.py) | Put `runtime/adapters` on PYTHONPATH and call `Compute(absolute_path).map_into(src, dst)` with 32-bit `array('I')` buffers | type, value or runtime exception |
| [Node](../tests/compute_hosts/pixels.js) | Link `node.c` against the kernel and call `require(addonPath).mapInto(src, dst)` with attached, unshared Uint32Arrays | JS exception |

The Python adapter pins both buffers and serializes calls within the module.
Other Python threads must leave the buffers alone during computation. Retain
the Compute instance and call its shutdown method in a finally block.
The Node addon is synchronous and blocks the calling event loop. It serializes
calls across worker environments and invokes shutdown on environment cleanup.
Rust exposes shutdown as unsafe because callers must guarantee quiescence.

## Run conformance checks

```sh
sh tests/compute_hosts/run.sh /absolute/path/to/saanru
```

The [runner](../tests/compute_hosts/run.sh) contains the exact compile and
link commands for macOS and Linux. It uses a temporary build directory under
the tests folder. Provide C and C++ compilers, recent stable Rust, Python 3
and Node 18+ with Node-API headers. Set NODE_INCLUDE to the directory
containing node_api.h if it is outside the Node installation prefix.
No package installation is needed.

The map fixture uses a four-element limit so five elements exercise native
failure handling. Tests also cover destination capacity and trailing storage.
The [C reduction example](../tests/compute_hosts/reduce.c) checks sum and scan
libraries independently, including empty input and one-byte-short outputs.

## Paired inputs

A zip library exports `saanru_compute_zip` instead of `saanru_compute_run`. Use the
same C signature with n counting pairs and the input pointing to 2*n
interleaved native u32 values. The destination holds n u32 values. A distinct
symbol prevents a unary adapter from passing half the required input. The
map-only adapters do not wrap zip.
