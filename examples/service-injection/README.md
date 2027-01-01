# An explicit clock for checkout reservations

A checkout reservation expires at an absolute Unix timestamp in milliseconds. The application accepts a borrowed `dyn Clock` and returns either `Available` or `Reserved(milliseconds_remaining)`. Its caller chooses the clock. The CLI supplies the system clock. Tests supply a fixed instant and exercise the same handler before, at, and after expiration.

From the Saanru repository root, an expiration at the Unix epoch prints `available`:

```sh
saanru run examples/service-injection/main.snru -- 0
saanru run --interp examples/service-injection/main.snru -- 0
saanru test examples/service-injection/main.snru
saanru test --interp examples/service-injection/main.snru
```

The clock trait and both providers come from `std::services`. The same module supplies the `TextFiles` trait for callers that need host files in production and an independent memory store in tests. Calls to the builtin `clock_ms()` elsewhere still read the system clock.
