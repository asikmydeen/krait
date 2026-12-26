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
use std::result::{Maybe, Result};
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

    // Row by row, for a large text without names for its columns.
    let mut fields = 0;
    let mut r = csv::reader(str_from("1,2\n3,\"4\n5\"\n"));
    while let Maybe::Yes(row) = r.next()? { fields += row.len(); }
    println(fields);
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
4
```

## Reading

| Function | Gives |
|---|---|
| `csv::table(text: str) -> Result<Table, String>` | a table. The first row has the names of its columns, and all rows have to be as long as that one |
| `csv::parse(text: str) -> Result<Vec<Vec<String>>, String>` | all rows, also of different lengths |
| `csv::reader(text: String) -> Reader` | one row after the other, with `r.next() -> Result<Maybe<Vec<String>>, String>`. `r.line()` is the line where the last one began |

Each has a second one that takes the character between the fields: `table_with(text, ";")`,
`parse_with(text, "\t")`, `reader_with(text, "|")`.

An error begins with the line: `line 7: this row has 3 fields, and the first one 4`.

A `Table` has `names: Vec<String>` and `rows: Vec<Vec<String>>`, and these methods:

| Method | Gives |
|---|---|
| `len() -> i64` | the number of rows, without the names |
| `get(i: i64, name: str) -> String` | a field. Without such a row or column the program stops |
| `column(name: str) -> Result<i64, String>` | where a column is, for `row[age]` |

Fields are text. `to_int()`, `try_to_int()`, `to_float()` and `try_to_float()` make numbers of them.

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

- Files that do not fit in memory: also the `Reader` has the whole text.
- Finding out what stands between the fields, comments, and other characters for quotes.
- A field that begins with `=` can be a formula for a spreadsheet. It is written as it is.

## Speed

Reading a million rows (37 MB) one after the other, and writing three columns of half of them:

| | | Time | Memory |
|---|---|---:|---:|
| Krait | this package, 0.1.1 | 279 ms | 106 MB |
| Rust | `csv` 1.4.0 | 85.4 ms | 2 MB |
| Node.js | `papaparse` 5.7.2 | 535 ms | 793 MB |
| Python | `csv` of Python 3.12 | 450 ms | 16 MB |

The crate `csv` reads the file in pieces, and puts all fields of a row in one place. Here the file is one text
in memory, and each field one of its own.

These are whole programs, with their start: the median of 11 runs, and the most memory they had, on an
Apple M5 Pro. They are in
[benchmarks/packages](https://github.com/asikmydeen/krait/tree/main/benchmarks/packages), and
`python3 benchmarks/packages/bench.py csv` runs them again.

## Tests

`krait test tests/csv_test.kr`, in the folder of the package. 0.1.1 was also compared with the module `csv` of
Python 3.12, on 30,000 random files and in both directions.

## Versions

- 0.1.1: the program under [Speed](#speed) takes 20% less time.
- 0.1.0: the first one.
