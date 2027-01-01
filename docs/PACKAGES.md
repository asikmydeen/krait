# Packages

A package is a folder with a `saanru.toml` and a library in `src/lib.snru`. A registry is a
folder of packages, on your disk or in a git repository. There is no server and no account.

You need the program `git` for registries and packages that are in git, 2.29 or newer.

## Use a package

```sh
saanru search json                          # what there is
saanru install json                         # the newest version
saanru install json@0.3                     # one that fits `0.3`
saanru install ../mylib                     # a folder
saanru install https://host/x.git#v1        # a git repository, at a tag, branch or commit
saanru why json                             # one shortest path to the Saanru dependency
saanru remove json
```

The registry has `json`, `csv`, `args` for the command line, `dates`, `sqlite`, `audio` for playing sound files, `media` for what
is playing and the media keys, and `dsp` for spectra of sound. `saanru guide registry`
has a program with the first five, and the [Saanru registry](../registry-saanru/README.md) lists all published packages.

`saanru install NAME` adds the package to `[dependencies]` in `saanru.toml` and leaves the rest
of the file as it is. Then `mod json;` in your program loads it, and `json::parse(...)` calls
what is in its `src/lib.snru`.

`saanru install` without a name installs what `saanru.toml` and `packages.lock` ask for, and then
the packages of Python, Node.js and Rust that the project lists. Do that
after `git clone`, and after a change to `saanru.toml` by hand. `saanru check`, `build`, `run` and
`test` never use the network. When something is missing they stop:

```
error[E_LOAD]: `json` is not installed; run `saanru install`
```

Commit `saanru.toml` and `packages.lock`. The packages themselves are in `.saanru/packages`, which
git ignores.

Run `saanru why <name>` from the project or one of its subdirectories. It follows
the local Saanru dependency graph, including transitive dependencies and packages
in sibling folders. You can supply a package name or an alias. The command prints
a path such as `app -> web (router) -> json`. Ties follow alias order. Add
`--json` for a `path` array. An unknown name exits 1. npm, pip and Cargo maintain
their own dependency graphs.

## Exported source declarations

A library can list the names a consumer may use in Saanru source.

```toml
[package]
name = "meter"
version = "1.0.0"
exports = ["read", "units::Meter"]
```

