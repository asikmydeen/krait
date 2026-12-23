use std::io::BufRead;

fn largest(xs: &[i64], from: usize, to: usize) -> i64 {
    let mut best = xs[from];
    for i in from..to { best = best.max(xs[i]); }
    best
}

fn main() {
    let mut lines = std::io::stdin().lock().lines().map(|l| {
        l.unwrap().split(' ').map(|w| w.parse::<i64>().unwrap()).collect::<Vec<i64>>()
    });
    let head = lines.next().unwrap();
    let xs: Vec<i64> = (0..head[0]).map(|_| lines.next().unwrap()[0]).collect();
    for _ in 0..head[1] {
        let w = lines.next().unwrap();
        println!("{}", largest(&xs, w[0] as usize, w[1] as usize));
    }
}
