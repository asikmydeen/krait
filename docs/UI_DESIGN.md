# Design: user interfaces in Saanru, steps 1 and 2

Status: a design from December 2026. All parts of the [order of work](#order-of-work) but 2.2 are in the compiler, and a first
[window on macOS](#the-window-on-macos):
[SPEC](SPEC.md#elements-of-a-window) and [STDLIB](STDLIB.md#stdui) say what works. The programs in
[benchmarks/ui](../benchmarks/ui) are what the design was measured with.

A program describes its window with `ui { }`, in the same file and language as the rest. The compiler
turns that into ordinary Saanru code. There is no web view, no JavaScript and no engine for CSS in the
finished program.

| Step | What | Here |
|---|---|---|
| 1 | The language, styles and layout, without a window | yes |
| 2 | Updates that touch only what changed, and the benchmarks for them | yes |
| 3 | macOS: Metal, text, keyboard and input methods, accessibility | [what works](#the-window-on-macos), and what is missing |
| 4 | Animation, glass and 3D, icons and images, dropdowns, Tailwind but for the classes [below](#tailwind) | [yes](#the-window-on-macos) |
| 5 | Linux: Vulkan, Wayland and X11, AT-SPI | [what works](#the-window-on-linux), and what is missing |
| 6 | Menus, dialogs and several windows | yes; `saanru bundle`, no |

After step 2 a program can be tested completely: a test opens it without a screen, clicks, types, and
looks at the elements and their places. Step 3 puts it on the screen.

## What was measured first

The plan was that the compiler finds out which state each part of a window reads, and which state a
message changes, so that only those parts run again. Three ways were written by hand, for a table where
a click changes 4 properties of one row. A row has 11 elements.

| Microseconds to bring the elements up to date | 1,100 elements | 11,000 | 33,000 |
|---|---|---|---|
| exact: only the 4 properties run | 0.006 | 0.010 | 0.010 |
| compare: every property runs, and is compared with what is there | 2.8 | 29 | 85 |
| rebuild: a new tree of values, compared with the old one | 17 | 185 | 555 |

Medians of three runs on an Apple M5 Pro with macOS 27.3:
`saanru build benchmarks/ui/strategies.snru -o /tmp/s && /tmp/s`. Layout and drawing are not in there, all
data was in the caches, and the properties are cheap to compute.

- **Comparing is fast enough.** It takes 1 % of a frame at 120 Hz for 33,000 elements. Being exact
  would save 85 µs and needs an analysis in which a mistake shows an old value on the screen.
- **What counts is to know what changed.** Comparing finds the same 4 properties. Layout, text and
  drawing then only have those to do, and they are what is expensive: `CTLine` needed about 5 µs for each short line.
- **Derived values are the exception.** Sorting 3,000 titles takes 165 µs, more than comparing
  everything. Those are worth an analysis.

So the design compares by default, and leaves out only derived values that cannot have changed.
This replaces the plan to skip single properties.

## A program

```saanru
mod std;
use std::ui::Ui;
use std::vec::Vec;

struct Task { id: i64, title: String, done: bool }
struct Model { tasks: Vec<Task>, draft: String, next: i64 }

enum Msg { Draft(String), Add, Toggle(i64) }

fn update(m: &mut Model, msg: Msg) {
    match msg {
        Msg::Draft(text) => { m.draft = text; }
        Msg::Add => {
            m.tasks.push(Task { id: m.next, title: m.draft.clone(), done: false });
            m.next += 1;
            m.draft = str_from("");
        }
        Msg::Toggle(id) => {
            for i in 0..m.tasks.len() {
                if m.tasks[i].id == id { m.tasks[i].done = !m.tasks[i].done; }
            }
        }
    }
}

fn view(m: &Model) -> Ui<Msg> {
    ui {
        column(class = "gap-3 p-4") {
            row(gap = 8) {
                input(label = "New task", value = m.draft, on_input = Msg::Draft)
                button(on_click = Msg::Add, disabled = m.draft == "") { text("Add") }
            }
            if m.tasks.is_empty() {
                text("Nothing to do", class = "text-slate-400")
            }
            for t in m.tasks key t.id {
                row(gap = 8) {
                    checkbox(label = t.title, checked = t.done, on_change = Msg::Toggle(t.id))
                    text(t.title, class = if t.done { "line-through opacity-50" } else { "" })
                }
            }
        }
    }
}

fn main() {
    let m = Model { tasks: Vec::new(), draft: str_from(""), next: 1 };
    std::ui::run("Tasks", m, update, view);
}
```

- **The model** is any value. It is the only state of the program.
- **`view`** gives what the window shows for a model. It changes nothing.
- **A message** says what happened. `update` is the only place that changes the model.
- What the user does with the window itself belongs to the window, unless an element asks for it with `on_hover` and the like: hover, focus, the caret, selected text and how
  far something is scrolled. It is no message, and `view` does not run for it.

## Syntax

```
ui       := "ui" "{" node* "}"
node     := element | "if" .. | "match" .. | "for" .. | "let" .. ";" | expression
element  := name args? block?
args     := "(" value ("," value)* ("," property "=" value)* ")"
for      := "for" name "in" (place | range) ("key" expression)? block
```

- `ui` and `key` are special only in these places. `ui {` is a syntax error today, except in the
  header of an `if`, `while`, `for` or `match`, where `ui` stays a variable.
- Properties are `name = value`, which is how Saanru already writes named arguments. Those without a name
  come first.
- Blocks of `if`, `match`, `for` and elements hold nodes. Elements have no `;` between them.
- `ui { }` is the value of a function or closure that returns a `Ui<M>`, or of a `return` in one. Saanru code can
  stand before it.
- An expression as a node has the type `Ui<M>`: a parameter, or a call of a component.
- `for` needs a `Vec`, an array or a range. In its block, `t` is another way to write `m.tasks[i]`: it is
  not moved, and a function gets it as `&t`. A `Vec` that a function returns is kept in a hidden variable first.
- `key` says which row is which when their order changes. Without it a row is its place. A key is what
  `hash` takes, and rows are told apart by that number. If two texts ever had the same one, a row would
  get the caret or the scroll position of the other, never its content.

### Components

A component is a function that returns a `Ui<M>`. Its last parameter of that type takes the block.

```saanru
fn card<M>(title: str, footer: Maybe<String>, inside: Ui<M>) -> Ui<M> {
    ui {
        column(class = "rounded-xl p-4 gap-2") {
            text(title, class = "font-semibold")
            inside
            if let Maybe::Yes(f) = footer { text(f) }
        }
    }
}
```

`card("Today") { text("Tea") }` is a call of it. In `ui { }`, and only there:

- a parameter of type `Maybe<T>` can be left out, which is `Maybe::No`. What is given is a `Maybe<T>`, as everywhere:
  `ui.rs` does not know types, so it cannot tell a `T` from one;
- parameters can be given by name, `card(title = "Today")`. They are evaluated in the order of the parameters.

`Ui<M>` is not a value to keep. It can be a result and a parameter, but not a field, an element of a
`Vec` or a variable: `E_UI`. Functions that take one cannot be `async`, exported or `extern`.

### Elements of steps 1 and 2

| Element | Without a name | Properties of its own |
|---|---|---|
| `column`, `row` | | `wrap` |
| `grid` | | `columns`, `rows` |
| `stack` | | children lie on top of each other |
| `text` | the text | `max_lines` |
| `button` | | `disabled`, `on_click` |
| `input` | | `label`, `value`, `placeholder`, `disabled`, `on_input`, `on_submit` |
| `textarea` | | the same, and `rows` |
| `checkbox` | | `label`, `checked`, `disabled`, `on_change` |
| `icon` | its name | |
| `image` | a path or a picture | `label` |
| `select` | | `label`, `disabled`; its block has `item`s |
| `menu` | the title | |
| `item` | the text | `icon`, `checked`, `disabled`, `shortcut`, `on_click` |
| `separator` | | |
| `canvas` | | `draw` |
| `slider` | | `label`, `value`, `min`, `max`, `step`, `disabled`, `on_input`, `on_change` |
| `progress` | | `label`, `value`, `max` |
| `tabs`, `tab` | | of a `tab` `selected`, `disabled`, `on_click` |
| `tray` | the name | `icon`, `on_click` |
| `scroll` | | `horizontal` |
| `list` | | `row_height`, `header`, `row_index`; its block is one `for`, of which only the visible rows exist, and before that what is above all rows |

A name that the program does not have is looked for in `std::ui`. All elements take `class`, `style`,
`label`, `hidden`, `tip`, `on_key`, `on_drop`, the events that every element can hear of, and [properties of style](#styles).

`input`, `checkbox`, `select`, `slider` and `progress` need a `label`, and a `button` or `tab` needs a text in it or a `label`. A program without
them does not compile (`E_UI`). Screen readers say this name, and tests find elements by it.

### Events

| Written | Message |
|---|---|
| `on_click = Msg::Add` | this value, computed when the event happens |
| `on_input = Msg::Draft` | a variant with one payload gets the text |
| `on_input = \|s: String\| -> Msg { Msg::Rename(t.id, s) }` | what the closure gives |
| `on_key = \|k: Key\| -> Maybe<Msg> { .. }` | with `Maybe::No` the key goes on to the element around it |
| `on_pointer = \|p: Pointer\| -> Maybe<Msg> { .. }` | the same for a button that goes down. Who takes it has the pointer until that is up |
| `on_hover`, `on_focus`, `on_scroll`, `on_frame` | a variant with one payload, or a function, gets the value |
| `on_drop = \|paths: Vec<String>\| -> Msg { .. }` | files that the user drops on it, or `Msg::Added` for a variant with the paths |

An event goes to the innermost element that takes it, and to no other. An event of an element that is
gone in the meantime is dropped.

**What every element can hear of** is in `std/ui/pointer.snru`: the window, a page and a test only say what happened, and this file who hears of it, so all three tell a program the same
(`tests/ui/window/pointer.snru`). An element says once, when it is made, which of these it wants. As long as none wants any, nothing is looked at, and a pointer that moves runs no `view`. Afterwards what each was told is compared with what is
now, so nobody misses that something came or went, whatever the reason was. Frames are asked of the system only while an element with `on_frame` can be seen, so a window without one draws nothing by itself.

`input` shows `value`. When `update` stores something else than what was typed, the input shows that. The same goes for a `slider`, but only once `on_input` has told the program: with `on_change` alone the thumb goes with
the user until that is told.

### What `view` may do

`view` and all it calls must have no effects: no files, printing, clock, random numbers, waiting or
foreign code. Otherwise it is an error, `E_UI`, that names the call. `src/effects.rs` checks it. The analysis for
`--memoize` (`compute_impure`) goes by the names of methods, which is too coarse for an error, so the checker now
records which function each method call runs. What a function in a field of the model does is not known, and not checked.

How often `view` runs is not specified. A run-time error in it stops the program like any other.

## What it becomes

`src/ui.rs` rewrites `ui { }` in the stage of `sugar.rs`, before types are known. The checker, the
prover, the interpreter and the C backend see ordinary functions. So both backends run the same code, and nothing
rebuilds the tree after the last check.

**A function that gives a `Ui<M>` takes a `&mut Frame<M>` and a slot instead.** This holds for types too:
`fn(&Model) -> Ui<Msg>` becomes `fn(&mut Frame<Msg>, i64, &Model)`, so functions stay values. A parameter
of type `Ui<M>` becomes a `fn(&mut Frame<M>, i64)`, which is only lent for the call and may use what is around it.

```saanru
fn row(t: &Task) -> Ui<Msg> {
    ui { row { checkbox(label = t.title, checked = t.done, on_change = Msg::Toggle(t.id)) text(t.title) } }
}
```

becomes, with names that are easier to read:

```saanru
fn row(f: &mut Frame<Msg>, slot: i64, t: &Task) {
    let b = f.enter(slot, SITE_12, 3, 0);             // 3 nodes, no places that change
    let n = f.base[b];
    if f.fresh {                                      // once: what never changes
        f.node(n, -1, ROW); f.node(n + 1, n, CHECKBOX); f.node(n + 2, n, TEXT);
    }
    f.set_label(n + 1, t.title);                      // each time: compares, and notes a change
    f.set_checked(n + 1, t.done);
    if f.asks(n + 1) { f.answer = Maybe::Yes(Msg::Toggle(t.id)); }
    f.set_text(n + 2, t.title);
}
```

- **One function makes and updates.** There is no second version of a view that could differ.
- **Constant properties are set once.** Only what mentions a variable is compared.
- **Messages are not stored.** When a button is clicked, `view` runs once more and is asked for the
  message of that node. So a message can hold a text without a copy for each row in advance.
- [benchmarks/ui/frame.snru](../benchmarks/ui/frame.snru) is a program in this form: components with children,
  `if`, rows with keys and events. The checker accepts it, and both backends print the same. One run over 33,000
  nodes takes 72 µs, and a click with its message, its `update` and the next run 146 µs.

### Nodes and blocks

- A **node** is a number. Its properties are in columns: one `Vec` for each kind.
- A **block** is what one place in the program made: nodes that follow each other in number, and slots.
  `ui { }`, a branch of an `if` or `match`, and each row are blocks.
- A **slot** is a place in a block where something can change: a branch, a list or a component. It holds
  a block, a list or nothing. A node without a size of its own stands there, and what is in the slot are its children.
- When a slot holds a block from another place in the program, that one goes with its nodes, and a new one is made.
  Blocks that are gone are kept for the next one from the same place.
- What belongs to the window, such as the caret, is kept with the node. It goes when the block goes. `hidden = true`
  hides an element and keeps it.

### Rows

A list knows the key and the block of each row. When `view` runs:

1. Rows with the same key at the same place stay, from the front on.
2. For what is left, a `Map` from the old keys finds the blocks. New keys get new blocks.
3. Blocks that nobody took are gone.

The program that was measured also kept equal rows at the end. `Frame` does not, since it gets the keys one by one.
Part 2.1 decides whether that is worth a second pass.

Adding and removing one row of 3,000 took 25 µs together, turning the order around 85 µs. When two rows have the
same key, the first gets the old block and the other a new one. `std::ui::test` reports it.

## Update rules

1. Events, messages and runs of `view` are on one thread, one after the other.
2. Before `view` is asked for a message, it has run for the present model.
3. `update` runs to its end. What it does is visible to the next message.
4. Many messages can be handled before the window is drawn. `view` runs once for all of them, unless an event
   comes in between.
5. Then, only as far as something was noted: styles, text, layout, places, drawing.
6. When nothing was noted, nothing is drawn. Without events the program does not run at all.

| What was noted | Style | Text | Layout | Drawing |
|---|---|---|---|---|
| color, shadow, opacity | that node | | | that node |
| hover, focus, pressed | that node | when the style changes it | when the style changes it | that node |
| text | | that text | its ancestors, as far as their size depends on it | that node, and what moved |
| size, padding, gap | that node | when the width changes | the same | what moved |
| rows, branches | new nodes | new texts | the list and its ancestors | what is new or moved |
| scrolled | | | | what moved; `view` runs only if a `list` needs other rows |
| size of the window | rows for that width | lines, not glyphs | what gets another size | what moved |

### Derived values

What is expensive to compute from the model has a function of its own:

```saanru
struct Derived { shown: Vec<i64>, open: i64 }

fn derive(m: &Model) -> Derived {
    Derived { shown: matching(&m.tasks, m.search), open: count_open(&m.tasks) }
}

fn view(m: &Model, d: &Derived) -> Ui<Msg> { .. }

std::ui::run_derived("Tasks", m, derive, update, view);
```

`derive` ends with a value of the struct. Each field is computed again only when a message may have changed what it
reads. This is the one place where the compiler skips something, so its rules are strict.

**Reads.** For each field of `Derived`: the fields of the model that its expression reads, the variables it
uses, and the functions it calls. Only the first field after the model counts: `m.tasks[i].title` reads `tasks`.

**Writes.** For each variant of the message: the fields of the model that its arm in `update` may change, with
all functions that get a `&mut` of the model or a part of it.

**In doubt a field counts as written:**

- When `update` is not one `match` on the message, its writes count for all messages.
- Copies of a `Vec` or a `Buffer` share their elements: after `m.a = v.clone()`, a write to `m.b[0]` can
  change `m.a[0]`. So a write to an element counts for all fields that can lead to a `Buffer` with
  elements of that type. The same holds for a write through a local variable. `share.rs` knows which types can.
- When a `Buffer` or a closure leaves `update`, into a task, a thread or foreign code, fields that lead to such a `Buffer`
  are computed each time from then on.
- An `extern` function that gets a part of the model writes all of it. `update` or `derive` given as a closure
  means that every field is computed each time.
- `derive` obeys the rules for `view`: no effects.

`saanru ui f.snru` prints what it found, as `saanru contracts` does for contracts:

```
Msg::Draft    changes draft
Msg::Add      changes tasks, draft, next
Msg::Toggle   changes tasks
derived `shown`  reads tasks, search     skipped for Draft
derived `open`   reads tasks             skipped for Draft
```

### Checking the updates

With `SAANRU_UI_CHECK=1`, and always in tests, each update is checked: a second window is made from
nothing for the same model, and all nodes, properties and places have to be equal. Derived values are computed
again as well. A difference stops the program with an error that starts with `wrong ui:`. It is a bug in Saanru,
like `wrong proof:`.

## Layout

Layout is written in Saanru, in `std/ui/layout.snru`. So the interpreter and native code agree without a
second implementation, and the compiler checks its indexes.

**Numbers are `i64` in 1/64 of a pixel.** WebKit and Chrome use 1/64 as well. Whole numbers give the
same places on every machine. A window 1,000,000 pixels high is far from an overflow, and lists do not end at
33 million pixels as in WebKit.

Measured with [benchmarks/ui/layout.snru](../benchmarks/ui/layout.snru), a table whose rows have 11 boxes each, in
microseconds, on an Apple M5 Pro:

| Boxes | all of it, new | another width | one text is wider |
|---|---|---|---|
| 1,101 | 132 | 75 | 5 |
| 11,001 | 1,297 | 736 | 47 |
| 33,001 | 3,969 | 2,219 | 140 |

A first program with rows, columns, gaps and `grow` only took an eighth of that. Shrinking, wrapping, limits, percentages and
alignment are the rest. All three are within the [limits](#benchmarks), which are for drawing as well. Part 2.3 looks at it again.

**It is compared with a browser.** `tests/ui/css_compare.py` makes random trees with random properties, and Chrome and
`std/ui/layout.snru` lay them out with the same font. Every edge has to be within 4/64 of a pixel, and one more for each box before it in
the same row. Of 30,000 trees 29,979 are the same (Chrome 159, seeds 1, 100000 and 200000).

What still differs, or is not compared:

- **Pictures**: of 2,000 trees with some in them (`css_compare.py --pictures`), 1,966 are the same. The others need a second pass, such as a column that is as wide as a picture whose height comes
  from the row it is in. One that nobody aligns is not stretched in a `row` or `column`: in CSS that is so in a grid and in a block, but not in a flex container. Percentages of a height are not compared.
- **`aspect-ratio`** is compared for empty boxes with one size only, as for pictures. Around text, Chrome gives different heights for a
  text and for a box with that text.
- **Columns side by side** (`column` with `wrap`) need a width. Finding it would need their height first.
- Percentages in `margin` count where the width around does not depend on what is in it.
- `baseline` works in a `row`, and is `start` in a `column` and a `grid`.
- `minmax(min-content, 1fr)`, shares below `1fr`, and percentages in the row gap of a grid.
- A line of text may be 1/64 longer than there is room, as in Chrome, because shares are rounded down.

### Rules

The rules are those of CSS for what is supported, so that a Tailwind class does what its documentation says:

- **`row` and `column`**: CSS Flexible Box Layout Level 1, section 9, with `flex-direction` (without `-reverse`),
  `wrap`, `grow`, `shrink`, `basis`, `min` and `max` sizes, `gap`, `align-items`, `align-self`, `justify-content`,
  and margins of which each can be `auto`.
- **`grid`**: tracks in pixels, percent, `fr`, `auto` and `minmax(0, 1fr)`; `repeat`; children fill it row by row, and
  can span several tracks.
- **`stack`**: every child has the room of the stack. `position: absolute` with `inset` works in every element.
- **`scroll`**: its content has no limit in the direction of scrolling, so it does not shrink either.
- **`list`**: rows of one height, or of what a function says, of which only those exist that the window and what scrolls around it show. They come and go eight at a
  time, so `view` runs once for eight rows of scrolling. Which are there depends only on what is seen, not on what was seen before.
  With a height callback `std/ui/rows.snru` keeps where each 256th row begins, so a row or its place is found in a few steps. The functions are asked for all
  rows after each message, since only that shows what changed, but not after scrolling.
  With `row_index` the model records individual edits. One signed height marks each row, and the Fenwick tree stores cumulative height and header counts for blocks of 32. Pixel and header lookup each take a logarithmic search and a scan of at most one block.
  A header whose part is seen is there as one more row, and `std/ui/stuck.snru` moves it to where it stays.
- `width` includes padding and border (`border-box`). An element is a `column` unless it says something else.
- Margins never collapse, and there is no block or inline layout, `float` or table.
- **Rounding**: percent and shares are rounded down to 1/64. What is left over goes to the first tracks or children, one unit each.
  Drawing rounds edges to whole pixels of the screen, so that neighbors touch.

A node keeps the size it had for given limits. A change marks the node and its ancestors, up to one whose size does
not depend on its content. Places are relative to the parent, so a subtree that moves is not visited.

### Text

Layout asks for a text with a style and a width, and gets its size and the position of its first baseline. Steps 1 and 2
answer with a **test font**: each character is half as wide as the size of the font, those of East Asian scripts
as wide as it, and combining marks have no width. Lines break at spaces, and in words that are too long. It gives the same places on
every system.

In a window the text of the system is behind the same question (`runtime/ui.c`). Its answers are kept by text, style and width, because
that is where the time goes. Tests keep the test font.

**Fonts of the program.** The family of a look is a number: 0 to 2 are the three of the system, and from 3 on it is a stack, which is some families of `@font-face` and one of the system behind them. `src/ui/fonts.rs` puts the
files of those that the program uses into it, and a table of what is in which file. `runtime/window/fonts.c` chooses the file by the rules of CSS Fonts 4 (section 5.2), and says where a font that can vary is on its axes `wght`, `opsz` and `ital`, and
whether something has to be made up. So all systems choose the same. Core Text gets the bytes as a descriptor (`CTFontManagerCreateFontDescriptorFromData`). Fontconfig wants a path, and gets that of a file in memory (`memfd_create`), under a name
of ours, so no font of the system with the same name comes in between. A page gets the files next to it and an `@font-face` for each. How wide texts in three such fonts are, at five weights, is the same on macOS, on Linux and in Chrome to 0.1 of a pixel
(`tests/ui/window/fonts`, whose fonts a script makes).

A `font-family` whose first name is in no `@font-face` is a note of the compiler and no error, since the CSS of others often names fonts that only some systems have.

## Styles

There are two ways, and both are gone when the program runs.

**Properties**, with the names of CSS and `_` for `-`: `row(gap = 8, background = rgb(0x1e293b))`. Numbers are pixels.
`percent(50)` and `rem(1.5)` are lengths too. Values can be computed.

**Classes**, `class = "flex gap-3"`, from CSS files that `saanru.toml` names:

```toml
[ui]
styles = ["src/app.css"]
```

A package has its own files, and its modules use only these.

The value of `class` is a text in the program, or an `if` or `match` that gives such texts, because the compiler has to
see it. A class that no file has is an error with the closest name.

`style("p-4 rounded")` gives a value of the type `Style`, which a component can take as a parameter. An element takes
`class` and `style` together. What `style` sets wins, then come single properties.

### A style is a row in a table

The compiler reads the CSS, takes for each `class` the rules that fit, resolves `var()` and `calc()`, and writes the result as constants.
States such as `:hover` are bits. For each combination that can make a difference there is a row:

```
row = table[class][hover | focus | pressed | disabled | checked | dark | less motion | widths]
```

A row is three: what layout needs, what texts inherit, and what is only drawn. So a new color lays out nothing.

- When the pointer enters a button, the program looks up another row. No CSS is matched, no `view` runs.
- Rows that are equal are stored once. An element may have at most 1,024 combinations; more is an error
  that names the states.
- The order of rules is that of the CSS: layers, then `!important`, then specificity, then the order in the file. The order of
  classes in the text means nothing, as in a browser.
- `color`, the font, `line-height`, `letter-spacing` and `text-align` are inherited. This happens when the program runs, once for each
  pair of a parent's text style and an element's.

### Which CSS

| | Supported | Error |
|---|---|---|
| Selectors | `.name`, with the states `:hover`, `:focus`, `:focus-visible`, `:focus-within`, `:active`, `:disabled`, `:enabled`, `:checked`, `:placeholder-shown`, and `:drop-target`, which is no CSS of browsers; `:not` with one of these, `:is` and `:where` around them | descendants, siblings, `:nth-child`, `:has`, attributes, `::before` |
| Parts | `::slider-track`, `::slider-fill` and `::slider-thumb` of a `slider`, of which a `progress` has the first two: size, `background`, `border`, `box-shadow`, `outline`, `opacity`, `display`, `color` | the states of a part itself, all other properties |
| Conditions | `@media` with `width`, `height` and `orientation` of the window, `prefers-color-scheme`, `prefers-reduced-motion`, `hover`, `pointer`; `@container` with `width`, also by name; `@supports` is decided by the compiler | `height` of a container, `style()`, others |
| Structure | nesting, `@layer`, `@property`, custom properties on `:root` and in a class, `@font-face` with `src: url()`, `font-weight` and `font-style` | `@import` of an address, `unicode-range` and the rest of `@font-face`, WOFF |
| Values | `px`, `rem`, `em`, `%`, `vw`, `vh`, `fr`; `calc`, `min`, `max`, `clamp` of all of these, but `%` only in a `calc`; `env(safe-area-inset-top)`, `-right`, `-bottom`, `-left` and `env(keyboard-inset-height)`; `#hex`, `rgb`, `hsl`, `oklch`, `color-mix` in `oklab` or `srgb`, `currentcolor`, `transparent` | `attr`, `ch`, `ex`, `cqw`, `em` without a `font-size` in the same classes |
| Size and place | `display` (`flex`, `grid`, `none`, and `block` as a column), `width`, `height`, `min-*`, `max-*`, `aspect-ratio`, `padding`, `margin`, `gap`, `flex-*`, `order`, `align-*`, `justify-*`, `place-*`, `grid-template-*`, `grid-column`, `grid-row`, `position: relative`, `absolute` and `sticky`, `inset`, `z-index` (among the elements in one), `overflow` | `float`, `inline-*`, `table`, `fixed` |
| Text | `color`, `font-family`, `font-size`, `font-weight`, `font-style`, `line-height`, `letter-spacing`, `text-align`, `text-decoration-line`, `text-overflow`, `white-space` (`normal`, `nowrap`, `pre-wrap`), `overflow-wrap` (`break-word`, which it always is), `line-clamp` | `columns`, `writing-mode` |
| Drawing | `background-color`, `background-image` and `background` with any number of `linear-gradient`, `radial-gradient` and `conic-gradient`, also `repeating-`, and of `url()` with a file, `background-size`, `background-position`, `background-repeat`, `border` (solid), `border-radius`, `box-shadow`, `outline`, `opacity`, `visibility`, `cursor`, `mix-blend-mode`, `isolation`, `background-blend-mode`, `object-fit`, `object-position`, `clip-path` with `inset()`, `circle()`, `ellipse()` and `polygon()`, `pointer-events` (`auto`, `none`), `user-select` (`auto`, `text`, `all`, `none`); `filter` and `backdrop-filter` with all their functions; `-saanru-refraction` | `background-origin`, `background-clip`, `background-attachment`, `url()` with an address or in a filter, `clip-path` with `path()`, `shape()`, `url()` or another box than that with the border, `mask` |
| Transforms | `translate`, `rotate`, `scale`, `transform`, `transform-origin`, `transform-style`, `perspective`, `perspective-origin`, `backface-visibility` | |
| Time | `transition` and `animation` with all their parts, `@keyframes`, `cubic-bezier()`, `steps()`, `linear()` | in `@keyframes`: what is for layout, a text but its `color`, custom properties; `@keyframes` in an `@media`; `animation-composition`, timelines |

**`rem` is how large the user wants letters**, 16 px for most people. That is known only when the program runs, so a length in `rem` is a number that `std/ui/style.snru` multiplies, and `max(1rem, env(safe-area-inset-left))`
is a few steps that it computes. A size of letters in `px` grows too, as people who need large letters need them everywhere: up to 16 px as `rem` does, and a larger one by as many pixels as that, since 90 px for a title fills a phone with one word.
Phones do the same. In a page the CSS has `calc(14px + 1rem)` for a `font-size` of `30px`, so the browser comes to the same. What goes with the window does not grow: `min(30px, 15vw)` is never more than 15% of it.

**`@container`** asks for the width of the nearest element around it that has a `container-type`. Nobody knows that before the element is in its place. So everything is laid out with the width that it had the last time, and what is in a container that came out
in another class of widths is dressed and laid out again. A container is never as wide as what is in it, so this ends after one round for each container in a container.
One thing is not as in a browser: a container in a `column` with `flex-wrap`. Chrome first makes it as narrow as can be, and it keeps the height that it has with the looks for that width.

**`position: sticky`** stays in sight of the nearest element around it that scrolls or cuts off, at the distance that `top`, `bottom`, `left` and `right` say, and within the
element that it is in. As browsers do it, the distance counts from within the padding of what scrolls. An element is above others then, as if it were `relative`. Layout knows nothing of it: `std/ui/stuck.snru`
moves the boxes afterwards, so a step of scrolling lays out nothing. 3,000 of 3,000 random trees with scrolled boxes in scrolled boxes are as in Chrome (`css_compare.py --sticky`).

**`url()`** in a background names a PNG, JPEG, GIF or WebP that goes into the program, or next to its page. In a file of CSS the path is from the folder that this file is in, and in a property such as
`background_image = "url(img/a.png)"` from the folder with `saanru.toml`. The compiler reads how large it is (`src/ui/picture.rs`), so nothing moves when it is there. A picture or gradient is one shape
in the window however often it is there: `std/ui/tiles.snru` says where the first one is and how far the next, and the shaders do the rest.

**`clip-path`** cuts off an element with all that is in it, its shadow, and what is seen through it as glass. What is cut off is not there for the pointer either, in a window, a page and a test.
In a window such an element is a layer: its shape is drawn into a picture of its own, by which the layer is multiplied after its filters. So it is flat, as one with a `filter` is. Two
shapes of one kind with as many lengths go over into each other step by step, and others in the middle. A `polygon()` has at most 256 corners, since the shaders look at each line for each pixel at an edge.

**What is not supported is an error where a program uses the class**, `E_UI_STYLE`, with the class, the property and the place in the CSS.
Nothing is left out silently. Rules that no element uses are not looked at.

`-saanru-refraction: 24px` is the only property of our own: how far the edge of an element with a `backdrop-filter` bends what is behind it.
In `ui { }` it is `refraction = 24`.

A name in `transition-property` that nothing here has, or that never changes step by step (`fill`, `--tw-gradient-from`, `font-size`), is
left out without an error. The times of the others stay those of their place in the list. A property can take part when it is
drawn, or is a length or a factor of layout.

The colors of a gradient have their places in `px`, `%` and, for a conic one, angles; a color can have two, and there can be hints. They are mixed in sRGB or, if one of them is said as light
(`oklch()`, as all of Tailwind are), in OKLab. `in srgb`, `in oklab`, `in oklch` and `in hsl` with a way for the hue say it otherwise; other spaces are an error.
A gray has no hue, so on the way from it to another color only that one's counts, as CSS Color 4 has it; Chrome takes one for it that rounding left.

Colors are stored in sRGB with 8 bits. A color outside of sRGB is moved into it by lowering its chroma. Wider colors
wait for step 3.

### Between two looks

`std/ui/motion.snru` says what is between two looks or two places, and where an animation is at a time. `std/ui/matrix.snru` says where the points
of a box are after its transforms. Both only compute: they know no clock and no window.

The rules are those of CSS, with these differences:

- Colors go over as `rgb()` does in browsers, with what can be seen of each. Browsers mix those that were written as `oklch()` in
  OKLab, which is a little different on the way.
- Lists of moves with the same functions go over one by one, and the shorter one goes on with moves that move nothing. Between different
  ones, such as `rotateX()` and `skewX()`, or two matrices, it is what CSS Transforms 2 says: both are taken apart into a place, a turn (a quaternion), a shear,
  a scale and a perspective. If one of them makes everything flat, such as `scale(0)`, the whole list changes in the middle.
- Lists of filters with other functions, gradients and pictures of a background, and `perspective` from or to `none` have nothing in between. They change in the middle.
- There is nothing between `auto` and a length. The size changes at once.
- A `var()` in `@keyframes` has the value of the element that has the animation, as in browsers. So one `@keyframes` can be in the table
  more than once.

### Compared with a browser

`tests/ui/class_compare.py` makes random elements with random classes out of 1,925 that Tailwind 4.3.5 wrote, some in a window that is
dark, some with a button that the pointer is on, that is pressed, has the focus or is disabled. Saanru and Chrome then have to agree about places, colors,
borders, corners, shadows, outlines, opacity, filters, transitions, animations and all of the text but its glyphs. Transforms and `perspective` have to
come to the same matrix, also those that `@keyframes` make after 0.3 of their time. In 3,000 trees they did (Chrome 159).
With `--moves` it is random pairs of lists of moves, and what is between them: 2,992 of 3,000 are the same. In four of the others both ways from one turn to the other are as long,
in three Chrome keeps what goes before a flat matrix on its way, where CSS lets all of the list change in the middle, and in one the numbers have 16 digits. Not compared are gradients, of which there are [pictures](#compared-with-chrome), the cursor and
[what layout does in its own way](#layout).

Three things are different on purpose. An element is laid out as a `column` or a `row`, whatever `display: flex` would make of it.
`absolute` is always about the element around it. And `button`, `input` and `checkbox` have a look of the system until they get a class.

What it takes, for a table whose rows have 11 elements with classes, from the run of `view` to all places, on an Apple M5 Pro
([benchmarks/ui/styles](../benchmarks/ui/styles)), in microseconds:

| | 1,002 elements | 10,002 | 30,002 |
|---|---|---|---|
| a new window | 275 | 3,484 | 10,594 |
| nothing changed | 1 | 13 | 38 |
| one row gets other classes | 13 | 130 | 393 |
| one text is longer | 13 | 123 | 402 |
| the pointer moves to another button | 0.2 | 0.2 | 0.3 |

### Tailwind

Tailwind stays a tool for whoever writes the program. It needs Node.js, the compiler does not, and neither do users.

```toml
[ui]
tailwind = "src/app.css"      # with `@import "tailwindcss";`
```

`saanru ui css` runs the project's `@tailwindcss/cli`. It finds the classes in `.snru` files as they are, and writes
`src/app.tailwind.css`, which comes before the files in `styles`. That file is committed, so `saanru check`, `build` and `run` need no Node.js and no network.
A class that is in the program and not in the file is an error that names this command.

Rules of the layer `base` with selectors for HTML elements are left out: the elements of Saanru have their own start. All custom
properties of `theme` count.

These common classes do not work in steps 1 and 2: `space-x-*` and `space-y-*` (use `gap-*`), `group-*` and `peer-*`, `first:`, `last:`,
`odd:`, `inline-flex`, `mask-*`, and `translate-[10px_20px]` with two values, which is no CSS either:
write `translate-x-[10px] translate-y-[20px]`.

## The window on macOS

`std::ui::run` is `std/ui/window.snru`: it turns events into messages, and draws. The part that needs the system is
`runtime/window.m`: AppKit for the window and its events, Core Text for texts, Metal for drawing. The compiler builds it once and
keeps it in its cache. Nothing of a browser is in there.

- **Two threads.** AppKit wants the first one. The program has the other, so a slow `update` does not stop the window from moving.
  When its size changes, the system waits for the new frame, for at most 0.2 s, and shows both together.
- **A frame** is one draw call: each box, shadow and letter is an instance of the same rectangle, and the shader rounds corners, blurs
  shadows and draws borders and gradients. Letters are drawn once by Core Text for each quarter of a pixel, and then copied.
  They are on two sheets, of 1024 pixels on a side for gray ones and 512 for those with colors, which is made when the first of them comes. When a sheet is full, the frame is drawn
  again with one where all of it has room, up to 2048. A frame that needs more than that shows what fits.
- **A frame is a tree of layers.** What is faded, filtered or turned as a whole is drawn into a texture of its own first, and that is put into what is
  around it. All layers are drawn before the window, so the GPU does not go back and forth. A layer that is the same as in the frame before, only turned or
  faded otherwise, is not drawn again: seven covers in 3D with blurred lights behind them take 1.4 ms on the GPU, not 5.5 (Apple M5 Pro, median of 388 frames). Glass (`backdrop-filter`) copies and blurs what is
  behind it at that moment, so each pane costs a pass. A wide blur is done at half the size, again and again, until it is small.
- **Blend modes**: an element with a `mix-blend-mode` is a layer that a shader mixes with what is there already, by the formulas of CSS. A GPU of Apple lets the shader see that in the middle of a
  pass; others get a copy of it first, but for `screen` and `plus-lighter`, which every GPU can do by itself. It is mixed only with what is in its stacking context, so that is a layer of its own then.
  With `background-blend-mode` each gradient is such a layer. What an element with a `backdrop-filter` shows of what is behind it is not mixed with that, only the rest of the element is.
- **3D**: with `transform-style: preserve-3d` the elements in an element are planes in one space, together with those of elements in there that say the same. They are drawn from the
  farthest to the nearest. Where two go through each other, one of them is cut along that line and drawn in two parts (`runtime/window/planes.c`, a BSP tree). Which planes come first in
  the tree is chosen so that nothing is cut that needs no cut. The pointer finds what is nearest where it is, so it agrees. `std/ui/space.snru` has the matrices, for drawing, for the
  pointer and for screen readers.
- **What is on its way** (`std/ui/moving.snru`) has a look of its own, made anew for each frame that the screen shows, without a run of `view`. A size that changes is laid out
  again each time. The display says when a frame is due, and is not asked once everything has arrived.
- **A `dialog`** is laid out and drawn as if it were the last thing in the window, but stays where the view has it: it inherits from there, and keys go from it to
  what is around it. While one is open, the pointer, the Tab key and screen readers find nothing else.
- **Glass behind the window** is a view of the system (`NSVisualEffectView`, or `NSGlassEffectView` from macOS 26 on) under ours, which is clear where nothing is drawn.
- **Icons** are numbers in the program, which the compiler makes of SVG (`src/ui/svg.rs`): lines, curves, and what they are drawn with. Core Graphics draws each once for
  every size, and it is copied like a letter then. One of more than 512 pixels has a texture of its own.
- **A `canvas`** is a list of numbers (`std/ui/canvas.snru`): each call, and what it got. They are compared while `draw` runs, so nobody makes a second list, and a drawing that is the same is not drawn again. `runtime/window/canvas.c` goes
  through them for each frame. Boxes, circles and lines, also turned ones, are shapes of the same draw call as all else, and their edges are as smooth as those of a browser. The system draws a path as it does an icon, once for as long as it stays the same, into a page of
  gray pixels, and so it does with boxes that are stretched unevenly. A turned text, a turned clip and a round clip in another one are layers. A canvas with 512 bars that all change with each frame takes 0.2 to 0.4 ms of CPU for a frame, and the
  system for the program as much again, with `update`, `view` and all that a window does (Apple M5 Pro, 480 frames at 120 Hz).
- **Images** are read and decoded by ImageIO on other threads, first how large they are, and then as large as they are shown, in steps of 2, so a photo of 24 million pixels that is
  shown small takes little memory. When the textures have more than 128 MB together, those go that were not shown for the longest time. For each image a frame has one more draw call.
- **Pictures that move** (GIF, APNG, WebP) are taken apart by `runtime/window/film.c`, which gives the system each cut as a still picture and puts it where it belongs, so all systems show the same.
  Three cuts are decoded ahead, and all stay only if together they have less than 16 MB. A new frame of the window is drawn when a picture that can be seen has its next cut, and not otherwise. A delay below 20 ms is 100 ms, as in browsers.
  With less motion only the first cut is shown.
- **Without events nothing runs.** Everything that came is handled before the next frame.
- **Tasks go on** while the window waits, and get a turn after each frame. For the scheduler of `runtime/task.c` the window is one more
  thing that a task waits for: AppKit calls it from the other thread as an errand does. What a task found out is a message in the `Inbox`.
- **VoiceOver, Voice Control and Switch Control** find the texts, buttons, inputs, checkboxes, scrolls and lists, with their names and states, and
  can press, focus, scroll to and write what they find. `std/ui/reader.snru` says what is there, and the system gets that after each frame, but only
  while such a program runs, or for a minute after another one has asked. An element keeps its identity as long as it is there, also when
  rows move. A `list` has at least 8 more rows on each side then, and gets new ones when one of these is scrolled to. Each row says its number and how many there are.
- **Texts for a screen reader**: what is selected in a `text`, `input` or `textarea` can be read and set, with the end where the caret is. Where a letter is, which letter is at a point and where the lines
  break is known only where the letters are drawn, so nothing about it is kept for each frame. A reader that asks waits for the thread of the program, for at most 0.2 s, and the lines of the text it asked about are remembered until something changes.
- **Orca on Linux** gets the same through AT-SPI (`runtime/window/atspi.c`), with the buttons of the title bar where the window draws them. The libraries for it are loaded and the bus is joined only when the desktop says that
  there is a reader. Wayland shows a key only to the window, so the window asks the reader first about each key, while one listens: `Insert+t` says the time and types nothing. A reader that hangs
  delays each key by up to a second, and none is lost.
- **Texts that are typed** are in `std/ui/edit.snru`: the caret, what is selected, and what can be undone, which is a change for each word. A `textarea` is measured
  paragraph by paragraph, so after a letter only one of them is measured again. Backspace and Delete remove a logical grapheme, and Control with F and B on a Mac go by those too.
  Left and Right go from place to place as one sees them, also over the end of a line, which in Hebrew goes on to the left. Where the direction changes two places can be at the same point, so `runtime/window/caret.c` does not go by points: it has a list of all
  places of the paragraph, each once, in the order of AppKit. `tests/ui/window/input.c` compares whole ways with an `NSTextView`. Home and End, and on a Mac Command with the arrows, go to the ends of the line on the screen: the first two as it is read, as in AppKit and GTK, and the arrows to the left and the right. Control with A and E go to those of the paragraph. That list, and on the Mac the byte offsets and caret positions, are kept for the text of the last key. Nothing blinks or redraws while the window has no focus.
- **Menus** are those of the system, so keys, search by letters and VoiceOver work in them as everywhere. `menu`, `item` and `separator` are nodes of the `Frame` as other elements
  are, but without a box (`std/ui/menu.snru`). The menu bar is made anew when something in it changed, a context menu and a dropdown when they open. A choice is a click
  on the item, for which the view is asked as for a button. Lines at the start or the end of a menu, or next to each other, are left out, so an `if` around a group needs no more. A `select` is laid out as a
  text of all its items, one below the other, of which one line counts: so its width is that of the widest.
- **What is selected of texts** is in `std/ui/select.snru`: two ends, each a text by its number and a byte in it. For comparing them each `text` has a place: its number in the order of the
  program, where a `list` counts as one, then the row and the number in there. So an end can be in a row that is not there now. Who is where is found out only while something is selected, once after each run of
  the view, and drawing then looks up one number for each `text`. To copy rows that are out of sight, the view runs for a second `Frame` that nobody sees, which has 64 rows at a time: 1,000,000 rows take 0.7 s
  (Apple M5 Pro). The system knows where the letters are: `kw_byte_under` and `kw_select_text` get what `kw_text` gets, so all three break, align and cut the lines in the same way.
- **Why a `text` can be selected** without saying so: whoever writes `ui { }` knows CSS, where `user-select: auto` means that. AppKit, GTK and Windows have labels that cannot be selected, and other views for content, but
  `ui { }` has only one `text`. When someone wants to copy an error message and cannot, that is worse than when a title can be selected. Names of controls are the exception, since dragging there is an accident.
- **The menu of a text** has the items of the system under those of the program, since an input in a row with a `menu` would else lose one of the two. In place of a node they have numbers below -1.
- **Keys of Linux**: `saanru_win_kind` says once whose keys there are. The system reports Control as the bit of Command and Super as that of Control, so `cmd+s` needs nothing more. In a text `from_linux` in `std/ui/edit.snru`
  turns a key into the one that does the same on a Mac, so there is one editor. With `SAANRU_UI_KEYS=linux` a play on a Mac has these keys.
- **Shortcuts** go to the menu bar of the system first, and to `std/ui/menu.snru` if that has none. What a text needs that is being typed in goes there before both.
- **Sliders** are in `std/ui/gauge.snru`: which number is at a place or comes with a key, what the user has moved and nobody was told yet, and where the parts are. A window, a page and a test ask it, so all three send the same.
  The parts are no nodes. Their looks are found with that of the element and drawn with it, and `::slider-thumb` is a look of its own in the table, whose number that of the class has. Neither AppKit nor GTK draws anything.
- **`tabs`** (`std/ui/tabs.snru`) are a row and buttons with other roles. The arrows choose at once, as in the settings of a Mac: what is behind a `tab` is there already, since it is a branch of the view.
- **A `tip`** (`std/ui/tip.snru`) is drawn over everything else in the window, and is no window of the system: so it is the same everywhere, but never larger than the window. One task waits until it is due, so nothing is asked again and again.
- **A finger on Linux** either scrolls or is the pointer, and only the program knows which. So the window asks when it goes down (`EV_FINGER`), and keeps what the finger does until the answer is there. Moving it on a `slider` along that moves
  it, and across that it scrolls. Each question has a number, since a finger can be up and down again before the answer.
- **Scrolling**: a wheel or two fingers scroll the innermost element that can still go that way, for each direction by itself. A bar can be dragged,
  and comes to the pointer when that is pressed beside it. Keys that nobody takes scroll what is around the focus or the pointer.
- **A frame on a Mac** is shown by the main thread, together with the size of the window that it is for. Of several drawables that are presented in one transaction Core Animation
  shows the first and drops the rest, and all that waits for the main thread runs in one. So only the newest frame waits, and each gets a transaction of its own (`mt_show_waiting`). When Metal has no drawable, the window
  is drawn again.
- `SAANRU_UI_TIMES=1` says at the end how long frames took, from the event or the message of a task on, and for the longest one what the time was spent on. `SAANRU_UI_PLAY` plays events, see `tests/ui/window/`.
- Set `SAANRU_UI_WORK=1` for one stderr line per completed native event. A hit visit counts a call to the 2D or 3D coordinate walker, including nodes it rejects. A text count records a new platform text-cache entry and its input length. An idle task turn has event number 0. Build with `--cc-flags -DSAANRU_UI_ALLOCATIONS` to count the UI thread's requested bytes and allocation calls for Saanru-owned values, including pooled blocks and resize requests. GPU resources, driver buffers and foreign libraries have separate allocators. Run `python3 benchmarks/ui/window_work.py target/release/saanru` for the transformed-plane picking replay.

  `hang 100` keeps the main thread busy for so many milliseconds, and `seen 40 60` says which color the screen shows there, both on a Mac.
  On a Mac the window is on the screen meanwhile, but takes neither the focus nor, unless the play has `read at`, the real mouse, which goes to what is below it.

On an Apple M5 Pro, a window of 900 x 640 points with a `list` of 1,000,000 rows took 0.36 ms from event to drawn frame (median of 607
frames, 99% below 1.3 ms) and 3 ms on the GPU, while it was scrolled 120 times in a second. The first frame took 0.2 s. Whether each frame
reached the screen in time is not measured yet.

The page of `tests/ui/page.py` looks as in Chrome with the same font: the lines of text are on the same pixels, and 98.9% of all pixels differ by no
more than 8 of 255. The rest is the edges of letters.

Missing in this step:

- For VoiceOver and Orca: headings and links, and saying something by itself, as `aria-live` does. The tests
  ask the system what another program would find (`tests/ui/window/reader.txt`). Nobody who uses one of them every day has tried it yet.
- Selecting a `text` with the keyboard, and dragging what is selected to somewhere else.
- With a keyboard that needs Shift for a digit, `cmd+shift+1` works in the menu bar, but not in a context menu.

### Compared with Chrome

`tests/ui/picture_compare.py` draws boxes in a window and in Chrome, and compares the pixels. Of 29 gradients 0.01% of the pixels differ by more than 2 of 255, under a border that one can look through
0.06%, and of those of Tailwind none. When they are turned, 1.3% differ by more than 8: the edges between two colors, and the round corners.
Of 30 backgrounds with pictures and gradients of all sizes, places and repetitions 1.1% differ by more than 8: lines of one pixel where one picture ends and the next begins, which Chrome mixes when they are
larger or smaller than their file. Of 25 elements with a `clip-path` it is 0.3%, all at edges. Whether the pointer finds something in a shape was the same at 345,658 places in 9,000 random shapes
(`css_compare.py --shapes`).
Of all blend modes on all colors 0.2% differ by more than 8, where a dark color with little of it makes a hue, and of blends in groups 0.02%. Of planes that go through each other it is 0.6%, all at
edges, which are smoother here.

What a `canvas` draws is compared with plain JavaScript that draws the same on a `<canvas>`: shapes, lines, paths, gradients, transforms and clips. In a window 0.21% of the pixels differ by more than 8 of 255, and in the page 0.30%, all at edges. Of
its texts it is 0.10%, and none in the page. Of texts in the fonts of a program 0.8% do, since Chrome puts letters at other parts of a pixel.

`tests/ui/film_compare.py` makes random GIF, APNG and WebP files, and compares each cut with what the decoder of Chrome gives: 3,600 of 3,600 are the same, with their times and how often they run.

One window with frosted glass, a card in perspective, faded groups, all kinds of filters, radial gradients, turned and skewed boxes looks as in Chrome 159: 0.07% of
the pixels differ by more than 8 of 255, all at edges that are not straight. `-saanru-refraction` has nothing to be compared with.

## The window on Linux

The same programs, pictures and tests as on macOS. `runtime/window/shared.h` says who does what: `events.c`, `draw.c`,
`planes.c` and `film.c` are the same on both systems, `vulkan.c` draws, `pango.c` has the letters, icons and pictures,
`desktop.c` and `input.c` what all desktops have in common, and `wayland.c` and `x11.c` the window itself. `saanru build` compiles them
once with the C compiler that is there. No headers of a library are needed, since each library is opened when the window opens; if
one is missing, the program ends with status 2 and says what installs it. [INSTALL](INSTALL.md#windows-of-a-program-on-linux)
has the list.

- **Which desktop**: Wayland if there is one, else X11. `SAANRU_UI_SYSTEM=wayland` or `x11` says which.
- **Title bar**: that of the desktop where it gives one, else, as on GNOME, one of our own with the buttons where the desktop has them.
- **Menus** are drawn by the window, in the look of GNOME, with the menu bar under the title. Files are asked for by the portal
  of the desktop (`xdg-desktop-portal`), else by `zenity` or `kdialog`.
- **Letters**: the font that the desktop is set to. `SAANRU_UI_FONT` and `SAANRU_UI_MONO` name others.
- **Drawing** needs Vulkan 1.0. `SAANRU_VULKAN_DEVICE` is a part of the name of the device to use. Against Metal, 0.0005 % of the
  pixels of `tests/ui/window/graphics.snru` differ by more than 2 of 255.

It was made and tested on Ubuntu 24.04 on ARM without a graphics card: Vulkan ran on the CPU, under sway, labwc, mutter, weston,
openbox and xfwm4 without a screen. So these are not tested: real graphics cards and how fast they are, a whole GNOME or KDE,
the dialogs for files of a real desktop, blur behind the window, and touch.

Missing are: files dropped on the window, an icon of the window on X11, color profiles in pictures, and headings and links for
screen readers. The keys of Orca itself were only tried on sway.

## The window on a phone

`std/ui/window.snru` is the same program as on a desktop. Under it is `runtime/window/ios.m`: UIKit for the view and its fingers, and for all that draws the files of the Mac (`apple.m` for letters and icons, `metal.m` for the GPU). So a
program looks the same: `tests/mobile/simulator.py --plays` plays the tests of the Mac there, and compares what they print and their pictures.

- **The program has a thread of its own**, as on macOS. The system ends a program whose main thread does not answer, so it waits for the other one for 3 seconds at most when it starts, and for 0.2 s when it asks where something is.
- **All is one `UIView`** with a layer of Metal. Nothing in it is a view of the system but the field with the focus, and that draws only the caret and what is selected.
- **What a finger means** only the program knows: whether an element takes it as the pointer, what it would scroll, and how far that can go. So a finger that goes down is a question (`EV_FINGER`), which `meet_finger` in `window.snru` answers. What it does meanwhile is remembered, and done when the
  answer is there. If the program is busy and another finger or a letter comes first, one that is up again and has not moved was a tap, and goes before those. After 80 ms, or when it goes up, it presses. When it moves before that, it scrolls.
- **Scrolling** is done by a `UIScrollView` that nobody sees and that has nothing in it. It has the push, the slowing down and the springs of the system, and says with each frame how far it is. The program moves the element there (`EV_GLIDE`). Copies of these formulas would
  feel a little wrong, and would stay as they are when Apple changes them.
- **The keyboard reads and writes by itself**: it corrects the word before the caret, and dictation replaces whole sentences. It asks on the main thread and waits for no other one. So `KWField` (`typing.m`) has a copy of the text. What the keyboard does goes into the copy, and to the program as an event
  with a number. After each run of `view`, `tell_typing` says what the text is now, and which event was the last that it knew. Only what knows all of them counts, so a fast hand never sees an older text come back. An `on_input` that refuses something, as one for digits does, is right again after one frame.
- **A word that is still being put together**, as with a keyboard for Japanese, is given to the program as it is before anything else is pressed. So a button that sends the text sends all of it.
- **Where letters are** the program is asked too, as by a screen reader on the Mac (`WHERE_BOXES`, `WHERE_CARET`, `WHERE_NEAR`): handles, the magnifier and the menu are then those of `UITextInteraction`.
  A `text` that somebody reads is the same without a keyboard: when a finger rests on a word, `read_text` gives the phone this one text, and a `KWReader` lies over it until the next tap. So one cannot select from one `text` into the next.
- **The keyboard comes up in steps**: a view that nobody sees grows with the animation of the system, and its height is that of `env(keyboard-inset-height)` in each frame.
- **VoiceOver** (`voice.m`) gets the items of `std/ui/reader.snru` as `UIAccessibilityElement`s. The field with the focus is the `KWField` itself, so the caret can be moved and heard.
- **Sheets and questions** (`device.m`) come one after the other: UIKit shows nothing over what is on its way at the moment, and does not say so. So each waits for its turn, and each question has one answer, also when its window goes.
- **The clock** of the system is over what the program paints. `sys_over` looks at the shapes of the frame that are behind it and asks for dark or light signs, so nobody has to say that in the program.
- **Encrypted connections** (`runtime/tls_phone.c` and `tls_phone.m`): Apple wants them made with its own library, which has no socket. So the program has one end of a pair of sockets, which it reads and writes as any other, and the other end goes to an `nw_connection_t`.
  That library does not say whether the other side has said goodbye or the connection was only cut. A framer below TLS looks at the kind and the size of the last record for that, so an answer that is cut off is an error as elsewhere.
- **`SAANRU_UI_PLAY`** (`steps.m`) plays on the phone as it is, and a `click` is a tap. With `SAANRU_UI_DESKTOP=1` the window has the size that the program asks for, and there is a mouse. So a test prints the same there as on a Mac. Fingers that move are tested by XCUITest (`tests/mobile/touch`).
- **What it prints** in the simulator goes straight to `saanru run`, through two pipes with names. The tool that starts it there ends with the program, and sometimes before it has handed on the last lines. On a phone the program waits until they are read (`kw_ends`).
- **Apps of others**: the view needs nothing of the app around it but a place. To put one into an app in Swift is a next step.

## In a page

`saanru build --target web` makes a page of a program with `ui { }`. `std/ui/web.snru` takes the place of `window.snru`: the names of its functions are
the same, so `std::ui::run` needs to know nothing. Layout, drawing and the editing of texts are left to the browser, and not in the program.

- **An element is an element of HTML** that means the same: `button`, `input`, `textarea`, `select` with `option`, `dialog`, `img`, `svg`, `p` for a text, and
  `div` for the others. So the browser does focus, selection, input methods, screen readers and printing.
- **Only what is new goes over.** `Frame` notes for each node what is new about it (`NEW_TEXT` and so on), and in which elements others are than before.
  `show` in `web.snru` writes that as numbers into one buffer, which `step` in `runtime/web_ui.js` reads in one call. A text is where it is in memory and how long.
  Nothing is compared but the order of the children of an element that has others, of which only those move that have to.
- **An event is about one row.** The view runs to say what an event means, as in a window. Rows that it is not about are left out then (`Frame::skips`).
- **Styles are classes.** `src/ui/page.rs` writes each look as one class, with the declarations in the order in which they count, and without layers. A `var()` is
  put in, unless it depends on a state. `runtime/web.css` has what `start_style` and `base_look` say for a window. Computed properties are set at the element.
- **A `canvas`** is a `<canvas>` with as many pixels as the screen has there. The calls go over as numbers when they are new, and `runtime/web_canvas.js` keeps them, since a `<canvas>` is empty again when it gets another size. The page has that
  file only if the program draws. The browser tells the program how large the element is, and `draw` runs again then.
- **An answer to a key is in time.** The program goes on as soon as the listener returns, and the browser asks after that whether it does something itself.
- **A `slider` is an `<input type="range">`** that one cannot see, over three elements that are its parts: so the keys, the finger and the screen reader are those of the browser, and CSS can say how large and how colored each part is, which no
  browser allows for an `<input>`. A `progress` has two of them, and is no `<progress>`. A `tab` is a `<button role="tab">`. A `tip` is a box over the page, since a `title` has no style and does not come with the keyboard.
  All that is in `runtime/web_controls.js` and `web_controls.css`, which only a program with one of them gets.
- **A finger scrolls** unless the program takes its `Down`: the answer is there when `touchstart` comes, and that is stopped then. `touch-action` would have to know before.
- **`list`** has the rows that one sees, and eight more on each side. Browsers have a limit for heights, so one that is higher than 8,000,000 pixels
  scrolls by pixels near both ends, and in the middle a pixel of its bar is more than one. The page only knows where the rows are that it has, so with several heights it asks the program
  after each scrolling which it needs. A header is `position: sticky` in an element that is as high as its part.

What is different from a window:

- Several `window`s, a menu bar and `open_folder` are errors of the compiler. `glass`, the size and the title bar of `Options` say nothing.
- An `<input>`, a `select` and the look of what is selected are those of the browser. A `select` shows no icons, and items in a `menu` in it are indented.
  On a text that is typed in, the context menu is that of the browser.
- `-saanru-refraction` does nothing.
- A finger that goes across a `slider` to scroll puts the slider where it came down first, as in every page. In a window that moves nothing.
- `open_file` gives a path of a copy in memory. What the program writes to the path of `save_file` goes to where the user wants it when it is closed.

`tests/web/ui.py` plays the examples and a program with all elements in Chrome, next to `std::ui::test`: the same elements have to be there, and at the
same places within a pixel. `tests/web/ui_classes.py` compares random classes with the file that Tailwind wrote. With `--measure`, the first one says
(Apple M5 Pro, Chrome 159, middle of 15):

| | |
|---|---|
| all files with gzip: a counter, `examples/ui/tasks`, `examples/ui/covers` | 68 kB, 87 kB, 91 kB |
| first paint, from a server on the same machine (middle of 9) | 36 ms, 40 ms, 44 ms |
| 1,000 rows made: until the elements are there, and with their layout | 1.3 ms, 13.4 ms |
| the same with plain JavaScript | 1.7 ms, 10.9 ms |
| a click that changes one text of 10,000 rows, and with layout | 0.7 ms, 10.6 ms |

## Several windows

A `window` is an element, so the model says which windows there are, as it does for a `dialog`. The other ways were a call such as `inbox.open_window(view)`, which would make a second state beside the
model, and a program for each window, which would make several models. With an element a window can neither be forgotten nor show something old.

- **One `Frame` has the elements of all windows.** A window is a node whose box is the root of a layout of its own. What belongs to one window, such as the focus, is a `Pane`, and that of the
  window that is meant now is out in the fields of the `Frame` (`choose`), so all code about one window is the same as before. With only the main window nothing is looked up.
- **After a run of the view** each node that is new or different is laid out with the size of its own window, and only windows with such a node are drawn. Styles and looks are shared, unless a length is a part of the
  window: then they are known by that size too. `std/ui/window.snru` has the same split, a `Pane` for each window and one `App`.
- **One queue has the events of all windows**, each with the number of its window. A ring keeps typing, composition and key events in order while taking one event costs a fixed amount of work. Only adjacent pointer moves or scrolls for the same window can be combined. No two windows of a program ever have the same number, so an event of one that is gone finds nothing. When a window goes, its
  events are dropped, but a question about a place in a text gets its answer, since another thread waits for that, and so does a question to the user: the answer is no.
- **No window waits for the screen of another.** With one window the program waits until the screen can take the next frame. With several it asks for each (`kw_is_free` in `runtime/window/events.c`), draws those
  that are free, and gets an event when another one is. One that nobody can see is not drawn until somebody can.
- **Letters, pictures and icons are shared**, also between windows on screens with different scales. A layer that is kept from one frame to the next is known by its window. A picture that a window shows stays in memory however
  long that stands still.
- **What each GPU shares**: one device and one queue. Each window has its layer (Metal) or its swapchain (Vulkan), which goes after the last frame that uses it.

On an Apple M5 Pro ten windows of 300 x 200 points, each with something that turns, were drawn 90 to 118 times in a second each, and two 110 to 120 times, on a screen with 120 Hz; the program waited less than 1 ms for the
screen at a time. 1,000 windows that were opened and closed one after the other left 115 MB, as many as 100 had.

On Linux without a graphics card, under sway and openbox at 60 Hz, each of one, two and ten windows was drawn about 60 times in a second. Not tried on Linux: KDE, touch with several windows, and screens with
different scales. Where the desktop draws the title bar, it may show a button to close or enlarge a window that allows neither, as openbox does: closing is ignored then, and a size that the desktop forces is taken.

Not there: a window that belongs to another one, as a palette does, saying where a window opens, and remembering where the user had it. On Linux the menu bar is only in the main window.

## Tests

```saanru
fn test_adds_a_task() {
    let m = Model { tasks: Vec::new(), draft: str_from(""), next: 1 };
    let mut w = std::ui::test::open(m, update, view);
    w.type_into("New task", "Buy tea");
    w.click("Add");
    assert(w.has_text("Buy tea"), "the task is there");
    assert(w.model.tasks.len() == 1, "and in the model");
    println(w.show());
}
```

`show` prints one line for each element: its kind, name, text, states and place. It is the same in both backends and on every
system. With layout, `open` gets the size of the window too. `saanru test` needs no window. `std::ui::run` in the interpreter stops with `E_RUNTIME_UNSUPPORTED`, and `saanru build` refuses it on other systems than macOS.

## Changes in the compiler

| Place | Change |
|---|---|
| `src/ast.rs`, `parser.rs` | `ExprKind::Ui`, which exists only up to `ui.rs` |
| `src/loader.rs` | done: names in it; `ui` in `STD` and `ON_DEMAND`, so that other programs do not get slower |
| `src/ui.rs` | done: the rewriting, labels, and errors in the words of the program, never with `Frame`. It runs before `prune` |
| `src/ui/css.rs`, `style.rs` | done: the parser for CSS and the tables, without dependencies |
| `src/ui/derive.rs` (new) | reads and writes. It needs types, so it looks at the program after the last draft of the check. It fills in masks before `apply_rewrites` |
| `src/effects.rs` (new) | `compute_impure` from `codegen_c.rs`, used by both |
| `src/manifest.rs` | `[ui]` |
| `src/fmt.rs`, `lsp.rs` | to print and to look into `ui { }` |
| `src/flags.rs`, `main.rs` | `saanru ui`, `saanru ui css`, the codes `E_UI` and `E_UI_STYLE` |
| `src/lock.rs` | the CSS files are inputs of a build |
| `std/ui/` | done: `Frame`, `test`, `layout`, `style` |

Nothing changes in `check.rs`, `proof.rs`, `logic.rs`, the interpreter or the C backend, but a line for an `ExprKind` that
never gets there. If one of them needs more for `ui { }`, the rewriting is wrong.

## Benchmarks

### Editing one row in a million

`saanru run benchmarks/ui/row_index.snru` checks the same edit through two list views. Row 5 grows from 60 to 90 pixels. The callback view calls its height and header functions 1,000,000 times each. The indexed view calls neither and writes 15 prefix entries. Both report 49,999,977 pixels in total and row 6 at pixel 300.

The native window test has a separate million-row fixture. F4 increases row 5 by 40 pixels. On a shared 18-core Apple M5 Pro with macOS 27.3, 110 F4 edits produced 112 measured frames per build. From event to drawn, the indexed list took **0.21 ms median / 0.90 ms p99**, and the callback list took **3.70 ms / 92.21 ms**. Each executable ran once, indexed first, while the host also ran compiler tests and a simulator. The sampled one-minute load average reached 281. For a local run, build each fixture and play the same keys.

```sh
saanru build tests/ui/window/rows.snru -o /tmp/rows
saanru build tests/ui/window/indexed_rows.snru -o /tmp/indexed-rows
events=$(awk 'BEGIN { printf "light;settle;"; for (i=0;i<110;i++) printf "key 104;settle;"; printf "quit" }')
SAANRU_UI_PLAY="$events" SAANRU_UI_TIMES=1 /tmp/indexed-rows
SAANRU_UI_PLAY="$events" SAANRU_UI_TIMES=1 /tmp/rows
```

### Window work

`benchmarks/ui/bench.snru` is one program: a sidebar, a search field, and a table with 12 elements in each row. It has 1,100, 10,900
and 36,020 elements, all of them real, and once 1,000,000 rows in a `list`. Each case is counted and timed.

| Case | Counted | Limit | Measured |
|---|---|---|---|
| `view` runs, and nothing changed | 0 elements | 0.5 ms | 0.10 ms |
| the pointer enters another row | 0 runs, 10 changes, 0 laid out | 0.01 ms | 0.001 ms |
| one checkbox | 2 runs, 4 changes, 21 laid out | 0.5 ms | 0.34 ms |
| one character in the search field, the same rows | 2 runs, 1 change, 0 laid out | 0.5 ms | 0.21 ms |
| a row is added at the end, and goes | 2 runs, 15 changes, 28 laid out | 1 ms | 0.50 ms |
| a row in the middle goes, and comes | the same | 1 ms | 0.58 ms |
| all rows in another order | 1 run, 0 texts measured | 1 ms | 0.34 ms |
| another page instead of the table, and back | all of both pages laid out | 20 ms | 10.5 ms |
| the window gets wider | 0 runs | 5 ms | 2.2 ms |
| a `list` of 1,000,000 rows instead of an empty page, and back | 457 changes | 1 ms | 0.06 ms |
| it is scrolled by 100 rows, one after the other | 26 runs | 10 ms | 0.29 ms |

A new window with 36,020 elements takes 15 ms. To measure: `saanru build benchmarks/ui/bench.snru -o /tmp/b && /tmp/b time`.

- **The counts are tests.** They are the same on every machine, so `tests/run.sh` checks them. They catch what
  matters: work for everything after a change of one thing.
- **The times are limits for an Apple M5 Pro**, the median of 15 runs, without shaping and drawing. They are checked by
  hand, since CI has no machine of its own for this.
- Memory: 38 MB for 36,020 elements with their model, about 1,000 bytes for each. The aim is below 500, without texts, and is not met.
- Step 3 adds the case that decides: 120 Hz without a missed frame.

**When comparing is not enough.** If one run of `view` over 33,000 real elements takes more than 0.5 ms, the reads and writes of
`derive.rs` are used for blocks as well: a component whose arguments cannot have changed does not run. If it takes less, that is not
built, because each skip is something that can be wrong. **It takes 0.10 ms, so it is not built.**

## Correctness

| Test | What it finds |
|---|---|
| `tests/pass/ui_*.snru`, in both backends and after `fmt` | the language, events, rows, errors |
| `tests/ui_fuzz.py`: random views, models and events. The script works out each window by itself | wrong updates and events, also those that a new window has too |
| the same with `derive`, copies of `Vec`s that share elements, and tasks | derived values that were wrongly skipped |
| `SAANRU_WILD_GUESSES`, which then leaves out writes on purpose | that the two tests above would notice |
| `tests/ui/css_compare.py`: random trees, with the test font, laid out by Saanru and by a browser | layout: each edge within 1/64 of a pixel for each level of nesting |
| `tests/ui/picture_compare.py`, `film_compare.py`: what a window shows and what a browser shows | gradients, backgrounds, shapes, blend modes, 3D and pictures that move |
| `tests/fail/ui_*.snru` | each error in this design, with a message in words of the program |
| `tests/sanitize_check.sh`, `tests/leak_check.sh`, `tests/fault_test.py` on a program with a window | nodes and blocks that are used after they are gone, or never go |

## Order of work

| | Part | Done when |
|---|---|---|
| 1.1 | `ui { }`, `Frame`, all elements but `grid`, `stack`, `scroll` and `list`, components, `test` | done: the program above without its classes is `tests/pass/ui_tasks.snru` |
| 1.2 | `view` without effects, `on_key`, two rows with one key, random whole programs | done: `tests/ui_fuzz.py`, `tests/fail/ui_*` |
| 1.3 | Layout | done: `css_compare.py` finds fewer than 1 in 1,000 trees that differ from Chrome, see [Layout](#layout) |
| 1.4 | Properties, CSS, tables of styles | done: `class_compare.py`, random classes of Tailwind in random states, finds fewer than 1 in 200 trees that differ from Chrome |
| 1.5 | `saanru ui css`, editor, docs | done: `class_compare.py --page`, a page of 62 elements, looks as in Chrome in 80 of 80 windows: 8 widths, light and dark, 5 states |
| 2.1 | The benchmark and its counts, with comparing everywhere | done: comparing is enough, see [Benchmarks](#benchmarks) |
| 2.2 | `derive`, `saanru ui`, the random tests; after step 3, since `run_derived` needs the loop of a window | wrong masks made on purpose are found |
| 2.3 | `list`, blocks used again, memory | done: all limits in the table hold, but not that for memory |

1.1 is complete from the parser to a test in both backends. Everything after it adds to that. One run of its `view`
over 33,002 nodes, 3,000 rows as in the table at the top, takes 105 µs on the same machine.

## Not in steps 1 and 2

- Menus, dragging, text with several styles, right-to-left text.
- State that belongs to a component, such as whether a menu is open. Until step 4 it is in the model.
- Themes that a user chooses while the program runs, other than light and dark.
- Windows, since `saanru build` does not work there.

## Decisions and their reasons

| Decision | Instead of | Because |
|---|---|---|
| `ui { }` in `.snru` files | a language of its own, as Slint has | types, contracts, tests and the editor are there already |
| Rewritten before types are known | code in both backends | both run the same code; the kernel does not change |
| Compare every property | signals, or exact masks for each one | 85 µs for 33,000 elements, and nothing to get wrong |
| Skip derived values only | a memo written by hand | they can cost more than all the rest, and the compiler can say when |
| Messages when asked for | a closure for each element | Saanru does not let a borrow stay in a closure that is stored, and rows need no memory for it |
| `name = value` | `name: value` | named arguments are written like this already |
| Layout in Saanru with whole numbers | Yoga, Taffy or Clay | the interpreter needs it too, and places are the same everywhere |
| Rules of CSS for layout | rules of our own | people and agents know them, and a browser can check them |
| Unsupported CSS is an error | leaving it out | a page that looks wrong without a message costs hours |
