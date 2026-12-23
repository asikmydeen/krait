use std::io::BufRead;

fn inversions(xs: &[i64]) -> i64 {
    let mut found = 0;
    for i in 0..xs.len() {
        for j in i + 1..xs.len() {
            if xs[i] > xs[j] { found += 1; }
        }
    }
    found
}

fn main() {
    let mut lines = std::io::stdin().lock().lines().map(|l| l.unwrap().trim().parse::<i64>().unwrap());
    let n = lines.next().unwrap() as usize;
    let xs: Vec<i64> = lines.take(n).collect();
    println!("{}", inversions(&xs));
}
