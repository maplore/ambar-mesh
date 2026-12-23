import {
  STATE,
  ALL_BANDS,
  BAND_MAP,
  $,
  esc,
  fmt,
  fmtAge,
  subsolarPoint,
  solarElevationDeg,
  modelErr,
  errClass,
} from "./state.js";

function prepCanvas(canvas) {
  const dpr = Math.min(window.devicePixelRatio || 1, 2);
  const w = canvas.clientWidth || 310;
  const h = canvas.clientHeight || 100;
  canvas.width = Math.round(w * dpr);
  canvas.height = Math.round(h * dpr);
  const ctx = canvas.getContext("2d");
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.clearRect(0, 0, w, h);
  return { ctx, w, h };
}

function horizonSvg(altKm, maxRxKm) {
  const losKm = Math.round(3.57 * Math.sqrt(Math.max(100, altKm * 1000)));
  const hfLabel = maxRxKm ? `HF skywave ${Math.round(maxRxKm).toLocaleString()} km` : `Line of sight ${losKm} km`;
  const yCraft = Math.max(14, 52 - Math.min(34, altKm * 1.9));
  return `
    <svg class="fig-svg" viewBox="0 0 320 76" role="img" aria-label="Stratospheric altitude and horizon diagram">
      <defs>
        <radialGradient id="amberHalo" cx="50%" cy="50%" r="50%">
          <stop offset="0%" stop-color="#F5E3AE" stop-opacity="0.9"/>
          <stop offset="100%" stop-color="#F5E3AE" stop-opacity="0"/>
        </radialGradient>
      </defs>
      <path d="M 10 66 Q 160 44 310 66" fill="none" stroke="rgba(210,226,255,0.22)" stroke-width="1.2"/>
      <line x1="56" y1="${yCraft}" x2="56" y2="59" stroke="rgba(245,227,174,0.4)" stroke-dasharray="2 2.5" stroke-width="1"/>
      <line x1="56" y1="${yCraft}" x2="236" y2="57" stroke="rgba(56,189,248,0.45)" stroke-dasharray="2.5 3" stroke-width="1"/>
      <circle cx="56" cy="${yCraft}" r="11" fill="url(#amberHalo)"/>
      <circle cx="56" cy="${yCraft}" r="3.2" fill="#F5E3AE"/>
      <circle cx="236" cy="57" r="2.6" fill="#2DD4BF"/>
      <text x="12" y="13">${altKm.toFixed(1)} km altitude</text>
      <text x="308" y="13" text-anchor="end">${esc(hfLabel)}</text>
    </svg>
  `;
}

function bandStripSvg(bands, maxKm) {
  const activeSet = new Set(bands || []);
  const w = 320, pad = 12, gap = 4;
  const bw = (w - pad * 2 - gap * (ALL_BANDS.length - 1)) / ALL_BANDS.length;
  const cells = ALL_BANDS.map((b, i) => {
    const x = pad + i * (bw + gap);
    const on = activeSet.has(b);
    return `
      <rect x="${x.toFixed(1)}" y="24" width="${bw.toFixed(1)}" height="12" rx="2.5"
            fill="${on ? "#2DD4BF" : "rgba(255,255,255,0.06)"}"
            fill-opacity="${on ? "0.85" : "1"}"/>
      <text x="${(x + bw / 2).toFixed(1)}" y="49" text-anchor="middle" fill="${on ? "#D8F6F1" : "#5B6A82"}">${BAND_MAP[b]}</text>
    `;
  }).join("");
  return `
    <svg class="fig-svg" viewBox="0 0 ${w} 58" role="img" aria-label="Active amateur HF bands">
      <text x="${pad}" y="15">Active HF bands</text>
      <text x="${w - pad}" y="15" text-anchor="end">${maxKm ? `Max hop ${Math.round(maxKm).toLocaleString()} km` : ""}</text>
      ${cells}
    </svg>
  `;
}

