# json

Reads and writes JSON, with lists and objects in each other. It is plain Krait, and works in
`krait run --interp` too.

```sh
krait install json
```

```krait
// Reads an order, works out what it costs, and writes it with the total.
mod std;
mod json;
use json::Value;
use std::result::Result;

fn cost(order: &Value) -> Result<i64, String> {
    let mut sum = 0;
    for item in order.get_list("items")? {
        // `get_int` is for what has to be there, `as_int` for what can be missing.
        sum += item.get_int("price")? * item.get("count").as_int().unwrap_or(1);
    }
    Result::Ok(sum)
}

fn main() -> Result<(), String> {
    let text = "{\"id\": 7, \"items\": [{\"name\": \"Tea\", \"price\": 1250, \"count\": 2}, {\"name\": \"Milk\", \"price\": 199}]}";
    let order = json::parse(text)?;
    println(order.get("items").at(0).get_text("name")?, order.get_int("id")?);
    println(order.with("total", Value::Int(cost(&order)?)).without("items").to_text());

    let coffee = json::object().with("name", json::text("Coffee")).with("price", Value::Float(9.5));
    println(coffee.pretty());

    println(cost(&json::parse("{\"items\": [{\"price\": \"12\"}]}")?));
    json::parse("{\"id\": 7,}")?;
    Result::Ok(())
}
```

```text
Tea 7
{"id":7,"total":2699}
{
  "name": "Coffee",
  "price": 9.5
}
std::result::Result<i64, String>::Err(`price` has to be a whole number, not a text)
error: line 1, column 10: nothing follows the last comma; remove it
```

## Reading

`json::parse(text: str) -> Result<Value, String>` reads one value. An error says what is wrong, and
in which line and column. By default a duplicate member takes the last value and
keeps the first member's position. `json::parse_strict(text)` rejects duplicate
decoded names in every object, including objects inside arrays. Both parsers
consume the complete document and reject trailing input.

A `Value` is `Null`, `Bool(bool)`, `Int(i64)`, `Float(f64)`, `Text(String)`, `List(Vec<Value>)` or
`Object(Vec<Member>)`, where a `json::Member` has a `name` and a `value`. Take it apart with `match`, or with
these:

| Method | Gives |
|---|---|
| `get_int(key: str) -> Result<i64, String>`, and `get_float`, `get_bool`, `get_text`, `get_list` | a member that has to be there. An error says that it is missing, or what it is instead |
| `get_object(key) -> Result<Value, String>` | the same for an object |
| `get(key) -> Value` | the member, or `Null` if there is none, also when this is no object. So `order.get("by").get("name")` always works |
| `at(i: i64) -> Value` | an element of a list, or `Null` |
| `as_int() -> Maybe<i64>`, and `as_float`, `as_bool`, `as_text`, `as_list` | the value, if it is of that type |
| `as_object() -> Maybe<Map<String, Value>>` | the members as a map |
| `is_null() -> bool`, `has(key) -> bool` | `has` is also true for a member that is `null` |
| `len() -> i64`, `keys() -> Vec<String>` | how many elements or members, and the names of the members |

For a streaming consumer, `json::reader_strict(text)` and
`json::open_strict(path)` also reject repeated decoded names. A reader retains
one set of names per open object until its closing brace. The default reader
exposes each member in source order. For a single document call `end()` after
consuming the value.

## Writing

| | |
|---|---|
| `value.to_text() -> String` | JSON in one line |
| `value.pretty() -> String` | JSON on several lines, with two spaces for each level |
| `json::object() -> Value` | an object without members |
| `value.with(key, value) -> Value`, `value.without(key) -> Value` | an object with one member more or less. For anything else than an object the program stops |
| `json::text(s) -> Value` | short for `Value::Text(str_from(s))` |
| `json::quote(s) -> String` | a text with its quotes, for JSON that you write by hand |

A list is `Value::List(items)`, where `items` is a `Vec<Value>`. `with` copies the other members each time.
For an object with hundreds of them, fill a `Vec<json::Member>` and make it a `Value::Object(members)`.

## Without a `Value`

A reader goes through a text or a file, and puts what you ask for where you want it. A writer builds up a
text. Neither makes a `Value`, so they need less time and memory, and a mistake is found where it is.

