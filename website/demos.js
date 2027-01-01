const docs = 'https://github.com/asikmydeen/saanru/blob/main/docs/';

export const interop = [
  {
    id: 'python',
    label: 'Python',
    file: 'length.snru',
    title: 'Call Python in process',
    source: `use python::math;

fn main() {
    let length: f64 = math.hypot(3.0, 4.0);
    println(length);
}`,
    command: 'saanru run length.snru',
    result: '5.000000',
    description:
      'Import a Python module, call it from native Saanru, and convert its result to a Saanru value. Use saanru install pypi for third-party packages.',
    link: docs + 'INTEROP.md#python-and-javascript',
  },
  {
    id: 'node',
    label: 'Node.js',
    file: 'slug.snru',
    title: 'Use JavaScript and npm',
    source: `extern js fn slug(text: str) -> String {
    return text.toLowerCase().trim().replaceAll(" ", "-");
}

fn main() { println(slug("Ship with Evidence")); }`,
    command: 'saanru run slug.snru',
    result: 'ship-with-evidence',
    description:
      'Write a JavaScript function in a .snru file or use an npm package. Native Saanru code runs as a Node addon when it uses JavaScript.',
    link: docs + 'INTEROP.md#functions-in-python-and-javascript',
  },
  {
    id: 'rust',
    label: 'Rust',
    file: 'label.snru',
    title: 'Use Rust in the same build',
    source: `extern rust fn label(id: i64) -> String {
    format!("item-{id:04}")
}

fn main() { println(label(7)); }`,
    command: 'saanru run label.snru',
    result: 'item-0007',
    description:
      'Compile inline Rust with rustc during the native build. The binding tool can generate Saanru modules for supported crate APIs.',
    link: docs + 'INTEROP.md#rust',
  },
  {
    id: 'c',
    label: 'C ABI',
    file: 'math.snru',
    title: 'Link a C library',
    source: `extern fn atan2(y: f64, x: f64) -> f64;

fn main() { println(atan2(1.0, 1.0)); }`,
    command: 'saanru build math.snru -o math --link m\n./math',
    result: '0.785398',
    description:
      'Declare a C function and link its library in the native build. The CLI can also generate declarations from C headers.',
    link: docs + 'FFI.md',
  },
  {
    id: 'export',
    label: 'Export a library',
    file: 'geo.snru',
    title: 'Call Saanru from a host',
    source: `fn area(w: i32, h: i32) -> i64
    requires { w >= 0 && h >= 0 }
{
    w as i64 * h as i64
}`,
    command: `saanru build geo.snru --lib
python3 -c 'import geo; print(geo.area(3, 4))'`,
    result: '12',
    description:
      'Build a shared library with a C header and a Python wrapper. The precondition still applies at the exported function boundary.',
    link: docs + 'INTEROP.md#calling-saanru-from-other-languages',
  },
  {
    id: 'wasm',
    label: 'WebAssembly',
    file: 'pixels.snru',
    title: 'Run real Saanru Wasm here',
    source: `fn intensity(pixel: u32) -> u32 {
    let green: u32 = (pixel >> 8) & 255;
    return green * green;
}`,
    command: 'saanru compute pixels.snru --map intensity --emit-wasm -o intensity.wasm',
    description:
      'Change the green channel to call the compiled map directly in the browser. It squares the selected channel value.',
    link: docs + 'COMPUTE.md',
  },
  {
    id: 'metal',
    label: 'Metal',
    file: 'pixels.snru',
    title: 'Send a map to Apple Metal',
    source: `fn intensity(pixel: u32) -> u32 {
    let green: u32 = (pixel >> 8) & 255;
    return green * green;
}`,
    command: 'saanru compute pixels.snru --map intensity --backend metal -o intensity',
    description:
      'Compile supported integer maps for Apple Metal. Compute libraries also expose adapters for C, C++, Rust, Python, and Node.js.',
    link: docs + 'COMPUTE_HOSTS.md',
  },
];

export const signal = `mod std;

fn clamp(x: i64, lo: i64, hi: i64) -> i64
    requires { lo <= hi }
    ensures { result >= lo }
    ensures { result <= hi }
{
    if x < lo { lo }
    else if x > hi { hi }
    else { x }
}

fn percentage(text: str) -> i64
    ensures { result >= 0 && result <= 100 }
{
    text.to_int()
}

fn main() {
    println(clamp(120, 0, 100));
    println(percentage(arg(1)));
}`;

export const proposals = [
  {
    id: 'rejected',
    label: 'Missing upper bound',
    body: `{
    if x < lo { lo }
    else { x }
}`,
    summary: 'Rejected by policy',
    warning: true,
    result: '{ "ok": false, "code": "policy" }',
    description:
      'An input larger than hi can escape unchanged. The upper postcondition needs a run-time guard, so --no-traps rejects the preview.',
  },
  {
    id: 'accepted',
    label: 'Both bounds covered',
    body: `{
    if x > hi { hi }
    else if x < lo { lo }
    else { x }
}`,
    summary: 'Accepted preview',
    warning: false,
    result: '{ "ok": true, "applied": false, "changed": true }',
    description:
      'Both postconditions remain proved by interval reasoning. A preview reports the result without writing the proposed body.',
  },
];

export const install = [
  {
    id: 'unix',
    label: 'macOS / Linux',
    command: `curl -fsSL https://raw.githubusercontent.com/asikmydeen/saanru/main/install.sh | sh

saanru new hello
cd hello
saanru run`,
  },
  {
    id: 'windows',
    label: 'Windows',
    command: `powershell -NoProfile -ExecutionPolicy Bypass -Command "irm https://raw.githubusercontent.com/asikmydeen/saanru/main/install.ps1 | iex"

saanru new hello
cd hello
saanru run`,
  },
  {
    id: 'source',
    label: 'Build from source',
    command: `git clone https://github.com/asikmydeen/saanru.git
cd saanru
cargo build --release --locked
./target/release/saanru version`,
  },
];
