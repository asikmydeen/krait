//! `saanru preview`: opens a program with a small window beside it, in which one chooses how large its window is, what covers it, and how large letters are. That window says
//! what does not fit there, and at which other widths something does not. After each change of a file the program starts anew with the same choices.
//!
//! Both are children of this process. The one that is looked at is an ordinary program with `std/ui/preview.snru` in it. Its stdin is a connection with this process:
//! steps go there, a line for each, and it says how large it is. The small window is `tools/preview`, a program of its own.

use std::process::ExitCode;

use crate::flags::Line;

/// While this is set, `saanru run` builds a program that listens to this process.
const ASKED: &str = "SAANRU_UI_PREVIEW";
/// Where a window opens, from the upper left corner of the screen on.
#[cfg(unix)]
const AT: &str = "SAANRU_UI_AT";

pub fn is_on() -> bool {
    std::env::var_os(ASKED).is_some()
}

/// What the flags say about the window, as steps, and the same for the small window.
#[cfg_attr(not(unix), allow(dead_code))]
struct Start {
    steps: Vec<String>,
    told: Vec<String>,
    picture: Option<String>,
}

fn start(line: &Line) -> Result<Start, String> {
    let size = line.value("--size").unwrap_or("393x852");
    let pair = size.split_once('x').and_then(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?))).filter(|(w, h)| (100..=10_000).contains(w) && (100..=10_000).contains(h));
    let Some((wide, high)) = pair else {
        return Err(format!("`--size` takes a width and a height in pixels, such as `393x852`, not `{}`", size));
    };
    let text = line.value("--text").unwrap_or("100");
    let Some(text) = text.parse::<u32>().ok().filter(|t| (50..=400).contains(t)) else {
        return Err(format!("`--text` takes a number from 50 to 400, in percent, not `{}`", text));
    };
    let mut steps = vec![format!("size {} {}", wide, high), format!("text {}", text)];
    let mut told = vec![format!("text {}", text)];
    let is_low = wide > high;
    if line.has("--camera") {
        let covered = if wide.min(high) >= 600 { "0 24 0 20" } else if is_low { "59 0 59 21" } else { "0 59 0 34" };
        steps.push(format!("covered {}", covered));
        told.push("camera".to_string());
    }
    if line.has("--keyboard") {
        steps.push(format!("keyboard {}", if is_low { high / 2 } else { high * 2 / 5 }));
        told.push("keyboard".to_string());
    }
    if line.has("--dark") {
        steps.push("dark".to_string());
        told.push("dark".to_string());
    }
    if line.has("--touch") {
        steps.push("touch 1".to_string());
        told.push("touch 1".to_string());
    }
    Ok(Start { steps, told, picture: line.value("--picture").map(str::to_string) })
}

#[cfg(not(unix))]
pub fn run(line: &Line) -> Result<ExitCode, String> {
    let Start { .. } = start(line)?;
    Err("`saanru preview` needs a system on which windows can be opened: macOS or Linux".to_string())
}

#[cfg(unix)]
pub fn run(line: &Line) -> Result<ExitCode, String> {
    unix::run(line)
}

#[cfg(unix)]
mod unix {
    use super::{start, Start, ASKED, AT};
    use crate::flags::Line;
    use std::collections::BTreeMap;
    use std::ffi::OsString;
    use std::io::{BufRead, BufReader, Write};
    use std::os::{fd::OwnedFd, unix::net::UnixStream};
    use std::path::{Path, PathBuf};
    use std::process::{Child, ChildStdin, Command, ExitCode, Stdio};
    use std::sync::mpsc::{channel, Receiver, Sender};
    use std::sync::{Arc, Mutex};

    /// For tests: what a user does in the small window, as a play. Then no window comes to the front.
    const PLAY: &str = "SAANRU_PREVIEW_PLAY";

