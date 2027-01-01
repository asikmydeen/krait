# Networking and the web

`std::http` has a web server with routes, files, streams and WebSockets, and a client.
`std::tls` encrypts connections, and `std::net` has the sockets below both. All three wait
with the tasks of `std::task`: while one connection waits, the others go on.

They need native code, which `saanru run`, `saanru build` and `saanru test` give. The
interpreter (`saanru run --interp`) has no sockets. They work on macOS and Linux. The client also works in
[a page of a browser](#in-a-page-of-a-browser).

A larger program is in [examples/web](../examples/web/main.snru): a page, a JSON interface and
live updates. [examples/web/notes](../examples/web/notes/src/server.snru) is a server and its page, both in Saanru.

## A first server

```saanru
mod std;
use std::http::Request;
use std::http::Response;
use std::result::Result;

fn hello(r: &Request) -> Response {
    Response::text(format("You asked for {}\n", [r.path()]))
}

fn main() -> Result<(), String> {
    std::http::serve("127.0.0.1:8080", hello)
}
```

`serve` answers until the program gets SIGTERM or SIGINT. It returns an error when it cannot
listen, such as `cannot listen on 127.0.0.1:8080: Address already in use`.

An address is `127.0.0.1:8080`, `localhost:8080`, `[::1]:8080` or `unix:/path/to/socket`.
With port 0 the system picks one that is free. `127.0.0.1` can only be reached from the same
machine. `0.0.0.0:8080` can be reached by everybody who can reach the machine, so write that
only when it is meant, and put authentication in front of what is not public.

A handler can be a function or a closure. It runs as a task: when it waits, for another server,
a timer or a file on the way out, other requests go on. When it computes for long, they wait.
Call `std::task::pause()` now and then in long loops, or use more [workers](#several-workers).

## Requests

| Method of `Request` | Meaning |
|---|---|
| `method() -> String`, `is_method(name) -> bool` | `GET`, `POST` and so on |
| `path() -> String` | the path without the query; `%20` and the like are read |
| `query(name) -> Maybe<String>` | the first value of that name after the `?`, decoded |
| `param(name) -> String` | the part of the path for `:name` or `*name` in the route |
| `header(name) -> Maybe<String>`, `headers() -> Vec<(String, String)>` | the header fields; capitals in a name do not matter |
| `cookie(name) -> Maybe<String>` | a cookie |
| `body() -> String`, `body_len() -> i64` | what was sent after the head; bytes, which need not be UTF-8 |
| `form(name) -> Maybe<String>` | a value from the form that a browser sent as `application/x-www-form-urlencoded` |
| `target() -> String` | path and query as they were sent |
| `peer() -> String`, `is_secure() -> bool` | the address of the client, and whether it came over TLS |

The whole body is there before the handler starts.

## Answers

| Function of `Response` | Meaning |
|---|---|
| `text(body)`, `html(body)`, `json(body)` | text with that type, in UTF-8; `json` takes text that is JSON already |
| `bytes(body)` | any bytes, without a copy; name the type with `with_header("Content-Type", ...)` |
| `status(code)` | an answer such as `404 Not Found` |
| `redirect(url)` | status 302; `with_status(301)` is for good |
| `file(path)` | a file, see [Files](#files) |
| `stream(type, write)`, `events(write)` | a body in pieces, see [Streams and events](#streams-and-events) |

`with_status(code)`, `with_header(name, value)` and `with_cookie(name, value)` give the answer
back with that added. `with_cookie` sets a cookie that scripts cannot read and that other sites
do not send. `Date`, `Content-Length` and the like come by themselves.

A header value with a line end in it is an error in the handler, so text from a client cannot
add lines to the head.

## Routes

```saanru
mod std;
use std::http::Request;
use std::http::Response;
use std::http::Router;
use std::result::Maybe;
use std::result::Result;

fn search(r: &Request) -> Response {
    match r.query("q") {
        Maybe::Yes(q) => Response::text(format("searching {}\n", [q])),
        Maybe::No => Response::text("add ?q=...\n").with_status(400),
    }
}

fn main() -> Result<(), String> {
    let mut app = Router::new();
    app.get("/", |r: &Request| -> Response { Response::html("<h1>Shop</h1>") });
    app.get("/search", search);
    app.get("/items/:id", |r: &Request| -> Response { Response::text(r.param("id")) });
    app.delete("/items/:id", |r: &Request| -> Response { Response::status(204) });
    app.any("/old/*rest", |r: &Request| -> Response { Response::redirect("/") });
    std::http::serve("127.0.0.1:8080", app.handler())
}
```

There are `get`, `post`, `put`, `patch`, `delete`, `any`, and `route(method, pattern, handler)`
for other methods. `:name` stands for one part of the path, and `*name` at the end for all that
is left. When several patterns fit, text counts before `:name`, and that before `*name`,
whatever the order they were given in.

A path without a route gets a 404. A path with routes for other methods gets a 405 that lists
them in `Allow`. `GET` also answers `HEAD`, and `OPTIONS` is answered with the methods.

To add something to every answer, to print every request, or to refuse some before they reach a
route, put a handler around the others:

```saanru
mod std;
use std::http::Request;
use std::http::Response;
use std::http::Router;
use std::result::Result;

fn main() -> Result<(), String> {
    let mut app = Router::new();
    app.get("/", |r: &Request| -> Response { Response::text("welcome\n") });
    std::http::serve("127.0.0.1:8080", |r: &Request| -> Response {
        println(r.peer(), r.method(), r.target());
        if file_exists("closed") { return Response::status(503); }
        app.handle(r).with_header("X-Frame-Options", "DENY")
    })
}
```

## JSON

`Response::json` sends text that is JSON. `std::json` reads and writes flat objects, and
`std::json::quote` makes a string of any text.

```saanru
mod std;
use std::http::Request;
use std::http::Response;
use std::http::Router;
use std::result::Result;
use std::task::Shared;

fn main() -> Result<(), String> {
    let count = Shared::new(0);
    let mut app = Router::new();
    app.post("/visits", |r: &Request| -> Response {
        let o = std::json::parse(r.body());
        if !o.contains("name") {
            return Response::json("{\"error\":\"send a name\"}").with_status(400);
        }
        count.set(count.get() + 1);
        Response::json(format("{\"hello\":{},\"visit\":{}}", [std::json::quote(o.get("name")), int_to_str(count.get())]))
    });
    std::http::serve("127.0.0.1:8080", app.handler())
}
```

Handlers of one process can share values with `std::task::Shared`. Only one runs at a time, and
another one only goes on where this one waits, so no lock is needed.

## Files

`app.files("/static", "public")?` serves the folder `public` below `/static`, and
`app.files("/", "public")?` serves it for all that has no other route. A folder in it answers
with its `index.html`.

- The type comes from the name. `ETag` and `Last-Modified` are set, and a browser that has the
  file already gets a 304. Requests for one part of a file (`Range`) get a 206.
- Nobody leaves the folder: `..`, names that start with a dot and links that lead out of it are
  a 404.
- A browser asks each time whether its copy is still good (`Cache-Control: no-cache`), so it never shows an old
  file next to a new one. A handler around it that sets `Cache-Control` itself wins. The mark in `ETag` is made of the length and
  the time of the last change to the file, which no program can set back. A file that changed in the last 20 ms gets
  a mark that is good for one answer only, because the clock of a file system goes in steps.
- When `app.js.br` or `app.js.gz` lies next to `app.js`, a browser that can read it gets that, with the
  type of `app.js`. One whose date is older than that of `app.js` is left alone. This is for text, WebAssembly and
  fonts without compression. Make them when the files are ready, with `gzip -k -9` or `brotli -k`. The server
  compresses nothing itself.
- Files are sent by the system without a copy through the program, except over TLS.

`Response::file(path)` sends one file. Use it for paths that the program makes, never for one
that a client sent.

## Streams and events

`Response::stream` sends a body piece by piece. The closure gets a `Writer`, and may wait between
the pieces.

```saanru
mod std;
use std::http::Request;
use std::http::Response;
use std::http::Router;
use std::http::Writer;
use std::result::Result;

fn main() -> Result<(), String> {
    let mut app = Router::new();
    app.get("/numbers", |r: &Request| -> Response {
        Response::stream("text/plain", |w: &Writer| {
            for i in 0..100 {
                // An error means that the client is gone.
                if let Result::Err(_gone) = w.write(format("{}\n", [int_to_str(i)])) { return; }
            }
        })
    });
    app.get("/clock", |r: &Request| -> Response {
        Response::events(|w: &Writer| {
            loop {
                if let Result::Err(_gone) = w.event("time", int_to_str(clock_ms())) { return; }
                sleep_ms(1000);
            }
        })
    });
    std::http::serve("127.0.0.1:8080", app.handler())
}
```

`Response::events` is for `EventSource` in a browser. An error of `write` or `event` means that
the client is gone or takes nothing any more. A closure that ignores it does its work for nobody.

When the closure ends with a run-time error, the connection breaks off, so that the client does
not take a part for the whole.

## WebSockets

```saanru
mod std;
use std::http::Message;
use std::http::Request;
use std::http::Response;
use std::http::Router;
use std::http::WebSocket;
use std::result::Maybe;
use std::result::Result;

fn echo(ws: &WebSocket) {
    while let Maybe::Yes(message) = ws.receive() {
        let sent = match message {
            Message::Text(text) => ws.send(text),
            Message::Binary(bytes) => ws.send_bytes(bytes),
        };
        if let Result::Err(_gone) = sent { return; }
    }
}

fn main() -> Result<(), String> {
    let mut app = Router::new();
    app.get("/echo", |r: &Request| -> Response { std::http::websocket(r, echo) });
    std::http::serve("127.0.0.1:8080", app.handler())
}
```

`receive` gives `Maybe::No` when the connection has ended or the server stops. It answers pings,
puts messages in parts together, and ends the connection when the other side breaks the rules.
`send`, `send_bytes` and `ping` can be called while another task receives.

- `ws.max_message(bytes)`: a longer message ends the connection. The default is 1 MiB.
- `ws.ping_every(ms)`: a client that is quiet for that long is asked for a sign of life, and given
  up when none comes for as long again. The default is 30 seconds.
- `ws.close()` ends the connection, and so does the end of the function. `ws.close_with(4001, "why")` says why; the codes from 4000 to
  4999 are for programs.
- `ws.close_code()` and `ws.close_reason()` tell how it ended: 1000 if all was well, 1005 without a code, 1006 if the connection broke off,
  and 0 if it has not ended.

A browser says which site its page is from, and sends the cookies of yours. `websocket` therefore
refuses a page from another host with a 403. `websocket_from_anywhere` takes all, so do not go by
cookies there. Behind a proxy, `Host` has to be passed on for this.

## HTTPS

```saanru
mod std;
use std::http::Request;
use std::http::Response;
use std::http::Server;
use std::result::Result;

fn main() -> Result<(), String> {
    let mut server = Server::new("127.0.0.1:8443", |r: &Request| -> Response { Response::text("safe\n") });
    server.tls("chain.pem", "key.pem")?;
    server.run()
}
```

`chain.pem` has the certificate of the server and after it those between it and its authority,
`key.pem` the key. For a test on one machine, `openssl` makes both:

```sh
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -days 30 \
    -subj /CN=localhost -addext subjectAltName=DNS:localhost -keyout key.pem -out chain.pem
```

The program uses the OpenSSL or LibreSSL that is on the machine when it runs. Nothing is needed to
build it, and an update of the library needs no new build. It looks for OpenSSL 3, 1.1 and 4 on
Linux, and on macOS for those of Homebrew and then for the LibreSSL of the system. The environment
variable `SAANRU_OPENSSL` names a folder with `libssl` and `libcrypto` to use instead. When there is
none, the error says what to install.

TLS 1.2 and 1.3 are possible, with the ciphers that the library prefers. Renegotiation and
compression are off, and clients that come back can go on with their session. The files are read
when the server starts, so a new certificate needs a restart.

## Several workers

```saanru
mod std;
use std::http::Request;
use std::http::Response;
use std::http::Server;
use std::result::Result;

fn main() -> Result<(), String> {
    let mut server = Server::new("127.0.0.1:8080", |r: &Request| -> Response { Response::text("hello\n") });
    server.workers(0);
    server.run()
}
```

A server is one process on one core unless `workers(n)` says how many processes answer; 0 means one
for each core. They share the port but no memory: what a handler keeps in a `Shared` is there only
for its own worker, and so are open WebSockets. Keep what all have to see in a database or a file.

A worker that ends is replaced, and one that cannot start, because there are too many processes, is
tried again every second. The first process only watches them and answers nothing itself.

On SIGTERM or SIGINT the server takes no more connections, ends those that wait for a request, and
gives requests that run 10 seconds to finish. `stop_timeout(ms)` changes that. `server.stop()` does the
same from another task, for a server with one worker.

## Limits

A server is open to everybody who can reach it, so all it takes in has a limit.

| Method of `Server` | What it limits | Default | Beyond it |
|---|---|---|---|
| `max_head(line, fields)` | bytes of the first line, and of the header fields | 8 KiB, 16 KiB | 414, 431 |
| `max_headers(n)` | number of header fields | 100 | 431 |
| `max_body(bytes)` | bytes of a body | 1 MiB | 413 |
| `read_timeouts(head_ms, body_ms)` | time for a whole head, and for a whole body | 10 s, 60 s | 408 |
| `idle_timeout(ms)` | time between two requests | 60 s | the connection ends |
| `write_timeout(ms)` | time in which a client takes nothing of an answer | 30 s | the connection ends |
| `max_connections(n)` | open connections of each worker | 10,000 | more wait until one ends |
| `stop_timeout(ms)` | time for running requests when the server stops | 10 s | they are broken off |

The time for a head or a body does not start again with each byte, so a client that sends slowly
cannot hold a connection for longer.

Requests that two servers could read in different ways get a 400 and the end of the connection:
`Content-Length` twice or with `Transfer-Encoding`, a space before the colon of a header field, a
field that goes on in the next line, a line end without CR, control characters, and HTTP/1.1 without
`Host` or with two. The part that reads requests, `std/wire.snru`, is proved to do no access out of
bounds and no arithmetic that overflows, for any input.

## Errors in handlers

A run-time error in a handler, such as an index that is out of bounds, answers 500 and is printed
to stderr with its place. The server goes on:

```text
error: GET /items/9: bounds in `item`: index 9 out of bounds for Vec of length 3 (src/main.snru:14)
```

Tasks that the handler had started and that use its variables stop as well, and what it had in use is
given back, such as memory and connections. Running out of stack or memory ends the process; with several
workers, another one takes its place.

What only your program knows of needs a cleanup. If all requests share one connection to a database, an
error in a transaction leaves that open, and every later one fails. `std::task::finally` runs its second function
whatever became of the first:

```saanru fragment
fn in_transaction<T>(db: &sqlite::Database, work: fn() -> Result<T, String>) -> Result<T, String> {
    // After a commit there is nothing to undo, and this changes nothing.
    finally(|| -> Result<T, String> { db.transaction(work) }, || { db.run("rollback"); })
}
```

## Python and JavaScript in handlers

A handler can call functions of [Python and JavaScript](INTEROP.md). While it awaits a coroutine or a
Promise, other requests go on, and so do the timers and connections of the other language.

```saanru
mod std;
use std::http::Request;
use std::http::Response;
use std::http::Router;
use std::result::Result;

extern js fn later(ms: i64, text: str) -> Js {
    return new Promise(done => setTimeout(() => done(text.toUpperCase()), ms));
}

fn main() -> Result<(), String> {
    let mut app = Router::new();
    app.get("/later/:text", |r: &Request| -> Response {
        let text: String = later(100, r.param("text")).await;
        Response::text(text)
    });
    std::http::serve("127.0.0.1:8080", app.handler())
}
```

An exception answers 500 like any other run-time error, unless the function returns a `Result`. A call
without `.await` keeps all other requests waiting until it returns. A program that uses JavaScript is one
process, so `workers` is an error there. With Python each worker has an interpreter of its own.

## The client

```saanru
mod std;
use std::result::Maybe;
use std::result::Result;

fn main() -> Result<(), String> {
    let page = std::http::get("https://example.com/")?;
    if !page.is_ok() { return Result::Err(format("status {}", [int_to_str(page.status())])); }
    println(page.body().len());

    let answer = std::http::request("PUT", "http://127.0.0.1:8080/items/7")
        .with_header("Content-Type", "application/json")
        .with_body("{\"price\": 3}")
        .timeout(5_000)
        .follow(0)
        .send()?;
    if let Maybe::Yes(kind) = answer.header("content-type") { println(kind); }
    Result::Ok(())
}
```

`std::http::post(url, body)` is short for a request with a body. A status such as 404 is no error,
`is_ok()` tells. Errors are about the way there: no address, no connection, a certificate that is not
good, an answer that breaks the rules or that ends too early, or no time left.

| Method of a request | Meaning | Default |
|---|---|---|
| `with_header(name, value)` | adds a header field | |
| `with_body(text)` | the body, with its length | none |
| `with_stream(write)` | a body in pieces, from a closure with a `Writer` | |
| `timeout(ms)` | the time for all of it, from connecting to the last byte | 30 s |
| `retry_writes(allow)` | let the native client replay a buffered PUT or DELETE once on a reused connection | false |
| `follow(n)` | how many redirects to follow; 0 gives the redirect itself | 10 |
| `max_body(bytes)` | a longer answer is an error | 64 MiB |
| `send()` | gives the whole answer | |
| `open()` | gives the answer after its head; `reply.read()` gives the next part of the body, and an empty text at the end | |

A redirect to another host does not take `Authorization` and `Cookie` along, and one from `https` to
`http` is an error.

A `Client` keeps connections open and uses them again, which saves most of the time for small requests.
Its copies share them. On a stale connection, the native client can retry GET, HEAD and OPTIONS
once if no response bytes arrived. After a possible write, failure to obtain a valid response head
starts with `request outcome unknown:`. The application can reconcile the write with the server.
Connection setup errors occur before sending. Streaming request bodies are sent once.

```saanru
mod std;
use std::http::Client;
use std::result::Result;
use std::task::Task;
use std::vec::Vec;

fn main() -> Result<(), String> {
    let client = Client::new();
    let mut all: Vec<Task<Result<String, String>>> = Vec::new();
    for i in 0..10 {
        let mine = client.clone();
        all.push(async {
            let reply = mine.get(format("http://127.0.0.1:8080/items/{}", [int_to_str(i)]))?;
            Result::Ok(reply.body())
        });
    }
    for one in all { println(one.await?); }
    Result::Ok(())
}
```

### WebSockets of a client

```saanru
mod std;
use std::http::Message;
use std::result::Maybe;
use std::result::Result;

fn main() -> Result<(), String> {
    let ws = std::http::connect("ws://127.0.0.1:8080/echo")?;
    ws.send("hello")?;
    if let Maybe::Yes(message) = ws.receive() {
        match message { Message::Text(text) => println(text), Message::Binary(bytes) => println(bytes.len(), "bytes") }
    }
    ws.close();
    Result::Ok(())
}
```

`std::http::connect(url)` takes `ws://` and `wss://`, and gives the same `WebSocket` that a [server](#websockets) has. `request("GET", url)`
with header fields and a `timeout` ends with `.connect()` in place of `.send()`, and a `Client` with a `config` of its own has
`client.connect(request)`. Protocols are the header `Sec-WebSocket-Protocol`. A redirect is an error. Call `close` when you are done: a
WebSocket whose last copy goes breaks off.

## In a page of a browser

With [`saanru build --target web`](CLI.md#pages) the client is the same: `get`, `post`, `request`, `Client`, `Reply` and `connect`. The browser
sends the requests, and other tasks go on meanwhile. A timeout, a task that is stopped and a `Reply` that nobody has any more
end the request.

An address that starts with `/` means the server that the page is from: `std::http::get("/api/notes")`, `std::http::connect("/live")`. A native
program has no such server, and there this is an `Err` that says so. A program for both takes the address of the server as a text, which is
empty in the page:

```saanru
mod std;

fn main() {
    // `saanru run` gets it as an argument, and a page gets none.
    let server = if arg_count() > 1 { str_from(arg(1)) } else { str_new() };
    match std::http::get(format("{}/api/notes", [server])) {
        std::result::Result::Ok(reply) => println(reply.status()),
        std::result::Result::Err(why) => println(why),
    }
}
```

What a page may not do is an `Err` with the reason, as far as the browser tells:

| | In a page |
|---|---|
| Another server | has to allow it with `Access-Control-Allow-Origin` (CORS). Else it looks the same to a page as a server that is not there, so the error names both. Only the console of the browser says which it was |
| `with_header` | not for what the browser writes itself, such as `Cookie`, `Origin`, `Referer`, `User-Agent` in some, and all that start with `Sec-`. For another server it has to be allowed there |
| `reply.header(name)` | not `Set-Cookie`, and from another server only what `Access-Control-Expose-Headers` names. The names are in small letters, and in order of the alphabet |
| A body with `GET` or `HEAD`, the method `TRACE` | errors |
| `retry_writes(allow)` | does nothing: the browser decides what it sends again |
| A request that is not `GET`, `HEAD` or `OPTIONS` and gets no answer | is `request outcome unknown:`, also if there is no server, since the browser does not say how far it came. Only what the browser refuses to send is `no answer` |
| `with_stream(write)` | goes out when `write` has returned. The parts are in memory until then |
| `follow(n)` | the browser follows up to 20 redirects, whatever `n` is. With `follow(0)` a redirect is an error: a page does not get to see where it leads |
| Cookies | go along to the server of the page, and to no other |
| Compressed answers, caches | are what the browser does with them |
| Many requests at once | wait for each other: over HTTP/1.1 a browser has 6 connections to a server. The timeout counts that |
| WebSockets | no header but `Sec-WebSocket-Protocol`, no `ping`, and `ping_every` does nothing: the server asks for signs of life. `close_with` takes 1000 and the codes from 3000 on. Messages that nobody receives stay in memory, however many come |
| `client.tls(config)` | is refused, see below |

A page is no server and has no plain sockets. `std::http::serve`, `Server`, `Router.files`, `std::net` and `std::tls` are refused when the
program is built, with the place and what to do instead. That is only about what `main` leads to: a file with the types that a
server and its page share may have functions for one of them in it.

[examples/web/notes](../examples/web/notes/src/page.snru) is one project with `src/server.snru`, `src/page.snru` and `src/note.snru`. The last
one has the type `Note`, how it travels and which notes are allowed, and both use it:

```sh
saanru build src/page.snru --target web -o dist
saanru run src/server.snru
```

`app.files("/", "dist")?` is all that a server needs for the page. For less to load, compress the files after the build, with
`gzip -k -9 dist/*.*` or, for browsers that come over HTTPS, `brotli -k dist/*.*`. The next build removes what belongs to files that it
replaces.

On an M5 Pro, in Chrome 159 without a window and from a Krait server on the same machine (`python3 tests/web/net.py K --measure`, medians
of 7 rounds, with other programs running), a small request takes 0.74 to 0.80 ms, and 0.78 with `fetch` in plain JavaScript. Of 100
at once each takes 0.28 to 0.31 ms, against 0.27 to 0.29, and 20 MB take 29 ms, against 31 to 33. The client adds 6.7 KB to a page that has
tasks, compressed with Brotli, and WebSockets another 1.5 KB.

## Sockets

```saanru
mod std;
use std::net::Stream;
use std::result::Result;

/// Sends everything back, until the other side ends.
fn echo(s: Stream) -> Result<(), String> {
    s.set_timeout(30_000);
    loop {
        let text = s.read(65_536)?;
        if text.len() == 0 { return Result::Ok(()); }
        s.write(text)?;
    }
}

fn main() -> Result<(), String> {
    let door = std::net::listen("127.0.0.1:7000")?;
    loop {
        let s = door.accept()?;
        println("connection from", s.peer());
        async { echo(s) };
    }
}
```

| Function or method | Meaning |
|---|---|
| `std::net::listen(address) -> Result<Listener, String>` | `accept()` waits for the next connection; `port()`, `close()` |
| `std::net::connect(address) -> Result<Stream, String>` | after resolving a name, tries its addresses under one 30-second deadline. The first attempt can keep waiting while later addresses start. At most four are in flight per call. `connect_within(address, ms)` changes the deadline |
| `read(most) -> Result<String, String>` | waits for something and gives it; an empty text is the end |
| `read_into(buffer, from, most) -> Result<i64, String>` | the same into a `Buffer<u8>`, without a copy |
| `write(text)`, `write_from(buffer, from, to)` | sends all of it |
| `set_timeout(ms)`, `set_deadline(ms)` | the time for each wait, and for all from now on |
| `peer()`, `is_open()` | the address of the other side, and whether nobody has closed it here |
| `shutdown()`, `close()` | says that nothing more is sent, and ends it for everybody who has a copy |

A connection also ends when the last copy of its `Stream` is gone. One task can read while another one
writes. Two that read at the same time are a run-time error; two that write take turns.

## TLS without HTTP

`std::tls::connect("example.com:443")?` gives a `Stream` like all others. The certificate has to be
good for that name, by the authorities that the system trusts.

```saanru
mod std;
use std::result::Result;

fn main() -> Result<(), String> {
    let config = std::tls::Client::new()?;
    config.add_ca("company-ca.pem")?;
    let s = config.connect("db.example.com:5433")?;
    println(std::tls::version(&s));
    let mut web = std::http::Client::new();
    web.tls(config);
    println(web.get("https://intern.example.com/")?.status());
    Result::Ok(())
}
```

`config.start(stream, host)` encrypts a connection that is there already, as some protocols want.
`std::tls::Server::new(chain, key)?.start(stream)` is the other side of it, for a connection from
`accept`.

On an iPhone it is the system that encrypts, with TLS 1.2 or 1.3, and no OpenSSL is needed. It trusts whom the user trusts, and
goes through a VPN. There `connect` and `https://` do the same as elsewhere, also with `add_ca`. `start` gives an error: a phone encrypts a connection only from its beginning, and is no server.

`config.danger_accept_any_certificate()` turns the check off. Everybody on the way can then read and
change what is sent. It is for tests on one machine, and `add_ca` with a certificate of your own is
better there too.

## Behind a proxy

For a public site, let a proxy such as nginx or Caddy, or the load balancer of a cloud, take the
connections from outside. It renews certificates, speaks HTTP/2 and keeps logs.

- Listen on `127.0.0.1` or on `unix:/run/app/web.sock`, so that only the proxy gets through. The
  permissions of the folder decide who can open a Unix socket.
- `peer()` is the proxy then. It writes the client into a header field such as `X-Forwarded-For`, which
  `r.header("x-forwarded-for")` reads. Trust that only when nobody can reach the program without the
  proxy.
- Pass `Host` on, for the check of WebSockets, and pass `Upgrade` and `Connection` on for them.
- Let the proxy close idle connections earlier than `idle_timeout`, or set that higher than its own
  time. Otherwise a request can meet a connection that is about to end.

```text
location / {
    proxy_pass http://127.0.0.1:8080;
    proxy_http_version 1.1;
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-For $remote_addr;
    proxy_set_header Upgrade $http_upgrade;
    proxy_set_header Connection $http_connection;
}
```

A service manager such as systemd stops a program with SIGTERM, which the server understands. `saanru
build app.snru -o app --native --lto` makes the program that it starts.

## How fast it is

Short answers of 13 bytes and of 34 bytes of JSON, over connections that stay open. Medians of 3
rounds of 2 seconds, December 2026, with Krait and other programs running on the machine. The servers took turns.

On Linux, in a virtual machine with 9 cores of an Apple M5 Pro:

| Thousand answers a second | Krait | hyper (Rust) | Node.js | Bun |
|---|---|---|---|---|
| one worker | 356 | 362 | 120 | 286 |
| one worker, JSON | 336 | 363 | 118 | 266 |
| one worker, 16 requests at once | 1,603 | 1,954 | 213 | 309 |
| one worker, HTTPS | 254 | 301 | 91 | 225 |
| a worker for each core | 983 | 787 | 686 | 961 |
| a worker for each core, HTTPS | 790 | 608 | 482 | 701 |
| memory for a connection that waits | 10.0 KB | 13.1 KB | 14.2 KB | 1.2 KB |

On macOS, on the same machine with all its 18 cores:

| Thousand answers a second | Krait | hyper (Rust) | Node.js | Bun |
|---|---|---|---|---|
| one worker | 95 | 102 | 80 | 92 |
| one worker, JSON | 106 | 106 | 82 | 96 |
| one worker, 16 requests at once | 1,147 | 1,237 | 100 | 9 |
| one worker, HTTPS | 99 | 100 | 75 | 92 |
| a worker for each core | 159 | 164 | 160 | 84 |
| a worker for each core, HTTPS | 156 | 161 | 158 | 86 |
| memory for a connection that waits | 18.2 KB | 21.9 KB | 18.8 KB | 1.3 KB |

- With one worker there are 64 connections, otherwise 256. The load generator runs on the same machine.
  With a worker for each core it shares the cores, and on Linux its threads were 80 to 90% busy, so the
  servers that lead there may be faster than this shows. On macOS the system itself is the limit then.
- One worker makes one system call to read a request and one to answer it. For each answer it needs a
  core for 2.8 microseconds on Linux, of which about three quarters are spent in the system. hyper needs
  2.8, Bun 3.6 and Node.js 8.9.
- HTTPS is slower than hyper with one worker on Linux: OpenSSL takes longer for short messages than
  rustls, which hyper uses here.
- Bun does not take apart several requests that come at once on macOS as fast as one after the other,
  and only Linux deals connections out between its processes.
- The memory is what the process grows by for each of 10,000 connections that have had one answer. Bun
  seems to have taken it before.
- Versions: hyper 1.13.1 on tokio 1.55.0 with rustls 0.23.49; Node.js 24.22.2 and Bun 1.4.2 on macOS,
  24.24.0 and 1.5.0 on Linux.

`python3 benchmarks/web/bench.py` repeats this. It leaves out what is not installed, and builds the Rust
server with cargo. All numbers are in [results.json](../benchmarks/web/results.json).

## What is not covered

- HTTP/2 and HTTP/3. A server says so by offering only `http/1.1`.
- Compression of answers (`Content-Encoding`), but for files that lie there compressed, and of WebSocket messages.
- Bodies of requests that a handler reads piece by piece. The whole body is in memory, up to `max_body`.
- Forms with files (`multipart/form-data`), sessions, templates and logs of all requests.
- Several parts of a file in one answer. A request for that gets the whole file.
- A store for cookies in the client, and proxies from the environment (`HTTPS_PROXY`).
- Certificates for clients, several certificates on one server, and lists of revoked certificates.
- UDP, and Windows.
- HTTPS in a program that uses JavaScript on a Linux without glibc, such as Alpine. Node.js brings an
  OpenSSL of its own there, and the two mix.
