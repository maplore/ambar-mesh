import {
  STATE,
  TITLES,
  $,
  esc,
  fmt,
  hashPhase,
  subsolarPoint,
  modelErr,
  floatColor,
  buildVoyageChapters,
} from "./state.js";
import { createGalaxyEngine } from "./galaxy.js";
import { createOpticsEngine } from "./optics.js";
import { createAtmosphereLab } from "./atmosphere.js";
import { createInspector } from "./inspector.js";
import { createStratosphereAudio } from "./audio.js";
import { initAnalytics, trackEvent } from "./analytics.js";

const audio = createStratosphereAudio();

// Live UTC Clock
function updateFreshnessBadge() {
  const ind = $("freshInd"), txt = $("freshText");
  if (!ind || !txt || !STATE.status?.generated_utc) return;
  const ageMs = Date.now() - Date.parse(STATE.status.generated_utc);
  const ageMin = Math.max(0, Math.round(ageMs / 60000));
  txt.textContent = ageMin < 1 ? "Live" : `${ageMin}m ago`;
  ind.classList.remove("warn", "stale");
  if (ageMin >= 25) ind.classList.add("stale");
  else if (ageMin >= 11) ind.classList.add("warn");
  const arch = STATE.status.archive;
  ind.title = `Last Rust ingest: ${STATE.status.generated_utc} (${ageMin}m ago)${arch ? ` · ${arch.total_obs.toLocaleString()} archived fixes` : ""} — click to sync`;
}

function tickClock() {
  const n = new Date();
  $("utcClock").textContent = `${String(n.getUTCHours()).padStart(2, "0")}:${String(n.getUTCMinutes()).padStart(2, "0")} UTC`;
  updateFreshnessBadge();
}
tickClock();
setInterval(tickClock, 15000);

// Initialize MapLibre GL v5 (3D Living Globe + Stratospheric Limb Aura!)
const initialSun = subsolarPoint();
const map = new maplibregl.Map({
  container: "map",
  style: "https://basemaps.cartocdn.com/gl/dark-matter-gl-style/style.json",
  center: [Math.max(-60, Math.min(80, initialSun.lon - 20)), 22],
  zoom: window.innerWidth < 920 ? 1.32 : 1.82,
  pitch: 14,
  bearing: 0,
  minZoom: 1.15,
  maxZoom: 12,
  attributionControl: true,
  canvasContextAttributes: { alpha: true, antialias: true },
});

function applyGlobeProjection(isGlobe) {
  STATE.projection = isGlobe ? "globe" : "mercator";
  $("btnProjection").setAttribute("aria-pressed", String(isGlobe));
  $("projLabel").textContent = isGlobe ? "Globe" : "Flat";
  if (!STATE.mapReady) return;
  try {
    if (typeof map.setProjection === "function") {
      map.setProjection({ type: isGlobe ? "globe" : "mercator" });
    }
    if (typeof map.setSky === "function") {
      map.setSky(
        isGlobe
          ? {
              "sky-color": "rgba(0, 0, 0, 0)",
              "sky-horizon-blend": 0.14,
              "horizon-color": "rgba(56, 118, 206, 0.72)",
              "horizon-fog-blend": 0.28,
              "fog-color": "rgba(10, 22, 46, 0.55)",
              "fog-ground-blend": 0.16,
              "atmosphere-blend": ["interpolate", ["linear"], ["zoom"], 1, 0.88, 5, 0.45, 7, 0],
            }
          : {}
      );
    }
  } catch (_) {}
  optics.clearJet();
}

function refineBasemap() {
  const style = map.getStyle();
  if (!style || !style.layers) return;
  for (const layer of style.layers) {
    const id = layer.id.toLowerCase();
    try {
      if (layer.type === "background") {
        map.setPaintProperty(layer.id, "background-color", "#141D2D");
      } else if (layer.type === "fill" && (id.includes("water") || id.includes("ocean"))) {
        map.setPaintProperty(layer.id, "fill-color", "#060A13");
      } else if (layer.type === "fill" && (id.includes("land") || id.includes("park") || id.includes("glacier") || id.includes("building"))) {
        map.setPaintProperty(layer.id, "fill-color", "#172235");
      } else if (layer.type === "line" && (id.includes("bound") || id.includes("admin") || id.includes("border"))) {
        map.setPaintProperty(layer.id, "line-color", "rgba(154, 182, 224, 0.24)");
      } else if (layer.type === "line" && (id.includes("road") || id.includes("motor") || id.includes("rail"))) {
        map.setPaintProperty(layer.id, "line-opacity", 0.14);
      } else if (layer.type === "symbol") {
        map.setPaintProperty(layer.id, "text-color", "rgba(182, 198, 224, 0.56)");
        map.setPaintProperty(layer.id, "text-halo-color", "rgba(6, 10, 19, 0.92)");
        map.setPaintProperty(layer.id, "text-halo-width", 1.2);
      }
    } catch (_) {}
  }
}

