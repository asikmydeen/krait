#!/usr/bin/env python3
"""Programs with `ui { }` in a browser: `saanru build --target web`, and Chrome without a window.

Each program is built twice: as a page, and with a `main` that uses `std::ui::test`. Both get the same clicks, keys
and texts, the page as a user gives them. After each step the page has to have the elements that `show` says,
and where the font does not matter, which `font.py` sees to, each has to be where `places` says, within one pixel.
What `std::ui::test` does not have, such as an input method, is looked at in the page alone.

usage: python3 -B tests/web/ui.py SAANRU [--browser FILE] [--only NAME] [--pictures FOLDER] [--measure]
"""

import argparse
import base64
import difflib
import gzip
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, HERE)
sys.path.insert(0, os.path.join(ROOT, "tests/ui/window"))
from ui_page import ALT, COMMAND, CONTROL, SHIFT, Chrome, Failed, serve
from font import test_font
import remake

# Functions for the page: what is there, as `show` and `places` of `std/ui/test.snru` write it.
HELP = r"""
window.kinds = { 2: "column", 3: "row", 4: "text", 5: "button", 6: "input", 7: "checkbox", 8: "grid", 9: "stack", 10: "scroll", 11: "list", 12: "icon", 13: "image", 14: "textarea", 15: "select", 17: "menu", 18: "item", 19: "separator", 20: "dialog", 24: "slider", 25: "progress", 26: "tabs", 27: "tab", 30: "canvas" }
window.kids = e => [...e.children].flatMap(c => c.$n === undefined ? kids(c) : [c])
window.label = e => e.getAttribute("aria-label") || (e.$k == 13 ? e.alt : e.$k == 17 ? e.label : "")
window.show = () => { let out = []
  const q = s => JSON.stringify(s), go = (e, deep) => { const k = e.$k; let s = "  ".repeat(deep) + kinds[k]
    if (k == 4 || k == 18) s += " " + q(e.textContent)
    if (k == 13) s += " " + q(e.getAttribute("src").split("?v=")[0])
    if (label(e)) s += k == 17 ? " " + q(label(e)) : " label=" + q(label(e))
    if (k == 6 || k == 14) s += " value=" + q(e.value)
    if (k == 15) s += " value=" + q(e.selectedOptions[0] ? e.selectedOptions[0].textContent : "")
    if (e.placeholder) s += " placeholder=" + q(e.placeholder)
    if (e.$gap) s += " gap=" + e.$gap
    if (k == 10 && e.$columns == 2) s += " horizontal"
    if (k == 14) s += " rows=" + e.rows
    if (k == 8 && e.$columns != 1) s += " columns=" + e.$columns
    if (e.$padding) s += " padding=" + e.$padding
    if (e.checked && k == 7 || e.selected && k == 18) s += " checked"
    if (e.disabled) s += " disabled"
    if (e.hasAttribute("hidden")) s += " hidden"
    out.push(s); for (const c of kids(e)) go(c, deep + 1) }
  for (const e of kids(document.getElementById("app"))) go(e, 0)
  return out.join("\n") }
window.places = () => { const style = document.createElement("style"); style.textContent = "*{transform:none!important;translate:none!important;rotate:none!important;scale:none!important;perspective:none!important;animation:none!important;transition:none!important}"; document.head.append(style)
  const out = [], go = e => { if (!e.checkVisibility()) return; const r = e.getBoundingClientRect(); if (e.$k < 17 || e.$k == 20 || e.$k == 30) out.push([kinds[e.$k], r.x, r.y, r.width, r.height]); if (e.$k != 15) kids(e).forEach(go) }
  kids(document.getElementById("app")).forEach(go); style.remove()
  // Transitions would lead back to where it was.
  document.body.offsetWidth; for (const a of document.getAnimations()) if (a instanceof CSSTransition) a.finish()
  return out }
window.named = (name, kind) => { const all = [...document.querySelectorAll("#app *")].filter(e => e.$n !== undefined && (!kind || kinds[e.$k] == kind) && ((label(e) || (e.$k == 5 ? [...e.querySelectorAll("p,[aria-label]")].map(c => c.$k == 4 ? c.textContent : label(c)).join(" ") : e.$k == 4 ? e.textContent : "")) == name))
  const best = all.filter(e => e.$k != 4); return (best.length ? best : all)[0] }
"""


