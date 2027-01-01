// The elements of `ui { }` in a page. `std/ui/web.snru` is the other half: it says what is new, in numbers that `step`
// reads, and gets what the user does as events. Each node of the program is one element, which keeps its number.
// `tables` is what the compiler knows of the program: see `src/web.rs`.

// Kinds of nodes, as in `std/ui/mod.snru`.
const ROW = 3, TEXT = 4, BUTTON = 5, INPUT = 6, CHECKBOX = 7, GRID = 8, STACK = 9, SCROLL = 10, ROLL = 11, ICON = 12, IMAGE = 13, AREA = 14, SELECT = 15, MENU = 17, ITEM = 18, SEPARATOR = 19, DIALOG = 20, SLIDER = 24, TAB = 27, CANVAS = 30
const TAGS = { [TEXT]: "p", [BUTTON]: "button", [INPUT]: "input", [CHECKBOX]: "input", [IMAGE]: "img", [AREA]: "textarea", [SELECT]: "select", [MENU]: "optgroup", [ITEM]: "option", [SEPARATOR]: "hr", [DIALOG]: "dialog", [TAB]: "button" }
const BASES = { [ROW]: "r", [GRID]: "g", [STACK]: "k", [SCROLL]: "v", [ROLL]: "l", [CANVAS]: "w" }
// Those that `web_controls.js` knows.
const isControl = kind => kind >= SLIDER && kind <= TAB
// Events, as in `web.snru`.
const CLICK = 1, TYPED = 2, SUBMIT = 3, CHECK = 4, KEY = 5, CLOSE = 6, SIGHT = 7, SIZE = 8, OPEN_MENU = 9, ANSWER = 10, POINTER = 11, OVER = 12, FOCUS = 13, SCROLLED = 14, FRAME = 15, LOOK = 16, DROP = 17, ROOM = 30
const DOWN = 0, MOVE = 1, UP = 2, CANCEL = 3
// What an element hears of, as bits: the events of `mod.snru`.
const OF_POINTER = 8, OF_HOVER = 16, OF_FOCUS = 32, OF_SCROLL = 64, OF_FRAME = 128
const KEYS = { Enter: 1, Escape: 2, Tab: 3, Backspace: 4, Delete: 5, ArrowUp: 6, ArrowDown: 7, ArrowLeft: 8, ArrowRight: 9, Home: 10, End: 11, PageUp: 12, PageDown: 13 }
// Commands, and what can be new about a node, as in `web.snru` and `mod.snru`.
const NODE = 1, INSIDE = 2, ROWS = 3, DIALOGS = 4, SHOW = 6
const NEW_NODE = 1, NEW_TEXT = 2, NEW_LABEL = 4, NEW_HINT = 8, NEW_LOOK = 16, NEW_OWN = 32, NEW_ROOM = 64, NEW_STATE = 128, NEW_ICON = 256, NEW_ROWS = 512, NEW_RANGE = 4096, NEW_TIP = 8192
// Bits of a state.
const IS_CHECKED = 1, IS_DISABLED = 2, IS_HIDDEN = 4, TAKES_FILES = 8
// Browsers have a limit for how high something can be, from 17,000,000 pixels on.
const HIGHEST = 8e6
const ROWS_AT_ONCE = 8

// Computed properties by their numbers in `src/ui/style.rs`, and how their values are written.
const px = (kind, a, b) => kind == 5 ? b / 1e6 + "%" : a / 64 + "px"
// How large letters are and how high their lines: as `grown` in `std/ui/style.snru`.
const letter = (kind, a, b) => kind == 5 ? px(kind, a, b) : a <= 1024 ? a / 1024 + "rem" : `calc(${a / 64 - 16}px + 1rem)`
const color = (kind, a) => "#" + (a >>> 0).toString(16).padStart(8, "0")
const part = (kind, a) => a / 1000 + ""
const whole = (kind, a) => a + ""
const PROPERTIES = {
  6: ["flex-grow", part], 7: ["flex-shrink", part], 8: ["flex-basis", px], 9: ["order", whole], 10: ["width", px], 11: ["height", px], 12: ["min-width", px], 13: ["min-height", px], 14: ["max-width", px], 15: ["max-height", px],
  17: ["padding-left", px], 18: ["padding-top", px], 19: ["padding-right", px], 20: ["padding-bottom", px], 21: ["margin-left", px], 22: ["margin-top", px], 23: ["margin-right", px], 24: ["margin-bottom", px],
  25: ["border-left-width", px], 26: ["border-top-width", px], 27: ["border-right-width", px], 28: ["border-bottom-width", px], 29: ["left", px], 30: ["top", px], 31: ["right", px], 32: ["bottom", px], 33: ["column-gap", px], 34: ["row-gap", px],
  56: ["-webkit-line-clamp", whole], 60: ["font-size", letter], 61: ["line-height", letter], 62: ["letter-spacing", px], 64: ["color", color], 65: ["font-weight", whole], 80: ["background-color", color],
  81: ["border-left-color", color], 82: ["border-top-color", color], 83: ["border-right-color", color], 84: ["border-bottom-color", color], 85: ["border-top-left-radius", px], 86: ["border-top-right-radius", px], 87: ["border-bottom-right-radius", px], 88: ["border-bottom-left-radius", px],
  90: ["opacity", part], 93: ["outline-width", px], 94: ["outline-color", color], 109: ["z-index", whole], 111: ["rotate", (kind, a) => a / 1000 + "deg"], 112: ["scale", part], 119: ["perspective", px],
}

