#!/usr/bin/env python3
"""Random elements with random classes of Tailwind: a program of Saanru against a browser.

Both get the same CSS, which Tailwind wrote. Then every element has to be at the same place, and
to have the same colors, borders, corners, shadows, texts, filters and transitions, and its transforms have
to come to the same matrix, also those of its keyframes in the middle of an animation. Places are
compared without transforms. `font.py` has the font. In some trees
is a button that the pointer is on, that is pressed, that has the focus or that is disabled. In the
browser classes such as `is-hover` stand for these states, since a page cannot be given them.

With `--moves` it is random pairs of values of `transform`, and what is between them.

With `--page` it is the page in `page.py` instead, in windows of several sizes. There is no
random part in it, and nothing may differ.

usage: python3 tests/ui/class_compare.py [--page | --moves] [--runs N] [--seed S] [--css FILE] [--saanru FILE] [--browser FILE] [--show N]
"""

import argparse
import base64
import html
import json
import os
import random
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import zlib
from concurrent.futures import ThreadPoolExecutor

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from css_compare import ALIKE, BROWSERS, ROOT
from font import test_font

EACH = 60


def names(css):
    """The classes in a file as Tailwind writes it."""
    found = re.findall(r"^ {2,}\.((?:\\.|[\w-])+)", open(css, encoding="utf-8").read(), re.M)
    return sorted({re.sub(r"\\(.)", r"\1", re.sub(r"\\3(\d) ", r"\1", n)) for n in found})


BOX = r"(p|px|py|pt|pr|pb|pl|m|mx|my|mt|mr|mb|ml|gap|gap-x|gap-y)-|-m|(w|h|min-w|min-h|max-w|max-h|size)-|(grow|shrink)|flex-(1|auto|none|wrap|nowrap|row|col)|(items|self|justify|content|place)-|(grid|col|row|auto-rows|auto-cols)-?|(flex|hidden|absolute)$|(top|left|right|bottom|inset)-|overflow-"
INHERITED = r"text-|leading-|tracking-|font-|italic|not-italic"
DRAWN = r"\[clip-path|bg-|mix-blend-|isolat|border|rounded|shadow|ring|opacity-|outline|inset-shadow|from-|to-|via-"
MOVED = r"-?(translate|rotate|scale|skew|origin|perspective|backface|transform|hue-rotate|backdrop)-?|(blur|brightness|contrast|drop-shadow|grayscale|invert|saturate|sepia|filter)(-|$)"
TIMED = r"(transition|duration|delay|ease|animate|will-change|pointer-events|select)(-|$)"
TEXT = r"underline|overline|line-through|no-underline|truncate|line-clamp-|whitespace-"
# What `std/ui/layout.snru` does in its own way (docs/UI_DESIGN.md), and gradients, which are not compared.
NOT = r"baseline|aspect-|(^|:)block$|bg-\[url\(dots\.png\),linear|w-screen|max-w-\[80vw\]|basis-|m[xytrbl]?-auto|grid-rows|auto-|row-|bg-(linear|radial|conic|none|\[(repeating|conic|linear))|from-|to-|via-|content-stretch|place-self|h-(1|3)/|h-full|min-h-(1|3)/|max-h-(1|3)/|max-h-full|min-h-full"


def pick(r, all, pattern, most):
    fitting = [c for c in all if re.match(pattern, c.split(":")[-1].lstrip("!"))]
    return [r.choice(fitting) for _ in range(r.randrange(most + 1))] if fitting else []


def few(classes):
    """Those of `classes` that ask for no more than ten states and widths together: an element may have 1,024 combinations of them."""
    asked, out = set(), []
    for c in classes:
        more = asked | set(re.findall(r"((?:[^:\[\]]|\[[^\]]*\])+):", c))
        # There can also be no container, and `not-hover` also asks whether there is a mouse.
        if sum(2 if s.startswith("@") or s == "not-hover" else 1 for s in more) <= 10:
            asked = more
            out.append(c)
    return out


class Node:
    state = None

    def __init__(self, kind, classes, children, text=""):
        self.kind, self.classes, self.children, self.text = kind, few(classes), children, text

    def html(self):
        inside = html.escape(self.text) if self.kind == "text" else "".join(c.html() for c in self.children)
        if self.kind == "button":
            inside = "<div>%s</div>" % html.escape(self.text)
        return '<div class="k-%s %s">%s</div>' % (self.kind, html.escape(" ".join(self.classes + self.now())), inside)

    def now(self):
        """Classes for the states of this one: the pointer is on all that is around the button too."""
        states = {n.state for n in self.all() if n.state}
        out = ["is-" + s for s in ("hover", "active") if s in states]
        if "focus" in states:
            out.append("is-focus-within")
        if self.kind == "button":
            out += {"focus": ["is-focus", "is-focus-visible"], "disabled": ["is-disabled"]}.get(self.state, [])
            if self.state != "disabled":
                out.append("is-enabled")
        return out

    def saanru(self, depth):
        pad = "    " * depth
        classes = json.dumps(" ".join(self.classes))
        if self.kind == "button":
            return "%sbutton(label = \"it\", class = %s, disabled = %s) { text(%s) }\n" % (pad, classes, "true" if self.state == "disabled" else "false", json.dumps(self.text))
        if self.kind == "text":
            return "%stext(%s, class = %s)\n" % (pad, json.dumps(self.text), classes)
        return "%s%s(class = %s) {\n%s%s}\n" % (pad, self.kind, classes, "".join(c.saanru(depth + 1) for c in self.children), pad)

    def all(self):
        yield self
        for c in self.children:
            yield from c.all()


