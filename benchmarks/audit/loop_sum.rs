fn main() {
    let mut x = 12345i64;
    for _ in 0..20_000_000 {
        x = (x * 31 + 7) % 1000003;
    }
    println!("{x}");
}
