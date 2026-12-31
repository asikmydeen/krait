mod fields;

use std::io::{self, Read};

fn main() {
    let mut input = String::new();
    io::stdin().read_to_string(&mut input).unwrap();
    let (mut best_row, mut best_count) = (0, 0);
    for (i, row) in input.split_terminator('\n').enumerate() {
        let count = fields::count(row.as_bytes());
        if count >= best_count {
            best_count = count;
            best_row = i + 1;
        }
    }
    println!("{best_row} {best_count}");
}