const galaxy = createGalaxyEngine(map);
const optics = createOpticsEngine(map);
const inspector = createInspector({ onSelectNode: (kind, id) => selectNode(kind, id, { fly: true }) });
const atmoLab = createAtmosphereLab({
  onPickNode: (kind, id) => {
    setView("sky");
    selectNode(kind, id, { fly: true });
  },
});

function onStageReady() {
  if (!STATE.mapReady) {
    STATE.mapReady = true;
    refineBasemap();
    applyGlobeProjection(STATE.projection === "globe");
    galaxy.resize();
    optics.resize();
  }
}
map.on("style.load", onStageReady);
map.on("load", onStageReady);

// Canvas pointer hit-testing (hover tooltip + click select!)
const hoverTip = $("hoverTip");
let lastHoverId = null;

map.on("mousemove", (e) => {
  if (STATE.view !== "sky" && STATE.view !== "voyage") {
    hoverTip.classList.add("hidden");
    return;
  }
  const hit = optics.pickNodeAt(e.point.x, e.point.y);
  STATE.hovered = hit;
  if (hit) {
    map.getCanvas().style.cursor = "pointer";
    if (hit.id !== lastHoverId) {
      lastHoverId = hit.id;
      const altKm = hit.kind === "rx" ? 0 : (hit.data.alt_m || 12000) / 1000;
      audio.ping(altKm, hit.kind);
    }
    const d = hit.data;
    if (hit.kind === "float") {
      const err = modelErr(d);
      hoverTip.innerHTML = `<strong>${esc(d.callsign)}</strong> · ${fmt((d.alt_m || 12000) / 1000, 1, " km")}<br/><span class="dim">${fmt(d.obs_kt, 0, " kt")} drift${err != null ? ` · Δ ${err.toFixed(1)} kt` : ""} · ${esc(d.zone || "")}</span>`;
    } else if (hit.kind === "sonde") {
      hoverTip.innerHTML = `<strong>${esc(d.serial)}</strong> · ${esc(d.phase || "sonde")}<br/><span class="dim">${fmt((d.alt_m || 0) / 1000, 1, " km")} · ${esc(d.sonde_type || "")} · ${esc(d.zone || "")}</span>`;
    } else {
      hoverTip.innerHTML = `<strong>${esc(d.callsign)}</strong> · HF receiver<br/><span class="dim">${d.spots_24h.toLocaleString()} spots · max ${Math.round(d.max_dist_km || 0).toLocaleString()} km</span>`;
    }
    const tx = Math.min(window.innerWidth - 230, e.originalEvent.clientX + 14);
    const ty = Math.max(60, e.originalEvent.clientY - 12);
    hoverTip.style.left = `${tx}px`;
    hoverTip.style.top = `${ty}px`;
    hoverTip.classList.remove("hidden");
  } else {
    lastHoverId = null;
    map.getCanvas().style.cursor = "";
    hoverTip.classList.add("hidden");
  }
});

map.on("mouseout", () => {
  STATE.hovered = null;
  hoverTip.classList.add("hidden");
});

map.on("click", (e) => {
  if (STATE.view !== "sky" && STATE.view !== "voyage") return;
  const hit = optics.pickNodeAt(e.point.x, e.point.y);
  if (hit) {
    selectNode(hit.kind, hit.id, { fly: false });
  }
});

// ============================================================================
// ZERO-JUMP VIEW ROUTER (Sky | Voyage | Atmosphere | Scope)
// ============================================================================
function setView(view, opts = {}) {
  const valid = ["sky", "voyage", "atmosphere", "scope"];
  const v = valid.includes(view) ? view : "sky";
  STATE.view = v;
  trackEvent("view_switch", { view: v });
  document.body.dataset.view = v;

  document.querySelectorAll(".pnav-btn, .mnav-btn").forEach((btn) => {
    if (btn.dataset.view === v) btn.setAttribute("aria-current", "page");
    else btn.removeAttribute("aria-current");
  });

  if (v !== "sky") {
    setDrawerOpen(false);
    $("layersPop").classList.add("hidden");
    $("btnLayers").setAttribute("aria-expanded", "false");
  }

  if (v === "voyage") {
    $("voyageHud").setAttribute("aria-hidden", "false");
    if (!STATE.voyageChapters.length && STATE.fleet) buildVoyageChapters();
    goVoyage(opts.chapterIdx ?? STATE.voyageIdx ?? 0);
  } else {
    $("voyageHud").setAttribute("aria-hidden", "true");
  }

  $("atmosphereView").setAttribute("aria-hidden", String(v !== "atmosphere"));
  $("scopeView").setAttribute("aria-hidden", String(v !== "scope"));

  if (v === "atmosphere") {
    atmoLab.refreshCards();
  }

  if (!opts.skipHash) {
    const nextHash = `#${v}`;
    if (window.location.hash !== nextHash) {
      history.replaceState(null, "", nextHash);
    }
  }
}

