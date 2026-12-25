# languages

Functions of other languages.

## Structs

### `extern type Db`

A database.

### `struct Point`

Fields: `x: f64`

## Functions

### `extern fn db_open(path: CStr) -> Db`

Opens one.

### `extern python fn mean(xs: &Vec<f64>) -> f64 = statistics.mean`

The mean.

### `extern python fn root(x: f64) -> f64`

Never less than 0.

### `extern js async fn later(ms: i64)`

In a while.

### `extern js fn camel(s: str) -> String = npm::lodash.camelCase`

### `async fn double(n: i64) -> i64`

Twice.

### `fn started() -> Task<i64>`

Gives a task that somebody else has started.

### `fn thing(o: Py, f: fn(Js) -> Py) -> Js`

An object.

## Impl blocks

### `impl Point`

#### `extern python fn length(&self) -> f64`

How far.

#### `async fn moved(self, by: f64) -> Point`

