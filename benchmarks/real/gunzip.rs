//! The program of gunzip.snru in safe Rust: the same steps and tables.
use std::io::{Read, Write};

const WINDOW: usize = 32768;
const PIECE: usize = 1048576;
const FAST: usize = 10;

struct Input { data: Vec<u8>, at: usize, bits: u64, count: usize }
struct Output { data: Vec<u8>, at: usize, from: usize, total: usize, sum: u32, table: Vec<u32>, to: std::fs::File }
struct Code { fast: Vec<u16>, counts: [usize; 16], symbols: Vec<u16> }

type Done<T> = Result<T, String>;

impl Input {
    fn fill(&mut self) {
        while self.count <= 48 {
            if self.at < self.data.len() {
                self.bits |= (self.data[self.at] as u64) << self.count;
            }
            self.at += 1;
            self.count += 8;
        }
    }

    fn take(&mut self, n: usize) -> usize {
        self.fill();
        let value = self.bits & ((1 << n) - 1);
        self.bits >>= n;
        self.count -= n;
        value as usize
    }

    fn align(&mut self) {
        self.at -= self.count / 8;
        self.bits = 0;
        self.count = 0;
    }

    fn is_past_end(&self) -> bool {
        self.at - self.count / 8 > self.data.len()
    }
}

fn crc_table() -> Vec<u32> {
    let mut table = vec![0; 8 * 256];
    for i in 0..256 {
        let mut c = i as u32;
        for _ in 0..8 {
            c = if c & 1 == 1 { c >> 1 ^ 0xEDB88320 } else { c >> 1 };
        }
        table[i] = c;
    }
    for i in 256..8 * 256 {
        table[i] = table[(table[i - 256] & 255) as usize] ^ table[i - 256] >> 8;
    }
    table
}

fn crc(table: &[u32], b: &[u8], start: u32) -> u32 {
    let mut c = start;
    let mut i = 0;
    while i + 8 <= b.len() {
        let low = c ^ (b[i] as u32 | (b[i + 1] as u32) << 8 | (b[i + 2] as u32) << 16 | (b[i + 3] as u32) << 24);
        c = table[1792 + (low & 255) as usize] ^ table[1536 + (low >> 8 & 255) as usize] ^ table[1280 + (low >> 16 & 255) as usize]
            ^ table[1024 + (low >> 24) as usize] ^ table[768 + b[i + 4] as usize] ^ table[512 + b[i + 5] as usize]
            ^ table[256 + b[i + 6] as usize] ^ table[b[i + 7] as usize];
        i += 8;
    }
    while i < b.len() {
        c = table[((c ^ b[i] as u32) & 255) as usize] ^ c >> 8;
        i += 1;
    }
    c
}

impl Output {
    fn flush(&mut self) -> Done<()> {
        self.sum = crc(&self.table, &self.data[self.from..self.at], self.sum);
        self.total += self.at - self.from;
        self.to.write_all(&self.data[self.from..self.at]).map_err(|_| "cannot write")?;
        self.from = self.at;
        if self.at > WINDOW {
            self.data.copy_within(self.at - WINDOW..self.at, 0);
            self.at = WINDOW;
            self.from = WINDOW;
        }
        Ok(())
    }
}

fn code(lengths: &[u8]) -> Done<Code> {
    let mut counts = [0; 16];
    for size in lengths {
        counts[*size as usize] += 1;
    }
    counts[0] = 0;
    let mut free = 1i64;
    let mut next = [0; 16];
    let mut place = [0; 16];
    for size in 1..16 {
        next[size] = (next[size - 1] + counts[size - 1]) * 2;
        place[size] = place[size - 1] + counts[size - 1];
        free = free * 2 - counts[size] as i64;
        if free < 0 {
            return Err("bad code lengths".into());
        }
    }
    let mut fast = vec![0; 1 << FAST];
    let mut symbols = vec![0; lengths.len()];
    for (i, size) in lengths.iter().enumerate() {
        let size = *size as usize;
        if size == 0 {
            continue;
        }
        symbols[place[size]] = i as u16;
        place[size] += 1;
        if size <= FAST {
            let mut turned = 0;
            for bit in 0..size {
                turned |= (next[size] >> bit & 1) << (size - 1 - bit);
            }
            while turned < 1 << FAST {
                fast[turned] = (i * 16 + size) as u16;
                turned += 1 << size;
            }
        }
        next[size] += 1;
    }
    Ok(Code { fast, counts, symbols })
}

