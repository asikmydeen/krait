# What an app keeps and gets: folders, settings, files, pictures

```krait
mod std;
use std::result::Result;

fn main() -> Result<(), String> {
    let mut s = std::settings::open("Notes");           // no values the first time
    let volume = s.get_int("volume").unwrap_or(80);
    s.set_int("volume", min(volume + 5, 100));
    s.save()?;                                          // all of it or nothing, for the user only
    let covers = std::path::join(std::dirs::cache("Notes")?, "covers");
    std::fs::create_dirs(covers)?;
    std::fs::replace(std::path::join(covers, "a.txt"), "text")?;
    Result::Ok(())
}
```

Settings are one JSON file, and `localStorage` in a page. `s.problem` is not `""` when they could not be read.

    get(name: str) -> Maybe<String>     get_int get_float get_bool get_list, a `Vec<String>`
    set(name: str, text: str)           set_int set_float set_bool, set_list(name, &list)
    remove(name: str)                   save() -> Result<(), String>

`std::dirs`, each a `Result<String, String>`. The first three make the folder:

    data(app: str)      cache(app: str)     config(app: str)
    music()             downloads()

`std::fs`, where not said a `Result<(), String>` whose error has the reason:

    replace(path: str, bytes: str)      the old or the new file, whatever ends the program
    replace_private(path, bytes)        the same, and only the user can read it
    copy(from: str, to: str)            rename(from: str, to: str), files and folders
    create_dirs(path: str)              create_private_dirs(path)
    read(path: str) -> Result<String, String>       where `file_read` would stop the program
    modified(path: str) -> i64          as `clock_ms()` counts, -1 when it is not there

`let p = std::ui::picture(bytes)`, from a PNG, a JPEG or what else the system knows:

    p.size() -> (i64, i64)              p.to_png() -> Result<String, String>, the bytes
    p.resized(300, 0) -> Result<Picture, String>    0 keeps the shape; p.to_jpeg(quality)

Files that the user drops on any element: `column(class = "zone", on_drop = Msg::Added)` for a variant
`Added(Vec<String>)`. CSS: `.zone:drop-target { .. }`. Tests: `w.drop_on("label", &paths)`.