function setDrawerOpen(open) {
  document.body.classList.toggle("drawer-open", open);
  $("nodeDrawer").setAttribute("aria-hidden", String(!open));
  $("btnToggleDrawer").setAttribute("aria-expanded", String(open));
}

// ============================================================================
// GUIDED VOYAGE DIRECTOR
// ============================================================================
function goVoyage(idx) {
  const chs = STATE.voyageChapters;
  if (!chs.length) return;
  const n = chs.length;
  const i = ((idx % n) + n) % n;
  STATE.voyageIdx = i;
  const ch = chs[i];

  $("voyageTitle").textContent = ch.title;
  $("voyageBody").textContent = ch.body;
  $("voyageMeta").textContent = ch.meta;
  $("btnVoyageNext").textContent = i === n - 1 ? "Restart tour" : "Next stop";

  $("voyageBars").innerHTML = chs
    .map((_, k) => `<i class="${k < i ? "done" : k === i ? "on" : ""}"></i>`)
    .join("");

  if (ch.mission) setMission(ch.mission, { keepSelection: true });

  if (ch.select) {
    selectNode(ch.select.kind, ch.select.id, { fly: false });
  } else {
    closeInspector();
  }

  if (STATE.mapReady && ch.camera) {
    const padRight = ch.select && window.innerWidth > 920 ? 370 : 0;
    map.flyTo({
      center: ch.camera.center,
      zoom: ch.camera.zoom,
      pitch: ch.camera.pitch ?? 20,
      bearing: ch.camera.bearing ?? 0,
      padding: { top: 64, bottom: 130, left: 40, right: padRight },
      duration: STATE.reducedMotion ? 0 : 1850,
      essential: true,
    });
  }
}

// ============================================================================
// MISSION FILTERING & NODE INDEX DRAWER
// ============================================================================
function setMission(mission, opts = {}) {
  STATE.mission = mission;
  $("missionTabs").querySelectorAll(".mtab").forEach((b) => {
    b.classList.toggle("active", b.dataset.mission === mission);
  });
  rebuildVisible();
  if (!opts.keepSelection && STATE.selected && mission !== "all") {
    const ok =
      (STATE.selected.kind === "float" && STATE.visible.floats.some((x) => x.id === STATE.selected.id))
      || (STATE.selected.kind === "sonde" && STATE.visible.sondes.some((x) => x.id === STATE.selected.id))
      || (STATE.selected.kind === "rx" && STATE.visible.rx.some((x) => x.id === STATE.selected.id));
    if (!ok) closeInspector();
  }
}

function rebuildVisible() {
  if (!STATE.fleet) return;
  const q = ($("drawerSearch").value || "").trim().toLowerCase();
  const m = STATE.mission;

  const matchQ = (txt) => !q || txt.toLowerCase().includes(q);
  const allFloats = STATE.fleet.balloons || [];
  const allSondes = STATE.fleet.sondes || [];
  const allRx = STATE.rxStations || [];

  let floats = [], sondes = [], rx = [];

  if (m === "all") {
    floats = allFloats;
    sondes = allSondes;
    rx = allRx;
  } else if (m === "circumnavigators") {
    floats = allFloats;
  } else if (m === "model_divergence") {
    floats = allFloats.filter((b) => b.alt_source === "telemetry" && (modelErr(b) || 0) >= 12);
    sondes = allSondes.filter((s) => s.phase !== "burst_float" && s.wind_alt_m != null && (modelErr(s) || 0) >= 22);
  } else if (m === "data_sparse") {
    floats = allFloats.filter((b) => b.sparse_corridor);
    sondes = allSondes.filter((s) => s.sparse_corridor);
    rx = allRx.filter((r) => r.sparse_corridor);
  } else if (m === "active_soundings") {
    sondes = allSondes;
  } else if (m === "rx_mesh") {
    rx = allRx;
  }

  if (q) {
    floats = floats.filter((b) => matchQ(`${b.callsign} ${b.hardware || ""} ${b.locator || ""} ${b.zone || ""}`));
    sondes = sondes.filter((s) => matchQ(`${s.serial} ${s.sonde_type || ""} ${s.uploader || ""} ${s.zone || ""}`));
    rx = rx.filter((r) => matchQ(`${r.callsign} ${r.loc || ""} ${r.receiver_sw || ""} ${r.zone || ""}`));
  }

  STATE.visible = { floats, sondes, rx };
  const totalVis = floats.length + sondes.length + rx.length;
  $("drawerTitle").textContent = `${TITLES[m] || "All active nodes"} · ${totalVis.toLocaleString()}`;
  renderDrawerList();
}

