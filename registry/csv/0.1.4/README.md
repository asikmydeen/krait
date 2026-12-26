# csv

Reads and writes CSV as RFC 4180 describes it: tables with named columns, or rows without names. It
is plain Krait, and works in `krait run --interp` too.

```sh
krait install csv
```

```krait
// Reads a table, and writes some of its rows as another one.
mod std;
mod csv;
use std::result::Result;
use std::vec::Vec;

fn main() -> Result<(), String> {
    let text = "name,city,age\n\"Lovelace, Ada\",London,36\nAlan,Wilmslow,41\nGrace,\"New York\",85\n";    // or `file_read("people.csv")`
    let people = csv::table(text)?;
    for i in 0..people.len() { println(people.get(i, "name"), "from", people.get(i, "city")); }

    let age = people.column("age")?;
    let mut old = Vec::new();
    for row in &people.rows {
        if row[age].to_int() > 40 { old.push(row); }
    }
    print(csv::Table { names: people.names, rows: old }.to_text_with(";"));
    Result::Ok(())
}
```

```text
Lovelace, Ada from London
Alan from Wilmslow
Grace from New York
name;city;age
Alan;Wilmslow;41
Grace;New York;85
```

## Reading all of it

| Function | Gives |
|---|---|
| `csv::table(text: str) -> Result<Table, String>` | a table. The first row has the names of its columns, and all rows have to be as long as that one |
| `csv::parse(text: str) -> Result<Vec<Vec<String>>, String>` | all rows, also of different lengths |

A `Table` has `names: Vec<String>` and `rows: Vec<Vec<String>>`, and these methods:

| Method | Gives |
|---|---|
| `len() -> i64` | the number of rows, without the names |
| `get(i: i64, name: str) -> String` | a field. Without such a row or column the program stops |
| `column(name: str) -> Result<i64, String>` | where a column is, for `row[age]` |

Fields are text. `to_int()`, `try_to_int()`, `to_float()` and `try_to_float()` make numbers of them.

## Reading row by row

This is faster, and needs 2 MB for a file of any size:

```krait
// Goes through a file of any size, with one row in memory at a time.
mod std;
mod csv;
use std::result::Result;

fn main() -> Result<(), String> {
    file_write("/tmp/people.csv", "name,city,age\n\"Lovelace, Ada\",London,36\nAlan,Wilmslow,41\nGrace,\"New York\",85\n");

    let mut r = csv::open("/tmp/people.csv")?;
    let age = r.column("age")?;
    let some = r.columns("city,name")?;
    let mut sum = 0;
    while r.read()? {
        let years = r.int_at(age)?;
        sum += years;
        if years > 40 { println(r.line_of(&some)); }
    }
    println("all of them:", sum);
    Result::Ok(())
}
```

```text
Wilmslow,Alan
"New York",Grace
all of them: 162
```

`csv::open(path: str) -> Result<Reader, String>` reads a file in pieces, and `csv::reader(text: String) -> Reader` a
text. A `Reader` has one row at a time:

| Method | What it does |
|---|---|
| `read() -> Result<bool, String>` | goes to the next row, and gives `false` after the last one |
| `at(i: i64) -> String` | field `i` of the row. Without such a field the program stops |
| `int_at(i)`, `float_at(i)` | the same as a number: `Result<i64, String>`, `Result<f64, String>`. Spaces around it do not matter |
| `row() -> Vec<String>` | all its fields |
| `len() -> i64` | how many there are |
| `line() -> i64` | the line where the row began |
| `line_of(&columns) -> String` | some of its fields as a line of CSV, with the quotes that they have in the file |
| `next() -> Result<Maybe<Vec<String>>, String>` | `read` and `row` in one |

If the first row has names for the columns, ask for them before the first `read`. From then on each row has to be
as long as that one:

| Method | Gives |
|---|---|
| `column(name: str) -> Result<i64, String>` | where a column is, for `at` |
| `columns(names: str) -> Result<Vec<i64>, String>` | where several are, for `line_of` |

After an error `read` gives `false`: mostly nobody can know where the next row begins.

## Errors and delimiters

An error begins with the line: `line 7: this row has 3 fields, and the first one 4`.