def with_button(r, classes, t):
    """One of the boxes in the tree gets a button, in some state."""
    b = Node("button", pick(r, classes, BOX, 3) + pick(r, classes, INHERITED, 2) + pick(r, classes, DRAWN, 5) + pick(r, classes, MOVED, 3) + pick(r, classes, TIMED, 3), [], "push it")
    b.classes = [c for c in b.classes if not re.search(r"(^|:)!?(hidden|absolute|grid.*|flex.*)$", c)] + ["relative"]
    b.state = r.choice(["hover", "active", "focus", "disabled", "none"])
    boxes = [n for n in t.all() if n.kind != "text"]
    around = r.choice(boxes)
    around.children.insert(r.randrange(len(around.children) + 1), b)
    # A test can only point at what is there.
    for n in t.all():
        n.classes = [c for c in n.classes if not c.endswith("hidden") or c.endswith("overflow-hidden")]
    return t


def make(r, classes, depth, is_top=False):
    if depth == 0 or not is_top and r.random() < 0.4:
        words = " ".join("".join(r.choice("abc") for _ in range(r.choice([1, 3, 5, 9]))) for _ in range(r.randrange(1, 6)))
        return Node("text", pick(r, classes, INHERITED, 3) + pick(r, classes, TEXT, 1) + pick(r, classes, DRAWN, 2) + pick(r, classes, MOVED, 2) + [c for c in pick(r, classes, BOX, 2) if not re.search(r"(^|:)!?(flex|grid)$", c)], [], words)
    own = pick(r, classes, BOX, 5) + pick(r, classes, INHERITED, 2) + pick(r, classes, DRAWN, 4) + pick(r, classes, MOVED, 4) + pick(r, classes, TIMED, 3)
    if is_top:
        own = [c for c in own if not re.search(r"(^|:)!?(hidden|absolute|m\w?-.*|-m.*|(w|h|min-w|min-h|max-w|max-h|size)-.*)$", c)]
    if r.random() < 0.3:
        own.append(r.choice(["@container", "@container", "@container/main", "@container-normal"]))
    children = [make(r, classes, depth - 1) for _ in range(r.randrange(1, 4))]
    # In a column that wraps a browser gives a container the height that it has with the looks for its smallest width (docs/UI_DESIGN.md).
    if any(c in ("@container", "@container/main") for k in children for c in k.classes):
        own = [c for c in own if not c.endswith("flex-wrap")]
    # Here `absolute` is always about the box around it.
    if any("absolute" in c.split(":")[-1] for k in children for c in k.classes) and not any("absolute" in c for c in own):
        own.append("relative")
    return Node(r.choice(["row", "column"]), own, children)


def program(trees):
    out = ["mod std;\nuse std::ui::Ui;\nuse std::vec::Vec;\n"]
    for i, t in enumerate(trees):
        out.append("fn t%d() -> Ui<i64> {\n    ui {\n%s    }\n}\n" % (i, t.saanru(2)))
    arms = "\n".join("        %d => t%d()," % (i, i) for i in range(len(trees)))
    out.append("fn view(m: &i64) -> Ui<i64> {\n    match m {\n%s\n        _ => ui {},\n    }\n}\n" % arms)
    out.append("""fn update(m: &mut i64, n: i64) { m = n; }

fn numbers(m: &[f64; 16]) -> String {
    let mut out: Vec<String> = Vec::new();
    for i in 0..16 { out.push(float_to_str(m[i], 9)); }
    out.join(" ")
}

/// For each element its matrix, that of its perspective, and what its animation makes of `transform` and
/// `opacity` after 0.3 of its time.
fn moves(f: &std::ui::Frame<i64>, level: Vec<i64>) {
    for n in level {
        if !f.is_shown(n) { continue; }
        let e = f.edges(n);
        let l = f.looks[f.look_of[n]].clone();
        print(numbers(&std::ui::matrix::of(&l, e[2] - e[0], e[3] - e[1])), numbers(&std::ui::matrix::depth_of(&l, e[2] - e[0], e[3] - e[1])));
        if l.animations.len() > 0 {
            let a = l.animations[0].clone();
            let (is_on, t) = std::ui::motion::phase(&a, a.delay + a.time * 3 / 10);
            let color = f.fonts[f.font_of[n]].color;
            let (now, c) = std::ui::motion::at_frame(&l, color, &f.table, &a, t, &f.room());
            let mut only = now.clone();
            for i in 0..3 { only.set_moves(i, &Vec::new()); }
            only.origin = [std::ui::layout::length(0), std::ui::layout::length(0)];
            only.origin_depth = 0;
            if is_on { print("", numbers(&std::ui::matrix::of(&only, e[2] - e[0], e[3] - e[1])), now.opacity); }
        }
        println("");
        moves(f, f.inside(n));
    }
}

fn states() -> [i64; %d] { [%s] }

fn main() {
    let mut w = std::ui::test::open(0, update, view);
    w.set_system(arg(2) == "dark", false);
    w.resize(str_parse_int(arg(3)), str_parse_int(arg(4)));
    for i in 0..%d {
        w.model = i;
        w.refresh();
        match states()[i] {
            1 => w.hover("it"),
            2 => w.hold("it"),
            3 => w.focus("it"),
            _ => {}
        }
        print(w.places());
        println("--");
        print(w.looks());
        println("--");
        moves(&w.frame, w.frame.roots());
        println("==");
    }
}
""" % (len(trees), ", ".join(str({"hover": 1, "active": 2, "focus": 3}.get(next((n.state for n in t.all() if n.state), None), 0)) for t in trees), len(trees)))
    return "\n".join(out)