function renderDrawerList() {
  const list = $("feedList");
  const sortMode = $("feedSort").value;
  const rows = [];

  for (const b of STATE.visible.floats) {
    rows.push({
      kind: "float",
      id: b.id,
      title: b.callsign,
      sub: b.hardware || b.zone || "Solar float",
      glyph: "●",
      glyphCol: floatColor(modelErr(b)).hex,
      right: `${fmt((b.alt_m || 12000) / 1000, 1, "k")}${b.days_aloft ? ` · ${b.days_aloft}d` : ""}`,
      alt: b.alt_m || 0,
      err: modelErr(b) || -1,
      spd: b.obs_kt || 0,
      endurance: b.days_aloft || 0,
      rank: 3000 + (b.days_aloft || 0) * 5 + (modelErr(b) || 0) * 10,
    });
  }
  for (const s of STATE.visible.sondes) {
    const asc = s.phase === "ascending";
    rows.push({
      kind: "sonde",
      id: s.id,
      title: s.serial,
      sub: `${s.sonde_type || "Sonde"} · ${s.phase || ""}`,
      glyph: asc ? "▲" : s.phase === "descending" ? "▼" : "◆",
      glyphCol: asc ? "#34D399" : s.phase === "burst_float" ? "#7DD3FC" : "#95A4BD",
      right: `${fmt((s.alt_m || 0) / 1000, 1, " km")}`,
      alt: s.alt_m || 0,
      err: modelErr(s) || -1,
      spd: s.obs_kt || 0,
      endurance: 0,
      rank: 1500 + (asc ? 800 : 0) + (s.alt_m || 0) / 100,
    });
  }
  for (const r of STATE.visible.rx) {
    rows.push({
      kind: "rx",
      id: r.id,
      title: r.callsign,
      sub: [r.loc, r.receiver_sw].filter(Boolean).join(" · ") || "HF station",
      glyph: "+",
      glyphCol: "#2DD4BF",
      right: r.spots_24h >= 1000 ? `${(r.spots_24h / 1000).toFixed(1)}k` : String(r.spots_24h),
      alt: 0,
      err: -1,
      spd: 0,
      endurance: 0,
      rank: r.spots_24h / 100,
    });
  }

  rows.sort((a, b) => {
    if (sortMode === "alt") return b.alt - a.alt;
    if (sortMode === "err") return b.err - a.err;
    if (sortMode === "spd") return b.spd - a.spd;
    if (sortMode === "endurance") return b.endurance - a.endurance;
    return b.rank - a.rank;
  });

  const shown = rows.slice(0, 120);
  list.innerHTML = shown.map((r) => `
    <div class="nrow ${STATE.selected?.id === r.id ? "selected" : ""}" data-kind="${r.kind}" data-id="${esc(r.id)}">
      <span class="nr-glyph" style="color:${r.glyphCol}">${r.glyph}</span>
      <div class="nr-main">
        <div class="nr-id num">${esc(r.title)}</div>
        <div class="nr-sub">${esc(r.sub)}</div>
      </div>
      <div class="nr-right num">${esc(r.right)}</div>
    </div>
  `).join("") || `<div class="cmd-empty">No matching nodes</div>`;

  list.querySelectorAll(".nrow").forEach((el) => {
    el.addEventListener("click", () => {
      selectNode(el.dataset.kind, el.dataset.id, { fly: true });
    });
  });
}