    const PANEL: [(&str, &str); 3] = [
        ("saanru.toml", include_str!("../tools/preview/saanru.toml")),
        ("src/main.snru", include_str!("../tools/preview/src/main.snru")),
        ("src/app.css", include_str!("../tools/preview/src/app.css")),
    ];

    enum Event {
        /// A file is another one, and then whether the program is right.
        Changed,
        Checked(bool),
        /// What the program with this number says, and how it ended.
        Said(usize, String),
        Ended(usize, Option<i32>),
        /// What the user chose in the small window, and that it is closed.
        Chosen(String),
        Closed,
        /// What does not fit at every width, for the program with this number.
        Swept(usize, String),
    }

    /// A child, which another thread waits for.
    type Shared = Arc<Mutex<Child>>;

    fn kill(c: &Shared) {
        if let Ok(mut c) = c.lock() { let _ = c.kill(); }
    }

    /// Waits for the end of `c` without holding it all the time, so that it can be killed.
    fn wait(c: &Shared) -> Option<i32> {
        loop {
            match c.lock().map(|mut c| c.try_wait()) {
                Ok(Ok(Some(status))) => return status.code(),
                Ok(Ok(None)) => std::thread::sleep(std::time::Duration::from_millis(30)),
                _ => return None,
            }
        }
    }

    struct Running {
        number: usize,
        child: Shared,
        to: UnixStream,
    }

    impl Running {
        fn tell(&mut self, step: &str) {
            let _ = self.to.write_all(format!("{}\n", step).as_bytes());
        }
    }

    struct Hub {
        saanru: PathBuf,
        files: Vec<String>,
        program: Vec<OsString>,
        events: Sender<Event>,
        count: usize,
        now: Option<Running>,
        /// The one that takes its place once it says something.
        next: Option<Running>,
        sweep: Option<Shared>,
        panel: ChildStdin,
        /// The last step of each kind.
        steps: BTreeMap<String, String>,
        is_over: bool,
    }

    /// Steps about the same thing have the same key.
    fn key(step: &str) -> &str {
        match step.split(' ').next().unwrap_or("") {
            "light" => "dark",
            k => k,
        }
    }

    impl Hub {
        fn run_saanru(&self, command: &str) -> Command {
            let mut c = Command::new(&self.saanru);
            c.arg(command);
            c
        }

        fn tell_panel(&mut self, line: &str) {
            let _ = self.panel.write_all(format!("{}\n", line).as_bytes());
        }