PAGE = """<!doctype html><meta charset=utf-8><body><script>
const css=%s, trees=%s, dark=%s
const f=document.createElement("iframe"); f.style="width:%dpx;height:%dpx;border:0"; document.body.append(f)
const d=f.contentDocument; d.open(); d.write("<!doctype html><style>@layer saanru{.k-column{display:flex;flex-direction:column}.k-row{display:flex;flex-direction:row}.k-button{display:flex;flex-direction:column;align-items:center;justify-content:center}}</style><style>"+css+"</style><style>@font-face{font-family:T;src:url(data:font/ttf;base64,%s)} *{font-family:T !important;overflow-wrap:break-word;scrollbar-width:none} body{color:%s} section{position:absolute;left:0;top:0;width:100%%;height:100%%;display:flex;flex-direction:column}</style><body></body>"); d.close()
const canvas=document.createElement("canvas").getContext("2d",{willReadFrequently:true})
const known={}
function rgba(c){ if(!(c in known)){ const p=/\\/ ([\\d.]+)\\)|rgba\\(.*, ([\\d.]+)\\)/.exec(c); const a=c=="transparent"?0:p?+(p[1]??p[2]):1; canvas.clearRect(0,0,1,1); canvas.fillStyle=c.replace(/ \\/ [\\d.]+\\)/,")").replace(/rgba\\((.*), [\\d.]+\\)/,"rgb($1)"); canvas.fillRect(0,0,1,1); known[c]=[...canvas.getImageData(0,0,1,1).data].slice(0,3).concat(Math.round(a*255)) } return known[c] }
const px=v=>v.endsWith("%%")?v:parseFloat(v)
function shadows(v){ if(v=="none")return []; const out=[];let depth=0,one="";for(const ch of v+","){ if(ch=="(")depth++; if(ch==")")depth--; if(ch==","&&!depth){out.push(one.trim());one=""}else one+=ch }
 return out.map(s=>{const inset=/ inset$/.test(s); s=s.replace(/ inset$/,""); const m=/^(.*?) (-?[\\d.e-]+)px (-?[\\d.e-]+)px (-?[\\d.e-]+)px (-?[\\d.e-]+)px$/.exec(s); return [inset,+m[2],+m[3],+m[4],+m[5],rgba(m[1])]}).filter(s=>s[5][3]) }
const rows=m=>[m.m11,m.m21,m.m31,m.m41,m.m12,m.m22,m.m32,m.m42,m.m13,m.m23,m.m33,m.m43,m.m14,m.m24,m.m34,m.m44]
function pieces(v){ const out=[];let depth=0,one="";for(const ch of v+" "){ if(ch=="(")depth++; if(ch==")")depth--; if(ch==" "&&!depth){out.push(one);one=""}else one+=ch } return out }
function filters(v){ return v=="none"?[]:pieces(v).map(p=>{ const m=/^([a-z-]+)\\((.*)\\)$/.exec(p); if(m[1]!="drop-shadow")return [m[1],parseFloat(m[2])]; const w=pieces(m[2]); return [m[1],...w.slice(1).map(parseFloat),rgba(w[0])] }) }
const around=(m,o)=>{ const [x,y,z=0]=o.split(" ").map(parseFloat); return new DOMMatrix().translate(x,y,z).multiply(m).translate(-x,-y,-z) }
// `translate`, `rotate` and `scale` as functions, so that the browser says what they come to together.
function single(c){ let out=""
 if(c.translate!="none"){ const w=pieces(c.translate); out+="translate3d("+w[0]+","+(w[1]??"0px")+","+(w[2]??"0px")+") " }
 if(c.rotate!="none"){ const w=pieces(c.rotate); out+=w.length==1?"rotate("+w[0]+") ":w.length==2?"rotate"+w[0].toUpperCase()+"("+w[1]+") ":"rotate3d("+w.join(",")+") " }
 if(c.scale!="none"){ const w=pieces(c.scale); out+="scale3d("+w[0]+","+(w[1]??w[0])+","+(w[2]??1)+") " }
 return out+(c.transform=="none"?"":c.transform) }
function important(e,all){ for(const k in all)e.style.setProperty(k,all[k],"important") }
d.fonts.load("16px T").then(()=>{
 d.body.innerHTML=trees.map(t=>"<section>"+t+"</section>").join("")
 const every=[...d.querySelectorAll("section div")], timed=new Map(), moved=new Map()
 for(const e of every){ const c=f.contentWindow.getComputedStyle(e); if(!e.checkVisibility())continue
  const t={transition:[c.transitionProperty,c.transitionDuration,c.transitionTimingFunction,c.transitionDelay],animation:[c.animationName,c.animationDuration,c.animationTimingFunction,c.animationDelay,c.animationIterationCount,c.animationDirection,c.animationFillMode,c.animationPlayState]}
  const a=e.getAnimations()[0]
  if(a){ const g=a.effect.getTiming(); a.pause(); a.currentTime=g.delay+g.duration*0.3; t.now=[...rows(new DOMMatrix(c.transform)),+c.opacity*1000] }
  timed.set(e,t) }
 every.forEach(e=>important(e,{transition:"none",animation:"none"}))
 for(const e of every){ const c=f.contentWindow.getComputedStyle(e); if(!e.checkVisibility())continue
  const m={filter:filters(c.filter),"backdrop-filter":filters(c.backdropFilter),"transform-style":c.transformStyle,"backface-visibility":c.backfaceVisibility,"pointer-events":c.pointerEvents,"mix-blend-mode":c.mixBlendMode,isolation:c.isolation,"background-blend-mode":c.backgroundBlendMode,"background-image":c.backgroundImage,"clip-path":c.clipPath,"background-size":c.backgroundSize,"background-position":c.backgroundPosition,"background-repeat":c.backgroundRepeat,"user-select":c.userSelect}
  m.depth=rows(c.perspective=="none"?new DOMMatrix():around(new DOMMatrix("perspective("+c.perspective+")"),c.perspectiveOrigin))
  important(e,{transform:single(c)||"none",translate:"none",rotate:"none",scale:"none"})
  m.matrix=rows(around(new DOMMatrix(c.transform),c.transformOrigin)); moved.set(e,m) }
 every.forEach(e=>important(e,{transform:"none"}))
 const all=[...d.querySelectorAll("section")].map(s=>[...s.querySelectorAll("div")].map(e=>{
  const r=e.getBoundingClientRect(), o=s.getBoundingClientRect(), c=f.contentWindow.getComputedStyle(e)
  const there=e.checkVisibility()
  const w=["Top","Right","Bottom","Left"].map(x=>parseFloat(c["border"+x+"Width"]))
  return {...timed.get(e),...moved.get(e),there,place:[r.x-o.x,r.y-o.y,r.width,r.height],"background-color":rgba(c.backgroundColor),color:rgba(c.color),"font-size":px(c.fontSize),"line-height":px(c.lineHeight),"letter-spacing":c.letterSpacing=="normal"?0:px(c.letterSpacing),
   "font-weight":+c.fontWeight,"font-style":c.fontStyle,"text-align":c.textAlign,opacity:+c.opacity,"border-color":["Top","Right","Bottom","Left"].map(x=>rgba(c["border"+x+"Color"])),
   "border-radius":[c.borderTopLeftRadius,c.borderTopRightRadius,c.borderBottomRightRadius,c.borderBottomLeftRadius].map(x=>px(x.split(" ")[0])),shadows:shadows(c.boxShadow),outline:c.outlineStyle=="none"?0:px(c.outlineWidth),"outline-color":rgba(c.outlineColor),"outline-offset":px(c.outlineOffset),ellipsis:c.textOverflow=="ellipsis"}}))
 document.body.textContent="PLACES"+JSON.stringify(all)+"END"})
</script>"""