// ============================================================================
// NODE SELECTION & TRACK FETCHING
// ============================================================================
async function selectNode(kind, id, opts = { fly: true }) {
  let data = null;
  if (kind === "float") data = (STATE.fleet?.balloons || []).find((b) => b.id === id);
  else if (kind === "sonde") data = (STATE.fleet?.sondes || []).find((s) => s.id === id);
  else if (kind === "rx") data = STATE.rxStations.find((r) => r.id === id);
  if (!data) return;

  STATE.selected = { kind, id, data };
  STATE.selectedTrack = null;
  document.body.classList.add("inspector-open");
  $("nodeInspector").classList.remove("hidden");

  audio.ping(kind === "rx" ? 0 : (data.alt_m || 12000) / 1000, kind);

  if (kind === "float") {
    inspector.renderFloat(data);
    if (data.track_file) {
      try {
        const trk = await fetch(data.track_file, { cache: "no-cache" }).then((r) => (r.ok ? r.json() : null));
        if (trk && STATE.selected?.id === id) {
          STATE.selectedTrack = trk;
          inspector.drawTrackCharts();
        }
      } catch (_) {}
    }
  } else if (kind === "sonde") {
    inspector.renderSonde(data);
  } else {
    inspector.renderRx(data);
  }

  renderDrawerList();

  if (opts.fly && STATE.mapReady) {
    const padRight = window.innerWidth > 920 ? 370 : 0;
    map.flyTo({
      center: [data.lon, data.lat],
      zoom: Math.max(map.getZoom(), kind === "rx" ? 4.3 : 4.6),
      pitch: Math.max(map.getPitch(), 24),
      padding: { top: 64, bottom: 90, left: 20, right: padRight },
      duration: STATE.reducedMotion ? 0 : 1100,
    });
  }
}

function closeInspector() {
  STATE.selected = null;
  STATE.selectedTrack = null;
  document.body.classList.remove("inspector-open");
  $("nodeInspector").classList.add("hidden");
  renderDrawerList();
}

// ============================================================================
// QUICK COMMAND / SEARCH MODAL (K)
// ============================================================================
function openCmd() {
  $("cmdBackdrop").classList.remove("hidden");
  $("cmdInput").value = "";
  renderCmdResults("");
  setTimeout(() => $("cmdInput").focus(), 20);
}

function closeCmd() {
  $("cmdBackdrop").classList.add("hidden");
}

function renderCmdResults(rawQ) {
  const q = rawQ.trim().toLowerCase();
  const out = [];
  for (const b of STATE.fleet?.balloons || []) {
    if (!q || `${b.callsign} ${b.hardware || ""} ${b.locator || ""} ${b.zone || ""}`.toLowerCase().includes(q)) {
      out.push({ kind: "float", id: b.id, title: b.callsign, sub: `Solar float · ${b.zone || ""}`, right: fmt((b.alt_m || 12000) / 1000, 1, " km"), col: "#F5E3AE", glyph: "●" });
    }
  }
  for (const s of STATE.fleet?.sondes || []) {
    if (!q || `${s.serial} ${s.sonde_type || ""} ${s.zone || ""}`.toLowerCase().includes(q)) {
      out.push({ kind: "sonde", id: s.id, title: s.serial, sub: `${s.sonde_type || "Sonde"} · ${s.zone || ""}`, right: fmt((s.alt_m || 0) / 1000, 1, " km"), col: "#34D399", glyph: "▲" });
    }
  }
  for (const r of STATE.rxStations || []) {
    if (!q || `${r.callsign} ${r.loc || ""} ${r.zone || ""}`.toLowerCase().includes(q)) {
      out.push({ kind: "rx", id: r.id, title: r.callsign, sub: `HF receiver · ${r.loc || ""} · ${r.zone || ""}`, right: `${r.spots_24h.toLocaleString()} spots`, col: "#2DD4BF", glyph: "+" });
    }
  }

  const hits = out.slice(0, 24);
  $("cmdResults").innerHTML = hits.map((h) => `
    <div class="nrow" data-kind="${h.kind}" data-id="${esc(h.id)}">
      <span class="nr-glyph" style="color:${h.col}">${h.glyph}</span>
      <div class="nr-main">
        <div class="nr-id num">${esc(h.title)}</div>
        <div class="nr-sub">${esc(h.sub)}</div>
      </div>
      <div class="nr-right num">${esc(h.right)}</div>
    </div>
  `).join("") || `<div class="cmd-empty">No matching nodes found</div>`;

  $("cmdResults").querySelectorAll(".nrow").forEach((el) => {
    el.addEventListener("click", () => {
      closeCmd();
      setView("sky");
      selectNode(el.dataset.kind, el.dataset.id, { fly: true });
    });
  });
}

