use std::io::Read;

struct Parser { text: Vec<u8>, pos: usize }

impl Parser {
    fn peek(&mut self) -> Option<u8> {
        while self.pos < self.text.len() && self.text[self.pos] == b' ' { self.pos += 1; }
        self.text.get(self.pos).copied()
    }

    fn sum(&mut self) -> Result<i64, String> {
        let left = self.product()?;
        let c = self.peek();
        if c == Some(b'+') || c == Some(b'-') {
            self.pos += 1;
            let right = self.sum()?;
            return Ok(if c == Some(b'+') { left + right } else { left - right });
        }
        Ok(left)
    }

    fn product(&mut self) -> Result<i64, String> {
        let left = self.atom()?;
        let c = self.peek();
        if c == Some(b'*') || c == Some(b'/') {
            self.pos += 1;
            let right = self.product()?;
            if c == Some(b'*') { return Ok(left * right); }
            return Ok(left / right);
        }
        Ok(left)
    }

    fn atom(&mut self) -> Result<i64, String> {
        match self.peek() {
            Some(b'-') => {
                self.pos += 1;
                Ok(-self.sum()?)
            }
            Some(b'(') => {
                self.pos += 1;
                let v = self.sum()?;
                self.pos += 1;
                Ok(v)
            }
            Some(c) if c.is_ascii_digit() => {
                let mut n = 0i64;
                while self.pos < self.text.len() && self.text[self.pos].is_ascii_digit() {
                    n = n * 10 + (self.text[self.pos] - b'0') as i64;
                    self.pos += 1;
                }
                Ok(n)
            }
            _ => Err("unexpected".to_string()),
        }
    }
}

fn evaluate(line: &str) -> Result<i64, String> {
    let mut p = Parser { text: line.as_bytes().to_vec(), pos: 0 };
    p.sum()
}

fn main() {
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text).unwrap();
    for line in text.lines() {
        if line.is_empty() { continue; }
        match evaluate(line) {
            Ok(v) => println!("{v}"),
            Err(_) => println!("error"),
        }
    }
}