Each of the four functions has a second one that takes the character between the fields: `table_with(text, ";")`,
`parse_with(text, "\t")`, `open_with(path, "|")`, `reader_with(text, ";")`.

## Writing

| Function | Gives |
|---|---|
| `csv::to_text(rows: &Vec<Vec<String>>) -> String` | the rows, each with a line break after it |
| `table.to_text() -> String` | the same with the names before them |
| `csv::line(row: &Vec<String>) -> String` | one row without a line break: `println(csv::line(&row));` |

Here too `to_text_with(.., ";")` and `line_with(.., ";")` take another character. Only fields that
need quotes get them. What is written reads back as the same rows.

## Good to know

- A line ends with `\n`, `\r\n` or `\r`. Lines end with `\n` when they are written. Empty lines are left out.
- A field in quotes can have line breaks, and quotes that are doubled. Spaces belong to a field.
- The byte order mark that Excel writes at the start is left out.
- These are errors, because nobody can know what was meant: a quote inside a field without quotes,
  text after a closing quote, a quote that is never closed, and a row that is too short or too long
  for its table.
- A column whose name occurs twice can only be read by its number.
- Text that is not UTF-8 is an error. Convert such a file first:
  `iconv -f WINDOWS-1252 -t UTF-8 old.csv > new.csv`.

## Not covered

- A row that does not fit in memory.
- Finding out what stands between the fields, comments, and other characters for quotes.
- A field that begins with `=` can be a formula for a spreadsheet. It is written as it is.

## Speed

Reading a million rows (37 MB) one after the other, and writing three columns of half of them:

| | | Time | Memory |
|---|---|---:|---:|
| Krait | this package, 0.1.4 | 54.1 ms | 2 MB |
| Krait | this package, with `at` and `csv::line` | 74.7 ms | 2 MB |
| Rust | `csv` 1.4.0 | 81.4 ms | 2 MB |
| Node.js | `papaparse` 5.7.2 | 510 ms | 772 MB |
| Python | `csv` of Python 3.12 | 442 ms | 16 MB |

The first program copies its three fields as they are in the file, with `line_of`. The second one makes a text of
each.

These are whole programs, with their start: the median of 11 runs, and the most memory they had, on an
Apple M5 Pro. They are in
[benchmarks/packages](https://github.com/asikmydeen/krait/tree/main/benchmarks/packages), and
`python3 benchmarks/packages/bench.py csv` runs them again.

On Linux the first program takes 54% to 63% of the time of the one in Rust, and the second one 74% to 84%. These
are x86-64 processors of AMD (EPYC 7763, 9V45, 9V74) and Intel (Xeon 8573C, 6975P), with the GCC 15 of Ubuntu 26.04.
What the rows look like matters: with a text for each field, rows of 30 columns take a third of the time of Rust, and
rows in which every field is in quotes or has fewer than five characters between 96% and 111%.

## Tests

`krait test tests/csv_test.kr`, in the folder of the package. 0.1.2 was also compared with the module `csv` of
Python 3.12, on 30,000 random texts and in both directions, and the `Reader` with `csv::parse` on the same texts.
0.1.3 read 30,000 more as files, in pieces of 1 to 32,000 bytes, and found the same rows and errors as 0.1.2.
0.1.4 did the same with 600,000 texts as 0.1.3.

## Versions

- 0.1.4: on Linux the programs under [Speed](#speed) take 20% to 36% less time, and on macOS 5%. This is for Krait
  0.2.3; with 0.2.2 `krait install csv@0.1.3` gets the version before, which is faster there.
- 0.1.3: a `Reader` takes a third of the memory. This is for Krait 0.2.2; with 0.2.1 `krait install csv@0.1.2`
  gets the version before, which is faster there.
- 0.1.2: `csv::open`, and `read`, `at`, `int_at`, `float_at`, `row`, `len`, `column`, `columns` and `line_of` of a
  `Reader`. The program under [Speed](#speed) takes a quarter of the time. It needs Krait 0.2.1; with
  0.2.0 `krait install csv@0.1.1` gets the version before.
- 0.1.1: the program under [Speed](#speed) takes 20% less time.
- 0.1.0: the first one.
