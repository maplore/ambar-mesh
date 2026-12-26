<script lang="ts">
  import { onMount, onDestroy } from "svelte";
  import maplibregl from "maplibre-gl";
  import { FrequencyTag } from "@totemui/svelte";
  import { STATE, hashPhase } from "./trippy/state.js";
  import { createGalaxyEngine } from "./trippy/galaxy.js";
  import { createOpticsEngine } from "./trippy/optics.js";
  import type { Balloon, FleetData, JetGrid, OmMode, RxStation, SectorPreset, Sonde, TrackFile } from "./types";
  import { fmtCoord, haversineKm, sampleJet250 } from "./data";

  interface Props {
    fleet: FleetData | null;
    balloons: Balloon[];
    sondes: Sonde[];
    rx: RxStation[];
    jet: JetGrid | null;
    sectors: SectorPreset[];
    sector: SectorPreset;
    selectedBalloon: Balloon | null;
    selectedSonde: Sonde | null;
    selectedTrack: TrackFile | null;
    omMode: OmMode;
    stillMode: boolean;
    flyVersion: number;
    active: boolean;
    onSelectSector: (s: SectorPreset) => void;
    onSelectBalloon: (b: Balloon) => void;
    onSelectSonde: (s: Sonde) => void;
    onHoverCraft?: (altKm: number, kind: "float" | "sonde", errKt: number) => void;
    onMapInteract?: (action: string) => void;
  }

  let {
    fleet,
    balloons,
    sondes,
    rx,
    jet,
    sectors,
    sector,
    selectedBalloon,
    selectedSonde,
    selectedTrack,
    omMode,
    stillMode,
    flyVersion,
    active,
    onSelectSector,
    onSelectBalloon,
    onSelectSonde,
    onHoverCraft,
    onMapInteract,
  }: Props = $props();

  let stageEl: HTMLDivElement;
  let mapEl: HTMLDivElement;
  let reticleEl: HTMLCanvasElement;
  let map: maplibregl.Map | null = null;
  let galaxy: { resize: () => void; destroy: () => void } | null = null;
  let optics: { resize: () => void; clearJet: () => void; pickNodeAt: (x: number, y: number) => any; destroy: () => void } | null = null;
  let mapReady = $state(false);

  let flatProj = $state(false);
  let flowMode = $state<"vivid" | "calm" | "off">("vivid");
  let showFloats = $state(true);
  let showSondes = $state(true);
  let showRx = $state(true);
  let showTwilight = $state(true);
  let showSectorRing = $state(true);

  let cursorLat = $state(21.5);
  let cursorLon = $state(79.0);
  let hoveredLabel = $state<string | null>(null);
  let lastHoverId: string | null = null;

  const cursorJet = $derived(sampleJet250(jet, cursorLat, cursorLon));
  const lockedCallsign = $derived(selectedBalloon?.callsign ?? selectedSonde?.serial ?? "NONE");

  const activeSectorCounts = $derived.by(() => {
    if (sector.id === "GLOBAL") {
      return { flt: balloons.length, snd: sondes.length, rxC: rx.length };
    }
    const flt = balloons.filter((b) => haversineKm(sector.lat, sector.lon, b.lat, b.lon) <= sector.rangeKm).length;
    const snd = sondes.filter((s) => haversineKm(sector.lat, sector.lon, s.lat, s.lon) <= sector.rangeKm).length;
    const rxC = rx.filter((r) => haversineKm(sector.lat, sector.lon, r.lat, r.lon) <= sector.rangeKm).length;
    return { flt, snd, rxC };
  });

  // Exact live ambarmesh.com basemap refinement: clear slate-navy landmasses vs deep abyssal oceans!
  function refineBasemap(m: maplibregl.Map) {
    const style = m.getStyle();
    if (!style || !style.layers) return;
    for (const layer of style.layers) {
      const id = layer.id.toLowerCase();
      try {
        if (layer.type === "background") {
          // Carto dark-matter draws landmasses via background!
          m.setPaintProperty(layer.id, "background-color", "#141D2D");
        } else if (layer.type === "fill" && (id.includes("water") || id.includes("ocean"))) {
          m.setPaintProperty(layer.id, "fill-color", id.includes("shadow") ? "#0A1120" : "#060A13");
        } else if (layer.type === "fill" && (id.includes("land") || id.includes("park") || id.includes("glacier") || id.includes("building"))) {
          m.setPaintProperty(layer.id, "fill-color", "#172235");
        } else if (layer.type === "line" && (id.includes("bound") || id.includes("admin") || id.includes("border"))) {
          m.setPaintProperty(layer.id, "line-color", "rgba(154, 182, 224, 0.26)");
        } else if (layer.type === "line" && (id.includes("road") || id.includes("motor") || id.includes("rail") || id.includes("waterway"))) {
          m.setPaintProperty(layer.id, "line-opacity", 0.12);
        } else if (layer.type === "symbol") {
          if (id.includes("country") || id.includes("continent") || id.includes("ocean") || id.includes("sea")) {
            m.setPaintProperty(layer.id, "text-color", "rgba(182, 198, 224, 0.54)");
            m.setPaintProperty(layer.id, "text-halo-color", "rgba(6, 10, 19, 0.92)");
            m.setPaintProperty(layer.id, "text-halo-width", 1.2);
          } else {
            m.setLayoutProperty(layer.id, "visibility", "none");
          }
        }
      } catch (_) {}
    }
  }

  function applyProjection(m: maplibregl.Map, isGlobe: boolean) {
    STATE.projection = isGlobe ? "globe" : "mercator";
    try {
      m.setProjection({ type: isGlobe ? "globe" : "mercator" });
      if (typeof (m as any).setSky === "function") {
        (m as any).setSky(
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
            : {},
        );
      }
    } catch (_) {}
    optics?.clearJet();
  }

  function drawSectorOverlay() {
    if (!reticleEl || !stageEl || !map || !mapReady) return;
    const rect = stageEl.getBoundingClientRect();
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const w = Math.max(1, Math.round(rect.width));
    const h = Math.max(1, Math.round(rect.height));
    if (reticleEl.width !== Math.round(w * dpr) || reticleEl.height !== Math.round(h * dpr)) {
      reticleEl.width = Math.round(w * dpr);
      reticleEl.height = Math.round(h * dpr);
      reticleEl.style.width = `${w}px`;
      reticleEl.style.height = `${h}px`;
    }
    const ctx = reticleEl.getContext("2d");
    if (!ctx) return;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, w, h);

    if (!showSectorRing || sector.id === "GLOBAL") return;

    // Draw crisp TOTEMui geodesic range ring around the active visitor/selected sector!
    const R = 6371;
    const ang = sector.rangeKm / R;
    const lat1 = (sector.lat * Math.PI) / 180;
    const lon1 = (sector.lon * Math.PI) / 180;
    const c = map.getCenter();

    const isFront = (lon: number, lat: number) => {
      if (flatProj) return true;
      const dLon = ((lon - c.lng + 540) % 360) - 180;
      return (
        Math.sin((lat * Math.PI) / 180) * Math.sin((c.lat * Math.PI) / 180) +
          Math.cos((lat * Math.PI) / 180) * Math.cos((c.lat * Math.PI) / 180) * Math.cos((dLon * Math.PI) / 180) >
        0.04
      );
    };

    const sparse = activeSectorCounts.flt === 0 || activeSectorCounts.rxC < 15;
    const stroke = sparse ? "rgba(240, 140, 204, 0.55)" : "rgba(62, 224, 168, 0.52)";
    const solid = sparse ? "#f08ccc" : "#3ee0a8";

    ctx.strokeStyle = stroke;
    ctx.setLineDash([4, 5]);
    ctx.lineWidth = 1;
    ctx.beginPath();
    let started = false;
    let prevX = 0;
    let topPt: { x: number; y: number } | null = null;
    for (let i = 0; i <= 72; i++) {
      const brg = (i / 72) * Math.PI * 2;
      const lat2 = Math.asin(Math.sin(lat1) * Math.cos(ang) + Math.cos(lat1) * Math.sin(ang) * Math.cos(brg));
      const lon2 =
        lon1 +
        Math.atan2(
          Math.sin(brg) * Math.sin(ang) * Math.cos(lat1),
          Math.cos(ang) - Math.sin(lat1) * Math.sin(lat2),
        );
      const dLat = (lat2 * 180) / Math.PI;
      const dLon = (((lon2 * 180) / Math.PI + 540) % 360) - 180;
      if (!isFront(dLon, dLat)) {
        started = false;
        continue;
      }
      const p = map.project([dLon, dLat]);
      if (i === 0) topPt = { x: p.x, y: p.y };
      if (!started || Math.abs(p.x - prevX) > 120) {
        ctx.moveTo(p.x, p.y);
        started = true;
      } else {
        ctx.lineTo(p.x, p.y);
      }
      prevX = p.x;
    }
    ctx.stroke();
    ctx.setLineDash([]);

    // Center crosshair at visitor/sector center
    if (isFront(sector.lon, sector.lat)) {
      const cp = map.project([sector.lon, sector.lat]);
      const cx = Math.round(cp.x);
      const cy = Math.round(cp.y);
      ctx.fillStyle = solid;
      ctx.fillRect(cx - 6, cy, 4, 1);
      ctx.fillRect(cx + 3, cy, 4, 1);
      ctx.fillRect(cx, cy - 6, 1, 4);
      ctx.fillRect(cx, cy + 3, 1, 4);
    }

    // Crisp TOTEMui sector readout tag perched cleanly at north edge of ring
    if (topPt && topPt.y > 24 && topPt.y < h - 24 && topPt.x > 40 && topPt.x < w - 40) {
      ctx.font = "11px Departure Mono, monospace";
      const tag = `${sector.label} · ${activeSectorCounts.flt} FLT · ${activeSectorCounts.snd} SND · ${activeSectorCounts.rxC} RX`;
      const tw = ctx.measureText(tag).width + 12;
      const tx = Math.max(8, Math.min(w - tw - 8, Math.round(topPt.x - tw / 2)));
      const ty = Math.max(20, Math.round(topPt.y) - 8);
      ctx.fillStyle = "rgba(7, 7, 10, 0.86)";
      ctx.fillRect(tx, ty - 14, tw, 17);
      ctx.strokeStyle = solid;
      ctx.strokeRect(tx + 0.5, ty - 13.5, tw - 1, 16);
      ctx.fillStyle = solid;
      ctx.fillText(tag, tx + 6, ty - 2);
    }
  }

  // Sync reactive Svelte telemetry into live trippy STATE engine
  $effect(() => {
    const fltArr = balloons.map((b) => Object.assign({}, b, { _ph: hashPhase(b.id || b.callsign) }));
    const sndArr = sondes.map((s) => Object.assign({}, s, { _ph: hashPhase(s.id || s.serial) }));
    const rxArr = rx.map((r) => Object.assign({}, r, { _ph: hashPhase(r.id || r.callsign) }));
    STATE.fleet = fleet ? ({ ...fleet, balloons: fltArr, sondes: sndArr } as any) : null;
    STATE.jetGrid = jet as any;
    STATE.rxStations = rxArr as any;
    const byCall = new Map();
    for (const r of rxArr) byCall.set(r.callsign, r);
    STATE.rxByCall = byCall;
    const topRx = [...rxArr].sort((a, b) => (b.spots_24h || 0) - (a.spots_24h || 0)).slice(0, 120);
    STATE.rxTopIds = new Set(topRx.map((r) => r.id));
    STATE.visible = { floats: fltArr as any, sondes: sndArr as any, rx: rxArr as any };
  });

  $effect(() => {
    STATE.layers = {
      floats: showFloats,
      sondes: showSondes,
      rx: showRx,
      trails: true,
      forecast: true,
      links: true,
    };
    STATE.twilight = showTwilight;
    STATE.flowMode = stillMode ? "off" : flowMode;
    STATE.paused = !active;
    STATE.reducedMotion = stillMode;
  });

  $effect(() => {
    if (selectedBalloon) {
      STATE.selected = { kind: "float", id: selectedBalloon.id, data: selectedBalloon } as any;
      STATE.selectedTrack = selectedTrack as any;
    } else if (selectedSonde) {
      STATE.selected = { kind: "sonde", id: selectedSonde.id, data: selectedSonde } as any;
      STATE.selectedTrack = null;
    } else {
      STATE.selected = null;
      STATE.selectedTrack = null;
    }
  });

  $effect(() => {
    // Re-center globe when sector changes (including visitor IP resolution!)
    const s = sector;
    if (map && mapReady) {
      map.flyTo({ center: [s.lon, s.lat], zoom: s.zoom, duration: 750, essential: true });
    }
  });

  $effect(() => {
    const v = flyVersion;
    const target = selectedBalloon ?? selectedSonde;
    if (v > 0 && target && map && mapReady) {
      map.easeTo({ center: [target.lon, target.lat], zoom: Math.max(map.getZoom(), 2.8), duration: 600 });
    }
  });

  $effect(() => {
    if (active && map && mapReady) {
      requestAnimationFrame(() => {
        map?.resize();
        galaxy?.resize();
        optics?.resize();
        drawSectorOverlay();
      });
    }
  });

  $effect(() => {
    // Trigger sector ring redraw on layer/sector/count changes
    void showSectorRing;
    void sector;
    void activeSectorCounts;
    void flatProj;
    drawSectorOverlay();
  });

  function toggleProjection() {
    flatProj = !flatProj;
    if (map && mapReady) {
      applyProjection(map, !flatProj);
      drawSectorOverlay();
    }
  }

  function cycleFlow() {
    flowMode = flowMode === "vivid" ? "calm" : flowMode === "calm" ? "off" : "vivid";
    if (flowMode === "off") optics?.clearJet();
  }

  function handleClick(e: maplibregl.MapMouseEvent) {
    if (!optics) return;
    const hit = optics.pickNodeAt(e.point.x, e.point.y);
    if (!hit) return;
    if (hit.kind === "float") onSelectBalloon(hit.data as Balloon);
    else if (hit.kind === "sonde") onSelectSonde(hit.data as Sonde);
  }

  function handleMove(e: maplibregl.MapMouseEvent) {
    cursorLat = e.lngLat.lat;
    cursorLon = e.lngLat.lng;
    if (!optics) return;
    const hit = optics.pickNodeAt(e.point.x, e.point.y);
    STATE.hovered = hit;
    if (hit) {
      const label =
        hit.kind === "float"
          ? `${hit.data.callsign} · ${(hit.data.alt_m / 1000).toFixed(1)} KM`
          : hit.kind === "sonde"
            ? `${hit.data.serial} · ${(hit.data.alt_m / 1000).toFixed(1)} KM`
            : `RX ${hit.data.callsign} · ${Math.round(hit.data.max_dist_km || 0)} KM`;
      hoveredLabel = label;
      if (hit.id !== lastHoverId) {
        lastHoverId = hit.id;
        if (hit.kind === "float" || hit.kind === "sonde") {
          onHoverCraft?.((hit.data.alt_m || 12000) / 1000, hit.kind, hit.data.models?.err_ecmwf_vec_kt ?? 0);
        }
      }
      if (map) map.getCanvas().style.cursor = "crosshair";
    } else {
      hoveredLabel = null;
      lastHoverId = null;
      if (map) map.getCanvas().style.cursor = "grab";
    }
  }

  onMount(() => {
    const isMobileTouch = typeof window !== "undefined" && window.matchMedia("(max-width: 900px)").matches;
    map = new maplibregl.Map({
      cooperativeGestures: isMobileTouch,
      container: mapEl,
      style: "https://basemaps.cartocdn.com/gl/dark-matter-gl-style/style.json",
      center: [sector.lon, sector.lat],
      zoom: sector.zoom,
      pitch: 14,
      bearing: 0,
      minZoom: 1.15,
      maxZoom: 12,
      attributionControl: false,
      canvasContextAttributes: { alpha: true, antialias: true },
    });
    map.addControl(new maplibregl.NavigationControl({ showCompass: true, showZoom: true }), "bottom-right");

    galaxy = createGalaxyEngine(map);
    optics = createOpticsEngine(map);

    const ready = () => {
      if (!map || mapReady) return;
      refineBasemap(map);
      applyProjection(map, !flatProj);
      STATE.mapReady = true;
      mapReady = true;
      galaxy?.resize();
      optics?.resize();
      drawSectorOverlay();
    };
    map.on("style.load", ready);
    map.on("load", ready);
    map.on("render", drawSectorOverlay);
    map.on("move", drawSectorOverlay);
    map.on("click", handleClick);
    map.on("dragend", (e) => { if (e.originalEvent) onMapInteract?.("globe_drag"); });
    map.on("zoomend", (e) => { if (e.originalEvent) onMapInteract?.("globe_zoom"); });
    map.on("mousemove", handleMove);

    const ro = new ResizeObserver(() => {
      map?.resize();
      galaxy?.resize();
      optics?.resize();
      drawSectorOverlay();
    });
    ro.observe(stageEl);

    return () => {
      ro.disconnect();
    };
  });

  onDestroy(() => {
    galaxy?.destroy();
    optics?.destroy();
    STATE.mapReady = false;
    map?.remove();
    map = null;
  });
