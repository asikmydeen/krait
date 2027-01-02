//! Programs on an iPhone or an iPad: what the compilers need for one, what it does not have, and `saanru run --target`, which puts a program into the simulator of
//! Xcode or on a phone that is connected, and hands on what it prints and how it ends. `bundle/ios.rs` makes what is installed.

use crate::bundle::ToRun;
use crate::flags::Line;
use crate::lsp::Json;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

/// The first version of iOS that has all that `runtime/window/ios.m` calls.
pub const OLDEST: &str = "17.4";

/// Names of Rust: those of a phone, and of the simulator on this machine.
pub const DEVICE: &str = "aarch64-apple-ios";
pub const SIMULATOR: &str = if cfg!(target_arch = "aarch64") { "aarch64-apple-ios-sim" } else { "x86_64-apple-ios" };

/// How a program that `saanru run` has started says with what status it ends: nothing of the system hands that on.
const STATUS: &str = "SAANRU_UI_STATUS";

/// Where such a program in the simulator writes what it prints, and its errors. The tool that starts it there can end before it has handed on all of that.
const WAYS: [&str; 2] = ["SAANRU_UI_OUT", "SAANRU_UI_ERRORS"];

/// Whether this is the target of a phone, or of the simulator of one.
pub fn is_target(target: &str) -> bool { matches!(target, DEVICE | "aarch64-apple-ios-sim" | "x86_64-apple-ios") }

/// What the compilers of Xcode need for it.
pub fn flags(target: &str) -> Result<Vec<String>, String> {
    if !cfg!(target_os = "macos") {
        return Err(format!("`{target}` needs Xcode, so it is built on a Mac"));
    }
    let is_simulator = target != DEVICE;
    let sdk = if is_simulator { "iphonesimulator" } else { "iphoneos" };
    let found = Command::new("xcrun").args(["--sdk", sdk, "--show-sdk-path"]).output().ok().filter(|o| o.status.success());
    let Some(found) = found else {
        return Err("there is no Xcode with the SDK of iOS, which the command line tools alone do not have; install Xcode and start it once".to_string());
    };
    let oldest = std::env::var("IPHONEOS_DEPLOYMENT_TARGET").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| OLDEST.to_string());
    let arch = if target.starts_with("x86_64") { "x86_64" } else { "arm64" };
    let triple = format!("{arch}-apple-ios{oldest}{}", if is_simulator { "-simulator" } else { "" });
    Ok(["-target", &triple, "-isysroot", String::from_utf8_lossy(&found.stdout).trim()].map(str::to_string).to_vec())
}

/// What of a program no phone has, from its C. These are whole lines, which no text of the program can have in C.
pub fn lacks(c: &str) -> Option<&'static str> {
    [
        ("\nstatic saanru_string saanru_exec(", "the program uses `exec`, and a phone starts no other programs"),
        ("\nstatic const char saanru_py_help[]", "the program uses Python, which no phone has"),
        ("\nstatic void* saanru_js_help(", "the program uses JavaScript, which needs the Node.js that no phone has"),
    ].iter().find(|(part, _)| c.contains(part)).map(|(_, why)| *why)
}

/// A simulator, and whether it is on.
struct Simulator { id: String, name: String, version: Vec<u32>, is_on: bool }

fn output(c: &mut Command) -> Result<String, String> {
    let name = c.get_program().to_string_lossy().into_owned();
    let out = c.output().map_err(|e| format!("cannot run `{name}`: {e}"))?;
    if out.status.success() { return Ok(String::from_utf8_lossy(&out.stdout).into_owned()); }
    let words: Vec<String> = std::iter::once(name).chain(c.get_args().take(2).map(|a| a.to_string_lossy().into_owned())).collect();
    Err(format!("`{}` failed: {}", words.join(" "), String::from_utf8_lossy(&out.stderr).trim()))
}

fn simctl(args: &[&str]) -> Result<String, String> { output(Command::new("xcrun").arg("simctl").args(args)) }