fn long_entry(c: &Code, bits: u64) -> usize {
    let (mut value, mut first, mut index) = (0, 0, 0);
    for size in 1..16 {
        value = value * 2 + (bits >> (size - 1) & 1) as usize;
        let n = c.counts[size];
        if value - first < n {
            return c.symbols[index + value - first] as usize * 16 + size;
        }
        index += n;
        first = (first + n) * 2;
    }
    0
}

const LENGTH: [usize; 32] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258, 0, 0, 0];
const LENGTH_BITS: [usize; 32] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0, 0, 0, 0];
const DISTANCE: [usize; 32] = [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577, 0, 0];
const DISTANCE_BITS: [usize; 32] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13, 0, 0];

fn packed_block(input: &mut Input, output: &mut Output, literals: &Code, distances: &Code) -> Done<()> {
    let mut at = output.at;
    loop {
        if at >= WINDOW + PIECE {
            output.at = at;
            output.flush()?;
            at = output.at;
        }
        let out = &mut output.data[..];
        input.fill();
        let mut entry = literals.fast[(input.bits & ((1 << FAST) - 1)) as usize] as usize;
        if entry == 0 {
            entry = long_entry(literals, input.bits);
        }
        let symbol = entry >> 4;
        input.bits >>= entry & 15;
        input.count -= entry & 15;
        if symbol < 256 {
            if entry == 0 || input.is_past_end() {
                return Err("bad or missing data".into());
            }
            out[at] = symbol as u8;
            at += 1;
        } else if symbol == 256 {
            output.at = at;
            return Ok(());
        } else {
            let kind = symbol - 257;
            let more = LENGTH_BITS[kind];
            let length = LENGTH[kind] + (input.bits & ((1 << more) - 1)) as usize;
            input.bits >>= more;
            input.count -= more;
            entry = distances.fast[(input.bits & ((1 << FAST) - 1)) as usize] as usize;
            if entry == 0 {
                entry = long_entry(distances, input.bits);
            }
            let far = DISTANCE_BITS[entry >> 4];
            input.bits >>= entry & 15;
            let distance = DISTANCE[entry >> 4] + (input.bits & ((1 << far) - 1)) as usize;
            input.bits >>= far;
            input.count -= (entry & 15) + far;
            if entry == 0 || length == 0 || distance == 0 || distance > at || input.is_past_end() {
                return Err("bad or missing data".into());
            }
            for i in at..at + length {
                out[i] = out[i - distance];
            }
            at += length;
        }
    }
}

fn read_codes(input: &mut Input) -> Done<(Code, Code)> {
    let order = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
    let literals = input.take(5) + 257;
    let all = literals + input.take(5) + 1;
    let n = input.take(4) + 4;
    let mut small = [0; 19];
    for i in 0..n {
        small[order[i]] = input.take(3) as u8;
    }
    let sizes = code(&small)?;
    let mut lengths = vec![0; all];
    let mut i = 0;
    while i < all {
        input.fill();
        let entry = long_entry(&sizes, input.bits);
        if entry == 0 || input.is_past_end() {
            return Err("bad code lengths".into());
        }
        input.take(entry & 15);
        let symbol = entry >> 4;
        if symbol < 16 {
            lengths[i] = symbol as u8;
            i += 1;
        } else {
            let same = if symbol == 16 && i > 0 { lengths[i - 1] } else { 0 };
            let times = if symbol == 16 { 3 + input.take(2) } else if symbol == 17 { 3 + input.take(3) } else { 11 + input.take(7) };
            if symbol == 16 && i == 0 || i + times > all {
                return Err("bad code lengths".into());
            }
            lengths[i..i + times].fill(same);
            i += times;
        }
    }
    Ok((code(&lengths[..literals])?, code(&lengths[literals..])?))
}

