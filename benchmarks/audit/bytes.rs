fn main() {
    let mut b = vec![0u8; 4_000_000];
    for (i, x) in b.iter_mut().enumerate() {
        *x = (i % 251) as u8;
    }
    let mut total = 0i64;
    for x in b.iter().rev() {
        total += i64::from(*x);
    }
    println!("{total}");
}