/// Those of iPhones and iPads, from what `simctl list devices --json` says.
fn simulators(text: &str) -> Vec<Simulator> {
    let all = crate::lsp::parse(text);
    let Some(Json::Obj(runtimes)) = all.as_ref().and_then(|a| a.get("devices")) else { return Vec::new() };
    let mut found = Vec::new();
    for (runtime, devices) in runtimes {
        // As in `com.apple.CoreSimulator.SimRuntime.iOS-27-2`; one for a single device has its name behind that.
        let Some((_, version)) = runtime.split_once("SimRuntime.iOS-") else { continue };
        let version: Vec<u32> = version.split('-').map_while(|n| n.parse().ok()).collect();
        let Json::Arr(devices) = devices else { continue };
        for d in devices {
            let text = |key: &str| d.get(key).and_then(Json::as_str).unwrap_or_default().to_string();
            if !matches!(d.get("isAvailable"), Some(Json::Bool(true))) { continue; }
            found.push(Simulator { id: text("udid"), name: text("name"), version: version.clone(), is_on: text("state") == "Booted" });
        }
    }
    found
}

/// The one with this name or identifier, or else one that is on, or else an iPhone of the newest system: the one that is called only by its number.
fn choose(all: Vec<Simulator>, wanted: Option<&str>) -> Result<Simulator, String> {
    let oldest = crate::bundle::version(OLDEST).unwrap_or_default().map(u32::from);
    let is_new = |s: &Simulator| s.version.as_slice() >= &oldest[..2];
    let plain = |s: &Simulator| s.name.strip_prefix("iPhone ").is_some_and(|n| n.chars().all(|c| c.is_ascii_digit()));
    let rank = |s: &Simulator| (s.is_on, s.name.starts_with("iPhone"), s.version.clone(), plain(s), s.name.clone());
    if let Some(w) = wanted {
        let is_it = |s: &Simulator| s.id.eq_ignore_ascii_case(w) || s.name.eq_ignore_ascii_case(w);
        let names: std::collections::BTreeSet<String> = all.iter().map(|s| format!("`{}`", s.name)).collect();
        return all.into_iter().filter(is_it).max_by_key(rank).ok_or_else(|| {
            let known = if names.is_empty() { "Xcode has none yet".to_string() } else { format!("there are {}", names.into_iter().collect::<Vec<_>>().join(", ")) };
            format!("there is no simulator `{w}`; {known}")
        });
    }
    all.into_iter().filter(is_new).max_by_key(rank).ok_or_else(|| format!("Xcode has no simulator with iOS {OLDEST} or newer; add one in its settings under Components"))
}

/// `saanru run --target ios-simulator` and `--target ios`.
pub fn run(line: &Line) -> Result<ExitCode, String> {
    if !cfg!(target_os = "macos") {
        return Err("a program for iOS needs Xcode, so it is built and run on a Mac".to_string());
    }
    if let Some(f) = ["--interp", "--stats"].into_iter().find(|f| line.has(f)) {
        return Err(format!("`{f}` runs the program here in the interpreter; leave it out with `--target`"));
    }
    let wanted = line.value("--device");
    let is_simulator = match line.value("--target") {
        Some("ios-simulator") => true,
        Some("ios") => false,
        t => return Err(format!("`saanru run` takes `--target ios-simulator` or `--target ios`, not `{}`; `saanru build` makes programs for other systems", t.unwrap_or_default())),
    };
    if is_simulator { in_simulator(line, wanted) } else { on_device(line, wanted) }
}

/// The variables for the program, each with what the tool of Xcode wants before its name. Those of this system are not those of a phone.
fn variables(before: &str) -> Vec<(String, std::ffi::OsString)> {
    std::env::vars_os().filter_map(|(k, v)| Some((k.to_str()?.to_string(), v))).filter(|(k, _)| k.starts_with("SAANRU_")).map(|(k, v)| (format!("{before}{k}"), v)).collect()
}

