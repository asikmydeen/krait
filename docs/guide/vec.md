# Vec

`Vec<T>` grows and owns its elements. In every file: `use std::vec::Vec;`.

```saanru
mod std;
use std::result::Maybe;
use std::vec::Vec;

struct Job { name: String, cost: i64 }

fn total(jobs: &Vec<Job>) -> i64 { jobs.fold(0, |sum: i64, j: &Job| -> i64 { sum + j.cost }) }

fn main() {
    let mut jobs = Vec::new();               // the first `push` decides the type
    jobs.push(Job { name: str_from("wash"), cost: 30 });
    jobs.push(Job { name: str_from("dry"), cost: 20 });
    jobs[1].cost += 5;
    // By cost, then by name: whether `a` comes before `b`.
    jobs.sort_by(|a: &Job, b: &Job| -> bool { a.cost < b.cost || a.cost == b.cost && a.name < b.name });
    for job in &jobs { println(job.name, job.cost); }
    match jobs.position(|j: &Job| -> bool { j.name == "wash" }) {
        Maybe::Yes(i) => println("at", i),
        Maybe::No => println("none"),
    }
    println(total(&jobs), jobs.map(|j: &Job| -> String { j.name }).join(", "));
}
```

For every `T`. `x` is a number, a text, or `&x` of anything else; it needs `==`, `sort` `<`:

    len() -> i64     is_empty() -> bool     push(x: T)     pop() -> T
    first() last() remove(i) -> T           insert(i, x: T)       clear()
    try_get(i) try_pop() -> Maybe<T>        swap(i, j)     reverse()
    slice(from, to) -> Vec<T>, a copy       extend(other: &Vec<T>)
    contains(x) -> bool    index_of(x) -> i64, or -1       dedup()
    sort()                 sort_by(before: fn(&T, &T) -> bool)
    sort_by_key(key: fn(&T) -> i64)         retain(keep: fn(&T) -> bool)
    position(is: fn(&T) -> bool) -> Maybe<i64>             find(is) -> Maybe<T>
    any(is) all(is) -> bool     map(f: fn(&T) -> U) -> Vec<U>
    filter(is) -> Vec<T>        fold(start: A, f: fn(A, &T) -> A) -> A

For a `Vec<i64>` the functions of `map`, `filter`, `fold` take an `i64`, without `&`. It also has
`sum()`, `min()`, `max()`, and `Vec<String>` has `join(by: str) -> String`.

- An index out of range stops the program. Sorting is stable.
- `v[i]` is a copy of the element. Change it in place: `v[i].x = 1`, `v[i].push(x)`,
  `f(&mut v[i])`.
- `v.clone()` shares its elements with `v`. `v.slice(0, v.len())` is a real copy.
- `for x in v` uses `v` up; `for x in &v` and `for i in 0..v.len()` do not.
- `println(v)` is an error: print the elements.
- An array has a fixed length: `let mut a = [0; 8];`, `a[i] = 1`, `len(a)`, `&[i64; 8]`.
