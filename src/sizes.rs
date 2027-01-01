//! `saanru sizes`: looks at a program with windows at every width, high and low, and with letters up to three times as large, and says what does not fit there. The
//! program does that itself, with the fonts of this computer, in place of opening its windows: see `std/ui/sizes.snru`.

use std::ffi::OsString;
use std::process::{Command, ExitCode};

use crate::flags::Line;

/// This tells the program what is asked, and where the answer goes. While it is set, `saanru run` builds a program that answers.
pub const ASKED: &str = "SAANRU_UI_SIZES";

/// From the narrowest phone to a wide screen, upright and on its side, and up to the largest letters that a phone offers.
const WIDTHS: [&str; 2] = ["320", "2200"];
const HEIGHTS: &str = "700,360";
const TEXTS: &str = "100,130,200,300";

/// The answer, once the program has ended.
#[cfg(unix)]
pub struct Answer {
    file: std::path::PathBuf,
    _folder: crate::Scratch,
}

#[cfg(unix)]
impl Answer {
    /// Without how many there are, and a line for each size of letters.
    pub fn read(&self) -> Option<String> {
        let text = std::fs::read_to_string(&self.file).ok()?;
        Some(text.lines().skip(1 + TEXTS.split(',').count()).map(|l| format!("{}\n", l)).collect())
    }
}

/// Starts the program with a question. As in a play, no window comes to the front, and none needs a screen.
fn asks(saanru: &std::path::Path, asked: String) -> Command {
    let mut c = Command::new(saanru);
    c.arg("run").env(ASKED, asked).env("SAANRU_UI_PLAY", "wait 1");
    c
}

/// What is asked with the usual sizes, for `saanru preview`: a line for each range of widths.
#[cfg(unix)]
pub fn begin(saanru: &std::path::Path, files: &[String], program: &[OsString]) -> Result<(std::process::Child, Answer), String> {
    let folder = crate::Scratch::temporary("sizes")?;
    let file = folder.0.join("answer");
    let asked = format!("{}\n{} {} {} {} columns", file.display(), WIDTHS[0], WIDTHS[1], HEIGHTS, TEXTS);
    let null = std::process::Stdio::null;
    let child = asks(saanru, asked).args(files).arg("--").args(program).stdin(null()).stdout(null()).stderr(null()).spawn();
    Ok((child.map_err(|e| format!("cannot start `saanru run`: {}", e))?, Answer { file, _folder: folder }))
}

pub fn run(line: &Line) -> Result<ExitCode, String> {
    let json = line.has("--json");
    let [from, to] = [("--from", WIDTHS[0]), ("--to", WIDTHS[1])].map(|(flag, other)| numbers(line, flag, other, 1, 100, 20_000));
    let (from, to) = (from?, to?);
    if from[0] > to[0] {
        return Err(format!("`--from {}` is more than `--to {}`", from[0], to[0]));
    }
    let heights = numbers(line, "--height", HEIGHTS, 8, 100, 20_000)?;
    let texts = numbers(line, "--text", TEXTS, 8, 50, 1_000)?;
    let scratch = crate::Scratch::temporary("sizes")?;
    let answer = scratch.0.join("answer");
    let listed = |all: &[u32]| all.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
    let asked = format!("{}\n{} {} {} {} {}{}", answer.display(), from[0], to[0], listed(&heights), listed(&texts), if json { "json" } else { "text" }, if line.has("--touch") { " touch" } else { "" });
    let saanru = std::env::current_exe().map_err(|e| format!("cannot find `saanru` itself: {}", e))?;
    let mut command = asks(&saanru, asked);
    if json { command.arg("--json"); }
    command.args(&line.files).arg("--").args::<_, &OsString>(&line.program);
    let status = command.status().map_err(|e| format!("cannot start `saanru run`: {}", e))?;
    if !status.success() {
        return Ok(ExitCode::from(status.code().and_then(|c| u8::try_from(c).ok()).unwrap_or(2)));
    }
    let Ok(answer) = std::fs::read_to_string(&answer) else {
        return Err("the program ended without opening a window, so there is nothing to look at; `saanru sizes` is for programs that call `std::ui::run`".to_string());
    };
    let mut lines = answer.lines();
    // How many there are, and which windows it was: none is smaller than the program lets it be.
    let first: Vec<&str> = lines.next().unwrap_or("").split(' ').collect();
    let [count, from, to, heights] = first[..] else { return Err("the program did not say all that it found".to_string()) };
    let count: usize = count.parse().unwrap_or(0);
    let fits: Vec<&str> = lines.by_ref().take(texts.len()).collect();
    lines.for_each(|l| println!("{}", l));
    if !json {
        let windows = format!("{} to {} px wide and {} px high", from, to, and(heights));
        if count == 0 {
            println!("Everything fits in windows {}, with {} % letters.", windows, and(&listed(&texts)));
        } else {
            println!("\n{} in windows {}. Everything fits with", if count == 1 { "1 thing does not fit".to_string() } else { format!("{} things do not fit", count) }, windows);
            fits.iter().for_each(|l| println!("  {}", l));
        }
    }
    Ok(if count == 0 { ExitCode::SUCCESS } else { ExitCode::from(1) })
}

/// The numbers of a flag with `,` between them, each within its limits.
fn numbers(line: &Line, flag: &'static str, other: &str, most: usize, least: u32, top: u32) -> Result<Vec<u32>, String> {
    let text = line.value(flag).unwrap_or(other);
    let all: Option<Vec<u32>> = text.split(',').map(|n| n.trim().parse().ok().filter(|n| (least..=top).contains(n))).collect();
    all.filter(|a| a.len() <= most).ok_or_else(|| {
        let what = if most == 1 { format!("a number from {} to {}", least, top) } else { format!("numbers from {} to {} with `,` between them, {} at most", least, top, most) };
        format!("`{}` takes {}, not `{}`", flag, what, text)
    })
}

/// `700,360` as one says it.
fn and(all: &str) -> String {
    match all.rsplit_once(',') {
        Some((more, last)) => format!("{} and {}", more.replace(',', ", "), last),
        None => all.to_string(),
    }
}
