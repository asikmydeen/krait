//! What `saanru` prints. The macros of std panic when nobody reads the output any more, as
//! after `saanru guide | head -1`. Those here take their names in every module, and end the
//! process then as SIGPIPE ends a native program: without a word, and with the status a
//! shell shows for it.

use std::borrow::Cow;
use std::fmt::Arguments;
use std::io::{self, ErrorKind, IsTerminal, Write};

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
    printed(Stdout.write_fmt(text));
}

/// The same for the parts of a text, of which one is of the program that runs and need not be UTF-8.
pub fn print_parts(parts: &[&[u8]]) {
    printed(Stdout.write_all(&parts.concat()));
}

fn printed(done: io::Result<()>) {
    if let Err(e) = done {
        eprintln!("error: cannot write the output: {}", e);
        std::process::exit(1);
    }
}

pub fn eprint(text: Arguments) {
    // Nobody can be told about another error.
    let _ = still_read(io::stderr().write_fmt(text));
}

/// `print_parts` for stderr.
pub fn eprint_parts(parts: &[&[u8]]) {
    let _ = still_read(io::stderr().write_all(&for_console(&parts.concat(), io::stderr())));
}

/// The console of Windows takes nothing but UTF-8.
fn for_console(text: &[u8], to: impl IsTerminal) -> Cow<'_, [u8]> {
    if !cfg!(windows) || !to.is_terminal() {
        return text.into();
    }
    match String::from_utf8_lossy(text) {
        Cow::Borrowed(shown) => shown.as_bytes().into(),
        Cow::Owned(shown) => shown.into_bytes().into(),
    }
}

/// Standard output for what a program prints in the interpreter.
pub struct Stdout;

impl Write for Stdout {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match for_console(bytes, io::stdout()) {
            Cow::Borrowed(bytes) => still_read(io::stdout().write(bytes)),
            Cow::Owned(shown) => still_read(io::stdout().write_all(&shown)).map(|_| bytes.len()),
        }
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
