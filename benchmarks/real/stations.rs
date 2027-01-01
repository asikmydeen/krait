//! The program of stations.snru in safe Rust: the same steps, table and threads.
use std::fs::File;
use std::os::unix::fs::FileExt;

const SLOTS: usize = 65536;
const CHUNK: usize = 1048576;

struct Station { name: Vec<u8>, hash: u64, low: i64, high: i64, total: i64, count: i64 }
struct Table { stations: Vec<Station>, slots: Vec<i32> }

impl Table {
    fn new() -> Table {
        Table { stations: Vec::new(), slots: vec![0; SLOTS] }
    }

    fn find(&mut self, hash: u64, name: &[u8]) -> usize {
        let mut slot = hash as usize & (SLOTS - 1);
        loop {
            let i = self.slots[slot];
            if i == 0 {
                assert!(self.stations.len() < SLOTS / 2, "too many names");
                self.stations.push(Station { name: name.to_vec(), hash, low: 999, high: -999, total: 0, count: 0 });
                self.slots[slot] = self.stations.len() as i32;
                return self.stations.len() - 1;
            }
            let i = i as usize - 1;
            if self.stations[i].hash == hash && is_name(&self.stations[i].name, name) {
                return i;
            }
            slot = (slot + 1) & (SLOTS - 1);
        }
    }

    fn add(&mut self, i: usize, low: i64, high: i64, total: i64, count: i64) {
        let s = &mut self.stations[i];
        s.low = s.low.min(low);
        s.high = s.high.max(high);
        s.total += total;
        s.count += count;
    }

    fn read_lines(&mut self, b: &[u8], from: usize, to: usize, end: usize) {
        let mut at = from;
        while at < to && at < end {
            let start = at;
            let mut hash = 2166136261;
            let mut c = b[at];
            while c != b';' {
                hash = ((hash ^ c as u64) * 16777619) & 0xFFFFFFFF;
                at += 1;
                c = b[at];
            }
            let n = at - start;
            at += 1;
            let minus = b[at] == b'-';
            if minus { at += 1; }
            let mut value = 0;
            c = b[at];
            while c != b'\n' {
                if c != b'.' { value = value * 10 + (c as i64 - 48); }
                at += 1;
                c = b[at];
            }
            at += 1;
            if minus { value = -value; }
            let i = self.find(hash, &b[start..start + n]);
            self.add(i, value, value, value, 1);
        }
    }
}

fn is_name(name: &[u8], b: &[u8]) -> bool {
    if name.len() != b.len() {
        return false;
    }
    for i in 0..b.len() {
        if name[i] != b[i] {
            return false;
        }
    }
    true
}

fn scan(file: &File, from: usize, to: usize) -> Table {
    let mut table = Table::new();
    let mut chunk = vec![0; CHUNK];
    let mut at = from.saturating_sub(1);
    let mut skip = from > 0;
    while at < to {
        let mut end = file.read_at(&mut chunk, at as u64).expect("cannot read");
        while end > 0 && chunk[end - 1] != b'\n' { end -= 1; }
        assert!(end > 0, "a line has no end, or is too long");
        let mut start = 0;
        if skip {
            while chunk[start] != b'\n' { start += 1; }
            start += 1;
            skip = false;
        }
        table.read_lines(&chunk, start, to - at, end);
        at += end;
    }
    table
}

fn scan_all(file: &File, from: usize, to: usize, threads: usize) -> Table {
    if threads < 2 {
        return scan(file, from, to);
    }
    let middle = from + (to - from) / threads * (threads / 2);
    let (mut table, rest) = std::thread::scope(|s| {
        let t = s.spawn(|| scan_all(file, from, middle, threads / 2));
        let rest = scan_all(file, middle, to, threads - threads / 2);
        (t.join().expect("a thread failed"), rest)
    });
    for s in &rest.stations {
        let i = table.find(s.hash, &s.name);
        table.add(i, s.low, s.high, s.total, s.count);
    }
    table
}

fn show(tenths: i64) -> String {
    format!("{}{}.{}", if tenths < 0 { "-" } else { "" }, tenths.abs() / 10, tenths.abs() % 10)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!("error: usage: stations FILE [THREADS]");
        std::process::exit(1);
    }
    let file = File::open(&args[1]).expect("cannot read the file");
    let size = file.metadata().expect("cannot read the file").len() as usize;
    let mut table = scan_all(&file, 0, size, args.get(2).map_or(1, |n| n.parse().expect("not a number")));
    table.stations.sort_by(|a, b| a.name.cmp(&b.name));
    let mut out = String::new();
    for s in &table.stations {
        let mean = (s.total * 2 + s.count + 2000 * s.count) / (s.count * 2) - 1000;
        out += &format!("{}={}/{}/{}\n", String::from_utf8_lossy(&s.name), show(s.low), show(mean), show(s.high));
    }
    print!("{out}");
}
