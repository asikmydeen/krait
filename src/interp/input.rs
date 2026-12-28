//! What a program reads piece by piece: a file, what comes in on stdin, or a text. This is
//! `runtime/input.c` for the interpreter, and has to do the same.

use super::tasks::Queue;
use std::cell::RefCell;
use std::io::{ErrorKind, Read, Result};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender};

/// How much comes at once.
const ROOM: usize = 65536;

/// What to read.
pub enum Ask {
    /// Up to the next `\n`.
    Line,
    /// So many bytes, or less where a character would be cut.
    Chunk(usize),
    /// Everything.
    Rest,
}

pub enum Source {
    Here(Box<dyn Read + Send>),
    /// The thread with this number has it. It reads the next piece when it is told to, and says
    /// that it begins: see `Doors` in `tasks.rs`.
    Away(usize, Sender<()>, Receiver<()>),
}

/// All copies of a reader have the same one.
pub type Shared = Rc<RefCell<Input>>;

pub struct Input {
    name: String,
    /// Where more comes from, until the end or an error.
    pub source: Option<Source>,
    /// It is no file on a disk, and may have to wait for more.
    pub slow: bool,
    /// The last piece from a thread was not there yet when that began to read.
    pub late: bool,
    why: Option<String>,
    /// Those from `at` on were read and not given yet.
    bytes: Vec<u8>,
    at: usize,
    /// What there is so far of what somebody reads, and whether that is all of it.
    begun: Vec<u8>,
    whole: bool,
    /// A task is in the middle of reading, and these want to be next.
    pub busy: bool,
    pub turns: Queue,
}

// Nothing compares or prints them. This is for what `Value` derives.
impl PartialEq for Input {
    fn eq(&self, other: &Input) -> bool {
        std::ptr::eq(self, other)
    }
}

impl std::fmt::Debug for Input {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.name)
    }
}

impl Input {
    fn new(name: &str, source: Option<Source>, slow: bool, bytes: Vec<u8>) -> Input {
        Input { name: name.to_string(), source, slow, late: false, why: None, bytes, at: 0, begun: Vec::new(), whole: false, busy: false, turns: Queue::default() }
    }

    pub fn open(path: &str) -> Input {
        let opened = std::fs::File::open(path).and_then(|f| {
            let of = f.metadata()?;
            // Unix opens a folder, and refuses to read it.
            if of.is_dir() { Err(std::io::Error::from_raw_os_error(21)) } else { Ok((f, !of.is_file())) }
        });
        match opened {
            Ok((f, slow)) => Input::new(path, Some(Source::Here(Box::new(f))), slow, Vec::new()),
            Err(e) => Input { why: Some(e.to_string()), ..Input::new(path, None, false, Vec::new()) },
        }
    }

    pub fn stdin() -> Input {
        Input::new("stdin", Some(Source::Here(Box::new(std::io::stdin()))), !stdin_is_file(), Vec::new())
    }

    pub fn text(text: &str) -> Input {
        Input::new("text", None, false, text.as_bytes().to_vec())
    }

    /// What went wrong.
    pub fn why(&self) -> Option<String> {
        self.why.as_ref().map(|why| format!("cannot read {}: {}", self.name, why))
    }

    /// Adds the next `n` bytes to what somebody reads.
    fn begin(&mut self, n: usize) {
        self.begun.extend_from_slice(&self.bytes[self.at..self.at + n]);
        self.at += n;
    }

    /// Takes what is there of what `ask` is about, and says whether that is all of it.
    pub fn take(&mut self, ask: &Ask) -> bool {
        let there = self.bytes.len() - self.at;
        match ask {
            Ask::Line => {
                let end = self.bytes[self.at..].iter().position(|b| *b == b'\n');
                self.begin(end.unwrap_or(there));
                if end.is_some() {
                    self.at += 1;
                    if self.begun.last() == Some(&b'\r') {
                        self.begun.pop();
                    }
                    self.whole = true;
                }
            }
            Ask::Chunk(most) => {
                // One character that is longer than the chunk: all of it.
                let begun = self.begun.len();
                let want = if begun > 0 && cut(&self.begun) == begun { (*most).max(begun + 1) } else { *most };
                self.begin(there.min(want - begun));
                if self.begun.len() == want {
                    let cut = cut(&self.begun);
                    if cut == want {
                        return self.at < self.bytes.len() && self.take(ask);
                    }
                    let back = self.begun.split_off(want - cut);
                    self.bytes.splice(self.at..self.at, back);
                    self.whole = true;
                }
            }
            Ask::Rest => self.begin(there),
        }
        self.whole
    }

    /// Whoever was in the middle of reading has to stop. The next one starts where it did.
    pub fn give_back(&mut self) {
        self.bytes.splice(..self.at, self.begun.drain(..));
        self.at = 0;
    }

    /// Ends what `take` has begun: the text, `None` at the end, or that there was an error.
    pub fn give(&mut self, ask: &Ask) -> std::result::Result<Option<Vec<u8>>, ()> {
        let (text, whole) = (std::mem::take(&mut self.begun), std::mem::take(&mut self.whole));
        match ask {
            // What an error cut off is no line.
            Ask::Line | Ask::Rest if !whole && self.why.is_some() => Err(()),
            Ask::Chunk(_) if text.is_empty() && self.why.is_some() => Err(()),
            Ask::Rest => Ok(Some(text)),
            _ => Ok(Some(text).filter(|t| whole || !t.is_empty())),
        }
    }

    /// Reads the next piece, and says whether there was one.
    pub fn more(&mut self) -> bool {
        match &mut self.source {
            Some(Source::Here(from)) => {
                let piece = piece(from);
                self.arrived(piece)
            }
            _ => false,
        }
    }

    pub fn arrived(&mut self, piece: Result<Vec<u8>>) -> bool {
        let mut piece = piece.unwrap_or_else(|e| {
            self.why = Some(e.to_string());
            Vec::new()
        });
        if piece.is_empty() {
            self.source = None;
            return false;
        }
        // There is something left only if it was given back while a thread was reading.
        piece.splice(..0, self.bytes.drain(self.at..));
        self.bytes = piece;
        self.at = 0;
        true
    }
}

/// Whether stdin is a file on a disk, of which the next piece is always there.
#[cfg(unix)]
fn stdin_is_file() -> bool {
    use std::os::fd::AsFd;
    let copy = std::io::stdin().as_fd().try_clone_to_owned();
    copy.and_then(|fd| std::fs::File::from(fd).metadata()).is_ok_and(|of| of.is_file())
}

#[cfg(not(unix))]
fn stdin_is_file() -> bool {
    false
}

/// The next bytes from `from`, none at the end.
pub fn piece(from: &mut Box<dyn Read + Send>) -> Result<Vec<u8>> {
    let mut bytes = vec![0; ROOM];
    loop {
        match from.read(&mut bytes) {
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            // Another program that has the same stdin may have made it one that does not wait.
            Err(e) if e.kind() == ErrorKind::WouldBlock => std::thread::sleep(std::time::Duration::from_millis(1)),
            read => {
                bytes.truncate(read?);
                return Ok(bytes);
            }
        }
    }
}

/// How many of the last bytes begin a character that goes on after them.
fn cut(text: &[u8]) -> usize {
    let begins = text.iter().rev().take(3).position(|b| b & 0xC0 != 0x80).map(|k| k + 1);
    let Some(k) = begins else { return 0 };
    let needs = match text[text.len() - k] {
        0xF8.. => 1,
        0xF0.. => 4,
        0xE0.. => 3,
        0xC0.. => 2,
        _ => 1,
    };
    if needs > k { k } else { 0 }
}
