// The orb in the intro: a ring of slow, wavy strands of light, each a comet that fades toward its tail.
// It eases toward wherever intro.js sends it. `band` 1 moves the strands out to circle just beyond a lens's edge;
// `scatter` 1 flings them apart.

const COUNT = 110; // strands
const SAMPLES = 36; // points along each strand
const CHUNK = 5; // points per stroke; each stroke gets its own alpha, so the tail can fade
const FOLLOW = 3.2; // how quickly it reaches its target, per second

const lerp = (a, b, k) => a + (b - a) * k;
const rand = (i, s) => {
  const v = Math.sin(i * 91.7 + s * 47.3) * 43758.5453;
  return v - Math.floor(v);
};
const rgb = (hex) => [1, 3, 5].map((i) => parseInt(hex.trim().slice(i, i + 2), 16));

const strands = Array.from({ length: COUNT }, (_, i) => {
  const bright = Math.pow(rand(i, 1), 2.4); // most faint, a few bright
  return {
    ring: 0.42 + rand(i, 2) * 0.56,
    orbit: 1.04 + Math.pow(rand(i, 3), 1.5) * 0.2,
    start: rand(i, 4) * Math.PI * 2,
    length: 1 + rand(i, 5) * 2.2,
    drift: 0.25 + rand(i, 6) * 0.4,
    wave: 0.02 + rand(i, 7) * 0.05,
    waves: 2 + Math.floor(rand(i, 8) * 3),
    phase: rand(i, 9) * Math.PI * 2,
    squash: 0.8 + rand(i, 10) * 0.2,
    alpha: 0.08 + bright * 0.82,
    width: 0.6 + bright * 0.9,
    fling: 1.5 + rand(i, 11) * 3,
  };
});

/** Draws on `canvas` until stopped. `host` holds the colour tokens. With `moving` false it draws only when asked to. */
export function startOrb(canvas, host, moving) {
  const ctx = canvas.getContext("2d");
  const now = { x: 0, y: 0, R: 80, band: 0, scatter: 0, alpha: 0, color: [0, 0, 0] };
  const target = { ...now };
  const xs = new Float32Array(SAMPLES);
  const ys = new Float32Array(SAMPLES);
  const token = (name) => rgb(getComputedStyle(host).getPropertyValue(name));
  let time = 0;
  let last = performance.now();
  let raf = 0;

  function draw() {
    const dpr = window.devicePixelRatio || 1;
    const w = Math.round(canvas.clientWidth * dpr);
    const h = Math.round(canvas.clientHeight * dpr);
    if (canvas.width !== w || canvas.height !== h) {
      canvas.width = w;
      canvas.height = h;
    }
    // Positions are on the screen; the canvas may be inside the demo's panel.
    const box = canvas.getBoundingClientRect();
    ctx.setTransform(dpr, 0, 0, dpr, -box.left * dpr, -box.top * dpr);
    ctx.clearRect(box.left, box.top, canvas.clientWidth, canvas.clientHeight);
    if (now.alpha < 0.01) return;
    ctx.strokeStyle = `rgb(${now.color.map(Math.round).join(",")})`;
    ctx.lineCap = "round";
    strands.forEach((s) => {
      const r0 = lerp(s.ring, s.orbit, now.band) * (1 + now.scatter * s.fling);
      const squash = lerp(s.squash, 1, now.band);
      for (let i = 0; i < SAMPLES; i++) {
        const th = s.start + s.drift * time + (i / (SAMPLES - 1)) * s.length;
        const r = r0 + s.wave * Math.sin(s.waves * th + s.phase + time * 0.3);
        xs[i] = now.x + Math.cos(th) * r * now.R;
        ys[i] = now.y + Math.sin(th) * r * now.R * squash;
      }
      ctx.lineWidth = s.width;
      for (let i = 0; i < SAMPLES - 1; i += CHUNK) {
        ctx.globalAlpha = s.alpha * now.alpha * Math.pow((i + CHUNK) / SAMPLES, 1.7);
        ctx.beginPath();
        ctx.moveTo(xs[i], ys[i]);
        for (let j = i + 1; j <= Math.min(i + CHUNK, SAMPLES - 1); j++) ctx.lineTo(xs[j], ys[j]);
        ctx.stroke();
      }
    });
  }

  function tick(t) {
    raf = requestAnimationFrame(tick);
    const dt = Math.min((t - last) / 1000, 0.1);
    last = t;
    time += dt;
    const k = 1 - Math.exp(-dt * FOLLOW);
    for (const key of ["x", "y", "R", "band", "scatter", "alpha"]) now[key] = lerp(now[key], target[key], k);
    now.color = now.color.map((c, i) => lerp(c, target.color[i], k));
    draw();
  }

  now.color = target.color = token("--ink");
  if (moving) raf = requestAnimationFrame(tick);

  return {
    /** Where to go; `jump` is there at once. */
    set(values, jump = false) {
      Object.assign(target, values);
      if (jump) Object.assign(now, values);
    },
    tint(name) {
      target.color = token(name);
    },
    /** One picture now, for reduced motion. */
    frame() {
      if (moving) return;
      now.color = target.color;
      time = 8;
      draw();
    },
    stop: () => cancelAnimationFrame(raf),
  };
}
