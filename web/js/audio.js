// Optional generative stratospheric soundscape (pure Web Audio API, off by default)
export function createStratosphereAudio() {
  let ctx = null;
  let master = null;
  let active = false;
  let lastPingAt = 0;

  const PENTATONIC = [220, 246.94, 293.66, 329.63, 392.0, 440.0, 493.88, 587.33, 659.25, 783.99, 880.0, 1046.5];

  function start() {
    if (active) return true;
    const AudioCtx = window.AudioContext || window.webkitAudioContext;
    if (!AudioCtx) return false;
    if (!ctx) {
      ctx = new AudioCtx();
      master = ctx.createGain();
      master.gain.setValueAtTime(0.0001, ctx.currentTime);

      const filter = ctx.createBiquadFilter();
      filter.type = "lowpass";
      filter.frequency.setValueAtTime(240, ctx.currentTime);
      filter.Q.setValueAtTime(1.4, ctx.currentTime);

      // Slow breathing LFO modulating the stratospheric filter (16s cycle)
      const lfo = ctx.createOscillator();
      const lfoGain = ctx.createGain();
      lfo.frequency.setValueAtTime(0.062, ctx.currentTime);
      lfoGain.gain.setValueAtTime(110, ctx.currentTime);
      lfo.connect(lfoGain).connect(filter.frequency);
      lfo.start();

      // Warm open-fifth ambient drone
      const freqs = [55.0, 82.41, 110.0, 164.81];
      const amps = [0.22, 0.16, 0.12, 0.06];
      freqs.forEach((f, idx) => {
        const osc = ctx.createOscillator();
        const g = ctx.createGain();
        osc.type = idx % 2 === 0 ? "sine" : "triangle";
        osc.frequency.setValueAtTime(f, ctx.currentTime);
        g.gain.setValueAtTime(amps[idx], ctx.currentTime);
        osc.connect(g).connect(filter);
        osc.start();
      });

      filter.connect(master).connect(ctx.destination);
    }
    if (ctx.state === "suspended") ctx.resume();
    master.gain.cancelScheduledValues(ctx.currentTime);
    master.gain.exponentialRampToValueAtTime(0.07, ctx.currentTime + 1.2);
    active = true;
    return true;
  }

  function stop() {
    if (!active || !ctx || !master) return;
    master.gain.cancelScheduledValues(ctx.currentTime);
    master.gain.exponentialRampToValueAtTime(0.0001, ctx.currentTime + 0.6);
    active = false;
  }

  function toggle() {
    if (active) { stop(); return false; }
    return start();
  }

  function ping(altKm = 12, kind = "float") {
    if (!active || !ctx) return;
    const now = performance.now();
    if (now - lastPingAt < 180) return;
    lastPingAt = now;

    const norm = kind === "rx" ? 0.08 : Math.max(0.15, Math.min(0.98, altKm / 34));
    const idx = Math.min(PENTATONIC.length - 1, Math.floor(norm * PENTATONIC.length));
    const freq = PENTATONIC[idx];

    const t0 = ctx.currentTime;
    const osc = ctx.createOscillator();
    const g = ctx.createGain();
    osc.type = "sine";
    osc.frequency.setValueAtTime(freq, t0);
    g.gain.setValueAtTime(0.0001, t0);
    g.gain.linearRampToValueAtTime(0.032, t0 + 0.04);
    g.gain.exponentialRampToValueAtTime(0.0001, t0 + 1.6);
    osc.connect(g).connect(ctx.destination);
    osc.start(t0);
    osc.stop(t0 + 1.65);
  }

  return { toggle, stop, ping, isActive: () => active };
}
