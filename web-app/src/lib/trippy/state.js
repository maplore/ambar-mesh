export const TITLES = {
  all: "All active nodes",
  circumnavigators: "Solar pico floats",
  model_divergence: "Wind divergence cases",
  data_sparse: "Remote & oceanic corridors",
  active_soundings: "Synoptic radiosondes",
  rx_mesh: "Ground HF mesh",
};

export const BAND_MAP = {
  "-1": "2200m", 0: "630m", 1: "160m", 3: "80m", 5: "60m", 7: "40m",
  10: "30m", 14: "20m", 18: "17m", 21: "15m", 24: "12m", 28: "10m", 50: "6m", 144: "2m",
};

export const ALL_BANDS = [0, 1, 3, 5, 7, 10, 14, 18, 21, 24, 28];

export const STATE = {
  view: "sky",                 // sky | voyage | atmosphere | scope
  projection: "globe",         // globe | mercator
  flowMode: "vivid",           // vivid | calm | off
  twilight: true,
  galaxyEnabled: true,
  audioOn: false,
  atmoFilter: "all",           // all | floats | sondes | div
  interfModel: "ecmwf",        // ecmwf | gfs
  fleet: null,
  status: null,
  timeseries: null,
  lastIngestUtc: null,
  rxStations: [],
  rxByCall: new Map(),
  rxTopIds: new Set(),
  jetGrid: null,
  mission: "all",
  activeModel: "ecmwf",
  selected: null,              // { kind: "float"|"sonde"|"rx", id, data }
  selectedTrack: null,
  hovered: null,               // { kind, id, x, y, data }
  mapReady: false,
  paused: false,
  visible: { floats: [], sondes: [], rx: [] },
  layers: { floats: true, sondes: true, rx: true, trails: true, forecast: true, links: true },
  voyageChapters: [],
  voyageIdx: 0,
  reducedMotion: window.matchMedia("(prefers-reduced-motion: reduce)").matches,
};

export const $ = (id) => document.getElementById(id);

export const esc = (s) =>
  String(s ?? "")
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");

export const fmt = (v, d = 1, suf = "") =>
  v == null || Number.isNaN(v) ? "—" : `${Number(v).toFixed(d)}${suf}`;

export const fmtAge = (min) =>
  min == null ? "—" : min < 60 ? `${min}m` : `${Math.floor(min / 60)}h ${min % 60}m`;

export function hashPhase(str) {
  let h = 2166136261;
  for (let i = 0; i < str.length; i++) h = Math.imul(h ^ str.charCodeAt(i), 16777619);
  return ((h >>> 0) % 6283) / 1000;
}

export function smoothstep(a, b, x) {
  const t = Math.max(0, Math.min(1, (x - a) / (b - a)));
  return t * t * (3 - 2 * t);
}

// ============================================================================
// REAL ASTRONOMICAL SOLAR MATH (Subsolar Point + Solar Elevation for Day/Night)
// ============================================================================
export function subsolarPoint(date = new Date()) {
  const start = Date.UTC(date.getUTCFullYear(), 0, 0);
  const doy = (date.getTime() - start) / 86400000;
  const gamma = (2 * Math.PI / 365) * (doy - 1);
  const declRad =
    0.006918
    - 0.399912 * Math.cos(gamma)
    + 0.070257 * Math.sin(gamma)
    - 0.006758 * Math.cos(2 * gamma)
    + 0.000907 * Math.sin(2 * gamma)
    - 0.002697 * Math.cos(3 * gamma)
    + 0.00148 * Math.sin(3 * gamma);
  const utcHours = date.getUTCHours() + date.getUTCMinutes() / 60 + date.getUTCSeconds() / 3600;
  let lonDeg = (12 - utcHours) * 15;
  while (lonDeg > 180) lonDeg -= 360;
  while (lonDeg < -180) lonDeg += 360;
  return {
    lat: (declRad * 180) / Math.PI,
    lon: lonDeg,
    declRad,
    lonRad: (lonDeg * Math.PI) / 180,
  };
}

export function solarElevationDeg(lat, lon, sun) {
  const phi = (lat * Math.PI) / 180;
  const lam = (lon * Math.PI) / 180;
  const sinEl =
    Math.sin(phi) * Math.sin(sun.declRad)
    + Math.cos(phi) * Math.cos(sun.declRad) * Math.cos(lam - sun.lonRad);
  return (Math.asin(Math.max(-1, Math.min(1, sinEl))) * 180) / Math.PI;
}