// ============================================================================
// DATA INGESTION & REGIONAL RX HUB SELECTION
// ============================================================================
function pickRegionalRxHubs(stations) {
  const sorted = [...stations].sort((a, b) => (b.spots_24h || 0) - (a.spots_24h || 0));
  const picked = [];
  for (const r of sorted) {
    if (picked.length >= 28) break;
    const tooClose = picked.some((p) => Math.hypot(p.lat - r.lat, p.lon - r.lon) < 11);
    if (!tooClose) picked.push(r);
  }
  return new Set(picked.map((p) => p.id));
}

async function loadAllData() {
  try {
    const [fleet, rx, jet, status, timeseries] = await Promise.all([
      fetch("data/fleet.json", { cache: "no-cache" }).then((r) => r.json()),
      fetch("data/rx_stations.json", { cache: "no-cache" }).then((r) => r.json()),
      fetch("data/jet_250.json", { cache: "no-cache" }).then((r) => r.json()),
      fetch("data/status.json", { cache: "no-cache" }).then((r) => r.json()).catch(() => null),
      fetch("data/timeseries.json", { cache: "no-cache" }).then((r) => (r.ok ? r.json() : null)).catch(() => null),
    ]);

    for (const b of fleet.balloons || []) b._ph = hashPhase(b.id || b.callsign);
    for (const s of fleet.sondes || []) s._ph = hashPhase(s.id || s.serial);
    for (const r of rx || []) r._ph = hashPhase(r.id || r.callsign);

    STATE.fleet = fleet;
    STATE.rxStations = Array.isArray(rx) ? rx : [];
    STATE.rxByCall = new Map(STATE.rxStations.map((r) => [r.callsign.toUpperCase(), r]));
    STATE.rxTopIds = pickRegionalRxHubs(STATE.rxStations);
    STATE.jetGrid = jet;
    STATE.status = status;
    STATE.timeseries = timeseries;
    if (status?.generated_utc) STATE.lastIngestUtc = status.generated_utc;
    updateFreshnessBadge();

    const st = fleet.stats || {};
    $("cntFloats").textContent = st.active_balloons ?? "—";
    $("cntSondes").textContent = st.global_sondes_24h ?? "—";
    $("cntRx").textContent = st.global_wspr_rx_24h ?? "—";

    const sb = st.scoreboard || {};
    $("modelBenchLine").textContent = `ECMWF ${fmt(sb.ecmwf_mae_kt, 1)} kt · GFS ${fmt(sb.gfs_mae_kt, 1)} kt MAE (n=${sb.samples ?? 0})`;


    // Update Guide live flight story & verification heartbeat
    const vet = [...(fleet.balloons || [])].sort((a, b) => (b.days_aloft || 0) - (a.days_aloft || 0))[0];
    if (vet) {
      STATE._veteranId = vet.id;
      const stTag = $("storyLiveTag"), stTitle = $("storyLiveTitle"), stBody = $("storyLiveBody"), stBtn = $("btnLocateVeteran");
      if (stTag) stTag.textContent = vet.days_aloft ? `${vet.days_aloft} days` : "Live now";
      if (stTitle) stTitle.textContent = `${vet.callsign}: Flying live on solar power right now`;
      if (stBody) stBody.textContent = `Currently tracked on Ambar at ${((vet.alt_m || 12000) / 1000).toFixed(1)} km over ${vet.zone || "open sky"}, this lightweight ${vet.hardware || "WSPR"} payload has stayed aloft ${vet.days_aloft ? `${vet.days_aloft} days` : "across multiple continents"}${vet.est_laps ? ` (~${vet.est_laps.toFixed(1)} laps around Earth)` : ""} with zero battery onboard.`;
      if (stBtn) stBtn.textContent = `Locate ${vet.callsign} on the globe →`;
    }

    const sMae = $("specMae"), sSpots = $("specSpots"), sIng = $("specIngest");
    if (sMae) sMae.textContent = `ECMWF ${fmt(sb.ecmwf_mae_kt, 1)} kt · GFS ${fmt(sb.gfs_mae_kt, 1)} kt (n=${sb.samples ?? 0} verified floats)`;
    if (sSpots && status) sSpots.textContent = `${(status.wspr_spots_24h || 0).toLocaleString()} decoded spots`;
    if (sIng && status) {
      const aObs = status.archive ? ` · ${status.archive.total_obs.toLocaleString()} SQLite fixes` : "";
      sIng.textContent = `${Math.round((status.rss_kb || 0) / 1024)} MB RSS · ${status.ingest_ms} ms${aObs} (${status.generated_utc})`;
    }

    buildVoyageChapters();
    rebuildVisible();
    atmoLab.refreshCards();

    if (STATE.view === "voyage" && STATE.voyageChapters.length) {
      goVoyage(STATE.voyageIdx);
    }
  } catch (err) {
    console.error("Ambar data load failed:", err);
  }
}

