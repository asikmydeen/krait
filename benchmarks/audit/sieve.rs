fn main() {
    let n = 4_000_000;
    let mut flags = vec![true; n];
    let mut count = 0i64;
    for i in 2..n {
        if flags[i] {
            count += 1;
            let mut j = i * i;
            while j < n {
                flags[j] = false;
                j += i;
            }
        }
    }
    println!("{count}");
}
