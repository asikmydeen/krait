# Windows and pages: `ui { }`

```saanru
mod std;
use std::result::Result;
use std::ui::{Inbox, Ui};
use std::vec::Vec;

struct Model { draft: String, items: Vec<String>, news: String }
enum Msg { Draft(String), Add, Remove(i64), Load, Loaded(Result<String, String>) }

async fn load() -> Result<String, String> { Result::Ok(std::http::get("https://example.com")?.body()) }

fn update(m: &mut Model, msg: Msg, inbox: &Inbox<Msg>) { // changes the model
    match msg {
        Msg::Draft(s) => { m.draft = s; }
        Msg::Add => { m.items.push(m.draft.clone()); m.draft = str_new(); }
        Msg::Remove(i) => { m.items.remove(i); }
        Msg::Load => { inbox.send_later(async { Msg::Loaded(load().await) }); }
        Msg::Loaded(r) => { m.news = r.unwrap_or(str_new()); }
    }
}

fn view(m: &Model) -> Ui<Msg> { // only computes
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

fn test_add() { // `saanru test`
    let mut w = std::ui::test::open_with(empty(), Inbox::new(), update, view);
    w.type_into("Item", "tea");
    w.click("Add");
    assert(w.has_text("tea") && w.value("Item") == "", "tea");
}
```

- Elements: `column row grid stack scroll list text button input textarea checkbox select image icon
  dialog window menu item slider progress tabs tab`. `list`: one `for`, `row_height` (px or fn) or `row_index` (`rows::Index`). `canvas(height = 9, draw = |c: &mut Canvas| { c.rect(0, 0, 9, 9, "red"); })`.
- All: `tip on_key on_drop on_pointer on_hover on_focus on_scroll on_frame`. `inbox`: `every(ms, || -> Msg {..})`, `copy`, `paste`.
- CSS with `_`: `padding = "8px"`. `class = "p-4"`: CSS files or
  Tailwind in `saanru.toml`: `[ui]`, `styles = ["app.css"]`.
- Page: `saanru build f.snru --target web -o out`, with `WASI_SDK_PATH`.
  iPhone (Xcode): `saanru run f.snru --target ios-simulator`.
- Every size: `flex_wrap = "wrap"`, `saanru sizes f.snru`.
- `spawn` C that blocks (guide `async`).
