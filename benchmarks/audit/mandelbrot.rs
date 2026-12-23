fn main() {
    let mut total = 0i64;
    for y in 0..512 {
        for x in 0..512 {
            let cx = x as f64 * 3.0 / 512.0 - 2.0;
            let cy = y as f64 * 2.0 / 512.0 - 1.0;
            let (mut zx, mut zy) = (0.0, 0.0);
            let mut it = 0;
            while it < 50 {
                (zx, zy) = (zx * zx - zy * zy + cx, 2.0 * zx * zy + cy);
                if zx * zx + zy * zy > 4.0 {
                    break;
                }
                it += 1;
            }
            total += it;
        }
    }
    println!("{total}");
}