def write_page(trees, css, size, dark, page):
    """Writes the page that finds out how these look. It has the answer as its text, between `PLACES` and `END`."""
    css = re.sub(r"(?<!\\):(hover|active|focus-visible|focus-within|focus|disabled|enabled)\b(?=[^;{}]*\{)", r".is-\1", css)
    # The browser would go by the system it runs on.
    css = css.replace("prefers-color-scheme: dark", "min-width: %dpx" % (0 if dark else 1000000))
    with open(page, "w", encoding="utf-8") as f:
        script = lambda x: json.dumps(x).replace("</", "<\\/")
        f.write(PAGE % (script(css), script([t.html() for t in trees]), "true" if dark else "false", size[0], size[1], base64.b64encode(test_font()).decode(), "#e2e8f0" if dark else "#0f172a"))


def in_browser(trees, css, size, dark, args, tmp, number):
    page = os.path.join(tmp, "c%d.html" % number)
    write_page(trees, css, size, dark, page)
    cmd = [args.browser, "--headless", *ALIKE, "--disable-gpu", "--no-sandbox", "--hide-scrollbars", "--user-data-dir=" + os.path.join(tmp, "v%d" % number), "--virtual-time-budget=100000", "--dump-dom", "file://" + page]
    for _ in range(5):
        out = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, timeout=300).stdout.decode()
        found = re.search(r"PLACES(\[.*?)END", out, re.S)
        if found:
            return json.loads(html.unescape(found.group(1)))
    sys.exit("the browser gave no places: " + out[-500:])


def color(t):
    t = t.lstrip("#")
    return [int(t[i:i + 2], 16) for i in range(0, len(t), 2)] + ([255] if len(t) == 6 else [])


def length(t):
    return t if t.endswith("%") else float(t[:-2])


def looks(line):
    out = {"shadows": [], "filter": [], "backdrop-filter": [], "transition": []}
    for part in filter(None, line.split("; ")):
        k, v = part.split(": ", 1)
        if k == "box-shadow":
            inset = v.startswith("inset ")
            w = v.replace("inset ", "").split(" ")
            out["shadows"].append([inset] + [length(x) for x in w[:4]] + [color(w[4])])
        elif k in ("background-color", "color"):
            out[k] = color(v)
        elif k == "border-color":
            all = [color(c) for c in v.split(" ")]
            out[k] = all * 4 if len(all) == 1 else all
        elif k == "border-radius":
            all = [length(c) for c in v.split(" ")]
            out[k] = all * 4 if len(all) == 1 else all
        elif k == "outline":
            out["outline"], out["outline-color"] = length(v.split(" ")[0]), color(v.split(" ")[1])
        elif k in ("font-size", "line-height", "letter-spacing", "outline-offset"):
            out[k] = length(v)
        elif k in ("font-weight", "opacity"):
            out[k] = float(v)
        elif k in ("filter", "backdrop-filter"):
            for name, inside in re.findall(r"([a-z-]+)\(([^()]*)\)", v):
                w = inside.split(" ")
                out[k].append([name] + [length(x) for x in w[:3]] + [color(w[3])] if name == "drop-shadow" else [name, float(re.sub("[a-z]+$", "", inside))])
        elif k == "transition":
            for one in re.split(r", (?![^()]*\))", v):
                m = re.match(r"(.*?) ([\d.e-]+)s (.*) ([\d.e-]+)s$", one)
                out[k] += [[name, float(m.group(2)), m.group(3), float(m.group(4))] for name in m.group(1).split(" ")]
        elif k == "animation":
            m = re.match(r"([\d.e-]+)s (.*\)) ([\d.e-]+)s (\S+) (\S+) (\S+) (\S+) @\d+$", v)
            out[k] = [float(m.group(1)), m.group(2), float(m.group(3)), m.group(4), m.group(5), m.group(6), m.group(7)]
        elif k == "background-image":
            out[k] = ", ".join(filter(None, [out.get(k), re.sub(r"file \d+, ", "", v)]))
        elif k == "text-overflow":
            out["ellipsis"] = True
        else:
            out[k] = v
    return out


# What the pictures of `tailwind_classes.py` are for Saanru: their numbers go by the order in which a program uses them.
PICTURES = {"dots.png": "16px 16px", "flag.png": "60px 40px"}


