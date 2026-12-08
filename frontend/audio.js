"use strict";
class SpeechPlayer {
  constructor() {
    this.sources = new Set();
    this.tail = 0;
    this.carry = null;
    this.onDrain = null;
    // Called with true when the voice starts and false when it falls silent.
    this.onActivity = null;
    this.active = false;
  }
  activity(active) {
    if (this.active === active) return;
    this.active = active;
    this.onActivity?.(active);
  }
  async unlock() {
    this.context ||= new AudioContext();
    if (this.context.state !== "running") await this.context.resume();
  }
  chime(volume) {
    const ctx = this.context;
    if (!ctx || ctx.state !== "running" || !volume) return;
    const osc = ctx.createOscillator(),
      gain = ctx.createGain(),
      t = ctx.currentTime;
    osc.frequency.setValueAtTime(680, t);
    osc.frequency.exponentialRampToValueAtTime(925, t + 0.08);
    gain.gain.setValueAtTime(0.0001, t);
    gain.gain.exponentialRampToValueAtTime((0.09 * volume) / 100, t + 0.012);
    gain.gain.exponentialRampToValueAtTime(0.0001, t + 0.115);
    osc.connect(gain).connect(ctx.destination);
    osc.onended = () => {
      osc.disconnect();
      gain.disconnect();
    };
    osc.start(t);
    osc.stop(t + 0.12);
  }
  stop(notifyDrained = false) {
    const done = this.onDrain;
    this.onDrain = null;
    for (const source of this.sources) {
      source.onended = null;
      source.stop();
      source.disconnect();
    }
    this.sources.clear();
    clearTimeout(this.feeder);
    this.waiting = [];
    this.queued = 0;
    this.tail = 0;
    this.carry = null;
    this.activity(false);
    if (notifyDrained) done?.();
  }
  finished(fn) {
    this.onDrain = fn;
    this.drain();
  }
  drain() {
    if (this.queued) return;
    if (!this.sources.size) this.activity(false);
    if (!this.sources.size && this.onDrain) {
      const done = this.onDrain;
      this.onDrain = null;
      done();
    }
  }
  // Speech arrives much faster than it is spoken. It waits here as samples, and only
  // a few seconds are handed to the audio system at a time, in pieces of about half
  // a second: thousands of tiny scheduled buffers made long answers crackle and then
  // fall silent.
  play(encoded, prefs) {
    const raw = Uint8Array.from(atob(encoded), (c) => c.charCodeAt(0));
    const bytes = new Uint8Array(raw.length + Number(this.carry !== null));
    if (this.carry !== null) bytes[0] = this.carry;
    bytes.set(raw, bytes.length - raw.length);
    this.carry = bytes.length % 2 ? bytes.at(-1) : null;
    const frames = Math.floor(bytes.length / 2);
    if (!frames) return 0;
    const floats = new Float32Array(frames),
      view = new DataView(bytes.buffer);
    for (let i = 0; i < frames; i++)
      floats[i] = view.getInt16(i * 2, true) / 32768;
    const pitch =
      prefs.emotion === "轻快" ? 1.07 : prefs.emotion === "沉稳" ? 0.94 : 1;
    this.rate = prefs.rate * pitch;
    this.volume = prefs.volume / 100;
    const ctx = this.context,
      ahead = (this.queued || 0) / 24000 / this.rate;
    (this.waiting ||= []).push(floats);
    this.queued = (this.queued || 0) + frames;
    this.activity(true);
    const start = Math.max(this.tail, ctx.currentTime + 0.035) + ahead;
    this.feed();
    return (start - ctx.currentTime + (ctx.baseLatency || 0)) * 1000;
  }
  feed() {
    const ctx = this.context;
    clearTimeout(this.feeder);
    while (this.queued && this.tail - ctx.currentTime < 3) {
      const frames = Math.min(this.queued, 12000),
        buf = ctx.createBuffer(1, frames, 24000),
        floats = buf.getChannelData(0);
      for (let at = 0; at < frames; ) {
        const head = this.waiting[0],
          take = Math.min(head.length, frames - at);
        floats.set(head.subarray(0, take), at);
        at += take;
        if (take === head.length) this.waiting.shift();
        else this.waiting[0] = head.subarray(take);
      }
      this.queued -= frames;
      const source = ctx.createBufferSource(),
        gain = ctx.createGain();
      source.buffer = buf;
      source.playbackRate.value = this.rate;
      gain.gain.value = this.volume;
      source.connect(gain).connect(ctx.destination);
      const start = Math.max(this.tail, ctx.currentTime + 0.035);
      this.tail = start + buf.duration / this.rate;
      this.sources.add(source);
      source.onended = () => {
        this.sources.delete(source);
        source.disconnect();
        gain.disconnect();
        this.feed();
        this.drain();
      };
      source.start(start);
    }
    // Backup for when no piece ends soon enough to ask for more.
    if (this.queued)
      this.feeder = setTimeout(() => this.feed(), Math.max(200, (this.tail - ctx.currentTime - 2) * 1000));
  }
}
