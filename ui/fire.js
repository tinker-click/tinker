// The thinking animation: a swirl of thin, glowing orange light trails, like a
// long-exposure photo of a spun sparkler. Runs only while #thinker is shown.
// `window.tkFire(host, canvas)` draws it on another canvas too, while `host` has
// the class "on" (the /files window, while it stores dropped files).
(function () {
  "use strict";
  var SIZE = 440;

  // Deterministic pseudo-random so the swirl looks the same every time.
  var seed = 7;
  function rnd() {
    seed = (seed * 16807) % 2147483647;
    return seed / 2147483647;
  }
  function between(a, b) { return a + (b - a) * rnd(); }

  var strands = [];
  for (var i = 0; i < 56; i++) {
    strands.push({
      r: between(0.38, 0.92),          // radius, fraction of half the canvas
      squash: between(0.8, 1),         // ellipse flattening
      tilt: between(0, Math.PI),
      speed: between(0.12, 0.55) * (rnd() < 0.8 ? 1 : -1),
      start: between(0, Math.PI * 2),
      span: between(1.4, 2.2) * Math.PI,
      amp: between(0.02, 0.13),        // how far the trail wanders in and out
      k: 2 + Math.floor(rnd() * 3),
      phase: between(0, Math.PI * 2),
      drift: between(0.2, 0.8),
      width: between(0.5, 1.5),
      mix: rnd(),                      // 0 = theme --fire, 1 = theme --fire-2
      alpha: between(0.3, 0.95),
    });
  }

  // Theme colours (--fire, --fire-2), re-read now and then so a theme switch shows.
  var base = [255, 122, 61], hot = [255, 192, 122];
  function rgb(hex, fallback) {
    var m = /^#?([0-9a-f]{6})$/i.exec((hex || "").trim());
    if (!m) return fallback;
    var n = parseInt(m[1], 16);
    return [n >> 16, (n >> 8) & 255, n & 255];
  }
  function readColors() {
    var cs = getComputedStyle(document.documentElement);
    base = rgb(cs.getPropertyValue("--fire"), base);
    hot = rgb(cs.getPropertyValue("--fire-2"), hot);
  }
  function tint(s, a) {
    var m = s.mix;
    return "rgba(" + Math.round(base[0] + (hot[0] - base[0]) * m) + "," +
      Math.round(base[1] + (hot[1] - base[1]) * m) + "," +
      Math.round(base[2] + (hot[2] - base[2]) * m) + "," + a.toFixed(3) + ")";
  }

  // With reduced motion the swirl is drawn once, standing still.
  function reduced() { return !!(window.tkThemes && window.tkThemes.reducedMotion()); }

  /** Draw the swirl on `canvas` while `host` has the class "on". */
  function burn(host, canvas) {
    var ctx = canvas.getContext("2d");
    var dpr = Math.min(window.devicePixelRatio || 1, 2);
    canvas.width = canvas.height = SIZE * dpr;
    ctx.scale(dpr, dpr);
    var raf = 0, frames = 0;
    var t0 = performance.now();

    function strand(s, t, half, pulse) {
      var chunks = 4, per = 18;
      var cosT = Math.cos(s.tilt), sinT = Math.sin(s.tilt);
      var head = s.start + s.speed * t;
      var prev = null;
      for (var c = 0; c < chunks; c++) {
        ctx.beginPath();
        var started = false;
        for (var j = 0; j <= per; j++) {
          var f = (c * per + j) / (chunks * per);
          var a = head - s.span * f; // the trail fades behind its head
          var r = s.r * (1 + 0.04 * pulse) * (1 + s.amp * Math.sin(s.k * a + s.phase + t * s.drift));
          var x = Math.cos(a) * r * half;
          var y = Math.sin(a) * r * s.squash * half;
          var px = half + x * cosT - y * sinT;
          var py = half + x * sinT + y * cosT;
          if (!started) { ctx.moveTo(px, py); started = true; } else ctx.lineTo(px, py);
        }
        var fade = 1 - c / chunks;
        ctx.strokeStyle = tint(s, Math.min(1, s.alpha * fade * fade * (0.8 + 0.2 * pulse)));
        ctx.lineWidth = s.width * (0.6 + 0.4 * fade) * (1 + 0.25 * pulse);
        ctx.stroke();
      }
    }

    function frame(now) {
      if (!host.isConnected) return void (raf = 0); // its window closed
      if (frames++ % 20 === 0) readColors();
      draw((now - t0) / 1000);
      raf = requestAnimationFrame(frame);
    }

    function draw(t) {
      var half = SIZE / 2;
      // A slow heartbeat, 0..1: the swirl breathes in size, brightness and glow.
      var pulse = 0.5 + 0.5 * Math.sin(t * 2.6);
      var glow = "rgba(" + base[0] + "," + base[1] + "," + base[2] + ",";
      ctx.clearRect(0, 0, SIZE, SIZE);
      ctx.globalCompositeOperation = "lighter";
      ctx.lineCap = "round";
      // the haze under the strands swells with the pulse
      var g = ctx.createRadialGradient(half, half, half * 0.3, half, half, half * (0.9 + 0.08 * pulse));
      g.addColorStop(0, glow + "0)");
      g.addColorStop(0.6, glow + (0.08 + 0.14 * pulse).toFixed(3) + ")");
      g.addColorStop(1, glow + "0)");
      ctx.shadowBlur = 0;
      ctx.fillStyle = g;
      ctx.fillRect(0, 0, SIZE, SIZE);
      ctx.shadowColor = glow + "0.9)";
      ctx.shadowBlur = 4 + 9 * pulse;
      for (var i = 0; i < strands.length; i++) strand(strands[i], t, half * 0.9, pulse);
    }

    function sync() {
      var on = host.isConnected && host.classList.contains("on");
      if (on && reduced()) {
        if (raf) { cancelAnimationFrame(raf); raf = 0; }
        readColors();
        draw(0.6);
      } else if (on && !raf) raf = requestAnimationFrame(frame);
      else if (!on && raf) { cancelAnimationFrame(raf); raf = 0; }
    }
    new MutationObserver(sync).observe(host, { attributes: true, attributeFilter: ["class"] });
    sync();
  }

  window.tkFire = burn;
  var thinker = document.getElementById("thinker");
  var canvas = document.getElementById("fire");
  if (thinker && canvas) burn(thinker, canvas);
})();
