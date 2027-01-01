// What a program draws in a `canvas`, in a page that has one. `std/ui/canvas.snru` says it in numbers, and this goes through them, as
// `runtime/window/canvas.c` does in a window. They are kept, since a `<canvas>` is empty again when it gets another size.

// How many numbers belong to each call.
const COUNTS = [0, 5, 6, 4, 6, 2, 2, 2, 6, 0, 1, 2, 4, 2, 1, 1, 5, 0, 0, 2, 1, 2, 6, 5, 3]

/** Gives `make`, for an element that is new, and `draw`, for one whose drawing is. `sized` gets an element and its size. */
export function drawing(sized) {
  const all = new Set()
  // The browser says the size before it shows the page, so nobody sees a wrong one.
  const eyes = new ResizeObserver(list => {
    for (const { target, contentRect: r, devicePixelContentBoxSize: own } of list) {
      const el = target.parentNode, old = el.$room
      // One that is gone has no size any more, which is said here too.
      if (!el.isConnected) { all.delete(el); eyes.unobserve(target); continue }
      el.$room = [r.width, r.height]
      fit(el, own && own[0])
      if (!old || old[0] != r.width || old[1] != r.height) sized(el, el.$room)
    }
  })
  // As many pixels as the screen has there. The browser knows it best, but not while its tools show another density.
  function fit(el, own) {
    const c = el.$canvas, size = el.$room.map(x => x * devicePixelRatio)
    const is = own && Math.abs(own.inlineSize - size[0]) < 1 && Math.abs(own.blockSize - size[1]) < 1
    const w = is ? own.inlineSize : Math.round(size[0]), h = is ? own.blockSize : Math.round(size[1])
    if (c.width == w && c.height == h) return
    c.width = w
    c.height = h
    paint(el)
  }
  // The window can go to a screen with another density, and the user can zoom.
  function watch() {
    matchMedia(`(resolution: ${devicePixelRatio}dppx)`).addEventListener("change", () => {
      for (const el of all) if (el.$room) fit(el)
      watch()
    }, { once: true })
  }
  watch()
  // A font of the program can come later than the first drawing.
  document.fonts.addEventListener("loadingdone", () => { for (const el of all) if (el.$texts.length) paint(el) })

  function make(el) {
    const c = document.createElement("canvas")
    el.append(el.$canvas = c)
    el.$calls = el.$texts = []
    all.add(el)
    try { eyes.observe(c, { box: "device-pixel-content-box" }) } catch { eyes.observe(c) }
  }

  const css = n => "#" + n.toString(16).padStart(8, "0")

  // A gradient of CSS mixes colors by how much of each one sees, and that of a `<canvas>` does not. Between two that differ in
  // that it gets more stops.
  function fill(gradient, stops) {
    const part = c => [c / 16777216 & 255, c >>> 16 & 255, c >>> 8 & 255, c & 255]
    stops.forEach(([at, c], i) => {
      gradient.addColorStop(at, css(c))
      const next = stops[i + 1]
      if (!next || (c & 255) == (next[1] & 255) || next[0] == at) return
      const a = part(c), b = part(next[1])
      for (let k = 1; k < 16; k++) {
        const t = k / 16, x = a[3] * (1 - t), y = b[3] * t
        gradient.addColorStop(at + (next[0] - at) * t, `rgb(${[0, 1, 2].map(j => (a[j] * x + b[j] * y) / (x + y)).join(" ")} / ${(x + y) / 255})`)
      }
    })
    return gradient
  }

  function paint(el) {
    const g = el.$canvas.getContext("2d"), v = el.$calls, gradients = []
    g.reset()
    g.scale(devicePixelRatio, devicePixelRatio)
    let path = new Path2D(), at = 0, style = null, size = 0, weight = 0, saves = []
    // The font of the element is only looked for when there is a text.
    const font = () => {
      if (!style) { style = getComputedStyle(el); size = size || parseFloat(style.fontSize); weight = weight || style.fontWeight; g.letterSpacing = style.letterSpacing == "normal" ? "0px" : style.letterSpacing }
      g.font = `${style.fontStyle} ${weight} ${size}px ${style.fontFamily}`
    }
    const paintOf = n => {
      if (n >= 0) return css(n)
      const one = gradients[-n - 1]
      if (!one.made) { const p = one.places; one.made = fill(one.isRadial ? g.createRadialGradient(p[0], p[1], 0, p[0], p[1], Math.max(p[2], 0)) : g.createLinearGradient(...p), one.stops) }
      return one.made
    }
    const calls = [null,
      (x, y, w, h, c) => { g.fillStyle = paintOf(c); g.fillRect(x, y, w, h) },
      (x, y, w, h, r, c) => { g.fillStyle = paintOf(c); g.beginPath(); g.roundRect(x, y, w, h, Math.max(r, 0)); g.fill() },
      (x, y, r, c) => { if (r <= 0) return; g.fillStyle = paintOf(c); g.beginPath(); g.arc(x, y, r, 0, 7); g.fill() },
      (x, y, x1, y1, w, c) => { if (w <= 0) return; g.strokeStyle = paintOf(c); g.lineWidth = w; g.beginPath(); g.moveTo(x, y); g.lineTo(x1, y1); g.stroke() },
      (x, y) => { path = new Path2D(); path.moveTo(x, y) },
      (x, y) => path.moveTo(x, y),
      (x, y) => path.lineTo(x, y),
      (...p) => path.bezierCurveTo(...p),
      () => path.closePath(),
      c => { g.fillStyle = paintOf(c); g.fill(path) },
      (w, c) => { if (w <= 0) return; g.strokeStyle = paintOf(c); g.lineWidth = w; g.stroke(path) },
      (i, x, y, c) => { font(); g.fillStyle = css(c); g.fillText(el.$texts[i].replace(/[ \t\r\n]+/g, " ").trim(), x, y) },
      (s, w) => { size = s; weight = w },
      a => { g.textAlign = ["", "left", "center", "right"][a] },
      on => { g.lineCap = on ? "round" : "butt"; g.lineJoin = on ? "round" : "miter" },
      (x, y, w, h, r) => { g.beginPath(); g.roundRect(x, y, w, h, Math.max(r, 0)); g.clip() },
      () => { saves.push([size, weight]); g.save() },
      () => { [size, weight] = saves.pop(); g.restore() },
      (x, y) => g.translate(x, y),
      d => g.rotate(d * Math.PI / 180),
      (x, y) => g.scale(x, y),
      (...p) => gradients.push({ places: p.slice(0, 4), stops: [[0, p[4]], [1, p[5]]] }),
      (...p) => gradients.push({ isRadial: true, places: p.slice(0, 3), stops: [[0, p[3]], [1, p[4]]] }),
      (n, t, c) => {
        const one = gradients[-n - 1], place = Math.min(Math.max(t, 0), 1)
        let i = one.stops.length
        while (i && one.stops[i - 1][0] > place) i--
        one.stops.splice(i, 0, [place, c])
        one.made = null
      },
    ]
    while (at < v.length) {
      const what = v[at++], own = v.slice(at, at += COUNTS[what])
      if (what > 21 || own.every(Number.isFinite)) calls[what](...own)
    }
  }

  return { make, draw(el, calls, texts) { el.$calls = calls; el.$texts = texts; if (el.$room) paint(el) } }
}
