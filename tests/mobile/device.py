"""Programs of Saanru on the iPhone or iPad that is connected with this Mac, and a report of that to hand on.
usage: python3 -B tests/mobile/device.py SAANRU [--device NAME] [-o FOLDER] [--plays NAME ..]
It puts small programs on the phone and takes them away again. Its colors, the size of its letters and its orientation are as before in the end.
It takes about ten minutes, in which the phone must not lock itself: choose Never in its settings under Display & Brightness, Auto-Lock.
With the name of a simulator that is on it does the same there, which is how this is tried. The report names the phone only by its model."""
import argparse
import json
import os
import re
import signal
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from simulator import PLAYS, TAPPED, TAPS, play_of, repo

LIGHT, LARGE = "device settings appearance --mode", "device settings appearance --text-size"


def ctl(*args, timeout=90):
    """What `devicectl` of Xcode answers."""
    words = [w for a in args for w in (a.split() if isinstance(a, str) else [str(a)])]
    r = subprocess.run(["xcrun", "devicectl", *words, "--quiet", "--json-output", "-"], capture_output=True, text=True, timeout=timeout)
    if r.returncode:
        raise RuntimeError(f"{' '.join(words[:3])}: {(r.stderr or r.stdout).strip()[-500:]}")
    return json.loads(r.stdout or "{}").get("result", {})


class Phone:
    def __init__(self, d):
        hard, soft = d.get("hardwareProperties", {}), d.get("deviceProperties", {})
        self.id, self.name, self.is_iphone = hard.get("udid", ""), soft.get("name", ""), hard.get("platform") == "iOS"
        self.is_simulator = hard.get("reality") == "simulated"
        self.target = "ios-simulator" if self.is_simulator else "ios"
        self.what = f"{hard.get('marketingName')} ({hard.get('productType')}){', simulated' if self.is_simulator else ''}, iOS {soft.get('osVersionNumber')} ({soft.get('osBuildUpdate')})"

    def ask(self, *what, **more):
        return ctl(*what, "--device", self.id, **more)

    def wait_until_unlocked(self):
        said = False
        while True:
            try:
                is_locked = self.ask("device info lockState").get("passcodeRequired", False)
            except RuntimeError:   # a simulator has no lock
                is_locked = False
            if not is_locked:
                return
            if not said:
                print("the phone is locked: unlock it, and this goes on", flush=True)
            said = True
            time.sleep(3)

    def apps(self):
        return {a["bundleIdentifier"] for a in self.ask("device info apps").get("apps", [])}

    def runs(self, app, program):
        """The number of a program that runs there, or nothing."""
        if self.is_simulator:
            r = subprocess.run(["xcrun", "simctl", "spawn", self.id, "launchctl", "list"], capture_output=True, text=True, timeout=60)
            return next((l.split()[0] for l in r.stdout.splitlines() if f"UIKitApplication:{app}" in l), None)
        all_ = self.ask("device info processes").get("runningProcesses", [])
        return next((p["processIdentifier"] for p in all_ if p.get("executable", "").endswith(f"/{program}")), None)


def find(name):
    all_ = [p for p in map(Phone, ctl("list devices")["devices"]) if p.is_iphone]
    found = [p for p in all_ if name in (p.id, p.name)] if name else [p for p in all_ if not p.is_simulator]
    if not found:
        sys.exit("there is no such phone" if name else "no iPhone or iPad is connected; connect one with a cable, unlock it, and allow it to trust this Mac")
    return found[0]


