# Input, files, processes, time

A `Reader` goes through a file or stdin of any size, and has one piece of it in memory. It,
`std::fs`, `lines` and `split` need `mod std;`.

```krait
mod std;
use std::io::Reader;
use std::result::{Maybe, Result};

fn main() -> Result<(), String> {        // an `Err` goes to stderr, with exit status 1
    let input = if arg_count() > 1 { Reader::open(arg(1))? } else { Reader::stdin() };
    let mut longest = 0;
    while let Maybe::Yes(line) = input.line()? {
        longest = max(longest, line.len());
    }
    println(longest);
    Result::Ok(())
}
```

    line() -> Result<Maybe<String>, String>
        without its `\n` or `\r\n`. `Yes("")` is a blank line, `No` the end, `Err` why it failed
    chunk(most: i64) -> Result<Maybe<String>, String>
        the next bytes, in whole characters, for lines that may not fit into memory

What is printed can be read before the program waits for input.

All of it at once, for a whole document:

    stdin_read_all() -> String
    file_read(path: str) -> String  stops the program when it cannot be read
    file_read(path: str, from: i64, size: i64, end = "\n") -> String    a piece, up to `end`;
        the next one is at `from + piece.len()`, "" at the end
    std::fs::read_lines(path: str) -> Vec<String>

The rest:

    println(values, ...)            print(values, ...), without the line break
    read_line() -> String           an answer; "" at the end too
    arg_count() -> i64              arg(i: i64) -> str; arg(0) is the program
    env(name: str) -> String        "" when it is not set
    file_write(path: str, text: str) -> bool      replaces the file; file_append adds to it
    std::fs::write_lines(path: str, lines: &Vec<String>) -> bool
    file_exists(path: str) is_file(path: str) is_dir(path: str) -> bool
    file_size(path: str) -> i64     remove_file(path: str) create_dir(path: str) -> bool
    list_dir(path: str) -> String   sorted names, one per line
    exec(command: str) -> String    what `sh -c` prints; exec_status(command) -> i64
    monotonic_ms() -> i64           clock_ms() -> i64, since 1970
    sleep_ms(ms: i64)               rand_i64(low: i64, high: i64) -> i64, below high

- A thread takes what it uses. To lend it a value:
  `{ let r = &mut sum; let t = spawn(|| { r = 42; }); join(t); }`. For reads, use `&text`.
- To inject a clock or a text store: `std::services::{Clock, TextFiles}`.
- JSON, CSV, options such as `--verbose`, SQLite: `krait guide registry`.