        /// Starts the program as it is now. The one before goes on until this one has a window.
        fn begin(&mut self) -> Result<(), String> {
            let (ours, theirs) = UnixStream::pair().map_err(|e| format!("cannot connect with the program: {}", e))?;
            let mut c = self.run_saanru("run");
            c.args(&self.files).arg("--").args(&self.program).env(ASKED, "1").env(AT, "480 60").stdin(Stdio::from(OwnedFd::from(theirs)));
            if std::env::var_os(PLAY).is_some() { c.env("SAANRU_UI_PLAY", "wait 1"); }
            let child = Arc::new(Mutex::new(c.spawn().map_err(|e| format!("cannot start `saanru run`: {}", e))?));
            self.count += 1;
            let number = self.count;
            let from = ours.try_clone().map_err(|e| e.to_string())?;
            let events = self.events.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(from).lines() {
                    let Ok(line) = line else { break };
                    if events.send(Event::Said(number, line)).is_err() { break; }
                }
            });
            let (events, waited) = (self.events.clone(), child.clone());
            std::thread::spawn(move || {
                let code = wait(&waited);
                let _ = events.send(Event::Ended(number, code));
            });
            if let Some(old) = self.next.replace(Running { number, child, to: ours }) { kill(&old.child); }
            Ok(())
        }

        /// Looks at all widths, for the program that runs now.
        fn look_everywhere(&mut self, number: usize) {
            let (events, files, program, saanru) = (self.events.clone(), self.files.clone(), self.program.clone(), self.saanru.clone());
            let Ok((child, answer)) = crate::sizes::begin(&saanru, &files, &program) else { return };
            let child = Arc::new(Mutex::new(child));
            self.sweep = Some(child.clone());
            std::thread::spawn(move || {
                if wait(&child) != Some(0) { return; }
                if let Some(text) = answer.read() { let _ = events.send(Event::Swept(number, text)); }
            });
        }

        fn end_sweep(&mut self) {
            if let Some(c) = self.sweep.take() { kill(&c); }
        }

        fn handle(&mut self, e: Event) -> Result<(), String> {
            match e {
                Event::Changed => {
                    self.end_sweep();
                    self.tell_panel("state looking at the change");
                }
                Event::Checked(false) => self.tell_panel("state it does not compile, the terminal says why"),
                Event::Checked(true) => {
                    self.tell_panel("state compiling");
                    self.begin()?;
                }
                Event::Said(number, line) => {
                    if self.next.as_ref().is_some_and(|n| n.number == number) {
                        let mut new = self.next.take();
                        if let Some(n) = &mut new { self.steps.values().for_each(|s| n.tell(s)); }
                        if let Some(old) = std::mem::replace(&mut self.now, new) { kill(&old.child); }
                        self.tell_panel("changed");
                        self.tell_panel("state running");
                        self.look_everywhere(number);
                    }
                    if self.now.as_ref().is_some_and(|n| n.number == number) {
                        // The user can move the window too, and make it larger.
                        let mut words = line.split(['\t', ' ']);
                        match (words.next(), words.next(), words.next()) {
                            (Some("at"), ..) => { self.steps.insert("at".to_string(), line); }
                            (Some("fit"), Some(w), Some(h)) => {
                                self.steps.insert("size".to_string(), format!("size {} {}", w, h));
                                self.tell_panel(&line);
                            }
                            _ => {}
                        }
                    }
                }
                Event::Ended(number, code) => {
                    if self.next.as_ref().is_some_and(|n| n.number == number) {
                        self.next = None;
                        self.tell_panel("state the program did not open a window, the terminal says more");
                    } else if self.now.as_ref().is_some_and(|n| n.number == number) {
                        self.now = None;
                        // The user closed it, or it stopped with an error, after which one can go on.
                        if code == Some(0) { self.is_over = true; } else { self.tell_panel("state the program has stopped, the terminal says why"); }
                    }
                }
                Event::Chosen(step) => {
                    self.steps.insert(key(&step).to_string(), step.clone());
                    if let Some(n) = &mut self.now { n.tell(&step); }
                }
                Event::Closed => self.is_over = true,
                Event::Swept(number, text) => {
                    if self.now.as_ref().is_some_and(|n| n.number == number) {
                        text.lines().filter(|l| !l.is_empty()).for_each(|l| self.tell_panel(&format!("range {}", l)));
                        self.tell_panel("swept");
                    }
                }
            }
            Ok(())
        }
    }

    /// The small window as a program in a folder of its own, which is the same for each version of it.
    fn panel_file() -> Result<PathBuf, String> {
        let all: String = PANEL.iter().map(|(name, text)| format!("{}\n{}", name, text)).collect();
        let root = crate::cache::root().ok_or("there is no place for a cache; SAANRU_CACHE sets one")?;
        let dir = root.join(format!("preview-{}", &crate::lock::sha256(all.as_bytes())[..16]));
        for (name, text) in PANEL {
            let to = dir.join(name);
            if std::fs::read_to_string(&to).is_ok_and(|old| old == text) { continue; }
            let parent = to.parent().unwrap_or(Path::new("."));
            crate::cache::private_dir(parent).and_then(|()| std::fs::write(&to, text)).map_err(|e| crate::cache::denied(&root, &e))?;
        }
        Ok(dir.join("src/main.snru"))
    }

    fn picture(saanru: &Path, line: &Line, start: &Start, to: &str) -> Result<ExitCode, String> {
        let play = [start.steps.clone(), vec!["wait 150".to_string(), "settle".to_string(), format!("shot {}", to), "quit".to_string()]].concat().join(";");
        if to.contains([';', ' ']) {
            return Err(format!("`--picture` takes a path without `;` and spaces, not `{}`", to));
        }
        let status = Command::new(saanru).arg("run").args(&line.files).arg("--").args(&line.program).env(ASKED, "1").env("SAANRU_UI_PLAY", play).stdin(Stdio::null()).status();
        let status = status.map_err(|e| format!("cannot start `saanru run`: {}", e))?;
        if status.success() { println!("made {}", to); }
        Ok(status.code().and_then(|c| u8::try_from(c).ok()).map_or(ExitCode::FAILURE, ExitCode::from))
    }

    pub fn run(line: &Line) -> Result<ExitCode, String> {
        let start = start(line)?;
        let saanru = std::env::current_exe().map_err(|e| format!("cannot find `saanru` itself: {}", e))?;
        if let Some(to) = &start.picture { return picture(&saanru, line, &start, to); }
        let (events, all): (Sender<Event>, Receiver<Event>) = channel();
        let mut panel = Command::new(&saanru);
        panel.arg("run").arg(panel_file()?).env(AT, "60 60").stdin(Stdio::piped()).stdout(Stdio::piped());
        if let Some(play) = std::env::var_os(PLAY) { panel.env("SAANRU_UI_PLAY", play); }
        let mut panel = panel.spawn().map_err(|e| format!("cannot start `saanru run`: {}", e))?;
        let (Some(mut to), Some(from)) = (panel.stdin.take(), panel.stdout.take()) else { return Err("the small window has no stdin".to_string()) };
        for t in &start.told { let _ = to.write_all(format!("{}\n", t).as_bytes()); }
        let chosen = events.clone();
        std::thread::spawn(move || {
            for l in BufReader::new(from).lines() {
                let Ok(l) = l else { break };
                if chosen.send(Event::Chosen(l)).is_err() { return; }
            }
            let _ = chosen.send(Event::Closed);
        });
        let steps = start.steps.iter().map(|s| (key(s).to_string(), s.clone())).collect();
        let mut hub = Hub { saanru, files: line.files.clone(), program: line.program.clone(), events: events.clone(), count: 0, now: None, next: None, sweep: None, panel: to, steps, is_over: false };
        std::thread::spawn(move || {
            let mut code = ExitCode::SUCCESS;
            while !hub.is_over {
                let Ok(e) = all.recv() else { break };
                if let Err(why) = hub.handle(e) {
                    eprintln!("error: {}", why);
                    code = ExitCode::FAILURE;
                    break;
                }
            }
            hub.end_sweep();
            [hub.now.take(), hub.next.take()].into_iter().flatten().for_each(|n| kill(&n.child));
            let _ = panel.kill();
            let _ = panel.wait();
            // The thread that waits for changes knows nothing of this.
            std::process::exit(i32::from(code != ExitCode::SUCCESS));
        });
        // The checker notes which files it reads, on this thread.
        let explicit = line.files.first().map(String::as_str);
        let mut is_first = true;
        loop {
            crate::ast::reset_source_locations();
            crate::watch::start();
            let file = match crate::check_entry(explicit) {
                Ok(f) => Some(f),
                Err(code) if is_first => return Ok(code),
                Err(_) => None,
            };
            let is_right = file.is_some_and(|f| {
                crate::watch::note(Path::new(&f));
                crate::check_once(&f, false, true, &crate::Policies::default(), &mut crate::Timings::new(false), None)
            });
            is_first = false;
            let _ = events.send(Event::Checked(is_right));
            crate::watch::wait_for_change();
            let _ = events.send(Event::Changed);
        }
    }
}