fn in_simulator(line: &Line, wanted: Option<&str>) -> Result<ExitCode, String> {
    let stay = Stay::new()?;
    // First what can be wrong with the program.
    let made = crate::bundle::to_run(line, None, &stay.folder)?;
    let on = choose(simulators(&simctl(&["list", "devices", "--json"])?), wanted)?;
    if !on.is_on {
        eprintln!("starting the simulator `{}`", on.name);
        simctl(&["bootstatus", &on.id, "-b"])?;
    }
    // One that is on already may be without a window on purpose.
    let has_window = || ["Simulator", "DeviceHub"].iter().any(|n| Command::new("pgrep").args(["-xq", n]).status().is_ok_and(|s| s.success()));
    if !on.is_on || has_window() { show(&on.id); }
    let program = std::fs::read(&made.program).map_err(|e| format!("cannot read {}: {e}", made.program.display()))?;
    if !has_window_code(&program) {
        // Nobody would see it, so it is no app there, and the tool says how it ends.
        let mut c = Command::new("xcrun");
        c.args(["simctl", "spawn", &on.id]).arg(&made.program).args(&line.program).envs(variables("SIMCTL_CHILD_"));
        return stay.start(c)?.wait().map(status).map_err(|e| e.to_string());
    }
    simctl(&["install", &on.id, &made.app.display().to_string()])?;
    let said = stay.folder.join("status");
    let mut c = Command::new("xcrun");
    c.args(["simctl", "launch", "--console", "--terminate-running-process", &on.id, &made.id]).args(&line.program).envs(variables("SIMCTL_CHILD_"));
    // It reads and writes files of this machine.
    c.env(format!("SIMCTL_CHILD_{STATUS}"), &said);
    if let Ok(here) = std::env::current_dir() { c.env("SIMCTL_CHILD_SAANRU_UI_FOLDER", here); }
    let ways = WAYS.map(|name| stay.folder.join(name));
    output(Command::new("mkfifo").args(&ways))?;
    // While these are open nobody waits for the other end, also if the program never begins.
    let held: Vec<_> = ways.iter().map(|way| std::fs::OpenOptions::new().read(true).write(true).open(way)).collect();
    WAYS.iter().zip(&ways).for_each(|(name, way)| { c.env(format!("SIMCTL_CHILD_{name}"), way); });
    let tool = stay.start({ c.stdout(Stdio::piped()); c })?;
    std::thread::scope(|s| {
        s.spawn(|| listen(&ways[0], crate::output::Stdout));
        s.spawn(|| listen(&ways[1], std::io::stderr()));
        let ended = hand_on(tool, &made.id);
        drop(held);
        ended
    })?;
    // Without that something else ended it: an error of the system in it, its user, or the next start.
    Ok(std::fs::read_to_string(said).ok().and_then(|s| s.trim().parse::<u8>().ok()).map_or(ExitCode::FAILURE, ExitCode::from))
}

/// How a tool ended that ends as the program does.
fn status(ended: std::process::ExitStatus) -> ExitCode { ended.code().and_then(|c| u8::try_from(c).ok()).map_or(ExitCode::FAILURE, ExitCode::from) }

/// Brings up the window of a simulator: that of Simulator, or since Xcode 27 that of Device Hub. Without either the program runs all the same.
fn show(id: &str) {
    let Ok(xcode) = output(Command::new("xcode-select").arg("-p")) else { return };
    let (old, new) = (Path::new(xcode.trim()).join("Applications/Simulator.app"), Path::new(xcode.trim()).join("../Applications/DeviceHub.app"));
    let mut c = Command::new("open");
    if old.exists() { c.arg("-a").arg(old).args(["--args", "-CurrentDeviceUDID", id]); } else if new.exists() { c.arg("-a").arg(new).arg(format!("devices://device/open?id={id}")); } else { return }
    let _ = c.stderr(Stdio::null()).status();
}

/// Whether `runtime/window/ios.m` is in this program, which is what reads that variable.
fn has_window_code(program: &[u8]) -> bool { program.windows(STATUS.len()).any(|w| w == STATUS.as_bytes()) }

/// On a phone with a cable, or one that Xcode knows.
fn on_device(line: &Line, wanted: Option<&str>) -> Result<ExitCode, String> {
    let stay = Stay::new()?;
    let devicectl = |args: &[&str]| output(Command::new("xcrun").arg("devicectl").args(args));
    let list = stay.folder.join("phones");
    devicectl(&["list", "devices", "--json-output", &list.display().to_string()])?;
    let phone = connected(phones(&std::fs::read_to_string(list).unwrap_or_default()), wanted)?;
    // Only for this one may Apple give the signature.
    let made: ToRun = crate::bundle::to_run(line, Some(&phone.udid), &stay.folder)?;
    eprintln!("putting it on `{}`", phone.name);
    devicectl(&["device", "install", "app", "--device", &phone.id, &made.app.display().to_string()])?;
    let mut c = Command::new("xcrun");
    c.args(["devicectl", "--quiet", "device", "process", "launch", "--console", "--terminate-existing", "--device", &phone.id, &made.id, "--"]).args(&line.program).envs(variables("DEVICECTL_CHILD_"));
    // This tool ends as the program does, and what it prints went through a terminal.
    c.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut tool = stay.start(c)?;
    let (Some(from), Some(errors)) = (tool.child.stdout.take(), tool.child.stderr.take()) else { return Err("`xcrun` has no output".into()) };
    std::thread::scope(|s| {
        s.spawn(|| pass(errors, std::io::stderr()));
        pass(from, crate::output::Stdout);
    });
    tool.wait().map(status).map_err(|e| e.to_string())
}

