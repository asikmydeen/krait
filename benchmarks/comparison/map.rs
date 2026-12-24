use std::io::{self, Read, Write};

#[cfg(intensity)]
fn transform(x: u32) -> u32 {
    let green = (x >> 8) & 255;
    green * green
}

#[cfg(invert_byte)]
fn transform(x: u32) -> u32 {
    255 - (x & 255)
}

#[cfg(tone)]
fn transform(x: u32) -> u32 {
    let v = x % 65521;
    v * v + 13
}

fn main() -> io::Result<()> {
    let mut bytes = Vec::with_capacity(4194304 + 1);
    io::stdin().read_to_end(&mut bytes)?;
    for word in bytes.chunks_exact_mut(4) {
        let x = u32::from_le_bytes(word.try_into().unwrap());
        word.copy_from_slice(&transform(x).to_le_bytes());
    }
    io::stdout().write_all(&bytes)
}
