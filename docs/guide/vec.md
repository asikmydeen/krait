# Vec

`Vec<T>` grows and owns its elements. In every file: `use std::vec::Vec;`.

```krait
mod std;
use std::vec::Vec;

struct Job { name: String, cost: i64 }

fn total(jobs: &Vec<Job>) -> i64 {
    let mut sum = 0;
    for job in jobs { sum += job.cost; }
    sum
}

// `sort` is for numbers and text. This is for any order, here by cost and then by name.
// Equal elements stay in order. It is quick enough for some thousands.
fn sort_jobs(jobs: &mut Vec<Job>) {
    for i in 1..jobs.len() {
        let x = jobs[i];
        let mut j = i;
        while j > 0 && (x.cost < jobs[j - 1].cost || x.cost == jobs[j - 1].cost && x.name < jobs[j - 1].name) {
            jobs[j] = jobs[j - 1];
            j -= 1;
        }
        jobs[j] = x;
    }
}

fn main() {
    let mut jobs = Vec::new();               // the first `push` decides the type
    jobs.push(Job { name: str_from("wash"), cost: 30 });
    jobs.push(Job { name: str_from("dry"), cost: 20 });
    jobs[1].cost += 5;
    sort_jobs(&mut jobs);
    for job in &jobs { println(job.name, job.cost); }
    println(total(&jobs));
}
```

For every `T`:

    len() -> i64      is_empty() -> bool      push(x: T)      pop() -> T
    remove(i: i64) -> T       first() -> T    last() -> T     clear()
    try_get(i: i64) -> Maybe<T>               try_pop() -> Maybe<T>
    slice(from: i64, to: i64) -> Vec<T>       a copy, `to` not in it
    extend(other: &Vec<T>)

Only `Vec<i64>` and `Vec<String>`:

    sort()                    ascending, stable
    contains(x) -> bool       x: i64, or a text

Only `Vec<String>`: `join(by: str) -> String`. Only `Vec<i64>`:

    sum() min() max() -> i64          index_of(x: i64) -> i64, or -1
    reverse()                         map(f: fn(i64) -> i64) -> Vec<i64>
    filter(keep: fn(i64) -> bool) -> Vec<i64>
    fold(start: i64, f: fn(i64, i64) -> i64) -> i64

- `std::vec::new(1000, 0)` is empty with room for 1000. An index out of range stops the program.
- `v[i]` is a copy of the element. Change it in place: `v[i].x = 1`, `v[i].push(x)`,
  `f(&mut v[i])`.
- `v.clone()` shares its elements with `v`. `v.slice(0, v.len())` is a real copy.
- `for x in v` uses `v` up; `for x in &v` and `for i in 0..v.len()` do not.
- For many elements sort whole numbers that hold the key and the position,
  `key * v.len() + i`, and read `v[k % v.len()]`.
- `println(v)` is an error: print the elements, or `v.join(", ")`.
- An array has a fixed length: `let mut a = [0; 8];`, `a[i] = 1`, `len(a)`, `&[i64; 8]`.
