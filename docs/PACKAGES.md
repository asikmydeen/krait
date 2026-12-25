# Packages

A package is a folder with a `krait.toml` and a library in `src/lib.kr`. A registry is a
folder of packages, on your disk or in a git repository. There is no server and no account.

You need the program `git` for registries and packages that are in git, 2.29 or newer.

## Use a package

```sh
krait search json                          # what there is
krait install json                         # the newest version
krait install json@0.3                     # one that fits `0.3`
krait install ../mylib                     # a folder
krait install https://host/x.git#v1        # a git repository, at a tag, branch or commit
krait remove json
```

`krait install NAME` adds the package to `[dependencies]` in `krait.toml` and leaves the rest
of the file as it is. Then `mod json;` in your program loads it, and `json::parse(...)` calls
what is in its `src/lib.kr`.

`krait install` without a name installs what `krait.toml` and `packages.lock` ask for. Do that
after `git clone`, and after a change to `krait.toml` by hand. `krait check`, `build`, `run` and
`test` never use the network. When something is missing they stop:

```
error[E_LOAD]: `json` is not installed; run `krait install`
```

Commit `krait.toml` and `packages.lock`. The packages themselves are in `.krait/packages`, which
git ignores.

## What `krait.toml` can say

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

## One version of each package

A program has one version of each package, because two versions would have two types of the
same name. Krait takes the newest version that suits everybody who asks for the package, and
goes back to older versions of the others if it has to. When nothing fits, it says who asks
for what:

```
error: no version of `json` suits everybody:
  `router` 1.1.0 asks for `2`
  `store` 1.0.0 asks for `1`
  the registry has 2.0.0, 1.4.0, 1.0.0
```

A folder or a git repository in `krait.toml` takes the place of the package of that name for
everybody, if its version suits them.

What `packages.lock` has stays, also when there are newer versions. `krait update` takes the
newest ones that `krait.toml` allows, `krait update json` only that of `json`.

## Names in a package

- A package finds `mod NAME;` next to its files, then in its own `[dependencies]`. It cannot
  see the modules, functions and types of the program that uses it.
- A package is loaded once. `json::Value` is the same type in your program and in every package.
- There is one `std`. A program that brings its own gives it to its packages too.
- If two packages have a trait of the same name, write the module too: `impl shape::Area for Room`.

## What the lock holds

`packages.lock` has the name, version and source of each package, also of those that your
packages use. For git it has the commit. Its `sha256` covers the path, length and content of
every file. `krait install` compares it with what it gets, and with what is in
`.krait/packages`. If somebody changed a published version, it stops.

A package in a folder has no `sha256`: you may be working on it, and nothing is copied.

`krait.lock` is another file. `krait lock` writes it, and it covers everything that goes into a
build ([LOCK.md](LOCK.md)).

## Without a network

Packages from git stay in the cache (`KRAIT_CACHE`, or `~/Library/Caches/krait` on macOS and
`~/.cache/krait` on Linux). With `--offline` or `KRAIT_OFFLINE=1` nothing else is used.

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
krait publish --dry-run      # what would be published; writes nothing
krait publish
```

- A name has up to 64 small letters, digits and `_`, with a letter first. `std`, `krait`, words
  of the language and the names of other package managers (`npm`, `pypi`, `cargo`, `python`, ...)
  are reserved.
- The package has to pass `krait check src/lib.kr --lib`. A generic function that nobody calls is
  not checked.
- It holds `krait.toml`, `README*`, `LICENSE*`, `src/`, `examples/`, `tests/` and `interop/`.
  Hidden files, symbolic links, `node_modules`, `target` and what git ignores stay out. Read
  the list that `krait publish` prints.
- It cannot depend on a folder, which nobody else has.
- A version never changes. Publish a new one.

If you may not push to the registry, `krait publish` keeps the commit and prints the commands
for a pull request.

To take a version back, add an empty file `yanked` next to its `krait.toml` in the registry.
Projects that have the version in their lock keep it, and nobody else gets it.

## A registry of your own

A registry is a folder with this layout:

```
registry/
  router/
    1.2.0/
      krait.toml
      README.md
      src/lib.kr
```

It can be a folder on your disk or on a shared one, or in a git repository, also a private one:

```sh
mkdir ~/registry
krait publish --registry ~/registry
krait publish --registry 'git@github.com:us/packages.git#registry'
```

What follows `#` is the folder in the repository. Without it, the packages are at the top. git
asks for passwords and keys as it always does, so whoever can clone the repository can use it.

A project says which registry it uses:

```toml
[registry]
url = "git@github.com:us/packages.git#registry"
```

`KRAIT_REGISTRY` comes before that, for all projects. Without either it is the folder `registry`
in `https://github.com/asikmydeen/krait`. A path in `krait.toml` is relative to that file. All
packages of a project come from one registry. A registry that a package names counts only when
you work on that package.

## Safety

- `krait install` runs nothing that a package brings. When you run your program, the code of
  its packages runs with it: `krait audit` lists what they do.
- Paths out of the package, symbolic links, names that differ only by case and packages of more
  than 20 MB are refused.
- The lock notices a change. It does not tell you whether the first version you got was good,
  and packages are not signed.

## Not covered

- Two versions of a package in one program, optional packages, and packages only for tests.
  `krait test` also runs the `test_*` functions in `src/` of your packages.
- Several packages in one git repository, unless it is a registry.
- File permissions: a script in a package is not executable after `krait install`.
- Packages of npm, PyPI and crates.io are something else, see [INTEROP.md](INTEROP.md).
