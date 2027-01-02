// The picture plots exactly the result of clamp(x, 0, 100), including both plateaus.
export function drawProofField(canvas, trace) {
  const ctx = canvas.getContext('2d');
  if (!ctx) return;
  const reduced = matchMedia('(prefers-reduced-motion: reduce)');
  const slider = document.getElementById('trace-slider');
  const pause = document.getElementById('motion-toggle');
  const inputLabel = document.getElementById('trace-x');
  const resultLabel = document.getElementById('trace-y');
  const ruleLabel = document.getElementById('trace-rule');
  const caption = canvas.parentElement.querySelector('figcaption');
  const explanation = caption.textContent.trim().replace(/\s+/g, ' ');
  let width;
  let height;
  let ratio;
  let frame = 0;
  let visible = true;
  let paused = false;
  let start = 0;
  let input = 120;
  let last = 0;
  const cobalt = '#243bb9';
  const ink = '#211e24';
  const hairline = '#d3c5b4';
  const highlight = '#f2c6a9';

  function segment(x1, y1, x2, y2) {
    ctx.beginPath();
    ctx.moveTo(x1, y1);
    ctx.lineTo(x2, y2);
    ctx.stroke();
  }

  function paint() {
    const state = trace(input + 30) >>> 0;
    const result = state & 255;
    const rule = state >>> 8;
    const margin = { left: 42, top: 19, right: 16, bottom: 30 };
    const areaWidth = width - margin.left - margin.right;
    const areaHeight = height - margin.top - margin.bottom;
    const x = (value) => margin.left + ((value + 30) / 160) * areaWidth;
    const y = (value) => margin.top + ((112 - value) / 124) * areaHeight;
    ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
    ctx.clearRect(0, 0, width, height);
    ctx.font = '10px "IBM Plex Mono", monospace';
    ctx.lineWidth = 1;
    ctx.fillStyle = '#e9ecfb';
    ctx.fillRect(x(0), y(100), x(100) - x(0), y(0) - y(100));
    const upper = rule === 2;
    const lower = rule === 1;
    if (upper || lower) {
      const left = upper ? 100 : -30;
      const right = upper ? 130 : 0;
      ctx.fillStyle = highlight;
      ctx.globalAlpha = 0.36;
      ctx.fillRect(x(left), y(112), x(right) - x(left), areaHeight);
      ctx.globalAlpha = 1;
    }
    ctx.strokeStyle = hairline;
    ctx.fillStyle = '#645653';
    ctx.textAlign = 'right';
    ctx.textBaseline = 'middle';
    for (const tick of [0, 25, 50, 75, 100]) {
      segment(x(-30), y(tick), x(130), y(tick));
      ctx.fillText(String(tick), x(-30) - 7, y(tick));
    }
    ctx.textAlign = 'center';
    ctx.textBaseline = 'top';
    for (const tick of [-25, 0, 25, 50, 75, 100, 125]) {
      segment(x(tick), y(112), x(tick), y(-12));
      ctx.fillText(String(tick), x(tick), y(-12) + 7);
    }
    ctx.strokeStyle = '#a49183';
    ctx.setLineDash([4, 4]);
    segment(x(-12), y(-12), x(112), y(112));
    ctx.strokeStyle = '#826c6a';
    segment(x(input), y(result), x(input), y(-12));
    segment(x(-30), y(result), x(input), y(result));
    ctx.setLineDash([]);
    ctx.strokeStyle = cobalt;
    ctx.lineWidth = 2.6;
    ctx.beginPath();
    ctx.moveTo(x(-30), y(0));
    ctx.lineTo(x(0), y(0));
    ctx.lineTo(x(100), y(100));
    ctx.lineTo(x(130), y(100));
    ctx.stroke();
    ctx.fillStyle = upper || lower ? '#aa432b' : cobalt;
    ctx.beginPath();
    ctx.arc(x(input), y(result), 6, 0, Math.PI * 2);
    ctx.fill();
    ctx.strokeStyle = '#fcf4e7';
    ctx.lineWidth = 2;
    ctx.stroke();
    ctx.fillStyle = ink;
    ctx.textAlign = 'left';
    ctx.fillText('result', x(-30), 3);
    ctx.textAlign = 'right';
    ctx.fillText('input', x(130), height - 13);
    inputLabel.textContent = String(input);
    resultLabel.textContent = String(result);
    ruleLabel.textContent = upper ? 'Upper bound' : lower ? 'Lower bound' : 'In range';
    slider.value = String(input);
    slider.setAttribute('aria-valuetext', `Input ${input}, result ${result}`);
  }

  function tick(now) {
    frame = 0;
    if (!visible || paused || reduced.matches || document.hidden) return;
    if (!start) start = now - 1800 * Math.acos((input - 50) / 80);
    if (now - last > 45) {
      input = Math.round(50 + 80 * Math.cos((now - start) / 1800));
      paint();
      last = now;
    }
    frame = requestAnimationFrame(tick);
  }

  function refresh() {
    if (frame) cancelAnimationFrame(frame);
    frame = 0;
    paint();
    if (visible && !paused && !reduced.matches && !document.hidden) {
      frame = requestAnimationFrame(tick);
    }
  }

  function resize() {
    width = canvas.clientWidth;
    height = canvas.clientHeight;
    ratio = Math.min(devicePixelRatio || 1, 2);
    canvas.width = Math.round(width * ratio);
    canvas.height = Math.round(height * ratio);
    refresh();
  }

  function manual() {
    paused = true;
    input = Number(slider.value);
    pause.textContent = 'Play';
    refresh();
    caption.textContent = `With bounds of 0 and 100, clamp(${input}) returns ${resultLabel.textContent}.`;
  }

  slider.addEventListener('focus', manual);
  slider.addEventListener('input', manual);
  pause.addEventListener('click', () => {
    if (!paused) manual();
    else {
      paused = false;
      start = 0;
      pause.textContent = 'Pause';
      caption.textContent = explanation;
      refresh();
    }
  });
  const intersection = new IntersectionObserver(([entry]) => {
    visible = entry.isIntersecting;
    start = 0;
    refresh();
  });
  intersection.observe(canvas);
  new ResizeObserver(resize).observe(canvas);
  reduced.addEventListener('change', () => {
    pause.hidden = reduced.matches;
    refresh();
  });
  document.addEventListener('visibilitychange', refresh);
  document.getElementById('trace-controls').hidden = false;
  pause.hidden = reduced.matches;
  resize();
}
