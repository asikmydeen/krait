pub fn count(row: &[u8]) -> usize {
    1 + row.iter().filter(|&&byte| byte == b' ').count()
}