// ============================================================================
// SPHERICAL & GLOBE GEOMETRY HELPERS
// ============================================================================
export function hemisphereFactor(lon, lat, centerLng, centerLat, zoom, isGlobe) {
  if (!isGlobe || zoom >= 5.8) return 1;
  const p1 = (lat * Math.PI) / 180;
  const l1 = (lon * Math.PI) / 180;
  const p2 = (centerLat * Math.PI) / 180;
  const l2 = (centerLng * Math.PI) / 180;
  const dot = Math.sin(p1) * Math.sin(p2) + Math.cos(p1) * Math.cos(p2) * Math.cos(l1 - l2);
  // MapLibre globe horizon sits near dot ~ 0.06 at low zoom, widening as you zoom in
  const horizon = Math.max(-0.18, 0.06 - Math.max(0, zoom - 2.0) * 0.07);
  if (dot <= horizon) return 0;
  return smoothstep(horizon, horizon + 0.22, dot);
}

export function splitAntimeridian(coords) {
  if (!coords || coords.length < 2) return [];
  const segs = [];
  let cur = [coords[0]];
  for (let i = 1; i < coords.length; i++) {
    if (Math.abs(coords[i][0] - coords[i - 1][0]) > 180) {
      if (cur.length >= 2) segs.push(cur);
      cur = [coords[i]];
    } else {
      cur.push(coords[i]);
    }
  }
  if (cur.length >= 2) segs.push(cur);
  return segs;
}

export function greatCircleSegments(lat1, lon1, lat2, lon2, steps = 32) {
  const p1 = (lat1 * Math.PI) / 180, l1 = (lon1 * Math.PI) / 180;
  const p2 = (lat2 * Math.PI) / 180, l2 = (lon2 * Math.PI) / 180;
  const x1 = Math.cos(p1) * Math.cos(l1), y1 = Math.cos(p1) * Math.sin(l1), z1 = Math.sin(p1);
  const x2 = Math.cos(p2) * Math.cos(l2), y2 = Math.cos(p2) * Math.sin(l2), z2 = Math.sin(p2);
  const dot = Math.max(-1, Math.min(1, x1 * x2 + y1 * y2 + z1 * z2));
  const omega = Math.acos(dot);
  const pts = [];
  for (let i = 0; i <= steps; i++) {
    const f = i / steps;
    let x, y, z;
    if (omega < 1e-4) {
      x = x1 + (x2 - x1) * f; y = y1 + (y2 - y1) * f; z = z1 + (z2 - z1) * f;
    } else {
      const s = Math.sin(omega);
      const a = Math.sin((1 - f) * omega) / s;
      const b = Math.sin(f * omega) / s;
      x = a * x1 + b * x2; y = a * y1 + b * y2; z = a * z1 + b * z2;
    }
    const lat = (Math.atan2(z, Math.hypot(x, y)) * 180) / Math.PI;
    const lon = (Math.atan2(y, x) * 180) / Math.PI;
    pts.push([lon, lat]);
  }
  return splitAntimeridian(pts);
}

// ============================================================================
// TELEMETRY HELPERS & COLOR RAMPS
// ============================================================================
export function modelErr(obj, modelName = STATE.activeModel) {
  const m = obj?.models;
  if (!m) return null;
  const v = modelName === "ecmwf" ? m.err_ecmwf_vec_kt : m.err_gfs_vec_kt;
  if (v != null) return v;
  const s = modelName === "ecmwf" ? m.err_ecmwf_spd_kt : m.err_gfs_spd_kt;
  return s != null ? Math.abs(s) : null;
}

export function floatColor(errKt) {
  if (errKt == null) return { hex: "#F5E3AE", rgb: [245, 227, 174] };
  if (errKt <= 6) return { hex: "#5EEAD4", rgb: [94, 234, 212] };
  if (errKt <= 15) return { hex: "#F5E3AE", rgb: [245, 227, 174] };
  return { hex: "#FB7185", rgb: [251, 113, 133] };
}

export function errClass(errKt) {
  if (errKt == null) return "err-slate";
  if (errKt <= 6) return "err-ok";
  if (errKt <= 15) return "err-watch";
  return "err-high";
}

