//! What each command takes on its command line. Everything else is refused: a
//! typo in `--no-traps` must not look like a check that passed.

use crate::suggest::closest;
use std::ffi::{OsStr, OsString};

struct Command {
    name: &'static str,
    flags: &'static [&'static str],
    /// Flags with a value, and what stands for it in the usage text.
    values: &'static [(&'static str, &'static str)],
    /// How many files it takes.
    files: usize,
}

/// The first is a file, the others are arguments of the program it starts.
const PROGRAM: usize = usize::MAX;
/// As many as there are; each is a package or a word.
const MANY: usize = usize::MAX - 1;

const LINK: (&str, &str) = ("--link", "<lib>");
const CC_FLAGS: (&str, &str) = ("--cc-flags", "\"<flags>\"");
const EFFECTS: (&str, &str) = ("--allow-effects", "<none|print,files,...>");

const COMMANDS: &[Command] = &[
    Command { name: "run", flags: &["--no-check", "--json", "--interp", "--stats"], values: &[LINK, CC_FLAGS, ("--target", "<ios-simulator|ios>"), ("--device", "<name>")], files: PROGRAM },
    Command { name: "test", flags: &["--json", "--interp", "--list", "--exact", "--reuse"], values: &[LINK, CC_FLAGS, ("--filter", "<text>")], files: PROGRAM },
    Command {
        name: "build",
        flags: &[
            "--no-check", "--native", "--lto", "--memoize", "--parallel", "--lib", "--strict-exports", "--static",
            "--require-proved", "--require-contracts", "--no-traps", "--json",
        ],
        values: &[
            ("-o", "<output>"), ("--emit-c", "<path>"), ("--opt-level", "<0|1|2|3|s>"), CC_FLAGS, ("--gpu", "<fn,fn>"), LINK,
            ("--target", "<triple>"), ("--wasm-imports", "<name,name>"), EFFECTS,
        ],
        files: 1,
    },
    Command {
        name: "check",
        flags: &["--json", "--lib", "--watch", "--timings", "--incremental", "--require-proved", "--require-contracts", "--no-traps"],
        values: &[EFFECTS, ("--max-checks", "<n>")],
        files: 1,
    },
    Command { name: "audit", flags: &["--json", "--lib"], values: &[], files: 1 },
    Command { name: "contracts", flags: &["--json", "--lib"], values: &[], files: 1 },
    Command {
        name: "proofs",
        flags: &["--json", "--lib"],
        values: &[("-o", "<evidence.json>"), ("--verify", "<evidence.json>")],
        files: 1,
    },
    Command { name: "fmt", flags: &["--write"], values: &[], files: 1 },
    Command { name: "doc", flags: &[], values: &[("--out", "<dir>")], files: 1 },
    Command { name: "bind", flags: &[], values: &[("--only", "<a,b>"), ("--out", "<file.snru>"), CC_FLAGS], files: 1 },
    Command { name: "new", flags: &["--ui"], values: &[], files: 1 },
    Command { name: "install", flags: &["--offline", "--no-default-features"], values: &[("--features", "<a,b>")], files: MANY },
    Command { name: "remove", flags: &["--offline"], values: &[], files: MANY },
    Command { name: "update", flags: &["--offline"], values: &[], files: MANY },
    Command { name: "why", flags: &["--json"], values: &[], files: 1 },
    Command { name: "search", flags: &["--json", "--offline"], values: &[], files: MANY },
    Command { name: "publish", flags: &["--dry-run", "--offline"], values: &[("--registry", "<location>")], files: 0 },
    Command {
        name: "bundle",
        flags: &["--universal", "--json"],
        values: &[("-o", "<folder>"), ("--sign", "<identity>"), ("--notarize", "<profile>"), ("--target", "<platform>"), CC_FLAGS],
        files: 1,
    },
    Command { name: "preview", flags: &["--camera", "--keyboard", "--dark", "--touch"], values: &[("--size", "<w>x<h>"), ("--text", "<percent>"), ("--picture", "<file.png>")], files: PROGRAM },
    Command { name: "sizes", flags: &["--touch", "--json"], values: &[("--from", "<px>"), ("--to", "<px>"), ("--height", "<px,px>"), ("--text", "<percent,percent>")], files: PROGRAM },
    Command { name: "ui", flags: &["--watch"], values: &[], files: 1 },
    Command { name: "guide", flags: &[], values: &[], files: crate::guide::COUNT },
    // Editors name the way they talk to a server; there is only this one.
    Command { name: "lsp", flags: &["--stdio"], values: &[], files: 0 },
    Command { name: "help", flags: &[], values: &[], files: 1 },
    Command { name: "version", flags: &[], values: &[], files: 0 },
];

