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
in which line and column.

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

## Not covered

- Comments, commas after the last element, and other additions to JSON.
- Reading piece by piece: the whole text has to be in memory. For a file with a value on each line,
  call `parse` for each of the `lines()`.
- Turning a `struct` into JSON by itself.
- Somebody can choose names that share one hash, and then a large object is slow to read. Limit how
  long a text from a stranger may be.

## Speed

Reading 200,000 orders (51 MB), adding up what they cost, and writing the expensive ones (28 MB):

| | | Time | Memory |
|---|---|---:|---:|
| Krait | this package, 0.2.0 | 400 ms | 641 MB |
| Rust | `serde_json` 1.0.157, with a `Value` | 316 ms | 779 MB |
| Rust | `serde_json`, with a `struct` for each object | 151 ms | 175 MB |
| Node.js | `JSON` of Node.js 24.22 | 330 ms | 574 MB |
| Python | `json` of Python 3.12 | 756 ms | 534 MB |

This package always makes a `Value`, which keeps the names of the members and takes more memory than a
`struct`.

These are whole programs, with their start: the median of 11 runs, and the most memory they had, on an
Apple M5 Pro. They are in
[benchmarks/packages](https://github.com/asikmydeen/krait/tree/main/benchmarks/packages), and
`python3 benchmarks/packages/bench.py json` runs them again.

## Tests

`krait test tests/json_test.kr`, in the folder of the package. 0.2.0 was also tried on 30,000 random texts,
half of them with mistakes. It took the same ones as `JSON.parse` of Node.js 24, except for two mistakes
that only this package refuses: half of a surrogate pair (`"\ud83d"`), and a number that is too large for an
`f64`. It found the same values as `json` of Python 3.12. The files of
[JSONTestSuite](https://github.com/nst/JSONTestSuite) are taken and refused as they should be.

## Versions

- 0.2.0: `Value::Object` has a `Vec<Member>` in place of a `Map`. The program under [Speed](#speed) takes half
  the time, and 40% less memory.
- 0.1.0: the first one.