export function windColorRgb(kt) {
  if (kt < 32) return [110, 128, 245];      // nocturnal indigo
  if (kt < 68) return [56, 189, 248];       // glacial cyan
  if (kt < 104) return [192, 132, 252];     // iridescent violet
  return [245, 227, 174];                   // molten jet gold
}

// Bilinear sampler for 250 hPa ECMWF wind grid
export function sampleJetWind(lat, lon) {
  const g = STATE.jetGrid;
  if (!g || !g.u || !g.v) return null;
  let nlon = lon;
  while (nlon < g.lon0) nlon += 360;
  while (nlon >= g.lon0 + 360) nlon -= 360;
  const fy = (lat - g.lat0) / g.dlat;
  const fx = (nlon - g.lon0) / g.dlon;
  if (fy < 0 || fy > g.ny - 1) return null;
  const y0 = Math.floor(fy), y1 = Math.min(g.ny - 1, y0 + 1);
  const x0 = ((Math.floor(fx) % g.nx) + g.nx) % g.nx;
  const x1 = (x0 + 1) % g.nx;
  const ty = fy - y0, tx = fx - Math.floor(fx);
  const i00 = y0 * g.nx + x0, i10 = y0 * g.nx + x1, i01 = y1 * g.nx + x0, i11 = y1 * g.nx + x1;
  const u = (g.u[i00] * (1 - tx) + g.u[i10] * tx) * (1 - ty) + (g.u[i01] * (1 - tx) + g.u[i11] * tx) * ty;
  const v = (g.v[i00] * (1 - tx) + g.v[i10] * tx) * (1 - ty) + (g.v[i01] * (1 - tx) + g.v[i11] * tx) * ty;
  return { u, v, spd: Math.hypot(u, v) };
}