/// Commands that read their own arguments, with `unknown_in` for what they do not know.
const OTHERS: [&str; 7] = ["schema", "compute", "laws", "agent", "lock", "workspace", "toolchain"];

/// Flags that would do nothing without another one.
const NEEDS: &[(&str, &str, &str)] = &[
    ("--exact", "--filter", "--filter <text>"),
    ("--strict-exports", "--lib", "--lib"),
    ("--max-checks", "--watch", "--watch"),
    ("--static", "--target", "--target x86_64-unknown-linux-musl"),
    ("--device", "--target", "--target ios-simulator"),
];

/// The arguments of a command, taken apart.
#[derive(Default)]
pub struct Line {
    given: Vec<(String, String)>,
    /// What is no flag, and everything after `--`. Of `run` and `test` only the file, and only if it
    /// comes before `--`.
    pub files: Vec<String>,
    /// All the others of `run` and `test`: they are for the program, and can be any bytes.
    pub program: Vec<OsString>,
    /// Whether there is a `--`.
    pub dashes: bool,
}

impl Line {
    pub fn has(&self, flag: &str) -> bool {
        self.given.iter().any(|(f, _)| f == flag)
    }

    /// The value of `flag`; the first one if it was given again.
    pub fn value(&self, flag: &str) -> Option<&str> {
        self.given.iter().find(|(f, _)| f == flag).map(|(_, v)| v.as_str())
    }

    pub fn values(&self, flag: &'static str) -> impl Iterator<Item = &str> {
        self.given.iter().filter(move |(f, _)| f == flag).map(|(_, v)| v.as_str())
    }
}

/// Whether `a` is written like a flag. `-` and negative numbers are not.
fn is_flag(a: &str) -> bool {
    a.len() > 1 && a.starts_with('-') && !a[1..].starts_with(|c: char| c.is_ascii_digit() || c == '.')
}

/// An argument for `saanru` itself, which has to be text.
pub fn text(a: &OsStr) -> Result<&str, String> {
    a.to_str().ok_or_else(|| format!("`{}` is not UTF-8", a.to_string_lossy()))
}

/// The arguments of a command that reads them itself.
pub fn texts(args: &[OsString]) -> Result<Vec<String>, String> {
    args.iter().map(|a| text(a).map(str::to_string)).collect()
}

/// What comes before `--`: only that is for `saanru` itself.
pub fn own(args: &[OsString]) -> &[OsString] {
    &args[..args.iter().position(|a| a == "--").unwrap_or(args.len())]
}

/// Whether there is such a command; if not, the one that may have been meant.
pub fn command(name: &str) -> Result<(), Option<&'static str>> {
    let all = || COMMANDS.iter().map(|c| c.name).chain(OTHERS);
    if all().any(|c| c == name) {
        return Ok(());
    }
    Err(closest(name, all()).first().copied())
}

