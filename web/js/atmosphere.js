import {
  STATE,
  ALL_BANDS,
  BAND_MAP,
  subsolarPoint,
  solarElevationDeg,
  modelErr,
  floatColor,
  fmt,
  esc,
} from "./state.js";

const TWO_PI = Math.PI * 2;

export function createAtmosphereLab({ onPickNode }) {
  const atmoCanvas = document.getElementById("atmoCanvas");
  const atmoCtx = atmoCanvas.getContext("2d");
  const atmoTip = document.getElementById("atmoTip");
  const interfCanvas = document.getElementById("interfCanvas");
  const interfCtx = interfCanvas.getContext("2d");
  const tsCanvas = document.getElementById("tsCanvas");
  const tsTip = document.getElementById("tsTip");
  let tsPoints = [];
  let tsHoverIdx = -1;

  let plotted = [];
  let hovItem = null;
  let rafId = 0;

  function prep(canvas) {
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const rect = canvas.getBoundingClientRect();
    const w = Math.max(100, Math.round(rect.width));
    const h = Math.max(100, Math.round(rect.height));
    if (canvas.width !== Math.round(w * dpr) || canvas.height !== Math.round(h * dpr)) {
      canvas.width = Math.round(w * dpr);
      canvas.height = Math.round(h * dpr);
    }
    const ctx = canvas.getContext("2d");
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    return { ctx, w, h };
  }

  function renderCrossSection(tSec) {
    if (STATE.view !== "atmosphere" || !STATE.fleet) return;
    const { ctx, w, h } = prep(atmoCanvas);
    ctx.clearRect(0, 0, w, h);

    const pad = { l: 54, r: 22, t: 22, b: 34 };
    const pw = w - pad.l - pad.r;
    const ph = h - pad.t - pad.b;
    const maxKm = 36;

    const xOfLon = (lon) => pad.l + ((lon + 180) / 360) * pw;
    const yOfKm = (km) => pad.t + (1 - Math.max(0, Math.min(maxKm, km)) / maxKm) * ph;

    // 1. Stratified Atmospheric Layers
    const bgGrad = ctx.createLinearGradient(0, pad.t, 0, pad.t + ph);
    bgGrad.addColorStop(0.0, "rgba(44, 24, 72, 0.34)");      // 36 km Ozone / Mid-Stratosphere
    bgGrad.addColorStop(0.32, "rgba(23, 32, 68, 0.36)");     // 24 km Lower Stratosphere
    bgGrad.addColorStop(0.65, "rgba(18, 46, 76, 0.38)");     // 12 km Jet Core / Tropopause
    bgGrad.addColorStop(1.0, "rgba(8, 15, 28, 0.50)");       // 0 km Surface
    ctx.fillStyle = bgGrad;
    ctx.fillRect(pad.l, pad.t, pw, ph);

    // Subtle sunlit hemisphere glow across the longitudinal slice
    const sun = subsolarPoint();
    const sunCenterX = xOfLon(sun.lon);
    const dayHalfW = (90 / 360) * pw;
    for (const shift of [-pw, 0, pw]) {
      const cx = sunCenterX + shift;
      const sg = ctx.createRadialGradient(cx, pad.t + ph * 0.35, 10, cx, pad.t + ph * 0.5, dayHalfW * 1.15);
      sg.addColorStop(0, "rgba(245, 227, 174, 0.11)");
      sg.addColorStop(0.65, "rgba(56, 189, 248, 0.04)");
      sg.addColorStop(1, "rgba(5, 8, 15, 0)");
      ctx.fillStyle = sg;
      ctx.fillRect(pad.l, pad.t, pw, ph);
    }

    // Undulating trippy jet-stream ribbon band inside 10–14 km corridor!
    ctx.save();
    ctx.beginPath();
    ctx.rect(pad.l, pad.t, pw, ph);
    ctx.clip();
    ctx.globalCompositeOperation = "lighter";
    const jetTop = yOfKm(14.2);
    const jetBot = yOfKm(9.8);
    const jetMid = (jetTop + jetBot) / 2;
    for (let wv = 0; wv < 4; wv++) {
      const col = wv === 0 ? "56, 189, 248" : wv === 1 ? "192, 132, 252" : wv === 2 ? "245, 227, 174" : "99, 102, 241";
      ctx.strokeStyle = `rgba(${col}, ${(0.12 + wv * 0.03).toFixed(3)})`;
      ctx.lineWidth = 1.4 + wv * 0.4;
      ctx.beginPath();
      for (let sx = 0; sx <= pw; sx += 8) {
        const phase = (sx / pw) * Math.PI * (4 + wv) - tSec * (0.085 + wv * 0.028) + wv * 1.4;
        const y = jetMid + Math.sin(phase) * (jetBot - jetTop) * (0.26 + wv * 0.07);
        if (sx === 0) ctx.moveTo(pad.l + sx, y);
        else ctx.lineTo(pad.l + sx, y);
      }
      ctx.stroke();
    }
    ctx.restore();

    // Horizontal altitude guide lines + physical layer names
    const layers = [
      { km: 30, label: "30 km", name: "Ozone layer" },
      { km: 20, label: "20 km", name: "Lower stratosphere" },
      { km: 12, label: "12 km", name: "Tropopause & jet core" },
      { km: 5, label: "5 km", name: "Mid-troposphere" },
      { km: 0, label: "0 km", name: "Surface" },
    ];
    ctx.font = "500 11px 'IBM Plex Sans', sans-serif";
    for (const l of layers) {
      const y = yOfKm(l.km);
      ctx.strokeStyle = l.km === 12 ? "rgba(245, 227, 174, 0.22)" : "rgba(210, 226, 255, 0.09)";
      ctx.lineWidth = 1;
      ctx.setLineDash(l.km === 12 ? [4, 5] : []);
      ctx.beginPath();
      ctx.moveTo(pad.l, y);
      ctx.lineTo(pad.l + pw, y);
      ctx.stroke();
      ctx.setLineDash([]);

      ctx.fillStyle = l.km === 12 ? "rgba(245, 227, 174, 0.78)" : "rgba(149, 164, 189, 0.75)";
      ctx.textAlign = "right";
      ctx.fillText(l.label, pad.l - 8, y + 4);
      ctx.textAlign = "left";
      ctx.fillStyle = "rgba(149, 164, 189, 0.45)";
      ctx.fillText(l.name, pad.l + 8, y - 5);
    }

    // Longitude meridians
    const lons = w < 560 ? [-180, -90, 0, 90, 180] : [-180, -120, -60, 0, 60, 120, 180];
    ctx.textAlign = "center";
    for (const lo of lons) {
      const x = xOfLon(lo);
      ctx.strokeStyle = lo === 0 ? "rgba(210, 226, 255, 0.14)" : "rgba(210, 226, 255, 0.05)";
      ctx.beginPath();
      ctx.moveTo(x, pad.t);
      ctx.lineTo(x, pad.t + ph);
      ctx.stroke();
      ctx.fillStyle = "rgba(149, 164, 189, 0.7)";
      const lbl = lo === 0 ? (w < 560 ? "0°" : "0° Prime") : lo < 0 ? `${Math.abs(lo)}°W` : `${lo}°E`;
      ctx.fillText(lbl, x, pad.t + ph + 19);
    }
    ctx.textAlign = "start";

    // Dawn / dusk terminator meridians (equatorial crossing)
    for (const [offset, tag] of [[-90, "Dawn"], [90, "Dusk"]]) {
      let tLon = sun.lon + offset;
      while (tLon > 180) tLon -= 360;
      while (tLon < -180) tLon += 360;
      const tx = xOfLon(tLon);
      ctx.strokeStyle = "rgba(244, 162, 130, 0.34)";
      ctx.setLineDash([3, 5]);
      ctx.beginPath();
      ctx.moveTo(tx, pad.t);
      ctx.lineTo(tx, pad.t + ph);
      ctx.stroke();
      ctx.setLineDash([]);
      ctx.fillStyle = "rgba(244, 162, 130, 0.78)";
      ctx.textAlign = "center";
      ctx.fillText(tag, tx, pad.t + 12);
      ctx.textAlign = "start";
    }

    // Plot all live sondes and floats!
    plotted = [];
    const af = STATE.atmoFilter;
    const sondes = STATE.fleet.sondes || [];
    const floats = STATE.fleet.balloons || [];

    // 2. Synoptic Radiosondes (Vertical luminous soundings!)
    if (af === "all" || af === "sondes" || af === "div") {
      for (const s of sondes) {
        const err = modelErr(s);
        if (af === "div" && (err == null || err < 20)) continue;
        const altKm = (s.alt_m || 0) / 1000;
        const maxSondeKm = Math.max(altKm, (s.max_alt_m || 0) / 1000);
        if (maxSondeKm < 0.8) continue;

        const x = xOfLon(s.lon);
        const yBase = yOfKm(0);
        const yTip = yOfKm(altKm);
        const yPeak = yOfKm(maxSondeKm);
        const isAsc = s.phase === "ascending";
        const isBurst = s.phase === "burst_float";
        const col = af === "div" ? floatColor(err).hex : isAsc ? "#34D399" : isBurst ? "#7DD3FC" : "#818CF8";

        // Full ascent track filament up to peak burst height
        ctx.strokeStyle = isAsc ? "rgba(52, 211, 153, 0.24)" : "rgba(129, 140, 248, 0.14)";
        ctx.lineWidth = isAsc ? 1.2 : 0.8;
        ctx.beginPath();
        ctx.moveTo(x, yBase);
        ctx.lineTo(x, yPeak);
        ctx.stroke();

        // Live sonde head
        if (altKm >= 0.5) {
          ctx.fillStyle = col;
          ctx.beginPath();
          ctx.arc(x, yTip, isAsc || isBurst ? 2.8 : 1.9, 0, TWO_PI);
          ctx.fill();
          plotted.push({ kind: "sonde", id: s.id, data: s, x, y: yTip });
        }
      }
    }

    // 3. Solar Pico Floats (Glowing golden/error lanterns in the jet corridor!)
    if (af === "all" || af === "floats" || af === "div") {
      ctx.save();
      for (const b of floats) {
        const err = modelErr(b);
        if (af === "div" && (err == null || err < 12)) continue;
        const altKm = (b.alt_m || 12000) / 1000;
        const x = xOfLon(b.lon);
        const y = yOfKm(altKm);
        const fc = floatColor(err);
        const inSun = solarElevationDeg(b.lat, b.lon, sun) > -2;
        const isHov = hovItem?.kind === "float" && hovItem.id === b.id;

        // Soft additive bloom
        ctx.save();
        ctx.globalCompositeOperation = "lighter";
        const pulse = 0.74 + 0.16 * Math.sin(tSec * 0.34 + b._ph) + 0.10 * Math.sin(tSec * 0.21 + b._ph * 1.6);
        const r = isHov ? 20 : (w < 560 ? 7.5 : 13);
        const g = ctx.createRadialGradient(x, y, 0, x, y, r);
        const rgb = inSun ? fc.rgb : [148, 163, 224];
        g.addColorStop(0, `rgba(${rgb[0]},${rgb[1]},${rgb[2]},${((w < 560 ? 0.36 : 0.62) * pulse).toFixed(3)})`);
        g.addColorStop(1, `rgba(${rgb[0]},${rgb[1]},${rgb[2]},0)`);
        ctx.fillStyle = g;
        ctx.beginPath();
        ctx.arc(x, y, r, 0, TWO_PI);
        ctx.fill();
        ctx.restore();

        if (inSun) {
          ctx.fillStyle = fc.hex;
          ctx.beginPath();
          ctx.arc(x, y, isHov ? 4.8 : 3.5, 0, TWO_PI);
          ctx.fill();
          ctx.fillStyle = "#FFFDF7";
          ctx.beginPath();
          ctx.arc(x, y, 1.5, 0, TWO_PI);
          ctx.fill();
        } else {
          ctx.strokeStyle = "#A5B4FC";
          ctx.lineWidth = 1.4;
          ctx.beginPath();
          ctx.arc(x, y, isHov ? 4.8 : 3.4, 0, TWO_PI);
          ctx.stroke();
        }

        plotted.push({ kind: "float", id: b.id, data: b, x, y });
      }
      ctx.restore();
    }

    // Hover crosshair ring
    if (hovItem) {
      ctx.save();
      ctx.strokeStyle = "rgba(245, 227, 174, 0.45)";
      ctx.setLineDash([2, 4]);
      ctx.beginPath();
      ctx.moveTo(hovItem.x, pad.t);
      ctx.lineTo(hovItem.x, pad.t + ph);
      ctx.moveTo(pad.l, hovItem.y);
      ctx.lineTo(pad.l + pw, hovItem.y);
      ctx.stroke();
      ctx.setLineDash([]);
      ctx.strokeStyle = "#FAF6EA";
      ctx.lineWidth = 1.5;
      ctx.beginPath();
      ctx.arc(hovItem.x, hovItem.y, 8, 0, TWO_PI);
      ctx.stroke();
      ctx.restore();
    }
  }

  // ==========================================================================
  // LIVE WIND ERROR INTERFEROMETER (Polar Radar of Vector Error vs Shear Angle)
  // ==========================================================================
  function renderInterferometer(tSec) {
    if (STATE.view !== "atmosphere" || !STATE.fleet) return;
    const { ctx, w, h } = prep(interfCanvas);
    ctx.clearRect(0, 0, w, h);

    const cx = w / 2, cy = h / 2;
    const maxR = Math.min(cx, cy) - 14;
    const maxKt = 40;
    const mod = STATE.interfModel;

    // Concentric error rings (10 / 20 / 30 / 40 kt)
    ctx.strokeStyle = "rgba(210, 226, 255, 0.12)";
    ctx.lineWidth = 1;
    for (const kt of [10, 20, 30, 40]) {
      const r = (kt / maxKt) * maxR;
      ctx.beginPath();
      ctx.arc(cx, cy, r, 0, TWO_PI);
      ctx.stroke();
    }

    // Crosshairs
    ctx.beginPath();
    ctx.moveTo(cx - maxR, cy); ctx.lineTo(cx + maxR, cy);
    ctx.moveTo(cx, cy - maxR); ctx.lineTo(cx, cy + maxR);
    ctx.stroke();

    // Slow holographic radar sweep arm
    if (!STATE.reducedMotion) {
      const ang = (tSec * 0.14) % TWO_PI;
      const g = ctx.createLinearGradient(cx, cy, cx + Math.cos(ang) * maxR, cy + Math.sin(ang) * maxR);
      g.addColorStop(0, "rgba(245, 227, 174, 0.35)");
      g.addColorStop(1, "rgba(56, 189, 248, 0.04)");
      ctx.fillStyle = g;
      ctx.beginPath();
      ctx.moveTo(cx, cy);
      ctx.arc(cx, cy, maxR, ang - 0.62, ang);
      ctx.closePath();
      ctx.fill();
    }

    // Plot all verified floats + sondes by (|ΔV|, directional shear Δdeg)
    const nodes = [
      ...(STATE.fleet.balloons || []).filter((b) => b.alt_source === "telemetry"),
      ...(STATE.fleet.sondes || []).filter((s) => s.wind_alt_m != null),
    ];

    ctx.save();
    ctx.globalCompositeOperation = "lighter";
    for (const n of nodes) {
      const m = n.models;
      if (!m) continue;
      const err = mod === "ecmwf" ? m.err_ecmwf_vec_kt : m.err_gfs_vec_kt;
      const deg = mod === "ecmwf" ? m.err_ecmwf_deg : m.err_gfs_deg;
      if (err == null) continue;
      const r = Math.min(maxR, (err / maxKt) * maxR);
      const rad = ((deg || 0) - 90) * (Math.PI / 180);
      const px = cx + Math.cos(rad) * r;
      const py = cy + Math.sin(rad) * r;
      const fc = floatColor(err);
      ctx.fillStyle = `rgba(${fc.rgb[0]},${fc.rgb[1]},${fc.rgb[2]},0.78)`;
      ctx.beginPath();
      ctx.arc(px, py, n.callsign ? 3.2 : 2.1, 0, TWO_PI);
      ctx.fill();
    }
    ctx.restore();

    ctx.font = "500 10px 'IBM Plex Sans', sans-serif";
    ctx.fillStyle = "rgba(149, 164, 189, 0.72)";
    ctx.textAlign = "center";
    ctx.fillText("0° aligned", cx, 11);
    ctx.fillText("40 kt", cx + maxR - 14, cy - 4);
    ctx.textAlign = "start";
  }

  function renderAtmosphereCards() {
    if (!STATE.fleet) return;
    const sb = STATE.fleet.stats?.scoreboard || {};
    const mod = STATE.interfModel;
    const mae = mod === "ecmwf" ? sb.ecmwf_mae_kt : sb.gfs_mae_kt;
    const rmse = mod === "ecmwf" ? sb.ecmwf_rmse_kt : sb.gfs_rmse_kt;

    document.getElementById("interfStats").innerHTML = `
      <div><strong>${fmt(mae, 1, " kt")}</strong><span>${mod.toUpperCase()} vector MAE</span></div>
      <div><strong>${fmt(rmse, 1, " kt")}</strong><span>${mod.toUpperCase()} vector RMSE</span></div>
      <div><strong>${sb.samples ?? "—"}</strong><span>Verified telemetry floats</span></div>
      <div><strong>${sb.high_error_gt15kt ?? "—"}</strong><span>Cases above 15 kt error</span></div>
    `;

    const sun = subsolarPoint();
    const floats = STATE.fleet.balloons || [];
    let awake = 0, asleep = 0;
    for (const b of floats) {
      if (solarElevationDeg(b.lat, b.lon, sun) > -2) awake++;
      else asleep++;
    }
    const maxDx = STATE.rxStations.reduce((m, r) => Math.max(m, r.max_dist_km || 0), 0);

    document.getElementById("termStats").innerHTML = `
      <div><strong>${awake}</strong><span>Floats in sunlight</span></div>
      <div><strong>${asleep}</strong><span>Floats in solar night</span></div>
      <div><strong>${maxDx > 0 ? `${Math.round(maxDx).toLocaleString()} km` : "—"}</strong><span>Furthest live HF hop</span></div>
    `;

    // Global HF Band Spectrum across all active ground RX stations
    const bandCounts = new Map();
    for (const r of STATE.rxStations) {
      for (const b of r.bands || []) {
        bandCounts.set(b, (bandCounts.get(b) || 0) + 1);
      }
    }
    const maxCount = Math.max(1, ...ALL_BANDS.map((b) => bandCounts.get(b) || 0));
    const topBands = [7, 10, 14, 18, 21, 28, 3];
    document.getElementById("globalBandStrip").innerHTML = topBands.map((b) => {
      const cnt = bandCounts.get(b) || 0;
      const pct = Math.round((cnt / maxCount) * 100);
      return `
        <div class="band-row num">
          <span class="dim">${BAND_MAP[b] || b}</span>
          <div class="band-track"><div class="band-fill" style="width:${pct}%"></div></div>
          <span class="dim" style="text-align:right">${cnt.toLocaleString()}</span>
        </div>
      `;
    }).join("");
  }

  // Hover & click interaction on vertical sky cross-section
  atmoCanvas.addEventListener("mousemove", (e) => {
    const rect = atmoCanvas.getBoundingClientRect();
    const x = e.clientX - rect.left;
    const y = e.clientY - rect.top;
    let best = null, bestD = 18;
    for (const item of plotted) {
      const d = Math.hypot(x - item.x, y - item.y);
      if (d < bestD) { bestD = d; best = item; }
    }
    hovItem = best;
    if (best) {
      const d = best.data;
      const name = best.kind === "float" ? d.callsign : d.serial;
      const alt = `${((d.alt_m || 0) / 1000).toFixed(1)} km`;
      const err = modelErr(d);
      atmoTip.innerHTML = `
        <strong>${esc(name)}</strong> · ${best.kind === "float" ? "Solar float" : esc(d.phase || "Sonde")}<br/>
        <span class="dim">${alt} · ${fmt(d.obs_kt, 0, " kt")} · ${err != null ? `Δ ${err.toFixed(1)} kt` : esc(d.zone || "")}</span>
      `;
      atmoTip.style.left = `${Math.min(rect.width - 230, x + 14)}px`;
      atmoTip.style.top = `${Math.max(10, y - 28)}px`;
      atmoTip.classList.remove("hidden");
      atmoCanvas.style.cursor = "pointer";
    } else {
      atmoTip.classList.add("hidden");
      atmoCanvas.style.cursor = "crosshair";
    }
  });

  atmoCanvas.addEventListener("mouseleave", () => {
    hovItem = null;
    atmoTip.classList.add("hidden");
  });

  atmoCanvas.addEventListener("click", () => {
    if (hovItem && onPickNode) {
      onPickNode(hovItem.kind, hovItem.id);
    }
  });


  function renderTimeSeries() {
    const ts = STATE.timeseries;
    const metaEl = document.getElementById("tsArchiveMeta");
    const corEl = document.getElementById("corridorList");
    if (!ts || !tsCanvas) return;

    const a = ts.archive || {};
    if (metaEl) {
      const dbKb = Math.round((a.db_bytes || 0) / 1024);
      metaEl.textContent = `${(a.total_obs || 0).toLocaleString()} archived fixes · ${a.unique_crafts || 0} craft · ${a.benchmark_ticks || 0} ticks · ${dbKb} KB SQLite`;
    }

    if (corEl) {
      const cors = ts.corridors_7d || [];
      if (!cors.length) {
        corEl.innerHTML = `<div class="dim" style="font-size:12.5px">Collecting corridor samples...</div>`;
      } else {
        corEl.innerHTML = `<div class="cor-row cor-head"><span>Corridor</span><span style="text-align:right">Obs</span><span style="text-align:right">ECMWF</span><span style="text-align:right">GFS</span></div>`
          + cors.slice(0, 7).map((c) => `
            <div class="cor-row">
              <span class="cor-zone ${c.sparse ? "cor-sparse" : ""}" title="${esc(c.zone)}">${esc(c.zone)}</span>
              <span class="dim" style="text-align:right">${c.n_obs}</span>
              <span style="text-align:right;color:#38BDF8">${fmt(c.ecmwf_mae_kt, 1, " kt")}</span>
              <span style="text-align:right;color:#C084FC">${fmt(c.gfs_mae_kt, 1, " kt")}</span>
            </div>
          `).join("");
      }
    }

    if (STATE.view !== "atmosphere") return;
    const { ctx, w, h } = prep(tsCanvas);
    ctx.clearRect(0, 0, w, h);

    const rows = ts.hourly_7d || [];
    const pad = { l: 42, r: 16, t: 22, b: 26 };
    const pw = w - pad.l - pad.r;
    const ph = h - pad.t - pad.b;

    if (rows.length < 2) {
      ctx.font = "500 12px 'IBM Plex Sans', sans-serif";
      ctx.fillStyle = "#95A4BD";
      ctx.fillText("Collecting hourly verified time-series buckets...", pad.l, h / 2);
      return;
    }

    const vals = rows.flatMap((r) => [r.ecmwf_mae_kt, r.gfs_mae_kt]).filter((v) => v != null);
    const maxKt = Math.max(25, Math.ceil((Math.max(...vals, 20) * 1.18) / 5) * 5);
    const maxObs = Math.max(1, ...rows.map((r) => r.n_obs || 0));
    const t0 = rows[0].ts, t1 = rows[rows.length - 1].ts, span = Math.max(3600, t1 - t0);
    const xOf = (t) => pad.l + ((t - t0) / span) * pw;
    const yOf = (kt) => pad.t + (1 - Math.max(0, kt) / maxKt) * ph;

    // Horizontal guide grid
    ctx.font = "500 10.5px 'IBM Plex Sans', sans-serif";
    const step = maxKt <= 30 ? 10 : 15;
    for (let kt = 0; kt <= maxKt; kt += step) {
      const y = yOf(kt);
      ctx.strokeStyle = kt === 15 ? "rgba(248, 113, 113, 0.22)" : "rgba(210, 226, 255, 0.08)";
      ctx.setLineDash(kt === 15 ? [3, 4] : []);
      ctx.beginPath(); ctx.moveTo(pad.l, y); ctx.lineTo(pad.l + pw, y); ctx.stroke();
      ctx.setLineDash([]);
      ctx.fillStyle = "rgba(149, 164, 189, 0.72)";
      ctx.textAlign = "right";
      ctx.fillText(`${kt} kt`, pad.l - 7, y + 3.5);
    }
    ctx.textAlign = "start";

    // Volume bars along baseline
    const bw = Math.max(3, Math.min(14, (pw / rows.length) * 0.55));
    tsPoints = [];
    for (let i = 0; i < rows.length; i++) {
      const r = rows[i];
      const x = xOf(r.ts);
      const bh = (r.n_obs / maxObs) * (ph * 0.24);
      ctx.fillStyle = i === tsHoverIdx ? "rgba(245, 227, 174, 0.36)" : "rgba(210, 226, 255, 0.11)";
      ctx.fillRect(x - bw / 2, pad.t + ph - bh, bw, bh);
      tsPoints.push({ x, r });
    }

    // Draw dual series: GFS (violet dashed) + ECMWF (cyan solid)
    const drawLine = (key, color, dash, width) => {
      ctx.strokeStyle = color;
      ctx.lineWidth = width;
      ctx.setLineDash(dash);
      ctx.beginPath();
      let started = false;
      for (const p of tsPoints) {
        const v = p.r[key];
        if (v == null) { started = false; continue; }
        const y = yOf(v);
        if (!started) { ctx.moveTo(p.x, y); started = true; } else ctx.lineTo(p.x, y);
      }
      ctx.stroke();
      ctx.setLineDash([]);
    };

    drawLine("gfs_mae_kt", "#C084FC", [4, 4], 1.7);
    drawLine("ecmwf_mae_kt", "#38BDF8", [], 2.0);

    // Legend & time ticks
    ctx.fillStyle = "#38BDF8";
    ctx.fillRect(pad.l, 7, 12, 2.5);
    ctx.fillStyle = "#C3D0E4";
    ctx.fillText("ECMWF IFS MAE", pad.l + 17, 11);

    ctx.fillStyle = "#C084FC";
    ctx.fillRect(pad.l + 124, 7, 12, 2.5);
    ctx.fillStyle = "#C3D0E4";
    ctx.fillText("NOAA GFS MAE", pad.l + 141, 11);

    ctx.fillStyle = "rgba(149, 164, 189, 0.65)";
    ctx.fillText("Bars: verified obs/hr", pad.l + 248, 11);

    const tickCount = Math.min(5, rows.length);
    ctx.textAlign = "center";
    for (let k = 0; k < tickCount; k++) {
      const idx = Math.round((k / Math.max(1, tickCount - 1)) * (rows.length - 1));
      const p = tsPoints[idx];
      ctx.fillStyle = "rgba(149, 164, 189, 0.72)";
      ctx.fillText(p.r.iso.slice(5, 16).replace("T", " ") + "Z", p.x, h - 6);
    }
    ctx.textAlign = "start";

    // Hover crosshair
    if (tsHoverIdx >= 0 && tsPoints[tsHoverIdx]) {
      const hp = tsPoints[tsHoverIdx];
      ctx.strokeStyle = "rgba(245, 227, 174, 0.42)";
      ctx.setLineDash([2, 3]);
      ctx.beginPath(); ctx.moveTo(hp.x, pad.t); ctx.lineTo(hp.x, pad.t + ph); ctx.stroke();
      ctx.setLineDash([]);
      if (hp.r.ecmwf_mae_kt != null) {
        ctx.fillStyle = "#38BDF8";
        ctx.beginPath(); ctx.arc(hp.x, yOf(hp.r.ecmwf_mae_kt), 3.6, 0, TWO_PI); ctx.fill();
      }
      if (hp.r.gfs_mae_kt != null) {
        ctx.fillStyle = "#C084FC";
        ctx.beginPath(); ctx.arc(hp.x, yOf(hp.r.gfs_mae_kt), 3.6, 0, TWO_PI); ctx.fill();
      }
    }
  }

  tsCanvas?.addEventListener("mousemove", (e) => {
    if (!tsPoints.length) return;
    const rect = tsCanvas.getBoundingClientRect();
    const x = e.clientX - rect.left;
    let best = 0, bestD = 1e9;
    for (let i = 0; i < tsPoints.length; i++) {
      const d = Math.abs(tsPoints[i].x - x);
      if (d < bestD) { bestD = d; best = i; }
    }
    tsHoverIdx = best;
    const r = tsPoints[best].r;
    if (tsTip) {
      tsTip.innerHTML = `<strong>${esc(r.iso.slice(5, 16).replace("T", " "))}Z</strong> · ${r.n_obs} verified obs<br/><span class="dim">ECMWF ${fmt(r.ecmwf_mae_kt, 1, " kt")} · GFS ${fmt(r.gfs_mae_kt, 1, " kt")} · >15kt: ${r.high_err_pct}%</span>`;
      tsTip.style.left = `${Math.min(rect.width - 220, Math.max(8, tsPoints[best].x + 12))}px`;
      tsTip.style.top = `14px`;
      tsTip.classList.remove("hidden");
    }
    renderTimeSeries();
  });

  tsCanvas?.addEventListener("mouseleave", () => {
    tsHoverIdx = -1;
    tsTip?.classList.add("hidden");
    renderTimeSeries();
  });

  function loop(now) {
    if (STATE.view === "atmosphere") {
      const tSec = now / 1000;
      renderCrossSection(tSec);
      renderInterferometer(tSec);
    }
    rafId = requestAnimationFrame(loop);
  }
  rafId = requestAnimationFrame(loop);

  function refreshAll() { renderAtmosphereCards(); renderTimeSeries(); }
  return { refreshCards: refreshAll, destroy: () => cancelAnimationFrame(rafId) };
}