// ============================================================================
// WIRE INTERACTIONS (Zero Layout Jump!)
// ============================================================================
document.querySelectorAll(".pnav-btn, .mnav-btn").forEach((btn) => {
  btn.addEventListener("click", () => setView(btn.dataset.view));
});

$("brandHome").addEventListener("click", (e) => {
  e.preventDefault();
  setView("sky");
  setMission("all");
  closeInspector();
  if (STATE.mapReady) {
    const sun = subsolarPoint();
    map.flyTo({ center: [Math.max(-60, Math.min(80, sun.lon - 20)), 22], zoom: window.innerWidth < 920 ? 1.32 : 1.82, pitch: 14, bearing: 0, padding: { top: 0, bottom: 0, left: 0, right: 0 }, duration: 900 });
  }
});


$("btnReturnSky").addEventListener("click", () => setView("sky"));
$("btnLocateVeteran")?.addEventListener("click", () => {
  if (!STATE._veteranId) return;
  setView("sky");
  selectNode("float", STATE._veteranId, { fly: true });
});
$("btnVoyagePrev").addEventListener("click", () => goVoyage(STATE.voyageIdx - 1));
$("btnVoyageNext").addEventListener("click", () => goVoyage(STATE.voyageIdx + 1));
$("btnVoyageExit").addEventListener("click", () => setView("sky"));

$("btnToggleDrawer").addEventListener("click", () => setDrawerOpen(!document.body.classList.contains("drawer-open")));
$("btnCloseDrawer").addEventListener("click", () => setDrawerOpen(false));
$("drawerSearch").addEventListener("input", () => rebuildVisible());
$("feedSort").addEventListener("change", () => renderDrawerList());

$("missionTabs").querySelectorAll(".mtab").forEach((btn) => {
  btn.addEventListener("click", () => setMission(btn.dataset.mission));
});

// Flow intensity toggle (Calm / Vivid / Still)
document.querySelectorAll("[data-flow]").forEach((btn) => {
  btn.addEventListener("click", () => {
    STATE.flowMode = btn.dataset.flow;
    document.querySelectorAll("[data-flow]").forEach((b) => b.setAttribute("aria-pressed", String(b === btn)));
    optics.clearJet();
  });
});

// Twilight & Galaxy scene toggles
$("btnTwilight").addEventListener("click", () => {
  STATE.twilight = !STATE.twilight;
  $("btnTwilight").setAttribute("aria-pressed", String(STATE.twilight));
});
$("btnGalaxy")?.addEventListener("click", () => {
  STATE.galaxyEnabled = !STATE.galaxyEnabled;
  $("btnGalaxy").setAttribute("aria-pressed", String(STATE.galaxyEnabled));
});

// Model switch (ECMWF / GFS)
document.querySelectorAll("[data-model]").forEach((btn) => {
  btn.addEventListener("click", () => {
    STATE.activeModel = btn.dataset.model;
    document.querySelectorAll("[data-model]").forEach((b) => b.classList.toggle("active", b === btn));
    rebuildVisible();
    if (STATE.selected?.kind === "float") { inspector.renderFloat(STATE.selected.data); inspector.drawTrackCharts(); }
    else if (STATE.selected?.kind === "sonde") inspector.renderSonde(STATE.selected.data);
  });
});

// Atmosphere filter & interferometer model toggles
document.querySelectorAll("[data-af]").forEach((btn) => {
  btn.addEventListener("click", () => {
    STATE.atmoFilter = btn.dataset.af;
    document.querySelectorAll("[data-af]").forEach((b) => b.classList.toggle("active", b === btn));
  });
});

document.querySelectorAll("[data-ifm]").forEach((btn) => {
  btn.addEventListener("click", () => {
    STATE.interfModel = btn.dataset.ifm;
    document.querySelectorAll("[data-ifm]").forEach((b) => b.classList.toggle("active", b === btn));
    atmoLab.refreshCards();
  });
});

// Optics popover
$("btnLayers").addEventListener("click", (e) => {
  e.stopPropagation();
  const hidden = $("layersPop").classList.toggle("hidden");
  $("btnLayers").setAttribute("aria-expanded", String(!hidden));
});
document.addEventListener("click", (e) => {
  if (!$("layersPop").contains(e.target) && e.target !== $("btnLayers")) {
    $("layersPop").classList.add("hidden");
    $("btnLayers").setAttribute("aria-expanded", "false");
  }
});