/** Gives the functions that a program with `ui { }` needs. `host` is what `start` in `web.js` has. */
export function page(tables) {
  return host => {
    const doc = document, root = doc.getElementById("app"), els = [], lists = new Set(), dirty = new Set(), queue = [], pictures = new Map(), saves = new Map()
    const absolute = new Set(tables.absolute), placed = new Set(tables.placed)
    const isMac = /Mac|iP(hone|ad|od)/.test(navigator.platform)
    let event = {}, touched = null, composing = null, isBusy = false, isOpen = false, isOver = false, dialogs = [], entries = null, pointer = [0, 0], looks = false
    // What all elements hear of together, the one that has the pointer with its button, and the last pointer that went down.
    let hears = 0, grabbed = null, last = null, swallows = false, overIs = [], focusIs = [], turns = false
    const shows = [], films = new Set()
    let words, bytes
    // `web_controls.js`, if the program has something that is in there.
    let more = null

    // What is in a `canvas` is in a file of its own, which only a page with one has.
    const drawings = tables.canvas && tables.canvas((el, size) => send(ROOM, el, size))

    // An error that ends the program, or keeps it from starting, stands over everything else.
    host.fail = message => {
      isOver = true
      const box = doc.createElement("pre")
      box.className = "e"
      box.setAttribute("role", "alert")
      box.textContent = message
      doc.body.append(box)
    }

    // ---- How large letters are, and what is left of the page.

    // `1rem` is what the user has set in the browser. On a phone of Apple that is in its settings, and only this font has it.
    const html = doc.documentElement, isPhone = CSS.supports("-webkit-touch-callout", "none") && CSS.supports("font", "-apple-system-body")
    const ruler = doc.createElement("i")
    ruler.style.cssText = "position:fixed;visibility:hidden;height:0;" + (isPhone ? "font:-apple-system-body;width:1em" : "width:1rem")
    // How large the program wants them, in percent of that, and how much larger than usual they are. The rows of a list go with that.
    let wish = 100, letters = 1
    function size_letters() {
      const wanted = isPhone ? ruler.getBoundingClientRect().width / 17 * wish : wish
      html.style.fontSize = wanted == 100 ? "" : wanted + "%"
      const now = parseFloat(getComputedStyle(html).fontSize) / 16
      if (now == letters) return
      letters = now
      for (const el of lists) if (el.$usual) { scale(el); size(el) }
      if (isOpen) { send(LOOK, looksOf(), [percent()]); measure() }
    }
    const percent = () => Math.round(letters * 100)
    new ResizeObserver(size_letters).observe(doc.body.appendChild(ruler))

    // A keyboard on a screen lies over the page. Chrome makes the page lower then, as the page asks for. Safari says it only here, and moves the page to show what is typed in, which is not
    // needed any more. A program whose CSS asks how high the keyboard is has all of the page.
    const view = window.visualViewport
    if (tables.keyboard && navigator.virtualKeyboard) navigator.virtualKeyboard.overlaysContent = true
    else if (view) view.addEventListener("resize", () => {
      const is = Math.abs(view.scale - 1) < 0.01 && innerHeight - view.height > 1
      root.style.height = is ? view.height + "px" : ""
      if (is) scrollTo(0, 0)
      measure()
    })

    // ---- What the user does.

    const wake = () => { host.exports.saanru_web_event(); host.ring() }
    function send(kind, el, more = [], text = "", source = null) {
      if (isOver) return
      queue.push({ kind, numbers: typeof el == "number" ? [el, 0, ...more] : [el ? el.$n : -1, el ? el.$id : 0, ...more], text, source })
      if (isBusy) queueMicrotask(wake); else wake()
    }
    const owner = t => { while (t && t.$n === undefined) t = t.parentNode; return t || null }
    const isTyped = el => el && (el.$k == INPUT || el.$k == AREA)
    if (tables.controls) more = tables.controls(send, owner, dirty)

    function listen() {
      const on = (name, f, how) => doc.addEventListener(name, f, how)
      on("click", e => {
        if (swallows && e.detail) return e.preventDefault()
        // Beside what is in a dialog.
        if (e.target.$k == DIALOG) return send(CLOSE, e.target)
        for (let t = e.target; t && t != doc; t = t.parentNode) if (t.$k == BUTTON || t.$k == TAB) return send(CLICK, t)
      })
      on("input", e => { if (isTyped(e.target) && !e.isComposing && composing != e.target) typed(e.target) })
      on("compositionstart", e => { composing = e.target })
      on("compositionend", e => { composing = null; if (isTyped(e.target)) typed(e.target) })
      on("change", e => {
        const el = e.target
        if (el.$k == CHECKBOX) { touched = el; send(CHECK, el, [el.checked ? 1 : 0]) }
        if (el.$k == SELECT) { touched = el; const o = el.selectedOptions[0]; if (o) send(CLICK, o) }
      })
      on("keydown", key)
      on("contextmenu", e => { if (swallows) return e.preventDefault(); const el = owner(e.target); if (el && !isTyped(el)) { pointer = [e.clientX, e.clientY]; send(OPEN_MENU, el, [], "", e) } })
      // The browser closes no dialog by itself: whether it goes is up to the program.
      on("cancel", e => { if (e.target.$k == DIALOG) e.preventDefault() }, true)
      on("scroll", e => { if (e.target.$k == ROLL) slide(e.target); if (e.target.$h & OF_SCROLL) scrolled(e.target); measure() }, { capture: true, passive: true })
      on("dragover", dragged)
      on("dragleave", e => carry(taker(e.relatedTarget)))
      on("drop", drop)
      addEventListener("resize", () => { send(SIZE, innerHeight); measure() })
      for (const q of asks) q.addEventListener("change", () => send(LOOK, looksOf(), [percent()]))
      // Of a mouse, `mousedown` knows how many clicks it was, and keeps the browser from selecting. It does not come for what is disabled.
      on("pointerdown", e => { last = e; if (!grabbed) swallows = false; if (e.pointerType != "mouse" || e.target.closest(":disabled")) press(e, 1) })
      on("mousedown", e => { if (swallows) e.preventDefault(); else if (last && last.pointerType == "mouse") press(e, e.detail) })
      on("pointermove", e => { if (grabbed && e.pointerId == grabbed.id) go(e.buttons & 1 << grabbed.held ? MOVE : UP, e) })
      // What comes of a click comes right after this.
      const ends = phase => e => { if (grabbed && e.pointerId == grabbed.id) go(phase, e); setTimeout(() => { if (!grabbed) swallows = false }) }
      // A finger that an element has as the pointer does not scroll. All others do.
      on("touchstart", e => { if (swallows && grabbed && e.cancelable) e.preventDefault() }, { passive: false })
      on("pointerup", ends(UP))
      on("pointercancel", ends(CANCEL))
      on("pointerover", e => { if (!grabbed) over(e.target) })
      on("pointerout", e => { if (!grabbed && !e.relatedTarget) over(null) })
      on("focusin", e => focused(e.target))
      // A window that is not in front any more keeps its focus.
      on("focusout", e => { if (!e.relatedTarget && doc.activeElement != e.target) focused(null) })
      on("visibilitychange", () => { for (const el of films) el.$since = null })
    }

    const asks = [matchMedia("(prefers-color-scheme: dark)"), matchMedia("(prefers-reduced-motion: reduce)"), matchMedia("(hover: hover)")]
    const looksOf = () => (asks[0].matches ? 256 : 0) + (asks[1].matches ? 512 : 0) + (asks[2].matches ? 2048 : 0)
    const modsOf = e => (e.shiftKey ? 1 : 0) + ((isMac ? e.ctrlKey : e.metaKey) ? 2 : 0) + (e.altKey ? 4 : 0) + ((isMac ? e.metaKey : e.ctrlKey) ? 8 : 0)

    // ---- What elements hear of: `std/ui/pointer.snru` says who is told. Here is only where they are.

    // A button goes down. All around it that hear of the pointer are asked, and whether one takes it is known before the browser does something itself.
    function press(e, clicks) {
      if (!(hears & OF_POINTER) || grabbed || e.target.closest(".m, .q")) return
      const el = owner(e.target), spots = []
      let count = 0
      for (let t = el; t; t = owner(t.parentNode)) if (t.$h & OF_POINTER) { count++; spots.push(t.$n, ...spot(t, e)) }
      if (count) send(POINTER, el, [DOWN, e.button == 0 ? 0 : 3 - e.button, clicks, modsOf(e), count, ...spots], "", e)
    }

    function go(phase, e) {
      const { el, held } = grabbed
      if (phase > MOVE) grab(-1)
      if (el.isConnected) send(POINTER, el, [phase, held, 0, modsOf(e), 1, el.$n, ...spot(el, e)])
      if (phase == UP) over(doc.elementFromPoint(e.clientX, e.clientY))
    }

    // `el` has the pointer now, or with -1 nobody. Until it is up again, no click and no menu comes of it.
    function grab(n) {
      if (n < 0) {
        if (!grabbed) return
        const { el, id } = grabbed
        grabbed = null
        if (el.hasPointerCapture(id)) el.releasePointerCapture(id)
        return
      }
      const el = els[n]
      // The numbers of the buttons as the program has them are also those of their bits in `buttons`.
      grabbed = { el, id: last.pointerId, held: event.numbers[3] }
      try { el.setPointerCapture(last.pointerId) } catch {}
      // The browser does not give the focus then, since it does nothing.
      const near = event.source.target.closest("button, input, textarea, select"), was = isBusy
      isBusy = true
      if (near && !near.disabled) near.focus({ preventScroll: true }); else if (doc.activeElement != doc.body) doc.activeElement.blur()
      isBusy = was
    }

    // Where a point of the window is in `el`, and how large that is without `transform`.
    function spot(el, e) {
      const r = el.getBoundingClientRect()
      if (!isTurned(el)) return [e.clientX - r.x, e.clientY - r.y, r.width, r.height]
      // The browser knows this only for the element that an event is for.
      const there = new MouseEvent("saanru", { clientX: e.clientX, clientY: e.clientY }), s = getComputedStyle(el)
      el.dispatchEvent(there)
      return [there.offsetX + el.clientLeft, there.offsetY + el.clientTop, parseFloat(s.width), parseFloat(s.height)]
    }
    function isTurned(el) {
      for (let t = el; t && t != root; t = t.parentNode) { const s = getComputedStyle(t); if (s.transform != "none" || s.rotate != "none" || s.scale != "none" || s.translate != "none" || s.perspective != "none") return true }
      return false
    }

    // The innermost element around `t` that hears of this. What is around a dialog is not around it on the screen.
    function near(t, what) { while (t && !(t.$h & what)) t = t.$k == DIALOG ? null : owner(t.parentNode); return t }
    // The program hears of another element only if somebody in or around it wants to know.
    function moved(kind, what, was, t) {
      if (!(hears & what)) return was
      const el = near(owner(t), what) && owner(t), id = el ? el.$id : 0
      if (el != was[0] || id != was[1]) { if (el || was[0]) send(kind, el) }
      return [el, id]
    }
    function over(t) { overIs = moved(OVER, OF_HOVER, overIs, t) }
    function focused(t) {
      if (isTyped(t)) t.$wasFocused = true
      focusIs = moved(FOCUS, OF_FOCUS, focusIs, t)
    }

    function scrolled(el) {
      const top = el.scrollTop + (el.$shift || 0), left = el.scrollLeft
      if (el.$told[0] == top && el.$told[1] == left) return
      el.$told = [top, left]
      send(SCROLLED, el, [top, left, el.clientWidth, el.clientHeight, el.scrollWidth, el.$k == ROLL ? Math.max(whole(el), el.clientHeight) : el.scrollHeight])
    }

    // The frames of the screen, as long as somebody who hears of them can be seen.
    const eyes = new IntersectionObserver(all => {
      for (const o of all) { const r = o.boundingClientRect; o.target.$seen = o.isIntersecting && (o.intersectionRatio > 0 || !r.width || !r.height); if (!o.target.$seen) o.target.$since = null }
      turn()
    })
    function turn() {
      if (turns) return
      for (const el of films) if (!el.isConnected) { films.delete(el); eyes.unobserve(el); el.$seen = false }
      if (![...films].some(el => el.$seen)) return
      turns = true
      requestAnimationFrame(time => {
        turns = false
        const now = Math.floor(time)
        for (const el of films) if (el.$seen && el.isConnected) {
          // Whole milliseconds, of which none gets lost.
          const ms = el.$since == null ? 0 : now - el.$since
          el.$since = now
          if (ms > 0) send(FRAME, el, [ms])
        }
        turn()
      })
    }

    function show(i) {
      const el = els[words[i]], isList = el.$k == ROLL
      shows.push([el, words[i + 1], isList ? [large(i + 2), words[i + 4], words[i + 5]].map(x => x * letters) : null])
      return i + (isList ? 6 : 2)
    }
    const large = i => words[i] * 16777216 + words[i + 1]

    // Scrolls `list` to a row, or `el` until one that is in it can be seen, as far as it needs. Of a row there is where it begins, how high it is, and
    // how high the header is that is over it.
    function bring(el, what, row) {
      const into = (a, b, from, to) => a < from ? a - from : b > to ? Math.min(b - to, a - from) : 0
      if (el.$k == ROLL) {
        const over = headerOf(el), top = el.scrollTop + el.$shift, a = parseFloat(getComputedStyle(el).paddingTop) + over + row[0] - top
        const to = Math.max(0, Math.min(top + into(a, a + row[1], over + row[2], el.clientHeight), whole(el) - el.clientHeight))
        if (to == top) return
        if (el.$all <= HIGHEST) { el.scrollTop = to; return }
        el.scrollTop = bar(el, to)
        el.$at = el.scrollTop
        el.$shift = to - el.$at
        put(el)
        return
      }
      const one = els[what]
      for (let t = one; t != el;) {
        t = t.parentNode
        const s = getComputedStyle(t)
        if (s.overflowY != "auto" && s.overflowX != "auto") continue
        const r = one.getBoundingClientRect(), o = t.getBoundingClientRect(), x = o.x + t.clientLeft, y = o.y + t.clientTop
        t.scrollTop += into(r.top, r.bottom, y, y + t.clientHeight)
        t.scrollLeft += into(r.left, r.right, x, x + t.clientWidth)
      }
    }

    // Files that the user has over the page: `taker` in `std/ui/drop.snru` says who gets them. In a program that takes some, those that are
    // dropped beside it do nothing. Else the browser would leave the page for them.
    let carried = null, takes = false, drops = 0
    function taker(t) {
      for (; t && t != doc; t = t.parentNode) {
        if (t.$state & TAKES_FILES) return t.$state & IS_DISABLED ? null : t
        if (t.$k == DIALOG) break
      }
      return null
    }
    function carry(el) { if (el == carried) return; if (carried) carried.removeAttribute("data-drop"); if (el) el.setAttribute("data-drop", ""); carried = el }
    function dragged(e) {
      if (!takes || !e.dataTransfer.types.includes("Files")) return
      e.preventDefault()
      carry(taker(e.target))
      e.dataTransfer.dropEffect = carried ? "copy" : "none"
    }
    // A page never knows where a file is. The program gets a path in the memory of the page, where all of it is, with its name at the end.
    function drop(e) {
      if (!takes || !e.dataTransfer.types.includes("Files")) return
      e.preventDefault()
      const el = taker(e.target), at = "/files/drop" + ++drops + "."
      carry(null)
      if (!el) return
      const files = [...e.dataTransfer.items].filter(i => i.kind == "file" && !i.webkitGetAsEntry?.()?.isDirectory).map(i => i.getAsFile()).filter(Boolean)
      const read = async (f, i) => { const path = at + i + "/" + f.name; try { host.files.set(path, new Uint8Array(await f.arrayBuffer())); return path } catch { return "" } }
      Promise.all(files.map(read)).then(all => { const list = all.filter(Boolean).map(p => p.replaceAll("%", "%25").replaceAll("\n", "%0A")); if (list.length) send(DROP, el, [], list.join("\n")) })
    }

    function typed(el) { touched = el; send(TYPED, el, [], el.value) }

    function key(e) {
      if (e.isComposing || e.keyCode == 229) return
      const isSign = [...e.key].length == 1, code = KEYS[e.key] || (/^F\d+$/.test(e.key) ? 100 + +e.key.slice(1) : 0)
      if (!code && !isSign) return
      const el = owner(doc.activeElement), kind = el && el.$k, isAlt = e.getModifierState("AltGraph")
      // With the keys of others, Control is what Command is on a Mac.
      const control = !isAlt && e.ctrlKey, command = isMac ? e.metaKey : control, other = isMac ? control : e.metaKey
      const mods = (e.shiftKey ? 1 : 0) + (other ? 2 : 0) + (!isAlt && e.altKey ? 4 : 0) + (command ? 8 : 0)
      if (code == 3 && mods < 2) return
      if (isTyped(el) && code == 1 && (kind == INPUT || command)) return send(SUBMIT, el, [], "", e)
      if (mods < 2 && ((kind == BUTTON || kind == SELECT) && (code == 1 || e.key == " ") || kind == CHECKBOX && e.key == " " || kind == SELECT && (code == 6 || code == 7 || isSign))) return
      if (el && isControl(kind) && more.key(e, el, code, mods)) return
      // In a single-line search field, a key handler can choose the row above or below.
      const vertical = kind == INPUT && !mods && (code == 6 || code == 7)
      const own = isTyped(el) && !vertical && isForText(code, mods, e.key.toLowerCase(), kind == AREA)
      if (own && mods < 2 || !tables.keys && !(code == 2 && dialogs.length)) return
      send(KEY, el, [code, mods, own ? 1 : 0], code ? "" : e.key, e)
    }

    // Whether a text that is being typed in wants the key itself.
    function isForText(code, mods, sign, isArea) {
      if (code) return code == 1 || code > 3 && code < 12 || code > 11 && code < 14 && isArea
      if (!(mods & 10)) return true
      if (mods & 8) return !(mods & 6) && (mods & 1 ? sign == "z" : (isMac ? "acvxz" : "acvxyz").includes(sign))
      return isMac && !(mods & 4) && "abdefhknp".includes(sign)
    }

    // ---- What the program says.

    function text(at, n) {
      if (n < 24) {
        // Most texts are short, and a decoder takes longer to start than these take.
        let s = "", i = at
        for (const end = at + n; i < end; i++) { const b = bytes[i]; if (b > 127) break; s += String.fromCharCode(b) }
        if (i == at + n) return s
      }
      return host.text(at, n)
    }

    function step(at, count) {
      isBusy = true
      const memory = host.memory().buffer
      if (!words || words.buffer != memory) { words = new Int32Array(memory); bytes = new Uint8Array(memory) }
      let i = at >> 2
      for (const end = i + count; i < end;) {
        const what = words[i]
        i = what == NODE ? node(i + 1) : what == INSIDE ? inside(i + 1) : what == ROWS ? rows(i + 1) : what == DIALOGS ? leave(i + 1) : what == SHOW ? show(i + 1) : read(i + 1)
      }
      if (touched) { settle(touched); touched = null }
      for (const el of dirty) settle(el)
      dirty.clear()
      if (more) more.after()
      if (dialogs.length) open()
      if (entries) menu()
      for (const one of shows) bring(...one)
      shows.length = 0
      if (films.size) turn()
      // One that is gone has said nothing about the focus.
      if (focusIs[0] && focusIs[0] != doc.activeElement) focused(doc.activeElement)
      if (lists.size && !looks) { looks = true; requestAnimationFrame(() => { looks = false; measure() }) }
      isBusy = false
    }

    function make(n, kind, hear) {
      const el = kind == ICON ? doc.createElementNS("http://www.w3.org/2000/svg", "svg") : doc.createElement(TAGS[kind] || "div")
      el.$n = n
      el.$k = kind
      el.$h = hear
      hears |= hear
      el.$c = el.$s = el.$o = el.$state = 0
      if (kind == BUTTON) el.type = "button"
      if (kind == INPUT) { el.autocomplete = "off"; el.$v = "" }
      if (kind == AREA) el.$v = ""
      if (kind == CHECKBOX) el.type = "checkbox"
      if (kind == ICON) el.setAttribute("aria-hidden", "true")
      if (kind == IMAGE) { el.alt = ""; el.draggable = false }
      if (kind == DIALOG) el.setAttribute("closedby", "none")
      if (kind == CANVAS) { el.setAttribute("aria-hidden", "true"); drawings.make(el) }
      el.$told = [0, 0]
      if (isControl(kind)) more.make(el)
      if (kind == ROLL) {
        el.setAttribute("role", "list")
        el.append(el.$b = doc.createElement("div"))
        el.$b.className = "b"
        el.$from = el.$total = el.$shift = el.$at = el.$all = 0
        el.$high = 1
        lists.add(el)
      }
      return els[n] = el
    }

    // One that comes again is as new, but for what the program says about it.
    function renew(el) {
      if (el.scrollTop) el.scrollTop = 0
      if (el.scrollLeft) el.scrollLeft = 0
      if (el.$k == ROLL) { el.$shift = el.$at = 0; el.$rowsSeen = null; lists.add(el) }
      el.$told = [0, 0]
      if (isTyped(el) || el.$k == CHECKBOX || el.$k == SELECT) dirty.add(el)
    }

    function node(i) {
      const n = words[i++], what = words[i++]
      let el = els[n]
      if (what & NEW_NODE) {
        const both = words[i++]
        if (el) renew(el); else el = make(n, both & 31, both >> 2)
        el.$id = words[i++]
        if (el.$h & OF_FRAME) { el.$since = null; films.add(el); eyes.observe(el) }
      }
      const kind = el.$k
      if (what & NEW_ROOM) {
        const [gap, padding, columns] = [words[i++], words[i++], words[i++]]
        if (gap || el.$gap) { el.$gap = gap; el.style.gap = gap ? gap + "px" : "" }
        if (padding || el.$padding) { el.$padding = padding; el.style.padding = padding ? padding + "px" : ""; if (kind == SELECT) el.style.setProperty("--pr", padding + "px") }
        if (el.$columns != columns && kind < MENU) {
          el.$columns = columns
          if (kind == AREA) el.rows = columns
          if (kind == GRID) el.style.setProperty("--n", Math.max(columns, 1))
          if (!(what & NEW_LOOK)) dress(el)
        }
      }
      if (what & NEW_LOOK) { el.$c = words[i++]; el.$s = words[i++]; el.$o = words[i++]; if (kind < MENU || kind >= DIALOG) dress(el) }
      if (what & NEW_OWN) { const count = words[i++]; own(el, i, count / 4); i += count }
      if (what & NEW_STATE) {
        const now = words[i++], other = el.$state ^ now
        el.$state = now
        if (now & TAKES_FILES) takes = true
        if (other & IS_DISABLED && kind != SLIDER) el.disabled = !!(now & IS_DISABLED)
        if (other & IS_HIDDEN) el.toggleAttribute("hidden", !!(now & IS_HIDDEN))
        if (other & IS_CHECKED) { if (kind == CHECKBOX) el.checked = !!(now & IS_CHECKED); if (kind == ITEM) dirty.add(selectOf(el) || el) }
        if (isControl(kind)) more.state(el, !!(now & IS_CHECKED), !!(now & IS_DISABLED))
        if (more) more.changed(el)
      }
      if (what & NEW_ICON) { const icon = tables.icons[words[i++]]; if (kind == ICON) { el.setAttribute("viewBox", icon[0]); el.innerHTML = icon[1] } }
      if (what & NEW_TEXT && kind == CANVAS) {
        const at = words[i++], count = words[i++], texts = []
        for (let k = words[i++]; k--; i += 2) texts.push(text(words[i], words[i + 1]))
        drawings.draw(el, new Float64Array(bytes.buffer, at, count).slice(), texts)
      } else if (what & NEW_TEXT) {
        const id = kind == IMAGE ? words[i++] : 0, at = words[i++], n = words[i++]
        if (id) el.src = picture(id, at, n); else {
          const s = text(at, n)
          if (kind == TEXT) { if (el.firstChild) el.firstChild.data = s; else el.textContent = s }
          else if (kind == IMAGE) { const mark = tables.images[s]; if (s) el.src = mark ? s + "?v=" + mark : s; else el.removeAttribute("src") }
          else if (kind == ITEM) el.textContent = s
          else if (isTyped(el)) { el.$v = s; dirty.add(el) }
        }
      }
      if (what & NEW_LABEL) { name(el, text(words[i], words[i + 1])); i += 2 }
      if (what & NEW_HINT) { const s = text(words[i], words[i + 1]); i += 2; if (isTyped(el)) el.placeholder = s }
      if (what & NEW_ROWS) {
        el.$total = large(i)
        el.$from = words[i + 2]
        const high = words[i + 3], each = []
        i += 4
        let all = el.$total * high
        if (!high) {
          // Of each row its number, where it begins, how high it is, and where the part of a header ends.
          all = large(i)
          for (let count = words[i + 2], k = (i += 3); count--; k = i += 8) each.push([large(k), large(k + 2), large(k + 4), large(k + 6)])
        }
        el.$usual = [all, high, each]
        scale(el)
        size(el)
      }
      if (what & NEW_RANGE) i = more.range(el, words, i)
      if (what & NEW_TIP) { more.tip(el, text(words[i], words[i + 1])); i += 2 }
      return i
    }

    // The classes of an element: how its kind starts, and then what the program says.
    function dress(el) {
      const { $k: kind, $c: c, $s: s, $o: o } = el, isBare = !c && !s
      let all = kind == SCROLL && el.$columns == 2 ? "h" : isControl(kind) ? more.base(el, isBare) : BASES[kind] || ""
      if (kind == GRID && (isBare || el.$columns != 1)) all += " n"
      if (isBare && (kind == BUTTON || kind == CHECKBOX || kind == SELECT || kind == DIALOG || isTyped(el))) all += " d"
      if (c) all += " c" + c
      if (s) all += " s" + s
      if (o) all += " o" + o
      if (el.$a) all += " a"
      if (placed.size && (el.$own && el.$own.has("position") || placed.has("c" + c) || placed.has("s" + s) || placed.has("o" + o))) all += " f"
      if (all[0] == " ") all = all.slice(1)
      if (kind == ICON) el.setAttribute("class", all); else if (el.className != all) el.className = all
      if (absolute.size) { el.$free = absolute.has("c" + c) || absolute.has("s" + s) || absolute.has("o" + o); if (el.$free) hold(el.parentNode) }
    }

    // Something in `el` is `absolute`, and about this one.
    function hold(el) { if (el && !el.$a && el != doc) { el.$a = true; el.classList.add("a") } }

    // Computed properties, in the order of the program.
    function own(el, i, count) {
      const old = el.$own, now = new Map()
      for (; count--; i += 4) {
        const id = words[i]
        if (id >= 1000) { for (const [k, v] of tables.choices[words[i + 2]] || []) set(k, v); continue }
        const p = PROPERTIES[id]
        if (p) set(p[0], p[1](words[i + 1], words[i + 2], words[i + 3]))
      }
      function set(k, v) {
        if (k == "display" && el.$k == TEXT && v != "none" && v != "-webkit-box") v = "block"
        if (k == "position" && v == "absolute") { now.set("grid-area", "auto"); el.$free = true; hold(el.parentNode) }
        if (k == "-webkit-line-clamp" && +v) { now.set("display", "-webkit-box"); now.set("-webkit-box-orient", "vertical"); now.set("overflow", "hidden") }
        if (k == "background-color") now.set("--ck", "var(--cw)")
        if (k == "padding-right") now.set("--pr", v)
        // Of two the later one counts, also when that names more sides.
        now.delete(k)
        now.set(k, v)
      }
      if (old) for (const k of old.keys()) if (!now.has(k)) el.style.removeProperty(k)
      for (const [k, v] of now) if (!old || old.get(k) != v) el.style.setProperty(k, v)
      el.$own = now
      if (placed.size) dress(el)
    }

    function name(el, s) {
      const kind = el.$k
      if (kind == MENU) { el.label = s; return }
      if (kind == IMAGE) { el.alt = s; return }
      if (isControl(kind) && more.name(el, s)) return
      if (s) el.setAttribute("aria-label", s); else el.removeAttribute("aria-label")
      if (kind == ICON || kind == CANVAS) { if (s) { el.setAttribute("role", "img"); el.removeAttribute("aria-hidden") } else { el.removeAttribute("role"); el.setAttribute("aria-hidden", "true") } }
      else if (!TAGS[kind] && kind != ROLL) { if (s) el.setAttribute("role", "group"); else el.removeAttribute("role") }
    }

    function picture(id, at, n) {
      let url = pictures.get(id)
      if (!url) pictures.set(id, url = URL.createObjectURL(new Blob([bytes.slice(at, at + n)])))
      return url
    }

    const selectOf = el => { while (el && el.$k != SELECT) el = el.parentNode; return el }

    // What the user has done to an element stays only if the program says the same.
    function settle(el) {
      if (el.$k == CHECKBOX) el.checked = !!(el.$state & IS_CHECKED)
      else if (el.$k == SELECT) { const all = [...el.options]; el.selectedIndex = all.findIndex(o => o.$state & IS_CHECKED) }
      else if (el.$k == ITEM) { const s = selectOf(el); if (s) settle(s) }
      else if (more && !isTyped(el)) more.settle(el)
      // An input method has its own text in there until it is done, and then this is an event again.
      else if (isTyped(el) && el != composing && el.value != el.$v) write(el)
    }

    // The caret stays before what was behind it, or else where it was.
    function write(el) {
      // Until the first focus the field keeps the browser's initial caret.
      if (!el.$wasFocused && doc.activeElement != el) { el.value = el.$v; return }
      const old = el.value, now = el.$v, from = el.selectionStart, to = el.selectionEnd, way = el.selectionDirection
      const place = i => now.startsWith(old.slice(0, i)) ? i : now.endsWith(old.slice(i)) ? now.length - (old.length - i) : Math.min(i, now.length)
      const a = place(from), b = place(to)
      el.value = now
      el.setSelectionRange(a, b, way)
    }

    // ---- Which elements are in which.

    function inside(i) {
      const n = words[i++], count = words[i++], el = n < 0 ? root : els[n], all = new Array(count)
      for (let k = 0; k < count; k++) { const kid = els[words[i + k]]; all[k] = kid; if (kid.$free) hold(el) }
      if (el.$k == SELECT || el.$k == MENU) dirty.add(selectOf(el) || el)
      if (more && el != root) more.changed(el)
      place(el, all)
      return i + count
    }

    // Puts `all` into `el`, and moves only what has to move: the longest row of those that are in order already stays.
    function place(el, all) {
      const count = all.length
      let at = el.firstChild, i = 0
      if (!count) { if (at) el.textContent = ""; return }
      while (at && i < count && at == all[i]) { at = at.nextSibling; i++ }
      if (!at) { for (; i < count; i++) el.appendChild(all[i]); return }
      let j = count, end = el.lastChild, stop = null
      while (j > i && end == all[j - 1]) { stop = end; end = end.previousSibling; j-- }
      if (i == j) { while (at != stop) { const next = at.nextSibling; at.remove(); at = next } return }
      for (let k = i; k < j; k++) all[k].$to = k
      const kept = []
      while (at != stop) {
        const next = at.nextSibling
        if (at.$to === undefined || all[at.$to] != at) at.remove(); else kept.push(at.$to)
        at = next
      }
      const stay = rising(kept)
      for (let k = j - 1, s = stay.length - 1, next = stop; k >= i; k--) {
        const one = all[k]
        one.$to = undefined
        if (s >= 0 && stay[s] == k) s--
        // This does not take the focus from it, where a browser has it.
        else if (el.moveBefore && one.parentNode == el && el.isConnected) el.moveBefore(one, next)
        else el.insertBefore(one, next)
        next = one
      }
    }

    // The longest part of `list` that only rises.
    function rising(list) {
      let is = true
      for (let i = 1; i < list.length; i++) if (list[i] < list[i - 1]) { is = false; break }
      if (is) return list
      const last = [], before = new Array(list.length)
      for (let i = 0; i < list.length; i++) {
        let a = 0, b = last.length
        while (a < b) { const m = a + b >> 1; if (list[last[m]] < list[i]) a = m + 1; else b = m }
        before[i] = a ? last[a - 1] : -1
        last[a] = i
      }
      const out = []
      for (let i = last.length ? last[last.length - 1] : -1; i >= 0; i = before[i]) out.push(list[i])
      return out.reverse()
    }

    // ---- Lists, of whose rows only some are there.

    function rows(i) {
      const el = els[words[i++]], heads = []
      for (let n = words[i++]; n--;) heads.push(els[words[i++]])
      if (heads.length || el.$t) header(el, heads)
      const count = words[i++], old = el.$rows || [], all = [], spare = []
      const groups = []
      for (let k = 0; k < count; k++) { const n = words[i++], kids = []; for (let j = 0; j < n; j++) kids.push(els[words[i++]]); groups.push(kids) }
      const wanted = new Set()
      for (const kids of groups) { const box = kids[0] && kids[0].parentNode; if (box && box.$list == el) wanted.add(box) }
      for (const box of old) if (!wanted.has(box)) spare.push(box)
      const used = new Set()
      for (const kids of groups) {
        let box = kids[0] && kids[0].parentNode
        if (!box || box.$list != el || used.has(box)) {
          box = spare.pop()
          if (!box) { box = doc.createElement("div"); box.className = "i"; box.$list = el; box.setAttribute("role", "listitem") }
        }
        used.add(box)
        for (const kid of kids) if (kid.$free) hold(box)
        place(box, kids)
        all.push(box)
      }
      el.$rows = all
      put(el)
      return i
    }

    // What is above all rows. Headers among them stay below it.
    function header(el, all) {
      if (!el.$t) { el.prepend(el.$t = doc.createElement("div")); el.$t.className = "t"; tops.observe(el.$t) }
      for (const kid of all) if (kid.$free) hold(el.$t)
      place(el.$t, all)
    }
    const headerOf = el => el.$t ? el.$t.offsetHeight : 0
    // How high all is that is in it. The browser does not know, as rows that are still to go can be anywhere.
    const whole = el => { const s = getComputedStyle(el); return parseFloat(s.paddingTop) + headerOf(el) + el.$all + parseFloat(s.paddingBottom) }
    const tops = new ResizeObserver(all => { for (const o of all) o.target.parentNode.style.setProperty("--t", o.target.offsetHeight + "px"); measure() })

    // Where the rows are.
    function put(el) {
      const all = el.$rows || [], kids = []
      for (let k = 0; k < all.length; k++) {
        const box = all[k], [n, at, high, end] = el.$high ? [el.$from + k, (el.$from + k) * el.$high, el.$high, 0] : el.$each[k], top = at - el.$shift
        if (end) {
          // Its part is an element around it, in which it is `sticky`. That is no higher than browsers can have it.
          const part = box.$part ||= doc.createElement("div"), from = Math.max(top, -HIGHEST)
          part.className = "j"
          part.style.top = from + "px"
          part.style.height = Math.min(end - el.$shift, 2 * HIGHEST) - from + "px"
          if (box.parentNode != part) part.append(box)
          if (box.$top != null) { box.$top = null; box.style.top = "" }
          kids.push(part)
        } else {
          if (box.$top != top) box.style.top = (box.$top = top) + "px"
          kids.push(box)
        }
        if (box.$high != high) box.style.height = (box.$high = high) + "px"
        if (box.$i != n) { box.$i = n; box.setAttribute("aria-posinset", n + 1) }
        if (box.$of != el.$total) { box.$of = el.$total; box.setAttribute("aria-setsize", el.$total) }
      }
      place(el.$b, kids)
    }

    // The program says heights for letters of the usual size.
    function scale(el) {
      const [all, high, each] = el.$usual
      el.$all = all * letters
      el.$high = high * letters
      el.$each = each.map(([n, ...at]) => [n, ...at.map(x => x * letters)])
    }

    function size(el) {
      const high = Math.min(el.$all, HIGHEST)
      if (el.$size != high) { el.$size = high; el.$b.style.height = high + "px" }
      // With other heights the rows come right after this.
      if (el.$high || el.$each.length == (el.$rows || []).length) put(el)
    }

    // A list that is higher than a browser can have it: `$shift` pixels are left out above what is there now. Near both ends
    // nothing is between what one scrolls and what one sees, and in the middle a pixel of the bar is more than one.
    function bar(el, top) {
      const all = el.$all, q = HIGHEST / 4
      return top < q ? top : top > all - q ? HIGHEST - (all - top) : q + (top - q) * (HIGHEST - 2 * q) / (all - 2 * q)
    }
    function under(el, at) {
      const all = el.$all, q = HIGHEST / 4
      return at < q ? at : at > HIGHEST - q ? all - (HIGHEST - at) : q + (at - q) * (all - 2 * q) / (HIGHEST - 2 * q)
    }
    function slide(el) {
      if (el.$all <= HIGHEST) { if (el.$shift) { el.$shift = 0; put(el) } return }
      const at = el.scrollTop, by = at - el.$at, was = el.$shift
      // Whoever drags the bar goes farther at once than a wheel does.
      let top = Math.abs(by) > 4 * el.clientHeight ? under(el, at) : at + was
      top = Math.max(0, Math.min(top, whole(el) - el.clientHeight))
      const to = bar(el, top)
      el.$at = at
      if (Math.abs(to - at) > HIGHEST / 16 || top < HIGHEST / 8 && to != at || top > el.$all - HIGHEST / 8 && to != at) { el.scrollTop = to; el.$at = el.scrollTop }
      el.$shift = top - el.$at
      if (el.$shift != was) put(el)
    }

    // Says which part of each list one can see, if that is about other rows.
    function measure() {
      for (const el of lists) {
        if (!el.isConnected) { lists.delete(el); continue }
        const own = el.getBoundingClientRect()
        let above = Math.max(own.top, 0), below = Math.min(own.bottom, innerHeight)
        for (let t = el.parentNode; t && t != doc.body; t = t.parentNode) {
          if (t.$k != SCROLL && t != root && getComputedStyle(t).overflowY == "visible") continue
          const o = t.getBoundingClientRect()
          above = Math.max(above, o.top)
          below = Math.min(below, o.bottom)
        }
        const high = Math.max(Math.round(below - above), 0), from = Math.max(Math.floor(above - el.$b.getBoundingClientRect().top + el.$shift), 0)
        // Only the program knows where rows of several heights are.
        const first = el.$high ? Math.floor(from / el.$high / ROWS_AT_ONCE) : from, last = el.$high ? Math.ceil((from + high) / el.$high / ROWS_AT_ONCE) : from + high
        if (el.$rowsSeen && el.$rowsSeen[0] == first && el.$rowsSeen[1] == last) continue
        el.$rowsSeen = [first, last]
        const line = el.$high ? 0 : Math.floor((own.top + el.clientTop + headerOf(el) - el.$b.getBoundingClientRect().top + el.$shift) / letters)
        send(SIGHT, el, [Math.floor(from / letters), Math.ceil(high / letters), line])
      }
    }

    // ---- Dialogs, menus and questions.

    // Which dialogs are there. Those that go give the focus back to what had it before.
    function leave(i) {
      const count = words[i++], old = dialogs
      dialogs = []
      for (let k = 0; k < count; k++) dialogs.push(words[i + k])
      for (const n of old) if (!dialogs.includes(n) && els[n].open) els[n].close()
      return i + count
    }

    function open() {
      for (const n of dialogs) {
        const el = els[n], isShown = !(el.$state & IS_HIDDEN)
        if (el.open && !isShown) el.close()
        // One that was moved is not above the others any more, though it says so.
        if (el.open && !el.matches(":modal")) el.removeAttribute("open")
        if (el.open || !isShown || !el.isConnected) continue
        el.showModal()
        if (isTyped(doc.activeElement)) doc.activeElement.select()
      }
    }

    function read(i) {
      const count = words[i++]
      entries = []
      for (let k = 0; k < count; k++, i += 10) entries.push({ $n: words[i], $id: words[i + 1], around: words[i + 2], kind: words[i + 3], state: words[i + 4], icon: words[i + 5], title: text(words[i + 6], words[i + 7]), keys: text(words[i + 8], words[i + 9]) })
      return i
    }

    // The menu that `read` has read, where the pointer is.
    function menu() {
      const all = entries, back = doc.activeElement
      entries = null
      show(-1, pointer[0], pointer[1], null)
      function show(around, x, y, outer) {
        const box = doc.createElement("div")
        box.className = "m"
        box.setAttribute("role", "menu")
        box.popover = outer ? "manual" : "auto"
        let inner = null
        all.forEach((e, k) => {
          if (e.around != around) return
          if (e.kind == SEPARATOR) return box.append(doc.createElement("hr"))
          const b = doc.createElement("button"), isMenu = e.kind == MENU
          b.type = "button"
          b.tabIndex = -1
          b.disabled = !!(e.state & IS_DISABLED)
          b.setAttribute("role", e.state & IS_CHECKED ? "menuitemcheckbox" : "menuitem")
          if (e.state & IS_CHECKED) b.setAttribute("aria-checked", "true")
          const part = (tag, s) => { const p = doc.createElement(tag); p.textContent = s; b.append(p); return p }
          const mark = part("i", e.state & IS_CHECKED ? "✓" : "")
          if (e.icon) { const svg = doc.createElementNS("http://www.w3.org/2000/svg", "svg"), icon = tables.icons[e.icon - 1]; svg.setAttribute("viewBox", icon[0]); svg.innerHTML = icon[1]; if (e.state & IS_CHECKED) b.append(svg); else mark.replaceWith(svg) }
          part("span", e.title)
          part("kbd", isMenu ? "›" : e.keys)
          b.onpointerenter = () => { b.focus(); if (inner) { inner.remove(); inner = null } if (isMenu) into() }
          b.onclick = event => { event.stopPropagation(); if (isMenu) into(); else { top().hidePopover(); send(CLICK, e) } }
          const into = () => { if (inner) return; const r = b.getBoundingClientRect(); inner = show(k, r.right - 2, r.top - 4, box) }
          b.$into = isMenu ? into : null
          box.append(b)
        })
        box.$outer = outer
        const top = () => { let t = box; while (t.$outer) t = t.$outer; return t }
        ;(outer || doc.querySelector("dialog:modal") || doc.body).append(box)
        box.showPopover()
        const r = box.getBoundingClientRect()
        box.style.left = Math.max(0, Math.min(x, innerWidth - r.width)) + "px"
        box.style.top = Math.max(0, Math.min(y, innerHeight - r.height)) + "px"
        box.ontoggle = e => { if (e.newState == "closed" && !outer) { box.remove(); if (back && back.isConnected) back.focus() } }
        box.onkeydown = e => {
          e.stopPropagation()
          const can = [...box.children].filter(b => b.tagName == "BUTTON" && !b.disabled), i = can.indexOf(doc.activeElement)
          if (e.key == "ArrowDown") can[(i + 1) % can.length]?.focus()
          else if (e.key == "ArrowUp") can[(i + can.length - (i < 0 ? 0 : 1)) % can.length]?.focus()
          else if (e.key == "ArrowRight" && can[i]?.$into) { can[i].$into(); inner.querySelector("button:enabled")?.focus() }
          else if (e.key == "ArrowLeft" && outer) outer.querySelector("button:hover, button")?.focus()
          else if (e.key == "Escape") top().hidePopover()
          else return
          e.preventDefault()
        }
        if (!outer) { box.tabIndex = -1; box.focus() }
        return box
      }
    }

    // Kinds of questions, as in `std/ui/mod.snru`: a file to open (1), one to save (3), and a yes or no (4). Then the clipboard gets a text (5), or says what it has (6).
    function ask(number, kind, title, body, yes, no) {
      const answer = (is, path = "") => send(ANSWER, number, [is ? 1 : 0], path)
      const fail = e => { if (e.name == "AbortError") answer(false); else host.fail(`"${title}": ${e.message}`) }
      const path = "/files/" + number + "/"
      if (kind == 5) {
        // Without a safe address there is only the old way.
        const old = () => { const t = doc.createElement("textarea"), back = doc.activeElement; t.value = body; (doc.querySelector("dialog:modal") || doc.body).append(t); t.select(); doc.execCommand("copy"); t.remove(); back?.focus?.() }
        if (navigator.clipboard) navigator.clipboard.writeText(body).catch(old); else old()
      } else if (kind == 6) {
        const none = () => answer(false)
        if (navigator.clipboard?.readText) navigator.clipboard.readText().then(text => answer(true, text), none); else none()
      } else if (kind == 1) {
        const input = doc.createElement("input")
        input.type = "file"
        input.accept = yes.split(",").map(s => s.trim()).filter(Boolean).map(s => "." + s.replace(/^\./, "")).join(",")
        input.oncancel = () => answer(false)
        input.onchange = () => { const f = input.files[0]; f.arrayBuffer().then(b => { host.files.set(path + f.name, new Uint8Array(b)); answer(true, path + f.name) }, fail) }
        input.click()
      } else if (kind == 3) {
        const save = (name, to) => { saves.set((path + name).slice(1), to); answer(true, path + name) }
        // Others put it where all that is loaded down goes.
        if (window.showSaveFilePicker) showSaveFilePicker({ suggestedName: body || undefined }).then(to => save(to.name, to), fail)
        else save(body || "file", null)
      } else {
        const box = doc.createElement("dialog"), back = doc.activeElement
        box.className = "q"
        const inner = doc.createElement("div"), row = doc.createElement("div")
        row.className = "r"
        box.setAttribute("aria-label", title)
        const line = s => { const p = doc.createElement("p"); p.textContent = s; inner.append(p) }
        line(title)
        if (body) line(body)
        const end = is => { box.close(); box.remove(); if (back && back.isConnected) back.focus(); answer(is) }
        for (const [s, is] of [[no, false], [yes, true]]) if (s) { const b = doc.createElement("button"); b.type = "button"; b.className = "d"; b.textContent = s; b.onclick = e => { e.stopPropagation(); end(is) }; row.append(b) }
        inner.append(row)
        box.append(inner)
        box.oncancel = e => { e.preventDefault(); end(false) }
        box.onkeydown = e => e.stopPropagation()
        doc.body.append(box)
        box.showModal()
        row.lastChild.focus()
      }
    }
    // A file is written: it goes to where the user wants it. `web.js` says its path without the first `/`.
    host.onwrite = async path => {
      if (!saves.has(path)) return
      const to = saves.get(path), data = new Blob([host.files.get(path)])
      if (to) { const w = await to.createWritable(); await w.write(data); await w.close(); return }
      const a = doc.createElement("a")
      a.href = URL.createObjectURL(data)
      a.download = path.split("/").pop()
      a.click()
      setTimeout(() => URL.revokeObjectURL(a.href), 60000)
    }

    // ---- Pictures that the program makes from others: `made` is the file, or why there is none.

    let made = new Uint8Array(0)
    async function remake(at, n, w, h, quality) {
      try {
        const all = await createImageBitmap(new Blob([new Uint8Array(host.memory().buffer).slice(at, at + n)]))
        if (!w && !h) { w = all.width; h = all.height }
        w ||= Math.max(1, Math.round(all.width * h / all.height))
        h ||= Math.max(1, Math.round(all.height * w / all.width))
        if (Math.max(w, h) > 16384) throw "it would have more than 16384 pixels on one side"
        const canvas = new OffscreenCanvas(w, h), c = canvas.getContext("2d")
        if (quality >= 0) { c.fillStyle = "#fff"; c.fillRect(0, 0, w, h) }
        c.imageSmoothingQuality = "high"
        c.drawImage(all, 0, 0, w, h)
        made = new Uint8Array(await (await canvas.convertToBlob(quality < 0 ? { type: "image/png" } : { type: "image/jpeg", quality: quality / 100 })).arrayBuffer())
        return 1
      } catch (e) {
        made = encoder.encode(typeof e == "string" ? e : "it is no picture that this browser knows")
        return 0
      }
    }
    // The program stops there until it is done: see `web.js`.
    remake.waits = true

    const encoder = new TextEncoder()
    let encoded = null
    return {
      ui_open(at, n) { bytes = new Uint8Array(host.memory().buffer); doc.title = host.text(at, n); if (!isOpen) { isOpen = true; listen() } size_letters(); event = { numbers: [innerHeight, looksOf(), percent()], text: "" } },
      ui_is_mac: () => isMac ? 1 : 0,
      ui_next() { event = queue.shift() || {}; encoded = null; return event.kind || 0 },
      ui_number: i => event.numbers[i] | 0,
      ui_real: i => event.numbers[i],
      ui_grab: grab,
      ui_text_size() { encoded = encoder.encode(event.text); return encoded.length },
      ui_text(to) { new Uint8Array(host.memory().buffer).set(encoded, to) },
      ui_taken() { if (event.source) event.source.preventDefault(); if (event.kind == POINTER) swallows = true },
      ui_step: step,
      ui_remake: remake,
      ui_made_size: () => made.length,
      ui_made(to) { new Uint8Array(host.memory().buffer).set(made, to) },
      ui_notify(title, n, text, m) {
        const all = window.Notification
        if (!all || !window.isSecureContext || all.permission == "denied") return 0
        const name = host.text(title, n), body = host.text(text, m)
        // A phone has them only for what runs without a page.
        const show = () => { try { const one = new all(name, { body }); one.onclick = () => { window.focus(); one.close() }; return 1 } catch { return 0 } }
        if (all.permission == "granted") return show()
        Promise.resolve(all.requestPermission()).then(is => { if (is == "granted") show() }, () => {})
        return 1
      },
      ui_letters(percent) { wish = percent; size_letters() },
      ui_badge(n) {
        if (!navigator.setAppBadge) return 0
        const done = n ? navigator.setAppBadge(n) : navigator.clearAppBadge()
        done.catch(() => {})
        return 1
      },
      ui_ask(number, kind, ...parts) { const s = i => host.text(parts[2 * i], parts[2 * i + 1]); const all = [s(0), s(1), s(2), s(3)]; queueMicrotask(() => ask(number, kind, ...all)) },
    }
  }
}
