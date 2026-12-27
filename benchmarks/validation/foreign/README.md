# Foreign-call cost on Krait main

Build the release compiler at cf101a7c7728c897df436581ae5634a72eee7a2b and run the following from this directory. Supply the absolute checkout path as `repo`. Run one driver at a time with the desired CPython on PATH. Both drivers use temporary build/cache directories.

```sh
repo=/path/to/krait
(cd "$repo" && cargo build --release --locked)
python3 foreign_calls.py --repo "$repo" --krait "$repo/target/release/krait" --rounds 3 > foreign_calls_results.json
python3 batch_checked.py --krait "$repo/target/release/krait" --rounds 5 > batch_checked_results.json
```

## Repository fixtures

The stock fixtures print the minimum of five passes inside each fresh process. They read an integer millisecond clock and divide by the operation count. Python and JavaScript round to integer ns. Rust rounds to tenths. The driver builds once per language outside the timed region, runs three fresh processes each in rotating order, and reports the median of the three printed minima for each operation. The raw JSON retains each minimum and each process duration. The three fixtures use native Krait code and the Python, Node and Rust release toolchains recorded in the JSON. Process duration includes initialization and every operation in that language's fixture. This was a shared developer laptop. A process snapshot during the second Node run showed an unrelated computation using about one CPU core. CPU affinity and power mode were uncontrolled.

Python and JS integer addition perform one million two-argument foreign calls per pass, Rust 100 million. Their results have different consumers. Python and JS discard the integer, and Rust includes XOR accumulation and a black-box input. The fixtures do not measure or subtract the cost of an equivalent Krait loop or raw language-only call. The numbers describe each fixture in place. They cannot separate call overhead from the function body, compiler optimizations, and loop.

Python and JS million-element copy rows construct a list/array twice per pass from one Krait vector. The functions inspect its length or type. The reported denominator is two million elements. The JS lent-array rows measure 250,000 calls per pass, returning only the array length. The Rust million-element loan reads the first and last element, with 100 million calls per pass. The Rust Vec<String> row also formats one million strings. These cover different work and denominators. Array-copy timings and the lending rows do not establish application throughput.

[Python fixture](https://github.com/asikmydeen/krait/blob/cf101a7c7728c897df436581ae5634a72eee7a2b/benchmarks/foreign/python.kr) · [JavaScript fixture](https://github.com/asikmydeen/krait/blob/cf101a7c7728c897df436581ae5634a72eee7a2b/benchmarks/foreign/javascript.kr) · [Rust fixture](https://github.com/asikmydeen/krait/blob/cf101a7c7728c897df436581ae5634a72eee7a2b/benchmarks/foreign/rust.kr)

## Equal-result control

The Krait program prepares 1,048,576 i32s in a single vector, repeating 0 through 255 in order. Inside one process, Krait accumulates 1,048,576 scalar results or passes the whole vector in one call, per language. An additional Krait-only loop computes the same sum in the same process. All seven paths must yield the independently computed checksum 134,742,016. The program performs a one-element warm-up for each path and times neither initial data construction nor the assertions. Each sample starts a fresh native process. The control uses Python's sum and len over a read-only memoryview, a JS loop over a lent numeric typed array, and a Rust iterator over a borrowed slice. The Rust scalar fixture black-boxes its argument to retain the boundary call. The measured work includes boundary conversions, the loops, and the checksum computation. Different expression forms compute the same result. The control keeps the paths in fixed order and uses a Rust std::time::Instant clock. The driver reports integer nanoseconds for the complete loops and the minimum of 1,000 adjacent clock readings from each process. It does not subtract timer overhead. Process startup, compilation, and full application workloads are outside this measure.

## Repeated mutable JavaScript views

The current runner calls the public `std::node::view(&mut values)` helper once for the reuse cases. On an Apple M5 Pro with Node 24.22.2 the million-element case took 116.9 ns per call with that view, compared with 51,220.5 ns per call with a fresh loan. Both returned the same checksum over 8,192 calls. These are medians across three fresh processes, with the three GC traces run separately. The fresh loan triggered 558, 552 and 587 collections. Reuse triggered zero. Run `python3 -B js_view_control.py --krait /path/to/krait --node /path/to/node --runs 3 --calls 8192`. [Public helper samples](std_node_view_results.json)

From this directory run `python3 -B js_view_control.py --krait /path/to/krait --node /path/to/node`. The control verifies each checksum in separate timed and GC-traced processes. It first checks that its parser recognizes a forced collection. A fresh wrapper per length call on 1,000,000 doubles measured 66,597 ns/call (median, three runs of 8,192 calls). Reusing one JS view measured 155 ns/call. Fresh wrappers generated 531, 547 and 535 traced collections. Reuse generated zero in all three runs. For 1,000 doubles the medians were 726 and 159 ns, with three collections per fresh-wrapper run.

The mutable loan in this fixture passes Krait’s existing storage to N-API. The program has one Krait owner. A separate control held three views of the same million doubles. Node’s external-memory counter increased approximately 8 MB for each view. These observations explain why zero-copy storage can still incur size-sensitive wrapper and GC costs. They do not establish a per-byte copy or assign a fraction of the time to GC. [Samples and counter deltas](js_view_results.json) · [Krait wrapper](../../../runtime/js.c) · [Node external backing store](https://github.com/nodejs/node/blob/v24.22.2/src/node_buffer.cc#L117-L131) · [V8 external memory accounting](https://github.com/nodejs/node/blob/v24.22.2/deps/v8/src/heap/array-buffer-sweeper.cc#L422-L427)
