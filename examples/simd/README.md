# Brighten a byte image with one native call

`levels` applies unsigned saturating addition to 8-bit pixels. Its C kernel uses 16-byte NEON on
arm64 or SSE2 on x86-64 and a scalar tail. The checked Saanru implementation supplies the
reference. `saanru test` compares every output element for lengths 0–33 and all 256 gains.
This example uses the existing native-library interface. It requires a native build.

```sh
saanru test
saanru build -o /tmp/levels
/tmp/levels --scalar
/tmp/levels
```

Both modes process 32 passes over a 1920×1080 image and print `425736000`. On one shared M5 Pro
running macOS 27.3 arm64, the median whole-process times over 12 alternating rounds were 22.96 ms
for Saanru scalar and 20.00 ms for NEON. The times include input preparation, final checksum and process startup. They are
shared-host observations. This case only measures saturating byte addition.

The x86-64 macOS executable also passed the full scalar comparison under Rosetta on the
M5 Pro. Build and test that variant with `--cc-flags "-arch x86_64"`. Both full-sized
modes printed the same checksum. The timings above apply to native arm64.
