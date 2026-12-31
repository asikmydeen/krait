mod status;
use std::io::{self, Read};

fn main() {
    let mut input = String::new();
    io::stdin().read_to_string(&mut input).unwrap();
    let (mut best, mut start, mut streak) = (0, 0, 0);
    for (index, row) in input.split_terminator('\n').enumerate() {
        if status::success(row) {
            streak += 1;
            if streak > best {
                best = streak;
                start = index + 2 - streak;
            }
        } else {
            streak = 0;
        }
    }
    println!("{start} {best}");
}
