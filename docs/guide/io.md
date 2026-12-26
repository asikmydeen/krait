# Input, files, processes, time

These need no `mod std;`, except `lines`, `split` and `std::fs`.

```krait
mod std;

fn main() -> i64 {
    if arg_count() < 2 {
        println("usage: krait run f.kr -- FILE");
        return 1;                                    // the exit status
    }
    let path = arg(1);
    if !file_exists(path) {
        println("no such file:", path);
        return 1;
    }
    let mut longest = 0;
    for line in file_read(path).lines() {
        longest = max(longest, line.len());
    }
    if !file_write("/tmp/longest.txt", format("{}\n", [int_to_str(longest)])) { return 1; }
    0
}
```

    println(values, ...)            with spaces between, and a line break
    print(values, ...)              without the line break
    stdin_read_all() -> String      `stdin_read_all().lines()` for each line
    read_line() -> String           without its "\n"; "" for a blank line and at the end
    arg_count() -> i64              arg(i: i64) -> str; arg(0) is the program
    env(name: str) -> String        "" when it is not set

    file_read(path: str) -> String  stops the program when it cannot be read
    file_read(path: str, from: i64, size: i64, end = "\n") -> String    a piece, up to `end`;
        the next one is at `from + piece.len()`, "" at the end
    file_write(path: str, text: str) -> bool      replaces the file
    file_append(path: str, text: str) -> bool
    file_exists(path: str) is_file(path: str) is_dir(path: str) -> bool
    file_size(path: str) -> i64     remove_file(path: str) create_dir(path: str) -> bool
    list_dir(path: str) -> String   sorted names, one per line
    std::fs::read_lines(path: str) -> Vec<String>
    std::fs::write_lines(path: str, lines: &Vec<String>) -> bool

    exec(command: str) -> String    what `sh -c` prints
    exec_status(command: str) -> i64
    monotonic_ms() -> i64           clock_ms() -> i64, since 1970
    sleep_ms(ms: i64)               rand_i64(low: i64, high: i64) -> i64, without high

- `fn main() -> Result<(), String>` prints an `Err` to stderr and exits with 1.
- Only run-time errors go to stderr too.
- A thread, `let t = spawn(|| { ... }); join(t);`, takes what it uses. Lend it that in a
  block: `{ let r = &mut sum; let t = spawn(|| { r = 42; }); join(t); }`, then read `sum`.
  What it only reads: `let r = &text;`.
- JSON, CSV, options such as `--verbose`, SQLite: `krait guide registry`.
- Python and Node as processes: `std::py::run(code: str) -> String`, `std::node::run`.
