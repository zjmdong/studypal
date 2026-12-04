"use strict";
class ComposerMotion {
  constructor() {
    this.form = id("compose");
    this.canvas = id("edge-light");
    this.wave = id("voice-wave");
    this.context = this.canvas.getContext("2d");
    this.phase = 0.08;
    this.pad = 32;
    this.history = Array(35).fill(0);
    this.reduced = matchMedia("(prefers-reduced-motion: reduce)");
    this.listening = false;
    this.frame = 0;
    this.last = 0;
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
    if (!w || !h) return;
    const ratio = Math.min(devicePixelRatio, 1.5);
    if (w === this.w && h === this.h && ratio === this.ratio) return;
    this.w = w;
    this.h = h;
    this.ratio = ratio;
    const width = (this.canvas.width = Math.ceil((w + 2 * p) * ratio));
    const height = (this.canvas.height = Math.ceil((h + 2 * p) * ratio));
    this.image = this.context.createImageData(width, height);
    this.pixels = new Uint32Array(this.image.data.buffer);
    const top = w - 2 * r,
      side = h - 2 * r,
      arc = (Math.PI * r) / 2;
    const perimeter = 2 * (top + side) + 4 * arc;
    const indices = [],
      samples = [],
      falloff = [];
    // Project each pixel onto the actual rounded perimeter. Cache both arc length
    // and radial falloff so that only the travelling light changes between frames.
    for (let iy = 0; iy < height; iy++) {
      const y = (iy + 0.5) / ratio - p;
      for (let ix = 0; ix < width; ix++) {
        const x = (ix + 0.5) / ratio - p;
        const qx = Math.abs(x - w / 2) - (w / 2 - r),
          qy = Math.abs(y - h / 2) - (h / 2 - r);
        const d =
          Math.hypot(Math.max(0, qx), Math.max(0, qy)) +
          Math.min(0, Math.max(qx, qy)) -
          r;
        const radial = d < 0 ? -1.45 * d : d;
        if (radial > p) continue;
        const opacity =
          0.28 * Math.exp(-0.5 * (radial / 1.05) ** 2) +
          0.41 * Math.exp(-0.5 * (radial / 3.1) ** 2) +
          0.3 * Math.exp(-0.5 * (radial / 9.3) ** 2);
        if (opacity < 1 / 255) continue;
        let along;
        if (qx > 0 && qy > 0) {
          const angle = Math.atan2(qy, qx) * r;
          if (x >= w / 2)
            along = y < h / 2 ? top + arc - angle : top + arc + side + angle;
          else
            along =
              y >= h / 2
                ? 2 * top + 3 * arc + side - angle
                : perimeter - arc + angle;
        } else if (qx > qy) {
          along = x >= w / 2 ? top + arc + y - r : perimeter - arc - (y - r);
        } else {
          along = y < h / 2 ? x - r : top + side + 2 * arc + (w - r - x);
        }
        indices.push(iy * width + ix);
        samples.push(Math.round((along / perimeter) * 1024) & 1023);
        falloff.push(Math.round(opacity * 255));
      }
    }
    this.indices = Uint32Array.from(indices);
    this.samples = Uint16Array.from(samples);
    this.falloff = Uint8Array.from(falloff);
    // A periodic light texture: a long blue tail, an ice-blue crest and the
    // brief orange accent from the dot of the StudyPal mark.
    this.colors = new Uint32Array(1024);
    this.power = new Float32Array(1024);
    const css = getComputedStyle(this.form);
    const palette = [
      "--sp-blue",
      "--sp-blue-light",
      "--sp-orange",
      "--sp-orange-light",
    ].map((name) => {
      const hex = css.getPropertyValue(name).trim();
      return [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));
    });
    for (let i = 0; i < 1024; i++) {
      const u = i / 1024;
      const lobe = (center, width) =>
        Math.exp(-0.5 * ((((u - center + 1.5) % 1) - 0.5) / width) ** 2);
      const tail = lobe(0.79, 0.18),
        crest = lobe(0.975, 0.082);
      const ember = lobe(0.16, 0.055),
        tip = lobe(0.15, 0.019);
      const weights = [
        0.19 + 0.76 * tail,
        0.82 * crest,
        0.93 * ember,
        0.34 * tip,
      ];
      const total = weights.reduce((a, b) => a + b, 0);
      const [red, green, blue] = [0, 1, 2].map((c) =>
        Math.round(
          weights.reduce((v, weight, k) => v + weight * palette[k][c], 0) /
            total,
        ),
      );
      this.colors[i] = red | (green << 8) | (blue << 16);
      this.power[i] = Math.min(
        1,
        0.095 + 0.47 * tail + 0.52 * crest + 0.63 * ember,
      );
    }
  }
  activate() {
    if (!this.frame && !document.hidden)
      this.frame = requestAnimationFrame((t) => this.draw(t));
  }
  listen(on) {
    if (on === this.listening) return;
    this.listening = on;
    this.history.fill(0);
    if (on) this.drawWave();
    id("app").classList.toggle("listening", on);
    id("listen-layer").hidden = !on;
    id("compose-fields").inert = on;
    if (on) {
      id("drop-layer").hidden = true;
      id("attach-menu").open = false;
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
    g.addColorStop(0, "#398bff");
    g.addColorStop(0.48, "#74d8ff");
    g.addColorStop(1, "#398bff");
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
    if (!this.image || document.hidden) {
      this.last = 0;
      return;
    }
    const reduced =
      this.reduced.matches ||
      document.documentElement.dataset.motion === "reduce";
    const dt = this.last ? Math.min(time - this.last, 80) : 0;
    this.last = time;
    const active = this.listening || id("app").classList.contains("thinking");
    if (!reduced) this.phase = (this.phase + dt / (active ? 4900 : 7400)) % 1;
    const offset = Math.round((reduced ? 0.08 : this.phase) * 1024);
    const { indices, samples, colors, pixels, power, falloff } = this;
    for (let i = 0; i < indices.length; i++) {
      const t = (samples[i] - offset) & 1023;
      pixels[indices[i]] = colors[t] | ((falloff[i] * power[t]) << 24);
    }
    this.context.putImageData(this.image, 0, 0);
    if (this.listening && !dt) this.drawWave();
    if (!reduced) this.frame = requestAnimationFrame((t) => this.draw(t));
  }
}
