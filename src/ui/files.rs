//! Files that go into a program because its CSS names them with `url()`, such as fonts. A program with a window has
//! their bytes in it: `packages/window.rs` makes an object file of them, since a text in C would take long to compile.
//! A page has them next to it. Each file has a number, in the order in which the program uses them.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

pub struct File {
    pub path: PathBuf,
    pub bytes: Vec<u8>,
    /// What it is called next to a page.
    pub name: String,
}

#[derive(Default)]
pub struct Files {
    all: Vec<File>,
}

thread_local!(static KEPT: RefCell<Vec<File>> = const { RefCell::new(Vec::new()) });

impl Files {
    /// Reads a file that is not there yet, and returns its number.
    pub fn add(&mut self, path: &Path) -> Result<usize, String> {
        crate::loader::seen::note(path);
        let path = path.canonicalize().map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
        if let Some(i) = self.all.iter().position(|f| f.path == path) {
            return Ok(i);
        }
        let bytes = std::fs::read(&path).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
        // One that needs no quotes in an address, and that no other one has.
        let plain: String = path.file_name().unwrap_or_default().to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '-' }).collect();
        let is_taken = self.all.iter().any(|f| f.name.eq_ignore_ascii_case(&plain));
        let name = if is_taken { format!("{}-{}", self.all.len(), plain) } else { plain };
        self.all.push(File { path, bytes, name });
        Ok(self.all.len() - 1)
    }

    pub fn bytes(&self, i: usize) -> &[u8] {
        &self.all[i].bytes
    }

    /// What stands in `url()` in the CSS of a page. It changes with what is in the file.
    pub fn address(&self, i: usize) -> String {
        format!("{}?v={}", self.all[i].name, crate::web::mark(&self.all[i].bytes))
    }

    pub fn paths(&self) -> Vec<PathBuf> {
        self.all.iter().map(|f| f.path.clone()).collect()
    }

    /// For whoever builds the program. It is what the last program had.
    pub fn keep(self) {
        KEPT.set(self.all);
    }
}

pub fn take() -> Vec<File> {
    KEPT.take()
}

#[cfg(test)]
mod tests {
    use super::super::css::{value, written, Token};
    use super::*;

    #[test]
    fn an_address_is_one_text() {
        let wanted = vec![Token::Function("url".to_string()), Token::Text("../a b/x(1.png".to_string()), Token::Close(')')];
        for text in ["url(../a b/x(1.png)", "url( ../a b/x(1.png )", "url(\"../a b/x(1.png\")", "url( '../a b/x(1.png')"] {
            assert_eq!(value(text).unwrap(), wanted, "{}", text);
        }
        assert_eq!(written(&wanted), "url(\"../a b/x(1.png\")");
    }

    #[test]
    fn a_file_has_one_number_and_a_name_of_its_own() {
        let dir = std::env::temp_dir().join(format!("saanru-named-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("b")).unwrap();
        for (name, text) in [("In ter.ttf", "one"), ("b/In ter.ttf", "two")] {
            std::fs::write(dir.join(name), text).unwrap();
        }
        let mut files = Files::default();
        assert_eq!(files.add(&dir.join("In ter.ttf")), Ok(0));
        assert_eq!(files.add(&dir.join("b/In ter.ttf")), Ok(1));
        assert_eq!(files.add(&dir.join("b/../In ter.ttf")), Ok(0));
        assert_eq!((files.bytes(1), files.all[0].name.as_str(), files.all[1].name.as_str()), (&b"two"[..], "In-ter.ttf", "1-In-ter.ttf"));
        assert!(files.address(1).starts_with("1-In-ter.ttf?v="));
        assert!(files.add(&dir.join("no.ttf")).unwrap_err().starts_with("cannot read "));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