def write_pictures(folder):
    for name, size in PICTURES.items():
        w, h = (int(x[:-2]) for x in size.split())
        part = lambda kind, data: struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
        rows = b"".join(b"\0" + bytes([30, 64, 175] * w) for _ in range(h))
        with open(os.path.join(folder, name), "wb") as f:
            f.write(b"\x89PNG\r\n\x1a\n" + part(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + part(b"IDAT", zlib.compress(rows)) + part(b"IEND", b""))


def in_saanru(trees, css, size, dark, args, tmp, number):
    folder = os.path.join(tmp, "k%d" % number)
    os.makedirs(folder)
    write_pictures(folder)
    with open(os.path.join(folder, "app.css"), "w", encoding="utf-8") as f:
        f.write(css)
    with open(os.path.join(folder, "saanru.toml"), "w") as f:
        f.write('[package]\nname = "x"\n\n[ui]\nstyles = ["app.css"]\n')
    path = os.path.join(folder, "main.snru")
    with open(path, "w", encoding="utf-8") as f:
        f.write(program(trees))
    exe = os.path.join(folder, "main")
    if args.std:
        os.symlink(args.std, os.path.join(folder, "std"))
    built = subprocess.run([args.saanru, "build", "main.snru", "-o", exe], cwd=folder, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    if built.returncode:
        sys.exit(built.stdout.decode()[:4000])
    # `arg` counts from the program, as in `saanru run f.snru -- a b`.
    ran = subprocess.run([exe, "-", "dark" if dark else "light", str(size[0]), str(size[1])], stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    if ran.returncode:
        sys.exit("%s\n%s" % (path, ran.stderr.decode()[:4000]))
    out = []
    for part in ran.stdout.decode().split("==\n")[:-1]:
        places, look, moves = part.split("--\n")
        rows = []
        for a, b, c in zip(places.splitlines(), look.splitlines(), moves.splitlines()):
            numbers = [float(x) for x in a.rsplit(" ", 4)[1:]]
            kind = re.match(r'\s*\w+(?: "(?:\\.|[^"\\])*")? ?(.*)$', b)
            m = [float(x) for x in c.split()]
            rows.append((numbers, {**looks(kind.group(1)), "matrix": m[:16], "depth": m[16:32], "now": m[32:]}))
        out.append(rows)
    return out


def layers(text, one):
    return [one(re.findall(r"calc\([^()]*\)|[^ ]+", x)) for x in re.split(r", (?![^()]*\))", text)]


def sizes(text):
    """`auto` for the height may be left out."""
    return layers(text, lambda w: w + ["auto"] if len(w) == 1 and w[0] not in ("cover", "contain") else w)


def repeats(text):
    return layers(text, lambda w: {"repeat-x": ["repeat", "no-repeat"], "repeat-y": ["no-repeat", "repeat"]}.get(w[0], w * 2 if len(w) == 1 else w))


def places(text):
    """How far from the left or upper edge: percent and pixels."""
    def number(t):
        return [sum(float(sign.replace(" ", "") + x) for sign, x, unit in re.findall(r"([-+] ?|)([\d.]+)(%|px)", t) if unit == u) for u in ("%", "px")]

    def one(w):
        out = [[50.0, 0.0], [50.0, 0.0]] if len(w) > 2 else []
        for i, t in enumerate(w):
            if t in ("left", "top", "right", "bottom"):
                x = number(w[i + 1])
                out[t in ("top", "bottom")] = [100 - x[0], 0 - x[1]] if t in ("right", "bottom") else x
            elif len(w) <= 2:
                out.append(number(t))
        return out
    return layers(text, one)


def shape(text):
    """The function of a `clip-path` and its lengths, each in percent and pixels, with what may be left out."""
    m = re.match(r"(\w+)\((.*)\)$", text)
    if not m:
        return [text]
    name, inside = m.groups()
    parts = lambda t: re.findall(r"calc\([^()]*\)|[^ ,/]+", t)
    four = lambda w: w[:1] * 4 if len(w) == 1 else w * 2 if len(w) == 2 else w + w[1:2] if len(w) == 3 else w
    if name == "inset":
        sides, _, corners = inside.partition(" round ")
        across, _, down = corners.partition("/")
        return [name] + places(", ".join("0px " + x for x in four(parts(sides)) + four(parts(across or "0px")) + four(parts(down or across or "0px"))))
    if name == "polygon":
        return [name, "evenodd" in inside] + places(re.sub(r"^(evenodd|nonzero), *", "", inside))
    radii, _, at = inside.partition("at ")
    words = parts(radii) or ["closest-side"] * (1 if name == "circle" else 2)
    return [name] + [w if w.endswith("side") else places("0px " + w) for w in words] + places(at or "50% 50%")


def same_shape(a, b):
    def flat(x):
        return [z for y in x for z in flat(y)] if isinstance(x, list) else [x]
    x, y = flat(shape(a)), flat(shape(b))
    return len(x) == len(y) and all(near(p, q, 0.02) for p, q in zip(x, y))


def near(a, b, most):
    return a == b or isinstance(a, (int, float)) and isinstance(b, (int, float)) and abs(a - b) <= most


def same_color(a, b):
    return a[3] == b[3] == 0 or abs(a[3] - b[3]) <= 1 and all(abs(x - y) <= 1 for x, y in zip(a[:3], b[:3]))


EASES = {"linear": "cubic-bezier(0, 0, 1, 1)", "ease": "cubic-bezier(0.25, 0.1, 0.25, 1)", "ease-in": "cubic-bezier(0.42, 0, 1, 1)", "ease-out": "cubic-bezier(0, 0, 0.58, 1)", "ease-in-out": "cubic-bezier(0.42, 0, 0.58, 1)"}
SIDES = ["border-%s-color" % side for side in ("left", "top", "right", "bottom")]
# What `transition` of Tailwind names, and a transition here can change.
CHANGES = "all color background-color outline-color opacity box-shadow transform translate scale rotate filter backdrop-filter width height left".split()


def parts(text):
    return re.split(r", (?![^()]*\))", text)


def ease(text):
    text = EASES.get(text, text)
    m = re.match(r"steps\((\d+)(?:, (?:jump-)?(\w+))?\)$", text)
    return "steps(%s, jump-%s)" % (m.group(1), m.group(2) or "end") if m else text


def transitions(theirs):
    """What a browser says about them, as `std/ui/style.snru` has it."""
    names, times, eases, delays = map(parts, theirs)
    out = {}
    for i, name in enumerate(names):
        name = name.replace("-webkit-backdrop", "backdrop")
        for one in SIDES if name == "border-color" else [name] if name in CHANGES else []:
            out.pop(one, None)
            out[one] = [one, float(times[i % len(times)][:-1]), ease(eases[i % len(eases)]), float(delays[i % len(delays)][:-1])]
    return list(out.values()) if any(t[1] + t[3] > 0 for t in out.values()) else []


def animation(theirs):
    name, time, easing, delay, count, way, fill, state = theirs
    return None if name == "none" else [float(time[:-1]), ease(easing), float(delay[:-1]), count, way, fill, state]


def same_filters(a, b):
    return len(a) == len(b) and all(x[0] == y[0] and all(same_color(p, q) if isinstance(p, list) else near(p, q, 0.02) for p, q in zip(x[1:], y[1:])) for x, y in zip(a, b))


def same_numbers(a, b):
    return len(a) == len(b) and all(abs(x - y) <= 0.02 + abs(y) * 1e-4 for x, y in zip(a, b))


def same_matrix(a, b):
    """How far it moves something comes from how large that is, which may be as far off as its place."""
    return len(a) == len(b) and all(abs(x - y) <= (0.15 if i in (3, 7, 11) else 0.02) + abs(y) * 1e-4 for i, (x, y) in enumerate(zip(a, b)))


def same_now(ours, want):
    theirs = want.get("now", [])
    return len(ours) == len(theirs) and (not ours or near(ours[-1], theirs[-1], 0.6) and same_numbers(ours[:-1], theirs[:-1]))


def differs(ours, theirs):
    """What is wrong with the first element that is not as in the browser."""
    there = [t for t in theirs if t["there"]]
    if len(there) != len(ours):
        return "%d elements are there, and %d should be" % (len(ours), len(there))
    for i, ((place, look), want) in enumerate(zip(ours, there)):
        at = lambda k, usual: look.get(k, usual)
        if not all(near(a, b, 0.15) for a, b in zip([place[0], place[1], place[0] + place[2], place[1] + place[3]], [want["place"][0], want["place"][1], want["place"][0] + want["place"][2], want["place"][1] + want["place"][3]])):
            return "element %d is at %s, and should be at %s" % (i, place, want["place"])
        text = at("color", [15, 23, 42, 255])
        size = at("font-size", 16)
        checks = [
            ("color", same_color(text, want["color"])), ("background-color", same_color(at("background-color", [0, 0, 0, 0]), want["background-color"])),
            ("font-size", near(size, want["font-size"], 0.02)), ("line-height", near(at("line-height", size * 1.5), want["line-height"], 0.05)),
            ("letter-spacing", near(at("letter-spacing", 0), want["letter-spacing"], 0.02)), ("font-weight", at("font-weight", 400) == want["font-weight"]),
            ("font-style", at("font-style", "normal") == want["font-style"]),
            ("text-align", {"left": "start", "right": "end"}.get(at("text-align", "start"), at("text-align", "start")) == {"left": "start", "right": "end"}.get(want["text-align"], want["text-align"])),
            ("opacity", near(at("opacity", 1), want["opacity"], 0.001)), ("border-color", all(same_color(a, b) for a, b in zip(at("border-color", [text] * 4), want["border-color"]))),
            ("border-radius", all(near(a, b, 0.02) or isinstance(b, float) and b > 1e6 and a > 1e6 or isinstance(b, int) and b > 1e6 and a > 1e6 for a, b in zip(at("border-radius", [0] * 4), want["border-radius"]))),
            ("box-shadow", len(look["shadows"]) == len(want["shadows"]) and all(a[0] == b[0] and all(near(x, y, 0.02) for x, y in zip(a[1:5], b[1:5])) and same_color(a[5], b[5]) for a, b in zip(look["shadows"], want["shadows"]))),
            ("outline", near(at("outline", 0), want["outline"], 0.02) and (not at("outline", 0) or same_color(at("outline-color", text), want["outline-color"]))),
            ("matrix", same_matrix(look["matrix"], want["matrix"])), ("depth", same_matrix(look["depth"], want["depth"])),
            ("filter", same_filters(look["filter"], want["filter"])), ("backdrop-filter", same_filters(look["backdrop-filter"], want["backdrop-filter"])),
            ("transform-style", at("transform-style", "flat") == want["transform-style"]), ("backface-visibility", at("backface-visibility", "visible") == want["backface-visibility"]),
            ("pointer-events", at("pointer-events", "auto") == want["pointer-events"]), ("mix-blend-mode", at("mix-blend-mode", "normal") == want["mix-blend-mode"]),
            ("clip-path", same_shape(at("clip-path", "none"), want["clip-path"])),
            ("background-image", at("background-image", "none") == re.sub(r"url\((.*?)\)", lambda m: PICTURES[m.group(1).strip('"').split("/")[-1]], want["background-image"])),
            ("background-size", sizes(at("background-size", "auto")) == sizes(want["background-size"])), ("background-position", places(at("background-position", "0% 0%")) == places(want["background-position"])),
            ("background-repeat", repeats(at("background-repeat", "repeat")) == repeats(want["background-repeat"])),
            ("isolation", at("isolation", "auto") == want["isolation"]), ("background-blend-mode", at("background-blend-mode", "normal") == want["background-blend-mode"]), ("user-select", at("user-select", "auto") == want["user-select"]), ("transition", look["transition"] == transitions(want["transition"])),
            ("animation", at("animation", None) == animation(want["animation"])), ("now", same_now(look["now"], want)),
            ("text-overflow", at("ellipsis", False) == want["ellipsis"]),
        ]
        for name, ok in checks:
            if not ok:
                return "`%s` of element %d is %s, and should be %s" % (name, i, look.get(name, look.get("shadows") if name == "box-shadow" else None), want.get(name, want["shadows"] if name == "box-shadow" else None))
    return None


def move(r):
    """One function of `transform`, now and then one that moves nothing or makes everything flat."""
    n = lambda most: r.choice([0, 0, 1, -1]) if r.random() < 0.2 else round(r.uniform(-most, most), 3)
    angle = lambda: "%sdeg" % (r.choice([0, 90, 180, -90, 270, 360, 45]) if r.random() < 0.4 else round(r.uniform(-400, 400), 2))
    axis = lambda: ", ".join(str(r.choice([0, 0, 1, -1, 0.5, 2])) for _ in range(3))
    # Saanru has lengths in 1/64 of a pixel.
    px = lambda most: round(n(most) * 64) / 64
    length = lambda: r.choice(["%spx" % px(80), "%s%%" % n(90)])
    flat = lambda: "matrix(%s)" % ", ".join(str(n(2)) for _ in range(6))
    def deep():
        v = [n(2) for _ in range(16)]
        kind = r.randrange(3)
        for i in (3, 7, 11):
            v[i] = 0 if kind == 0 else round(v[i] / 300, 6)
        v[15] = 1 if kind < 2 else round(r.uniform(0.3, 2), 3)
        return "matrix3d(%s)" % ", ".join(map(str, v))
    return r.choice([
        lambda: "translate(%s, %s)" % (length(), length()), lambda: "translateX(%s)" % length(), lambda: "translate3d(%s, %s, %spx)" % (length(), length(), px(50)), lambda: "translateZ(%spx)" % px(40),
        lambda: "scale(%s)" % n(3), lambda: "scale(%s, %s)" % (n(3), n(3)), lambda: "scaleY(%s)" % n(2), lambda: "scaleZ(%s)" % n(2), lambda: "scale3d(%s, %s, %s)" % (n(2), n(2), n(2)),
        lambda: "rotate(%s)" % angle(), lambda: "rotate(%s)" % angle(), lambda: "rotateX(%s)" % angle(), lambda: "rotateY(%s)" % angle(), lambda: "rotate3d(%s, %s)" % (axis(), angle()),
        lambda: "skew(%sdeg, %sdeg)" % (n(60), n(60)), lambda: "skewX(%sdeg)" % n(60), lambda: "skewY(%sdeg)" % n(60), lambda: "perspective(%dpx)" % r.randrange(100, 900), flat, flat, deep, deep])()


BETWEEN = """<!doctype html><body><div id=e style="width:200px;height:100px"></div><script>
const all=%s, e=document.getElementById("e"), out=[]
for(const [a,b,t] of all){ const x=e.animate([{transform:a},{transform:b}],{duration:1000,fill:"both"}); x.pause(); x.currentTime=t*1000; out.push(getComputedStyle(e).transform); x.cancel() }
document.body.textContent="PLACES"+JSON.stringify(out)+"END"
</script>"""


def compare_moves(args):
    r = random.Random(args.seed)
    def pair():
        a = [move(r) for _ in range(r.choice([0, 1, 1, 2, 2, 3]))]
        # Often the same functions, or those of the other list with one more in between.
        b = [move(r) for _ in range(r.choice([0, 1, 1, 2, 2, 3]))]
        if a and r.random() < 0.4:
            names = [x.split("(")[0] for x in a]
            b = []
            for name in names:
                x = move(r)
                for _ in range(200):
                    if x.split("(")[0] == name:
                        break
                    x = move(r)
                b.append(x)
            if r.random() < 0.3:
                b.insert(r.randrange(len(b) + 1), move(r))
        return " ".join(a) or "none", " ".join(b) or "none", r.choice([0, 0.25, 0.5, 0.75, 1, round(r.random(), 3)])
    pairs = [pair() for _ in range(args.runs)]
    lines = "".join("        column(transform = %s, width = 200, height = 100) {}\n" % json.dumps(x) for a, b, _ in pairs for x in (a, b))
    source = """mod std;
use std::ui::Ui;
use std::vec::Vec;
fn view(m: &i64) -> Ui<i64> {
    ui {
%s    }
}
fn main() {
    let w = std::ui::test::open(0, |m: &mut i64, n: i64| {}, view);
    let mut times: Vec<f64> = Vec::new();
    for t in str_from(arg(2)).split(" ") { times.push(str_parse_float(t)); }
    for i in 0..times.len() {
        let a = w.frame.looks[w.frame.look_of[2 * i]].clone();
        let b = w.frame.looks[w.frame.look_of[2 * i + 1]].clone();
        let mut out = b.clone();
        std::ui::motion::put(&mut out, &a, &b, 113, times[i]);
        let mut only = out.clone();
        only.origin = [std::ui::layout::length(0), std::ui::layout::length(0)];
        let m = std::ui::matrix::of(&only, 200 * 64, 100 * 64);
        for k in 0..16 { print(float_to_str(m[k], 9), ""); }
        println("");
    }
}
""" % lines
    with tempfile.TemporaryDirectory() as tmp:
        with open(os.path.join(tmp, "main.snru"), "w") as f:
            f.write(source)
        if args.std:
            os.symlink(args.std, os.path.join(tmp, "std"))
        exe = os.path.join(tmp, "main")
        built = subprocess.run([args.saanru, "build", "main.snru", "-o", exe], cwd=tmp, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        if built.returncode:
            sys.exit(built.stdout.decode()[:4000])
        ours = [[float(x) for x in line.split()] for line in subprocess.run([exe, "-", " ".join(str(t) for _, _, t in pairs)], stdout=subprocess.PIPE, check=True).stdout.decode().splitlines()]
        page = os.path.join(tmp, "p.html")
        with open(page, "w") as f:
            f.write(BETWEEN % json.dumps(pairs))
        said = subprocess.run([args.browser, "--headless", "--disable-gpu", "--no-sandbox", "--user-data-dir=" + os.path.join(tmp, "v"), "--virtual-time-budget=100000", "--dump-dom", "file://" + page], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, timeout=300).stdout.decode()
        theirs = json.loads(html.unescape(re.search(r"PLACES(\[.*?)END", said, re.S).group(1)))
    bad = 0
    for (a, b, t), have, want in zip(pairs, ours, theirs):
        v = [float(x) for x in want[want.index("(") + 1:-1].split(",")] if want != "none" else [1, 0, 0, 1, 0, 0]
        want = [v[0], v[2], 0, v[4], v[1], v[3], 0, v[5], 0, 0, 1, 0, 0, 0, 0, 1] if len(v) == 6 else [v[c * 4 + r] for r in range(4) for c in range(4)]
        # A matrix can be any times as large, and a browser says six digits. On the way lengths are in 1/64 of a pixel here.
        have, want = ([x / v[15] if v[15] else x for x in v] for v in (have, want))
        most = max(1, max(map(abs, want)))
        if len(have) != 16 or any(abs(x - y) > (2e-4 if i % 4 < 3 else 0.02) * most for i, (x, y) in enumerate(zip(have, want))):
            bad += 1
            if bad <= args.show:
                print("FAIL %s\n  to %s at %s\n  is        %s\n  should be %s" % (a, b, t, [round(x, 4) for x in have], want))
    print("%d of %d moves are as in %s" % (len(pairs) - bad, len(pairs), os.path.basename(args.browser)))
    # From one turn to its opposite both ways are as long, and the last digit decides.
    return 1 if bad * 100 > len(pairs) else 0


def compare_page(args):
    from page import PAGE_CSS, page
    css, bad, sizes = open(PAGE_CSS, encoding="utf-8").read(), 0, [360, 500, 640, 767, 768, 1024, 1280, 1920]
    count = len(list(page(None).all()))
    trees = [page(state) for state in (None, "hover", "active", "focus", "disabled")]
    with tempfile.TemporaryDirectory() as tmp:
        for number, (width, dark) in enumerate((w, d) for w in sizes for d in (False, True)):
            size = (width, 800)
            ours, theirs = in_saanru(trees, css, size, dark, args, tmp, number), in_browser(trees, css, size, dark, args, tmp, number)
            for t, a, b in zip(trees, ours, theirs):
                msg = differs(a, b)
                if msg:
                    bad += 1
                    print("FAIL (window %d%s, %s) %s" % (width, ", dark" if dark else "", next((n.state for n in t.all() if n.state), "no state"), msg))
    print("%d of %d windows with %d elements look as in %s" % (len(sizes) * 2 * len(trees) - bad, len(sizes) * 2 * len(trees), count, os.path.basename(args.browser)))
    return 1 if bad else 0


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--page", action="store_true")
    p.add_argument("--moves", action="store_true")
    p.add_argument("--runs", type=int, default=600)
    p.add_argument("--seed", type=int, default=1)
    p.add_argument("--show", type=int, default=6)
    p.add_argument("--css", default=os.path.join(HERE, "tailwind.css"))
    p.add_argument("--std", help="a folder with another std")
    p.add_argument("--saanru", default=os.path.join(ROOT, "target", "release", "saanru"))
    p.add_argument("--browser", default=next((shutil.which(b) for b in BROWSERS if shutil.which(b)), None))
    args = p.parse_args()
    if not args.browser:
        sys.exit("no Chrome or Chromium; name one with --browser")
    if args.page:
        return compare_page(args)
    if args.moves:
        return compare_moves(args)
    classes = [c for c in names(args.css) if not re.search(NOT, c)]
    css = open(args.css, encoding="utf-8").read()

    def batch(number):
        r = random.Random(args.seed * 100000 + number)
        trees = [make(r, classes, r.choice([1, 2, 3]), True) for _ in range(min(EACH, args.runs - number * EACH))]
        trees = [with_button(r, classes, t) if r.random() < 0.6 else t for t in trees]
        size, dark = (r.choice([360, 700, 900, 1200]), 600), r.random() < 0.4
        ours, theirs = in_saanru(trees, css, size, dark, args, tmp, number), in_browser(trees, css, size, dark, args, tmp, number)
        return [(t, size, dark, differs(a, b)) for t, a, b in zip(trees, ours, theirs)]

    with tempfile.TemporaryDirectory() as tmp:
        with ThreadPoolExecutor(6) as pool:
            all = [x for part in pool.map(batch, range((args.runs + EACH - 1) // EACH)) for x in part]
    bad = [x for x in all if x[3]]
    for t, size, dark, msg in sorted(bad, key=lambda x: len(x[0].html()))[:args.show]:
        print("FAIL (window %d%s) %s\n%s" % (size[0], ", dark" if dark else "", msg, t.saanru(1)))
    print("%d of %d trees look as in %s" % (len(all) - len(bad), len(all), os.path.basename(args.browser)))
    return 1 if len(bad) * 200 > len(all) else 0


if __name__ == "__main__":
    sys.exit(main())
