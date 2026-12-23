// Pure Web Audio API stratospheric soundscape & WSPR telemetry sonification (off by default)
export interface StratosphereAudio {
  start: () => boolean;
  stop: () => void;
  toggle: () => boolean;
  isActive: () => boolean;
  setGain: (pct: number) => void;
  setRfMode: (on: boolean, bandMhz?: number) => void;
  ping: (altKm?: number, kind?: "float" | "sonde" | "rx", errKt?: number) => void;
  clickTick: (pitchHz?: number) => void;
  getLevel: () => number;
  dispose: () => void;
}

const PENTATONIC = [
  220.0, 246.94, 293.66, 329.63, 392.0, 440.0, 493.88, 587.33, 659.25, 783.99, 880.0, 1046.5,
];

export function createStratosphereAudio(): StratosphereAudio {
  let ctx: AudioContext | null = null;
  let master: GainNode | null = null;
  let droneGain: GainNode | null = null;
  let rfGain: GainNode | null = null;
  let rfFilter: BiquadFilterNode | null = null;
  let analyser: AnalyserNode | null = null;
  let timeBuf: Uint8Array | null = null;

  let active = false;
  let rfMode = false;
  let gainPct = 70; // 0..100
  let lastPingAt = 0;

  function masterTargetGain(): number {
    return Math.max(0.0001, (gainPct / 100) * 0.12);
  }

  function ensureGraph(): boolean {
    const AudioCtx = window.AudioContext || (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
    if (!AudioCtx) return false;
    if (ctx) return true;

    ctx = new AudioCtx();
    master = ctx.createGain();
    master.gain.setValueAtTime(0.0001, ctx.currentTime);

    analyser = ctx.createAnalyser();
    analyser.fftSize = 256;
    analyser.smoothingTimeConstant = 0.72;
    timeBuf = new Uint8Array(analyser.frequencyBinCount);

    master.connect(analyser);
    analyser.connect(ctx.destination);

    // 1. Stratospheric warm open-fifth drone (16s LFO lowpass sweep — preserved from live Ambar)
    droneGain = ctx.createGain();
    droneGain.gain.setValueAtTime(0.72, ctx.currentTime);

    const filter = ctx.createBiquadFilter();
    filter.type = "lowpass";
    filter.frequency.setValueAtTime(240, ctx.currentTime);
    filter.Q.setValueAtTime(1.4, ctx.currentTime);

    const lfo = ctx.createOscillator();
    const lfoGain = ctx.createGain();
    lfo.frequency.setValueAtTime(0.062, ctx.currentTime);
    lfoGain.gain.setValueAtTime(110, ctx.currentTime);
    lfo.connect(lfoGain).connect(filter.frequency);
    lfo.start();

    const freqs = [55.0, 82.41, 110.0, 164.81];
    const amps = [0.22, 0.16, 0.12, 0.06];
    freqs.forEach((f, idx) => {
      if (!ctx) return;
      const osc = ctx.createOscillator();
      const g = ctx.createGain();
      osc.type = idx % 2 === 0 ? "sine" : "triangle";
      osc.frequency.setValueAtTime(f, ctx.currentTime);
      g.gain.setValueAtTime(amps[idx], ctx.currentTime);
      osc.connect(g).connect(filter);
      osc.start();
    });
    filter.connect(droneGain).connect(master);

    // 2. Subtle analog HF skywave bandpass noise bed (only fades in on RF INTERCEPT view)
    const sampleRate = ctx.sampleRate;
    const noiseLen = sampleRate * 2;
    const noiseBuf = ctx.createBuffer(1, noiseLen, sampleRate);
    const ch = noiseBuf.getChannelData(0);
    for (let i = 0; i < noiseLen; i++) {
      ch[i] = (Math.random() * 2 - 1) * 0.35;
    }
    const noiseSrc = ctx.createBufferSource();
    noiseSrc.buffer = noiseBuf;
    noiseSrc.loop = true;

    rfFilter = ctx.createBiquadFilter();
    rfFilter.type = "bandpass";
    rfFilter.frequency.setValueAtTime(1480, ctx.currentTime);
    rfFilter.Q.setValueAtTime(4.2, ctx.currentTime);

    rfGain = ctx.createGain();
    rfGain.gain.setValueAtTime(0.0001, ctx.currentTime);

    noiseSrc.connect(rfFilter).connect(rfGain).connect(master);
    noiseSrc.start();

    return true;
  }

  function start(): boolean {
    if (active) return true;
    if (!ensureGraph() || !ctx || !master) return false;
    if (ctx.state === "suspended") ctx.resume().catch(() => {});
    const t = ctx.currentTime;
    master.gain.cancelScheduledValues(t);
    master.gain.setValueAtTime(Math.max(0.0001, master.gain.value), t);
    master.gain.exponentialRampToValueAtTime(masterTargetGain(), t + 0.9);
    if (rfGain) {
      rfGain.gain.cancelScheduledValues(t);
      rfGain.gain.setTargetAtTime(rfMode ? 0.08 : 0.0001, t, 0.25);
    }
    active = true;
    return true;
  }

  function stop(): void {
    if (!active || !ctx || !master) return;
    const t = ctx.currentTime;
    master.gain.cancelScheduledValues(t);
    master.gain.setValueAtTime(Math.max(0.0001, master.gain.value), t);
    master.gain.exponentialRampToValueAtTime(0.0001, t + 0.5);
    active = false;
  }

  function toggle(): boolean {
    if (active) {
      stop();
      return false;
    }
    return start();
  }

  function setGain(pct: number): void {
    gainPct = Math.max(0, Math.min(100, pct));
    if (active && ctx && master) {
      const t = ctx.currentTime;
      master.gain.cancelScheduledValues(t);
      master.gain.setTargetAtTime(masterTargetGain(), t, 0.08);
    }
  }

  function setRfMode(on: boolean, bandMhz = 14): void {
    rfMode = on;
    if (!ctx || !rfGain || !rfFilter) return;
    const t = ctx.currentTime;
    const center = 900 + Math.min(28, Math.max(3, bandMhz)) * 42;
    rfFilter.frequency.setTargetAtTime(center, t, 0.15);
    rfGain.gain.setTargetAtTime(active && on ? 0.08 : 0.0001, t, 0.2);
  }

  function ping(altKm = 12, kind: "float" | "sonde" | "rx" = "float", errKt = 0): void {
    if (!active || !ctx || !master) return;
    const now = performance.now();
    if (now - lastPingAt < 180) return;
    lastPingAt = now;

    const norm = kind === "rx" ? 0.08 : Math.max(0.15, Math.min(0.98, altKm / 34));
    const idx = Math.min(PENTATONIC.length - 1, Math.floor(norm * PENTATONIC.length));
    const freq = PENTATONIC[idx];

    const t0 = ctx.currentTime;
    const osc = ctx.createOscillator();
    const g = ctx.createGain();
    osc.type = kind === "sonde" ? "triangle" : "sine";
    osc.frequency.setValueAtTime(freq, t0);
    // Subtle 2-step WSPR FSK harmonic inflection on high wind-error crafts (>15 kt)
    if (errKt >= 15) {
      osc.frequency.setValueAtTime(freq * 1.06, t0 + 0.11);
    }
    g.gain.setValueAtTime(0.0001, t0);
    g.gain.linearRampToValueAtTime(0.32, t0 + 0.035);
    g.gain.exponentialRampToValueAtTime(0.0001, t0 + 1.45);
    osc.connect(g).connect(master);
    osc.start(t0);
    osc.stop(t0 + 1.5);
  }

  function clickTick(pitchHz = 620): void {
    if (!active || !ctx || !master) return;
    const t0 = ctx.currentTime;
    const osc = ctx.createOscillator();
    const g = ctx.createGain();
    osc.type = "square";
    osc.frequency.setValueAtTime(pitchHz, t0);
    g.gain.setValueAtTime(0.0001, t0);
    g.gain.linearRampToValueAtTime(0.06, t0 + 0.005);
    g.gain.exponentialRampToValueAtTime(0.0001, t0 + 0.045);
    osc.connect(g).connect(master);
    osc.start(t0);
    osc.stop(t0 + 0.05);
  }

  function getLevel(): number {
    if (!active || !analyser || !timeBuf) return 0;
    analyser.getByteTimeDomainData(timeBuf);
    let peak = 0;
    for (let i = 0; i < timeBuf.length; i++) {
      const v = Math.abs(timeBuf[i] - 128) / 128;
      if (v > peak) peak = v;
    }
    return Math.min(100, Math.round(peak * 380));
  }

  function dispose(): void {
    active = false;
    if (ctx) {
      ctx.close().catch(() => {});
      ctx = null;
    }
  }

  return { start, stop, toggle, isActive: () => active, setGain, setRfMode, ping, clickTick, getLevel, dispose };
}