fn pass(mut from: impl std::io::Read, mut to: impl std::io::Write) {
    let (mut room, mut is_held) = ([0; 65536], false);
    while let Ok(n @ 1..) = from.read(&mut room) { let _ = to.write_all(&without_returns(&room[..n], &mut is_held)).and_then(|()| to.flush()); }
}

/// A terminal puts a return before the end of each line. One at the end of a part is held back until it is clear what follows.
fn without_returns(bytes: &[u8], is_held: &mut bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() + 1);
    for &b in bytes {
        if *is_held && b != b'\n' { out.push(b'\r'); }
        *is_held = b == b'\r';
        if !*is_held { out.push(b); }
    }
    out
}

/// An iPhone or iPad: how `devicectl` calls it, and how Apple does.
struct Phone { id: String, udid: String, name: String, is_there: bool }

/// Those that this Mac was connected with, from what `devicectl` writes. Simulators are in there too.
fn phones(text: &str) -> Vec<Phone> {
    let all = crate::lsp::parse(text);
    let Some(Json::Arr(devices)) = all.as_ref().and_then(|a| a.get("result")?.get("devices")) else { return Vec::new() };
    let of = |d: &Json, part: &str, key: &str| d.get(part).and_then(|p| p.get(key)).and_then(Json::as_str).unwrap_or_default().to_string();
    devices.iter().filter(|d| of(d, "hardwareProperties", "platform") == "iOS" && of(d, "hardwareProperties", "reality") != "simulated").map(|d| Phone {
        id: d.get("identifier").and_then(Json::as_str).unwrap_or_default().to_string(),
        udid: of(d, "hardwareProperties", "udid"),
        name: of(d, "deviceProperties", "name"),
        is_there: of(d, "connectionProperties", "pairingState") == "paired" && of(d, "connectionProperties", "tunnelState") != "unavailable",
    }).collect()
}

fn connected(all: Vec<Phone>, wanted: Option<&str>) -> Result<Phone, String> {
    let names: Vec<String> = all.iter().map(|p| format!("`{}`", p.name)).collect();
    let known = if names.is_empty() { "this Mac knows none yet".to_string() } else { format!("this Mac knows {}", names.join(", ")) };
    let is_it = |p: &Phone, w: &str| [&p.id, &p.udid, &p.name].iter().any(|n| n.eq_ignore_ascii_case(w));
    let found = all.into_iter().find(|p| wanted.map_or(p.is_there, |w| is_it(p, w)));
    found.ok_or_else(|| match wanted {
        Some(w) => format!("there is no iPhone or iPad `{w}`; {known}"),
        None => format!("no iPhone or iPad is connected; {known}; connect one with a cable, unlock it, allow it to trust this Mac, and turn on Developer Mode in its settings under Privacy & Security"),
    })
}

/// A folder for what a run needs as long as it lasts. Ctrl-C and the time limits of other tools end this process without a word. So there is another one that waits for its end, however that comes:
/// it hears of that by a lock, which the system gives up with the process that has it. Then it ends what was started here and still runs, and takes the folder away.
struct Stay { folder: PathBuf, _lock: std::fs::File }

const STAYS: &str = "tmp-phone-";