Here `mod meter;` makes `meter::read` and `meter::units::Meter` available.
Library modules can still call their own helpers. An internal `mod` of a dependency
provides no implicit re-export through a library with an export list. A type includes its fields,
variants and methods. A consumer can work with a value it receives through
type inference. The list controls named declarations. Native C exports from
`build --lib` have their own ABI. Leaving out `exports` keeps all existing
source paths available. An empty list exports no declaration names. The
compiler checks listed paths when it loads the package library, including
during `saanru agent api`. See [comparing package APIs](AGENT_EDITS.md#comparing-package-apis).

## What `saanru.toml` can say

```toml
[dependencies]
router = "1.2"                                        # from the registry
near = "../near"                                      # a folder, relative to this file
other = { git = "https://host/x.git", tag = "v1" }    # or `branch`, or `rev` with a commit
web = { package = "router", version = "1.2" }         # `mod web;` loads `router`
```

A string that begins with a digit or one of `^ ~ = < > *` is a version. Any other is a path.

| Written | Fits |
|---|---|
| `1.2` or `^1.2` | `1.2.0` and later, before `2.0.0` |
| `0.3` | `0.3.0` and later, before `0.4.0` |
| `0.0.3` | only `0.0.3` |
| `~1.2` | `1.2.0` and later, before `1.3.0` |
| `=1.2.3` | only `1.2.3` |
| `>=1.2, <1.5` | what fits both |
| `*` | every version |

A prerelease such as `2.0.0-rc.1` only fits when you name one of the same version, as in
`2.0.0-rc.1` or `>=2.0.0-alpha`.

```toml
[ui]
tailwind = "src/app.css"
styles = ["src/own.css"]
icons = "src/icons"
```

`styles` names the CSS files with the classes of a [`ui { }`](SPEC.md#classes-and-properties-of-css), in this order. They count
for the modules of this package only. Put them into `src`, or `saanru publish` leaves them out, and so with the fonts that an
[`@font-face`](STDLIB.md#icons-and-images) in them names. Those that the program uses are in `saanru.lock`.

`tailwind` is the CSS file that Tailwind reads. [`saanru ui css`](CLI.md#saanru-ui-css---watch) writes `src/app.tailwind.css` from it,
which comes before those in `styles`. Commit both.

`icons` is a folder with SVG files: `icon("logo")` is `src/icons/logo.svg`. A file comes before an [icon of the compiler](STDLIB.md#icons-and-images) with
the same name. The folder is for the modules of this package only, and only icons that a program uses are read, get into it and are in `saanru.lock`.

## C in a package

A package can bring its own C, C++ or Objective-C, and the libraries that it needs:

```toml
[link]
flags = ["-Iinterop/include"]

[link.macos]
frameworks = ["AVFoundation"]
sources = ["interop/player.m"]

[link.linux]
libs = ["pulse"]
sources = ["interop/player.c"]
```

Put the files into `interop/` or `src/`, which `saanru publish` packs. Whoever loads the package needs nothing more than a C compiler: the
sources are compiled into the program and kept in the cache. [FFI.md](FFI.md#linking-libraries) says what each key means.

Nobody can see from outside what such a file does, and it can run before `main`. So it has the effect `extern`, in `saanru audit` and
for `--allow-effects`, whether a function of it is called or not. A package that depends on it and has an
[allowance](#package-effects) has to grant `extern`. `saanru install` shows what is linked:

```
installed player 1.0.0
  gives the C compiler -Iinterop/include
  compiles interop/player.m, links AVFoundation on macOS (effect `extern`)
  compiles interop/player.c, links pulse on Linux (effect `extern`)
```

`saanru publish` compiles the sources for the system that it runs on, and refuses the package if they have errors, or need a header
or a library of the folder that others would not get.

## Workspaces and project compilers

A workspace names its member directories in `saanru.toml`. Each member has its own
manifest and lock. The root may also be a package and can list `"."` as a member.

```toml
[workspace]
members = ["app", "reporting"]

[toolchain]
version = "0.3.0"
```

From the root or a member directory, `saanru workspace install --offline` restores each
member with the existing package installer. `saanru workspace check` and `saanru workspace
test` use each member's entry point. A library can use `src/lib.snru`.
`saanru workspace list --json` writes one package name and absolute directory per line.
Member locks can select different versions of a package. Within one member the ordinary
single-version rule applies.

`saanru toolchain exec workspace check` runs the command with the nearest ancestor's
exact toolchain pin. If it matches the running compiler, Saanru uses itself. For other
versions set `SAANRU_TOOLCHAINS` to an absolute directory containing
`VERSION/bin/saanru` (or `saanru.exe` on Windows). The launcher checks the executable's
reported version before passing through the command and its arguments. Provision these
compilers separately. Other commands refuse to work on a project that asks for another
version. The pin is for whoever works on the package: one that a dependency has does not
count for its users.

## Package effects

Add `[capabilities]` with `allow = ["print", "files"]` to bound the native effects
of a package. `allow = []` asks for effect-free Saanru functions. The compiler checks
each instantiated function in that package, including operations reached through a
dependency, and reports the function and effect when a grant is missing. Packages
without an allowance follow the ordinary effect policy. An indirect call can use a callback
supplied by another package. Its possible targets conservatively include functions whose
addresses the application takes, so an indirect call can require an allowance even when
a particular run chooses a different callback.

A dependency can declare `requires = ["files"]` under `[capabilities]`. Every
package with an explicit allowance that depends on it, directly or transitively,
must grant that service. The requirement applies even to a version with an unused
code path. A package whose consumer supplies a `std::services` provider can exercise
its logic against a memory store without declaring native file access. A package with
[`sources`](#c-in-a-package) requires `extern` without saying so.

`saanru workspace grants --json` lists the allowance and requirements for each package
resolved by each member. A null allowance means the package declared no ceiling.

Effects describe calls visible to the compiler. Python, JavaScript and external code
have separate effect names. A grant for a foreign call allows the behavior of that code.
Use `saanru audit` to inspect the program's effects and the functions that reach them.

## One version of each package

A program has one version of each package, because two versions would have two types of the
same name. Saanru takes the newest version that suits everybody who asks for the package, and
goes back to older versions of the others if it has to. When nothing fits, it says who asks
for what:

```
error: no version of `json` suits everybody:
  `router` 1.1.0 asks for `2`
  `store` 1.0.0 asks for `1`
  the registry has 2.0.0, 1.4.0, 1.0.0
```

A folder or a git repository in `saanru.toml` takes the place of the package of that name for
everybody, if its version suits them.

What `packages.lock` has stays, also when there are newer versions. `saanru update` takes the
newest ones that `saanru.toml` allows, `saanru update json` only that of `json`.

## Names in a package

- A package finds `mod NAME;` next to its files, then in its own `[dependencies]`. It cannot
  see the modules, functions and types of the program that uses it.
- A package is loaded once. `json::Value` is the same type in your program and in every package.
- There is one `std`. A program that brings its own gives it to its packages too.
- If two packages have a trait of the same name, write the module too: `impl shape::Area for Room`.

## What the lock holds

`packages.lock` has the name, version and source of each package, also of those that your
packages use. For git it has the commit. Its `sha256` covers the path, length and content of
every file. `saanru install` compares it with what it gets, and with what is in
`.saanru/packages`. If somebody changed a published version, it stops.

A package in a folder has no `sha256`: you may be working on it, and nothing is copied.

`saanru.lock` is another file. `saanru lock` writes it, and it covers everything that goes into a
build ([LOCK.md](LOCK.md)).

## Packages of Python, Node.js and Rust

A package can use libraries of PyPI, npm and crates.io ([INTEROP.md](INTEROP.md)). It lists them
as a project does, and whoever installs the package gets them too. This package wraps lodash:

```sh
saanru new words && cd words
mv src/main.snru src/lib.snru
saanru install npm lodash@4
```

```saanru
// src/lib.snru
/// `hello saanru` becomes `helloSaanru`.
fn camel(text: str) -> String { npm::lodash.camelCase(text) }
```

A package that wraps a crate can use its module, `use rust::regex::Regex;`: `saanru install` writes the module again
in the project that gets the package.

Give the package a description and a license, and publish it. In another project:

```
$ saanru install words
installed words 1.0.0
npm: added lodash@^4.17.21 (for words)
```

What the packages need goes into the files that the project has for the source:

| Source | File |
|---|---|
| npm | `interop/npm/package.json` |
| PyPI | `interop/python/requirements.txt` |
| crates.io | `interop/rust/Cargo.toml` |

So these files and the locks of npm and Cargo always say all that is installed. Commit them,
and `interop/packages.toml` too. That file says what is only there because packages need it.
When `saanru remove` or `saanru update` leaves nobody who needs it, it goes.

- **The project decides.** A name that it lists itself stays as it is. If a package asks for
  something else, there is a note: `` `router` asks for lodash@^3 and this project has
  lodash@^4.17; it gets the one of the project ``. `saanru install npm NAME`, and the same with `pypi` or
  `rust`, makes a requirement your own. It then stays when the packages go.
- Two packages that need the same library share it. It gets a version that suits both, and the
  features of both if it is a crate. If there is none, the message of npm, pip or Cargo says so,
  and which package asks for what. Nothing is changed then. Choose one yourself as above.
- For Python, names compare as PyPI does it: `Kr_Sample` is `kr-sample`. A line with a marker
  such as `; python_version < "3.9"` only stands for lines with the same marker.
- If a step fails, the files are as they were. That is also so when npm, Python or Cargo is not
  there: a package that needs it is not installed. `saanru install` without a name still
  installs all packages of Saanru and the other sources, and then ends with the error.
- With `--offline` what needs npm, PyPI or crates.io is left out, and a note says so. The next
  `saanru install` catches up.

A Python or JavaScript file next to the `.snru` files of a package works as in a project:
`import helper` and `require('./helper.js')` find it. All Python files of a program share their names, so
call yours `words_helper.py`: a `helper.py` of the program would come first.

`saanru publish` refuses what others do not have: a folder, a wheel on your disk, an absolute path.

```
error: interop/npm/package.json:4: `b` comes from ../../b, which is only on this computer; publish it
to npm or a git repository, then ask for that, as in `saanru install npm b@VERSION`
```

You can still install such a package from its folder.

## Without a network

Packages from git stay in the cache (`SAANRU_CACHE`, or `~/Library/Caches/saanru` on macOS and
`~/.cache/saanru` on Linux). With `--offline` or `SAANRU_OFFLINE=1` nothing else is used, and
packages of Python, Node.js and Rust are left out.

## Publish a package

The manifest needs a name, a version, a description and a license:

```toml
[package]
name = "router"
version = "1.2.0"
description = "Finds the function for a path"
license = "MIT"
repository = "https://github.com/me/router"    # not needed
```

```sh
saanru publish --dry-run      # what would be published; writes nothing
saanru publish
```

- A name has up to 64 small letters, digits and `_`, with a letter first. `std`, `saanru`, words
  of the language and the names of other package managers (`npm`, `pypi`, `cargo`, `python`, ...)
  are reserved.
- The package has to pass `saanru check src/lib.snru --lib`. A generic function that nobody calls is
  not checked.
- It holds `saanru.toml`, `README*`, `LICENSE*`, `src/`, `examples/`, `tests/` and `interop/`.
  Hidden files, symbolic links, `node_modules`, `target`, `__pycache__` and what git ignores stay
  out. Read the list that `saanru publish` prints.
- What `[link]` names has to be in it, and its sources for this system have to compile.
- It cannot depend on a folder, which nobody else has.
- A version never changes. Publish a new one.

If you may not push to the registry, `saanru publish` keeps the commit and prints the commands
for a pull request.

To take a version back, add an empty file `yanked` next to its `saanru.toml` in the registry.
Projects that have the version in their lock keep it, and nobody else gets it.

## A registry of your own

A registry is a folder with this layout:

```
registry/
  router/
    1.2.0/
      saanru.toml
      README.md
      src/lib.snru
```

It can be a folder on your disk or on a shared one, or in a git repository, also a private one:

```sh
mkdir ~/registry
saanru publish --registry ~/registry
saanru publish --registry 'git@github.com:us/packages.git#registry'
```

What follows `#` is the folder in the repository. Without it, the packages are at the top. git
asks for passwords and keys as it always does, so whoever can clone the repository can use it.

A project says which registry it uses:

```toml
[registry]
url = "git@github.com:us/packages.git#registry"
```

`SAANRU_REGISTRY` comes before that, for all projects. The default is
`https://github.com/asikmydeen/saanru#registry-saanru`. A path in `saanru.toml` is relative to that file. All
packages of a project come from one registry. A registry that a package names counts only when
you work on that package.

## Safety

- `saanru install` runs nothing that a package of Saanru brings. But what it needs of npm, PyPI and
  crates.io can run code while it is installed: scripts of npm, `setup.py` and build scripts of
  Cargo. `saanru install --offline NAME` leaves that out, so you can read the list first.
- When you run your program, the code of its packages runs with it: `saanru audit` lists what
  they do.
- When you build it, the C compiler gets the `flags` of its packages, and some flags can make it load a file of
  the package. `saanru install` shows them, `saanru check` and `saanru audit` start no compiler.
- Paths out of the package, symbolic links, names that differ only by case and packages of more
  than 20 MB are refused.
- The lock notices a change. It does not tell you whether the first version you got was good,
  and packages are not signed.

## Not covered

- Two versions of a package in one program, optional packages, and packages only for tests.
  `saanru test` also runs the `test_*` functions in `src/` of your packages.
- Several packages in one git repository, unless it is a registry.
- File permissions: a script in a package is not executable after `saanru install`.
- Of what a package has in `interop/`, only its requirements count: `dependencies` of npm, the
  lines of `requirements.txt`, and `[dependencies]` of Cargo, also those for a `target`. Its lock files,
  development and optional dependencies, `overrides`, `[patch]`, options of pip such as `--index-url` and
  hashes stay with the package. So does code in `interop/rust/src/lib.rs`: write it into the
  `.snru` file, between the braces of an `extern rust fn`.
- Two versions of a Python package in one program, and of an npm package or a crate under the
  same name. A crate under two names has to be two versions.
- `saanru update` does not look for newer versions of npm, PyPI and crates.io. Use `npm update` in
  `interop/npm`, `cargo update` in `interop/rust`, or `saanru install SOURCE NAME`.
- What a removed Python package needed itself stays in `.saanru/python`. Delete that folder and run
  `saanru install` for a clean one.
