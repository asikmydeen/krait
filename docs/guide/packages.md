# Using Python, Node.js and Rust packages

Run these commands in a Krait project. Krait delegates installation to pip, npm and Cargo.

```sh
krait install pypi 'packaging==24.2'
krait install npm lodash@4.17.21
krait install rust 'libm@=0.2.15'
```

```krait
mod std;
use std::result::Result;

extern rust fn hypotenuse(x: f64, y: f64) -> f64 = libm::hypot;

fn main() -> Result<(), String> {
    println(std::py::call("packaging.utils", "canonicalize_name", "[\"My_Package\"]")?);
    println(std::node::call("lodash", "camelCase", "[\"hello krait\"]")?);
    println(hypotenuse(3.0, 4.0));
    Result::Ok(())
}
```

`krait run` prints `"my-package"`, `"helloKrait"` and `5.000000`. All three calls run
in the Krait process. The quotes belong to the JSON strings returned by Python and Node.
Both calls take a JSON array of positional arguments and return `Result<String, String>`.
Use an empty member name for a callable npm module or its default export.

Declare a Rust function with its Krait name, scalar signature and full Rust path.
For Rust-specific types and ownership, write a C ABI adapter in `interop/rust/src/lib.rs`.
The native build checks the Rust path and signature with Cargo. A Rust `dylib`-only
crate must also offer an `rlib` target.

Commit the dependency files under `interop/`. Run `krait install` to restore them on a
new checkout. Builds need a C compiler, plus the development libraries for the runtimes
you call. Native Python and Node executables use the installed packages at their build-time
paths. After moving the project, restore the packages and rebuild. See `docs/INTEROP.md`
for setup, supported types and deployment.
