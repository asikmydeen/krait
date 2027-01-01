// Project a turning torus and highlight a surface constraint as it crosses the front.
export function drawProofField(canvas) {
  const context = canvas.getContext('2d');
  if (!context) return;
  const reduced = matchMedia('(prefers-reduced-motion: reduce)');
  const points = [];
  const rings = 36;
  const slices = 96;
  for (let ring = 0; ring < rings; ring += 1) {
    const v = (ring * Math.PI * 2) / rings;
    for (let slice = 0; slice < slices; slice += 1) {
      const u = (slice * Math.PI * 2) / slices;
      const radius = 1 + 0.395 * Math.cos(v);
      points.push({
        x: radius * Math.cos(u),
        y: radius * Math.sin(u),
        z: 0.395 * Math.sin(v),
        ring,
        slice,
      });
    }
  }

  let width = 0;
  let height = 0;
  let ratio = 1;
  let frame = 0;
  let visible = true;
  let pointerX = 0;
  let pointerY = 0;
  let tiltX = 0;
  let tiltY = 0;
  let last = -Infinity;
  const pause = document.getElementById('motion-toggle');
  let paused = false;
  const colors = ['#2c392a', '#3c5034', '#576844', '#798c52', '#a4bb61', '#c8e571', '#e6ff8e'];

  function paint(timestamp) {
    context.setTransform(ratio, 0, 0, ratio, 0, 0);
    context.clearRect(0, 0, width, height);
    tiltX += (pointerX - tiltX) * 0.07;
    tiltY += (pointerY - tiltY) * 0.07;
    const time = reduced.matches || paused ? 0 : timestamp / 1000;
    const angleX = 1.05 + Math.sin(time * 0.27) * 0.13 + tiltY * 0.15;
    const angleY = -0.19 + Math.cos(time * 0.31) * 0.16 + tiltX * 0.17;
    const cosX = Math.cos(angleX);
    const sinX = Math.sin(angleX);
    const cosY = Math.cos(angleY);
    const sinY = Math.sin(angleY);
    const scale = Math.min(width * 0.29, height * 0.339);
    const groups = colors.map(() => []);
    const accent = [];
    for (const { x, y, z, ring, slice } of points) {
      const transformedY = y * cosX - z * sinX;
      const depth = x * -sinY + (y * sinX + z * cosX) * cosY;
      const transformedX = x * cosY + (y * sinX + z * cosX) * sinY;
      const perspective = 3.95 / (4.14 - depth);
      const px = width * 0.51 + transformedX * scale * perspective;
      const py = height * 0.49 + transformedY * scale * perspective - transformedX * scale * 0.23;
      const intensity = Math.min(6, Math.max(0, Math.floor((depth + 1.21) * 2.75)));
      const point = {
        px,
        py,
        size: Math.max(1, (1.08 + intensity * 0.115) * (scale / 140) + 0.27),
      };
      groups[intensity].push(point);
      if ((ring === 8 || ring === 9) && (slice + Math.floor(time * 5)) % slices < 34 && depth > 0.1)
        accent.push(point);
    }
    groups.forEach((group, level) => {
      context.fillStyle = colors[level];
      for (const { px, py, size } of group) context.fillRect(px, py, size, size);
    });
    context.fillStyle = '#edfca9';
    context.shadowBlur = 9;
    context.shadowColor = '#dfff87';
    for (const { px, py, size } of accent) context.fillRect(px, py, size + 0.7, size + 0.7);
    context.shadowBlur = 0;
  }

  function animate(time) {
    frame = 0;
    if (!visible || reduced.matches || paused || document.hidden) return;
    if (time - last > 29) {
      paint(time);
      last = time;
    }
    frame = requestAnimationFrame(animate);
  }

  function restart() {
    if (frame) cancelAnimationFrame(frame);
    frame = 0;
    paint(performance.now());
    if (visible && !reduced.matches && !paused && !document.hidden)
      frame = requestAnimationFrame(animate);
  }

  function resize() {
    width = canvas.clientWidth;
    height = canvas.clientHeight;
    ratio = Math.min(window.devicePixelRatio || 1, 1.8);
    canvas.width = Math.round(width * ratio);
    canvas.height = Math.round(height * ratio);
    restart();
  }

  const stage = canvas.parentElement;
  stage.addEventListener('pointermove', (event) => {
    const bounds = stage.getBoundingClientRect();
    pointerX = (event.clientX - bounds.left) / bounds.width - 0.5;
    pointerY = (event.clientY - bounds.top) / bounds.height - 0.5;
  });
  stage.addEventListener('pointerleave', () => {
    pointerX = 0;
    pointerY = 0;
  });
  const intersection = new IntersectionObserver((entries) => {
    visible = entries[0].isIntersecting;
    restart();
  });
  intersection.observe(canvas);
  const observer = new ResizeObserver(resize);
  observer.observe(canvas);
  pause.hidden = reduced.matches;
  pause.addEventListener('click', () => {
    paused = !paused;
    pause.textContent = paused ? 'Play motion' : 'Pause motion';
    restart();
  });
  reduced.addEventListener('change', () => {
    pause.hidden = reduced.matches;
    restart();
  });
  document.addEventListener('visibilitychange', restart);
  resize();
}
