"use strict";
// Distance runs from the lower trailing edge around the left shoulder to the upper tip.
const edgeStops = [
  [-0.5, [39, 99, 238]],
  [-0.13, [80, 156, 255]],
  [-0.065, [164, 102, 191]],
  [-0.019, [248, 137, 66]],
  [0.035, [232, 207, 77]],
  [0.19, [111, 211, 111]],
  [0.39, [62, 199, 185]],
  [0.64, [75, 168, 237]],
  [1.1, [63, 117, 222]],
];
function edgeColor(t) {
  const i = edgeStops.findIndex((stop) => stop[0] >= t);
  if (i <= 0) return (i === 0 ? edgeStops[0] : edgeStops.at(-1))[1];
  const [a, left] = edgeStops[i - 1],
    [b, right] = edgeStops[i];
  return left.map((v, j) =>
    Math.round(v + ((right[j] - v) * (t - a)) / (b - a)),
  );
}
class ComposerMotion {
  constructor() {
    this.form = id("compose");
    this.canvas = id("edge-light");
    this.wave = id("voice-wave");
    this.ribbons = [];
    this.pad = 26;
    this.history = Array(35).fill(0);
    this.reduced = matchMedia("(prefers-reduced-motion: reduce)");
    this.listening = false;
    this.frame = 0;
    this.last = 0;
    this.until = 0;
    this.form.addEventListener("focusin", () => this.activate());
    new ResizeObserver(() => {
      this.measure();
      this.activate();
    }).observe(this.form);
    new MutationObserver(() => this.activate()).observe(id("app"), {
      attributes: true,
      attributeFilter: ["class"],
    });
    new MutationObserver(() => this.activate()).observe(
      document.documentElement,
      { attributes: true, attributeFilter: ["data-motion", "data-theme"] },
    );
    this.reduced.addEventListener("change", () => this.activate());
    document.addEventListener("visibilitychange", () => this.activate());
  }
  measure() {
    const { width: w, height: h } = this.form.getBoundingClientRect(),
      p = this.pad;
    const r = Math.min(
      h / 2,
      parseFloat(getComputedStyle(this.form).borderRadius) || 30,
    );
    const ratio = Math.min(devicePixelRatio, 1.5);
    if (!w || !h || (w === this.w && h === this.h && ratio === this.ratio))
      return;
    this.ratio = ratio;
    this.w = w;
    this.h = h;
    const width = (this.canvas.width = Math.ceil((w + 2 * p) * ratio));
    const height = (this.canvas.height = Math.ceil((h + 2 * p) * ratio));
    const tables = [-0.055, 0, 0.055].map((shift) =>
      Array.from({ length: 1025 }, (_, i) => {
        const t = (i / 1024) * 1.5 - 0.4;
        const strength = Math.max(
          0,
          t < 0 ? 1 + t / (0.23 + shift) : 1 - (t / (1.06 + shift * 0.5)) ** 4,
        );
        const shoulder = Math.exp(-(((t - 0.09 - shift) / 0.3) ** 2));
        return {
          rgb: edgeColor(t - shift),
          strength,
          soft: 2.6 + 8.5 * shoulder,
          core: 0.65 + 0.75 * shoulder,
        };
      }),
    );
    this.ribbons = tables.map(() => {
      const c = document.createElement("canvas");
      c.width = width;
      c.height = height;
      return c;
    });
    const contexts = this.ribbons.map((c) => c.getContext("2d"));
    const images = contexts.map((ctx) => ctx.createImageData(width, height));
    const straight = Math.max(0, h / 2 - r);
    // Rasterize the rounded edge once per size. The signed distance keeps the glow
    // continuous around the shoulder and gives the inner and outer falloffs different widths.
    for (let row = 0; row < height; row++) {
      const y = (row + 0.5) / ratio - p;
      for (let col = 0; col < width; col++) {
        const x = (col + 0.5) / ratio - p;
        const qx = Math.abs(x - w / 2) - (w / 2 - r);
        const qy = Math.abs(y - h / 2) - (h / 2 - r);
        const d =
          Math.hypot(Math.max(qx, 0), Math.max(qy, 0)) +
          Math.min(Math.max(qx, qy), 0) -
          r;
        if (d > p || d < -14) continue;
        const top = y <= h / 2,
          dy = top ? r - y : y - (h - r);
        let along;
        if (x < r)
          along =
            dy > 0 ? straight + r * Math.atan2(dy, r - x) : Math.abs(y - h / 2);
        else {
          along = straight + (r * Math.PI) / 2 + Math.min(x - r, w - 2 * r);
          if (x > w - r) along += r * Math.atan2(x - (w - r), Math.max(0, dy));
        }
        const t = (along * (top ? 1 : -1)) / w;
        if (t < -0.3 || t > 1.09) continue;
        const index = Math.max(
          0,
          Math.min(1024, Math.round(((t + 0.4) * 1024) / 1.5)),
        );
        const pos = 4 * (row * width + col);
        for (let k = 0; k < images.length; k++) {
          const { rgb, strength, soft, core } = tables[k][index];
          const inside = d < 0 ? d * 1.65 : d;
          const alpha =
            strength *
            (0.61 * Math.exp(-0.5 * (d / core) ** 2) +
              0.51 * Math.exp(-0.5 * (inside / soft) ** 2));
          const pixels = images[k].data;
          pixels[pos] = rgb[0];
          pixels[pos + 1] = rgb[1];
          pixels[pos + 2] = rgb[2];
          pixels[pos + 3] = 255 * Math.min(1, alpha);
        }
      }
    }
    contexts.forEach((ctx, i) => ctx.putImageData(images[i], 0, 0));
  }
  activate() {
    this.until = performance.now() + 4600;
    if (!this.frame && !document.hidden)
      this.frame = requestAnimationFrame((t) => this.draw(t));
  }
  listen(on) {
    if (on === this.listening) return;
    this.listening = on;
    this.history.fill(0);
    id("app").classList.toggle("listening", on);
    id("listen-layer").hidden = !on;
    id("compose-fields").inert = on;
    if (on) {
      id("drop-layer").hidden = id("attach-menu").hidden = true;
      id("attach").setAttribute("aria-expanded", "false");
    }
    this.activate();
  }
  meter(level) {
    if (!this.listening) return;
    this.history.shift();
    this.history.push(Math.min(1, Math.sqrt(Math.max(0, level)) * 1.65));
    this.drawWave();
  }
  drawWave() {
    const w = 196,
      h = 36,
      r = this.ratio || 1,
      c = this.wave;
    if (c.width !== Math.round(w * r)) {
      c.width = Math.round(w * r);
      c.height = Math.round(h * r);
    }
    const ctx = c.getContext("2d");
    ctx.setTransform(r, 0, 0, r, 0, 0);
    ctx.clearRect(0, 0, w, h);
    const g = ctx.createLinearGradient(0, 0, w, 0);
    g.addColorStop(0, "#79acf5");
    g.addColorStop(0.48, "#709cf7");
    g.addColorStop(1, "#ae92e3");
    ctx.strokeStyle = g;
    ctx.lineWidth = 3;
    ctx.lineCap = "round";
    this.history.forEach((v, i) => {
      const taper = Math.sin((Math.PI * (i + 0.5)) / this.history.length);
      const amp = 0.3 + v * (5 + 10 * taper);
      const x = 4 + (i * (w - 8)) / (this.history.length - 1);
      ctx.beginPath();
      ctx.moveTo(x, h / 2 - amp);
      ctx.lineTo(x, h / 2 + amp);
      ctx.stroke();
    });
  }
  draw(time) {
    this.frame = 0;
    if (!this.ribbons.length || document.hidden) return;
    const reduced =
      this.reduced.matches ||
      document.documentElement.dataset.motion === "reduce";
    const active = this.listening || id("app").classList.contains("thinking");
    const rest = Math.max(0, Math.min(1, (this.until - time) / 1000));
    if (time - this.last > 40 || reduced || (!active && rest === 0)) {
      this.last = time;
      const phase = reduced
        ? 0
        : Math.sin(time / (active ? 920 : 1450)) * (active ? 1 : rest);
      const ctx = this.canvas.getContext("2d");
      const mix = Math.abs(phase);
      ctx.clearRect(0, 0, this.canvas.width, this.canvas.height);
      ctx.globalCompositeOperation = "lighter";
      ctx.globalAlpha = 1 - mix;
      ctx.drawImage(this.ribbons[1], 0, 0);
      if (mix > 0) {
        ctx.globalAlpha = mix;
        ctx.drawImage(this.ribbons[phase > 0 ? 2 : 0], 0, 0);
      }
      ctx.globalAlpha = 1;
      ctx.globalCompositeOperation = "source-over";
      if (this.listening) this.drawWave();
    }
    if (!reduced && (active || time < this.until))
      this.frame = requestAnimationFrame((t) => this.draw(t));
  }
}
