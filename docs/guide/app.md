# What an app keeps and gets: files, settings, the system

```krait
mod std;
use std::result::Result;

fn main() -> Result<(), String> {
    let mut s = std::settings::open("Notes");
    let volume = s.get_int("volume").unwrap_or(80);
    s.set_int("volume", min(volume + 5, 100));
    s.save()?;                                          // all or nothing, for the user only
    let covers = std::path::join(std::dirs::cache("Notes")?, "covers");
    std::fs::create_dirs(covers)?;
    std::fs::replace(std::path::join(covers, "a.txt"), "text")?;
    Result::Ok(())
}
```

Settings are one JSON file, in a page `localStorage`. `s.problem` says why it was not read.

    get(name: str) -> Maybe<String>     get_int get_float get_bool get_list, a `Vec<String>`
    set(name: str, text: str)           set_int set_float set_bool, set_list(name, &list)
    remove(name: str)                   save() -> Result<(), String>

`std::dirs`, each a `Result<String, String>`. The first three make the folder:

    data(app: str)      cache(app: str)     config(app: str)
    music()             downloads()

`std::fs`, where not said a `Result<(), String>`:

    replace(path: str, bytes: str)      the old or the new file, whatever ends the program
    replace_private(path, bytes)        copy(from: str, to: str)    rename(from: str, to: str)
    create_dirs(path: str)              create_private_dirs(path)
    read(path: str) -> Result<String, String>       modified(path: str) -> i64, ms or -1
    watch(folder: str) -> Result<Watcher, String>   `w.next().await` is a `std::fs::Change`:
                                        Created Modified Removed Reread(path), Ended(why)

`let p = std::ui::picture(bytes)`, from a PNG, a JPEG or the like:

    p.size() -> (i64, i64)      p.resized(300, 0) -> Result<Picture, String>
    p.to_png() -> Result<String, String>            p.to_jpeg(quality), the same

Files dropped on any element: `column(class = "zone", on_drop = Msg::Added)` for a variant
`Added(Vec<String>)`. CSS: `.zone:drop-target { .. }`.

`std::ui::app`, the first two before `run_with`:

    on_open(&inbox, |what: Vec<String>| -> Msg { Msg::Added(what) })    "Open with", links
    on_reopen(&inbox, || -> Msg { Msg::Again })     to_front(&inbox)    quit(&inbox)
    notify(&inbox, title, text) -> bool             badge(&inbox, n) -> bool

`tray("Name", icon = "music") { item("Quit", on_click = Msg::Quit) }`, outermost in `view`:
an icon beside the clock. `krait bundle` makes the app.
