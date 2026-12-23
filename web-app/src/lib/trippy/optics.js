import {
  STATE,
  subsolarPoint,
  solarElevationDeg,
  hemisphereFactor,
  splitAntimeridian,
  greatCircleSegments,
  modelErr,
  floatColor,
  windColorRgb,
  sampleJetWind,
} from "./state.js";

const TWO_PI = Math.PI * 2;
const DEG = Math.PI / 180;

export function createOpticsEngine(map) {
  const jetCanvas = document.getElementById("jetCanvas");
  const jetCtx = jetCanvas.getContext("2d");
  const optCanvas = document.getElementById("opticsCanvas");
  const optCtx = optCanvas.getContext("2d");

  let vw = 0, vh = 0, dpr = 1;
  let lastCamKey = "";
  let camQuietFrames = 0;

  const PARTICLE_COUNT = 2100;
  const particles = Array.from({ length: PARTICLE_COUNT }, () => spawnParticle(true));

  function spawnParticle(initial = false) {
    let lon, lat;
    const z = STATE.mapReady ? map.getZoom() : 1.8;
    if (!initial && z > 2.6 && Math.random() < 0.76) {
      const b = map.getBounds();
      const west = b.getWest(), east = b.getEast();
      const south = Math.max(-70, b.getSouth() - 4), north = Math.min(74, b.getNorth() + 4);
      const spanLon = east >= west ? (east - west) : (360 - west + east);
      lon = west + Math.random() * Math.min(360, spanLon + 12) - 6;
      if (lon > 180) lon -= 360;
      if (lon < -180) lon += 360;
      lat = south + Math.random() * Math.max(4, north - south);
    } else {
      const r = Math.random();
      if (r < 0.72) {
        const hemi = Math.random() < 0.56 ? 1 : -1;
        lat = hemi * (18 + Math.random() * 48);
      } else {
        lat = -68 + Math.random() * 140;
      }
      lon = -180 + Math.random() * 360;
    }
    return {
      lon,
      lat,
      age: initial ? Math.random() * 140 : 0,
      maxAge: 95 + Math.random() * 135,
    };
  }

  function resize() {
    dpr = Math.min(window.devicePixelRatio || 1, 2);
    const rect = map.getContainer().getBoundingClientRect();
    vw = Math.max(1, Math.round(rect.width));
    vh = Math.max(1, Math.round(rect.height));
    for (const c of [jetCanvas, optCanvas]) {
      c.width = Math.round(vw * dpr);
      c.height = Math.round(vh * dpr);
      c.style.width = `${vw}px`;
      c.style.height = `${vh}px`;
    }
    jetCtx.setTransform(dpr, 0, 0, dpr, 0, 0);
    optCtx.setTransform(dpr, 0, 0, dpr, 0, 0);
    jetCtx.clearRect(0, 0, vw, vh);
  }

  function clearJet() {
    jetCtx.clearRect(0, 0, vw, vh);
  }

  function drawBloom(ctx, x, y, r, rgb, alpha) {
    if (!Number.isFinite(x) || !Number.isFinite(y) || !Number.isFinite(r) || alpha <= 0.004 || r < 0.5) return;
    const g = ctx.createRadialGradient(x, y, 0, x, y, r);
    g.addColorStop(0, `rgba(${rgb[0]},${rgb[1]},${rgb[2]},${Math.min(1, alpha).toFixed(3)})`);
    g.addColorStop(0.32, `rgba(${rgb[0]},${rgb[1]},${rgb[2]},${(alpha * 0.42).toFixed(3)})`);
    g.addColorStop(0.7, `rgba(${rgb[0]},${rgb[1]},${rgb[2]},${(alpha * 0.11).toFixed(3)})`);
    g.addColorStop(1, `rgba(${rgb[0]},${rgb[1]},${rgb[2]},0)`);
    ctx.fillStyle = g;
    ctx.beginPath();
    ctx.arc(x, y, r, 0, TWO_PI);
    ctx.fill();
  }

  function drawBeamCone(ctx, x, y, ang, halfSpread, len, rgb, alpha) {
    if (alpha <= 0.004 || len < 4) return;
    for (let s = 0; s < 3; s++) {
      const spread = halfSpread * (1.28 - s * 0.28);
      const r = len * (0.72 + s * 0.15);
      const a = alpha * (s === 0 ? 0.32 : s === 1 ? 0.45 : 0.65);
      const ex = x + Math.cos(ang) * r;
      const ey = y + Math.sin(ang) * r;
      const g = ctx.createLinearGradient(x, y, ex, ey);
      g.addColorStop(0, `rgba(${rgb[0]},${rgb[1]},${rgb[2]},${a.toFixed(3)})`);
      g.addColorStop(0.45, `rgba(${rgb[0]},${rgb[1]},${rgb[2]},${(a * 0.36).toFixed(3)})`);
      g.addColorStop(1, `rgba(${rgb[0]},${rgb[1]},${rgb[2]},0)`);
      ctx.fillStyle = g;
      ctx.beginPath();
      ctx.moveTo(x, y);
      ctx.arc(x, y, r, ang - spread, ang + spread);
      ctx.closePath();
      ctx.fill();
    }
  }

  // Organic Deepstambh-inspired asymmetric rhythms (golden-ratio dual harmonics + eased pulse-with-rest)
  function organicSwell(tSec, phase, periodSec = 20) {
    const w = TWO_PI / periodSec;
    return 0.72 + 0.16 * Math.sin(tSec * w + phase) + 0.12 * Math.sin(tSec * w * 0.6180339 + phase * 1.7);
  }

  // Eased ripple cycle with a calm dark rest window (activeFrac = portion of cycle spent expanding)
  function restedCycle(tSec, phase, periodSec, activeFrac = 0.62) {
    const raw = (((tSec / periodSec) + phase / TWO_PI) % 1 + 1) % 1;
    if (raw > activeFrac) return null;
    const u = raw / activeFrac;
    const ease = 1 - Math.pow(1 - u, 3);
    const fade = Math.sin(u * Math.PI);
    return { u, ease, fade };
  }

  // Delicate 4-point optical diffraction glint (slow rare shimmer on sunlit lanterns & mega-ears)
  function drawStarGlint(ctx, x, y, armLen, rgb, alpha) {
    if (alpha <= 0.01 || armLen < 2) return;
    ctx.save();
    ctx.strokeStyle = `rgba(${rgb[0]},${rgb[1]},${rgb[2]},${alpha.toFixed(3)})`;
    ctx.lineWidth = 0.9;
    ctx.beginPath();
    ctx.moveTo(x - armLen, y); ctx.lineTo(x + armLen, y);
    ctx.moveTo(x, y - armLen); ctx.lineTo(x, y + armLen);
    const d = armLen * 0.42;
    ctx.moveTo(x - d, y - d); ctx.lineTo(x + d, y + d);
    ctx.moveTo(x - d, y + d); ctx.lineTo(x + d, y - d);
    ctx.stroke();
    ctx.restore();
  }

  function makeProjector() {
    const c = map.getCenter();
    const z = map.getZoom();
    const isGlobe = STATE.projection === "globe";
    return {
      z,
      isGlobe,
      cLng: c.lng,
      cLat: c.lat,
      proj(lon, lat) {
        const vis = hemisphereFactor(lon, lat, c.lng, c.lat, z, isGlobe);
        if (vis <= 0.005) return null;
        const p = map.project([lon, lat]); if (!Number.isFinite(p.x) || !Number.isFinite(p.y)) return { x: -9999, y: -9999, vis: 0 };
        if (!Number.isFinite(p.x) || !Number.isFinite(p.y)) return null;
        return { x: p.x, y: p.y, vis };
      },
    };
  }

  function onScreen(p, pad = 90) {
    return p && p.x >= -pad && p.x <= vw + pad && p.y >= -pad && p.y <= vh + pad;
  }

  // Slow-motion bioluminescent 250 hPa jet stream fluid ribbons
  function renderJet(dtSec, P) {
    if (STATE.flowMode === "off" || !STATE.jetGrid) {
      jetCtx.clearRect(0, 0, vw, vh);
      return;
    }

    const camKey = `${P.cLng.toFixed(3)},${P.cLat.toFixed(3)},${P.z.toFixed(3)},${map.getPitch().toFixed(2)},${map.getBearing().toFixed(2)},${P.isGlobe}`;
    const moved = camKey !== lastCamKey;
    lastCamKey = camKey;

    const vivid = STATE.flowMode === "vivid";
    if (moved) {
      camQuietFrames = 0;
      jetCtx.clearRect(0, 0, vw, vh);
    } else {
      camQuietFrames++;
      jetCtx.save();
      jetCtx.globalCompositeOperation = "destination-out";
      jetCtx.fillStyle = vivid ? "rgba(0,0,0,0.022)" : "rgba(0,0,0,0.048)";
      jetCtx.fillRect(0, 0, vw, vh);
      jetCtx.restore();
    }

    const speedK = STATE.reducedMotion ? 0 : (vivid ? 0.0036 : 0.0024) * dtSec;
    const stepDeg = Math.max(0.28, Math.min(1.65, 2.2 / Math.pow(1.42, P.z - 1.5)));
    const count = vivid ? PARTICLE_COUNT : Math.round(PARTICLE_COUNT * 0.62);

    jetCtx.save();
    jetCtx.globalCompositeOperation = vivid ? "lighter" : "source-over";
    jetCtx.lineCap = "round";

    for (let i = 0; i < count; i++) {
      const pt = particles[i];
      pt.age += dtSec * 6.2;
      if (pt.age > pt.maxAge) {
        particles[i] = spawnParticle(false);
        continue;
      }

      const w0 = sampleJetWind(pt.lat, pt.lon);
      if (!w0 || w0.spd < 8) {
        particles[i] = spawnParticle(false);
        continue;
      }

      const cosLat = Math.max(0.25, Math.cos(pt.lat * DEG));
      const oldLon = pt.lon;
      const oldLat = pt.lat;

      pt.lon += (w0.u * speedK) / cosLat;
      pt.lat += w0.v * speedK;
      if (pt.lon > 180) pt.lon -= 360;
      if (pt.lon < -180) pt.lon += 360;
      if (pt.lat > 74 || pt.lat < -70) {
        particles[i] = spawnParticle(false);
        continue;
      }

      const p0 = P.proj(oldLon, oldLat);
      if (!onScreen(p0, 30)) continue;

      const lifeFade = Math.sin((pt.age / pt.maxAge) * Math.PI);
      const spdNorm = Math.min(1, w0.spd / 128);
      const rgb = windColorRgb(w0.spd);

      if (moved || camQuietFrames < 6) {
        let lx = oldLon, ly = oldLat;
        const pts = [p0];
        for (let s = 0; s < 3; s++) {
          const ws = sampleJetWind(ly, lx);
          if (!ws || ws.spd < 6) break;
          const cl = Math.max(0.25, Math.cos(ly * DEG));
          lx += (ws.u / Math.max(18, ws.spd)) * stepDeg * (0.55 + spdNorm * 0.9) / cl;
          ly += (ws.v / Math.max(18, ws.spd)) * stepDeg * (0.55 + spdNorm * 0.9);
          const ps = P.proj(lx, ly);
          if (!ps || Math.hypot(ps.x - pts[pts.length - 1].x, ps.y - pts[pts.length - 1].y) > 90) break;
          pts.push(ps);
        }
        if (pts.length >= 2) {
          const a = (vivid ? 0.16 + spdNorm * 0.36 : 0.08 + spdNorm * 0.16) * lifeFade * p0.vis;
          jetCtx.strokeStyle = `rgba(${rgb[0]},${rgb[1]},${rgb[2]},${a.toFixed(3)})`;
          jetCtx.lineWidth = (vivid ? 1.1 : 0.85) + spdNorm * 1.15;
          jetCtx.beginPath();
          jetCtx.moveTo(pts[0].x, pts[0].y);
          for (let k = 1; k < pts.length; k++) jetCtx.lineTo(pts[k].x, pts[k].y);
          jetCtx.stroke();
        }
      } else {
        const p1 = P.proj(pt.lon, pt.lat);
        if (!p1) continue;
        const segLen = Math.hypot(p1.x - p0.x, p1.y - p0.y);
        if (segLen < 0.15 || segLen > 48) continue;
        const a = (vivid ? 0.16 + spdNorm * 0.38 : 0.09 + spdNorm * 0.18) * lifeFade * Math.min(p0.vis, p1.vis);
        jetCtx.strokeStyle = `rgba(${rgb[0]},${rgb[1]},${rgb[2]},${a.toFixed(3)})`;
        jetCtx.lineWidth = (vivid ? 1.05 : 0.8) + spdNorm * 1.15;
        jetCtx.beginPath();
        jetCtx.moveTo(p0.x, p0.y);
        jetCtx.lineTo(p1.x, p1.y);
        jetCtx.stroke();
      }
    }
    jetCtx.restore();
  }

  // Real-time astronomical twilight terminator wave
  function renderTwilightTerminator(tSec, P, sun) {
    if (!STATE.twilight) return;
    const tanDecl = Math.tan(sun.declRad);
    if (Math.abs(tanDecl) < 0.008) return;

    const lonStep = P.z >= 3.5 ? 0.5 : 2.0;
    const rawPts = [];
    for (let lon = -180; lon <= 180; lon += lonStep) {
      const ha = (lon - sun.lon) * DEG;
      const lat = Math.atan(-Math.cos(ha) / tanDecl) / DEG;
      rawPts.push([lon, Math.max(-84, Math.min(84, lat))]);
    }

    const jumpMax = Math.max(260, vw * 0.45);
    const runs = [];
    let cur = [];
    for (const [lon, lat] of rawPts) {
      const p = P.proj(lon, lat);
      if (!p || p.vis < 0.06) {
        if (cur.length >= 2) runs.push(cur);
        cur = [];
        continue;
      }
      if (cur.length && Math.hypot(p.x - cur[cur.length - 1].x, p.y - cur[cur.length - 1].y) > jumpMax) {
        if (cur.length >= 2) runs.push(cur);
        cur = [];
      }
      cur.push(p);
    }
    if (cur.length >= 2) runs.push(cur);

    if (runs.length) {
      optCtx.save();
      optCtx.globalCompositeOperation = "lighter";
      optCtx.lineCap = "round";
      optCtx.lineJoin = "round";
      const breathe = 0.86 + 0.14 * Math.sin(tSec * 0.19);

      for (const run of runs) {
        optCtx.strokeStyle = `rgba(129, 140, 248, ${(0.065 * breathe).toFixed(3)})`;
        optCtx.lineWidth = 16;
        optCtx.beginPath();
        run.forEach((pt, i) => (i === 0 ? optCtx.moveTo(pt.x, pt.y) : optCtx.lineTo(pt.x, pt.y)));
        optCtx.stroke();

        optCtx.strokeStyle = `rgba(244, 162, 130, ${(0.105 * breathe).toFixed(3)})`;
        optCtx.lineWidth = 4.5;
        optCtx.beginPath();
        run.forEach((pt, i) => (i === 0 ? optCtx.moveTo(pt.x, pt.y) : optCtx.lineTo(pt.x, pt.y)));
        optCtx.stroke();

        optCtx.strokeStyle = `rgba(245, 227, 174, ${(0.30 * breathe).toFixed(3)})`;
        optCtx.lineWidth = 1.2;
        optCtx.setLineDash([5, 7]);
        optCtx.beginPath();
        run.forEach((pt, i) => (i === 0 ? optCtx.moveTo(pt.x, pt.y) : optCtx.lineTo(pt.x, pt.y)));
        optCtx.stroke();
        optCtx.setLineDash([]);
      }

      const sp = P.proj(sun.lon, sun.lat);
      if (onScreen(sp, 40) && sp.vis > 0.25) {
        drawBloom(optCtx, sp.x, sp.y, 28, [245, 227, 174], 0.24 * sp.vis * breathe);
        optCtx.strokeStyle = `rgba(245, 227, 174, ${(0.36 * sp.vis).toFixed(3)})`;
        optCtx.lineWidth = 1;
        optCtx.beginPath();
        optCtx.arc(sp.x, sp.y, 6, 0, TWO_PI);
        optCtx.moveTo(sp.x - 10, sp.y); optCtx.lineTo(sp.x - 4, sp.y);
        optCtx.moveTo(sp.x + 4, sp.y); optCtx.lineTo(sp.x + 10, sp.y);
        optCtx.moveTo(sp.x, sp.y - 10); optCtx.lineTo(sp.x, sp.y - 4);
        optCtx.moveTo(sp.x, sp.y + 4); optCtx.lineTo(sp.x, sp.y + 10);
        optCtx.stroke();
      }
      optCtx.restore();
    }
  }

  function renderOptics(tSec, P) {
    optCtx.clearRect(0, 0, vw, vh);
    const sun = subsolarPoint();

    renderTwilightTerminator(tSec, P, sun);

    const { floats, sondes, rx } = STATE.visible;
    const sel = STATE.selected;
    const hov = STATE.hovered;
    const isRxMode = STATE.mission === "rx_mesh";
    const isSondeMode = STATE.mission === "active_soundings";
    const isFloatMode = STATE.mission === "circumnavigators" || STATE.mission === "model_divergence";
    const z = P.z;

    // 1. GROUND RX MESH — Deepstambh Turning Optical Fresnel Sweeps & Constellation Web
    if (STATE.layers.rx && rx.length) {
      const rxVisPts = [];
      optCtx.save();
      optCtx.globalCompositeOperation = "lighter";
      const rxZoomScale = Math.min(1.5, Math.max(0.62, (z - 0.85) / 2.9));

      for (let i = 0; i < rx.length; i++) {
        const r = rx[i];
        const p = P.proj(r.lon, r.lat);
        if (!onScreen(p, 140)) continue;

        const isSel = sel?.kind === "rx" && sel.id === r.id;
        const isHov = hov?.kind === "rx" && hov.id === r.id;
        const weight = Math.min(1, Math.log10(Math.max(10, r.spots_24h)) / 4.8);
        const breathe = organicSwell(tSec, r._ph, 26 + (1 - weight) * 16);
        // Rare gentle firefly decode shimmer (mirrors 2-min WSPR packets arriving asynchronously!)
        const glintCyc = !STATE.reducedMotion ? restedCycle(tSec, r._ph * 2.3, 28 + (r._ph * 4.5), 0.16) : null;
        const glintBoost = glintCyc ? glintCyc.fade * (isRxMode ? 0.42 : 0.24) : 0;
        const isHub = STATE.rxTopIds.has(r.id);

        if (isRxMode || isHub || isSel || isHov) {
          rxVisPts.push({ r, p, weight, isSel, isHov, isHub });
        }

        const poolR = (isSel ? 30 : isRxMode ? 5.8 + weight * 9.8 : 3.2 + weight * 5.8) * rxZoomScale;
        const poolA = ((isSel ? 0.56 : isRxMode ? 0.13 + weight * 0.24 : 0.062 + weight * 0.14) * breathe + glintBoost * 0.35) * p.vis;
        drawBloom(optCtx, p.x, p.y, poolR * (1 + glintBoost * 0.45), [45, 212, 191], poolA);
        if (glintCyc && (isRxMode || isHub)) {
          drawStarGlint(optCtx, p.x, p.y, (5 + weight * 6) * rxZoomScale * glintCyc.fade, [167, 243, 208], glintCyc.fade * 0.55 * p.vis);
        }

        if (isSel || isHov || (isHub && (isRxMode || z >= 1.9))) {
          // Deepstambh ultra-calm Fresnel rotation (48s to 84s per turn, asymmetric 142-deg secondary lens!)
          const rotPeriod = isSel ? 48 : 54 + (r._ph / TWO_PI) * 32;
          const dir = r._ph > Math.PI ? 1 : -1;
          const beamAng = (STATE.reducedMotion ? 0 : dir * (tSec * TWO_PI) / rotPeriod) + r._ph;
          const beamLen = isSel
            ? 122 * Math.max(1, rxZoomScale)
            : isHov
              ? 86 * Math.max(0.9, rxZoomScale)
              : (isRxMode ? 60 : 40) * rxZoomScale * (0.68 + 0.42 * weight);
          const spread = isSel ? 0.23 : 0.20;
          const alpha = (isSel ? 0.54 : isHov ? 0.40 : isRxMode ? 0.24 : 0.14) * (0.88 + 0.12 * breathe) * p.vis;

          drawBeamCone(optCtx, p.x, p.y, beamAng, spread, beamLen, [94, 234, 212], alpha);
          drawBeamCone(optCtx, p.x, p.y, beamAng + 2.48, spread * 0.68, beamLen * 0.66, [129, 140, 248], alpha * 0.56);

          if (!STATE.reducedMotion && (isSel || (isRxMode && weight > 0.72))) {
            const son = restedCycle(tSec, r._ph, isSel ? 13 : 18, 0.64);
            if (son) {
              const rr = 8 + son.ease * (isSel ? 104 : 50) * rxZoomScale;
              optCtx.strokeStyle = `rgba(94, 234, 212, ${(son.fade * (isSel ? 0.30 : 0.15) * p.vis).toFixed(3)})`;
              optCtx.lineWidth = isSel ? 1.15 : 0.8;
              optCtx.beginPath();
              optCtx.arc(p.x, p.y, rr, 0, TWO_PI);
              optCtx.stroke();
            }
          }
        }
      }

      if (isRxMode && rxVisPts.length > 1) {
        const hubs = rxVisPts.filter((d) => d.isHub || d.weight > 0.76).slice(0, 56);
        optCtx.lineWidth = 0.75;
        for (let i = 0; i < hubs.length; i++) {
          let links = 0;
          for (let j = i + 1; j < hubs.length && links < 2; j++) {
            const dist = Math.hypot(hubs[j].p.x - hubs[i].p.x, hubs[j].p.y - hubs[i].p.y);
            if (dist > 18 && dist < 138) {
              const fa = (1 - dist / 138) * 0.20 * Math.min(hubs[i].p.vis, hubs[j].p.vis);
              optCtx.strokeStyle = `rgba(94, 234, 212, ${fa.toFixed(3)})`;
              optCtx.beginPath();
              optCtx.moveTo(hubs[i].p.x, hubs[i].p.y);
              optCtx.lineTo(hubs[j].p.x, hubs[j].p.y);
              optCtx.stroke();
              links++;
            }
          }
        }
      }
      optCtx.restore();

      optCtx.save();
      for (const r of rx) {
        const p = P.proj(r.lon, r.lat);
        if (!onScreen(p, 110)) continue;
        const isSel = sel?.kind === "rx" && sel.id === r.id;
        const weight = Math.min(1, Math.log10(Math.max(10, r.spots_24h)) / 4.8);

        if (isSel) {
          optCtx.setLineDash([2, 5]);
          for (const rr of [36, 78, 132]) {
            optCtx.strokeStyle = `rgba(94, 234, 212, ${((rr === 132 ? 0.2 : 0.38) * p.vis).toFixed(3)})`;
            optCtx.lineWidth = 1;
            optCtx.beginPath();
            optCtx.arc(p.x, p.y, rr, 0, TWO_PI);
            optCtx.stroke();
          }
          optCtx.setLineDash([]);
          optCtx.strokeStyle = "#5EEAD4";
          optCtx.lineWidth = 1.5;
          optCtx.beginPath();
          optCtx.moveTo(p.x - 7, p.y); optCtx.lineTo(p.x + 7, p.y);
          optCtx.moveTo(p.x, p.y - 7); optCtx.lineTo(p.x, p.y + 7);
          optCtx.stroke();
          optCtx.fillStyle = "#FAF6EA";
          optCtx.beginPath(); optCtx.arc(p.x, p.y, 2.7, 0, TWO_PI); optCtx.fill();

          const heardFloats = (STATE.fleet?.balloons || []).filter((b) =>
            (b.uploaders || []).some((u) => (u.callsign || "").toUpperCase() === r.callsign.toUpperCase())
          );
          if (heardFloats.length) {
            optCtx.save();
            optCtx.globalCompositeOperation = "lighter";
            for (const hf of heardFloats.slice(0, 12)) {
              const segs = greatCircleSegments(hf.lat, hf.lon, r.lat, r.lon, 28);
              for (const seg of segs) {
                const pts = seg.map(([lo, la]) => P.proj(lo, la)).filter(Boolean);
                if (pts.length < 2) continue;
                optCtx.strokeStyle = "rgba(94, 234, 212, 0.38)";
                optCtx.lineWidth = 1.1;
                optCtx.setLineDash([3, 5]);
                optCtx.beginPath();
                pts.forEach((pt, idx) => (idx === 0 ? optCtx.moveTo(pt.x, pt.y) : optCtx.lineTo(pt.x, pt.y)));
                optCtx.stroke();
              }
            }
            optCtx.setLineDash([]);
            optCtx.restore();
          }
        } else if (isRxMode || z >= 3.6) {
          const arm = 2.1 + weight * 1.9;
          const a = (isRxMode ? 0.32 + 0.44 * weight : 0.16 + 0.24 * weight) * p.vis;
          optCtx.strokeStyle = `rgba(94, 234, 212, ${a.toFixed(3)})`;
          optCtx.lineWidth = 1;
          optCtx.beginPath();
          optCtx.moveTo(p.x - arm, p.y); optCtx.lineTo(p.x + arm, p.y);
          optCtx.moveTo(p.x, p.y - arm); optCtx.lineTo(p.x, p.y + arm);
          optCtx.stroke();
        } else {
          const a = (0.20 + 0.34 * weight) * p.vis;
          optCtx.fillStyle = `rgba(94, 234, 212, ${a.toFixed(3)})`;
          optCtx.fillRect(p.x - 0.8, p.y - 0.8, 1.6, 1.6);
        }
      }
      optCtx.restore();
    }

    // 2. SYNOPTIC RADIOSONDES — Vertical Luminous Sounding Spires (0 -> 35 km)
    if (STATE.layers.sondes && sondes.length) {
      const spireScale = Math.min(1.65, Math.max(0.68, (z - 0.9) / 3.0));

      optCtx.save();
      optCtx.globalCompositeOperation = "lighter";
      for (const s of sondes) {
        const p = P.proj(s.lon, s.lat);
        if (!onScreen(p, 70)) continue;
        const isSel = sel?.kind === "sonde" && sel.id === s.id;
        const altKm = Math.max(0, Math.min(36, (s.alt_m || 0) / 1000));
        const liveAir = s.phase === "ascending" || s.phase === "burst_float" || s.phase === "descending";
        const spireH = liveAir ? Math.max(9, altKm * 1.28 * spireScale) : 0;
        const tipY = p.y - spireH;

        if (isSel || s.phase === "ascending" || s.phase === "burst_float") {
          const rgb = s.phase === "ascending" ? [52, 211, 153] : s.phase === "burst_float" ? [125, 211, 252] : [165, 180, 252];
          const pulse = organicSwell(tSec, s._ph, 16);
          drawBloom(optCtx, p.x, tipY, isSel ? 28 : (isSondeMode ? 14 : 9) * spireScale, rgb, (isSel ? 0.68 : 0.38) * pulse * p.vis);
        }
      }
      optCtx.restore();

      optCtx.save();
      for (const s of sondes) {
        const p = P.proj(s.lon, s.lat);
        if (!onScreen(p, 70)) continue;
        const isSel = sel?.kind === "sonde" && sel.id === s.id;
        const altKm = Math.max(0, Math.min(36, (s.alt_m || 0) / 1000));
        const liveAir = s.phase === "ascending" || s.phase === "burst_float" || s.phase === "descending";

        if (liveAir && (isSel || isSondeMode || z >= 2.4 || s.phase === "ascending")) {
          const spireH = Math.max(10, altKm * 1.28 * spireScale);
          const tipY = p.y - spireH;
          const col = STATE.mission === "model_divergence"
            ? floatColor(modelErr(s)).hex
            : s.phase === "ascending" ? "#34D399"
            : s.phase === "burst_float" ? "#7DD3FC"
            : "#A5B4FC";

          optCtx.fillStyle = `rgba(210, 226, 255, ${(0.22 * p.vis).toFixed(3)})`;
          optCtx.beginPath();
          optCtx.ellipse(p.x, p.y, 2.8, 1.2, 0, 0, TWO_PI);
          optCtx.fill();

          const sg = optCtx.createLinearGradient(p.x, p.y, p.x, tipY);
          sg.addColorStop(0, `rgba(148, 163, 184, ${(0.12 * p.vis).toFixed(3)})`);
          sg.addColorStop(1, col);
          optCtx.strokeStyle = sg;
          optCtx.lineWidth = isSel ? 2.1 : 1.15;
          optCtx.beginPath();
          optCtx.moveTo(p.x, p.y);
          optCtx.lineTo(p.x, tipY);
          optCtx.stroke();

          if (spireH > 22 && (isSel || isSondeMode || z >= 3.5)) {
            optCtx.strokeStyle = `rgba(238, 243, 250, ${(0.24 * p.vis).toFixed(3)})`;
            optCtx.lineWidth = 0.8;
            for (let km = 10; km < altKm - 2; km += 10) {
              const ty = p.y - (km / Math.max(1, altKm)) * spireH;
              optCtx.beginPath();
              optCtx.moveTo(p.x - 2.4, ty);
              optCtx.lineTo(p.x + 2.4, ty);
              optCtx.stroke();
            }
          }

          if (!STATE.reducedMotion && (isSel || s.phase === "ascending" || isSondeMode)) {
            // Graceful 9s to 15s rising lantern bead with a luminous wake tail along the sounding spire
            const climbPeriod = Math.max(8.5, Math.min(16, 62 / Math.max(3, Math.abs(s.vel_v_ms || 5))));
            const cyc = restedCycle(tSec, s._ph, climbPeriod, 0.78);
            if (cyc) {
              const f = s.phase === "descending" ? 1 - cyc.u : cyc.u;
              const fTail = s.phase === "descending" ? Math.min(1, f + 0.22) : Math.max(0, f - 0.22);
              const by = p.y - f * spireH;
              const tyTail = p.y - fTail * spireH;
              const bg = optCtx.createLinearGradient(p.x, tyTail, p.x, by);
              bg.addColorStop(0, "rgba(167, 243, 208, 0)");
              bg.addColorStop(1, s.phase === "ascending" ? `rgba(167, 243, 208, ${(0.85 * cyc.fade).toFixed(3)})` : `rgba(199, 210, 254, ${(0.75 * cyc.fade).toFixed(3)})`);
              optCtx.strokeStyle = bg;
              optCtx.lineWidth = isSel ? 2.4 : 1.6;
              optCtx.beginPath();
              optCtx.moveTo(p.x, tyTail);
              optCtx.lineTo(p.x, by);
              optCtx.stroke();
              optCtx.fillStyle = s.phase === "ascending" ? "#ECFDF5" : "#E0E7FF";
              optCtx.beginPath();
              optCtx.arc(p.x, by, (isSel ? 2.0 : 1.25) * (0.65 + 0.35 * cyc.fade), 0, TWO_PI);
              optCtx.fill();
            }
          }

          const sz = isSel ? 5.2 : 3.5;
          optCtx.fillStyle = col;
          if (s.phase === "ascending") {
            optCtx.beginPath();
            optCtx.moveTo(p.x, tipY - sz);
            optCtx.lineTo(p.x - sz * 0.82, tipY + sz * 0.65);
            optCtx.lineTo(p.x + sz * 0.82, tipY + sz * 0.65);
            optCtx.closePath();
            optCtx.fill();
          } else if (s.phase === "descending") {
            optCtx.beginPath();
            optCtx.moveTo(p.x, tipY + sz);
            optCtx.lineTo(p.x - sz * 0.78, tipY - sz * 0.6);
            optCtx.lineTo(p.x + sz * 0.78, tipY - sz * 0.6);
            optCtx.closePath();
            optCtx.fill();
          } else {
            const bc = !STATE.reducedMotion ? restedCycle(tSec, s._ph, 11, 0.65) : null;
            if (bc) {
              const burstR = 4 + bc.ease * 16;
              optCtx.strokeStyle = `rgba(125, 211, 252, ${(0.52 * bc.fade * p.vis).toFixed(3)})`;
              optCtx.lineWidth = 1.1;
              optCtx.beginPath();
              optCtx.arc(p.x, tipY, burstR, 0, TWO_PI);
              optCtx.stroke();
            }
            optCtx.beginPath();
            optCtx.arc(p.x, tipY, 3.2, 0, TWO_PI);
            optCtx.fill();
          }

          if (isSel && s.uploaders?.[0]?.lat != null) {
            const rxp = P.proj(s.uploaders[0].lon, s.uploaders[0].lat);
            if (rxp) {
              optCtx.strokeStyle = "rgba(52, 211, 153, 0.55)";
              optCtx.lineWidth = 1.2;
              optCtx.setLineDash([3, 4]);
              optCtx.beginPath();
              optCtx.moveTo(p.x, tipY);
              optCtx.lineTo(rxp.x, rxp.y);
              optCtx.stroke();
              optCtx.setLineDash([]);
            }
          }
        } else {
          const r = isSel ? 4.2 : 2.1;
          optCtx.fillStyle = isSel ? "#FAF6EA" : `rgba(148, 163, 184, ${(0.34 * p.vis).toFixed(3)})`;
          optCtx.beginPath();
          optCtx.moveTo(p.x, p.y - r);
          optCtx.lineTo(p.x + r, p.y);
          optCtx.lineTo(p.x, p.y + r);
          optCtx.lineTo(p.x - r, p.y);
          optCtx.closePath();
          optCtx.fill();
        }
      }
      optCtx.restore();
    }

    // 3. SOLAR PICO FLOATS — Stratospheric Lanterns, Silk Wakes & Chromatic Halos
    if (STATE.layers.floats && floats.length) {
      const liftScale = Math.min(1.6, Math.max(0.7, (z - 0.9) / 2.8));

      if (STATE.layers.trails) {
        optCtx.save();
        optCtx.globalCompositeOperation = "lighter";
        optCtx.lineCap = "round";
        for (const b of floats) {
          if (!b.trail || b.trail.length < 2) continue;
          const isSel = sel?.kind === "float" && sel.id === b.id;
          const fc = floatColor(modelErr(b));
          const segs = splitAntimeridian(b.trail);
          for (const seg of segs) {
            for (let i = 1; i < seg.length; i++) {
              const pA = P.proj(seg[i - 1][0], seg[i - 1][1]);
              const pB = P.proj(seg[i][0], seg[i][1]);
              if (!pA || !pB) continue;
              if (Math.hypot(pB.x - pA.x, pB.y - pA.y) > 220) continue;
              const frac = i / (seg.length - 1);
              const vis = Math.min(pA.vis, pB.vis);
              const alpha = (isSel ? 0.14 + 0.72 * frac : 0.045 + 0.36 * frac) * vis;
              optCtx.strokeStyle = `rgba(${fc.rgb[0]},${fc.rgb[1]},${fc.rgb[2]},${alpha.toFixed(3)})`;
              optCtx.lineWidth = isSel ? 1.1 + 2.3 * frac : 0.65 + 1.35 * frac;
              optCtx.beginPath();
              optCtx.moveTo(pA.x, pA.y);
              optCtx.lineTo(pB.x, pB.y);
              optCtx.stroke();
            }
          }
        }
        optCtx.restore();
      }

      if (sel?.kind === "float") {
        const b = sel.data;
        const trk = STATE.selectedTrack;
        const bLift = Math.max(12, Math.min(28, ((b.alt_m || 12000) / 1000) * 1.45 * liftScale));

        if (STATE.layers.forecast && trk?.forecast_48h?.length >= 2) {
          const coords = trk.forecast_48h.map((pt) => [pt.lon, pt.lat]);
          const segs = splitAntimeridian(coords);
          optCtx.save();
          optCtx.globalCompositeOperation = "lighter";
          optCtx.strokeStyle = "rgba(192, 132, 252, 0.72)";
          optCtx.lineWidth = 1.9;
          optCtx.setLineDash([5, 6]);
          for (const seg of segs) {
            const pts = seg.map(([lo, la]) => P.proj(lo, la)).filter(Boolean);
            if (pts.length < 2) continue;
            optCtx.beginPath();
            pts.forEach((pt, idx) => (idx === 0 ? optCtx.moveTo(pt.x, pt.y) : optCtx.lineTo(pt.x, pt.y)));
            optCtx.stroke();
          }
          optCtx.setLineDash([]);

          for (const idx of [6, 12, 18, 24]) {
            const fp = trk.forecast_48h[idx];
            if (!fp) continue;
            const pp = P.proj(fp.lon, fp.lat);
            if (!onScreen(pp, 40)) continue;
            drawBloom(optCtx, pp.x, pp.y, 11, [192, 132, 252], 0.45 * pp.vis);
            optCtx.fillStyle = "#E9D5FF";
            optCtx.beginPath();
            optCtx.arc(pp.x, pp.y, 2.6, 0, TWO_PI);
            optCtx.fill();
            optCtx.font = "500 10px 'IBM Plex Sans', sans-serif";
            optCtx.fillStyle = "rgba(233, 213, 255, 0.85)";
            optCtx.fillText(`+${idx * 2}h`, pp.x + 6, pp.y + 3);
          }
          optCtx.restore();
        }

        if (STATE.layers.links && b.uploaders?.length) {
          optCtx.save();
          optCtx.globalCompositeOperation = "lighter";
          let drawn = 0;
          for (const u of b.uploaders) {
            if (drawn >= 16) break;
            let rlat = u.lat, rlon = u.lon;
            if (rlat == null || rlon == null) {
              const rxMatch = STATE.rxByCall.get((u.callsign || "").toUpperCase());
              if (rxMatch) { rlat = rxMatch.lat; rlon = rxMatch.lon; }
            }
            if (rlat == null || rlon == null) continue;
            drawn++;

            const segs = greatCircleSegments(b.lat, b.lon, rlat, rlon, 30);
            for (const seg of segs) {
              const pts = seg.map(([lo, la]) => P.proj(lo, la)).filter(Boolean);
              if (pts.length < 2) continue;
              const startPt = pts[0], endPt = pts[pts.length - 1];
              const g = optCtx.createLinearGradient(startPt.x, startPt.y - bLift, endPt.x, endPt.y);
              g.addColorStop(0, "rgba(245, 227, 174, 0.56)");
              g.addColorStop(0.5, "rgba(56, 189, 248, 0.36)");
              g.addColorStop(1, "rgba(45, 212, 191, 0.48)");

              optCtx.strokeStyle = g;
              optCtx.lineWidth = 1.2;
              optCtx.setLineDash([2, 4]);
              optCtx.beginPath();
              const arcPeak = Math.min(46, Math.hypot(endPt.x - startPt.x, endPt.y - startPt.y) * 0.12);
              pts.forEach((pt, idx) => {
                const f = idx / (pts.length - 1);
                const lift = bLift * (1 - f) + Math.sin(f * Math.PI) * arcPeak;
                const y = pt.y - lift;
                if (idx === 0) optCtx.moveTo(pt.x, y);
                else optCtx.lineTo(pt.x, y);
              });
              optCtx.stroke();
              optCtx.setLineDash([]);

              if (!STATE.reducedMotion) {
                const pktCyc = restedCycle(tSec, drawn * 1.15, 12.5, 0.78);
                if (pktCyc) {
                  // Smooth ease-in-out glide across the curved ionosphere
                  const u = pktCyc.u;
                  const prog = u * u * (3 - 2 * u);
                  const sampleArc = (t) => {
                    const fi = Math.max(0, Math.min(1, t)) * (pts.length - 1);
                    const i0 = Math.floor(fi);
                    const i1 = Math.min(pts.length - 1, i0 + 1);
                    const fr = fi - i0;
                    const lft = bLift * (1 - t) + Math.sin(t * Math.PI) * arcPeak;
                    return {
                      x: pts[i0].x + (pts[i1].x - pts[i0].x) * fr,
                      y: pts[i0].y + (pts[i1].y - pts[i0].y) * fr - lft,
                    };
                  };
                  const head = sampleArc(prog);
                  const tail = sampleArc(Math.max(0, prog - 0.11));
                  const tg = optCtx.createLinearGradient(tail.x, tail.y, head.x, head.y);
                  tg.addColorStop(0, "rgba(125, 211, 252, 0)");
                  tg.addColorStop(1, `rgba(245, 227, 174, ${(0.82 * pktCyc.fade).toFixed(3)})`);
                  optCtx.strokeStyle = tg;
                  optCtx.lineWidth = 2.0;
                  optCtx.beginPath();
                  optCtx.moveTo(tail.x, tail.y);
                  optCtx.lineTo(head.x, head.y);
                  optCtx.stroke();
                  drawBloom(optCtx, head.x, head.y, 11, [125, 211, 252], 0.58 * pktCyc.fade);
                  optCtx.fillStyle = "#FAF6EA";
                  optCtx.beginPath();
                  optCtx.arc(head.x, head.y, 1.9, 0, TWO_PI);
                  optCtx.fill();
                }
              }
            }

            const rxp = P.proj(rlon, rlat);
            if (onScreen(rxp, 40)) {
              drawBloom(optCtx, rxp.x, rxp.y, 13, [45, 212, 191], 0.42 * rxp.vis);
            }
          }
          optCtx.restore();
        }
      }

      for (const b of floats) {
        const p = P.proj(b.lon, b.lat);
        if (!onScreen(p, 70)) continue;
        const isSel = sel?.kind === "float" && sel.id === b.id;
        const isHov = hov?.kind === "float" && hov.id === b.id;
        const err = modelErr(b);
        const fc = floatColor(err);
        const altKm = Math.max(8, Math.min(20, (b.alt_m || 12000) / 1000));
        const liftPx = Math.max(10, Math.min(28, altKm * 1.45 * liftScale));
        const tipY = p.y - liftPx;
        const solEl = solarElevationDeg(b.lat, b.lon, sun);
        const inSun = solEl > -2;

        optCtx.save();
        optCtx.fillStyle = `rgba(${fc.rgb[0]},${fc.rgb[1]},${fc.rgb[2]},${((isSel ? 0.42 : 0.20) * p.vis).toFixed(3)})`;
        optCtx.beginPath();
        optCtx.ellipse(p.x, p.y, isSel ? 5.2 : 3.2, isSel ? 2.1 : 1.3, 0, 0, TWO_PI);
        optCtx.fill();

        optCtx.strokeStyle = `rgba(${fc.rgb[0]},${fc.rgb[1]},${fc.rgb[2]},${((isSel ? 0.68 : 0.34) * p.vis).toFixed(3)})`;
        optCtx.lineWidth = isSel ? 1.3 : 0.9;
        optCtx.setLineDash([2, 3]);
        optCtx.beginPath();
        optCtx.moveTo(p.x, p.y);
        optCtx.lineTo(p.x, tipY);
        optCtx.stroke();
        optCtx.setLineDash([]);
        optCtx.restore();

        optCtx.save();
        optCtx.globalCompositeOperation = "lighter";
        const pulse = organicSwell(tSec, b._ph, inSun ? 21 : 30);
        const haloRgb = inSun ? fc.rgb : [148, 163, 224];
        const haloR = (isSel ? 34 : isHov ? 25 : isFloatMode ? 21 : 17) * (0.85 + 0.25 * liftScale);
        drawBloom(optCtx, p.x, tipY, haloR, haloRgb, (isSel ? 0.76 : inSun ? 0.54 : 0.28) * pulse * p.vis);

        // Occasional serene star-diffraction glint on sunlit lanterns (slow 22s cadence!)
        if (!STATE.reducedMotion && inSun) {
          const sg = restedCycle(tSec, b._ph * 1.4, 22 + (b._ph * 2.2), 0.22);
          if (sg) {
            drawStarGlint(optCtx, p.x, tipY, (isSel ? 18 : 11) * sg.fade, [255, 248, 226], sg.fade * 0.62 * p.vis);
          }
        }

        // Slow, hypnotic chromatic interference caustics for >15 kt wind divergence (zero rapid strobing!)
        if (!STATE.reducedMotion && err != null && err > 15) {
          // 1. Imperceptibly rotating dual-tilt chromatic elliptical moire ring (56s period!)
          const rot = (tSec * TWO_PI) / 56 + b._ph;
          const rxM = (isSel ? 18 : 11.5) * (0.92 + 0.08 * pulse);
          const ryM = rxM * 0.68;
          optCtx.save();
          optCtx.translate(p.x, tipY);
          optCtx.rotate(rot);
          optCtx.strokeStyle = `rgba(251, 113, 133, ${(0.34 * pulse * p.vis).toFixed(3)})`;
          optCtx.lineWidth = isSel ? 1.15 : 0.85;
          optCtx.beginPath();
          optCtx.ellipse(0, 0, rxM, ryM, 0, 0, TWO_PI);
          optCtx.stroke();
          optCtx.rotate(Math.PI / 3);
          optCtx.strokeStyle = `rgba(192, 132, 252, ${(0.30 * pulse * p.vis).toFixed(3)})`;
          optCtx.beginPath();
          optCtx.ellipse(0, 0, rxM * 1.08, ryM * 0.92, 0, 0, TWO_PI);
          optCtx.stroke();
          optCtx.restore();

          // 2. Single graceful eased resonance wave every 12 seconds with quiet rest in between
          const divWave = restedCycle(tSec, b._ph, 12.5, 0.58);
          if (divWave) {
            const rr = 6 + divWave.ease * (isSel ? 28 : 19);
            optCtx.strokeStyle = `rgba(251, 113, 133, ${(divWave.fade * 0.42 * p.vis).toFixed(3)})`;
            optCtx.lineWidth = isSel ? 1.15 : 0.85;
            optCtx.beginPath();
            optCtx.arc(p.x, tipY, rr, 0, TWO_PI);
            optCtx.stroke();
          }
        }
        optCtx.restore();

        optCtx.save();
        if (inSun || isSel) {
          optCtx.fillStyle = fc.hex;
          optCtx.beginPath();
          optCtx.arc(p.x, tipY, isSel ? 5.2 : 3.7, 0, TWO_PI);
          optCtx.fill();
          optCtx.fillStyle = "#FFFDF7";
          optCtx.beginPath();
          optCtx.arc(p.x, tipY, isSel ? 2.3 : 1.6, 0, TWO_PI);
          optCtx.fill();
        } else {
          optCtx.strokeStyle = `rgba(180, 194, 245, ${(0.82 * p.vis).toFixed(3)})`;
          optCtx.lineWidth = 1.4;
          optCtx.beginPath();
          optCtx.arc(p.x, tipY, 3.8, 0, TWO_PI);
          optCtx.stroke();
          optCtx.fillStyle = `rgba(148, 163, 224, ${(0.35 * p.vis).toFixed(3)})`;
          optCtx.beginPath();
          optCtx.arc(p.x, tipY, 2.2, 0, TWO_PI);
          optCtx.fill();
        }

        if (isSel) {
          const drawVec = (kt, headingDeg, color, dash, width) => {
            if (kt == null || headingDeg == null) return;
            const len = Math.max(16, Math.min(54, kt * 0.62));
            const rad = (headingDeg - 90) * DEG;
            const ex = p.x + Math.cos(rad) * len;
            const ey = tipY + Math.sin(rad) * len;
            optCtx.strokeStyle = color;
            optCtx.lineWidth = width;
            optCtx.setLineDash(dash);
            optCtx.beginPath();
            optCtx.moveTo(p.x, tipY);
            optCtx.lineTo(ex, ey);
            optCtx.stroke();
            optCtx.setLineDash([]);
            optCtx.fillStyle = color;
            optCtx.beginPath();
            optCtx.arc(ex, ey, 2.3, 0, TWO_PI);
            optCtx.fill();
          };
          drawVec(b.models?.ecmwf?.speed_kt, b.models?.ecmwf?.heading_to_deg, "rgba(56, 189, 248, 0.85)", [3, 3], 1.5);
          drawVec(b.models?.gfs?.speed_kt, b.models?.gfs?.heading_to_deg, "rgba(192, 132, 252, 0.85)", [2, 3], 1.4);
          drawVec(b.obs_kt, b.obs_deg, "#FAF6EA", [], 2.0);
        }

        if (isSel || isHov || z >= 4.2) {
          optCtx.font = isSel ? "600 11.5px 'IBM Plex Sans', sans-serif" : "500 10.5px 'IBM Plex Sans', sans-serif";
          optCtx.fillStyle = isSel ? "#FAF6EA" : `rgba(238, 243, 250, ${(0.78 * p.vis).toFixed(3)})`;
          optCtx.textAlign = "center";
          optCtx.fillText(b.callsign, p.x, tipY - (isSel ? 12 : 9));
          optCtx.textAlign = "start";
        }
        optCtx.restore();
      }
    }
  }

  function pickNodeAt(x, y) {
    const P = makeProjector();
    const { floats, sondes, rx } = STATE.visible;
    const z = P.z;
    const liftScale = Math.min(1.6, Math.max(0.7, (z - 0.9) / 2.8));
    const spireScale = Math.min(1.65, Math.max(0.68, (z - 0.9) / 3.0));

    let best = null;
    let bestD = 18;

    if (STATE.layers.floats) {
      for (const b of floats) {
        const p = P.proj(b.lon, b.lat);
        if (!onScreen(p, 40) || p.vis < 0.15) continue;
        const altKm = Math.max(8, Math.min(20, (b.alt_m || 12000) / 1000));
        const tipY = p.y - Math.max(10, Math.min(28, altKm * 1.45 * liftScale));
        const d = Math.min(Math.hypot(x - p.x, y - tipY), Math.hypot(x - p.x, y - p.y) + 5);
        if (d < bestD) { bestD = d; best = { kind: "float", id: b.id, data: b, x: p.x, y: tipY }; }
      }
    }
    if (best) return best;

    bestD = 15;
    if (STATE.layers.sondes) {
      for (const s of sondes) {
        const p = P.proj(s.lon, s.lat);
        if (!onScreen(p, 40) || p.vis < 0.15) continue;
        const liveAir = s.phase === "ascending" || s.phase === "burst_float" || s.phase === "descending";
        const altKm = Math.max(0, Math.min(36, (s.alt_m || 0) / 1000));
        const tipY = liveAir ? p.y - Math.max(10, altKm * 1.28 * spireScale) : p.y;
        const d = Math.min(Math.hypot(x - p.x, y - tipY), Math.hypot(x - p.x, y - p.y) + 4);
        if (d < bestD) { bestD = d; best = { kind: "sonde", id: s.id, data: s, x: p.x, y: tipY }; }
      }
    }
    if (best) return best;

    bestD = STATE.mission === "rx_mesh" ? 15 : 11;
    if (STATE.layers.rx) {
      for (const r of rx) {
        const p = P.proj(r.lon, r.lat);
        if (!onScreen(p, 30) || p.vis < 0.15) continue;
        const d = Math.hypot(x - p.x, y - p.y);
        if (d < bestD) { bestD = d; best = { kind: "rx", id: r.id, data: r, x: p.x, y: p.y }; }
      }
    }
    return best;
  }

  let rafId = 0;
  let lastTs = performance.now();

  function frame(now) {
    rafId = requestAnimationFrame(frame);
    const dtSec = Math.min(0.05, Math.max(0.004, (now - lastTs) / 1000));
    lastTs = now;
    if (STATE.mapReady && !STATE.paused) {
      const P = makeProjector();
      renderJet(dtSec, P);
      renderOptics(now / 1000, P);
    }
  }

  resize();
  window.addEventListener("resize", resize);
  rafId = requestAnimationFrame(frame);

  return { resize, clearJet, pickNodeAt, destroy: () => cancelAnimationFrame(rafId) };
}
