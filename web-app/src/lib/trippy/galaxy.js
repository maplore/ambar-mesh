import { STATE } from "./state.js";

const TWO_PI = Math.PI * 2;
const DEG = Math.PI / 180;

// Deterministic PRNG (Mulberry32) so the cosmos is consistent yet procedurally rich
function mulberry32(seed) {
  let a = seed >>> 0;
  return () => {
    a |= 0;
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

// Authentic Planck blackbody stellar spectral tints (O/B -> A/F -> G -> K -> M)
const SPECTRAL = [
  [184, 212, 255], // O/B blue-white
  [214, 230, 255], // B/A crisp diamond blue
  [244, 247, 255], // A/F pure white
  [255, 244, 222], // G warm solar white
  [255, 223, 178], // K soft pale gold
  [255, 192, 158], // M delicate coral-amber
];

export function createGalaxyEngine(map) {
  const canvas = document.getElementById("galaxyCanvas");
  const ctx = canvas.getContext("2d");

  let vw = 0, vh = 0, dpr = 1;
  const rand = mulberry32(81263066);

  // ==========================================================================
  // 1. PRE-RENDER SEAMLESS PROCEDURAL MILKY WAY & DEEP-SPACE NEBULA PANORAMA
  //    (2048 x 1024 tiled horizontally for infinite 360-deg spherical orbit!)
  // ==========================================================================
  const NEB_W = 2048;
  const NEB_H = 1024;
  const nebCanvas = document.createElement("canvas");
  nebCanvas.width = NEB_W;
  nebCanvas.height = NEB_H;
  const nctx = nebCanvas.getContext("2d");

  function buildNebulaPanorama() {
    nctx.fillStyle = "#02040A";
    nctx.fillRect(0, 0, NEB_W, NEB_H);

    // Subtle deep-space cosmic indigo ambient gradient
    const baseG = nctx.createLinearGradient(0, 0, 0, NEB_H);
    baseG.addColorStop(0, "#02040B");
    baseG.addColorStop(0.5, "#050A18");
    baseG.addColorStop(1, "#02040A");
    nctx.fillStyle = baseG;
    nctx.fillRect(0, 0, NEB_W, NEB_H);

    // Helper: draw seamlessly across left/right edges (x - NEB_W, x, x + NEB_W)
    const puff = (x, y, rx, ry, rot, rgbaIn, rgbaMid, comp = "lighter") => {
      nctx.save();
      nctx.globalCompositeOperation = comp;
      for (const shift of [-NEB_W, 0, NEB_W]) {
        const cx = x + shift;
        if (cx + rx < -40 || cx - rx > NEB_W + 40) continue;
        nctx.save();
        nctx.translate(cx, y);
        nctx.rotate(rot);
        nctx.scale(1, ry / rx);
        const g = nctx.createRadialGradient(0, 0, 0, 0, 0, rx);
        g.addColorStop(0, rgbaIn);
        g.addColorStop(0.46, rgbaMid);
        g.addColorStop(1, "rgba(0,0,0,0)");
        nctx.fillStyle = g;
        nctx.beginPath();
        nctx.arc(0, 0, rx, 0, TWO_PI);
        nctx.fill();
        nctx.restore();
      }
      nctx.restore();
    };

    // Tilted sinusoidal Milky Way galactic plane sweeping diagonally across 360 deg
    const galY = (nx) => NEB_H * (0.5 + 0.25 * Math.sin(nx * TWO_PI + 0.55));
    const galSlope = (nx) => Math.atan2(0.25 * TWO_PI * Math.cos(nx * TWO_PI + 0.55) * NEB_H, NEB_W);

    // Layer A: Wide deep sapphire-indigo galactic envelope
    for (let i = 0; i < 95; i++) {
      const nx = rand();
      const x = nx * NEB_W;
      const y = galY(nx) + (rand() - 0.5) * 230;
      const r = 130 + rand() * 220;
      const slope = galSlope(nx) + (rand() - 0.5) * 0.35;
      puff(x, y, r * 1.45, r * 0.52, slope, "rgba(16, 34, 78, 0.115)", "rgba(9, 20, 48, 0.04)", "lighter");
    }

    // Layer B: Ethereal violet-amethyst & ionized cyan nebula filaments along galactic river
    for (let i = 0; i < 80; i++) {
      const nx = rand();
      const x = nx * NEB_W;
      const y = galY(nx) + (rand() - 0.5) * 155;
      const r = 75 + rand() * 145;
      const slope = galSlope(nx) + (rand() - 0.5) * 0.45;
      const pick = rand();
      if (pick < 0.44) {
        puff(x, y, r * 1.35, r * 0.46, slope, "rgba(62, 42, 126, 0.12)", "rgba(34, 22, 74, 0.04)", "lighter");
      } else if (pick < 0.78) {
        puff(x, y, r * 1.25, r * 0.44, slope, "rgba(24, 92, 134, 0.11)", "rgba(14, 52, 82, 0.035)", "lighter");
      } else {
        // Warm golden-ochre galactic bulge shimmer
        puff(x, y, r * 1.2, r * 0.5, slope, "rgba(128, 92, 54, 0.095)", "rgba(68, 48, 28, 0.03)", "lighter");
      }
    }

    // Layer C: Soft dark absorption dust rifts (carves authentic 3D depth through the bright river!)
    for (let i = 0; i < 42; i++) {
      const nx = rand();
      const x = nx * NEB_W;
      const y = galY(nx) + (rand() - 0.5) * 76;
      const r = 45 + rand() * 95;
      const slope = galSlope(nx) + (rand() - 0.5) * 0.25;
      puff(x, y, r * 1.6, r * 0.28, slope, "rgba(2, 4, 10, 0.44)", "rgba(2, 4, 10, 0.16)", "source-over");
    }

    // Layer D: 1,400 ultra-fine distant galactic unresolved star-dust specks baked right into the river
    nctx.save();
    for (let i = 0; i < 1400; i++) {
      const nx = rand();
      // Gaussian concentration along galactic band
      const gauss = ((rand() + rand() + rand()) / 3 - 0.5) * 2;
      const x = nx * NEB_W;
      const y = galY(nx) + gauss * 185;
      const col = SPECTRAL[Math.floor(rand() * SPECTRAL.length)];
      const a = 0.08 + rand() * 0.24;
      const sz = 0.45 + rand() * 0.85;
      nctx.fillStyle = `rgba(${col[0]},${col[1]},${col[2]},${a.toFixed(3)})`;
      nctx.fillRect(x, y, sz, sz);
    }
    nctx.restore();
    // Micro-dither pass eliminates 8-bit gradient banding on dark OLED & high-contrast displays
    const img = nctx.getImageData(0, 0, NEB_W, NEB_H);
    const d = img.data;
    for (let i = 0; i < d.length; i += 4) {
      const n = ((rand() - 0.5) * 3.5) | 0;
      d[i] = Math.max(0, Math.min(255, d[i] + n));
      d[i + 1] = Math.max(0, Math.min(255, d[i + 1] + n));
      d[i + 2] = Math.max(0, Math.min(255, d[i + 2] + n));
    }
    nctx.putImageData(img, 0, 0);
  }
  buildNebulaPanorama();

  // ==========================================================================
  // 2. FOUR MULTI-DEPTH 3D PARALLAX STAR SHELLS (Infinite Spherical Space!)
  // ==========================================================================
  // Shell 0: Deep Field (0.28x), Shell 1: Galactic Band (0.48x),
  // Shell 2: Spectral Mid-Field (0.74x), Shell 3: Near Bright Beacons (1.05x)
  const stars = [];
  const SHELL_SPEC = [
    { count: 650, parallax: 0.28, zGain: 0.045, rMin: 0.45, rMax: 0.95, aMin: 0.16, aMax: 0.46, bandBias: 0.2 },
    { count: 560, parallax: 0.48, zGain: 0.095, rMin: 0.55, rMax: 1.25, aMin: 0.22, aMax: 0.62, bandBias: 0.78 },
    { count: 320, parallax: 0.74, zGain: 0.155, rMin: 0.85, rMax: 1.65, aMin: 0.34, aMax: 0.80, bandBias: 0.35 },
    { count: 85,  parallax: 1.05, zGain: 0.225, rMin: 1.35, rMax: 2.35, aMin: 0.56, aMax: 0.95, bandBias: 0.25 },
  ];

  SHELL_SPEC.forEach((sh, shellIdx) => {
    for (let i = 0; i < sh.count; i++) {
      const ra = rand() * TWO_PI; // 0..2pi
      let dec;
      if (rand() < sh.bandBias) {
        // Cluster softly along tilted galactic equator
        const g = ((rand() + rand() + rand()) / 3 - 0.5) * 2;
        dec = 0.55 * Math.sin(ra + 0.55) + g * 0.36;
      } else {
        dec = Math.asin(rand() * 2 - 1);
      }
      dec = Math.max(-1.42, Math.min(1.42, dec));
      const col = SPECTRAL[Math.floor(rand() * SPECTRAL.length)];
      stars.push({
        shell: shellIdx,
        parallax: sh.parallax,
        zGain: sh.zGain,
        ra,
        dec,
        r: sh.rMin + rand() * (sh.rMax - sh.rMin),
        alpha: sh.aMin + rand() * (sh.aMax - sh.aMin),
        col,
        phase: rand() * TWO_PI,
        period: 16 + rand() * 24,
        spiked: shellIdx === 3 && rand() < 0.34,
      });
    }
  });

  // ==========================================================================
  // 3. DISTANT TELESCOPIC DEEP-SKY OBJECTS (Subtle Spiral Galaxies & Clusters)
  // ==========================================================================
  const deepSky = Array.from({ length: 7 }, (_, i) => ({
    ra: (i / 7) * TWO_PI + 0.3 + rand() * 0.45,
    dec: (rand() - 0.5) * 1.45,
    tilt: rand() * Math.PI,
    rx: 20 + rand() * 26,
    ry: 7 + rand() * 11,
    kind: i % 2 === 0 ? "spiral" : "cluster",
    tint: i % 3 === 0 ? [156, 188, 255] : i % 3 === 1 ? [204, 174, 255] : [245, 224, 186],
    parallax: 0.36 + rand() * 0.14,
  }));

  // Occasional whisper-faint deep-space micro-meteor
  let meteor = null;
  let nextMeteorAt = 6 + rand() * 9;

  function resize() {
    dpr = Math.min(window.devicePixelRatio || 1, 2);
    const rect = map.getContainer().getBoundingClientRect();
    vw = Math.max(1, Math.round(rect.width));
    vh = Math.max(1, Math.round(rect.height));
    canvas.width = Math.round(vw * dpr);
    canvas.height = Math.round(vh * dpr);
    canvas.style.width = `${vw}px`;
    canvas.style.height = `${vh}px`;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  }

  // Project celestial (ra, dec) into screen (x, y) with smooth parallax + infinite zoom depth
  function projectCelestial(ra, dec, yawRad, pitchRad, zoomScale, cx, cy, halfSpan) {
    let dRa = ra - yawRad;
    dRa = ((dRa + Math.PI) % TWO_PI + TWO_PI) % TWO_PI - Math.PI;
    const dDec = dec - pitchRad;
    // Stereographic-like wide spherical mapping so stars glide continuously with zero seams
    const cosD = Math.cos(dec);
    const x = cx + dRa * cosD * halfSpan * zoomScale;
    const y = cy + dDec * halfSpan * zoomScale;
    return { x, y };
  }

  function drawDistantSpiral(x, y, d, alpha) {
    ctx.save();
    ctx.translate(x, y);
    ctx.rotate(d.tilt);
    ctx.globalCompositeOperation = "lighter";

    // Outer tilted galactic disc glow
    ctx.save();
    ctx.scale(1, d.ry / d.rx);
    const og = ctx.createRadialGradient(0, 0, 0, 0, 0, d.rx);
    og.addColorStop(0, `rgba(255, 244, 222, ${(0.28 * alpha).toFixed(3)})`);
    og.addColorStop(0.28, `rgba(${d.tint[0]},${d.tint[1]},${d.tint[2]},${(0.15 * alpha).toFixed(3)})`);
    og.addColorStop(0.7, `rgba(${d.tint[0]},${d.tint[1]},${d.tint[2]},${(0.045 * alpha).toFixed(3)})`);
    og.addColorStop(1, "rgba(0,0,0,0)");
    ctx.fillStyle = og;
    ctx.beginPath();
    ctx.arc(0, 0, d.rx, 0, TWO_PI);
    ctx.fill();

    // Two delicate logarithmic spiral arms
    if (d.kind === "spiral") {
      ctx.strokeStyle = `rgba(${d.tint[0]},${d.tint[1]},${d.tint[2]},${(0.16 * alpha).toFixed(3)})`;
      ctx.lineWidth = 1.1;
      for (const armOff of [0, Math.PI]) {
        ctx.beginPath();
        for (let s = 0; s <= 18; s++) {
          const f = s / 18;
          const ang = armOff + f * 3.1;
          const r = 2 + f * d.rx * 0.82;
          const px = Math.cos(ang) * r;
          const py = Math.sin(ang) * r;
          if (s === 0) ctx.moveTo(px, py);
          else ctx.lineTo(px, py);
        }
        ctx.stroke();
      }
    }
    ctx.restore();
    ctx.restore();
  }

  let rafId = 0;

  function render(now) {
    if (STATE.paused) { rafId = requestAnimationFrame(render); return; }
    const tSec = now / 1000;
    const isGlobe = STATE.projection === "globe";
    const z = STATE.mapReady ? map.getZoom() : 1.82;

    // Fade galaxy gracefully out when switched to Flat map or zoomed deep into local terrain
    const globeFade = !STATE.galaxyEnabled || !isGlobe
      ? 0
      : z <= 3.6 ? 1 : Math.max(0, 1 - (z - 3.6) / 1.9);

    ctx.fillStyle = "#02040A";
    ctx.fillRect(0, 0, vw, vh);

    if (globeFade > 0.01) {
      const c = STATE.mapReady ? map.getCenter() : { lng: 0, lat: 20 };
      const bearing = STATE.mapReady ? map.getBearing() : 0;
      const slowDrift = STATE.reducedMotion ? 0 : tSec * 0.0042; // 1500s cosmic orbit drift

      const cx = vw * 0.5;
      const cy = vh * 0.5;
      const halfSpan = Math.max(vw, vh) * 0.54;
      const zDelta = Math.max(-0.5, z - 1.82);

      // 1. Tiled procedural Milky Way & nebula panorama with smooth parallax + subtle scale breath
      const nebZoom = 1 + zDelta * 0.075;
      const drawW = Math.max(vw * 1.45, NEB_W * 0.92) * nebZoom;
      const drawH = Math.max(vh * 1.35, drawW * 0.5);
      const nebYaw = (((-c.lng * DEG * 0.30 + slowDrift) / TWO_PI) % 1 + 1) % 1;
      const ox = -nebYaw * drawW;
      const oy = cy - drawH * 0.5 + (c.lat / 90) * (drawH * 0.16);

      ctx.save();
      ctx.globalAlpha = globeFade * 0.96;
      for (const tile of [ox - drawW, ox, ox + drawW]) {
        if (tile + drawW < -20 || tile > vw + 20) continue;
        ctx.drawImage(nebCanvas, tile, oy, drawW, drawH);
      }
      ctx.restore();

      // 2. Distant telescopic spiral galaxies & globular clusters
      ctx.save();
      for (const d of deepSky) {
        const yaw = -c.lng * DEG * d.parallax + slowDrift * 1.2;
        const pitch = c.lat * DEG * d.parallax * 0.6;
        const pt = projectCelestial(d.ra, d.dec, yaw, pitch, 1 + zDelta * 0.08, cx, cy, halfSpan);
        if (pt.x < -80 || pt.x > vw + 80 || pt.y < -80 || pt.y > vh + 80) continue;
        drawDistantSpiral(pt.x, pt.y, d, globeFade);
      }
      ctx.restore();

      // 3. Multi-depth 3D parallax starfield with slow golden-ratio scintillation
      ctx.save();
      for (let i = 0; i < stars.length; i++) {
        const s = stars[i];
        const yaw = -c.lng * DEG * s.parallax + slowDrift * (1 + s.shell * 0.35) + bearing * DEG * 0.08;
        const pitch = c.lat * DEG * s.parallax * 0.58;
        const zScale = 1 + zDelta * s.zGain;
        const pt = projectCelestial(s.ra, s.dec, yaw, pitch, zScale, cx, cy, halfSpan);
        if (pt.x < -12 || pt.x > vw + 12 || pt.y < -12 || pt.y > vh + 12) continue;

        const w = TWO_PI / s.period;
        const twink = STATE.reducedMotion
          ? 1
          : 0.74 + 0.16 * Math.sin(tSec * w + s.phase) + 0.10 * Math.sin(tSec * w * 0.618 + s.phase * 1.7);
        const a = s.alpha * twink * globeFade;
        const [r, g, b] = s.col;

        if (s.shell >= 2) {
          // Soft luminous star corona for mid/foreground stars
          const hr = s.r * (s.shell === 3 ? 4.4 : 2.8);
          const sg = ctx.createRadialGradient(pt.x, pt.y, 0, pt.x, pt.y, hr);
          sg.addColorStop(0, `rgba(${r},${g},${b},${Math.min(1, a).toFixed(3)})`);
          sg.addColorStop(0.35, `rgba(${r},${g},${b},${(a * 0.34).toFixed(3)})`);
          sg.addColorStop(1, "rgba(0,0,0,0)");
          ctx.fillStyle = sg;
          ctx.beginPath();
          ctx.arc(pt.x, pt.y, hr, 0, TWO_PI);
          ctx.fill();

          if (s.spiked && twink > 0.84) {
            const arm = s.r * 3.8 * ((twink - 0.7) / 0.3);
            ctx.strokeStyle = `rgba(${r},${g},${b},${(a * 0.42).toFixed(3)})`;
            ctx.lineWidth = 0.7;
            ctx.beginPath();
            ctx.moveTo(pt.x - arm, pt.y); ctx.lineTo(pt.x + arm, pt.y);
            ctx.moveTo(pt.x, pt.y - arm); ctx.lineTo(pt.x, pt.y + arm);
            ctx.stroke();
          }
        }

        ctx.fillStyle = `rgba(${r},${g},${b},${Math.min(1, a * 1.1).toFixed(3)})`;
        ctx.beginPath();
        ctx.arc(pt.x, pt.y, s.r * (0.85 + 0.15 * twink), 0, TWO_PI);
        ctx.fill();
      }
      ctx.restore();

      // 4. Subtle Rayleigh deep-space ambient bloom cradling the center of the globe stage
      if (z < 3.0) {
        const limbR = Math.min(vw, vh) * (0.34 + Math.max(0, z - 1.4) * 0.12);
        const lg = ctx.createRadialGradient(cx, cy, limbR * 0.65, cx, cy, limbR * 1.65);
        lg.addColorStop(0, `rgba(38, 92, 168, ${(0.22 * globeFade).toFixed(3)})`);
        lg.addColorStop(0.5, `rgba(32, 48, 108, ${(0.09 * globeFade).toFixed(3)})`);
        lg.addColorStop(1, "rgba(0,0,0,0)");
        ctx.fillStyle = lg;
        ctx.beginPath();
        ctx.arc(cx, cy, limbR * 1.65, 0, TWO_PI);
        ctx.fill();
      }

      // 5. Rare whisper-faint distant micro-meteor streak across empty deep space
      if (!STATE.reducedMotion) {
        if (!meteor && tSec >= nextMeteorAt) {
          const leftSide = rand() < 0.5;
          const sx = leftSide ? vw * (0.06 + rand() * 0.24) : vw * (0.72 + rand() * 0.22);
          const sy = vh * (0.10 + rand() * 0.38);
          const ang = (leftSide ? 0.35 : Math.PI - 0.35) + (rand() - 0.5) * 0.35;
          meteor = { t0: tSec, dur: 1.5, sx, sy, dx: Math.cos(ang) * 140, dy: Math.sin(ang) * 140 };
          nextMeteorAt = tSec + 14 + rand() * 14;
        }
        if (meteor) {
          const u = (tSec - meteor.t0) / meteor.dur;
          if (u >= 1) {
            meteor = null;
          } else {
            const ease = 1 - Math.pow(1 - u, 2);
            const fade = Math.sin(u * Math.PI) * globeFade;
            const hx = meteor.sx + meteor.dx * ease;
            const hy = meteor.sy + meteor.dy * ease;
            const tx = meteor.sx + meteor.dx * Math.max(0, ease - 0.24);
            const ty = meteor.sy + meteor.dy * Math.max(0, ease - 0.24);
            const mg = ctx.createLinearGradient(tx, ty, hx, hy);
            mg.addColorStop(0, "rgba(184, 212, 255, 0)");
            mg.addColorStop(1, `rgba(244, 247, 255, ${(0.55 * fade).toFixed(3)})`);
            ctx.strokeStyle = mg;
            ctx.lineWidth = 1.1;
            ctx.beginPath();
            ctx.moveTo(tx, ty);
            ctx.lineTo(hx, hy);
            ctx.stroke();
          }
        }
      }
    }

    rafId = requestAnimationFrame(render);
  }

  resize();
  window.addEventListener("resize", resize);
  rafId = requestAnimationFrame(render);

  return { resize, destroy: () => cancelAnimationFrame(rafId) };
}