/// Takes the arguments of a command apart. The error says what is wrong with
/// them and how to write it.
pub fn read<A: AsRef<OsStr>>(name: &str, args: &[A]) -> Result<Line, String> {
    let Some(takes) = COMMANDS.iter().find(|c| c.name == name) else { return Ok(Line::default()) };
    let starts_program = takes.files == PROGRAM;
    let mut line = Line::default();
    let mut it = args.iter().map(AsRef::<OsStr>::as_ref);
    while let Some(a) = it.next() {
        if a == "--" {
            line.dashes = true;
            if starts_program {
                line.program.extend(it.map(OsStr::to_os_string));
            } else {
                line.files.extend(it.map(|f| text(f).map(str::to_string)).collect::<Result<Vec<_>, _>>()?);
            }
            break;
        }
        if starts_program && !line.files.is_empty() && !is_flag(&a.to_string_lossy()) {
            line.program.push(a.to_os_string());
            continue;
        }
        let a = text(a).map_err(|e| e + if starts_program { "; arguments for the program go after `--`" } else { "" })?;
        if !is_flag(a) {
            line.files.push(a.to_string());
        } else if takes.flags.contains(&a) {
            line.given.push((a.to_string(), String::new()));
        } else if let Some((flag, value)) = takes.values.iter().find(|(f, _)| *f == a) {
            // Flags for the C compiler begin with `-` themselves.
            match it.next().map(text).transpose()?.filter(|v| *flag == CC_FLAGS.0 || !is_flag(v)) {
                Some(v) => line.given.push((a.to_string(), v.to_string())),
                None => return Err(format!("`{}` needs a value; write `{} {}`", flag, flag, value)),
            }
        } else {
            return Err(unknown(takes, a));
        }
    }
    for (flag, other, add) in NEEDS {
        if line.has(flag) && !line.has(other) {
            return Err(format!("`{}` does nothing without `{}`; add `{}`", flag, other, add));
        }
    }
    if let Some(more) = line.files.get(takes.files) {
        return Err(match takes.files {
            0 => format!("`saanru {}` takes no arguments, but was given `{}`; leave it out", name, more),
            _ => format!("`saanru {}` takes one file, and `{}` is another; run it once for each", name, more),
        });
    }
    Ok(line)
}

/// What to say about a flag the command does not take.
fn unknown(takes: &Command, flag: &str) -> String {
    let own = || takes.flags.iter().copied().chain(takes.values.iter().map(|(f, _)| *f));
    let others: Vec<String> = COMMANDS
        .iter()
        .filter(|c| c.flags.contains(&flag) || c.values.iter().any(|(f, _)| *f == flag))
        .map(|c| format!("`saanru {}`", c.name))
        .collect();
    let with_value = flag.split_once('=').filter(|(f, _)| takes.values.iter().any(|(k, _)| k == f));
    let level = flag.strip_prefix("-O").filter(|_| own().any(|f| f == "--opt-level"));
    let fix = if let Some((f, v)) = with_value {
        format!("write `{} {}`", f, v)
    } else if let Some(n) = level {
        format!("write `--opt-level {}`", if n.is_empty() { "2" } else { n })
    } else if flag == "--release" && own().any(|f| f == CC_FLAGS.0) {
        "leave it out, native code is always optimized".to_string()
    } else if let Some(o) = own().find(|o| matches!((flag, *o), ("--output" | "--out", "-o") | ("--output" | "-o", "--out"))) {
        format!("did you mean `{}`?", o)
    } else if own().next().is_none() {
        format!("`saanru {}` takes none", takes.name)
    } else if let Some((last, more)) = others.split_last() {
        let list = if more.is_empty() { format!("{} does", last) } else { format!("{} and {} do", more.join(", "), last) };
        format!("`saanru {}` does not have it, {}", takes.name, list)
    } else if let Some(c) = closest(flag, own()).first() {
        format!("did you mean `{}`?", c)
    } else if takes.files == PROGRAM {
        return format!("unknown flag `{}`; arguments for the program go after `--`, as in `saanru {} f.snru -- {}`", flag, takes.name, flag);
    } else {
        format!("`saanru {}` takes {}", takes.name, own().collect::<Vec<_>>().join(", "))
    };
    let end = match (takes.files == PROGRAM, fix.ends_with('?')) {
        (false, _) => "",
        (true, true) => " Arguments for the program go after `--`",
        (true, false) => ". Arguments for the program go after `--`",
    };
    format!("unknown flag `{}`; {}{}", flag, fix, end)
}

/// The same for a command that reads its own arguments: `help` names its flags.
pub fn unknown_in(help: &str, flag: &str) -> String {
    let known = help.split(|c: char| c != '-' && !c.is_ascii_alphanumeric()).filter(|w| is_flag(w));
    match closest(flag, known).first() {
        Some(c) => format!("unknown flag `{}`; did you mean `{}`?", flag, c),
        None => format!("unknown flag `{}`; usage: {}", flag, help),
    }
}
