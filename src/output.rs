//! What `krait` prints. The macros of std panic when nobody reads the output any more, as
//! after `krait guide | head -1`. Those here take their names in every module, and end the
//! process then as SIGPIPE ends a native program: without a word, and with the status a
//! shell shows for it.

use std::fmt::Arguments;
use std::io::{self, ErrorKind, Write};

/// 128 and the number of SIGPIPE.
const NOBODY_READS: i32 = 141;

macro_rules! print {
    ($($text:tt)*) => { $crate::output::print(format_args!($($text)*)) };
}

macro_rules! println {
    ($($text:tt)*) => { $crate::output::print(format_args!("{}\n", format_args!($($text)*))) };
}

macro_rules! eprintln {
    ($($text:tt)*) => { $crate::output::eprint(format_args!("{}\n", format_args!($($text)*))) };
}

pub fn print(text: Arguments) {
    if let Err(e) = Stdout.write_fmt(text) {
        eprintln!("error: cannot write the output: {}", e);
        std::process::exit(1);
    }
}

pub fn eprint(text: Arguments) {
    // Nobody can be told about another error.
    let _ = still_read(io::stderr().write_fmt(text));
}

/// Standard output for what a program prints in the interpreter.
pub struct Stdout;

impl Write for Stdout {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        still_read(io::stdout().write(bytes))
    }

    fn flush(&mut self) -> io::Result<()> {
        still_read(io::stdout().flush())
    }
}

fn still_read<T>(done: io::Result<T>) -> io::Result<T> {
    if done.as_ref().is_err_and(|e| e.kind() == ErrorKind::BrokenPipe) {
        std::process::exit(NOBODY_READS);
    }
    done
}