export function createInspector({ onSelectNode }) {
  function drawFloatAlt(canvas, pts) {
    const { ctx, w, h } = prepCanvas(canvas);
    const pad = { l: 34, r: 8, t: 15, b: 14 };
    const pw = w - pad.l - pad.r, ph = h - pad.t - pad.b;
    ctx.font = "500 9.5px 'IBM Plex Sans', sans-serif";
    ctx.fillStyle = "#95A4BD";
    ctx.fillText("Altitude (km)", pad.l, 10);
    if (!pts || pts.length < 2) return;

    const t0 = pts[0].ts, t1 = pts[pts.length - 1].ts, span = Math.max(1, t1 - t0);
    const maxA = Math.max(16, ...pts.map((p) => (p.alt_m || 0) / 1000)) + 1.5;
    const xOf = (ts) => pad.l + ((ts - t0) / span) * pw;
    const yOf = (km) => pad.t + (1 - Math.max(0, km) / maxA) * ph;

    ctx.strokeStyle = "rgba(210,226,255,0.08)";
    for (const km of [5, 10, 15]) {
      if (km > maxA) continue;
      const y = yOf(km);
      ctx.beginPath(); ctx.moveTo(pad.l, y); ctx.lineTo(pad.l + pw, y); ctx.stroke();
      ctx.fillStyle = "#65748D";
      ctx.fillText(`${km}k`, 4, y + 3);
    }

    ctx.strokeStyle = "#F5E3AE";
    ctx.lineWidth = 1.7;
    ctx.beginPath();
    let started = false;
    pts.forEach((p, i) => {
      if (i > 0 && p.ts - pts[i - 1].ts > 7200) started = false;
      const x = xOf(p.ts), y = yOf((p.alt_m || 0) / 1000);
      if (!started) { ctx.moveTo(x, y); started = true; } else ctx.lineTo(x, y);
    });
    ctx.stroke();
  }

  function drawFloatWind(canvas, pts) {
    const { ctx, w, h } = prepCanvas(canvas);
    const pad = { l: 34, r: 8, t: 15, b: 16 };
    const pw = w - pad.l - pad.r, ph = h - pad.t - pad.b;
    const mKey = STATE.activeModel === "ecmwf" ? "ecmwf_kt" : "gfs_kt";
    ctx.font = "500 9.5px 'IBM Plex Sans', sans-serif";
    ctx.fillStyle = "#95A4BD";
    ctx.fillText(`Wind kt vs ${STATE.activeModel.toUpperCase()}`, pad.l, 10);
    if (!pts || pts.length < 2) return;

    // 5-point Gaussian daytime smoothing (respecting solar-night gaps!)
    const rawObs = pts.map((p) => p.obs_kt ?? p.wind_kt ?? null);
    const smoothObs = rawObs.map((v, i) => {
      if (v == null) return null;
      let sum = 0, wt = 0;
      for (let d = -2; d <= 2; d++) {
        const j = i + d;
        if (j < 0 || j >= pts.length || rawObs[j] == null) continue;
        if (Math.abs(pts[j].ts - pts[i].ts) > 7200) continue;
        const wk = d === 0 ? 4 : Math.abs(d) === 1 ? 2 : 1;
        sum += rawObs[j] * wk;
        wt += wk;
      }
      return wt ? sum / wt : v;
    });

    const t0 = pts[0].ts, t1 = pts[pts.length - 1].ts, span = Math.max(1, t1 - t0);
    const allV = [...smoothObs.filter((v) => v != null), ...pts.map((p) => p[mKey]).filter((v) => v != null)];
    const maxW = Math.max(60, ...(allV.length ? allV : [80])) * 1.12;
    const xOf = (ts) => pad.l + ((ts - t0) / span) * pw;
    const yOf = (kt) => pad.t + (1 - Math.max(0, kt) / maxW) * ph;

    ctx.strokeStyle = "rgba(210,226,255,0.08)";
    for (const kt of [40, 80, 120]) {
      if (kt > maxW) continue;
      const y = yOf(kt);
      ctx.beginPath(); ctx.moveTo(pad.l, y); ctx.lineTo(pad.l + pw, y); ctx.stroke();
      ctx.fillStyle = "#65748D";
      ctx.fillText(`${kt}`, 4, y + 3);
    }

    // Annotate long solar-night silence cleanly without blocky gray boxes
    for (let i = 1; i < pts.length; i++) {
      if (pts[i].ts - pts[i - 1].ts > 10800) {
        const xm = (xOf(pts[i - 1].ts) + xOf(pts[i].ts)) / 2;
        ctx.fillStyle = "rgba(148, 163, 224, 0.55)";
        ctx.textAlign = "center";
        ctx.fillText("solar night", xm, pad.t + ph / 2 + 3);
        ctx.textAlign = "start";
      }
    }

    // Soft shaded ribbon between observed and model wind
    ctx.fillStyle = "rgba(245, 227, 174, 0.11)";
    for (let i = 1; i < pts.length; i++) {
      if (pts[i].ts - pts[i - 1].ts > 7200) continue;
      const o0 = smoothObs[i - 1], o1 = smoothObs[i];
      const m0 = pts[i - 1][mKey], m1 = pts[i][mKey];
      if (o0 == null || o1 == null || m0 == null || m1 == null) continue;
      ctx.beginPath();
      ctx.moveTo(xOf(pts[i - 1].ts), yOf(o0));
      ctx.lineTo(xOf(pts[i].ts), yOf(o1));
      ctx.lineTo(xOf(pts[i].ts), yOf(m1));
      ctx.lineTo(xOf(pts[i - 1].ts), yOf(m0));
      ctx.closePath();
      ctx.fill();
    }

    // Model dashed line
    ctx.strokeStyle = STATE.activeModel === "ecmwf" ? "#38BDF8" : "#C084FC";
    ctx.lineWidth = 1.4;
    ctx.setLineDash([3, 3]);
    ctx.beginPath();
    let started = false;
    pts.forEach((p, i) => {
      if (i > 0 && p.ts - pts[i - 1].ts > 7200) started = false;
      const v = p[mKey];
      if (v == null) { started = false; return; }
      const x = xOf(p.ts), y = yOf(v);
      if (!started) { ctx.moveTo(x, y); started = true; } else ctx.lineTo(x, y);
    });
    ctx.stroke();
    ctx.setLineDash([]);

    // Observed solid warm-white line
    ctx.strokeStyle = "#FAF6EA";
    ctx.lineWidth = 1.8;
    ctx.beginPath();
    started = false;
    pts.forEach((p, i) => {
      if (i > 0 && p.ts - pts[i - 1].ts > 7200) started = false;
      const v = smoothObs[i];
      if (v == null) { started = false; return; }
      const x = xOf(p.ts), y = yOf(v);
      if (!started) { ctx.moveTo(x, y); started = true; } else ctx.lineTo(x, y);
    });
    ctx.stroke();

    ctx.fillStyle = "#65748D";
    ctx.fillText((pts[0].iso || "").slice(11, 16) + "Z", pad.l, h - 2);
    ctx.textAlign = "right";
    ctx.fillText((pts[pts.length - 1].iso || "").slice(11, 16) + "Z", pad.l + pw, h - 2);
    ctx.textAlign = "start";
  }

  function drawSondeTemp(canvas, prof) {
    const { ctx, w, h } = prepCanvas(canvas);
    const pad = { l: 34, r: 8, t: 15, b: 14 };
    const pw = w - pad.l - pad.r, ph = h - pad.t - pad.b;
    const pts = (prof || []).filter((p) => p.temp_c != null);
    ctx.font = "500 9.5px 'IBM Plex Sans', sans-serif";
    ctx.fillStyle = "#95A4BD";
    ctx.fillText("Temperature (°C vs km)", pad.l, 10);
    if (pts.length < 2) return;

    const maxA = Math.max(20, ...pts.map((p) => p.alt_m / 1000)) + 2;
    const minT = Math.min(-75, ...pts.map((p) => p.temp_c)) - 5;
    const maxT = Math.max(20, ...pts.map((p) => p.temp_c)) + 5;
    const xOf = (t) => pad.l + ((t - minT) / (maxT - minT)) * pw;
    const yOf = (km) => pad.t + (1 - km / maxA) * ph;

    ctx.strokeStyle = "rgba(56,189,248,0.28)";
    ctx.setLineDash([2, 3]);
    ctx.beginPath(); ctx.moveTo(xOf(0), pad.t); ctx.lineTo(xOf(0), pad.t + ph); ctx.stroke();
    ctx.setLineDash([]);

    ctx.strokeStyle = "#34D399";
    ctx.lineWidth = 1.8;
    ctx.beginPath();
    pts.forEach((p, i) => {
      const x = xOf(p.temp_c), y = yOf(p.alt_m / 1000);
      if (i === 0) ctx.moveTo(x, y); else ctx.lineTo(x, y);
    });
    ctx.stroke();
    ctx.fillStyle = "#65748D";
    ctx.fillText(`${Math.round(maxA)}k`, 4, pad.t + 6);
  }

  function drawSondeWind(canvas, prof) {
    const { ctx, w, h } = prepCanvas(canvas);
    const pad = { l: 34, r: 8, t: 15, b: 14 };
    const pw = w - pad.l - pad.r, ph = h - pad.t - pad.b;
    const pts = (prof || []).filter((p) => p.wind_kt != null);
    ctx.font = "500 9.5px 'IBM Plex Sans', sans-serif";
    ctx.fillStyle = "#95A4BD";
    if (pts.length < 2) {
      ctx.fillText("Wind shear profile", pad.l, 10);
      return;
    }
    const maxA = Math.max(20, ...pts.map((p) => p.alt_m / 1000)) + 2;
    const maxW = Math.max(60, ...pts.map((p) => p.wind_kt)) * 1.1;
    const xOf = (kt) => pad.l + (kt / maxW) * pw;
    const yOf = (km) => pad.t + (1 - km / maxA) * ph;

    ctx.fillText(`Wind shear (kt vs km, max ${Math.round(maxW)})`, pad.l, 10);
    ctx.strokeStyle = "#F5E3AE";
    ctx.lineWidth = 1.8;
    ctx.beginPath();
    pts.forEach((p, i) => {
      const x = xOf(p.wind_kt), y = yOf(p.alt_m / 1000);
      if (i === 0) ctx.moveTo(x, y); else ctx.lineTo(x, y);
    });
    ctx.stroke();
  }

  function renderFloat(b) {
    const sun = subsolarPoint();
    const inSun = solarElevationDeg(b.lat, b.lon, sun) > -2;
    $("inspKind").textContent = `${inSun ? "Sunlit solar float" : "Nocturnal solar float"} · ${b.modulation || b.source || "HF"}`;
    $("inspId").textContent = b.callsign;
    $("inspSub").textContent = [b.hardware || b.software_name, b.zone].filter(Boolean).join(" · ");

    const altKm = (b.alt_m || 12000) / 1000;
    const maxRxKm = (b.uploaders || []).reduce((m, u) => Math.max(m, u.dist_km || 0), 0);
    const eErr = modelErr(b, "ecmwf");
    const gErr = modelErr(b, "gfs");

    const ups = (b.uploaders || []).slice(0, 12).map((u) => {
      const rxMatch = STATE.rxByCall.get((u.callsign || "").toUpperCase());
      return `
        <div class="up-row num ${rxMatch ? "clickable" : ""}" ${rxMatch ? `data-rx-id="${esc(rxMatch.id)}"` : ""}>
          <span>${esc(u.callsign)}${rxMatch ? " ↗" : ""}</span>
          <span class="dim">${u.dist_km ? `${Math.round(u.dist_km).toLocaleString()} km` : ""}${u.snr != null ? ` · ${u.snr} dB` : ""}</span>
        </div>
      `;
    }).join("");

    $("inspBody").innerHTML = `
      <div class="stat-strip num">
        <div class="st-cell"><strong>${fmt(altKm, 1, " km")}</strong><span>${fmt(b.pressure_hpa, 0, " hPa")}</span></div>
        <div class="st-cell"><strong>${fmt(b.obs_kt, 0, " kt")}</strong><span>${b.obs_deg != null ? `to ${Math.round(b.obs_deg)}°` : "drift"}</span></div>
        <div class="st-cell"><strong>${fmt(b.temp_c, 0, "°C")}</strong><span>board temp</span></div>
        <div class="st-cell"><strong>${b.days_aloft != null ? `${b.days_aloft}d` : fmtAge(b.age_min)}</strong><span>${b.est_laps ? `~${b.est_laps.toFixed(1)} laps` : "last seen"}</span></div>
      </div>

      <div class="insp-block">${horizonSvg(altKm, maxRxKm)}</div>

      ${b.models ? `
        <div class="insp-block num">
          <div class="mod-row">
            <span class="dim">ECMWF</span>
            <span>${fmt(b.models.ecmwf?.speed_kt, 1, " kt")} → ${fmt(b.models.ecmwf?.heading_to_deg, 0, "°")}</span>
            <span class="err-val ${errClass(eErr)}">Δ ${fmt(eErr, 1, " kt")}</span>
          </div>
          <div class="mod-row">
            <span class="dim">GFS</span>
            <span>${fmt(b.models.gfs?.speed_kt, 1, " kt")} → ${fmt(b.models.gfs?.heading_to_deg, 0, "°")}</span>
            <span class="err-val ${errClass(gErr)}">Δ ${fmt(gErr, 1, " kt")}</span>
          </div>
          <div style="margin-top:7px;font-size:11px;color:var(--muted)">Map arrows: white observed · cyan ECMWF · violet GFS</div>
        </div>
      ` : ""}

      <div class="insp-block chart-pair">
        <div class="c-slot"><canvas id="cFloatAlt"></canvas></div>
        <div class="c-slot"><canvas id="cFloatWind"></canvas></div>
      </div>

      <div class="insp-block kv-grid num">
        <span class="kv-k">Position</span><span class="kv-v">${esc(b.locator || "—")} (${b.lat.toFixed(2)}°, ${b.lon.toFixed(2)}°)</span>
        ${b.hardware ? `<span class="kv-k">Hardware</span><span class="kv-v">${esc(b.hardware)}</span>` : ""}
        ${b.comment ? `<span class="kv-k">Notes</span><span class="kv-v">${esc(b.comment)}</span>` : ""}
        ${b.launch_date ? `<span class="kv-k">Launched</span><span class="kv-v">${esc(b.launch_date)}</span>` : ""}
        <span class="kv-k">Radio</span><span class="kv-v">${b.frequency_mhz ? `${b.frequency_mhz.toFixed(3)} MHz` : esc(b.modulation || "HF")}${b.snr != null ? ` · ${b.snr} dB` : ""}</span>
        <span class="kv-k">Seen</span><span class="kv-v">${esc((b.last_seen_iso || "").replace("T", " ").slice(5, 16))}Z (${fmtAge(b.age_min)} ago)</span>
      </div>

      ${ups ? `<div class="insp-block"><div class="up-head">Heard by (${b.uploaders.length})</div><div class="up-list">${ups}</div></div>` : ""}
    `;

    $("inspBody").querySelectorAll("[data-rx-id]").forEach((row) => {
      row.addEventListener("click", () => onSelectNode("rx", row.dataset.rxId));
    });
  }

  function renderSonde(s) {
    $("inspKind").textContent = `Radiosonde · ${s.phase || "sounding"}`;
    $("inspId").textContent = s.serial;
    $("inspSub").textContent = [s.manufacturer && s.sonde_type ? `${s.manufacturer} ${s.sonde_type}` : s.sonde_type, s.zone].filter(Boolean).join(" · ");

    const eErr = modelErr(s, "ecmwf");
    const gErr = modelErr(s, "gfs");

    $("inspBody").innerHTML = `
      <div class="stat-strip num">
        <div class="st-cell"><strong>${fmt((s.alt_m || 0) / 1000, 1, " km")}</strong><span>peak ${fmt((s.max_alt_m || s.alt_m || 0) / 1000, 1, " km")}</span></div>
        <div class="st-cell"><strong>${s.vel_v_ms != null ? `${s.vel_v_ms > 0 ? "+" : ""}${s.vel_v_ms.toFixed(1)}` : "—"}</strong><span>m/s vertical</span></div>
        <div class="st-cell"><strong>${fmt(s.temp_c, 0, "°C")}</strong><span>${s.humidity_pct != null ? `${Math.round(s.humidity_pct)}% RH` : "air temp"}</span></div>
        <div class="st-cell"><strong>${fmt(s.obs_kt, 0, " kt")}</strong><span>${s.obs_deg != null ? `to ${Math.round(s.obs_deg)}°` : "wind"}</span></div>
      </div>

      ${s.models ? `
        <div class="insp-block num">
          <div class="mod-row">
            <span class="dim">ECMWF</span>
            <span>${fmt(s.models.ecmwf?.speed_kt, 1, " kt")} → ${fmt(s.models.ecmwf?.heading_to_deg, 0, "°")}</span>
            <span class="err-val ${errClass(eErr)}">Δ ${fmt(eErr, 1, " kt")}</span>
          </div>
          <div class="mod-row">
            <span class="dim">GFS</span>
            <span>${fmt(s.models.gfs?.speed_kt, 1, " kt")} → ${fmt(s.models.gfs?.heading_to_deg, 0, "°")}</span>
            <span class="err-val ${errClass(gErr)}">Δ ${fmt(gErr, 1, " kt")}</span>
          </div>
        </div>
      ` : ""}

      ${s.profile?.length >= 2 ? `
        <div class="insp-block chart-pair">
          <div class="c-slot"><canvas id="cSondeTemp"></canvas></div>
          <div class="c-slot"><canvas id="cSondeWind"></canvas></div>
        </div>
      ` : ""}

      <div class="insp-block kv-grid num">
        <span class="kv-k">Position</span><span class="kv-v">${esc(s.locator || "—")} (${s.lat.toFixed(2)}°, ${s.lon.toFixed(2)}°)</span>
        <span class="kv-k">Radio</span><span class="kv-v">${s.frequency_mhz ? `${s.frequency_mhz.toFixed(1)} MHz` : "403 MHz"}</span>
        ${s.batt_v != null || s.sats != null ? `<span class="kv-k">Telemetry</span><span class="kv-v">${s.batt_v != null ? `${s.batt_v.toFixed(1)} V` : ""}${s.sats != null ? ` · ${s.sats} satellites` : ""}</span>` : ""}
        ${s.uploader ? `<span class="kv-k">Receiver</span><span class="kv-v">${esc(s.uploader)}${s.uploader_antenna ? ` · ${esc(s.uploader_antenna)}` : ""}</span>` : ""}
        <span class="kv-k">Seen</span><span class="kv-v">${esc((s.datetime || "").replace("T", " ").slice(5, 16))}Z (${fmtAge(s.age_min)} ago)</span>
      </div>
    `;

    if (s.profile?.length >= 2) {
      requestAnimationFrame(() => {
        const ct = $("cSondeTemp"), cw = $("cSondeWind");
        if (ct) drawSondeTemp(ct, s.profile);
        if (cw) drawSondeWind(cw, s.profile);
      });
    }
  }

  function renderRx(r) {
    $("inspKind").textContent = `Ground HF receiver${r.receiver_sw ? ` · ${r.receiver_sw}` : ""}`;
    $("inspId").textContent = r.callsign;
    $("inspSub").textContent = [r.loc, r.zone].filter(Boolean).join(" · ");

    const heardFloats = (STATE.fleet?.balloons || []).filter((b) =>
      (b.uploaders || []).some((u) => (u.callsign || "").toUpperCase() === r.callsign.toUpperCase())
    );

    const heardHtml = heardFloats.map((b) => `
      <div class="up-row num clickable" data-float-id="${esc(b.id)}">
        <span>${esc(b.callsign)} ↗</span>
        <span class="dim">${fmt((b.alt_m || 12000) / 1000, 1, " km")} · ${esc(b.zone || "")}</span>
      </div>
    `).join("");

    $("inspBody").innerHTML = `
      <div class="stat-strip num">
        <div class="st-cell"><strong>${r.spots_24h >= 1000 ? `${(r.spots_24h / 1000).toFixed(1)}k` : r.spots_24h}</strong><span>spots 24h</span></div>
        <div class="st-cell"><strong>${r.uniq_tx_24h}</strong><span>unique TX</span></div>
        <div class="st-cell"><strong>${r.max_dist_km ? `${(r.max_dist_km / 1000).toFixed(1)}k` : "—"}</strong><span>max km</span></div>
        <div class="st-cell"><strong>${esc(r.loc || "—")}</strong><span>grid</span></div>
      </div>

      <div class="insp-block">${bandStripSvg(r.bands, r.max_dist_km)}</div>

      <div class="insp-block kv-grid num">
        <span class="kv-k">Coords</span><span class="kv-v">${r.lat.toFixed(3)}°, ${r.lon.toFixed(3)}°</span>
        <span class="kv-k">Decoder</span><span class="kv-v">${esc(r.receiver_sw || "WSPR / SDR")}</span>
        <span class="kv-k">Seen</span><span class="kv-v">${esc((r.last_seen_iso || "").replace("T", " ").slice(5, 16))}Z</span>
      </div>

      ${heardHtml ? `<div class="insp-block"><div class="up-head">Active floats heard (${heardFloats.length})</div><div class="up-list">${heardHtml}</div></div>` : ""}
    `;

    $("inspBody").querySelectorAll("[data-float-id]").forEach((row) => {
      row.addEventListener("click", () => onSelectNode("float", row.dataset.floatId));
    });
  }

  function drawTrackCharts() {
    const pts = STATE.selectedTrack?.points;
    if (!pts || pts.length < 2) return;
    requestAnimationFrame(() => {
      const ca = $("cFloatAlt"), cw = $("cFloatWind");
      if (ca) drawFloatAlt(ca, pts);
      if (cw) drawFloatWind(cw, pts);
    });
  }

  return { renderFloat, renderSonde, renderRx, drawTrackCharts };
}