</script>

<div class="map-shell">
  <!-- Docked clean single-line TOTEMui control toolbar over our trippy cosmic globe -->
  <div class="map-toolbar">
    <div class="tb-group" role="group" aria-label="Sector presets">
      {#each sectors as s (s.id)}
        <button
          type="button"
          class={["seg-btn", sector.id === s.id && "active"]}
          title={s.label}
          onclick={() => onSelectSector(s)}
        >
          {s.code}
        </button>
      {/each}
    </div>

    <div class="tb-group" role="group" aria-label="Sky layers">
      <button type="button" class={["lyr-btn", showFloats && "on"]} onclick={() => (showFloats = !showFloats)}>
        <i class="dot mint"></i>FLT
      </button>
      <button type="button" class={["lyr-btn", showSondes && "on"]} onclick={() => (showSondes = !showSondes)}>
        <i class="dot blue"></i>SND
      </button>
      <button type="button" class={["lyr-btn", showRx && "on"]} onclick={() => (showRx = !showRx)}>
        <i class="dot dim"></i>RX
      </button>
      <button type="button" class={["lyr-btn", showTwilight && "on"]} onclick={() => (showTwilight = !showTwilight)}>
        <i class="dot amber"></i>SUN
      </button>
      <button type="button" class={["lyr-btn", showSectorRing && "on"]} onclick={() => (showSectorRing = !showSectorRing)}>
        <i class="dot pink"></i>SEC
      </button>
    </div>

    <div class="tb-right">
      <button type="button" class="proj-btn" onclick={cycleFlow}>
        JET:{flowMode.toUpperCase()}
      </button>
      <button type="button" class="proj-btn" onclick={toggleProjection}>
        {flatProj ? "FLAT" : "GLOBE"}
      </button>
    </div>
  </div>

  <!-- Full Live Trippy Cosmic Canvas Stack (galaxy.js + transparent 3D globe + optics.js jet/skywave/lanterns + TOTEMui sector ring) -->
  <div class="map-stage" bind:this={stageEl}>
    <canvas id="galaxyCanvas" class="trippy-layer z0"></canvas>
    <div id="map" class="map-gl z1" bind:this={mapEl}></div>
    <canvas id="jetCanvas" class="trippy-layer z2"></canvas>
    <canvas id="opticsCanvas" class="trippy-layer z3"></canvas>
    <canvas class="trippy-layer z4" bind:this={reticleEl}></canvas>
  </div>

  <!-- Pinned single-line bottom telemetry status bar -->
  <div class="map-status">
    <div class="ms-left">
      <FrequencyTag frequency="14.0956 MHz" state="live" om={false} />
      <span class="coord">{fmtCoord(cursorLat, cursorLon)}</span>
      {#if cursorJet}
        <span class="sep">/</span>
        <span class="jet-val">JET 250hPa (12° VISUAL) {Math.round(cursorJet.speedKt)} KT · {String(Math.round(cursorJet.dirDeg)).padStart(3, "0")}°</span>
      {/if}
    </div>
    <div class="ms-right">
      {#if hoveredLabel}
        <span class="hover-tag">{hoveredLabel}</span>
      {:else}
        <span class="muted">LOCK</span>
        <span class="lock-val">{lockedCallsign}</span>
      {/if}
    </div>
  </div>
</div>

<style>
  .map-shell {
    display: flex;
    flex-direction: column;
    width: 100%;
    height: 100%;
    min-height: 0;
    overflow: hidden;
    background: #02040a;
  }
  .map-toolbar {
    flex: none;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    min-height: 36px;
    padding: 5px 10px;
    border-bottom: 1px solid var(--line-dim);
    background: var(--surface);
    z-index: 5;
  }
  .tb-group {
    display: inline-flex;
    align-items: center;
    border: 1px solid var(--line-dim);
  }
  .tb-right {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }
  .seg-btn,
  .lyr-btn,
  .proj-btn {
    background: var(--bg);
    border: 0;
    border-right: 1px solid var(--line-dim);
    color: var(--muted);
    padding: 4px 7px;
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    gap: 5px;
    transition: background-color 120ms ease-out, color 120ms ease-out;
  }
  .seg-btn:last-child,
  .lyr-btn:last-child {
    border-right: 0;
  }
  .seg-btn:hover,
  .lyr-btn:hover,
  .proj-btn:hover {
    color: var(--ink);
    background: var(--surface-2);
  }
  .seg-btn.active {
    background: var(--blue);
    color: var(--bg);
  }
  .lyr-btn.on { color: var(--ink); }
  .lyr-btn:not(.on) { opacity: 0.4; }
  .proj-btn {
    border: 1px solid var(--line);
    color: var(--ink-dim);
  }
  .dot {
    width: 5px;
    height: 5px;
    display: inline-block;
  }
  .dot.mint { background: var(--green); }
  .dot.blue { background: var(--blue); }
  .dot.pink { background: var(--pink); }
  .dot.amber { background: #f5c76a; }
  .dot.dim { background: var(--muted); }

  .map-stage {
    position: relative;
    flex: 1;
    width: 100%;
    min-height: 0;
    background: #02040a;
    overflow: hidden;
  }
  .map-gl {
    position: absolute;
    inset: 0;
  }
  .trippy-layer {
    position: absolute;
    inset: 0;
    pointer-events: none;
  }
  .z0 { z-index: 0; }
  .z1 { z-index: 1; }
  .z2 { z-index: 2; }
  .z3 { z-index: 3; }
  .z4 { z-index: 4; }

  .map-status {
    flex: none;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    min-height: 34px;
    padding: 5px 10px;
    border-top: 1px solid var(--line-dim);
    background: var(--surface);
    z-index: 5;
  }
  .ms-left,
  .ms-right {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }
  .coord { color: var(--ink); }
  .jet-val { color: var(--green); }
  .hover-tag { color: var(--blue); }
  .lock-val { color: var(--ink); }
  .muted { color: var(--muted); }
  .sep { color: var(--line); }

  @media (max-width: 900px) {
    .map-toolbar {
      flex-wrap: nowrap;
      overflow-x: auto;
      -webkit-overflow-scrolling: touch;
      scrollbar-width: none;
      gap: 6px;
      padding: 6px 8px;
    }
    .map-toolbar::-webkit-scrollbar { display: none; }
    .tb-group, .tb-right { flex: 0 0 auto; }
    .seg-btn, .lyr-btn, .proj-btn {
      min-height: 36px;
      padding: 0 10px;
    }
  }
</style>
