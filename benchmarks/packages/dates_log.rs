// The crate chrono.
use chrono::{DateTime, Datelike, TimeDelta, Utc, Weekday};
use std::io::Write;

fn main() {
    let text = std::fs::read_to_string(std::env::args().nth(1).unwrap()).unwrap();
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    let mut sundays = 0;
    for line in text.lines() {
        let t = DateTime::parse_from_rfc3339(line).unwrap().with_timezone(&Utc) + TimeDelta::minutes(90);
        if t.weekday() == Weekday::Sun {
            sundays += 1;
        }
        writeln!(out, "{}", t.format("%d.%m.%Y %H:%M:%S")).unwrap();
    }
    writeln!(out, "{sundays}").unwrap();
}
