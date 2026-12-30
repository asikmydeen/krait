# Windows and pages: `ui { }`

```krait
mod std;
use std::result::Result;
use std::ui::{Inbox, Ui};
use std::vec::Vec;

struct Model { draft: String, items: Vec<String>, news: String }
enum Msg { Draft(String), Add, Remove(i64), Load, Loaded(Result<String, String>) }

async fn load() -> Result<String, String> { Result::Ok(std::http::get("https://example.com")?.body()) }

fn update(m: &mut Model, msg: Msg, inbox: &Inbox<Msg>) { // only this changes the model
    match msg {
        Msg::Draft(s) => { m.draft = s; }
        Msg::Add => { m.items.push(m.draft.clone()); m.draft = str_new(); }
        Msg::Remove(i) => { m.items.remove(i); }
        Msg::Load => { inbox.send_later(async { Msg::Loaded(load().await) }); }
        Msg::Loaded(r) => { m.news = r.unwrap_or(str_new()); }
    }
}

fn view(m: &Model) -> Ui<Msg> { // only computes: no files, clock
    ui {
        row(gap = 8) {
            input(label = "Item", value = m.draft, on_input = Msg::Draft, on_submit = Msg::Add, flex_grow = 1.0)
            button(on_click = Msg::Add, disabled = m.draft == "") { text("Add") }
        }
        for i in 0..m.items.len() key m.items[i] {
            row { text(m.items[i]) button(label = "Remove", on_click = Msg::Remove(i)) { icon("trash") } }
        }
        if m.news != "" { text(m.news) }
    }
}

fn empty() -> Model { Model { draft: str_new(), items: Vec::new(), news: str_new() } }
fn main() { std::ui::run_with("Shopping", empty(), Inbox::new(), update, view); }

fn test_add() { // `krait test f.kr`: no screen
    let mut w = std::ui::test::open_with(empty(), Inbox::new(), update, view);
    w.type_into("Item", "tea");
    w.click("Add");
    assert(w.has_text("tea") && w.value("Item") == "", "tea");
}
```

- Elements: `column row grid stack scroll list text button input textarea checkbox select image icon
  dialog window menu item slider progress tabs tab`. `list(height = 300, row_height = 24)`, or
  `row_height = |i: i64| -> i64 {..}`, and a `for`: a million rows.
  `canvas(height = 9, draw = |c: &mut Canvas| { c.rect(0, 0, 9, 9, "red"); })`.
- All have `tip`, `on_key on_drop on_pointer on_hover on_focus on_scroll on_frame`. `inbox` has `every(ms, || -> Msg {..})`, `copy`, `paste`.
- CSS properties with `_`: `padding = "8px"`. `class = "p-4"` is from CSS files (with
  `@font-face`) or Tailwind in `krait.toml`: `[ui]`, `styles = ["app.css"]`.
- A page: `krait build f.kr --target web -o out` (needs `WASI_SDK_PATH`).
- A blocking C call stops the window: `spawn` it, `t.await` (guide `async`). More: `docs/STDLIB.md`.