def program(folder, to, steps, size, args):
    """Builds the program in `folder` with a `main` that does `steps`, and runs it. Returns what it shows after each."""
    shutil.copytree(folder, to)
    path = os.path.join(to, "src", "main.snru")
    text = open(path, encoding="utf-8").read()
    at = re.search(r"^fn main\(\) \{.*?(?:\}$|^\}$)", text, re.M | re.S)
    q = lambda s: json.dumps(s, ensure_ascii=False)
    lines = []
    for s in steps:
        what, rest = s[0], s[1:]
        call = {
            "click": lambda name: "w.click(%s);" % q(name),
            "type": lambda name, t: "w.type_into(%s, format(\"{}{}\", [w.value(%s), str_from(%s)]));" % (q(name), q(name), q(t)),
            "enter": lambda name: "w.submit(%s);" % q(name),
            "key": lambda key: "w.press(\"\", std::ui::key(std::ui::KeyCode::%s));" % key.replace("Arrow", ""),
            "sign": lambda t: "w.press(\"\", std::ui::key(std::ui::KeyCode::Text(str_from(%s))));" % q(t),
            "choose": lambda name, item: "w.choose(%s, %s);" % (q(name), q(item)),
            "scroll": lambda name, by: "w.scroll(%s, %d);" % (q(name), by),
            "size": lambda w, h: "w.resize(%d, %d);" % (w, h),
            "escape": lambda name: "w.close(%s);" % q(name),
            "letters": lambda percent: "w.set_text_size(%d);" % percent,
            "edges": lambda *all: "w.set_covered(%d, %d, %d, %d);" % all,
            "fingers": lambda: "w.set_touch(true);",
        }[what](*rest)
        lines.append(call + " say(&mut w);")
    start = re.search(r"start\(\)", at.group(0)) and "start()"
    opened = "std::ui::test::open_with(start(), std::ui::Inbox::new<Msg>(), update, view)" if "inbox: &Inbox<Msg>" in re.search(r"^fn update.*", text, re.M).group(0) else "std::ui::test::open(start(), update, view)"
    main = "fn say(w: &mut std::ui::test::Window<Model, Msg>) { println(w.show()); println(\"--\"); println(w.places()); println(\"==\"); }\n\nfn main() {\n    let mut w = %s;\n    w.resize(%d, %d);\n    say(&mut w);\n    %s\n}\n" % (opened, size[0], size[1], "\n    ".join(lines))
    with open(path, "w", encoding="utf-8") as f:
        f.write(text[:at.start()] + main + text[at.end():])
    ran = subprocess.run([args.saanru, "run", "src/main.snru"], cwd=to, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    if ran.returncode:
        sys.exit("%s\n%s" % (path, ran.stderr.decode()[:4000]))
    out = []
    for part in ran.stdout.decode().split("==\n")[:-1]:
        shown, places = part.split("--\n")
        out.append((shown.strip("\n"), [[m.group(1)] + [float(x) for x in m.group(2).split()] for m in (re.match(r"\s*(\w+).*?((?: -?[\d.]+){4})$", line) for line in places.strip("\n").splitlines())]))
    return out


def page(folder, to, args):
    built = subprocess.run([args.saanru, "build", "src/main.snru", "--target", "web", "-o", to], cwd=folder, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    if built.returncode:
        sys.exit(built.stdout.decode()[:4000])


def do(p, step):
    what, rest = step[0], step[1:]
    find = lambda name, kind="": "named(%s,%s)" % (json.dumps(name), json.dumps(kind))
    if what == "click":
        p.click(find(rest[0]))
    elif what == "type":
        p.js("%s.focus()" % find(rest[0]))
        p.key("End")
        p.type(rest[1])
    elif what == "enter":
        p.js("%s.focus()" % find(rest[0]))
        p.key("Enter")
    elif what in ("key", "sign"):
        p.js("document.activeElement.blur()")
        p.key(rest[0])
    elif what == "choose":
        # The list of a `select` is of the system. This is what the browser does then.
        p.js("(s=>{ s.selectedIndex=[...s.options].findIndex(o=>o.textContent==%s); s.dispatchEvent(new Event('change',{bubbles:true})) })(%s)" % (json.dumps(rest[1].split("/")[-1]), find(rest[0], "select")))
    elif what == "scroll":
        p.js("%s.scrollTop=%d; new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)))" % (find(rest[0]), rest[1]))
    elif what == "size":
        p.call("Emulation.setDeviceMetricsOverride", width=rest[0], height=rest[1], deviceScaleFactor=1, mobile=False)
        p.js("new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)))")
    elif what == "escape":
        p.key("Escape")
    elif what == "letters":
        # As in the settings of the browser.
        p.call("Page.setFontSizes", fontSizes={"standard": rest[0] * 16 // 100})
        p.js("new Promise(r=>setTimeout(r,60))")
    elif what == "edges":
        p.call("Emulation.setSafeAreaInsetsOverride", insets=dict(zip(("left", "top", "right", "bottom"), rest)))
        p.js("new Promise(r=>setTimeout(r,60))")
    elif what == "fingers":
        p.call("Emulation.setTouchEmulationEnabled", enabled=True)
        p.js("new Promise(r=>setTimeout(r,60))")


def known(shown):
    """Without what a page does not have: the names of icons, and context menus as long as they are not open."""
    out, menu = [], None
    for line in re.sub(r'(?m)^(\s*icon) "[^"]*"', r"\1", shown).splitlines():
        deep = len(line) - len(line.lstrip())
        if menu is not None and deep > menu:
            continue
        menu = None
        around = next((o for o in reversed(out) if len(o) - len(o.lstrip()) < deep), "")
        if line.strip().startswith("menu ") and not around.strip().startswith("select"):
            menu = deep
            continue
        out.append(re.sub(r" icon=\S+| shortcut=\S+", "", line))
    return "\n".join(out)


def differs(p, want, most=1.0625):
    """What is not as `std::ui::test` has it. A page has other rows than a window of a list that is too long to be seen, so a view with one is not compared. `Table` has all its rows."""
    shown, places = want
    there = p.js("show()")
    if "list " not in shown.replace('list label="Table"', ""):
        shown = known(shown)
        if there != shown:
            return "it has other elements\n%s" % "\n".join(difflib.unified_diff(shown.splitlines(), there.splitlines(), "std::ui::test", "page", lineterm=""))
        all = p.js("places()")
        if [a[0] for a in all] != [b[0] for b in places]:
            return "it shows\n%s\nand should show\n%s" % (all, places)
        for i, (a, b) in enumerate(zip(all, places)):
            if any(abs(x - y) > most for x, y in zip([a[1], a[2], a[1] + a[3], a[2] + a[4]], [b[1], b[2], b[1] + b[3], b[2] + b[4]])):
                lines = [line.strip() for line in shown.splitlines() if not line.endswith(" hidden") and not re.match(r"\s*(menu|item|separator)", line)]
                return "element %d, %s, is at %s, and should be at %s" % (i, lines[i] if len(lines) == len(all) else a[0], a[1:], b[1:])
    return None


failed = 0


def check(name, problem):
    global failed
    if problem:
        failed += 1
        print("FAIL (%s): %s" % (name, problem))


def open_page(chrome, url, size, dark=False, before="", has_font=True):
    p = chrome.open(url, *size, dark=dark, before=before)
    p.wait("window.document.querySelector('#app *')")
    p.js(HELP)
    if has_font:
        p.js("(async()=>{ const s=document.createElement('style'); s.textContent='@font-face{font-family:T;src:url(data:font/ttf;base64,%s)} *{font-family:T !important}'; document.head.append(s); await document.fonts.load('16px T'); await new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r))) })()" % base64.b64encode(test_font()).decode())
    return p


def compare(chrome, name, folder, steps, size, args, tmp):
    want = program(folder, os.path.join(tmp, name + "-test"), steps, size, args)
    page(folder, os.path.join(tmp, name), args)
    url, server = serve(os.path.join(tmp, name))
    p = open_page(chrome, url, size)
    for i, w in enumerate(want):
        try:
            if i:
                do(p, steps[i - 1])
            check("%s, %s" % (name, " ".join(map(str, steps[i - 1])) if i else "at first"), differs(p, w))
        except Failed as e:
            check("%s, %s" % (name, steps[i - 1] if i else "at first"), str(e))
        if args.pictures:
            p.picture(os.path.join(args.pictures, "%s-%d.png" % (name, i)))
    check(name, p.said())
    return url, server


def said(p):
    return p.js("named('said').textContent")


def wants(p, name, code, want, seconds=2):
    """Waits a moment until `code` is `want`."""
    try:
        p.wait("JSON.stringify(%s)==%s" % (code, json.dumps(json.dumps(want, ensure_ascii=False, separators=(",", ":")), ensure_ascii=False)), seconds)
    except Failed:
        check(name, "%s is %r, and should be %r" % (code, p.js(code), want))


def alone(chrome, url, tmp):
    """What only a page has."""
    p = open_page(chrome, url, (800, 600))
    caret = lambda name: "[named(%r).value, named(%r).selectionStart, named(%r).selectionEnd]" % (name, name, name)
    # Compare with a browser-owned control at the same on-screen position. At a bidi boundary
    # the browser decides which visual side of a logical index it uses.
    for sample in ("latin", "אבגד", "aאבגדz", "A👩‍🚀éZ"):
        paths = []
        for plain in (True, False):
            p.js("""window.field = named('Text'); field.scrollIntoView();
                if (%s) {
                    const r = field.getBoundingClientRect(), c = field.cloneNode();
                    Object.assign(c.style, {position:'fixed', left:r.x+'px', top:r.y+'px',
                        width:r.width+'px', height:r.height+'px', boxSizing:'border-box', zIndex:100});
                    document.body.appendChild(c); window.field = c;
                }
                field.focus(); field.select()""" % ('true' if plain else 'false'))
            p.call("Input.insertText", text=sample)
            x, y = p.js("""(e=>{const r=e.getBoundingClientRect(),s=getComputedStyle(e);
                return [r.x+parseFloat(s.paddingLeft)+parseFloat(s.borderLeftWidth)+6,r.y+r.height/2]})(field)""")
            p.click_at(x, y)
            state = "[field.value, field.selectionStart, field.selectionEnd, field.selectionDirection]"
            path = [p.js(state)]
            for key, mods in [("ArrowRight", SHIFT), ("ArrowRight", 0), ("ArrowLeft", SHIFT), ("Backspace", 0)]:
                p.key(key, mods)
                path.append(p.js(state))
            paths.append(path)
            if plain:
                p.js("field.remove()")
        check("browser caret and selection for %r" % sample, "" if paths[0] == paths[1] else repr(paths))
    p.js("named('Text').select()")
    p.key("Backspace")
    # An input method has its own text in there, whatever else happens, and the program gets what comes out of it.
    p.click("named('Text')")
    p.type("ab")
    p.key("ArrowLeft")
    p.call("Input.imeSetComposition", text="に", selectionStart=1, selectionEnd=1)
    wants(p, "input method", caret("Text"), ["aにb", 2, 2])
    p.js("named('Later').click()")
    wants(p, "a task while an input method is on", "named('said').textContent", "later")
    wants(p, "input method after a change of the page", caret("Text"), ["aにb", 2, 2])
    p.call("Input.insertText", text="日本")
    wants(p, "after the input method", caret("Text"), ["a日本b", 3, 3])
    p.key("Enter")
    wants(p, "what the program got from the input method", "named('said').textContent", "a日本b")
    # The model decides what is in it, and the caret stays where one types.
    p.click("named('Code')")
    p.type("abcd")
    p.key("ArrowLeft"), p.key("ArrowLeft"), p.key("-")
    wants(p, "a sign that the model drops", caret("Code"), ["ABCD", 2, 2])
    p.key("x")
    wants(p, "a sign that the model changes", caret("Code"), ["ABXCD", 3, 3])
    p.key("Backspace")
    wants(p, "a sign that goes", caret("Code"), ["ABCD", 2, 2])
    # Keys: those of a text are not for the program, and others are.
    p.key("ArrowDown")
    check("a key that the text wants", said(p) != "a日本b" and said(p))
    p.click("named('Note')")
    p.js("document.activeElement.select()")
    p.key("z"), p.key("Enter")
    wants(p, "a line in a textarea", "named('Note').value", "z\n")
    p.key("Enter", COMMAND)
    wants(p, "a textarea that is sent", "named('said').textContent", "sent")
    p.js("window.last=null; addEventListener('keydown',e=>last=e)")
    p.js("document.activeElement.blur()")
    p.key("ArrowDown")
    wants(p, "a key that the program takes", "[last.defaultPrevented, named('said').textContent]", [True, "down"])
    p.key("ArrowUp")
    wants(p, "a key that it does not take", "last.defaultPrevented", False)
    # Buttons with keys, and the focus.
    p.js("named('On').focus()")
    p.key(" ")
    wants(p, "a checkbox with the space bar", "named('On').checked", True)
    p.js("named('Later').focus()")
    p.key("Tab")
    wants(p, "the next one with the Tab key", "label(document.activeElement) || document.activeElement.textContent", "Clear")
    # A context menu: with the pointer, with keys and with the key of an item.
    p.click("named('Right here')", "right")
    p.wait("document.querySelector('.m')")
    wants(p, "a context menu", "[...document.querySelectorAll('.m > *')].map(e=>e.textContent)", ["Copy" + p.js("document.querySelector('.m kbd').textContent"), "", "Turn›", "✓Marked"])
    p.key("ArrowDown"), p.key("ArrowDown"), p.key("ArrowRight"), p.key("Enter")
    wants(p, "an item in a menu of a menu", "[named('said').textContent, document.querySelectorAll('.m').length]", ["left", 0])
    p.click("named('Right here')", "right")
    p.key("Escape")
    wants(p, "a menu that is closed", "document.querySelectorAll('.m').length", 0)
    # A dialog has the focus, and gives it back.
    p.click("named('Ask')")
    wants(p, "the focus of a dialog", "[label(document.activeElement), document.activeElement.selectionEnd]", ["Name", 4])
    p.click_at(5, 5)
    wants(p, "a click beside a dialog", "[named('said').textContent, document.activeElement.textContent]", ["closed", "Ask"])
    # Questions.
    p.click("named('Delete')")
    wants(p, "a question", "document.querySelector('.q').innerText.split(/\\n+/)", ["Delete it?", "It does not come back.", "Cancel", "Delete"])
    p.click("document.querySelector('.q button:last-child')")
    wants(p, "a yes", "named('said').textContent", "deleted")
    p.click("named('Delete')")
    p.wait("document.querySelector('.q')")
    p.key("Escape")
    wants(p, "a no", "[named('said').textContent, document.activeElement.textContent]", ["kept", "Delete"])
    path = os.path.join(tmp, "note.txt")
    with open(path, "w", encoding="utf-8") as f:
        f.write("what is in it: ü")
    p.call("Page.setInterceptFileChooserDialog", enabled=True)
    p.click("named('Open')")
    for _ in range(200):
        chosen = [e for e in chrome.events if e["method"] == "Page.fileChooserOpened"]
        if chosen:
            break
        p.js("0")
    p.call("DOM.setFileInputFiles", files=[path], backendNodeId=chosen[-1]["params"]["backendNodeId"])
    wants(p, "a file", "named('said').textContent.replace(/^.*\\//,'')", "note.txt: what is in it: ü")
    # A picture that the program makes from another one, which only the browser can do.
    path = os.path.join(tmp, "steps.png")
    with open(path, "wb") as f:
        f.write(remake.png(remake.W, remake.H, remake.steps))
    before = len(chrome.events)
    p.click("named('Open')")
    for _ in range(200):
        chosen = [e for e in chrome.events[before:] if e["method"] == "Page.fileChooserOpened"]
        if chosen:
            break
        p.js("0")
    p.call("DOM.setFileInputFiles", files=[path], backendNodeId=chosen[-1]["params"]["backendNodeId"])
    wants(p, "a picture from another one", "named('said').textContent", "30 x 20, a JPEG as well, not the same; it is no picture that this browser knows", 20)
    # Without a dialog of the browser for it, a file that is saved goes to where all go.
    p.js("window.showSaveFilePicker=undefined")
    chrome.call("Browser.setDownloadBehavior", behavior="allow", downloadPath=tmp)
    p.click("named('Keep')")
    wants(p, "a file that is saved", "named('said').textContent", "saved")
    kept = os.path.join(tmp, "kept.txt")
    for _ in range(200):
        if os.path.exists(kept) and os.path.getsize(kept):
            break
        time.sleep(0.01)
    check("what is in it", open(kept).read() != "saved\n" if os.path.exists(kept) else "there is no file")
    # Files that are dropped: on a zone, on something in one that is disabled, and beside all.
    files = [os.path.join(tmp, n) for n in ("note.txt", "50%.txt")]
    shutil.copy(files[0], files[1])
    look = "[getComputedStyle(named('Zone')).backgroundColor, document.querySelectorAll('[data-drop]').length]"

    def carry(element, *kinds):
        x, y = p.middle(element)
        for kind in kinds:
            p.call("Input.dispatchDragEvent", type=kind, x=x, y=y, data={"items": [], "files": files, "dragOperationsMask": 1})
    p.click("named('Delete')")
    p.click("document.querySelector('.q button:last-child')")
    wants(p, "before files are dropped", "named('said').textContent", "deleted")
    carry("named('Files')", "dragEnter", "dragOver")
    wants(p, "files over a zone", look, ["rgb(0, 255, 0)", 1])
    carry("named('Not here')", "dragOver")
    wants(p, "files over a button that takes none now", look, ["rgba(0, 0, 0, 0)", 0])
    carry("named('Not here')", "drop")
    carry("named('Text')", "dragEnter", "dragOver", "drop")
    p.js("new Promise(r=>setTimeout(r,200))")
    wants(p, "files dropped beside it", "[named('said').textContent, location.pathname.length < 20]", ["deleted", True])
    carry("named('Files')", "dragEnter", "dragOver", "drop")
    wants(p, "files dropped on a zone", "named('said').textContent", "note.txt: 17 bytes; 50%.txt: 17 bytes; ")
    wants(p, "a zone after that", look, ["rgba(0, 0, 0, 0)", 0])
    # A row that has the focus keeps it when others change places around it, and so does what is typed.
    p.click("named('Rows')")
    p.js("named('Drop 5').focus()")
    for name in ("Reverse", "Swap", "Insert"):
        p.js("named(%r).click()" % name)
        wants(p, "the focus after " + name, "label(document.activeElement)", "Drop 5")
    # A list with a million rows, of which few are there, up to both ends of it.
    p.click("named('List')")
    rows = "[...document.querySelectorAll('.i')].filter(r=>{ const a=r.getBoundingClientRect(), b=named('Many').getBoundingClientRect(); return a.bottom>b.top+4&&a.top<b.bottom-4 }).map(r=>[r.firstChild.firstChild.textContent, Math.round(r.getBoundingClientRect().top-named('Many').getBoundingClientRect().top)])"
    seen = lambda: p.js(rows)
    p.wait("%s.length > 10" % rows)
    first = seen()
    check("the first rows", first[0] != ["#0", 4] and first)
    check("how many rows are there", p.js("document.querySelectorAll('.i').length") > 60 and p.js("document.querySelectorAll('.i').length"))
    p.js("new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)))")
    for by in (200, 1000, 4000, 300):
        p.mouse("mouseWheel", 300, 300, deltaX=0, deltaY=by)
        p.js("new Promise(r=>setTimeout(r,120))")
    now = seen()
    at = 5500 // 20
    check("rows after 5,500 pixels with a wheel", abs(int(now[0][0][1:]) - at) > 1 and now)
    for part, want in (("0.5", 500000), ("1", 999999)):
        p.js("named('Many').scrollTop=named('Many').scrollHeight*%s; new Promise(r=>setTimeout(r,120))" % part)
        now = seen()
        n = int(now[-1 if part == "1" else len(now) // 2][0][1:])
        check("rows at %s of the list" % part, abs(n - want) > (0 if part == "1" else 60) and now)
        check("rows next to each other at %s" % part, any(int(b[0][1:]) != int(a[0][1:]) + 1 or b[1] - a[1] != 20 for a, b in zip(now, now[1:])) and now)
    before = int(seen()[0][0][1:])
    for _ in range(10):
        p.mouse("mouseWheel", 300, 300, deltaX=0, deltaY=-400)
        p.js("new Promise(r=>setTimeout(r,60))")
    now = int(seen()[0][0][1:])
    check("4,000 pixels back from the end", abs(before - 200 - now) > 1 and [before, now])
    # An error of the program stands in the page.
    p.click("named('Inputs')")
    p.click("named('Stop')")
    p.wait("document.querySelector('.e')")
    text = p.js("document.querySelector('.e').textContent")
    check("an error", "main.snru:" not in text and text)
    p.close()
    # In the dark, and the custom property that goes by it.
    p = open_page(chrome, url, (800, 600), dark=True)
    look = "[getComputedStyle(document.querySelector('.r button')).backgroundColor, getComputedStyle(document.querySelector('#app > div')).backgroundColor]"
    wants(p, "a page in the dark", look, ["rgb(51, 65, 85)", "rgb(17, 24, 39)"])
    p.close()


# The time of the frames, which passes only when a play says so.
CLOCK = """
window.time=1000; const real=requestAnimationFrame; window.requestAnimationFrame=f=>real(()=>f(window.time))
window.frames=n=>new Promise(r=>{ const next=()=>n--?real(next):r(); next() })
"""
KEYS = {"2": "Escape", "3": "Tab", "6": "ArrowUp", "7": "ArrowDown", "8": "ArrowLeft", "9": "ArrowRight", "10": "Home", "11": "End", "12": "PageUp", "13": "PageDown", "102": "F2", "103": "F3", "104": "F4", "106": "F6"}


def played(chrome, name, program, size, args, tmp, play=None, touches=False):
    """A program of `tests/ui/window`, which is played as its window is, and has to print the same. Returns its pictures."""
    play = play or os.path.splitext(program)[0]
    folder = os.path.join(tmp, name)
    built = subprocess.run([args.saanru, "build", program, "--target", "web", "-o", folder], cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    if built.returncode:
        sys.exit(built.stdout.decode()[:4000])
    url, server = serve(folder)
    chrome.call("Browser.grantPermissions", origin=url.rstrip("/"), permissions=["clipboardReadWrite", "clipboardSanitizedWrite"])
    p = open_page(chrome, url, size, before=CLOCK, has_font=False)
    p.js("document.fonts.ready.then(() => frames(4))")
    if touches:
        p.call("Emulation.setTouchEmulationEnabled", enabled=True)
    look = {"prefers-color-scheme": "light", "prefers-reduced-motion": "no-preference"}
    held, finger, shots = [None], [None], []

    def button(kind, x, y, name, clicks, mods):
        p.mouse(kind, x, y, button=name, clickCount=clicks, modifiers=mods)
        held[0] = name if kind == "mousePressed" else None

    with open(play + ".txt", encoding="utf-8") as f:
        steps = [line.split() for line in f if line.strip()]
    for what, *rest in steps:
        at = [float(x) for x in rest[:2]] if len(rest) > 1 else []
        mods = SHIFT if rest[2:] == ["shift"] else 0
        if what in ("move", "drag"):
            p.mouse("mouseMoved", *at, **({"button": held[0], "buttons": {"left": 1, "right": 2}[held[0]]} if held[0] else {}))
        elif what in ("down", "right"):
            button("mousePressed", *at, {"down": "left"}.get(what, what), 1, mods)
        elif what == "up":
            button("mouseReleased", *at, held[0] or "left", 1, mods)
        elif what in ("click", "clicks"):
            p.mouse("mouseMoved", *at)
            for kind in ("mousePressed", "mouseReleased"):
                button(kind, *at, "left", int(rest[2]) if what == "clicks" else 1, 0)
        elif what == "key":
            p.key(KEYS[rest[0]], SHIFT if rest[1:] == ["1"] else 0)
        elif what == "finger":
            # It goes down, or moves, and without a place it goes up.
            kind = "touchEnd" if not at else "touchMove" if finger[0] else "touchStart"
            p.call("Input.dispatchTouchEvent", type=kind, touchPoints=[{"x": at[0], "y": at[1]}] if at else [])
            finger[0] = at
        elif what == "answer":
            p.wait("document.querySelector('.q')")
            p.js("console.log('asks '+document.querySelector('.q p').textContent)")
            p.js("document.querySelector('.q button:last-child').click()")
        elif what == "scroll":
            p.js("(e=>{ while(e.scrollHeight<=e.clientHeight||getComputedStyle(e).overflowY!='auto') e=e.parentNode; e.scrollTop+=%s })(document.elementFromPoint(%s,%s))" % (rest[2], *at))
        elif what in ("stop", "pass"):
            p.js("window.time+=%s" % (rest[0] if rest else 0))
        elif what in ("dark", "light", "calm"):
            look["prefers-reduced-motion" if what == "calm" else "prefers-color-scheme"] = "reduce" if what == "calm" else what
            p.call("Emulation.setEmulatedMedia", features=[{"name": k, "value": v} for k, v in look.items()])
        elif what == "shot":
            # Pictures in a background come when they have been read.
            p.js("new Promise(r=>setTimeout(r,200))")
            shots.append(os.path.join(args.pictures or tmp, name + "-" + rest[0] + ("" if rest[0].endswith(".png") else ".png")))
            p.picture(shots[-1])
        elif what == "wait" and int(rest[0]) > 200:
            time.sleep(int(rest[0]) / 1000)
        p.js("frames(4)")
    with open(play + "_expected.txt", encoding="utf-8") as f:
        want = f.read().replace("closed\n", "")
    there = p.said() + "\n"
    check(name, there != want and "".join(difflib.unified_diff(want.splitlines(True), there.splitlines(True), "window", "page")))
    if args.pictures:
        p.picture(os.path.join(args.pictures, name + ".png"))
    p.close()
    return shots


def heard(chrome, args, tmp):
    """What elements can hear of."""
    played(chrome, "pointer", os.path.join(ROOT, "tests/ui/window/pointer.snru"), (500, 500), args, tmp)


def drawn(chrome, args, tmp):
    """What a program draws by itself: `canvas.py` looks at a page as at a window."""
    shots = played(chrome, "canvas", os.path.join(ROOT, "tests/ui/window/canvas.snru"), (900, 640), args, tmp)
    looked_at("pictures of a canvas", "canvas.py", shots)


def moved(chrome, args, tmp):
    """Sliders, tabs and tips, with a mouse and keys: `controls.py` looks at a page as at a window."""
    folder = os.path.join(ROOT, "tests/ui/window/controls")
    shots = played(chrome, "controls", os.path.join(folder, "main.snru"), (500, 400), args, tmp, os.path.join(folder, "events"))
    looked_at("pictures of controls", "controls/controls.py", shots)


def gallery(chrome, args, tmp):
    """Use real browser input to select, filter and save a record, then run a palette command."""
    folder = os.path.join(tmp, "gallery")
    page(os.path.join(ROOT, "examples/ui/gallery"), folder, args)
    url, server = serve(folder)
    try:
        p = open_page(chrome, url, (900, 560), has_font=False)
        p.wait("named('10000 recordings')")
        check("gallery virtualizes the library", p.js("document.querySelectorAll('[role=listitem]').length >= 100"))
        p.click("named('Tidal inlet 2')")
        p.wait("named('Remove from saved')")
        p.click("named('Search recordings')")
        p.call("Input.insertText", text="9999")
        p.wait("named('1 recording') && named('Stone bridge 9999')")
        p.click("named('Save recording')")
        p.wait("named('Remove from saved')")
        p.key("k", COMMAND)
        p.wait("document.querySelector('dialog[open]')")
        p.click("named('Find a command')")
        p.type("show")
        p.wait("!named('Toggle saved recording')")
        p.key("ArrowDown")
        p.key("Enter")
        p.wait("named('Saved recordings') && !document.querySelector('dialog[open]')")
        p.call("Emulation.setDeviceMetricsOverride", width=360, height=625, deviceScaleFactor=1, mobile=False)
        p.wait("innerWidth == 360")
        check("gallery fits a narrow window", p.js("document.body.scrollWidth > innerWidth"))
        check("gallery", p.said())
        p.close()
    finally:
        server.shutdown()


def split_editor(chrome, args, tmp):
    folder = os.path.join(tmp, "split-editor")
    page(os.path.join(ROOT, "examples/ui/split_editor"), folder, args)
    url, server = serve(folder)
    try:
        p = open_page(chrome, url, (900, 560), has_font=False)
        p.js("window.leftField=named('Left pane','textarea');window.rightField=named('Right pane','textarea')")
        p.js("rightField.focus();rightField.setSelectionRange(6,13);leftField.focus();leftField.setSelectionRange(0,0)")
        p.call("Input.insertText", text="My ")
        p.wait("rightField.value == 'My Field journal\\n' && rightField.selectionStart == 9 && rightField.selectionEnd == 16")
        p.js("rightField.focus()")
        p.call("Input.imeSetComposition", text="海", selectionStart=1, selectionEnd=1)
        p.wait("rightField.value.includes('海') && !leftField.value.includes('海')")
        p.call("Input.insertText", text="海")
        p.wait("leftField.value == 'My Field 海\\n' && leftField.value == rightField.value")
        p.key("z", COMMAND | ALT)
        p.wait("leftField.value == 'My Field journal\\n' && rightField.value == leftField.value")
        p.click("named('Redo','button')")
        p.wait("leftField.value == 'My Field 海\\n' && rightField.value == leftField.value")
        check("split editor", p.said())
        p.close()
    finally:
        server.shutdown()


def touched(chrome, args, tmp):
    """The same with a finger."""
    folder = os.path.join(ROOT, "tests/ui/window/controls")
    played(chrome, "touch", os.path.join(folder, "main.snru"), (500, 400), args, tmp, os.path.join(folder, "touch"), touches=True)


def scrolled(chrome, args, tmp):
    """A list with rows of several heights, and headers."""
    source = os.path.join(ROOT, "tests/ui/window")
    played(chrome, "rows", os.path.join(source, "rows.snru"), (300, 400), args, tmp)
    played(chrome, "indexed_rows", os.path.join(source, "indexed_rows.snru"), (300, 400), args, tmp, os.path.join(source, "rows"))
    # The JS host protocol carries height as well as offsets in two words.
    wide = os.path.join(tmp, "wide")
    os.makedirs(os.path.join(wide, "src"))
    with open(os.path.join(wide, "src/main.snru"), "w", encoding="utf-8") as f:
        f.write("""mod std;
use std::ui::Ui;
use std::ui::rows::Index;
fn view(index: &Index) -> Ui<i64> { ui { list(label = "Tall", height = 80, row_index = index.clone()) {
    for i in 0..index.len() { text(int_to_str(i)) }
} } }
fn main() { std::ui::run("Tall", Index::new(2, 3000000000), |index: &mut Index, m: i64| {}, view); }
""")
    folder = os.path.join(tmp, "wide-page")
    page(wide, folder, args)
    url, server = serve(folder)
    p = open_page(chrome, url, (300, 400), has_font=False)
    geometry = p.js("named('Tall').$each.map(row => row.slice(0,3))")
    expected = [[0, 0, 3000000000], [1, 3000000000, 3000000000]]
    check("tall indexed rows keep their full pixel height", geometry != expected and f"got {geometry!r}")
    p.close()
    server.shutdown()


def kept(chrome, args, tmp):
    """What is `sticky`."""
    played(chrome, "sticky", os.path.join(ROOT, "tests/ui/window/sticky.snru"), (400, 300), args, tmp)


def looked_at(what, script, shots):
    looked = subprocess.run([sys.executable, "-B", os.path.join(ROOT, "tests/ui/window", script), *shots], stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    check(what, looked.returncode and looked.stdout.decode())


def written(chrome, args, tmp):
    """Fonts that the program has with it: a text is as wide in Chrome as in a window."""
    folder = os.path.join(tmp, "font-project")
    shutil.copytree(os.path.join(ROOT, "tests/ui/window/fonts"), folder)
    subprocess.run([sys.executable, "-B", os.path.join(folder, "make.py"), "make", os.path.join(folder, "files")], check=True)
    played(chrome, "fonts", os.path.join(folder, "main.snru"), (900, 640), args, tmp, os.path.join(folder, "play"))


TOLD = """mod std;
use std::ui::app;
use std::ui::{Inbox, Ui};

struct Model { count: i64 }
enum Msg { Tell }

fn update(m: &mut Model, msg: Msg, inbox: &Inbox<Msg>) {
    m.count += 1;
    println(app::notify(inbox, "Next", format("song {} é", [int_to_str(m.count)])), app::badge(inbox, m.count), app::badge(inbox, 0));
}

fn view(m: &Model) -> Ui<Msg> { ui { button(on_click = Msg::Tell) { text("Tell") } } }

fn main() {
    let inbox = Inbox::new<Msg>();
    println(app::notify(&inbox, "a", "b"), app::badge(&inbox, 1));
    std::ui::run_with("Told", Model { count: 0 }, inbox, update, view);
}
"""
# A browser that writes down what it is told, and a user who says yes, no, or has said it before.
TELLS = """window.log=[]; window.Notification=class { constructor(t,o){ log.push(t+": "+o.body); this.close=()=>log.push("closed"); window.last=this } static permission="%s"
  static async requestPermission(){ log.push("asks"); return Notification.permission="%s" } }
navigator.setAppBadge=async n=>{ log.push("badge "+n); throw new Error("no") }; navigator.clearAppBadge=async()=>{ log.push("no badge") }"""


def told(chrome, args, tmp):
    """Notifications and the number on the icon, with a user who allows them or does not, and in a browser that has none."""
    path, folder = os.path.join(tmp, "told.snru"), os.path.join(tmp, "told")
    with open(path, "w", encoding="utf-8") as f:
        f.write(TOLD)
    built = subprocess.run([args.saanru, "build", path, "--target", "web", "-o", folder], stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    if built.returncode:
        sys.exit(built.stdout.decode()[:4000])
    url, server = serve(folder)
    badges = "badge 1,no badge"
    for before, says, log in [
        (TELLS % ("default", "granted"), ["true true true"] * 2, "asks," + badges + ",Next: song 1 é,Next: song 2 é,badge 2,no badge,closed"),
        (TELLS % ("default", "denied"), ["true true true", "false true true"], "asks," + badges + ",badge 2,no badge"),
        (TELLS % ("denied", ""), ["false true true"] * 2, badges + ",badge 2,no badge"),
        ("window.log=[]; delete window.Notification; delete Navigator.prototype.setAppBadge", ["false false false"] * 2, ""),
    ]:
        p = open_page(chrome, url, (500, 500), before=before, has_font=False)
        for _ in says:
            p.js("named('Tell').click()")
            time.sleep(0.2)
        p.js("window.last&&last.onclick()")
        got = (p.said().split("\n"), p.js("log.join()"))
        want = (["false false"] + says, log)
        check("what a browser is told", got != want and f"{got}\nand should be\n{want}")
        p.close()


def surfaces(chrome, args, tmp):
    """What stands in a background: the script that looks at the window looks at the page too."""
    folder = os.path.join(ROOT, "tests/ui/window/surfaces")
    shots = played(chrome, "surfaces", os.path.join(folder, "main.snru"), (600, 240), args, tmp, os.path.join(folder, "events"))
    looked_at("pictures of surfaces", "surfaces/surfaces.py", ["check", *shots])


def refused(args, tmp):
    """What no page can do is an error with its place."""
    path = os.path.join(tmp, "refused.snru")
    for start in STARTS:
        with open(path, "w", encoding="utf-8") as f:
            f.write(REFUSED + "fn main() { %s; }\n" % start)
        said = subprocess.run([args.saanru, "build", path, "--target", "web", "-o", os.path.join(tmp, "refused")], stdout=subprocess.PIPE, stderr=subprocess.STDOUT).stdout.decode()
        for line, words in [(12, "a page cannot open a folder"), (20, "a page has no menu bar"), (25, "a page cannot open a `window`")]:
            check("refused in line %d with %s" % (line, start), not re.search(r"error\[E_UI\]: %s; [^\n]*\n  --> \S*refused.snru:%d:" % (re.escape(words), line), said) and said)
        check("refused with %s" % start, said.count("error[") != 3 and said)
    # What a page is never told, and the icon beside the clock. Not in the project, whose `std` is no library.
    calls = ["on_open(&inbox, |what: Vec<String>| -> Msg { Msg::A })", "on_reopen(&inbox, || -> Msg { Msg::A })", "to_front(&inbox)", "quit(&inbox)"]
    for call in calls + ["id()"]:
        with open(path, "w", encoding="utf-8") as f:
            f.write("mod std;\nuse std::ui::{Inbox, Ui};\nuse std::vec::Vec;\nenum Msg { A }\nfn view(n: &i64) -> Ui<Msg> { ui { text(\"a\") %s } }\nfn main() {\n    let inbox = Inbox::new<Msg>();\n    std::ui::app::%s;\n    std::ui::run_with(\"a\", 1, inbox, |n: &mut i64, m: Msg, i: &Inbox<Msg>| {}, view);\n}\n" % ("tray(\"a\") { }" if call == "id()" else "", call))
        said = subprocess.run([args.saanru, "build", path, "--target", "web", "-o", os.path.join(tmp, "refused")], cwd=tmp, stdout=subprocess.PIPE, stderr=subprocess.STDOUT).stdout.decode()
        name = call.split("(")[0]
        want = r"error\[E_UI\]: a page has no `tray`[^\n]*\n  --> \S*refused.snru:5:" if name == "id" else r"a page of a browser cannot do what `std::ui::app::%s` does: [^\n]*\n  --> \S*refused.snru:8:" % name
        check("refused: %s" % call, (not re.search(want, said) or said.count("error[") != 1) and said)


REFUSED = """mod std;
use std::result::Maybe;
use std::ui::{Inbox, Ui};

struct Model { count: i64 }
enum Msg { Add, Folder(Maybe<String>) }

fn update(m: &mut Model, msg: Msg, inbox: &Inbox<Msg>) {
    match msg {
        Msg::Add => {
            m.count += 1;
            inbox.open_folder("Which one?", |p: Maybe<String>| -> Msg { Msg::Folder(p) });
        }
        Msg::Folder(p) => {}
    }
}

fn view(m: &Model) -> Ui<Msg> {
    ui {
        menu("File") { item("Add", on_click = Msg::Add) }
        column {
            menu("Edit") { item("Add", on_click = Msg::Add) }
            text("a")
        }
        window("Another") { text("b") }
    }
}
"""
STARTS = [
    'std::ui::run_with("Refused", Model { count: 0 }, Inbox::new<Msg>(), update, view)',
    'std::ui::run_as(std::ui::options("Refused"), Model { count: 0 }, Inbox::new<Msg>(), update, view)',
    'std::ui::run_guarded(std::ui::options("Refused"), Model { count: 0 }, Inbox::new<Msg>(), update, view, |m: &mut Model| -> bool { true })',
]


TASKS = [("type", "New task", "Buy tea"), ("enter", "New task"), ("click", "Buy tea"), ("click", "Done"), ("click", "Clear done"), ("click", "All"), ("type", "New task", "Zwölf € 你"), ("click", "Add"), ("size", 500, 300), ("click", "Remove Add a task of your own")]
COVERS = [("key", "ArrowLeft"), ("click", "Harbour"), ("key", "ArrowRight"), ("click", "Play"), ("click", "Remove"), ("escape", "Remove this album?"), ("click", "Next"), ("size", 700, 600)]
ALL = [
    ("type", "Text", "Hi"), ("enter", "Text"), ("type", "Code", "ab-c"), ("type", "Note", "!"), ("click", "On"), ("click", "Stuck"), ("click", "On"), ("choose", "Size", "More/Huge"), ("choose", "Size", "Small"),
    ("click", "Clear"), ("click", "Ask"), ("type", "Name", "x"), ("click", "Done"), ("click", "Ask"), ("escape", "Sure?"), ("key", "ArrowDown"), ("sign", "?"), ("sign", "q"),
    ("click", "Rows"), ("click", "Reverse"), ("click", "Swap"), ("click", "Insert"), ("click", "Drop 3"), ("click", "Reverse"), ("click", "Insert"), ("scroll", "All", 60),
    ("click", "Looks"), ("click", "Wide"), ("click", "Big"), ("click", "pinned"), ("size", 600, 600), ("click", "Inputs"), ("click", "Looks"), ("click", "Inputs"), ("click", "Cells"), ("size", 800, 600),
]

SIZES = [
    ("letters", 200), ("size", 1700, 700), ("size", 500, 900), ("letters", 125), ("click", "Larger"), ("click", "Smaller"), ("letters", 75), ("size", 400, 300), ("letters", 100), ("size", 300, 500), ("size", 1100, 600),
    ("edges", 20, 30, 40, 50), ("size", 900, 310), ("fingers",), ("letters", 300),
]


# Times in the page: until the elements are right, and until the browser has laid them out as well.
TIMES = """
window.after=async f=>{ const t=performance.now(); f(); for(let i=0;i<40;i++) await 0; const a=performance.now(); document.body.offsetHeight; return [a-t, performance.now()-t] }
window.rest=()=>new Promise(r=>setTimeout(r,20))
window.middle=all=>[0,1].map(k=>all.map(x=>x[k]).sort((a,b)=>a-b)[all.length>>1])
window.times=async(name,count,first)=>{ const all=[], own=named(name), other=first&&named(first); for(let i=0;i<count;i++){ if(other){ await after(()=>other.click()); await rest() } all.push(await after(()=>own.click())); await rest() } return middle(all) }
window.plain=async count=>{ const all=[], box=document.querySelector(".v"), like=[...box.querySelectorAll(":scope > :first-child, :scope > :first-child > *")].map(e=>e.className)
  const make=(tag,name,text)=>{ const e=document.createElement(tag); if(name) e.className=name; if(text!==undefined) e.textContent=text; return e }
  for(let k=0;k<count;k++){ box.textContent=""; box.offsetHeight; await rest(); all.push(await after(()=>{ const f=document.createDocumentFragment()
    for(let i=0;i<1000;i++){ const r=make("div",like[0]), n=make("button",like[2]), x=make("button",like[3]); n.type=x.type="button"; x.setAttribute("aria-label","Remove"); n.append(make("p","","a thing with the number "+i)); x.append(make("p","","x")); r.append(make("p",like[1],i),n,x); f.append(r) }
    box.append(f) })) } return middle(all) }
"""


def measure(chrome, args, tmp):
    """The goals: how large the files are, how long until something is there, and how long a change takes."""
    counter = os.path.join(tmp, "counter")
    os.makedirs(os.path.join(counter, "src"))
    with open(os.path.join(counter, "src", "main.snru"), "w") as f:
        f.write(COUNTER)
    for name, folder in [("counter", counter), ("tasks", os.path.join(ROOT, "examples/ui/tasks")), ("covers", os.path.join(ROOT, "examples/ui/covers")), ("speed", os.path.join(HERE, "ui_speed"))]:
        to = os.path.join(tmp, name + "-page")
        page(folder, to, args)
        sizes = {f: len(gzip.compress(open(os.path.join(to, f), "rb").read(), 9)) for f in ("index.html", "app.js", "app.css", "app.wasm")}
        print("%s: %.1f kB with gzip (%s)" % (name, sum(sizes.values()) / 1000, ", ".join("%s %.1f" % (f, n / 1000) for f, n in sizes.items())))
        url, server = serve(to)
        first = []
        for _ in range(9):
            p = chrome.open(url)
            p.wait("performance.getEntriesByName('first-contentful-paint').length && document.querySelector('#app *')")
            first.append(p.js("performance.getEntriesByName('first-contentful-paint')[0].startTime"))
            p.close()
        print("%s: first paint after %.0f ms (middle of 9, %.0f to %.0f)" % (name, sorted(first)[4], min(first), max(first)))
    p = open_page(chrome, url, (900, 700), has_font=False)
    p.js(TIMES)
    say = lambda what, code: print("%-34s %6.2f ms, with layout %6.2f ms" % (what, *p.js(code)))
    say("1,000 rows made", "times('make',15,'clear')")
    say("the same with plain JavaScript", "(async()=>{ await after(()=>named('make').click()); return plain(15) })()")
    p.close()
    p = open_page(chrome, url, (900, 700), has_font=False)
    p.js(TIMES)
    p.js("times('make',1)")
    say("two rows swapped, of 1,000", "times('swap',15)")
    p.js("times('many',1)")
    say("one text changed, of 10,000 rows", "times('change',21)")


COUNTER = """mod std;
use std::ui::Ui;

struct Model { count: i64 }
enum Msg { Add }

fn update(m: &mut Model, msg: Msg) { match msg { Msg::Add => { m.count += 1; } } }

fn view(m: &Model) -> Ui<Msg> { ui { column(gap = 8, padding = 16) { text(int_to_str(m.count)) button(on_click = Msg::Add) { text("Add") } } } }

fn main() { std::ui::run("Counter", Model { count: 0 }, update, view); }
"""


def main():
    a = argparse.ArgumentParser(usage=__doc__.split("usage: ")[1])
    a.add_argument("saanru")
    a.add_argument("--browser")
    a.add_argument("--only")
    a.add_argument("--pictures")
    a.add_argument("--measure", action="store_true")
    args = a.parse_args()
    args.saanru = os.path.abspath(args.saanru)
    if args.pictures:
        os.makedirs(args.pictures, exist_ok=True)
    chrome = Chrome(args.browser)
    try:
        with tempfile.TemporaryDirectory() as tmp:
            if args.measure:
                return measure(chrome, args, tmp)
            refused(args, tmp)
            for name, of in [("told", told), ("pointer", heard), ("canvas", drawn), ("fonts", written), ("controls", moved), ("touch", touched), ("rows", scrolled), ("sticky", kept), ("surfaces", surfaces), ("gallery", gallery), ("split_editor", split_editor)]:
                if not args.only or args.only == name:
                    of(chrome, args, tmp)
            for name, folder, steps, size in [("tasks", "examples/ui/tasks", TASKS, (900, 640)), ("covers", "examples/ui/covers", COVERS, (860, 560)), ("all", "tests/web/ui", ALL, (800, 600)), ("sizes", "tests/web/sizes", SIZES, (800, 600))]:
                if not args.only or args.only == name:
                    url, server = compare(chrome, name, os.path.join(ROOT, folder), steps, size, args, tmp)
                    if name == "all":
                        alone(chrome, url, tmp)
    finally:
        chrome.close()
    print("%d failed" % failed if failed else "all fine")
    sys.exit(bool(failed))


if __name__ == "__main__":
    main()
