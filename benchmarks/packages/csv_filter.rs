// The crate csv.
use std::io::Write;

fn main() {
    let mut r = csv::Reader::from_path(std::env::args().nth(1).unwrap()).unwrap();
    let names = r.headers().unwrap().clone();
    let place = |name: &str| names.iter().position(|n| n == name).unwrap();
    let (id, name, price) = (place("id"), place("name"), place("price"));
    let mut w = csv::Writer::from_writer(std::io::stdout().lock());
    let mut kept = 0;
    let mut row = csv::StringRecord::new();
    while r.read_record(&mut row).unwrap() {
        if row[price].parse::<i64>().unwrap() < 5000 {
            continue;
        }
        w.write_record([&row[price], &row[id], &row[name]]).unwrap();
        kept += 1;
    }
    w.flush().unwrap();
    drop(w);
    writeln!(std::io::stdout(), "{kept}").unwrap();
}
