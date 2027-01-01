// `slider`, `progress`, `tabs`, `tab` and the words of a `tip` in a page. Only a program that has one of them gets this file: `web_ui.js` calls
// what `controls` gives. Which numbers a slider can have, and where its parts are, is in `std/ui/gauge.snru` too, what the keys do with a `tab` in `std/ui/tabs.snru`,
// and where a `tip` goes in `std/ui/tip.snru`.

/** `send`, `owner` and `dirty` are those of `page` in `web_ui.js`. */
export function controls(send, owner, dirty) {
  const doc = document, SLIDER = 24, PROGRESS = 25, TABS = 26, TAB = 27, SELECT = 15, DIALOG = 20
  const SLID = 18
  const numbers = new Float64Array(4), halves = new Int32Array(numbers.buffer)

  // ---- What is higher than wide goes up, and tabs below each other have other keys.
  const sizes = new ResizeObserver(all => {
    for (const { target: el, contentRect: r } of all) {
      if (el.$k == TABS) { el.setAttribute("aria-orientation", isColumn(el) ? "vertical" : "horizontal"); continue }
      el.$up = r.height > r.width
      el.classList.toggle("zv", el.$up)
      if (el.$i) el.$i.setAttribute("aria-orientation", el.$up ? "vertical" : "horizontal")
    }
  })

  function make(el) {
    const kind = el.$k
    if (kind == SLIDER || kind == PROGRESS) {
      for (let i = 1; i < (kind == SLIDER ? 4 : 3); i++) { const part = doc.createElement("i"); part.className = "z" + i; el.append(part) }
      if (kind == PROGRESS) el.setAttribute("role", "progressbar")
      else {
        el.append(el.$i = doc.createElement("input"))
        el.$i.type = "range"
        el.$i.className = "z0"
      }
      sizes.observe(el)
    }
    if (kind == TABS) { el.setAttribute("role", "tablist"); sizes.observe(el) }
    if (kind == TAB) { el.type = "button"; el.setAttribute("role", "tab"); el.setAttribute("aria-selected", "false") }
  }

  // How it starts, before the classes of the program.
  function base(el, isBare) {
    const kind = el.$k
    if (kind == TABS) return "r"
    if (kind == TAB) return isBare ? "t" : ""
    return "z" + (kind == PROGRESS ? " zp" : "") + (el.$up ? " zv" : "") + (el.$busy ? " zb" : "")
  }

  // The numbers of a slider or progress: whether it is busy, and then four with 64 bits.
  function range(el, words, i) {
    halves.set(words.subarray(i + 1, i + 9))
    const [now, least, most, step] = numbers, input = el.$i
    if (input) {
      input.min = least
      input.max = most
      input.step = step > 0 ? step : "any"
      if (+input.value != now) input.value = now
    } else {
      el.$busy = words[i] == 1
      el.classList.toggle("zb", el.$busy)
      for (const [name, x] of [["now", now], ["min", least], ["max", most]]) if (el.$busy) el.removeAttribute("aria-value" + name); else el.setAttribute("aria-value" + name, x)
    }
    el.$least = least
    el.$most = most
    fill(el, now)
    return i + 9
  }
  const fill = (el, now) => el.style.setProperty("--v", (now - el.$least) / (el.$most - el.$least) || 0)

  // The user has a slider somewhere else, or lets go of it.
  let held = null
  function slid(el, isEnd) {
    if (isEnd && el != held) return
    held = isEnd ? null : el
    const now = +el.$i.value
    fill(el, now)
    send(SLID, el, [now, isEnd ? 1 : 0])
  }
  for (const [name, isEnd] of [["input", false], ["change", true]]) doc.addEventListener(name, e => { const el = e.target.parentNode; if (el && el.$i == e.target && e.target.className == "z0") slid(el, isEnd) })
  // No browser says `change` when the program has put it back to where it was.
  for (const name of ["pointerup", "pointercancel", "keyup"]) doc.addEventListener(name, () => { if (held) setTimeout(() => { if (held) slid(held, true) }) })

  // Returns whether the name is said.
  function name(el, s) {
    const at = el.$k == SLIDER ? el.$i : el.$k == PROGRESS || el.$k == TABS ? el : null
    if (at) at.setAttribute("aria-label", s)
    return !!at
  }

  function state(el, isChecked, isDisabled) {
    if (el.$i) { el.$i.disabled = isDisabled; if (isDisabled) slid(el, true) }
    if (el.$k == TAB) el.setAttribute("aria-selected", isChecked)
  }

  // ---- Tabs. The Tab key stops at one of them.
  const isColumn = el => getComputedStyle(el).flexDirection.startsWith("column")
  const listOf = el => el.closest("[role=tablist]")
  function tabsIn(list) {
    const all = []
    const look = el => {
      for (const c of el.children) {
        if (c.$k == TABS || c.$k == DIALOG || c.hasAttribute("hidden") || getComputedStyle(c).display == "none") continue
        if (c.$k == TAB) { if (!c.disabled) all.push(c) } else if (!(c.$k > 4 && c.$k < 8 || c.$k > 13 && c.$k <= SELECT || c.$k == SLIDER)) look(c)
      }
    }
    look(list)
    return all
  }
  function settle(el) {
    const list = listOf(el)
    if (list) stop(list, doc.activeElement)
  }
  function stop(list, focused) {
    const all = tabsIn(list), one = all.includes(focused) ? focused : all.find(t => t.getAttribute("aria-selected") == "true") || all[0]
    for (const t of list.querySelectorAll("[role=tab]")) if (listOf(t) == list) t.tabIndex = t == one ? 0 : -1
  }
  doc.addEventListener("focusin", e => { if (e.target.$k == TAB) stop(listOf(e.target), e.target) })
  doc.addEventListener("focusout", e => { if (e.target.$k == TAB) stop(listOf(e.target), e.relatedTarget) })

  // Returns whether a key is for the element itself. `code` is that of `KEYS`.
  function key(e, el, code, mods) {
    if (el.$k == SLIDER) {
      if (mods > 1 || code < 6 || code > 13) return false
      // Browsers do not agree about these two when it goes up.
      if (code == 10 || code == 11) { e.preventDefault(); const was = el.$i.value; el.$i.value = code == 10 ? el.$least : el.$most; if (el.$i.value != was) { slid(el, false); slid(el, true) } }
      return true
    }
    if (el.$k != TAB) return false
    if (mods < 2 && (code == 1 || e.key == " ")) return true
    if (mods || code < 6 || code > 11) return false
    const list = listOf(el), all = tabsIn(list), at = all.indexOf(el)
    if (at < 0 || code < 10 && (code < 8) != isColumn(list)) return false
    const next = code == 10 ? all[0] : code == 11 ? all[all.length - 1] : all[(at + (code == 6 || code == 8 ? all.length - 1 : 1)) % all.length]
    e.preventDefault()
    if (next != el) { next.focus(); next.click() }
    return true
  }

  // ---- The words about an element: whose they are, whether the user has done something since, and what shows them.
  let tipOf = null, isOver = false, box = null, timer = 0, place = null, isByKey = false
  const DELAY = 600, GAP = 6, EDGE = 4

  function tip(el, s) {
    el.$tip = s
    const at = el.$i || el
    if (s) at.setAttribute("aria-description", s); else at.removeAttribute("aria-description")
  }
  function hide() {
    clearTimeout(timer)
    if (box) box.remove()
    box = null
  }
  // They come back once the pointer or the focus has been at another element.
  function end() { hide(); isOver = true }
  // `at` is where the pointer is, or null when the keyboard brought the focus there.
  function mind(el, at) {
    if (el != tipOf) { hide(); tipOf = el; isOver = false } else if (box || isOver) return
    clearTimeout(timer)
    if (!el) return
    place = at
    timer = setTimeout(show, DELAY)
  }
  function show() {
    if (!tipOf.isConnected || !tipOf.$tip) return
    hide()
    box = doc.createElement("div")
    box.className = "y"
    box.setAttribute("role", "tooltip")
    box.popover = "manual"
    box.textContent = tipOf.$tip
    doc.body.append(box)
    box.showPopover()
    const e = tipOf.getBoundingClientRect(), { width: w, height: h } = box.getBoundingClientRect(), [x, y] = place || [-1, -1]
    const above = e.top - GAP - h
    let top = e.bottom + GAP
    if (top + h > innerHeight - EDGE) top = above >= EDGE || y < 0 ? above : y + 3 * GAP + h > innerHeight - EDGE ? y - GAP - h : y + 3 * GAP
    const within = (a, size, whole) => Math.floor(Math.max(Math.min(a, whole - EDGE - size), EDGE)) + "px"
    box.style.left = within((x < 0 ? (e.left + e.right) / 2 : x) - w / 2, w, innerWidth)
    box.style.top = within(top, h, innerHeight)
  }
  function point(e) {
    if (e.pointerType == "touch" || e.buttons) return
    isByKey = false
    let t = owner(e.target)
    while (t && !t.$tip) t = t.$k == DIALOG ? null : owner(t.parentNode)
    mind(t, [e.clientX, e.clientY])
  }
  for (const name of ["pointerover", "pointermove"]) doc.addEventListener(name, point)
  doc.addEventListener("pointerout", e => { if (!e.relatedTarget && !isByKey) mind(null) })
  for (const name of ["pointerdown", "wheel"]) doc.addEventListener(name, end, { capture: true, passive: true })
  doc.addEventListener("keydown", () => { isByKey = true; end() }, true)
  doc.addEventListener("focusin", e => { if (!isByKey) return; const t = owner(e.target); mind(t && t.$tip && e.target.matches(":focus-visible") ? t : null) })
  addEventListener("blur", () => mind(null))
  // The page is as the program wants it.
  function after() {
    if (!box) return
    if (!tipOf.isConnected || !tipOf.$tip) mind(null); else if (box.textContent != tipOf.$tip) show()
  }

  return { make, base, range, name, state, settle, key, tip, after, changed: el => { if (el.$k == TAB || listOf(el)) dirty.add(el) } }
}
