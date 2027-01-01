# csv

Reads and writes CSV as RFC 4180 describes it: tables with named columns, or rows without names. It
is plain Saanru, and works in `saanru run --interp` too.

```sh
saanru install csv
```

```saanru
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

```saanru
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

## Historical measurements

Krait benchmarks for csv 0.1.4 are preserved with the original results and reproduction commands. [Krait measurements](../../../registry/csv/0.1.4/README.md#speed)

## Tests

`saanru test tests/csv_test.snru`, in the folder of the package.

## Versions

0.2.0 is the first Saanru release. It comes from Krait package 0.1.4. [Krait version history](../../../registry/csv/0.1.4/README.md#versions)
