# Packages of Saanru

JSON, CSV, options on the command line, dates and SQLite are packages. In a project (`saanru new demo`):

    saanru install json csv args dates sqlite        `saanru search` lists all there are

Then `mod json;` next to `mod std;`. Each package has a page with all it can do:
`.saanru/packages/json-*/README.md`.

```saanru
mod std;
mod args;
mod csv;
mod dates;
mod json;
mod sqlite;
use std::result::Result;

fn main() -> Result<(), String> {
    let cli = args::command("shop", "Adds up what is sold")
        .option("n", "least", "N", "how many at least").default("2")
        .flag("v", "verbose", "say more")
        .argument("FILE", "a CSV file");
    let given = cli.parse()?;
    if given.has("help") { println(cli.help()); return Result::Ok(()); }
    let least = given.get_int("least")?;

    let db = sqlite::open("shop.db")?;                   // or ":memory:"
    db.run("create table if not exists sold(name text, day text, n integer)")?;
    let add = db.prepare("insert into sold values (?, ?, ?)")?;
    let sold = csv::table(file_read(given.get_text("FILE")?))?;
    for i in 0..sold.len() {
        let date = dates::parse(sold.get(i, "day"))?;    // "2026-01-31"
        add.bind_text(1, sold.get(i, "name"));
        add.bind_text(2, date.add_months(1).to_text());
        add.bind_int(3, sold.get(i, "n").to_int());
        add.run()?;
    }

    let mut out = json::object().with("until", json::text(dates::now().to_text()));
    let all = db.prepare("select name, sum(n) as n from sold group by name having sum(n) >= ?")?;
    all.bind_int(1, least);
    while all.next()? { out = out.with(all.get_text("name")?, json::Value::Int(all.get_int("n")?)); }
    println(out.to_text());

    let order = json::parse("{\"id\": 7, \"items\": [{\"price\": 5}]}")?;
    for item in order.get_list("items")? {               // `get_int`, `get_text`: has to be there
        println(item.get_int("price")?, item.get("count").as_int().unwrap_or(1));
    }
    Result::Ok(())
}
```

- `json::Value` is `Null`, `Bool`, `Int`, `Float`, `Text`, `List` or `Object`: use `match`.
- A CSV file of any size, row by row and faster: `let mut r = csv::open(path)?;`,
  `let n = r.column("n")?;`, `while r.read()? { sum += r.int_at(n)?; }`, `r.at(i)` for text.
- For unique names use `json::parse_strict(text)`.
- Large JSON into structs: `json::reader(text)`, `json::writer()`.
- Your own package: `src/lib.snru`, then `saanru publish`. See `docs/PACKAGES.md`.
