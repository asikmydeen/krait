// The crate chrono.
use chrono::{DateTime, Datelike, TimeDelta, Utc, Weekday};
use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Write};

fn main() {
    let input = BufReader::new(File::open(std::env::args().nth(1).unwrap()).unwrap());
    let mut out = BufWriter::new(std::io::stdout().lock());
    let mut sundays = 0;
    for line in input.lines() {
        let t = DateTime::parse_from_rfc3339(&line.unwrap()).unwrap().with_timezone(&Utc) + TimeDelta::minutes(90);
        if t.weekday() == Weekday::Sun {
            sundays += 1;
        }
        writeln!(out, "{}", t.format("%d.%m.%Y %H:%M:%S")).unwrap();
    }
    writeln!(out, "{sundays}").unwrap();
}