fn fixed_codes() -> Done<(Code, Code)> {
    let mut lengths = [8; 318];
    lengths[144..256].fill(9);
    lengths[256..280].fill(7);
    lengths[288..].fill(5);
    Ok((code(&lengths[..288])?, code(&lengths[288..])?))
}

fn plain_block(input: &mut Input, output: &mut Output) -> Done<()> {
    input.align();
    let left = input.take(16);
    if input.take(16) != 65535 - left {
        return Err("bad block length".into());
    }
    input.align();
    if input.at + left > input.data.len() {
        return Err("missing data".into());
    }
    for _ in 0..left {
        if output.at >= WINDOW + PIECE {
            output.flush()?;
        }
        output.data[output.at] = input.data[input.at];
        output.at += 1;
        input.at += 1;
    }
    Ok(())
}

fn inflate(input: &mut Input, output: &mut Output) -> Done<()> {
    let mut last = false;
    while !last {
        last = input.take(1) == 1;
        let kind = input.take(2);
        if input.is_past_end() || kind == 3 {
            return Err("bad or missing block".into());
        }
        if kind == 0 {
            plain_block(input, output)?;
        } else {
            let (literals, distances) = if kind == 1 { fixed_codes()? } else { read_codes(input)? };
            packed_block(input, output, &literals, &distances)?;
        }
    }
    output.flush()?;
    input.align();
    Ok(())
}

fn skip_text(input: &mut Input) {
    while input.take(8) != 0 && !input.is_past_end() {}
}

fn member(input: &mut Input, output: &mut Output) -> Done<()> {
    if input.take(16) != 0x8B1F || input.take(8) != 8 {
        return Err("not a gzip file".into());
    }
    let flags = input.take(8);
    input.take(32);
    input.take(16);
    if flags & 4 != 0 {
        let n = input.take(16);
        input.align();
        input.at += n;
    }
    if flags & 8 != 0 { skip_text(input); }
    if flags & 16 != 0 { skip_text(input); }
    if flags & 2 != 0 { input.take(16); }
    input.align();
    output.sum = 0xFFFFFFFF;
    output.total = 0;
    output.at = 0;
    output.from = 0;
    inflate(input, output)?;
    if input.take(32) as u32 != !output.sum || input.take(32) != output.total & 0xFFFFFFFF || input.is_past_end() {
        return Err("wrong checksum or length".into());
    }
    input.align();
    Ok(())
}

fn run() -> Done<()> {
    let name = std::env::args().nth(1).ok_or("usage: gunzip FILE.gz > FILE")?;
    let mut data = Vec::new();
    std::fs::File::open(&name).and_then(|mut f| f.read_to_end(&mut data)).map_err(|_| format!("cannot read {name}"))?;
    let to = std::fs::File::from(std::os::fd::AsFd::as_fd(&std::io::stdout()).try_clone_to_owned().map_err(|_| "cannot write")?);
    let mut input = Input { data, at: 0, bits: 0, count: 0 };
    let mut output = Output { data: vec![0; WINDOW + PIECE + 258], at: 0, from: 0, total: 0, sum: 0, table: crc_table(), to };
    let mut more = true;
    while more {
        member(&mut input, &mut output)?;
        more = input.at < input.data.len();
    }
    Ok(())
}

fn main() {
    if let Err(why) = run() {
        eprintln!("error: {why}");
        std::process::exit(1);
    }
}