```krait
// Reads items into structs, and writes the expensive ones.
mod std;
mod json;
use json::Reader;
use std::result::{Maybe, Result};

struct Item { name: String, price: i64, note: Maybe<String> }

fn read_item(r: &mut Reader) -> Result<Item, String> {
    let mut item = Item { name: str_new(), price: 0, note: Maybe::No };
    r.object()?;
    while r.more()? {
        match r.name()? {
            "name" => { item.name = r.text()?; }
            "price" => { item.price = r.int()?; }
            "note" => { if !r.null() { item.note = Maybe::Yes(r.text()?); } }
            _ => { r.skip()?; }
        }
    }
    Result::Ok(item)
}

fn main() -> Result<(), String> {
    let text = "[{\"name\": \"Tea\", \"price\": 1250, \"note\": null}, {\"name\": \"Milk\", \"price\": 199, \"sizes\": [1, 2]}]";
    let mut r = json::reader(str_from(text));    // or `json::open("items.json")?`
    let mut w = json::writer();
    r.list()?;
    w.list();
    while r.more()? {
        let item = read_item(&mut r)?;
        if item.price < 1000 { continue; }
        w.object();
        w.name("name");
        w.text(item.name);
        w.name("price");
        w.int(item.price);
        w.end_object();
    }
    r.end()?;
    w.end_list();
    println(w.done());

    let mut wrong = json::reader(str_from("{\"price\": \"12\"}"));
    read_item(&mut wrong)?;
    Result::Ok(())
}
```

```text
[{"name":"Tea","price":1250}]
error: line 1, column 11: expected a whole number
```

`json::reader(text: String) -> Reader` reads a text, and `json::open(path: str) -> Result<Reader, String>` a file. It
has the file in memory only piece by piece, so the file can have any size. Both have these methods. All but
`null` give a `Result`, with an error that begins with the line and the column:

| Method | What it does |
|---|---|
| `object()`, `list()` | goes into an object or a list |
| `more() -> bool` | whether another member or element follows. After the last one it has gone out again. Outside of all: whether another value follows |
| `name() -> String` | reads the name of a member. Its value comes next |
| `int()`, `float()`, `bool()`, `text()` | reads a value of that type |
| `null() -> bool` | whether `null` comes next, and reads it then |
| `value() -> Value` | reads whatever comes next |
| `skip()` | goes past it |
| `end()` | an error if something follows |

`json::writer() -> Writer` writes JSON in one line, and `json::pretty_writer()` on several. Commas come by
themselves:

| Method | What it writes |
|---|---|
| `object()`, `end_object()`, `list()`, `end_list()` | the brackets |
| `name(s)` | the name of a member. Its value comes next |
| `int(n)`, `float(x)`, `bool(b)`, `text(s)`, `null()`, `value(&v)` | a value |
| `done() -> String` | gives the text |
| `take() -> String` | gives what was written since the last time |

### Files of any size

This writes a file with a million lines, and adds up what is in it. Neither the file nor all of its values are
ever in memory at once: the program takes less than 3 MB.

```krait
// Goes through a file of any size, with one value in memory at a time.
mod std;
mod json;
use std::result::Result;

fn main() -> Result<(), String> {
    let path = "/tmp/visits.jsonl";
    file_write(path, "");
    let mut w = json::writer();
    let mut lines = str_new();
    for i in 0..1_000_000 {
        w.object();
        w.name("page");
        w.text(format("/item/{}", [int_to_str(i % 700)]));
        w.name("ms");
        w.int(i * 7919 % 1000);
        w.end_object();
        str_push(lines, w.take());
        str_push(lines, "\n");
        if lines.len() > 65536 {
            file_append(path, lines);
            lines = str_new();
        }
    }
    file_append(path, lines);

    // For one large list: `r.list()?;` before the loop, and `r.end()?;` after it.
    let mut r = json::open(path)?;
    let mut visits = 0;
    let mut slow = 0;
    while r.more()? {
        let visit = r.value()?;
        visits += 1;
        if visit.get_int("ms")? >= 990 { slow += 1; }
    }
    println(visits, slow);
    Result::Ok(())
}
```

