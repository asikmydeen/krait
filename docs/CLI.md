# Saanru command line reference

`saanru` is a single binary. Native builds use a C compiler. Optional
device backends also require the platform SDK and a compatible device.
See [compute](COMPUTE.md), [project laws](LAWS.md), [agent edits](AGENT_EDITS.md)
and [offline locks](LOCK.md) for their flags and examples.

```
saanru help                              show the usage message
saanru version                           print the version (saanru 0.8.0)
saanru compute FILE --map NAME -o FILE   compile an independent data-parallel map
saanru compute FILE --map NAME --emit-wasm -o FILE   build a WebAssembly scalar module
      --wasm-buffer                       also export an in-place batch over instance memory
saanru laws LAWS.snru --require NAME       verify project claims
saanru agent symbols FILE                inspect editable symbols
saanru agent api-diff OLD NEW --deny-breaking   compare checked source declarations
saanru schema generate SCHEMA.toml --out models.snru|models.py|models.mjs|models.rs
saanru schema check OLD.toml NEW.toml    check JSON wire compatibility
saanru lock [FILE] [--verify]            generate or verify an offline input manifest

saanru new <dir> [--ui]                create a package or a desktop and web app
saanru workspace list [--json]         list the members of the enclosing workspace
saanru workspace grants [--json]       report each member's dependency grants and requirements
saanru workspace check|test|install    run the command and its options in each member
saanru toolchain exec <command> [args] run a command with the project's installed compiler
saanru install [<package>...] [--offline]   install the packages of saanru.toml, or add some to it
saanru install npm|pypi|rust [<package>] [--features <a,b>] [--no-default-features] [--offline]
                                        only packages of JavaScript, Python or Rust
saanru remove <package>... [--offline]
saanru update [<package>...] [--offline]
saanru search [<text>] [--json] [--offline]
saanru why <package> [--json]           explain a dependency in the local Saanru package graph
saanru publish [--dry-run] [--registry <location>] [--offline]
saanru run [<file.snru>] [--no-check] [--json] [--interp] [--stats] [--link <lib>] [--cc-flags "<flags>"]
                  [--target <ios-simulator|ios>] [--device <name>] [<argument>...] [-- <argument>...]
saanru build [<file.snru>] [-o <output>] [--no-check] [--emit-c <path>]
                  [--opt-level <0|1|2|3|s>] [--native] [--lto] [--cc-flags "<flags>"]
                  [--memoize] [--parallel] [--gpu <fn,fn>] [--link <lib>]
                  [--target <triple>] [--wasm-imports <name,name>] [--static] [--require-proved]
saanru check [<file.snru>] [--json] [--timings] [--incremental] [--require-proved] [--require-contracts] [--no-traps] [--allow-effects <list>]
                  [--watch] [--max-checks <n>] [--lib]
saanru audit [<file.snru>] [--json] [--lib]
saanru contracts [<file.snru>] [--json] [--lib]
saanru proofs [<file.snru>] [--json] [--lib] [-o <evidence.json>]
saanru proofs [<file.snru>] --verify <evidence.json>
saanru fmt <file.snru> [--write]
saanru doc <file.snru> [--out <dir>]
saanru bind <header.h> [--only a,b] [--out file.snru] [--cc-flags "<flags>"]
saanru test [<file.snru>] [--json] [--interp] [--list] [--filter <text>] [--exact] [--reuse]
                 [--link <lib>] [--cc-flags "<flags>"]
saanru bundle [<file.snru>] [-o <folder>] [--target <platform>] [--universal] [--sign <identity>] [--notarize <profile>]
                  [--cc-flags "<flags>"] [--json]
saanru preview [<file.snru>] [--size <w>x<h>] [--text <percent>] [--camera] [--keyboard] [--dark] [--touch]
                  [--picture <file.png>] [-- <argument>...]
saanru sizes [<file.snru>] [--from <px>] [--to <px>] [--height <px,px>] [--text <percent,percent>] [--touch] [--json]
                  [-- <argument>...]
saanru ui css [--watch]                let Tailwind write the classes in the .snru files as CSS
saanru lsp [--stdio]                   start the language server on stdio
```

See [application JSON schemas](SCHEMA.md) for the wire types, host dependencies and compatibility rules.

## Choosing the file

The ordinary build, check, run and test commands accept an optional source
file. Compute and agent queries require an explicit path. Laws defaults to
LAWS.snru. Lock also accepts a package directory.

- If a file is given, it is compiled together with every module it reaches.
- If no file is given, `saanru` searches upward from the current directory for
  `saanru.toml` and uses its `entry` (`src/main.snru` by default). In such a folder
  `saanru run -- one two` has no file either: all that follows `--` is for the program.

Relative paths in `mod` declarations are resolved against the file's
directory, then the working directory, then the dependencies in `saanru.toml`,
then `SAANRU_PATH`, then the standard library built into `saanru`. The files of a
dependency skip the working directory and have dependencies of their own.

`saanru guide` prints the language on one page ([AGENT.md](AGENT.md)), and
`saanru guide TOPIC...` the pages in [guide](guide): `vec`, `string`, `map`, `set`, `io`, `async`, `ui` (windows and
pages), `app` (folders, settings, files), `ffi` (calling C), `lib` (a library for C and Python), `registry` (`json`, `csv` and other packages), `packages`
(of Python, npm and Rust), `contracts`, `gpu` and `compute`. It lists them when there is no such topic.

### Installing foreign packages

`saanru install npm lodash@4.17.21`, `saanru install pypi 'packaging==24.2'` and
`saanru install rust 'libm@=0.2.15'` invoke npm, pip and Cargo in the project.
`python` and `python-pypi` also select PyPI, `node` and `nodejs` select npm, and
`cargo` selects Rust. Each command takes one package spec. Local npm directories
or tarballs, wheels and Cargo library directories are resolved from the caller's directory.
Use `./dir` or `../dir` for a local directory.

