# sqlite

[SQLite](https://sqlite.org) databases, in a file or in memory: prepared statements, columns by name and type,
and transactions. Handles close by themselves, and a wrong type is an error, not a 0.

```sh
krait install sqlite
```

It uses the library of the system. macOS has it. On Debian and Ubuntu install `libsqlite3-dev`, on Fedora
`sqlite-devel`. It needs native code, so `krait run --interp` cannot run it.

```krait
// A table with a few items, prepared statements and a transaction.
mod std;
mod sqlite;
use std::result::Result;

fn main() -> Result<(), String> {
    let db = sqlite::open(":memory:")?;                 // or `sqlite::open("shop.db")`
    db.run("create table items(id integer primary key, name text unique, price integer)")?;

    let add = db.prepare("insert into items(name, price) values (?, ?)")?;
    for name in "Tea Milk Coffee".split(" ") {
        add.bind_text(1, name);
        add.bind_int(2, name.len() * 100);
        add.run()?;
    }
    println(db.last_id(), db.changes());

    let cheap = db.prepare("select id, name, price from items where price < ? order by name")?;
    cheap.bind_int(1, 500);
    while cheap.next()? { println(cheap.get_int("id")?, cheap.get_text("name")?, cheap.get_int("price")?); }

    // Both statements, or none of them. A closure takes what it uses, so lend it the database.
    let d = &db;
    let moved = db.transaction(|| -> Result<(), String> {
        d.run("update items set price = price - 50 where name = 'Tea'")?;
        d.run("insert into items(name) values ('Milk')")
    });
    println(moved);
    let tea = db.prepare("select price from items where name = 'Tea'")?;
    tea.next()?;
    println(tea.get_int("price")?);
    Result::Ok(())
}
```

```text
3 1
2 Milk 400
1 Tea 300
std::result::Result<(), String>::Err(UNIQUE constraint failed: items.name)
300
```

## Databases

`sqlite::open(path: str) -> Result<Database, String>` opens a file, and makes it if there is none.
`":memory:"` is a database in memory. `sqlite::open_read_only(path)` opens one that is there, and that the
program cannot change.

| Method of `Database` | Does |
|---|---|
| `run(sql: str) -> Result<(), String>` | runs one or several statements without values |
| `prepare(sql: str) -> Result<Statement, String>` | compiles one statement, with a `?` for each value |
| `transaction(work: fn() -> Result<T, String>) -> Result<T, String>` | keeps all changes of `work`, or none if it gives an error |
| `last_id() -> i64` | the number of the row that the last `insert` made |
| `changes() -> i64` | how many rows the last `insert`, `update` or `delete` changed |
| `clone() -> Database` | the same database, for a closure or a task that keeps it |

## Statements

| Method of `Statement` | Does |
|---|---|
| `bind_int(i, value)`, `bind_float`, `bind_text`, `bind_blob`, `bind_null` | gives the `?` number `i` a value, from 1. It stays until it gets another one |
| `bind(i, &value)` | the same with a `sqlite::Value` |
| `parameter(name: str) -> i64` | the number of a value with a name, for SQL with `:price` in place of `?` |
| `run() -> Result<(), String>` | runs a statement that gives no rows |
| `next() -> Result<bool, String>` | goes to the next row. It is `false` after the last one, and then begins again |
| `reset()` | stops before the last row. The next `next` begins again |

Never write a value that comes from somebody else into the SQL. With `?` it stays a value, whatever is in
it.

After `next` gave `true`, these read the row. A column has the name that the SQL gives it:
`select count(*) as n`.

| Method of `Statement` | Gives |
|---|---|
| `get_int(name: str) -> Result<i64, String>`, `get_float`, `get_text`, `get_blob` | the value. An error says that there is no such column, or that it has another type or is NULL |
| `get(name) -> Value`, `at(i: i64) -> Value` | the value of any type, by name or by number, from 0. Without such a column the program stops |
| `names() -> Vec<String>` | the names of the columns |

A `sqlite::Value` is `Null`, `Int(i64)`, `Float(f64)`, `Text(String)` or `Blob(Vec<u8>)`. It has `is_null()`,
`as_int() -> Maybe<i64>`, `as_float`, `as_text` and `as_blob`. For a column that can be NULL:
`items.get("price").as_int().unwrap_or(0)`.

## With `json`

The rows of any query as JSON, with the package `json`:

```krait
mod std;
mod sqlite;
mod json;
use std::result::Result;
use std::vec::Vec;

fn rows(q: &sqlite::Statement) -> Result<json::Value, String> {
    let names = q.names();
    let mut all = Vec::new();
    while q.next()? {
        let mut row = json::object();
        for i in 0..names.len() {
            row = row.with(names[i], match q.at(i) {
                sqlite::Value::Int(n) => json::Value::Int(n),
                sqlite::Value::Float(x) => json::Value::Float(x),
                sqlite::Value::Text(s) => json::Value::Text(s),
                _ => json::Value::Null,
            });
        }
        all.push(row);
    }
    Result::Ok(json::Value::List(all))
}

fn main() -> Result<(), String> {
    let db = sqlite::open(":memory:")?;
    println(rows(&db.prepare("select 1 as id, 'Tea' as name, null as note")?)?.to_text());
    Result::Ok(())
}
```

```text
[{"id":1,"name":"Tea","note":null}]
```

## In a web server

Each handler keeps a copy made with `clone`. All of them are one connection.

```krait
mod std;
mod sqlite;
use sqlite::Database;
use std::http::{Request, Response, Router};
use std::result::Result;

fn visit(db: &Database) -> Result<i64, String> {
    db.run("update visits set n = n + 1")?;
    let q = db.prepare("select n from visits")?;
    q.next()?;
    q.get_int("n")
}

fn main() -> Result<(), String> {
    let db = sqlite::open("visits.db")?;
    db.run("create table if not exists visits(n); insert into visits select 0 where not exists (select 1 from visits)")?;
    let mut app = Router::new();
    let mine = db.clone();
    app.get("/", |r: &Request| -> Response {
        match visit(&mine) {
            Result::Ok(n) => Response::text(int_to_str(n)),
            Result::Err(e) => Response::text(e).with_status(500),
        }
    });
    std::http::serve("127.0.0.1:8080", app.handler())
}
```

A server with `workers(n)` has several processes, and SQLite does not allow that one goes on with what
another one opened. It is an error here. Let each worker open the file when it first needs it:

```krait
// fragment
fn database(kept: &Shared<Maybe<Database>>) -> Result<Database, String> {
    if let Maybe::Yes(db) = kept.get() { return Result::Ok(db); }
    let db = sqlite::open("visits.db")?;
    kept.set(Maybe::Yes(db.clone()));
    Result::Ok(db)
}
```

In `main`, `let kept: Shared<Maybe<Database>> = Shared::new(Maybe::No);` with `use std::task::Shared;`, and
in a handler `database(&kept)?`.

## Good to know

- Many changes are much faster in one `transaction`, because SQLite waits for the disk once and not
  each time.
- When another process writes, a statement waits up to 5 seconds, and then gives the error
  `database is locked`. `db.run("pragma busy_timeout = 100")` changes that, and
  `db.run("pragma journal_mode = wal")` lets others read while one writes.
- SQLite checks foreign keys only after `db.run("pragma foreign_keys = on")`.
- There is no `bool` in SQLite. Use 0 and 1.
- `get_int` also takes a `Float` such as `3.0`, up to 2^53. A text that is not UTF-8 comes as a `Blob`.
- A statement can outlive its `Database`. The file is closed when the last of them is gone.
- A call waits until SQLite is done, and other tasks of `std::task` wait too. Do not wait for something
  else inside a `transaction`: what other tasks write meanwhile would be part of it.

## Not covered

- Functions in Krait that SQL can call, extensions, backup, and reading a blob in pieces.
- Another thread cannot use a `Database`. Open the file again there.
- The numbers of SQLite's errors. A `Result` has only the text.

## Speed

Writing 500,000 rows into a table in memory, and reading 495,000 of them by name:

| | | Time | Memory |
|---|---|---:|---:|
| Krait | this package, 0.1.2, with Krait 0.2.1 | 166 ms | 19 MB |
| Rust | `rusqlite` 0.37.0 | 205 ms | 19 MB |
| Node.js | `node:sqlite` 24.22 | 424 ms | 117 MB |
| Python | `sqlite3` of Python 3.12 | 427 ms | 37 MB |

Krait and Rust use the SQLite of the system here, and Node.js and Python versions of their own.

These are whole programs, with their start: the median of 11 runs, and the most memory they had, on an
Apple M5 Pro. They are in
[benchmarks/packages](https://github.com/asikmydeen/krait/tree/main/benchmarks/packages), and
`python3 benchmarks/packages/bench.py sqlite` runs them again.

## Tests

`krait test tests/sqlite_test.kr`, in the folder of the package. 0.1.1 was tested on macOS and on Ubuntu 26.04,
with clang and gcc.

## Versions

- 0.1.2: the same code, with the numbers of Krait 0.2.1 under [Speed](#speed).
- 0.1.1: the same code, with the numbers under [Speed](#speed).
- 0.1.0: the first one.
