# Plan: what desktop programs still need from Krait

Status: all packages are built, for 0.5.0. The owner accepted the plan on 2026-12-30, with all defaults of [Decisions](#decisions-for-the-owner).
Each package has a part "**Built.**", which says what differs from the plan and what nobody has tried. The plan answers a report that was written while
building Afterglow, a music player. Every claim of the report was checked against Krait 0.4.0
(`bc12cfd`), most of them with a small program. Paths and line numbers are those of that commit.

- [What the check found](#what-the-check-found)
- [Order of work](#order-of-work)
- [Working next to the other agent](#working-next-to-the-other-agent)
- [The work packages](#the-work-packages)
- [Not planned, and why](#not-planned-and-why)
- [Decisions for the owner](#decisions-for-the-owner)
- [Claim by claim](#claim-by-claim)

## What the check found

The report is right about nearly everything that is missing. Six of its statements are wrong or out of
date, and five problems are not in it.

**Wrong or out of date**

| The report says | What is true |
|---|---|
| 0.4.0 has no tag and cannot be installed | It was released on 2026-12-30. The installer delivers it, with the three fixes |
| `select` has no change event, so a choice cannot be heard | Each `item` in it has `on_click`, which sends its message when it is chosen |
| A large `Vec` given to a thread is copied | Only one that is lent with `&` and awaited with `t.await`. One that moves in and has no other handle is not copied. For 20 million `i64`: 95 ms lent and awaited, 58 ms moved, 59 ms without a thread |
| A returned `char*` needs a copy by hand | `ptr_read_str` makes the copy in one call |
| A handle of C has to be closed by hand | `extern type Name { drop: f }` frees it when its owner goes ([SPEC](SPEC.md#handles-of-c)). Afterglow uses a plain `Ptr` for its database |
| No test opens menus | `tests/ui/window/menu.kr` chooses from the menu bar and from context menus. What is true: no test opens the popup of the system itself |

**Not in the report**

1. **Every program with a window takes seconds to check.** A window with one button takes 4.8 s, Afterglow
   11.7 s, on a busy M5 Pro. The cause is known, see [P1](#p1-check-programs-with-a-window-in-under-a-second).
2. **`Vec::map`, `filter`, `fold` and `each` are for `i64` only**, not just `sort` and `contains`.
3. **`map_err(E::A)` fails with a wrong message.** As a method it says `type arguments keep growing in f`;
   as a function, that `E::A` needs a payload. A variant cannot be given as a function.
4. **`fn drop(&mut self)` compiles and is never called.** Who comes from Rust expects that it is.

5. **A callback that C calls on another thread crashes, or runs without protection.** With `spawn` anywhere in the
   program it ends with signal 11: the slot of the closure is `KRAIT_PER_THREAD` (`src/codegen_c.rs:5796`), so the other
   thread finds an empty one. Without `spawn` the closure runs on that thread, while counts and tasks are
   made for one. Tried with a C file that calls back from `pthread_create`. [P5](#p5-messages-from-other-threads) has to turn both into an error.

## Order of work

Each package can be released alone. A package starts when those before the arrow are done.

```mermaid
flowchart LR
  P1[P1 fast check] --> P4[P4 events and timers]
  P2[P2 link and run cache] --> P8[P8 krait bundle]
  P2 --> P9[P9 audio and media keys]
  P3[P3 core library]
  P5[P5 messages from threads] --> P7[P7 app and system]
  P5 --> P9
  P4 --> P6[P6 slider, canvas, fonts]
  P7 --> P8
  P10[P10 patterns and text]
  P11[P11 test speed]
```

| Order | Package | What it gives a program | Report |
|---|---|---|---|
| 1 | P1 Fast check | every edit of a window program is answered in under a second | 6 |
| 2 | P3 Core library | `sort_by`, `contains`, `map` and more for every type | 4, priority 8 |
| 3 | P4 Events and timers | drag, hover, focus, scroll, `on_frame`, clipboard | 2, priorities 1 and 2 |
| 4 | P5 Messages from threads | a player or a key of the system can wake the program; no polling | 3, priority 5 |
| 5 | P6 Slider, canvas, fonts | scrubber, visualizer, the fonts of a design | 2, priorities 1 and 7 |
| 6 | P2 Link and run cache | one place for link flags; a second `krait run` starts at once | 5, 6, priorities 9 and 10 |
| 7 | P7 App and system | settings, folders, dropped files, "Open with", notifications, watching folders | 1, priorities 3 and 4 |
| 8 | P8 `krait bundle` | a signed `.app`, and an installable folder on Linux | 1 |
| 9 | P9 Audio and media keys | playback without Objective-C in the program | 1, priority 6 |
| 10 | P10 Patterns and text | guards, nested patterns, `f"{x:>5}"`, `+` for texts | 4 |
| any | P11 Test speed | one case of `tests/run.sh` alone, and the rest on several cores | 6 |

P1 is first because each later package is developed with windows. P2 comes sixth although it is small:
the other agent is changing the same files now.

The plan had suggested three releases. All of it is in one, **0.5.0**, with the work of the other agent.

## Working next to the other agent

The other agent has about 60 changed files in `~/projects/krait`, not committed. This work is in
`~/projects/krait-next` on the branch `platform`.

| Done by the other agent, so not in this plan | Where |
|---|---|
| Quit can be refused or used to save: `std::ui::run_guarded(.., before_quit)`. That is priority 3 of the report | `std/ui/window.kr`, `runtime/window.m` |
| `std::fs::read_dir` with one entry for each file | `std/fs.kr`, `runtime/directory.c` |
| The cache notices another C compiler or other flags of it | `src/cc.rs`, `src/cache.rs` |
| A cache for unchanged checks. It leaves out programs with a window or C, so it does not replace P1 | `src/check_cache.rs` |
| Cancelling a read of stdin, strict JSON, caret in Hebrew text | `std/task.kr`, `std/json.kr`, `runtime/window/` |

Rules:

1. Before each package, `git rebase main`. A package that needs a file which the other agent still has open
   starts with the files it does not need.
2. Files that both touch: `src/check.rs`, `src/main.rs`, `src/codegen_c.rs`, `src/cache.rs`, `src/cc.rs`,
   `std/task.kr`, `std/ui/mod.kr`, `std/ui/window.kr`, `runtime/window.m`, `runtime/window/`. New code there goes into new
   files where that is possible: `std/ui/pointer.kr`, `std/ui/canvas.kr`, `runtime/window/system.m`, `runtime/port.c`.
3. P2 waits until their change of `src/cache.rs` is on `main`, and P7 until `before_quit` is.
4. One commit for each step that is green, with code, tests and docs. No push without the owner.

Afterglow is not changed by this work. Each package says what Afterglow could then leave out.

## The work packages

"Done when" is what has to be shown before the package counts as finished. The suites of
[AGENTS.md](../AGENTS.md#which-checks-for-which-change) for the changed files come on top, and so does
one full run of `tests/run.sh` at the end of each package.

### P1. Check programs with a window in under a second

**Cause, measured** with `krait check --timings` and a build that times each function (load average 57, so the
shares count more than the times):

| | One button | Afterglow |
|---|---|---|
| Functions after `mono.rs`, most of them `std::ui` | 4,452 | 6,176 |
| Rounds that look for type arguments | 8 | 11.5 |
| `check_draft`: all functions again in each round | 2.1 s | 6.3 s |
| `check_prove`: search and kernel | 2.8 s | 4.8 s |
| Whole check | 5.2 s | 11.7 s |

No single function is slow: the ten slowest are 7 to 9 % of the time to prove. The rest is repetition, and one core.

1. **Check again only what is new.** In the loop of `finish` (`src/main.rs:1663`) a round differs from the last one
   in functions that had something open, and in new copies of generic ones. Keep the functions of the last round by
   name, so that their trees stay at their addresses, and give `check::check` the set to visit. What the others
   gave (`rewrites`, `ops`, string methods) stays valid because their trees did not move. The check of the
   whole final tree (`check_prove`) stays as it is. So a mistake here can give a wrong error, but no wrong proof.
2. **Prove on several cores.** The loop over functions in `check.rs:4600` reads shared tables and gives results for
   one function. Split it: types first, in order; then `range::analyze` and `proof::check` in
   `std::thread::scope`; then join the results in the order of the program. The solver is already one per thread
   (`src/range.rs:2915`). Threads need the stack size that the main one has. `KRAIT_THREADS=1` turns it off.
3. **Less copying.** The profile shows hashing, `malloc` and `memmove` on top, from copies of `range::State` and of
   scopes. Look at this only after 1 and 2, with a new profile.

Invariants that must hold: 2 and 3 of AGENTS.md. No facts from a file, no change of `proof.rs`.

Done when:

- the example with one button and a copy of Afterglow check in under 1 s on an idle M5 Pro, 5 runs each;
- `check --json`, `contracts --json` and `proofs` give the same bytes as before for `tests/pass`, `tests/fail`, `examples/` and
  `examples/ui`, with 1 thread and with 18, ten times each;
- the check of 2,082 functions in `benchmarks/comparison` is not slower than before;
- `prove_fuzz`, `assign_fuzz`, `assert_fuzz`, `proof_fuzz` and `data_fuzz` pass with new seeds.

**Built.** Steps 1 and 2; step 3 was not needed. A third cause turned up: every program with a window was checked twice.
`std::ui::test` used a text again after `format("{}", [place])`, an error only in the first of two ways to check that call,
so the whole program was checked once more with all of the library. `format` now only reads its values, in every program.

| `krait check`, M5 Pro with a load average above 100 | before | after |
|---|---|---|
| `examples/ui/tasks`, best of 3 | 3.93 s, 3.7 s of CPU | 0.36 s, 1.7 s of CPU |
| Afterglow, 1 run | 11.16 s, 9.9 s of CPU | 0.89 s, 3.6 s of CPU |

`check --json`, `contracts --json`, `proofs` and the generated C of 678 programs were compared with the compiler before it, with one
thread and with all: the same bytes, but for one program that native code had run wrong. Its case is `tests/pass/given_later.kr`.

### P2. Link flags in one place, and a cached `krait run`

```toml
[link]
libs = ["sqlite3"]

[link.macos]
frameworks = ["AVFoundation", "AudioToolbox"]
sources = ["macos/playback.m"]
flags = ["-fobjc-arc"]

[link.linux]
libs = ["pulse"]
```

1. `src/manifest.rs`: `frameworks`, `sources`, `flags`, and the tables `macos` and `linux`. Unknown keys are
   accepted today, so a wrong key in `[link]` has to become an error, or a typing mistake stays unseen.
2. `sources` are files in the package. Each is compiled alone into the cache, with a key of its content, the files it
   includes (`-MD`), its flags and the compiler. `src/packages/window.rs` does this for `window.m` already: move its `compile` to
   a place that both use.
3. `run`, `test`, `build`, `check` and `audit` all read the same table. `--cc-flags` stays and is added at the end.
4. **Cache for linked programs.** `src/cache.rs:88` never uses a program with libraries again. Ask the linker which
   files it read (`-Wl,-t`), and keep their path, size and time next to the program. All the same: use it. If the linker cannot
   say, link again as today. `--cc-flags` that name files count in the same way.
5. A framework that a source imports and nobody names: after a link error, say which `[link.macos] frameworks` is missing. Clang links some
   by itself, which is why Afterglow works without `AudioToolbox` in its list. That is not an error.
6. Packages: `[link]` of a dependency counts too. `sources` of a package run as native code, so they have the effect `extern`, and
   `krait install` shows it. Their folder is `interop/`, which packages may already have (`FOLDERS` in `src/registry/files.rs`).

Done when: a program with `sqlite3` and an Objective-C file starts the second time without a C compiler (a `CC` that counts its calls says 0);
changing the `.m`, a header it includes, a flag or the static library links again; `cli_test.py` has these cases on both systems;
SPEC, CLI and PACKAGES say it.

Afterglow leaves out the long `--cc-flags`.

**Built.** All six steps, on macOS and Linux: `src/link.rs` (the table, flags, the list of the linker), `src/objects.rs` (sources and the window, one
object each), `src/inputs.rs` (files that something was made from). A second `krait run` of a program with `sqlite3` and an Objective-C file calls
the C compiler 0 times; a changed source file, header, flag or static library is noticed (`tests/cli_test.py`, `tests/link_fuzz.py`). Such a start
took 27 ms instead of 1,055 ms on the busy M5 Pro (median of 11, measured in turn), and 4 ms instead of 301 ms in the Linux VM.
A copy of Afterglow builds and passes its tests with `[link]` alone. What differs from the plan:

- Beyond the plan: the C of a linked program has an object of its own, so a change in a `.m` compiles and links only that. A library that would be found earlier than
  the one that was linked counts as a change, and so does such a header. `krait test --reuse` keeps results of linked programs, but still not with
  `--cc-flags`. `krait publish` compiles the sources once. `krait.lock` has frameworks, flags and sources. Several first runs wait for one build.
- An SDK of Apple counts as one file, because a look at its 1,300 headers took 50 ms. The plan asks for each included file.
- `flags` are for the sources and the linker, not for the C that Krait makes: `-ffast-math` would change what the program computes.
- Sources can also be `.cc`. They have to be there for both systems, so that a mistake shows on either.
- Afterglow does need `AudioToolbox` in its list with this SDK, and the message of step 5 says so.
- Headers that Krait offers to C sources go into the table `HEADERS` in `src/objects.rs`. It is empty until P5.

### P3. The core library for every type

`==` works on structs in generic code, also with a `String` in them, so most of this is Krait in `std/vec.kr`.

| Method of `Vec<T>` | Note |
|---|---|
| `contains(&T)`, `index_of(&T)`, `position(fn(&T) -> bool) -> Maybe<i64>`, `find`, `any`, `all` | |
| `sort_by(fn(&T, &T) -> bool)`, `sort_by_key(fn(&T) -> i64)` | stable, merges like the two `sort`s of today |
| `insert(i, x)`, `retain(fn(&T) -> bool)`, `dedup()`, `swap(i, j)`, `reverse()`, `remove_at(i)` | |
| `map<U>(fn(&T) -> U)`, `filter`, `fold<A>`, `each` | a method with a type parameter of its own works today |

1. **First let `impl Vec<i64>` win over `impl<T> Vec<T>`** in `mono.rs`. Today two methods of one name are
   `duplicate function` (`E_DUPLICATE`). This keeps `map(|x: i64| ..)` working. A method in `impl<T>` must also cost nothing and give no error for a
   type without `==`, as long as nobody calls it.
2. The same for `Map`: `each`, `retain`, `get_or_insert`, and `Set::each`.
3. **A variant as a function**: `map_err(r, Error::Io)` and `r.map_err(Error::Io)`. `sugar.rs` or `check.rs` writes the closure. This also removes the wrong message.
4. **`fn drop(&mut self)` without a caller**: an error that points to `extern type` and `std::task::finally`. New text in `suggest.rs`.
5. **Hashes**: `std::hash::sha256(bytes) -> String` in Krait, so that both backends do the same. `hash` stays the fast one that is not for this.
6. Contracts where the prover can use them: `position` and `index_of` give less than `len`.

Done when: `vec_model.py` and `map_model.py` cover each method with random programs for `i64`, `String` and a struct; `fault_test.py` finds no leak when a
callback fails in the middle of `sort_by`, `retain` or `insert`; `sha256` agrees with `hashlib` for lengths 0 to 200 and one of 10 MB; the sort of
`i64` is not slower. `STDLIB`, and the topic of the guide on collections.

**Built.** All six steps and each method of the table, in `std/vec.kr`, `std/map.kr`, `std/set.kr` and `std/hash.kr`. A program gets
only those methods of the library that it calls for a type (`src/mono/copies.rs`), so new ones cost nothing: `krait check` of
`examples/ui/tasks`, `notes` and `covers` takes 10 % fewer instructions than before, with 1,152 functions for 1,636, and all three have the same number of
rounds. Without that the new methods would have made it 3.2 times as slow. Where an element has no `==` and the program
calls `contains`, the error is at the call and no longer in `std/vec.kr`. What differs from the plan:

- `contains` and `index_of` take a `Lent<T>`, as the keys of a `Map` do: `v.contains(3)`, `v.contains("a")`, `v.contains(&song)`. So they are one
  method for all types, and what was there for `i64` and `String` still works. `sort()` is for every type with a `<`, also `f64`.
- `map`, `filter`, `fold` and `each` of a `Vec<i64>` keep functions of an `i64`, and its `map` and `fold` give any type now.
- Contracts: only `index_of` has one, `result >= -1`, which is proved. Neither that a result is less than `len` nor a claim about it in a caller can be
  proved: the kernel does not follow a struct with a `Buffer` in it, even in `if i < v.len { return i; }`. As a contract that is
  open it would cost a check and break `--require-proved`. `position` gives a `Maybe`, about which a contract cannot speak.
- `sha256` takes a text, also one that is not UTF-8, and `sha256_bytes` a `Vec<u8>`. 10 MB take 0.09 s.
- Also new: `truncate`, and an error for `impl Drop for`. When a function that the caller gave fails, `sort_by` and `retain` leave all as it was.

Measured on an M5 Pro: a sort of 2 million `i64` and of 200,000 texts takes 1.735 billion instructions before and 1.719 after (3 runs each).

### P4. Events, timers and the clipboard

`Element` in `src/ui.rs:46` has a table of events. These are new, for every element:

| Event | Gives | Note |
|---|---|---|
| `on_pointer = \|p: Pointer\| -> Maybe<Msg>` | `phase` (`Down`, `Move`, `Up`, `Cancel`), `x`, `y`, `width`, `height` in pixels of the element, `button`, `clicks`, `shift` and so on | after `Down` the element has the pointer until `Up`, also outside of it |
| `on_hover = \|is_in: bool\| -> Msg` | | |
| `on_focus = \|has: bool\| -> Msg` | | |
| `on_scroll = \|s: Scroll\| -> Msg` | `top`, `left` and the size of the content | at most once for each frame |
| `on_frame = \|ms: i64\| -> Msg` | the time since the last one | runs with the screen while the element is in the view and can be seen |

- `on_pointer` follows `on_key`, which already takes a function that gives a `Maybe`. `Maybe::No` leaves the event to who is around it.
- **`on_frame` is in the view, not a handle.** It ends when the element goes, so nobody forgets to stop it. It uses `krait_win_tick`, which runs only for
  motion of CSS today, and `requestAnimationFrame` in a page. `std::ui::test` moves it with `w.advance(ms)`.
- `inbox.every(ms, || -> Msg) -> Timer` for clocks that do not draw, with `timer.stop()`.
- `inbox.copy(text)` and `inbox.paste(|t: String| -> Msg)`. The second gives its answer later, because a browser must ask first.
- `std::ui::is_dark()` and `std::ui::less_motion()` can be used in a `view`. `src/ui.rs` turns them into a field of `Frame`, since `effects::of_views` rightly refuses
  the call of the system. A change of the setting runs the view already.
- `list(show = row)`: brings that row into sight when the number changes. A `scroll` gets the same with the label of an element.

Work: `src/ui.rs` (table, closures that lend), `std/ui/mod.kr` (event constants), `std/ui/window.kr` (`handle`, `press`, `release`, `point_at`),
`std/ui/web.kr` with `runtime/web_ui.js`, `std/ui/test.kr` (`w.drag(label, from, to)`, `w.advance`), `src/fmt.rs`. No new kind of event is needed for the pointer: `EV_MOVE`,
`EV_DOWN` and `EV_UP` are there on both systems.

Done when: one program with all events prints the same in `std::ui::test`, on macOS, on Linux and in Chrome; a drag that leaves the window still ends with `Up`, and one
that a dialog interrupts with `Cancel`; a program with no `on_frame` draws nothing while idle, and with it draws at the rate of the screen; selecting text and scroll bars work as before.

Afterglow leaves out the loop of 80 ms (`src/player.kr:103`).

**Built.** All rows of the table, `inbox.every`, `copy` and `paste`, `is_dark`, `less_motion`, and `show`. `std/ui/pointer.kr` decides who hears what, for the window, a page and a test. `tests/ui/window/pointer.kr`
prints the same in `std::ui::test`, interpreted and native, on macOS, on Linux and in Chrome. Pointers of a real desktop were tried under openbox and sway; on macOS only played events.

- More than the plan: `Scroll` has the size that can be seen too, or nobody knows where the end is. `button` is an enum, and places are an `f64`. `w.point` is one event of the pointer alone. `on_hover` and `on_focus` count what is in the
  element. After `timer.stop()` not even a message comes whose time was over, and a busy program gets one instead of all that it missed.
- Other than the plan: a `Move` comes only while a button is down. The bits of the events are constants next to those that were there, and `src/fmt.rs` needed no change. For the right and the middle button the runtime
  sends `EV_UP` now, and says when the desktop took the pointer away.
- Not there: `on_pointer` for a finger on Linux gets a tap only, since moving it scrolls.
- Measured: a window without `on_frame` drew 1 frame in 2 s, and one with it 253 in 2.1 s, at the 120 Hz of a play (M5 Pro). Under sway on a CPU an idle window took no time of the processor, and the 2 s in which it was hidden did not count. The counts of
  `benchmarks/ui/bench.out` are the same. A page grew by 5 to 7 kB with gzip, most of it for timers, the clipboard and the half in JavaScript: a program without these events leaves the rest out.

### P5. Messages from other threads

A new type, `std::task::Port<T>`: the end that can leave the thread.

```krait fragment
extern fn player_on_end(to: &Port<i64>);        // C keeps it and calls krait_port_send_i64

let port: Port<i64> = Port::new(64);
player_on_end(&port);
inbox.send_later_all(port, |code: i64| -> Msg { Msg::Ended(code) });
```

1. **Runtime** (`runtime/port.c`): a queue with a lock, a count of holders, and the loop to wake. It wakes as `krait_task_call` does, the only function of
   `task.c` for other threads (invariant 8). A full queue: `send` gives `false`, and never blocks a thread of the system.
2. **What crosses**: the value moves or is copied whole, as with `spawn`. `T` may hold nothing that stays on its thread (`E_THREAD`).
3. **C** gets a header with `krait_port_send_i64`, `_f64`, `_text`, `_keep` and `_drop`. `krait_port_send_*` after the program has dropped its end does nothing.
4. **Krait threads** can use `port.send` in a `spawn`. That closes the gap "no channels between threads" of [SPEC, section 23](SPEC.md#23-not-implemented-yet).
5. **The interpreter** runs a spawned closure at once, so the queue is a list there.
6. **A callback on the wrong thread** gets a check, with and without `spawn` in the program: it stops with an error that names `Port`. This is a fix of its own and can come first, with a case in `tests/native_fail`.
7. **`std::task::on_thread(|| -> T) -> Task<T>`**: the ten lines with `let to = &mut found` and `spawn` that SPEC shows, as one call. Its result can go to `send_later`.

Done when: TSan and ASan are clean with 8 threads that send 1,000,000 values while the program drops its end in the middle; a window that waits
uses no CPU and shows a message from a thread within a frame; `task_fuzz.py` has ports; deadlock detection knows that a port in the hand of C can still send.

**Built.** All seven steps, for macOS and Linux. [STDLIB](STDLIB.md#ports) has the type and `on_thread`, [INTEROP](INTEROP.md#messages-from-other-threads) the header
`krait_port.h`, which `krait build` finds by itself. A page has ports between its tasks, for values from JavaScript too, but no threads. What differs:

- `send_waiting` is new, for a thread that has to wait for room. C also has `krait_port_close` and `krait_port_is_closed`, so that it can say that nothing
  more comes, and a thread of it can see that nobody listens any more.
- A port does not only wake as `krait_task_call` does. The end that waits goes on a list of its loop, so many values ring the bell once.
- Where only one thread is left with a port, waiting is `E_RUNTIME_DEADLOCK` on the thread that made it. In a thread that was given it `receive` gives `Maybe::No`,
  so that a worker ends when the program drops its end.
- In the interpreter what a spawned closure sends always has room, and a closure there that waits for a value that comes later is `E_RUNTIME_UNSUPPORTED`.
- A `--lib` library has no ports, as it has no tasks.

Measured on an M-series Mac: 60 to 75 ns for a value sent and received on one thread (a `Channel` takes 10 to 12), 1,000,000 values of 8 threads in half a second, and in 5 with
TSan. The slowest message of a thread reached a window in 0.4 ms, and that window used 2 ms of CPU in a second while it waited. The check of step 6 cannot be measured (1.13 ns a call before and after).

Afterglow leaves out three polling loops (8, 40 and 80 ms).

### P6. Slider, progress, canvas and fonts

- **`slider(value, min, max, step, on_input, on_change)`**: `on_input` while it moves, `on_change` at the end. Keys, focus, `disabled`, and a real slider for VoiceOver,
  Orca and `<input type="range">`. Its parts can have a style: `slider-track`, `slider-fill`, `slider-thumb`.
- **`progress(value, max)`**, without `value` for "busy".
- **`tip = "text"`** on every element. **`tabs` and `tab`**: roles and arrow keys; the look is that of the program.
- **`canvas(width, height, draw = |c: &mut Canvas| { .. })`** with `rect`, `round`, `circle`, `line`, `path`, `text`, colors and gradients. It uses the calls of the window that are there
  (`krait_win_fill`, `krait_win_line`, `krait_win_gradient`). It keeps no nodes: 512 bars are not 512 elements. In a page it is a `<canvas>`. It needs a `label`, or it is hidden from screen readers.
- **`@font-face`** with `src: url("fonts/Inter.ttf")`, next to the CSS. The file goes into the program, as the icons do. `family` is a number from 0 to 2 today (`std/ui/style.kr:163`,
  `kw_font_of` in `runtime/window.m:1133`, `pg_new_face` in `runtime/window/pango.c:123`) and becomes an index into a table. macOS: `CTFontManagerRegisterGraphicsFont`. Linux: `FcConfigAppFontAddFile` on
  a file of `memfd_create`. Web: a file next to the page. TTF and OTF, also variable ones; WOFF2 is an error that says so. The report on a missing font: a warning when the
  first name of `font-family` is not in the CSS, since `Inter, sans-serif` silently gives the font of the system now.
- **`list`**: `row_height = |i: i64| -> i64` for rows of several heights, and `header`. Heights are summed in blocks, so a million rows stay fast.
- **CSS**, in this order: `position: sticky` in a `scroll`, `background-image: url()` for files of the program, `clip-path` with `inset()`, `circle()` and `polygon()`.

Done when: each has a case in `tests/ui/window`, a picture compared with Chrome (`tests/ui/picture_compare.py`), and the same events in `tests/web/ui.py`; a canvas with 512 bars at 120 Hz takes under
1 ms of CPU for each frame on the M5 Pro; the text of three shipped fonts has the widths that Chrome gives; `reader.txt` shows the slider with its value.

**Built.** `canvas` and `@font-face`. `std/ui/canvas.kr` keeps the calls as numbers, `runtime/window/canvas.c` draws them on macOS and Linux, and `runtime/web_canvas.js` in a page. `src/ui/fonts.rs` and `runtime/window/fonts.c` choose
the file of a font by the rules of CSS. `tests/ui/window/canvas.kr` and `tests/ui/window/fonts` are played in a window on both systems and in Chrome, and print the same.

- More than the plan: `save` and `restore` with `translate`, `rotate` and `scale`, `clip` and `clip_round`, `round_ends`, `align`, `font`, colors between those of a gradient, and `width()` and `height()`, for which `draw` runs again when the element gets another size.
- A color is a text as in CSS, which the compiler reads, or a `std::ui::Color`. The plan left that open. A color that depends on the window, such as `light-dark()`, is an error there.
- The window has no use for `krait_win_fill` and the like here: they put boxes on whole pixels, and a drawing has to be where it is said. So it has a kind of shape of its own (`SH_DRAWN`), in the same draw call. Paths are drawn by the system, as icons are.
- macOS: descriptors from data, not `CTFontManagerRegisterGraphicsFont`, so two packages can have fonts with the same name. The note about a font that no `@font-face` has is no error.
- Not there: a text along a path or with a gradient, and pictures in a `canvas`. A font with a table `trak`, which only those of Apple have, is as narrow as Core Text makes it on a Mac, and wider in Chrome.
- Measured: 512 bars that all change took 0.2 to 0.4 ms of the program and as much of the system for each frame, with `update` and `view` (M5 Pro, 120 Hz, the machine busy). A window differs from Chrome in 0.21% of the pixels of a `canvas` and 0.8% of those of texts,
  the page in 0.30%. The page of `examples/ui/tasks`, which has neither, grew by 0.4 kB with gzip, and `krait check` of it takes 1 to 3% longer, which is within what the measure varies.

**Built.** `slider`, `progress`, `tip`, `tabs` and `tab`, in `std/ui/{gauge,tabs,tip}.kr`, and in a page `runtime/web_controls.{js,css}`. `tests/ui/window/controls` prints the same on macOS, on Linux without a screen, under sway and openbox,
in Chrome, and in `std::ui::test` in both backends, and `controls.py` looks at the pictures of all of them. `reader.txt` has the slider with its value, on both systems. Tests have `w.slide` and `w.tip`.

- More than the plan: the numbers are an `i64` or an `f64`. A slider that is higher than wide goes up. `step = 0` allows any number. A `progress` has the parts `::slider-track` and `::slider-fill` too. In a `tabs` with
  `flex_direction = "column"` the arrows go up and down.
- A page has no visible `<input type="range">`: that lies over the three parts and cannot be seen, since no two browsers name its parts alike and none lets a program say how large the fill is. The user and a screen reader have the real one.
- **A finger on Linux** is the pointer now for an element that takes its `Down`, and moves a slider along its way. The window asks the program when a finger goes down, and waits with what it does until the answer is there. In a page the
  `touchstart` is stopped when the program took the `Down`; before, no element with `on_pointer` could be scrolled with a finger. A finger was only played, not tried on a real screen.
- A finger that scrolls across a slider moves nothing in a window. In a page the browser puts the slider where the finger came down first.
- Programs without one of them pay little, since `lower` in `src/ui.rs` leaves out of `std::ui` what is behind a switch that is off: `check` of `examples/ui/tasks` 1.85 to 1.89 s of CPU (middle of 5, on a busy machine), its page 77.6 to 78.6 kB with gzip.

**Built.** `list` and CSS: `row_height` and `header`, `position: sticky`, files in a background, and `clip-path`. Each plays the same events with the same result in a window on macOS and Linux and in Chrome
(`tests/ui/window/rows.kr`, `sticky.kr`, `surfaces/`).

- More than the plan: a header stays at the top until the next one pushes it out, also in a page. `background-size`, `-position` and `-repeat` came with the files, for gradients too, so a pattern of dots is one shape.
  `ellipse()` is there, shapes go over into each other in a transition, and the pointer does not find what is cut off.
- `row_height` and `header` are asked for every row after each message, not only when the number of rows changes: nothing else shows that a height did. That is 1.8 ms for both and a million rows, and nothing while the list
  scrolls. A list whose rows are all alike asks nothing.
- Not there: `background-origin`, `-clip` and `-attachment`, addresses in `url()`, `clip-path` with `path()`, `shape()` or another box than that with the border. Each is an error where a program uses it.
- As in Chrome: 4,199 of 4,200 trees with sticky boxes, 345,658 places in 9,000 shapes, and the pictures but for 1.1% of the pixels of backgrounds and 0.3% of those of shapes, all at edges.
- Programs without any of it: `krait check` of `examples/ui/tasks` takes 7% more instructions than before, 16.8 for 15.7 billion, and its page is 1.7 kB larger with gzip. That is what is left when `leave_out` has taken out the rest:
  where the rows of a `list` are, and more properties in the tables of styles.

### P7. The app and its system

| Module | Functions |
|---|---|
| `std::dirs` | `data(app)`, `cache(app)`, `config(app)`, `music()`, `downloads()`; made with the rights of the user only. macOS: `~/Library/..`; Linux: `XDG_*` |
| `std::fs` | `create_dirs`, `rename`, `copy`, `replace(path, bytes)`, which writes a new file and moves it into place, `modified` |
| `std::settings` | `open(app) -> Settings`, `get`, `set`, `save`. One JSON file, written with `replace`. In a page: `localStorage` |
| `std::fs::watch` | `watch(path) -> Watcher`, `w.next().await -> Change`. FSEvents, inotify; built on a `Port` |
| `std::ui` | `on_drop = \|paths: Vec<String>\| -> Msg` on every element, with a state `drop-target:` for its look |
| `std::ui::app` | `on_open(\|what: Vec<String>\| -> Msg)` for "Open with" and links, `on_reopen`, `notify(title, text)`, `badge(n)`, `tray(..)` with a menu as in `ui { }` |
| `std::ui::pictures` | `Picture::resized(w, h)`, `to_jpeg(quality)`, `to_png()`, `size()`; ImageIO and gdk-pixbuf, which are linked already |

- macOS: a new file `runtime/window/system.m`. `registerForDraggedTypes`, `application:openURLs:`, `applicationShouldHandleReopen`, `UNUserNotificationCenter`, `NSStatusItem`.
- Linux: `wl_data_device` and XDND for dropped files, `org.freedesktop.Notifications`, `StatusNotifierItem`. All with the D-Bus code that is there (`runtime/window/desktop.c`). There is no badge on most
  desktops: `badge` gives `false`.
- Notifications and "Open with" need a bundle on macOS, so their real test comes with P8.
- New effects in `audit.rs`: `watch` counts as `files`, the rest as `window`.

Done when: a test for each through `KRAIT_UI_PLAY` on both systems, and once by hand on the screen with a picture in the notes of the commit; a crash between write and rename leaves the old settings
(`fault_test.py`); 10,000 files made in a watched folder are all reported, or an overflow says that the folder has to be read again.

Afterglow leaves out `getenv` and `mkdir` (`src/desktop.kr`), its SHA-256 and `coverJPEG` in Objective-C, and can keep volume and queue.

**Built.** The first half: `std::dirs`, `std::settings`, the additions to `std::fs`, `on_drop` with `:drop-target`, and `Picture::resized`, `to_jpeg`, `to_png` and `size`. What differs from
the table, and why. The functions of `std::dirs` and `std::fs` give a `Result` with the reason of the system, but for `modified`, which gives -1 as `file_size` does. `std::settings` has a pair of functions for each kind of value (`get_int`, `set_int`),
because a trait cannot be for an `i64`. `std::fs` also has `read`, `replace_private` and `create_private_dirs`, which settings need. The plan puts new Objective-C into `runtime/window/system.m`, and the parts that are the same
on both systems are in `remake.c` and `drop.c`. In a page `on_drop` gives names, and `file_read` of them what was in the files; `std::dirs` is an error of the compiler there; the three functions for pictures work there too. The interpreter refuses those, as it
does all of a window. Measured on an M5 Pro that was busy with other work: a `save` takes 9 ms, nearly all of it until the disk has it (`F_FULLFSYNC`), and a cover of 300 x 300 from a JPEG of 3,000 x 3,000 takes 30 ms. Real drags with a pointer were
tried under openbox and sway with a program of GTK 3, also 20,000 files at once. On macOS the methods for drags were only called by the test, not by the Finder.

The second half: `std::fs::watch`, and `std::ui::app` with `on_open`, `on_reopen`, `notify`, `badge` and `tray`. What differs, and why. A `Change` is `Created`, `Modified`, `Removed`, `Reread` for a folder that has to be read again, or
`Ended` with the reason, since the folder itself can go. `watch` is in `std/fs.kr`, not in a module of its own, and gives a `Result`. The functions of `std::ui::app` take the `Inbox`, so that a test sees what they do. `tray` is an element
of `ui { }`, so that its menu says what the model does. `to_front` and `quit` are not in the table, but an icon beside the clock is of little use without them. `badge` is `false` on Linux. A second start of a program from a bundle that has
`on_open` or `on_reopen` hands its files to the first one on Linux too, as `org.freedesktop.Application`, and ends. In a page `notify` and `badge` work where the browser has them, and the rest is an error of the compiler. 10,000 files made in
a watched folder gave about 20,800 changes on both systems and none was missed; with the program stopped meanwhile, the system or the port said to read again. `tests/ui/window/told.py` is the desktop on Linux, under X11 and Wayland, and
on macOS it opens files with a bundle through the system. Not seen by anybody: a notification and its question on macOS, which would have asked the user of that Mac, the icon beside the clock as KDE or GNOME show it, and a press of the
icon on macOS. That the icon has its picture, its name and its menu there was looked up in the debugger.

### P8. `krait bundle`

```toml
[app]
id = "com.example.afterglow"
name = "Afterglow"
icon = "assets/icon.png"
category = "music"
opens = ["mp3", "flac"]
schemes = ["afterglow"]
resources = ["assets/covers"]
```

1. macOS: `Name.app` with `Info.plist`, an `.icns` made with `iconutil`, `Resources/`, and libraries that are not of the system. Signed `-` by default; `--sign ID` with the hardened
   runtime; `--notarize PROFILE` calls `notarytool` and staples. `--universal` builds twice and joins with `lipo`.
2. Linux: a folder with `bin/`, a `.desktop` file, icons and MIME types, packed as `.tar.gz` with an `install.sh`. AppImage and Flatpak are not planned here.
3. `std::ui::app::resource("covers/a.png")` finds a file in the bundle, and in the project with `krait run`.
4. `COMMANDS` in `flags.rs`, `USAGE`, `docs/CLI.md`, and the schema for `--json`.

Done when: CI builds the `notes` example, `codesign --verify --strict` and `plutil -lint` pass, the app starts from another folder with an empty environment, and on
Linux `desktop-file-validate` passes. Notarizing is tried once with the certificate of the owner.

**Built.** `src/bundle.rs`, `std::ui::app::id` and `resource`, and `[app]` with `id`, `name`, `icon`, `category`, `opens`, `schemes`, `resources` and
`[app.macos]` with `minimum`, `info` and `entitlements`. More than planned: libraries that the program is linked with are copied with those that they need, and all of
them are found inside; bundles are made for macOS 14 and later, whatever Mac makes them; on Linux `install.sh --remove` takes the program away again.
`tests/bundle_test.py` has 28 checks on each system: the bundle moves, the project goes away, and the program starts with an empty environment.
**Not tried:** a certificate with a name and notarizing, since this Mac has no Developer ID. Only the error of `codesign` for a wrong name is tested.

### P9. Audio and media keys

A package, `krait install audio`, not `std`: programs without sound should not carry it, and it can have its own releases. It needs `sources` of P2 and `Port` of P5.

1. macOS: `AVAudioEngine`. `Player`: `open`, `play`, `pause`, `seek`, `volume`, `rate`, `position`, a queue without gaps, and a `Port` with `Started`, `Ended`, `Failed`, `Device`.
2. `tags(path)`: title, artist, album, track, length, cover.
3. Spectrum: samples through a ring without locks, and an FFT in Krait in a package `dsp`, with contracts on its indices, tested against a direct sum.
4. `media`: Now Playing with cover and position, and the keys play, next and back. macOS: `MPNowPlayingInfoCenter`, `MPRemoteCommandCenter`. Linux: MPRIS over D-Bus.
5. Linux: GStreamer, opened when the program runs as Pango is.

Done when: a file made by the test plays into a file, not the speaker, and its frequency and length are right; `Ended` comes within 50 ms; two files follow each other without a gap of a sample;
100 `seek`s in a row leave no thread and no memory; the callback of the audio thread allocates nothing.

Afterglow leaves out most of `macos/playback.m` (630 lines).

**Built.** Steps 1, 2, 3 and 5: the package [`audio`](../registry/audio/0.1.0/README.md), for macOS and Linux, and `dsp`. Step 4 is the package [`media`](../registry/media/0.1.0/README.md): title, artist, album, length, cover, position and rate, and the commands play, pause, toggle, stop, next, previous and seek through a `Port`; Now Playing on macOS, and MPRIS through libdbus on Linux, tested with a private bus and `playerctl`. Nobody has pressed a real media key yet. What differs:

- The queue, the change of rate and speed, fading and the ring are one C file for both systems, not nodes of `AVAudioEngine`. So files with different rates follow each other without a gap
  too, and both systems give the same samples. The engine only plays what the ring has.
- The tags are read in Krait, not by the system: macOS missed the cover of a FLAC file, the album of a WAV, and read UTF-8 there as Latin-1.
- The silence that encoders put into MP3 is cut off, which macOS does only for files of LAME.
- `KRAIT_AUDIO=-` or a file makes every program silent, for tests. `to_memory` gives the samples to the program.

Measured: in WAV, FLAC, MP3, AAC and Opus the first sample of the second file is where it has to be, on both systems. Playing takes about 0.5% of a core. A recording of three seconds from a
null sink of PulseAudio has the same samples as the files. The device of a Mac was not opened in any test: `registry/audio/0.1.0/tests/device.kr` does that with silence.

### P10. Patterns and text

Every part changes the parser, `fmt`, the checker, both backends and `written`/`aliased_in` in `proof.rs`. So it is one step at a time, and the kernel is reviewed each time.

1. Guards: `x if x > 2 =>`. An arm with a guard does not count for "all cases". The guard may only read.
2. Ranges `1..=5`, and a name for the whole value.
3. Nested variants, tuples and structs: `B::Y(A::X(n))`, `P { a, .. }`; `let P { a, b } = p;`. "All cases" needs the usual algorithm for nested patterns, with an example of what is missing in the message.
4. `f"{name}: {n:>5} {x:.2}"`: becomes `str_push`es into one new `String`. `f` before a quote is free today. `format` gets the same widths.
5. `a + b` for `String` and `str`: a new `String`. In a loop, `s = s + x` becomes `str_push(s, x)`, or it is slow.
6. `?` stays without conversion; P3 makes `map_err(Error::Io)?` short.

Done when: `fuzz.py` makes programs with each of them, both backends agree, `order_fuzz.py` covers guards, `proof_fuzz.py` has a pattern that writes, and a pattern with 200 variants checks in under 50 ms.

**Built.** Steps 1 to 5; `?` stays as it was (step 6). Patterns are read in `check/patterns.rs`, `matches.rs` and `interp/patterns.rs`, texts in `text.rs` and `check/texts.rs`. What differs from the plan: (a) `f"..."` is not a row of `str_push`es but one call that puts all parts into a `String` of the right size, which took the same 0.03 s for 3 million texts as `str_push` by hand and `format` 0.09 s; `s = f"{s}{x}"` still appends. (b) `s = s + x` appends only where `x` does not use `s`; otherwise it makes a new text, since the part is read before `s` grows. (c) A `let` with a pattern becomes one `let` per name before the last check, so the kernel did not change for it; for `match` it did: `shape` and `fits` in `proof.rs` go into structs, tuples and payloads, and eight of nine rules that were broken on purpose were noticed. The ninth, what a guard writes, is covered twice, as a guard can only write through a borrow that is not followed anyway. (d) A tuple or variant needs `_` for each part: `..` is only for structs. (e) A width is a number in the source; one that is computed needs `pad_left`. Two mistakes of 0.4.0 went away on the way: an arm behind `_` ran in native code only, and `if let _ = x { } else { }` lost its `else`. Measured: a `match` over 200 variants checks in 9 ms with one arm each, 12 ms with guards and 23 ms with 800 arms that look inside, with 7 ms for an empty program.

### P11. Faster tests

1. `tests/run.sh NAME..` runs only cases whose name matches. `tests/run.sh -j N` runs groups at once, each with its own `KRAIT_CACHE`.
2. CI: four parts for each system. The run for 0.4.0 took 67 minutes on macOS and 103 on Linux, in one part each.
3. `AGENTS.md` says "about 10 min" for `tests/run.sh`. Correct it with a measured time.
4. SPEC, section 23, and ROADMAP say that a task cannot be cancelled and that there is no "first of several". `Scope::race` and `CancelToken` exist (`std/task.kr`). Correct both.

Done when: the parts together run exactly the cases of the whole (the names are compared), and the slowest part takes under 30 minutes.

**Built.** `tests/run.sh NAME..`, `-j N`, `--part I/N`, `--list` and `--times FILE`. Each of the 2,413 cases (macOS) has a name, and the same ones run as before. Two things differ from the plan. Single cases are shared out, not groups: each process takes the next one that is free, the long ones first. And what cannot run beside others runs one at a time: files with fixed names, and after all else clocks, servers and windows. `audit_check.py` uses all cores now. CI has four parts for each system, and the first compares the names in the parts with the whole. Measured: `-j 12` took 25.5 minutes on a Mac with 18 cores under a load of about 90 from other work, 16 of them for `audit_check.py` before it used all cores; the first of four parts with `-j 4` took 9.5 minutes in a Linux VM with 10 cores. The time of a part on the machines of GitHub is not measured: this was not pushed. SPEC and ROADMAP say what `Scope::race` and `CancelToken` do.

## Not planned, and why

| Point of the report | Reason |
|---|---|
| Destructors for types of the program | `extern type` and `finally` cover handles. Destructors would let every drop run code of the program, also while an error goes up. P3 turns the silent `fn drop` into an error |
| `pub`, macros, lifetimes, shadowing, slices, global variables | left out by design ([AGENT](AGENT.md)) |
| Closures that are `async`, references in an `async fn` | a closure can wait as it is; a reference could outlive its caller |
| An answer of HTTP other than 2xx as an `Err` | a 404 is an answer. A helper `answer.ok()?` can come with the next work on `std::link` |
| `workers(n)` with threads | processes keep a crash of one from the others, and tasks stay on one thread |
| Skipping components whose arguments are the same | measured: 0.10 ms for 33,000 elements ([UI_DESIGN](UI_DESIGN.md)). Each skip could show an old value |
| `float`, `@container`, `:nth-child`, selectors for descendants | layout is flex and grid; the program knows the number of a row |
| Pictures from URLs | `std::link` and `Picture` do it in three lines, and an app decides about cache and errors |
| Nodes below 500 bytes, several models, `Ui<M>` as a value | no program has needed it yet |
| C varargs | needs the types of each call; a shim of C, now with `[link] sources`, is small |
| Lint, `cargo fmt` | the format of `src/` is by hand, and `formal/check.py` has hashes of it |
| The trust notes of section 7 | they describe the design correctly, and TRUST says them. A proof of the kernel is a project of its own |

## Decisions for the owner

The owner has accepted all four defaults.

1. **Windows, the system.** Native programs there need C code without POSIX, then a window with Direct3D 12 and DirectWrite, then UI Automation. That is as much as the whole of the work on Linux.
   Default: not now, and its own plan.
2. **Audio on Linux** in the first release of the package. Default: macOS first, the same functions on Linux after that.
3. **The network in the interpreter.** Without it, a program like Afterglow cannot be compared between the backends. `std::net` could be done with the sockets of Rust; TLS could not, as the compiler
   has no dependencies. Default: after 0.7.0, plain sockets only.
4. **`+` for texts.** It is easy to read and easy to make slow. Default: yes, with the rewrite in P10.

## Claim by claim

"Yes": confirmed. "Partly": the note says what differs. How: P a program, C the code, D the docs, M measured.

| Report | Claim | Result | How | Goes to |
|---|---|---|---|---|
| 1 | Audio, decoding, FFT | yes | C | P9 |
| 1 | Media keys, Now Playing | yes | C | P9 |
| 1 | Files dropped on a window | yes, also on Linux | C, D | P7 |
| 1 | "Open with", URL schemes, reopen | yes | C | P7, P8 |
| 1 | Notifications, badge, menu-bar item | yes | C | P7 |
| 1 | Settings, app folders | yes | C | P7 |
| 1 | Watching folders | yes. `inotify` and `kqueue` are used for nothing like it | C | P7 |
| 1 | Hashing | yes. The builtin `hash` is not a cryptographic one | C | P3 |
| 1 | Resizing and encoding pictures | yes | C | P7 |
| 1 | Close of the main window | yes in 0.4.0; the other agent has it | C | theirs |
| 1 | Bundling and signing | yes | C, D | P8 |
| 1 | Windows of Windows | yes | D | decision 1 |
| 2 | Slider, progress, tooltip, canvas, table, tree, spinner | yes | C | P6; table and tree as a `list` with `header` |
| 2 | Tabs | partly: they can be put together, but without roles | C | P6 |
| 2 | `list`: one `for`, one height | yes | D | P6 |
| 2 | No pointer, hover, scroll, focus events | yes | C | P4 |
| 2 | `select` has no change event | wrong in effect | D | none |
| 2 | No timer or frame for the model | partly: `sleep_ms` and `send_later` work at any rate, but not with the screen | C | P4 |
| 2 | Scroll and focus are not known, no scroll to a row | yes | C | P4 |
| 2 | Clipboard | yes | C | P4 |
| 2 | Dark and less motion only in CSS | yes | C | P4 |
| 2 | `@font-face` | yes: `E_UI_STYLE`. None of the three fonts is on this Mac | P | P6 |
| 2 | Pictures: path or bytes | yes | D | not planned |
| 2 | CSS that is missing | yes, all of it | P | P6 in part |
| 2 | Components are not skipped, 1 KB for each element | yes, on purpose | D | not planned |
| 2 | One model, fewer things in a page | yes | D | not planned |
| 3 | One thread for window, tasks, server | yes, by design | D | P5, item 7 |
| 3 | `join` stops the tasks | yes, as SPEC says; `t.await` does not | P, D | done in 0.4.0 |
| 3 | `t.await` copies what is lent | partly, see above | M | P5, item 7 |
| 3 | C cannot call from another thread | yes, and it is worse: signal 11, or a closure without protection | P | P5 |
| 3 | No cancelling but `CancelToken` and `Scope` | yes; SPEC says there is none at all | C, D | P11, docs |
| 3 | Tasks and channels stay on a thread | yes: `E_THREAD` | P | P5 |
| 3 | HTTP answers, `workers` | yes, by design | C | not planned |
| 3 | The interpreter has no network and no C | yes: `E_RUNTIME_UNSUPPORTED` | P | decision 3 |
| 4 | `+`, interpolation, widths | yes | P | P10 |
| 4 | `sort`, `contains`, `index_of` for two types; no `insert`, `retain`, `dedup`, `sort_by` | yes, and more | P | P3 |
| 4 | Patterns | yes. `if let`, `let (a, b)` and a `match` in a `match` work | P | P10 |
| 4 | Async closures, references in `async fn` | yes, by design | P | not planned |
| 4 | Closures capture by value | yes, by design; the error says what to write | P | not planned |
| 4 | No destructors | partly: `extern type` has one | P, D | P3 |
| 4 | `?` does not convert | yes | P | P3 |
| 4 | `v[i]` copies, no `let r = &v[i]` | yes | P | not planned |
| 4 | `dyn`, generic traits, associated types | yes | P, D | not planned |
| 5 | Flags and frameworks not in `krait.toml` | yes: only `libs` | C | P2 |
| 5 | The link line is not checked | yes. Clang links `AudioToolbox` by itself | C | P2 |
| 5 | Varargs, structs by value, `CStr` | yes; `char*` no | P, D | not planned |
| 6 | `krait run` compiles each time with libraries | yes: `src/cache.rs:88` | C | P2 |
| 6 | `check` takes 6.9 s | yes: 8.3 to 11.7 s here, on a busy machine | M | P1 |
| 6 | The suites are slow | yes: 67 and 103 minutes in CI | M | P11 |
| 6 | No lint | yes | D | not planned |
| 6 | Menus are not tested | partly, see above | C | P7 by hand |
| 6 | 0.4.0 has no tag | out of date | M | done |
| 6 | Three bugs of the compiler in one app | yes; all three are fixed in 0.4.0 | D | done |
| 7 | Trust notes | yes, as in TRUST. References can be returned in the cases of SPEC, section 5 | D | not planned |