`saanru install rust` also writes a module of Saanru for each crate, `.saanru/rust/libm/mod.snru`, which
`use rust::libm;` finds ([INTEROP.md](INTEROP.md#crates)).

What these commands install is in `.saanru/`, `interop/npm/node_modules/` and `interop/rust/target/`. They
write a `.gitignore` for each, unless there is one in that folder.

For a crate, `--features a,b` turns features on and `--no-default-features` turns the default
ones off, as in `saanru install rust tokio --features rt,net --no-default-features`. For anything else
they are an error. `saanru install rust serde` always adds the feature `derive`, with which
structs of Saanru are read and written, and says so.

The nearest `saanru.toml` determines the project. For a standalone source, install
beside its entry file. `saanru install` restores every ecosystem recorded under
`interop/`, after the packages of Saanru. Supply just an ecosystem, as in `saanru install npm`, to
restore one. With `--offline` the first leaves these packages out and prints a note. The second
then uses the caches of npm and Cargo, and for Python only what is installed already or in the
folders of `PIP_FIND_LINKS`.
Source checking and formatting work without the other languages. [INTEROP.md](INTEROP.md) has how to
use the packages.

## Flags

A command refuses what it does not know, with exit status 1, before it does anything:
a flag it does not have, a flag whose value is missing, a second file, and a flag that
does nothing without another one.

```
$ saanru check f.snru --no-trap
error: unknown flag `--no-trap`; did you mean `--no-traps`?
```

With `--json` that is an object like any other diagnostic, with `phase` `usage`, code
`E_USAGE`, an empty `file` and `line` 0.

Everything after `--` is no flag. `saanru run` and `saanru test` hand it to the program,
together with the other arguments after the file: `saanru run f.snru one -5 -- --json two`
gives it `one`, `-5`, `--json` and `two`. They reach it byte for byte, also when they are not
UTF-8. What is for `saanru` itself, such as the name of a file, has to be UTF-8, and is refused
otherwise. `--help` after a command prints the usage message.

## Exit codes

| Code | Meaning |
|---|---|
| 0 | success |
| 1 | compile error (lexing, parsing, checking, monomorphization, codegen), failed tests, a rejected build, or flags that are refused |
| 2 | usage error (unknown command, no file, unknown effect), or a run-time error in `saanru run` (bounds, overflow, division by zero, contract violation, assertion, stack depth, unsupported operation) |
| 3 | internal error (interpreter thread panicked) |
| 141 | nobody reads the output any more, as after `saanru guide \| head -1`. A shell shows the same for a native program, which SIGPIPE ends |

For `saanru run`, a successful program exits with `main`'s integer return value
(low byte) when `main` returns an integer, or 0 otherwise. When `main` returns an
`Err`, it prints `error: ...` to stderr and exits with 1. A successful native
build behaves the same way.

## Commands

### `saanru new <dir> [--ui]`

Creates a package in `<dir>`:

- `saanru.toml` with `[package] name` (the directory name), `version = "0.1.0"`,
  `entry = "src/main.snru"`;
- `src/main.snru` with a `main` that prints `hello from <name>`.

Refuses to overwrite an existing `saanru.toml`.

With `--ui` this creates a notebook with a test, a CSS file and an app manifest.
Its executable name and app ID use the letters and digits of the directory name,
with hyphens between groups, or `app` if the name has none.
From the new directory, `saanru run` opens its window, `saanru test` checks adding a
note without a screen, and `saanru bundle` produces the desktop app. Set up the
WASI SDK and run `saanru build --target web -o site` to build the same app for
the browser. Set the app ID to your own reverse domain before distributing it.
The starter uses the compiler's built-in standard library and works offline.


### `saanru install`, `remove`, `update`, `search` and `publish`

These are about packages, and [PACKAGES.md](PACKAGES.md) explains them. They work in every
folder of a project. When something fails they exit with 1, and `saanru.toml`, `packages.lock` and
the files under `interop/` are as they were.

- `saanru install` installs what `packages.lock` has, or chooses versions and writes it. Below a package that is new or
  another version stands what it is linked with, if it has a `[link]`.
  `saanru install router`, `router@">=1.2, <2"`, `../folder`, `https://host/x.git` and
  `https://host/x.git#tag` add a package to `[dependencies]` first. What the packages need of
  npm, PyPI and crates.io is added to the files under `interop/`
  ([PACKAGES.md](PACKAGES.md#packages-of-python-nodejs-and-rust)). Without a name, everything that is
  listed there is installed as well.
- `saanru remove <package>...` takes packages out of `[dependencies]`, and removes what nobody
  needs any more, also of npm, PyPI and crates.io.
- `saanru update [<package>...]` takes the newest versions that `saanru.toml` allows.
- `saanru search [<text>]` lists name, newest version and description of the packages that have
  all words of the text. `--json` prints an object for each.
- `saanru publish` checks the package, lists its files and adds it to the registry, or to the
  one in `--registry`. `--dry-run` writes nothing.

`--offline` uses only what is in the cache. The first three print one line for each package
that is not as it was, and one for each of npm, PyPI and crates.io.

### `saanru run [<file.snru>] [--no-check] [--json] [--interp] [--stats] [--link <lib>] [--cc-flags "<flags>"] [--target <ios-simulator|ios>] [--device <name>]`

Runs the program as native code. The first run compiles it with `$CC` (default
`cc`, `-O2`), which costs roughly 0.1 s for a small program; later runs reuse the
binary until the program, a module it uses, the compiler or Saanru changes.
All checks stay on, and run-time errors read the same as the interpreter's.
Flags:

- `--interp` - use the interpreter, the language's reference semantics. Good
  for a very short program that runs once; much slower for real work.
- `--no-check` - skip run-time contract checks (`requires`/`ensures`). Bounds
  and overflow stay checked, unlike in `saanru build --no-check`.
- `--link`, `--cc-flags` - as for `saanru build`. A program with libraries, source files or
  flags (also from `[link]` in `saanru.toml`) is reused as well, until one of the files changes
  that the compiler and the linker read for it.
- `--stats` - print `stats: <calls> calls, <checks> contract checks, <ms> ms`
  on stderr. Only the interpreter counts, so this implies `--interp`.
- `--json` - report run-time errors as a JSON object instead of text.

Reads input for `Reader::stdin()`, `read_line()` and `stdin_read_all()` from stdin, and passes
the arguments after the file to the program (`arg(0)` is the script path under
`saanru run` and the executable path in a native build; `arg(1)` is the first
user argument in both). Arguments that look like flags go after `--`.

When there is no C compiler, when it fails, when the cache cannot be written, and
always on Windows, the interpreter runs the program. It is slower, so one line on
stderr says so and why, for example ``note: using the interpreter: `CC` names one
program, and there is none called `cc -O1`; flags go in --cc-flags``. With `--json` the
line is `{"event":"note","message":"..."}`. A program that calls C functions the
interpreter does not have stops with exit status 1 instead.

Differences from `--interp`: `spawn` starts real threads; recursion is limited
by a 256 MB stack rather than 20000 calls, and a stack overflow is reported
without its line. Programs that declare `extern fn` run on the system's normal
main thread and stack, which some C libraries require.

The cache is `~/Library/Caches/saanru` on macOS and `~/.cache/saanru` elsewhere
(`$XDG_CACHE_HOME/saanru` when that is set); `SAANRU_CACHE` names another
directory. Native cache keys include the selected executable, its filesystem identity, tool
search paths, SDK settings and Nix wrapper variables (including target-specific settings).
A wrapper that consults other build inputs can set `SAANRU_CC_ID` to an identity covering
those inputs, or to `off` to rebuild on every run. The cache keeps the 200 most recently used programs and all of the last ten minutes, and deleting it is
always safe.

On an eligible native `run` or `test`, Saanru can compile sections of a large program's
generated C in parallel and cache their object files. Editing the body of one function
then reuses the objects whose inputs still match. For a comparison, set `SAANRU_PARTS=off`
to compile one C file, or `SAANRU_PARTS=all` to request sections even for small programs
and surface errors compiling them. Each mode keeps its own executable and native test records
in the same cache. For cold measurements, give each mode a new, empty `SAANRU_CACHE`.
`SAANRU_THREADS` also limits how many C compiler processes Saanru
starts at once for sections and linked sources. `saanru build --emit-c FILE` still
produces one complete C file.

For a program that is linked with more than its own C, Saanru asks the linker which files it reads (`-Wl,-t`) and the compiler
which headers. It keeps their size and time next to the program, and links again when one of them changes, goes, or
is now found in a folder that comes earlier. The linkers of macOS and GNU ld, gold and lld answer. With one that does not,
and with `--cc-flags` that make the compiler do something else (`-x`, `-M`, `-save-temps`, `--coverage`, `@file`), the program is built
on every run. An SDK of Apple counts as one file, its `SDKSettings.json`. Not noticed is a header that `__has_include` looked for in
vain and that is there now.

#### On an iPhone or iPad

`saanru run --target ios-simulator` starts the program in the simulator of Xcode, and `--target ios` on an iPhone or iPad that is connected with this Mac. Both need a Mac with Xcode 27, and the
first one a system for its simulator, from the settings of Xcode under Components. A program with a window draws it there by itself, as it does on a desktop; what is different is in
[STDLIB](STDLIB.md#on-an-iphone-or-ipad).

- **What it prints** is printed here. The arguments go to the program, and so do all variables whose name begins with `SAANRU_`. The command ends with the program, with its exit status. If something else ends the program, that is 1.
  A second start ends the one that runs, and Ctrl-C ends both.
- **`--device`** takes the name of a simulator or of a phone, such as `"iPad Air"`. Without it that is the simulator that is on, or else the newest iPhone of Xcode, which is turned on.
- **Nobody has to write `[app]`** for that. Without it a program has an `id` from its name and its folder, so each has files of its own there.
- **A program without a window** runs in the simulator as in a terminal.
- **A coding agent** can use a program there: `SAANRU_UI_PLAY='click 200 180;type tea;shot tea.png;quit' saanru run --target ios-simulator` taps, types and makes a picture of what the program draws. The clock, the keyboard and menus are of the system, and not on it:
  `xcrun simctl io booted screenshot all.png` makes one of the whole screen. On a connected phone the same steps work, but for `shot`. There `xcrun devicectl device capture screenshot --device NAME --destination all.png` makes the picture.
- **On a phone** Apple lets only signed programs run. Xcode makes the signature: add your Apple account in its settings under Apple Accounts. One that costs nothing is enough for your own phone. The first time, Xcode makes a certificate and a profile for it in that account. On the phone, turn on Developer Mode in its settings under Privacy & Security.
  If Xcode knows several teams, `team` in [`[app.ios]`](#on-the-phones-of-others) says which one signs.
- **What no phone has** is refused: `exec`, Python and JavaScript. `--interp` and `--stats` are for here.

Everything up to the signature is tested with the simulator and with stand-ins for the tools that talk with a phone. On a real one, an iPhone 16 Pro with iOS 27.3.1, the app of `saanru new --ui` and `examples/ui/gallery` were installed, drew their windows and ended with Ctrl-C. The rest, `SAANRU_UI_PLAY` among it, has only run in the simulator so far, and we have not put an app on TestFlight yet.

### `saanru build [<file.snru>] [-o <output>] [--emit-c <path>] [--opt-level <0|1|2|3|s>] [--native] [--lto] [--cc-flags "<flags>"] [--no-check] [--memoize] [--parallel] [--gpu <fn,fn>] [--link <lib>] [--target <triple>] [--static] [--json]`

Generates C11, compiles it with the C compiler and links a native executable.
Prints `built <output>` on success. Without `-o` the program has the name of the package
in `saanru.toml`, or that of the file if one is given.

| Flag | Effect |
|---|---|
| `-o <output>` | output executable path |
| `--emit-c <path>` | keep the generated C at this path; with `--gpu` on macOS, `x.c` comes with `x.metal.m`. Without the flag nothing but the output is left, and no other file next to it is touched |
| `--opt-level <0..3|s>` | passed as `-O<level>` to the C compiler (default `2`) |
| `--native` | add `-march=native` |
| `--lto` | add `-flto` for the C of the program, not for `[link] sources` |
| `--cc-flags "<flags>"` | extra flags, split on whitespace. They come after those of Saanru and of `[link]`, so they win over them. They are for the C of the program, the sources of packages and the linker |
| `--no-check` | remove contract and overflow checks and the bounds checks of arrays, and add `-fwrapv` (overflow wraps). An index outside an array becomes undefined behaviour. Division by zero and the bounds of `Vec` and `Buffer` are still checked |
| `--memoize` | cache pure, self-recursive, integer-parameter functions (purity is provable because Saanru has no global mutable state) |
| `--parallel` | run provably independent `while` loops and recursive calls on several threads (count from `SAANRU_THREADS`, default online CPUs, max 64; loops under 64 iterations run serially) |
| `--gpu <fn,fn>` | run these functions, recursion included, on the Apple GPU when they have enough to do; see [GPU.md](GPU.md) |
| `--lib` | build a shared library with a C header and a Python module instead of a program; see [INTEROP.md](INTEROP.md) |
| `--strict-exports` | with `--lib`: fail when a function of the file cannot be exported |
| `--link <lib>` | add `-l<lib>` (repeatable); `[link]` in `saanru.toml` adds more, also frameworks and source files: see [FFI.md](FFI.md#linking-libraries) |
| `--target <triple>` | select the target: `aarch64-apple-darwin` / `arm64-apple-darwin`, `x86_64-apple-darwin`, `x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`, `x86_64-unknown-linux-musl`, `aarch64-unknown-linux-musl` |
| `--static` | add `-static` (Linux targets) |
| `--json` | report codegen errors as JSON |

The generated C defines `_DEFAULT_SOURCE` and `_POSIX_C_SOURCE` on non-Apple
platforms.

### `saanru bundle [<file.snru>] [-o <folder>] [--target <platform>] [--universal] [--sign <identity>] [--notarize <profile>] [--cc-flags "<flags>"] [--json]`

Makes what users install of a program, in the folder `dist` or that of `-o`: `Name.app` on macOS, and on Linux a
`.tar.gz` with an `install.sh`. It is made on the system that it is for. What the system has to know is in saanru.toml:

```toml
[app]
id = "com.example.player"          # needed: the name of your site backwards, and one for each program
name = "Player"                    # what users see; without it the name of the package
icon = "assets/icon.png"           # a square of 1024 pixels, or 512; on Linux also an SVG
category = "music"
build = 7                          # which build of this version it is, for who hands it out: see below
opens = ["mp3", "flac"]            # endings of the files it can open
schemes = ["player"]               # links that begin with `player:`
resources = ["assets/covers"]      # files and folders that come with it

[app.macos]
minimum = "14.0"                   # the oldest macOS; 14.0 without it, and windows need no older one
info = "macos/info.plist"          # more keys for Info.plist, such as why it needs the microphone
entitlements = "macos/entitlements.plist"

[app.ios]                          # see below
team = "A1B2C3D4E5"
```

- **A key that is not listed here is an error.** Categories are `business`, `development`, `education`, `entertainment`, `finance`, `game`,
  `graphics`, `health`, `lifestyle`, `medical`, `music`, `news`, `photography`, `productivity`, `reference`, `social`, `travel`, `utility`
  and `video`.
- **Its files**: `std::ui::app::resource("covers/a.png")` is the path of a file in `assets/covers`, in the bundle and with
  `saanru run`. See [STDLIB](STDLIB.md#the-program-as-users-have-it).
- **What it opens**: `opens` and `schemes` only tell the system. The program hears of the files and links with
  [`std::ui::app::on_open`](STDLIB.md#what-the-system-and-the-program-say-to-each-other), and on Linux a second start hands them to the program that runs.
- **Libraries that are not of macOS** go into `Contents/Frameworks`, with those that they need, and are found there. A framework that is not
  of the system is refused. On Linux, users install the libraries that the program is linked with.
- **`--universal`** builds for Apple silicon and for Intel, and joins both. Each library has to be for both, too.
- **`--sign`** takes the name of a certificate from the keychain, such as `"Developer ID Application: Ada (TEAM)"`, and switches the hardened
  runtime on. That only loads libraries that you or Apple have signed: a program that opens others, such as Python, needs the entitlement
  `com.apple.security.cs.disable-library-validation`. Without `--sign` the signature has no name. Then the app starts on this Mac, and
  on others only after `xattr -d com.apple.quarantine Player.app`.
- **`--notarize`** needs `--sign`. It sends the app to Apple, waits for the answer and staples it to the app, so that it starts everywhere. The
  profile is what `xcrun notarytool store-credentials` made.
- **On Linux** `./install.sh` puts the program into `~/.local` with its entry, icon and kinds of files, `sudo PREFIX=/usr/local
  ./install.sh` does that for all users, and `./install.sh --remove` takes it away. The program also starts from the folder where it was unpacked.

With a WASI SDK, `saanru bundle --target web` creates an installable offline web app in
`dist/web`. Serve that directory over HTTPS (or localhost while developing). After its first
successful install the service worker can reload the page and its bundled resources offline.
The page reserves `index.html`, `app.js`, `app.css` and `app.wasm` at its root, including
spellings that differ only by case. A resource folder such as `assets` may contain files
with these names.
Each site path and build has its own cache. The manifest uses the app name and includes its
PNG icon when one is configured. Installation is available in supporting browsers, including
Chrome on Android and Edge on Windows. UI programs need a browser with Wasm JSPI.

Use `saanru bundle --target windows-x64` with a WASI SDK and .NET 10 SDK. The first
publish restores the pinned WebView2 package and Windows targeting packs from NuGet.
Copy the complete directory under `dist/windows-x64` to the Windows x64 system and open
`SaanruApp.exe`. The host needs .NET 10 Desktop Runtime and Edge WebView2 137+.
It serves the bundled Wasm and DOM locally through WebView2. `SAANRU_DOTNET` selects
another dotnet executable.

Use `saanru bundle --target android` with a JDK, a WASI SDK, and an Android SDK with
platform 24 or newer and build-tools. It packages the Saanru page in an Android WebView,
under `dist/android` as a debug-signed APK. The device needs Android 7.0 or newer and a
Chromium WebView with Wasm JSPI (137+). Install the resulting file with `adb install -r FILE.apk`.

#### On the phones of others

On a Mac with Xcode, `saanru bundle --target ios` makes `dist/Name.ipa`, which TestFlight and the App Store take. In it is the program itself, without a browser: that of `saanru new --ui` has 1.6 MB.

```toml
[app]
id = "com.example.player"
icon = "assets/icon.png"           # needed here, in 1024 x 1024
build = 7                          # counts the uploads of one version

[app.ios]
team = "A1B2C3D4E5"                # who signs: at developer.apple.com under Membership. Not needed if Xcode knows only one team
icon = "assets/phone.png"          # one that fills its square, if `icon` does not: the phone cuts the corners itself
minimum = "17.4"                   # the oldest iOS. This is the default, and nothing older works
info = "ios/info.plist"            # more keys for Info.plist, such as why it needs the camera
entitlements = "ios/entitlements.plist"
privacy = "ios/privacy.plist"      # what it does with what it learns of its user: keys of PrivacyInfo.xcprivacy
```

- **Who can do that**: a member of the Apple Developer Program, whose account is in the settings of Xcode. Xcode makes the certificates and profiles that are missing.
- **To put it on TestFlight**, make the app once at App Store Connect, with the `id` of `[app]`, and then hand the file to Transporter, a program of Apple.
- **Each upload** needs a new `version` in `[package]`, or a new `build` in `[app]`. Of a version such as `1.2.0-beta.2` Apple sees only 1.2.0, so these need a `build`.
- **Apple asks** whether the program encrypts. `https://` is done by the system, which counts as no. `ITSAppUsesNonExemptEncryption` in `info` answers once for all.
- **`PrivacyInfo.xcprivacy`** says by itself why a program of Saanru looks at the size and the time of files. What a program collects about its user, only `privacy` can say.
- **The local network**: the system asks the user before the program gets to other devices there. `NSLocalNetworkUsageDescription` in `info` says why it wants to.
- **`--sign`** takes another team than the one in saanru.toml. `--universal` and `--notarize` are for a Mac.

`saanru bundle --target ios-simulator` makes `dist/ios-simulator/Name.app` for somebody else's simulator, or for tests: `xcrun simctl install booted dist/ios-simulator/Name.app`, and then
`xcrun simctl launch booted ID`. It needs no account.

An older bundle stays until the new one is whole. With `--json` it prints `{"event":"bundle","made":["dist/Player.app"]}`, and errors as other
commands do. Installers such as `.dmg`, `.deb`, AppImage and Flatpak are not made.

### `saanru check [<file.snru>] [--json] [--timings] [--incremental]`

Parses, resolves modules, monomorphizes and type/borrow/contract-checks the
program. Prints `<file>: ok` on success.

Ordinary successful Unix checks of standalone programs with no contract reports can reuse
the function count from the previous check. The compiler validates the exact bytes and
resolved paths of the recorded inputs and rechecks missing module candidates. Manifests,
UI, foreign code, external solver queries, verification policies, debugging, `--timings` and
`--incremental` use their normal checking paths. The cache under `plain-check-v1` only
serves the CLI summary. Compilation and evidence generation run their own checks.

A project of at least 64 declarations can also recheck a changed leaf on its own when all
its files contain only modules and scalar free functions with straight-line bodies. The
changed file must contain exactly one function that returns an expression of its scalar
parameters and literals. Its canonical path, name, parameters, result type and every other
project input must still match. The normal checker validates the new body. A changed
signature, recursion in the edited body, contracts, ownership-bearing types, or any local
diagnostic switches to the full project check. This optimization never supplies facts to
code generation or evidence verification.

`--incremental` keeps declaration read sets for library reachability under `SAANRU_CACHE`.
Each index belongs to one project entry, compiler release and index format. The keys
are qualified function names and implementation member names. An edit rewrites only buckets
containing changed or removed read sets. The 32 buckets together hold at most 8 MiB per entry. The compiler checks
the current resolved body and the declarations each lookup can read, including
method candidates and generic defaults. An unavailable index or invalid record falls
back to the normal scan. Every invocation still parses and resolves the sources and runs
type, borrow and proof checking. With `SAANRU_DEBUG=1`, stderr reports the number of
read sets reused. The option can be combined with `--watch`.

`--timings` writes one JSON object on stderr for each check, including failed checks
and each `--watch` cycle. The record has `event` set to `timings`, `unit` set to `ms`,
a `stages` object and a `total`. The values are monotonic wall-clock milliseconds.

| Stage | Work measured |
|---|---|
| `load_resolve` | Find the entry, read the package graph, load and parse modules, resolve names and prune unused definitions |
| `desugar_mono` | Desugar surface syntax and impls, and instantiate generic functions and types |
| `check_draft` | Run draft type checks, infer type arguments and prepare rewrites |
| `check_prove` | Run the final type, borrow and contract checks with proof search enabled |
| `audit` | Generate and inspect C when `--no-traps` or `--allow-effects` requires it |

Each stage accumulates its elapsed time across inference rounds and retries.
A stage appears only if the check reached it. The total also includes policy
enforcement and diagnostic output. Watch polling between checks is excluded.

These flags, which `saanru build` takes too, demand more. Breaking one is an
error with the code shown, and the exit code is 1:

| Flag | Demands | Code |
|---|---|---|
| `--require-proved` | every `ensures`, and every `requires` at a call, is proved. A program without contracts passes | `E_UNPROVED_CONTRACT` |
| `--require-contracts` | every function of the program has an `ensures`, except `main` and tests | `E_MISSING_CONTRACT` |
| `--no-traps` | no place is left where the program may stop with a run-time error | `E_UNPROVED_TRAP` |
| `--allow-effects <list>` | the program has only the listed effects, or `none`: `print`, `input`, `files`, `network`, `env`, `process`, `threads`, `time`, `extern`, `python`, `javascript`, `window` | `E_EFFECT` |

With any of them, `check` also prints how much the result covers. None shows
that a program ends, that memory suffices, that `extern` functions and the code of other languages behave, or
that a contract says what you meant. See `saanru audit`.

With `--json`, each diagnostic is one JSON object on stdout:

```json
{"file":"tests/fail/move_error.snru","line":6,"col":13,"phase":"check","code":"E_MOVED_VALUE","message":"use of moved value `a`; it was given away at line 5, column 13: lend it there with `&a`, or give away `a.clone()`","hint":"it was given away at line 5, column 13: lend it there with `&a`, or give away `a.clone()`"}
```

After success, or when only a flag above was broken, the last line is a summary:

```json
{"event":"summary","schema":1,"file":"f.snru","status":"ok","contracts":{"proved":1,"unproved":0,"assumed":0},"functions":1,"with_ensures":1}
```

`status` is `ok` or `rejected`. `assumed` counts `requires` clauses, which
callers must satisfy. `functions` leaves out `main`, tests and the standard
library. `traps` and `effects` are there when they were looked for. `schema`
changes when the meaning of these fields does.

Fields of a diagnostic: `file`, `line`, `col` (1-based), `phase` (`load`, `mono`, `check`,
`codegen`, `runtime`, `usage`), `code` (stable diagnostic code), `message`, and `hint`
when the message suggests a fix. `file` is the module the problem is in.

Diagnostic codes: `E_MOVED_VALUE`, `E_TYPE_MISMATCH`, `E_NOT_EXHAUSTIVE`,
`E_BORROW`, `E_IMMUTABLE`, `E_LITERAL_RANGE`, `E_UNKNOWN_NAME`, `E_DUPLICATE`,
`E_ARITY`, `E_CANNOT_INFER`, `E_THREAD`, `E_UI`, `E_UI_STYLE`, `E_CONTRACT`,
`E_SYNTAX`, `E_UNRESOLVED`, `E_UNSUPPORTED`, `E_UNPROVED_CONTRACT`,
`E_UNPROVED_TRAP`, `E_MISSING_CONTRACT`, `E_EFFECT`, `E_LOAD`, `E_MONO`,
`E_CHECK`, `E_CODEGEN`, `E_USAGE` (see [Flags](#flags)), and run-time codes `E_RUNTIME_TYPE`,
`E_RUNTIME_BOUNDS`, `E_RUNTIME_DIV_ZERO`, `E_RUNTIME_OVERFLOW`,
`E_RUNTIME_CONTRACT`, `E_RUNTIME_STACK`, `E_RUNTIME_DEADLOCK`, `E_RUNTIME_PYTHON`,
`E_RUNTIME_JAVASCRIPT`, `E_RUNTIME_RUST`, `E_RUNTIME_UNSUPPORTED`.

### `saanru check --watch [<file.snru>] [--max-checks N] [--json]`

Watches the entry file, resolved modules, other places an import could resolve, and package
inputs such as `saanru.toml`, `packages.lock` and `interop/rust/Cargo.toml`. Saving the same
bytes to the same resolved path leaves the current result in place. Changing a file, adding
a missing module or redirecting a module symlink runs the full check. Without a file argument,
the watcher finds the current package and reads its entry again after each change. It keeps
syntax for up to 128 files totalling 1 MiB of source in memory. When that cache holds all
source modules, an edit that preserves the module graph, names, imports and generic defaults
also reuses successful name resolution for unchanged files. Every real edit checks types,
contracts and the requested policies on the resulting program. It discovers the solver and
keeps its answers only for that check. Its stdout matches a fresh
`check` with the same options. On stderr:

```
[saanru watch] checked file.snru in 0.08 ms (ok)
[saanru watch] edit-to-diagnostic: 7.57 ms
```

`--max-checks N` exits after N checks, with the status of the last one.

### `saanru contracts [<file.snru>] [--json]`

Prints every contract clause and whether it was discharged statically:

```
file.snru:3:22  add      ensures      result == a + b  [proved: linear]
file.snru:4:22  add      ensures      result >= b  [proved: linear]
file.snru:24:22  not_proved ensures      result >= 1  [runtime-checked]
file.snru:10:23  scale -> checked_div call         b > 0  [proved: interval]
```

`proved: constant` means the clause is the constant `true`; `proved: interval`
means the interval analysis, path refinement and loop invariants sufficed;
`proved: linear` means the Fourier-Motzkin linear prover was needed; `proved:
smt` means the optional external SMT solver proved it (see `SAANRU_SMT`); call
lines are preconditions checked at a call site. `[runtime-checked]` means the clause
is checked when the program runs. With `--json`, one object per clause:

```json
{"file":"tests/pass/modular_contracts.snru","line":10,"col":23,"fn":"scale -> checked_div","kind":"call","text":"b > 0","status":"proved","rule":"interval","role":"obligation","id":"call-1f0e…"}
```

`file` is the module the clause is in. `role` is `assumption` for a `requires`
on a declaration and `obligation` for everything else. A program without
contracts prints nothing.

### `saanru proofs [<file.snru>] [--json] [-o <evidence.json>] [--verify <evidence.json>]`

Lists what the proof checker had to decide: contracts, invariants, indexes into
arrays, and integer arithmetic. Each obligation has a stable ID, which is the `id` of
`saanru contracts --json`, and each proof the facts it rests on:

```
clamp
  clamp.snru:3  ensures  result >= lo  [proved] ensures-f180e605ea96e264
      shows lo <= x
      from  lo <= x  (branch, clamp.snru:6)
```

An `[unproved]` one is checked while the program runs. The ID stays the same when the
code around it changes: it is made from the names of the function and callee, the
text, and the number of equal ones before it in the function.

`-o` writes the evidence to a file and `--json` prints it. `--verify` derives the
obligations from the program again and takes every proof from the file; it exits 1 if
one does not hold, or if the file is not about this program.
`tools/check_evidence.py` checks the same file without the compiler. What either of
them shows is described in [TRUST.md](TRUST.md).

### `saanru audit [<file.snru>] [--json]`

Lists every place where the program may stop with a run-time error, and every
function with an effect outside the program's memory:

```
f.snru:4:204  main  may stop: division by zero
f.snru:4:1  main  effect: print (stdout)
```

It covers every function of the program and what they use of the standard
library; generic functions only as they are used. It reads the generated C, so
a check that code generation could not leave out is always listed. Kinds of
errors: `bounds`, `overflow`, `division by zero`, `contract`, `type`,
`unsupported`, `deadlock` (every task may wait for another), `python` and `javascript` (an
exception), and `stack` (the function may call itself). A proved `ensures` is
not listed, although it is still checked. A `requires` is listed at the calls
that are not proved to satisfy it.

With `--json`, each line is an object with `event` `trap` (`file`, `line`,
`col`, `fn`, `kind`) or `effect` (`file`, `line`, `col`, `fn`, `effect`,
`through`), and the last is the summary described under `saanru check`.

### `saanru fmt <file.snru> [--write]`

Prints the formatted program to stdout; with `--write`, rewrites the file in place. It
sets indentation, spaces and the commas at the ends of lines. Line breaks, comments and
parentheses stay as they are, and so do blank lines, of several in a row one. Formatting
twice gives the same as once, and the program stays the same: if it would not, nothing is
written.

### `saanru doc <file.snru> [--out <dir>]`

Renders Markdown documentation from `///` item comments and `//!` module
comments: module docs, then structs, enums, traits, functions and impl blocks
with signatures. `--out <dir>` writes `<dir>/<stem>.md` and prints
`wrote <path>`.

### `saanru bind <header.h> [--only a,b] [--out file.snru] [--cc-flags "<flags>"]`

Writes `extern fn` declarations for the functions that a C header declares, and an
`extern struct` for each struct they need. The header is a file, or a name such as
`zlib.h` that the C compiler finds. Functions with no counterpart in Saanru are listed at
the end with the reason. The summary goes to stderr:

```
20 function(s) bound, 4 left out
```

`--only a,b` restricts to named functions; `--out file.snru` writes the result; `--cc-flags`
is for the C compiler, which reads the header first. [FFI.md](FFI.md) says how the types
map.

### `saanru test [<file.snru>] [--json] [--interp] [--list] [--filter <text>] [--exact] [--reuse]`

Runs every zero-argument function whose name starts with `test_` (in the root
module or any module) as cached native code, like `saanru run`; `--interp`, or a
machine without a C compiler, runs them in the interpreter. A test passes when
it returns `true` or `()`, fails when it returns `false` or hits a run-time
error (such as a failing `assert`). Natively each test is its own process, so
one that crashes does not stop the rest. A failure names its place
(`--> file:line:col`). Test files need no `main`.

`--list` checks the program and prints one qualified test name per line without
starting a test or the C compiler. With `--json`, each line is a
`{"test":"module::test_name"}` object. `--filter <text>` selects names containing
the case-sensitive text. Add `--exact` to match the entire qualified name.
For example, `saanru test --filter pricing::test_rounding --exact` runs one test.
A filtered run that matches nothing exits 1. An empty listing succeeds.

`--reuse` remembers local successes for tests made of scalar integer and boolean
expressions, assertions, local loops, conditional blocks and direct calls to other eligible
functions. It checks source and contracts on every invocation. A hit prints
`ok (cached)` or adds `"cached":true` to the test's JSON result. The key includes
the compiler binary, project entry path, backend, function bodies and contracts,
transitive callees and scalar constants. Moving source spans can cost a hit.
Native keys include the same toolchain fingerprint as the executable cache, and
for a program with `[link]` or `--link` the files that it was linked with.

Tests using recursion, external state, printing, foreign calls or unrecognized
operations execute each time. Native runs with code of other languages,
`--cc-flags` or compiler overrides also execute each time. A failure always
runs again. An ordinary `saanru test` executes every selected test. Removing
`test-verdicts-v1` under `SAANRU_CACHE` clears the saved results.

```
test test_add ... ok
test test_assert ... ok
3 test(s), 0 failed
```

Exits 1 if anything failed. With `--json`, one object per test plus a summary
`{"tests": N, "failed": M}`. A failed test also has `code`, `file`, `line` and
`col` when a run-time error stopped it.

### `saanru preview [<file.snru>] [--size <w>x<h>] [--text <percent>] [--camera] [--keyboard] [--dark] [--touch] [--picture <file.png>]`

Opens a program that has a window as a phone of 393 x 852 pixels would show it, with a small window beside it. There one chooses any other width and height, how large letters are, whether a camera or a keyboard covers a part of it, whether
it is dark, and whether one touches it in place of a mouse. The small window says what does not fit at this size. Below that is a bar for each size of letters, which is red at the widths at which something does not fit: a click on it goes there.

After a change of a file the program starts anew with the same choices. If it does not compile, the error is in the terminal and the old one stays. The preview ends when one of the two windows is closed.
Arguments for the program come after `--`.

With `--picture` nothing is opened: the program is drawn once, as it is at first, into a PNG with two pixels for each of the window.

It is the program for this computer, with its fonts and its keys. That of a phone differs in both, and so may the lines of a text. It needs macOS or Linux.

### `saanru sizes [<file.snru>] [--from <px>] [--to <px>] [--height <px,px>] [--text <percent,percent>] [--touch] [--json]`

Says what does not fit in the main window of a program, as it is at first, at every width from 320 to 2,200 pixels, 700 and 360 pixels high, with letters of 100, 130, 200 and 300 percent. No window opens.

```saanru
mod std;
use std::ui::Ui;

fn view(day: &i64) -> Ui<i64> {
    ui {
        row(gap = 8, padding = 16) {
            for i in 0..4 { button(on_click = i) { text(["Thursday", "Friday", "Saturday", "Sunday"][i]) } }
        }
    }
}

fn main() { std::ui::run("Party", 0, |day: &mut i64, n: i64| { day = n; }, view); }
```

```
$ saanru sizes f.snru
f.snru:7:35: button "Saturday" sticks out of the row around it, 207 px to the right
  100 % letters: up to 365 px wide; 130 %: up to 424 px wide; 200 %: up to 577 px wide; 300 %: up to 792 px wide

1 thing does not fit in windows 320 to 2200 px wide and 700 and 360 px high. Everything fits with
  100 % letters: from 366 px wide on
  130 % letters: from 425 px wide on
  200 % letters: from 578 px wide on
  300 % letters: from 793 px wide on
```

With `flex_wrap = "wrap"` in the `row` everything fits: a button that has no room beside the others goes below them.

What is a finding:

- a text or control that is cut off, or that goes over an edge of what it is in or of the window;
- a text with less room than its longest word, or than about ten letters of a longer one, and a `scroll` or `list` in which one sees less than two lines;
- with `--touch`, as on a phone without a mouse, also a control of less than 44 pixels with another one right beside it.

What can be scrolled into sight is fine, and so is what the program has put over something else with `position`, as long as the window shows it. Each width is looked at in steps of 8 pixels, and where something begins or ends exactly. Windows that are smaller than `least_width` and
`least_height` allow are left out, but not with `--touch`: a phone does not ask about that.

The exit status is 1 if something does not fit. With `--json` each range of widths is a line with an object: `file`, `line`, `column`, `message`, `text_size`, `height`, `from` and `to`.
A program that needs a model with something in it asks in a test: [`w.misfits_at_any_size()`](STDLIB.md#every-size).

### `saanru ui css [--watch]`

Runs the Tailwind of the project, which finds the classes in the `.snru` files and writes them as CSS for [`ui { }`](SPEC.md#classes-and-properties-of-css).
To begin, install it, and write one line into `src/app.css`:

```sh
saanru install npm tailwindcss
saanru install npm @tailwindcss/cli
echo '@import "tailwindcss";' > src/app.css
```

```toml
[ui]
tailwind = "src/app.css"
```

Then `saanru ui css` writes `src/app.tailwind.css`. Commit that file: `saanru check`, `run` and `build` read it, and need neither
Node.js nor the network. Run the command again when the program has new classes; the error about a missing one says so. With
`--watch` it runs after every change until you stop it.

It takes the `tailwindcss` in `node_modules` of the package, in `interop/npm`, where `saanru install npm` puts it, or in
`node_modules` of a folder further up. It is made for Tailwind 4, and tested with 4.3.5. Which classes do not work yet is in the
[design](UI_DESIGN.md#tailwind).

### `saanru lsp`

Speaks LSP over stdio with full document sync, diagnostics, hover and go-to-definition.
`textDocument/documentSymbol` lists the open file's named declarations and methods. It returns
flat symbol locations with a container name for methods. `textDocument/foldingRange` returns
line ranges for complete multiline brace blocks. Braces in strings and comments are ignored.
Both requests use the latest open buffer. An unparseable document has an empty outline;
balanced blocks can still fold when only the syntax is incomplete. Positions count zero-based
lines and UTF-16 code units. The server supports `initialize`, `shutdown` and `exit`.

`workspace/symbol` searches names in .snru files in the editor's workspace folders, or its
root URI. Unsaved buffers take precedence. Without a workspace it searches open local files.
A query is a case-insensitive substring. An empty query matches all names. Results are sorted
by name, file and source order and limited to 200. Hidden directories, node_modules, target
and symbolic links in a workspace are skipped. Adding or removing workspace folders, renaming
files and closing unsaved buffers take effect on the next search.

Use the editor's Rename Symbol command on a Saanru free function or constant, its import,
or a reference to it. The server returns a previewable workspace edit. Open buffers take
precedence over files on disk. Explicit import aliases keep their spelling. Locals, methods,
types, foreign declarations, async functions and `main` have no rename provider.

A rename looks at every program that can use the name:

- the entry of `saanru.toml` and `src/lib.snru`, or without a manifest the document itself;
- every other `.snru` file of the project with a `mod` of a module other than `std`, such as a
  test or a second program. The project is the folder of `saanru.toml`. Without one it is the
  workspace folder, or the folder of the document if the editor has no workspace. Hidden
  directories, node_modules, target and symbolic links are skipped.

It checks each program that loads the declaration, edits all of them together, then checks
them and resolves the references again. It refuses

- a new name that is taken, or that would change what a reference means in any program;
- a reference that names different declarations in different programs;
- an edit outside the project or the workspace;
- an entry, library or document with an error, unless another program loads it without one;
- any other program with an error if it, or a module that only it loads, has the old name.
  The message names the file. A program with an error that does not have the name is left alone.

Applications in other folders that depend on the project are not looked at. Nor are programs
that load the declaration only through `mod std;`. Each program is checked twice, which takes some
milliseconds for each: a rename that concerns hundreds of them takes seconds.

## Environment variables

| Variable | Used by | Meaning |
|---|---|---|
| `SAANRU_WASM_CC`, `SAANRU_WASM_LD` | `compute --emit-wasm` | paths to a wasm32-capable Clang and LLVM's wasm-ld (defaults `clang` and `wasm-ld`) |
| `CC` | `build`, `run`, `test`, `bind`, `compute`, `lock` | the C compiler (default `cc`): the name or path of one program, without flags. Flags go in `--cc-flags`; with some in `CC`, `build` fails and `run` interprets, and both say so. When there is no C compiler, the message says how to install one on this system |
| `SAANRU_PATH` | all commands | colon-separated module roots searched after the file's directory, the working directory and manifest dependencies |
| `SAANRU_PYTHON` | `run`, `build`, `test`, `install` | selects the interpreter and its packages for a build. A new project environment is created with this Python. With it unset, a build uses `.saanru/python`, then `python3` on `PATH` |
| `SAANRU_LIBPYTHON` | programs that use Python | the library of Python (`libpython3.x.so`, `.dylib`) to open instead of the one that was found at the build |
| `SAANRU_NODE` | `run`, `build`, `test`, and programs that use JavaScript | the `node` to use. Else it is `node` on `PATH` |
| `SAANRU_REGISTRY` | `install`, `update`, `search`, `publish` | the registry: a folder, or the address of a git repository with `#folder`. It comes before `[registry] url` in `saanru.toml` |
| `SAANRU_OFFLINE` | the same | `1` is `--offline` |
| `SAANRU_CACHE` | `run`, `test`, and the commands for packages | the folder for programs that were built and packages that were fetched |
| `SAANRU_UI_TIMES` | programs with a window | with `1`, how long frames took and what the longest one was spent on, on stderr at the end |
| `SAANRU_UI_WORK` | native windows | log coordinate queries, tree visits and platform text-cache misses with input bytes per event. Build with `--cc-flags -DSAANRU_UI_ALLOCATIONS` to include the count and requested bytes of Saanru value allocations on the UI thread. |
| `SAANRU_THREADS` | `build --parallel`, and every command that checks a program | number of worker threads (clamped to 1..=64). For the compiler: how many cores check functions at once, all of them by default. What it says does not depend on it |
| `SAANRU_OPENSSL` | programs that use `std::tls` or `https://` | folder with `libssl` and `libcrypto` to use instead of those that are found, see [WEB.md](WEB.md#https) |
| `SAANRU_SMT` | `check`, `contracts`, `run`, `build`, `test` | path to an SMT solver executable (e.g. `z3`) used as an optional proving backend. If unset, `z3` or `cvc5` on `PATH` is used when present; with no solver, clauses it would decide stay `runtime-checked`. It is asked about claims that are open without it, for up to 3 seconds each |

## Pages

`saanru build src/main.snru --target web -o dist` makes a folder that any web server can hand out: `index.html`, `app.js`, `app.css` and
`app.wasm`. Without `-o` it is `dist`. The program is the one of a window, with `std::ui::run` or its relatives: what is the same and what is
not is in [UI_DESIGN](UI_DESIGN.md#in-a-page). It needs the same WASI SDK as below. Images that the program names by a path are copied. Requests and
WebSockets go to the browser: see [WEB.md](WEB.md#in-a-page-of-a-browser), also for a server in Saanru that hands out the folder. A page has to
come from a server, since browsers open no `file://` with modules in it. They have to be Chrome or Edge 137, Firefox 153, Safari 27, or later.

Files are asked for with a mark of what is in them, such as `app.js?v=3f0c...`, so a browser never takes one of them from an older build out of its
cache. Only `index.html` has no mark: a server should send it with `Cache-Control: no-cache`, as `Router.files` does, or a browser may show the
older page for a while. When the files are replaced while a page loads, it loads once more. A build leaves files alone that would be the same, and removes the
`.br` and `.gz` of those that it replaces.

## WASI applications

`saanru build src/main.snru --target wasm32-wasip1 -o app.wasm` builds a command with
a WASI Preview 1 entry point (`_start`) and exported linear memory. Install a WASI SDK
and set `WASI_SDK_PATH` to its root, or put `wasm32-wasi-clang` on the path.
Run the result with `wasmtime app.wasm`. Stdin, stdout, arguments and directory grants
come from the host. A directory must be supplied explicitly to Wasmtime, for example
`wasmtime run --dir . app.wasm`.

For an application-specific host service declare a scalar `extern fn` in Saanru and list
its C symbol with `--wasm-imports adjust`. The host supplies that function under
`saanru_host.adjust`. The normal compiler checks its signature. WASI and browser hosts
must supply the module's actual imports to instantiate it. The browser acceptance fixture
implements the descriptors for its input and output. Embedded Python, Node, native
threads, tasks, connections and OS process services require facilities outside this command target,
and a program that uses them is refused. Ordinary
Saanru strings, control flow, contracts, `mod std;` and source modules use the usual compiler.

An address has 32 bits there. A buffer or a text that would need more memory than that ends the
program with `out of memory`, as a system without enough of it does. Functions of C with a `long` are
refused, since it has 32 bits as well: `llabs` and `strtoll` do the same with 64. The stack has 8 MB, and
recursion that is deeper is a trap of the host, without a message of Saanru.

## The generated C file

In checked builds, `--emit-c` marks proof-based bounds and arithmetic elisions with
the corresponding stable obligation IDs. Use `saanru proofs FILE -o evidence.json` and
`python3 -B tools/check_lowering.py app.c evidence.json` to replay their arithmetic and
compare each lowering with the proof's operation kind. A generated inventory records
the obligation ID and digest of each annotated C expression, and how many bytes before the inventory it is.
The checker
finds removed, moved or edited annotations and verifies the generated operator or helper
for arithmetic and indexing. A narrowing check may lower to its operand alone.
An ID depends on the qualified function, claim, kind and occurrence among identical claims.
Moving the source down a line preserves it. This checks recorded elisions. Deriving every
required guard from arbitrary C and validating the native compiler are outside its scope.

`saanru build --emit-c out.c` writes the generated C11. It is portable C11 with
POSIX calls guarded by `_POSIX_C_SOURCE` on non-Apple platforms. It includes
the Saanru runtime (refcounted strings and buffers, checked arithmetic,
threading, file I/O, formatting) and one `static` C function per Saanru function
named `saanru_f_<mangled name>`, with names mangled injectively (`::` and
punctuation become `_<hex>_`). User types are `saanru_s_<mangled>`; enums are a
tag enum `saanru_tag_<mangled>` plus a tagged union struct; `dyn Trait` is a
closed-world tagged union `saanru_dyn_<mangled>`.

If the program uses `std::task::attempt`, compile this file with `-fexceptions`, as `saanru build` does.
Without it an error that is caught leaves behind what the functions on its way had in use.

## Exit status of `saanru` itself with `--json`

Diagnostics go to stdout (JSON lines) while `saanru check`/`build`/`run` still
exit 1 (compile error) or 2 (run-time error) as described above.