// ============================================================================
// DYNAMIC VOYAGE CHAPTER GENERATOR (Derived from Today's Live Sky)
// ============================================================================
export function buildVoyageChapters() {
  const floats = STATE.fleet?.balloons || [];
  const sondes = STATE.fleet?.sondes || [];
  const rx = STATE.rxStations || [];
  const chapters = [];

  const veteran = [...floats].sort((a, b) => (b.days_aloft || 0) - (a.days_aloft || 0) || (b.alt_m || 0) - (a.alt_m || 0))[0];
  if (veteran) {
    const days = veteran.days_aloft ? `${veteran.days_aloft} days aloft` : `${fmt((veteran.alt_m || 12000) / 1000, 1)} km altitude`;
    const laps = veteran.est_laps ? ` · ~${veteran.est_laps.toFixed(1)} laps` : "";
    chapters.push({
      id: "veteran",
      title: "Longest flight aloft",
      body: `${veteran.callsign} is drifting at ${(veteran.alt_m / 1000).toFixed(1)} km over ${veteran.zone || "open ocean"}. Weighing under 20 grams with no battery, it powers down at sunset, wakes at sunrise, and transmits low-power HF beacons.`,
      meta: `${veteran.callsign} · ${days}${laps} · ${fmt(veteran.obs_kt, 0, " kt")}`,
      mission: "circumnavigators",
      select: { kind: "float", id: veteran.id, data: veteran },
      camera: { center: [veteran.lon, veteran.lat], zoom: 4.1, pitch: 28, bearing: -12 },
    });
  }

  const diverged = [...floats]
    .filter((b) => b.alt_source === "telemetry" && modelErr(b) != null)
    .sort((a, b) => (modelErr(b) || 0) - (modelErr(a) || 0))[0]
    || [...sondes].filter((s) => modelErr(s) != null).sort((a, b) => (modelErr(b) || 0) - (modelErr(a) || 0))[0];
  if (diverged) {
    const isFloat = Boolean(diverged.callsign);
    const err = modelErr(diverged);
    const name = isFloat ? diverged.callsign : diverged.serial;
    chapters.push({
      id: "divergence",
      title: "Largest forecast wind error",
      body: `At ${(diverged.alt_m / 1000).toFixed(1)} km over ${diverged.zone || "this corridor"}, ${name} measures ${fmt(diverged.obs_kt, 0, " kt")} while ${STATE.activeModel.toUpperCase()} differs by ${fmt(err, 1, " kt")} in vector wind.`,
      meta: `${name} · Δ ${fmt(err, 1, " kt")} vs ${STATE.activeModel.toUpperCase()}`,
      mission: "model_divergence",
      select: { kind: isFloat ? "float" : "sonde", id: diverged.id, data: diverged },
      camera: { center: [diverged.lon, diverged.lat], zoom: 4.5, pitch: 34, bearing: 16 },
    });
  }

  const climber = [...sondes]
    .filter((s) => s.phase === "ascending" || s.phase === "burst_float")
    .sort((a, b) => (b.alt_m || 0) - (a.alt_m || 0))[0]
    || [...sondes].sort((a, b) => (b.max_alt_m || b.alt_m || 0) - (a.max_alt_m || a.alt_m || 0))[0];
  if (climber) {
    chapters.push({
      id: "spire",
      title: "Highest active weather sounding",
      body: `Radiosonde ${climber.serial} (${climber.sonde_type || "weather sonde"}) is reporting at ${(climber.alt_m / 1000).toFixed(1)} km. Volunteer 403 MHz receivers log its vertical temperature, humidity, and wind shear until burst.`,
      meta: `${climber.serial} · ${(climber.alt_m / 1000).toFixed(1)} km · ${climber.temp_c != null ? climber.temp_c.toFixed(0) + " °C" : climber.phase}`,
      mission: "active_soundings",
      select: { kind: "sonde", id: climber.id, data: climber },
      camera: { center: [climber.lon, climber.lat], zoom: 5.2, pitch: 44, bearing: -18 },
    });
  }

  const remote = [...floats].find((b) => b.sparse_corridor && b.id !== veteran?.id && b.id !== diverged?.id)
    || [...sondes].find((s) => s.sparse_corridor && s.id !== climber?.id);
  if (remote) {
    const isFloat = Boolean(remote.callsign);
    const name = isFloat ? remote.callsign : remote.serial;
    chapters.push({
      id: "remote",
      title: "Data-sparse upper-air corridor",
      body: `${name} is reporting from ${(remote.alt_m / 1000).toFixed(1)} km over ${remote.zone || "open ocean"}, far from routine twice-daily land radiosonde launch sites.`,
      meta: `${name} · ${remote.zone} · ${(remote.alt_m / 1000).toFixed(1)} km`,
      mission: "data_sparse",
      select: { kind: isFloat ? "float" : "sonde", id: remote.id, data: remote },
      camera: { center: [remote.lon, remote.lat], zoom: 3.8, pitch: 26, bearing: 8 },
    });
  }

  const bigEar = [...rx].sort((a, b) => (b.max_dist_km || 0) - (a.max_dist_km || 0))[0];
  if (bigEar) {
    chapters.push({
      id: "ear",
      title: "Longest HF skywave reception",
      body: `Ground receiver ${bigEar.callsign} decoded ${bigEar.spots_24h.toLocaleString()} weak-signal WSPR transmissions in 24 hours, including ionospheric hops up to ${Math.round(bigEar.max_dist_km).toLocaleString()} km.`,
      meta: `${bigEar.callsign} · ${bigEar.uniq_tx_24h} transmitters · max ${Math.round(bigEar.max_dist_km).toLocaleString()} km`,
      mission: "rx_mesh",
      select: { kind: "rx", id: bigEar.id, data: bigEar },
      camera: { center: [bigEar.lon, bigEar.lat], zoom: 4.4, pitch: 30, bearing: -10 },
    });
  }

  const sun = subsolarPoint();
  chapters.push({
    id: "planet",
    title: "Global 250 hPa jet flow",
    body: `All ${floats.length} solar balloons, ${sondes.length} radiosondes, and ${rx.length.toLocaleString()} ground receivers plotted together over the current 250 hPa ECMWF wind field and solar terminator.`,
    meta: `250 hPa peak ${Math.round(STATE.jetGrid?.speed_kt_max || 140)} kt · ${(STATE.fleet?.stats?.missions?.all_nodes || 0).toLocaleString()} nodes`,
    mission: "all",
    select: null,
    camera: { center: [sun.lon - 25, 22], zoom: 1.82, pitch: 12, bearing: 0 },
  });

  STATE.voyageChapters = chapters;
  return chapters;
}
