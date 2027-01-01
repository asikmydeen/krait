"""A page in Chrome without a window, driven from Python: over a pipe, with nothing but the standard library."""

import base64
import functools
import http.server
import json
import os
import select
import shutil
import subprocess
import sys
import tempfile
import threading
import time

sys.path.insert(0, os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "ui"))
from css_compare import ALIKE, BROWSERS

# What Command is on a Mac, Control is elsewhere.
SHIFT, CONTROL, ALT, COMMAND = 8, 2, 1, 4 if sys.platform == "darwin" else 2
CODES = {"Enter": 13, "Escape": 27, "Tab": 9, "Backspace": 8, "Delete": 46, "ArrowUp": 38, "ArrowDown": 40, "ArrowLeft": 37, "ArrowRight": 39, "Home": 36, "End": 35, "PageUp": 33, "PageDown": 34, " ": 32}


class Quiet(http.server.SimpleHTTPRequestHandler):
    extensions_map = {**http.server.SimpleHTTPRequestHandler.extensions_map, ".wasm": "application/wasm", ".js": "text/javascript"}

    def log_message(self, *a):
        pass


def serve(folder):
    """Hands out a folder. Returns where it is, and what ends that."""
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Quiet, directory=folder))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return "http://127.0.0.1:%d/" % server.server_port, server


class Failed(Exception):
    pass


class Chrome:
    def __init__(self, browser=None):
        browser = browser or next((b for b in BROWSERS if os.path.exists(b) or shutil.which(b)), None)
        if not browser:
            sys.exit("no Chrome and no Chromium found; name one with --browser")
        self.folder = tempfile.mkdtemp(prefix="saanru-chrome-")
        to_read, self.write_end = os.pipe()
        self.read_end, to_write = os.pipe()

        def pipes():
            # Chrome reads from 3 and writes to 4.
            a, b = os.dup(to_read), os.dup(to_write)
            os.dup2(a, 3)
            os.dup2(b, 4)

        args = [browser, "--headless=new", *ALIKE, "--remote-debugging-pipe", "--no-sandbox", "--no-first-run", "--disable-extensions", "--hide-scrollbars", "--disable-gpu", "--user-data-dir=" + self.folder, "about:blank"]
        self.process = subprocess.Popen(args, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, preexec_fn=pipes, close_fds=False)
        os.close(to_read)
        os.close(to_write)
        self.rest, self.count, self.events = b"", 0, []

    def close(self):
        self.process.kill()
        self.process.wait()
        os.close(self.write_end)
        os.close(self.read_end)
        shutil.rmtree(self.folder, ignore_errors=True)

    def message(self, seconds):
        end = time.time() + seconds
        while b"\0" not in self.rest:
            if not select.select([self.read_end], [], [], max(end - time.time(), 0))[0]:
                raise Failed("Chrome does not answer")
            part = os.read(self.read_end, 1 << 20)
            if not part:
                raise Failed("Chrome is gone")
            self.rest += part
        one, self.rest = self.rest.split(b"\0", 1)
        return json.loads(one)

    def call(self, method, session=None, **params):
        self.count += 1
        text = {"id": self.count, "method": method, "params": params}
        if session:
            text["sessionId"] = session
        os.write(self.write_end, json.dumps(text).encode() + b"\0")
        while True:
            m = self.message(60)
            if m.get("id") == self.count:
                if "error" in m:
                    raise Failed("%s: %s" % (method, m["error"]["message"]))
                return m["result"]
            self.events.append(m)

    def open(self, url, width=800, height=600, dark=False, before=""):
        return Page(self, url, width, height, dark, before)


class Page:
    def __init__(self, chrome, url, width, height, dark, before):
        self.chrome = chrome
        target = chrome.call("Target.createTarget", url="about:blank")["targetId"]
        self.target = target
        self.session = chrome.call("Target.attachToTarget", targetId=target, flatten=True)["sessionId"]
        for domain in ("Page", "Runtime", "DOM"):
            self.call(domain + ".enable")
        self.call("Emulation.setDeviceMetricsOverride", width=width, height=height, deviceScaleFactor=1, mobile=False)
        self.call("Emulation.setFocusEmulationEnabled", enabled=True)
        self.call("Emulation.setEmulatedMedia", features=[{"name": "prefers-color-scheme", "value": "dark" if dark else "light"}])
        if before:
            self.call("Page.addScriptToEvaluateOnNewDocument", source=before)
        self.call("Page.navigate", url=url)

    def call(self, method, **params):
        return self.chrome.call(method, self.session, **params)

    def close(self):
        self.chrome.call("Target.closeTarget", targetId=self.target)

    def js(self, code):
        """The value of an expression, also of a promise."""
        r = self.call("Runtime.evaluate", expression=code, returnByValue=True, awaitPromise=True)
        if "exceptionDetails" in r:
            d = r["exceptionDetails"]
            raise Failed(d.get("exception", {}).get("description", d["text"]))
        return r["result"].get("value")

    def wait(self, code, seconds=10):
        """Until an expression is true."""
        end = time.time() + seconds
        while time.time() < end:
            if self.js("!!(%s)" % code):
                return
            time.sleep(0.01)
        raise Failed("never true: %s\n%s\n%s" % (code, self.js("document.body && document.body.innerText"), self.said()))

    def said(self):
        """What the page wrote to the console, and its errors."""
        self.js("0")
        out = []
        for e in self.chrome.events:
            if e.get("sessionId") == self.session and e["method"] == "Runtime.consoleAPICalled":
                out.append(" ".join(str(a.get("value", a.get("description", ""))) for a in e["params"]["args"]))
            if e.get("sessionId") == self.session and e["method"] == "Runtime.exceptionThrown":
                d = e["params"]["exceptionDetails"]
                out.append("exception: " + d.get("exception", {}).get("description", d["text"]))
        return "\n".join(out)

    def middle(self, element):
        """Where to click for `element`, an expression that gives one."""
        return self.js("(e=>{ e.scrollIntoView({block:'nearest'}); const r=e.getBoundingClientRect(); return [r.x+r.width/2,r.y+r.height/2] })(%s)" % element)

    def mouse(self, kind, x, y, **more):
        self.call("Input.dispatchMouseEvent", type=kind, x=x, y=y, **more)

    def click(self, element, button="left"):
        self.click_at(*self.middle(element), button=button)

    def click_at(self, x, y, button="left"):
        self.mouse("mouseMoved", x, y)
        self.mouse("mousePressed", x, y, button=button, clickCount=1)
        self.mouse("mouseReleased", x, y, button=button, clickCount=1)

    def key(self, key, mods=0):
        text = {"Enter": "\r"}.get(key, key if len(key) == 1 and not mods & ~SHIFT else "")
        # The code of a sign such as `!` is that of another key: 33 is PageUp.
        code = CODES.get(key, ord(key.upper()) if len(key) == 1 and key.isascii() and key.isalnum() else 0)
        more = {"text": text} if text else {}
        self.call("Input.dispatchKeyEvent", type="keyDown" if text else "rawKeyDown", key=key, windowsVirtualKeyCode=code, modifiers=mods, **more)
        self.call("Input.dispatchKeyEvent", type="keyUp", key=key, windowsVirtualKeyCode=code, modifiers=mods)

    def type(self, text):
        for c in text:
            self.key(c)

    def picture(self, path):
        with open(path, "wb") as f:
            f.write(base64.b64decode(self.call("Page.captureScreenshot", format="png")["data"]))
