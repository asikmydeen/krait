use std::io::Read;

fn encode(line: &str) -> String {
    let bytes = line.as_bytes();
    let mut out = String::new();
    let mut count = 0;
    for i in 0..bytes.len() {
        if i > 0 && bytes[i] != bytes[i - 1] {
            out.push_str(&count.to_string());
            out.push(bytes[i - 1] as char);
            count = 0;
        }
        count += 1;
    }
    out
}

fn main() {
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text).unwrap();
    for line in text.lines() {
        if !line.is_empty() { println!("{}", encode(line)); }
    }
}
