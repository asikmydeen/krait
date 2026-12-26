# dates

Dates of the calendar and times in UTC: reading and writing them, weekdays, weeks, and how far they are
apart. It is plain Krait, and works in `krait run --interp` too.

```sh
krait install dates
```

```krait
// When an invoice is due, and how late it was paid.
mod std;
mod dates;
use std::result::Result;

fn main() -> Result<(), String> {
    let due = dates::parse("2026-01-31")?.add_months(1);
    println(due.to_text(), due.format("%A, %d %B %Y"));

    let paid = dates::parse_as("5.3.2026 16:20", "%d.%m.%Y %H:%M")?;
    println(paid.to_text(), "is", paid.date.days() - due.days(), "days late");

    let call = dates::parse_time("2026-03-05T09:00:00-08:00")?;
    println(call.to_text(), call.add_ms(90 * dates::MINUTE).format("%H:%M"), call.unix_ms());

    dates::parse("2026-02-30")?;
    Result::Ok(())
}
```

```text
2026-02-28 Saturday, 28 February 2026
2026-03-05T16:20:00Z is 5 days late
2026-03-05T17:00:00Z 18:30 1772730000000
error: `2026-02-30` is no date: February 2026 has no day 30
```

## Dates

A `Date` has a `year`, a `month` and a `day`.

| Function | Gives |
|---|---|
| `dates::date(2026, 12, 25) -> Date` | a day. The program stops if there is no such day |
| `dates::parse(text: str) -> Result<Date, String>` | the day in a text like `2026-12-25` |
| `dates::today() -> Date` | the day now, in UTC |
| `dates::from_days(n: i64) -> Date` | the day `n` days after 1970-01-01 |
| `dates::is_leap(year) -> bool`, `dates::days_in_month(year, month) -> i64` | |

| Method of `Date` | Gives |
|---|---|
| `to_text() -> String` | `2026-12-25` |
| `days() -> i64` | the days since 1970-01-01. `b.days() - a.days()` is how far two are apart, and `a.days() < b.days()` which is earlier. `==` works as it is |
| `add_days(n)`, `add_months(n) -> Date` | later, or earlier if `n` is below zero. A month after 31 January is the last day of February |
| `weekday() -> i64` | 1 for Monday to 7 for Sunday |
| `day_of_year() -> i64`, `week() -> (i64, i64)` | `week` gives the year and the week of ISO 8601. The first days of January can be in the last week of the year before |
| `at(hour, minute, second) -> DateTime` | a time on this day |
| `format(pattern: str) -> String` | see below |

## Times

A `DateTime` has a `date`, an `hour`, a `minute`, a `second` and `ms`. It is always in UTC.

| Function | Gives |
|---|---|
| `dates::now() -> DateTime` | the time now |
| `dates::parse_time(text: str) -> Result<DateTime, String>` | a time like `2026-12-25T10:30:00Z` or `2026-12-25 10:30:00.250+01:00`. Without an offset it is taken as UTC |
| `dates::from_unix_ms(ms: i64) -> DateTime` | the time `ms` milliseconds after the start of 1970 |

| Method of `DateTime` | Gives |
|---|---|
| `to_text() -> String` | `2026-12-25T10:30:00Z`, or `2026-12-25T10:30:00.250Z` with milliseconds |
| `unix_ms() -> i64` | the milliseconds since the start of 1970, to compare two times and to store them |
| `add_ms(n) -> DateTime` | later or earlier: `t.add_ms(2 * dates::HOUR)`. There are `SECOND`, `MINUTE`, `HOUR` and `DAY` |
| `format(pattern: str) -> String` | see below |

## Other formats

`format(pattern)` writes a date or a time, and
`dates::parse_as(text: str, pattern: str) -> Result<DateTime, String>` reads one. Use `.date` of the result if
only the day matters.

| Code | Stands for | | Code | Stands for |
|---|---|---|---|---|
| `%Y` | `2026` | | `%H` | hour, `00` to `23` |
| `%y` | `26`, for 1969 to 2068 | | `%I`, `%p` | hour, `01` to `12`, and `AM` or `PM` |
| `%m`, `%d` | month and day, `05` | | `%M`, `%S` | minute and second |
| `%e` | day, with a space for the 0 | | `%L` | milliseconds, `250` |
| `%B`, `%b` | `December`, `Dec` | | `%z` | offset, written as `+0000` |
| `%A`, `%a` | `Friday`, `Fri` | | `%%` | `%` |
| `%j` | day of the year, `359`. Only for `format` | | | |

- Everything else in a pattern stands for itself.
- When reading, `5.3.2026` fits `%d.%m.%Y`. In `%Y%m%d` each number needs all its digits.
- Names are English. When reading, small and capital letters are the same, and `%B` and `%b` both take
  the whole name or its first three letters.
- A weekday that does not belong to the date is an error.
- A pattern with another code, or one that reads no year, month and day, is a mistake in the program,
  and stops it.

## Not covered

- Time zones such as `Europe/Oslo`, daylight saving time, and the time zone of the computer. For a fixed
  offset, add it before you write: `t.add_ms(2 * dates::HOUR).format("%H:%M")`.
- Leap seconds. A time such as `23:59:60` is an error.
- Years before 1 or after 9999, and the Julian calendar.
- Less than a millisecond. Further digits are left out when a time is read.

## Speed

Reading a million times with offsets (25 MB), adding 90 minutes, and writing them as `%d.%m.%Y %H:%M:%S`:

| | | Time | Memory |
|---|---|---:|---:|
| Krait | this package, 0.1.1 | 216 ms | 133 MB |
| Rust | `chrono` 0.4.46 | 203 ms | 29 MB |
| Node.js | `dayjs` 1.11.23 | 2251 ms | 434 MB |
| Python | `datetime` of Python 3.12 | 1401 ms | 16 MB |

Most of the memory is the file and a text for each of its lines: `lines()` makes them all at once.

These are whole programs, with their start: the median of 11 runs, and the most memory they had, on an
Apple M5 Pro. They are in
[benchmarks/packages](https://github.com/asikmydeen/krait/tree/main/benchmarks/packages), and
`python3 benchmarks/packages/bench.py dates` runs them again.

## Tests

`krait test tests/dates_test.kr`, in the folder of the package. 0.1.1 was also compared with `datetime` of
Python 3.12, on 80,000 random dates, times and texts.

## Versions

- 0.1.1: the program under [Speed](#speed) takes 70% less time.
- 0.1.0: the first one.