impl Stay {
    fn new() -> Result<Stay, String> {
        let root = crate::cache::root().ok_or("there is no place for a cache; SAANRU_CACHE sets one")?;
        // Something can end that other process as well. Then nobody has the lock, which a new one gets at once.
        for old in std::fs::read_dir(&root).into_iter().flatten().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(STAYS)).map(|e| e.path()) {
            let is_free = || std::fs::File::open(old.join("lock")).map_or(true, |l| l.try_lock().is_ok());
            if crate::cache::age(&old).as_secs() > 60 && is_free() { let _ = std::fs::remove_dir_all(&old); }
        }
        let make = || {
            let folder = root.join(format!("{STAYS}{}", crate::cache::unique()));
            crate::cache::private_dir(&folder)?;
            let folder = folder.canonicalize()?;
            let lock = std::fs::File::create(folder.join("lock"))?;
            lock.lock()?;
            let mut c = Command::new("lockf");
            c.arg("-k").arg(folder.join("lock")).args(["sh", "-c", "kill $(cat \"$0/started\"); rm -rf \"$0\""]).arg(&folder);
            // Ctrl-C is for all that belong together in a terminal, and this one does not.
            #[cfg(unix)]
            std::os::unix::process::CommandExt::process_group(&mut c, 0);
            c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
            Ok(Stay { folder, _lock: lock })
        };
        make().map_err(|e| crate::cache::denied(&root, &e))
    }

    fn start(&self, mut c: Command) -> Result<Started, String> {
        let child = c.spawn().map_err(|e| format!("cannot run `{}`: {e}", c.get_program().to_string_lossy()))?;
        let number = self.folder.join("started");
        let _ = std::fs::write(&number, child.id().to_string());
        Ok(Started { child, number })
    }
}

/// Something that was started, and the file with its number, which goes when it has ended: another process can have that number then.
struct Started { child: std::process::Child, number: PathBuf }

impl Started {
    fn wait(mut self) -> std::io::Result<std::process::ExitStatus> {
        let ended = self.child.wait();
        let _ = std::fs::remove_file(&self.number);
        ended
    }
}

/// Among what a program prints is a line of the tool that started it, somewhere: `ID: 123`. This takes that one out, and holds back nothing that cannot be it.
struct Sieve { line: Vec<u8>, held: Vec<u8>, is_start: bool, is_done: bool }

impl Sieve {
    fn new(id: &str) -> Sieve { Sieve { line: format!("{id}: ").into_bytes(), held: Vec::new(), is_start: true, is_done: false } }

    fn take(&mut self, bytes: &[u8], to: &mut Vec<u8>) {
        for &b in bytes {
            if self.is_done || !self.is_start { to.push(b); self.is_start = b == b'\n'; continue; }
            self.held.push(b);
            let n = self.held.len();
            let fits = if n <= self.line.len() { self.held[n - 1] == self.line[n - 1] } else { b.is_ascii_digit() || b == b'\n' };
            if fits && b != b'\n' { continue; }
            if fits { self.is_done = true; } else { to.append(&mut self.held); self.is_start = b == b'\n'; }
            self.held.clear();
        }
    }
}

/// Hands on what comes from there until nobody can write to it any more.
fn listen(way: &Path, mut to: impl std::io::Write) {
    use std::io::Read;
    let Ok(mut from) = std::fs::File::open(way) else { return };
    let mut room = [0; 65536];
    while let Ok(n @ 1..) = from.read(&mut room) { let _ = to.write_all(&room[..n]).and_then(|()| to.flush()); }
}

