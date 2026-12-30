# Tasks: waiting for several things at once

```krait
mod std;
use std::result::{Maybe, Result};
use std::task::{attempt, Channel};
use std::vec::Vec;

async fn load(name: String, ms: i64) -> Result<String, String> {
    sleep_ms(ms);                              // or `std::http::get(url)?.body()`
    if name == "" { return Result::Err(str_from("no name")); }
    Result::Ok(format("{} loaded", [name]))
}

fn main() -> Result<(), String> {
    let a = load(str_from("a"), 20);           // it has begun
    let b = async { sleep_ms(20); 7 };
    println(a.await?, b.await);                // 20 ms, not 40

    let results: Channel<i64> = Channel::new(8);       // room for 8
    for i in 0..3 {
        let results = results.clone();         // the same channel
        async { results.send(i * i); };        // nobody has to await it
    }
    let mut sum = 0;
    for i in 0..3 {
        if let Maybe::Yes(x) = results.receive() { sum += x; }
    }
    println(sum);

    let slow = async { sleep_ms(1000); 1 };
    if let Maybe::No = slow.await_for(10) { println("too slow"); }

    let v: Vec<i64> = Vec::new();
    if let Result::Err(e) = attempt(|| -> i64 { v[0] }) { println(e); }
    Result::Ok(())
}
```

- `async { .. }` and a call of an `async fn` give a `Task<T>`; `t.await` its value, once.
  Any function can use `.await` and `sleep_ms`; `main` too.
- Tasks take turns on one thread, and change only where one waits, so shared data needs no lock.
  What computes or blocks: `let t = spawn(|| { .. }); t.await;`.
- A detached task ends with `main`. A `std::task::Scope` can cancel its jobs, and
  `Scope::virtual_time(0)` runs them without waiting for a clock.
- It takes what it uses, like a closure. To change a variable, use `std::task::Shared`:
  `let n = Shared::new(0); let m = n.clone();`, `m.set(m.get() + 1)`.
- An `async fn` has no `&` parameters: give it a `String`, or a `clone()`.
- `c.send(x) -> bool` waits while the channel is full. `c.receive() -> Maybe<T>` waits for a value,
  and is `No` after `c.close()`.
- An error in a task stops the program, unless in an `attempt`.
  `std::task::finally(work, cleanup)` cleans up even then.
- `every task waits for another one` is a deadlock: a `receive` without a `send` or `close`.
- `std::http::serve("127.0.0.1:8000", |r: &Request| -> Response { .. })` is a web server, with a
  task for each connection. `std::http::get(url)` and `Reader`s wait too.
- `--interp` has tasks, but no `std::http`, `std::net`, `std::tls`.