class Check:
    def __init__(self, saanru, phone, folder):
        self.saanru, self.phone, self.folder, self.lines, self.wrong = saanru, phone, folder, [], 0
        folder.mkdir(parents=True, exist_ok=True)

    def say(self, text):
        text = text.replace(str(Path.home()), "~")
        print(text, flush=True)
        self.lines.append(text)
        (self.folder / "report.txt").write_text("\n".join(self.lines) + "\n")

    def expect(self, what, is_right, more=""):
        self.wrong += not is_right
        self.say(f"{'ok   ' if is_right else 'WRONG'} {what}" + ("" if is_right else "".join(f"\n      {l}" for l in more.strip().splitlines()[-25:])))

    def command(self, program, *args):
        return [self.saanru, "run", program, "--target", self.phone.target, "--device", self.phone.id, "--", *args]

    def run(self, program, *args, play=None, is_desk=True, timeout=300):
        """Its exit status, what it printed, and what the tools said."""
        self.phone.wait_until_unlocked()
        env = {k: v for k, v in os.environ.items() if k != "SAANRU_UI_PLAY"}
        if play:
            env |= {"SAANRU_UI_PLAY": play, **({"SAANRU_UI_DESKTOP": "1"} if is_desk else {})}
        try:
            r = subprocess.run(self.command(program, *args), capture_output=True, text=True, timeout=timeout, env=env)
            return r.returncode, r.stdout, r.stderr
        except subprocess.TimeoutExpired as e:
            return -1, (e.stdout or b"").decode("utf-8", "replace"), f"it did not end within {timeout} seconds"

    def plain(self, tmp):
        (tmp / "plain").mkdir()
        (tmp / "plain/saanru.toml").write_text('[package]\nname = "plain"\nentry = "main.snru"\n')
        (tmp / "plain/main.snru").write_text("fn main() -> i64 { println(arg(1)); 3 }\n")
        status, out, err = self.run(tmp / "plain", "two words")
        self.expect("a program without a window: what it gets, prints and ends with", (status, out) == (3, "two words\n"), f"status {status}\n{out}{err}")
        return status == 3

    def measure(self):
        runs = [self.run(repo / "tests/mobile/device") for _ in range(2)]
        starts = [re.search(r"^kept start (\d+), problem: '', file: start (\d+): süß 👋🏽, the other one is gone$", out, re.M) for _, out, _ in runs]
        said = "\n".join(f"status {s}\n{out}{err}" for s, out, err in runs)
        self.expect("files, and settings from one start to the next", all(starts) and int(starts[1][1]) == int(starts[0][1]) + 1 and all(m[1] == m[2] for m in starts), said)
        for _, out, _ in runs:
            frames = next((l for l in out.splitlines() if l.startswith("frames ")), "frames: nothing was said")
            m = re.match(r"frames (\d+) in a second", frames)
            self.expect(f"a pane of glass that moves over a list: {frames}", bool(m) and int(m[1]) >= 55, said)
        web = [l for l in runs[1][1].splitlines() if l.startswith("web ")]
        self.expect("a page over https", any("example.com/ status 200" in l for l in web), "\n".join(web) or said)
        for l in web[1:]:
            what = f"a server with a wrong certificate: {l[4:]}"
            # Some networks let nobody get to such servers, and then this says nothing.
            self.say(f"----- {what}") if "cannot connect" in l else self.expect(what, "its certificate was refused" in l)

    def plays(self, names):
        status, out, err = self.run(repo / "tests/mobile/touch/main.snru", play=f"{TAPS};quit", is_desk=False)
        self.expect("taps, and a name that is typed, on the whole screen", (status, out) == (0, TAPPED), f"status {status}\n{out}{err[-800:]}")
        for name in names:
            steps, other = (*PLAYS[name], None)[:2]
            status, out, err = self.run(repo / f"tests/ui/window/{name}.snru", play=play_of(steps))
            want = (repo / "tests/ui/window" / (other or f"{steps}_expected.txt")).read_text()
            differs = [f"is        {a}\nshould be {b}" for a, b in zip(out.splitlines() + [""] * 999, want.splitlines()) if a != b][:4]
            self.expect(f"{name}: prints what it prints on a Mac", (status, out) == (0, want), "\n".join([f"status {status}", *differs, err[-800:]]))

    def looks(self):
        """The app of `saanru new --ui` in several looks. Whether they are right only somebody who sees them can say."""
        app, name = "com.example.notebook", "notebook"
        self.phone.wait_until_unlocked()
        before = self.phone.ask("device info appearance")
        with tempfile.TemporaryFile("w+") as said:
            tool = subprocess.Popen(self.command(repo / "examples/ui/starter"), stdout=said, stderr=said)
            try:
                number = None
                for _ in range(120):
                    number = self.phone.runs(app, name)
                    if number or tool.poll() is not None:
                        break
                    time.sleep(1)
                said.seek(0)
                self.expect("the notebook starts", bool(number) and tool.poll() is None, said.read())
                time.sleep(4)
                for picture, change in (("1-light", f"{LIGHT} light"), ("2-dark", f"{LIGHT} dark"), ("3-large", f"{LARGE} extra-extra-extra-large"), ("4-sideways", "device orientation set landscapeLeft")):
                    try:
                        self.phone.ask(change)
                        time.sleep(3)
                        to = self.folder / f"{picture}.png"
                        self.phone.ask("device capture screenshot --destination", to)
                        self.say(f"ok    picture {to.name}")
                    except (RuntimeError, subprocess.TimeoutExpired) as e:
                        self.say(f"----- no picture {picture}: {e}")
                if number and not self.phone.is_simulator:
                    self.phone.ask("device process sendMemoryWarning --pid", number)
                    time.sleep(2)
                    self.expect("it goes on when the phone wants memory back", self.phone.runs(app, name) == number)
                tool.send_signal(signal.SIGINT)
                tool.wait(30)
                gone = any(not self.phone.runs(app, name) or time.sleep(1) for _ in range(15))
                self.expect("Ctrl-C ends it on the phone", gone)
            finally:
                tool.kill()
                for back in ("device orientation set portrait", f"{LIGHT} {before.get('userInterfaceStyle', 'light')}", f"{LARGE} {before.get('textSize', 'Large').lower().replace(' ', '-')}"):
                    try:
                        self.phone.ask(back)
                    except (RuntimeError, subprocess.TimeoutExpired) as e:
                        self.say(f"----- this could not be set back, please look at it: {e}")


def main():
    # `graphics` needs pictures from this Mac.
    able = [n for n in PLAYS if n != "graphics"]
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("compiler", type=Path)
    parser.add_argument("--device", metavar="NAME")
    parser.add_argument("-o", type=Path, default=Path("phone-report"), metavar="FOLDER")
    parser.add_argument("--plays", nargs="*", default=able, choices=able, metavar="NAME")
    args = parser.parse_args()
    phone = find(args.device)
    check = Check(args.compiler.resolve(), phone, args.o)
    xcode = subprocess.run(["xcodebuild", "-version"], capture_output=True, text=True).stdout.split("\n")[0]
    version = subprocess.run([check.saanru, "version"], capture_output=True, text=True).stdout.strip()
    check.say(f"{phone.what}; {xcode}; {version}; {time.strftime('%Y-%m-%d %H:%M')}")
    phone.wait_until_unlocked()
    before = phone.apps()
    try:
        with tempfile.TemporaryDirectory(prefix="saanru phone ") as tmp:
            # When not even this works, the rest would say the same over and over.
            if check.plain(Path(tmp).resolve()):
                check.measure()
                check.looks()
                check.plays(args.plays)
    finally:
        for app in phone.apps() - before:
            phone.ask("device uninstall app", app)
    check.say(f"{check.wrong} wrong" if check.wrong else "all is right")
    print(f"\nThe report and the pictures are in {args.o.resolve()}")
    sys.exit(bool(check.wrong))


if __name__ == "__main__":
    main()