/// Hands on what the tool says, and a program in the simulator before its own code runs, until that has ended.
fn hand_on(mut tool: Started, id: &str) -> Result<(), String> {
    use std::io::{Read, Write};
    let mut from = tool.child.stdout.take().ok_or("`xcrun` has no output")?;
    let mut sieve = Sieve::new(id);
    let (mut out, mut room, mut kept) = (crate::output::Stdout, [0; 65536], Vec::new());
    while let Ok(n @ 1..) = from.read(&mut room) {
        kept.clear();
        sieve.take(&room[..n], &mut kept);
        let _ = out.write_all(&kept).and_then(|()| out.flush());
    }
    let _ = out.write_all(&sieve.held).and_then(|()| out.flush());
    tool.wait().map(drop).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = r#"{ "devices": {
        "com.apple.CoreSimulator.SimRuntime.iOS-26-4": [{ "udid": "A", "isAvailable": true, "state": "Shutdown", "name": "iPhone 17" }],
        "com.apple.CoreSimulator.SimRuntime.iOS-27-2-iPhone19-4": [{ "udid": "B", "isAvailable": true, "state": "Shutdown", "name": "iPhone Duo" }],
        "com.apple.CoreSimulator.SimRuntime.iOS-27-2": [
            { "udid": "C", "isAvailable": true, "state": "Shutdown", "name": "iPhone 17" }, { "udid": "D", "isAvailable": false, "state": "Booted", "name": "iPhone 16" },
            { "udid": "E", "isAvailable": true, "state": "Shutdown", "name": "iPhone 17 Pro" }, { "udid": "F", "isAvailable": true, "state": "Shutdown", "name": "iPad Air" }],
        "com.apple.CoreSimulator.SimRuntime.iOS-16-0": [{ "udid": "G", "isAvailable": true, "state": "Booted", "name": "iPhone 14" }],
        "com.apple.CoreSimulator.SimRuntime.watchOS-27-2": [{ "udid": "H", "isAvailable": true, "state": "Booted", "name": "Apple Watch" }] } }"#;

    #[test]
    fn which_simulator() {
        let of = |text: &str, wanted: Option<&str>| choose(simulators(text), wanted).map(|s| s.id);
        assert_eq!(of(LIST, None), Ok("C".to_string()));
        assert_eq!(of(LIST, Some("ipad air")), Ok("F".to_string()));
        assert_eq!(of(LIST, Some("b")), Ok("B".to_string()));
        assert_eq!(of(&LIST.replace("\"Shutdown\", \"name\": \"iPad Air\"", "\"Booted\", \"name\": \"iPad Air\""), None), Ok("F".to_string()));
        assert!(of(LIST, Some("iPhone 99")).unwrap_err().starts_with("there is no simulator `iPhone 99`; there are `iPad Air`, `iPhone 14`"));
        assert!(of("{}", None).unwrap_err().starts_with("Xcode has no simulator with iOS 17.4 or newer"));
    }

    #[test]
    fn which_phone() {
        let device = |id: &str, platform: &str, reality: &str, state: &str| format!(r#"{{ "identifier": "{id}", "hardwareProperties": {{ "platform": "{platform}", "reality": "{reality}", "udid": "0-{id}" }}, "deviceProperties": {{ "name": "Phone {id}" }}, "connectionProperties": {{ "pairingState": "paired", "tunnelState": "{state}" }} }}"#);
        let list = |all: &[String]| phones(&format!(r#"{{ "result": {{ "devices": [{}] }} }}"#, all.join(",")));
        let all = [device("S", "iOS", "simulated", "connected"), device("W", "watchOS", "physical", "connected"), device("A", "iOS", "physical", "unavailable"), device("B", "iOS", "physical", "disconnected")];
        let of = |all: &[String], wanted: Option<&str>| connected(list(all), wanted).map(|p| (p.id, p.udid));
        let pair = |id: &str| Ok((id.to_string(), format!("0-{id}")));
        assert_eq!(of(&all, None), pair("B"));
        assert_eq!(of(&all, Some("phone a")), pair("A"));
        assert_eq!(of(&all, Some("0-B")), pair("B"));
        assert!(of(&all, Some("Phone S")).unwrap_err().ends_with("; this Mac knows `Phone A`, `Phone B`"));
        assert!(of(&all[..3], None).unwrap_err().starts_with("no iPhone or iPad is connected; this Mac knows `Phone A`; connect one"));
        assert!(of(&[], None).unwrap_err().contains("this Mac knows none yet"));
    }

    #[test]
    fn returns_of_a_terminal() {
        for size in [1, 2, 3, 100] {
            let (mut is_held, mut to) = (false, Vec::new());
            b"one\r\ntwo\rtwo\r\n\r\nend".chunks(size).for_each(|c| to.extend(without_returns(c, &mut is_held)));
            assert_eq!(String::from_utf8(to).unwrap(), "one\ntwo\rtwo\n\nend", "{size}");
        }
    }

    #[test]
    fn a_line_of_the_tool() {
        let text = "one\na.b: x\n\na.b: 12\na.b: 13\nend";
        for size in [1, 2, 7, 100] {
            let (mut sieve, mut to) = (Sieve::new("a.b"), Vec::new());
            text.as_bytes().chunks(size).for_each(|c| sieve.take(c, &mut to));
            to.extend(&sieve.held);
            assert_eq!(String::from_utf8(to).unwrap(), "one\na.b: x\n\na.b: 13\nend", "{size}");
        }
        let (mut sieve, mut to) = (Sieve::new("a.b"), Vec::new());
        sieve.take(b"a? ", &mut to);
        assert_eq!(to, b"a? ");
    }

    #[test]
    fn what_a_phone_lacks() {
        assert!(lacks("x\nstatic saanru_string saanru_exec(saanru_str cmd) {").is_some_and(|w| w.contains("`exec`")));
        assert!(lacks("static const char text[] = \"saanru_exec(\";").is_none());
    }
}