```text
1000000 10000
```

## Good to know

- A `Value` never changes. For a change further in, put the new part back:
  `order = order.with("by", order.get("by").with("name", json::text("Ann")));`.
- A number without a point or an exponent is an `Int`, if an `i64` can hold it. All others are a
  `Float`, which has about 16 digits. `get_int` and `as_int` also take `3.0` and `1e3`, up to 2^53.
- A `Float` is written so that it reads back as the same one: `100.0`, `1e21`. What is infinite or
  not a number is written as `null`.
- Members stay in order. Of two with the same name, the last one counts.
- `get` looks at one member after the other. To look up many names in an object with thousands of
  members, take `as_object()` first.
- There can be 128 lists and objects in each other. More is an error, not a crash.
- Text that is not UTF-8 is an error in `parse`. When it is written, each wrong byte becomes U+FFFD.

On a shared Apple M5 Pro, 409,600 shuffled lookups over 1,024 members took a
median 198 ms with `get_int` and 6 ms with a single `as_object()` conversion
included in the timer. The separate list-index control took 1 ms. Each median
uses nine fresh processes in rotating order, Krait 0.4.0 / Apple clang 21 at
`-O2`, a monotonic millisecond clock and the same checked sum, 209510400.
Parsing happened before the timer. Reproduce with `krait build examples/lookup.kr
-o /tmp/json-lookup` from this package and run `/tmp/json-lookup` with `object`,
`index` or `array`. [Shuffled lookup benchmark](examples/lookup.kr)

## Not covered

- Comments, commas after the last element, and other additions to JSON.
- A single text or `Value` that does not fit in memory.
- Turning a `struct` into JSON by itself, or the other way round: write a function for it, as `read_item` above.
- Somebody can choose names that share one hash, and then a large object is slow to read. Limit how
  long a text from a stranger may be.

## Speed

Reading 200,000 orders (51 MB), adding up what they cost, and writing the expensive ones (28 MB):

| | | Time | Memory |
|---|---|---:|---:|
| Krait | this package, 0.2.2, with a `Value` | 221 ms | 550 MB |
| Krait | this package, with a `struct` for each object | 126 ms | 122 MB |
| Rust | `serde_json` 1.0.157, with a `Value` | 310 ms | 781 MB |
| Rust | `serde_json`, with a `struct` for each object | 148 ms | 175 MB |
| Node.js | `JSON` of Node.js 24.22 | 321 ms | 574 MB |
| Python | `json` of Python 3.12 | 754 ms | 533 MB |

These are whole programs, with their start: the median of 11 runs, and the most memory they had, on an
Apple M5 Pro. They are in
[benchmarks/packages](https://github.com/asikmydeen/krait/tree/main/benchmarks/packages), and
`python3 benchmarks/packages/bench.py json` runs them again.

## Tests

`krait test tests/json_test.kr`, in the folder of the package. 0.2.1 was also tried on 30,000 random texts,
half of them with mistakes. It took the same ones as `JSON.parse` of Node.js 24, except for two mistakes
that only this package refuses: half of a surrogate pair (`"\ud83d"`), and a number that is too large for an
`f64`. It found the same values as `json` of Python 3.12, and a `Reader` and a `Writer` read and wrote the
same as `parse` and `to_text`. The files of [JSONTestSuite](https://github.com/nst/JSONTestSuite) are taken
and refused as they should be. 0.2.2 read 30,000 more texts as files, in pieces of 1 to 65,000 bytes, and
found the same values and errors as 0.2.1.

## Versions

- 0.2.2: `json::open` for files of any size, `more` also outside of all, and `take` of a `Writer`. The program
  under [Speed](#speed) with a `struct` for each object takes 40% less memory. It needs Krait 0.2.2; with 0.2.1
  `krait install json@0.2.1` gets the version before.
- 0.2.1: `json::reader` and `json::writer`. `parse` and `to_text` take 40% less time. It needs Krait 0.2.1; with
  0.2.0 `krait install json@0.2.0` gets the version before.
- 0.2.0: `Value::Object` has a `Vec<Member>` in place of a `Map`. The program under [Speed](#speed) takes half
  the time, and 40% less memory.
- 0.1.0: the first one.