[["chkFloats", "floats"], ["chkSondes", "sondes"], ["chkRx", "rx"], ["chkTrails", "trails"], ["chkForecast", "forecast"], ["chkLinks", "links"]].forEach(([id, key]) => {
  $(id).addEventListener("change", (e) => { STATE.layers[key] = e.target.checked; });
});

// Topbar tools: Search (K), Sound, Globe/Flat toggle
$("btnOpenSearch").addEventListener("click", openCmd);
$("btnCloseCmd").addEventListener("click", closeCmd);
$("cmdBackdrop").addEventListener("click", (e) => { if (e.target === $("cmdBackdrop")) closeCmd(); });
$("cmdInput").addEventListener("input", (e) => renderCmdResults(e.target.value));

$("btnAudio").addEventListener("click", () => {
  const on = audio.toggle();
  STATE.audioOn = on;
  $("btnAudio").setAttribute("aria-pressed", String(on));
});

$("btnProjection").addEventListener("click", () => {
  applyGlobeProjection(STATE.projection !== "globe");
});

// Inspector controls
$("btnCloseInsp").addEventListener("click", closeInspector);
$("btnFlyNode").addEventListener("click", () => {
  if (STATE.selected?.data && STATE.mapReady) {
    map.flyTo({ center: [STATE.selected.data.lon, STATE.selected.data.lat], zoom: Math.max(map.getZoom(), 5.0), duration: 750 });
  }
});
$("btnCopyNode").addEventListener("click", async () => {
  try {
    const u = new URL(window.location.href);
    u.hash = STATE.selected ? `node:${STATE.selected.kind}:${STATE.selected.id}` : `#${STATE.view}`;
    await navigator.clipboard.writeText(u.toString());
    $("btnCopyNode").textContent = "✓";
    setTimeout(() => { $("btnCopyNode").textContent = "⧉"; }, 1200);
  } catch (_) {}
});

// Keyboard shortcuts
document.addEventListener("keydown", (e) => {
  const tag = (e.target?.tagName || "").toLowerCase();
  const typing = tag === "input" || tag === "textarea" || tag === "select";

  if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
    e.preventDefault();
    openCmd();
    return;
  }
  if (e.key === "Escape") {
    if (!$("cmdBackdrop").classList.contains("hidden")) closeCmd();
    else if (STATE.view !== "sky") setView("sky");
    else if (STATE.selected) closeInspector();
    else setDrawerOpen(false);
    return;
  }
  if (typing) return;
  if (e.key.toLowerCase() === "k" || e.key === "/") { e.preventDefault(); openCmd(); }
  else if (e.key.toLowerCase() === "i" && STATE.view === "sky") setDrawerOpen(!document.body.classList.contains("drawer-open"));
  else if (STATE.view === "voyage" && e.key === "ArrowRight") goVoyage(STATE.voyageIdx + 1);
  else if (STATE.view === "voyage" && e.key === "ArrowLeft") goVoyage(STATE.voyageIdx - 1);
});

// Honor initial hash (#sky, #voyage, #atmosphere, #scope, or #node:kind:id)
function applyInitialHash() {
  const h = (window.location.hash || "").replace(/^#/, "");
  const alias = { tour: "voyage", altitude: "atmosphere", about: "scope", guide: "scope" }[h] || h;
  if (["sky", "voyage", "atmosphere", "scope"].includes(alias)) {
    setView(alias, { skipHash: true });
  } else if (h.startsWith("node:")) {
    const parts = h.split(":");
    if (parts.length >= 3) {
      setTimeout(() => selectNode(parts[1], parts.slice(2).join(":"), { fly: true }), 900);
    }
  }
}

window.addEventListener("hashchange", applyInitialHash);
initAnalytics();
applyInitialHash();
loadAllData();
$("freshInd")?.addEventListener("click", () => loadAllData());

// Lightweight 60s status watchdog: hot-reloads full dataset the instant a new 5-minute Rust ingest completes
async function pollStatusWatchdog() {
  try {
    const st = await fetch("data/status.json", { cache: "no-cache" }).then((r) => (r.ok ? r.json() : null));
    if (!st) return;
    STATE.status = st;
    updateFreshnessBadge();
    if (st.generated_utc && st.generated_utc !== STATE.lastIngestUtc) {
      await loadAllData();
    }
  } catch (_) {}
}
setInterval(pollStatusWatchdog, 60 * 1000);
