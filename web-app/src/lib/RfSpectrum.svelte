<script lang="ts">
  import { onMount, onDestroy } from "svelte";
  import { Fader, FrequencyTag, Meter, Panel, Switch, Value } from "@totemui/svelte";
  import type { Balloon, OmMode, RxStation, SectorPreset } from "./types";
  import { HF_BANDS } from "./types";
  import { haversineKm } from "./data";

  interface Props {
    balloons: Balloon[];
    rx: RxStation[];
    wsprSpots24h: number;
    localSector: SectorPreset;
    omMode: OmMode;
    stillMode: boolean;
    active: boolean;
    audioOn: boolean;
    audioGain: number;
    audioLevel: number;
    onToggleAudio: () => void;
    onChangeGain: (pct: number) => void;
    onBandChange?: (mhz: number) => void;
    onInspectBalloon: (b: Balloon) => void;
  }

  let {
    balloons,
    rx,
    wsprSpots24h,
    localSector,
    omMode,
    stillMode,
    active,
    audioOn,
    audioGain,
    audioLevel,
    onToggleAudio,
    onChangeGain,
    onBandChange,
    onInspectBalloon,
  }: Props = $props();

  let localGain = $state(70);
  $effect(() => {
    localGain = audioGain;
  });

  let selectedBand = $state(HF_BANDS[0]);
  let minReachK = $state(2);
  const minReachKm = $derived(minReachK * 1000);

  let canvasEl: HTMLCanvasElement;
  let rafId = 0;
  let lastDraw = 0;
  let frameIdx = 0;

  const bandStats = $derived(
    HF_BANDS.map((band) => {
      const list = rx.filter((r) => r.bands?.includes(band.mhz));
      const maxKm = list.reduce((m, r) => Math.max(m, r.max_dist_km || 0), 0);
      return { ...band, count: list.length, maxKm };
    }),
  );

  const filteredRx = $derived(
    rx
      .filter((r) => r.bands?.includes(selectedBand.mhz) && (r.max_dist_km || 0) >= minReachKm)
      .sort((a, b) => b.spots_24h - a.spots_24h)
      .slice(0, 40),
  );

  const regionalRx = $derived.by(() => {
    const loc = rx.filter((r) => haversineKm(localSector.lat, localSector.lon, r.lat, r.lon) <= localSector.rangeKm).length;
    const eur = rx.filter((r) => r.zone.toLowerCase().includes("europe")).length;
    const nam = rx.filter((r) => r.zone.toLowerCase().includes("north america")).length;
    return { loc, eur, nam, total: rx.length };
  });

  const carriers = $derived(
    balloons.slice(0, 42).map((b, i) => {
      let h = 0;
      for (let k = 0; k < b.callsign.length; k++) h = (h * 31 + b.callsign.charCodeAt(k)) % 1000;
      const offsetHz = 1408 + (h % 184);
      const strength = Math.min(1, 0.28 + Math.log10(Math.max(1, (b.rx_count || 1) * 4)) * 0.32 + ((b.max_rx_km || 500) / 20000) * 0.25);
      const err = b.models?.err_ecmwf_vec_kt ?? 0;
      return {
        balloon: b,
        offsetHz,
        strength,
        snrDb: Math.round(-28 + strength * 24),
        hot: err >= 15,
        slot: i,
      };
    }),
  );

  const WF_ROWS = 40;
  const WF_BINS = 160;
  let waterfall: Uint8Array[] = Array.from({ length: WF_ROWS }, () => new Uint8Array(WF_BINS));

  function drawScope(now: number) {
    rafId = requestAnimationFrame(drawScope);
    const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    const interval = stillMode || reduced ? 350 : 1000 / 15;
    if (now - lastDraw < interval) return;
    lastDraw = now;
    if (!stillMode && !reduced) frameIdx++;

    if (!active || !canvasEl) return;
    const ctx = canvasEl.getContext("2d");
    if (!ctx) return;

    const w = canvasEl.width;
    const h = canvasEl.height;
    const specH = Math.round(h * 0.56);
    const wfY = specH + 22;
    const wfH = h - wfY - 4;

    ctx.fillStyle = "#07070a";
    ctx.fillRect(0, 0, w, h);

    ctx.strokeStyle = "#202028";
    ctx.lineWidth = 1;
    for (let gy = 20; gy < specH; gy += 32) {
      ctx.beginPath();
      ctx.moveTo(0, gy + 0.5);
      ctx.lineTo(w, gy + 0.5);
      ctx.stroke();
    }
    for (let gx = 0; gx < w; gx += Math.round(w / 10)) {
      ctx.beginPath();
      ctx.moveTo(gx + 0.5, 0);
      ctx.lineTo(gx + 0.5, specH);
      ctx.stroke();
    }

    const bins = new Float32Array(WF_BINS);
    for (let i = 0; i < WF_BINS; i++) {
      const n = Math.sin(i * 1.7 + frameIdx * 0.9) * 0.04 + Math.cos(i * 3.1 - frameIdx * 1.3) * 0.03;
      bins[i] = Math.max(0.04, 0.11 + n);
    }
    for (const c of carriers) {
      const bi = Math.max(2, Math.min(WF_BINS - 3, Math.round(((c.offsetHz - 1400) / 200) * (WF_BINS - 1))));
      const pulse = 0.88 + 0.12 * Math.sin(frameIdx * 0.45 + c.slot);
      const amp = Math.min(0.96, c.strength * pulse);
      bins[bi] = Math.max(bins[bi], amp);
      bins[bi - 1] = Math.max(bins[bi - 1], amp * 0.62);
      bins[bi + 1] = Math.max(bins[bi + 1], amp * 0.62);
    }

    const binW = w / WF_BINS;
    for (let i = 0; i < WF_BINS; i++) {
      const v = bins[i];
      const barH = Math.round(v * (specH - 28));
      const x = Math.round(i * binW);
      const colW = Math.max(2, Math.floor(binW) - 1);
      const topY = specH - barH;
      ctx.fillStyle = v > 0.72 ? "#3ee0a8" : v > 0.42 ? "#7aa8ff" : "#3c3c44";
      for (let py = topY; py < specH; py += 3) {
        ctx.fillRect(x, py, colW, 2);
      }
      if (v > 0.5) {
        ctx.fillStyle = "#ecebe6";
        ctx.fillRect(x, topY - 2, colW, 2);
      }
    }

    // Crisp 11px non-overlapping carrier callsigns
    ctx.font = "11px Departure Mono, monospace";
    const placedX: number[] = [];
    const sortedC = [...carriers].sort((a, b) => b.strength - a.strength);
    for (const c of sortedC) {
      if (placedX.length >= 5) break;
      const label = `${c.balloon.callsign.slice(0, 9)} ${c.snrDb}dB`;
      const tw = ctx.measureText(label).width;
      const bx = Math.max(8, Math.min(w - tw - 8, Math.round(((c.offsetHz - 1400) / 200) * (w - 40)) + 10));
      if (placedX.some((px) => Math.abs(px - bx) < tw + 22)) continue;
      placedX.push(bx);
      const by = Math.max(16, specH - Math.round(c.strength * (specH - 32)) - 8);
      ctx.fillStyle = "rgba(7, 7, 10, 0.9)";
      ctx.fillRect(bx - 3, by - 11, tw + 6, 14);
      ctx.fillStyle = c.hot ? "#ff5c5c" : "#3ee0a8";
      ctx.fillText(label, bx, by);
    }

    // Frequency scale bar
    ctx.fillStyle = "#101016";
    ctx.fillRect(0, specH, w, 22);
    ctx.strokeStyle = "#3c3c44";
    ctx.beginPath();
    ctx.moveTo(0, specH + 0.5);
    ctx.lineTo(w, specH + 0.5);
    ctx.moveTo(0, specH + 21.5);
    ctx.lineTo(w, specH + 21.5);
    ctx.stroke();
    ctx.fillStyle = "#8a8a92";
    const ticks = [1400, 1440, 1480, 1520, 1560, 1600];
    for (const hz of ticks) {
      const tx = Math.round(((hz - 1400) / 200) * (w - 58)) + 6;
      ctx.fillText(`${hz} Hz`, tx, specH + 15);
    }

    if (!stillMode && !reduced) {
      const row = new Uint8Array(WF_BINS);
      for (let i = 0; i < WF_BINS; i++) row[i] = Math.min(255, Math.round(bins[i] * 255));
      waterfall.pop();
      waterfall.unshift(row);
    }

    const rowH = Math.max(2, Math.floor(wfH / WF_ROWS));
    for (let r = 0; r < WF_ROWS; r++) {
      const row = waterfall[r];
      const y = wfY + r * rowH;
      if (y + rowH > h) break;
      for (let i = 0; i < WF_BINS; i++) {
        const val = row[i];
        if (val < 36) continue;
        ctx.fillStyle = val > 180 ? "#3ee0a8" : val > 110 ? "#7aa8ff" : "#2b2b36";
        ctx.fillRect(Math.round(i * binW), y, Math.max(2, Math.ceil(binW) - 1), Math.max(1, rowH - 1));
      }
    }
  }

  onMount(() => {
    rafId = requestAnimationFrame(drawScope);
  });
  onDestroy(() => {
    cancelAnimationFrame(rafId);
  });
</script>

<div class="rf-view">
  <div class="rf-top">
    <div class="rf-main">
      <div class="rf-head">
        <div class="rf-title">
          <span class="tab-badge">RF SPECTRUM / SIGNAL INTERCEPT</span>
          <FrequencyTag frequency={selectedBand.dial} state="live" om={omMode === "SIG" ? false : { leader: omMode === "OMRO" }} />
          <span class="band-note">{selectedBand.note}</span>
        </div>
        <div class="rf-spots">
          <span class="muted">24H WSPR SPOTS</span>
          <Value value={wsprSpots24h.toLocaleString()} treatment="accent" />
        </div>
      </div>

      <div class="band-bar" role="group" aria-label="HF WSPR bands">
        {#each bandStats as b (b.mhz)}
          <button
            type="button"
            class={["band-btn", selectedBand.mhz === b.mhz && "active"]}
            onclick={() => { selectedBand = b; onBandChange?.(b.mhz); }}
          >
            <span class="b-top"><span class="b-lbl">{b.label}</span><span class="b-cnt">{b.count} RX</span></span>
            <span class="b-dial">{b.dial}</span>
          </button>
        {/each}
      </div>

      <div class="scope-frame">
        <canvas bind:this={canvasEl} width="960" height="320" class="rf-canvas"></canvas>
      </div>
    </div>

    <div class="rf-side">
      <Panel title="RX COVERAGE GAP" class="tt-panel-full">
        <div class="gap-stack">
          <div class="gap-row">
            <div class="gap-lbl"><span>NORTH AMERICA</span><span class="c-blue">{regionalRx.nam} RX</span></div>
            <Meter value={regionalRx.nam} min={0} max={Math.max(1, regionalRx.total)} fill="segmented" om={omMode === "OMRO" ? { scale: true } : false} />
          </div>
          <div class="gap-row">
            <div class="gap-lbl"><span>EUROPE</span><span class="c-mint">{regionalRx.eur} RX</span></div>
            <Meter value={regionalRx.eur} min={0} max={Math.max(1, regionalRx.total)} fill="segmented" om={omMode === "OMRO" ? { scale: true } : false} />
          </div>
          <div class="gap-row">
            <div class="gap-lbl"><span>LOCAL ({localSector.label.slice(0, 12)})</span><span class={regionalRx.loc < 25 ? "c-red" : "c-mint"}>{regionalRx.loc} RX</span></div>
            <Meter value={regionalRx.loc} min={0} max={Math.max(1, regionalRx.total)} fill="segmented" om={{ threshold: 25, scale: omMode === "OMRO" }} />
          </div>
          <p class="gap-note">
            Wideband HF SDR listeners within {localSector.rangeKm.toLocaleString()} km of your IP sector ({localSector.label}) vs. major North American and European arrays.
          </p>
        </div>
      </Panel>

      <Panel title="REACH FILTER" class="tt-panel-full">
        <div class="fader-box">
          <Fader
            label="MIN REACH (x1000 KM)"
            bind:value={minReachK}
            min={0}
            max={18}
            step={1}
            om={omMode === "SIG"
              ? { label: true, value: true }
              : { label: true, value: true, scale: true, peak: 18 }}
          />
          <div class="fader-sub">
            MATCHING {selectedBand.label} RX: <span class="c-ink">{filteredRx.length}</span> (TOP 40)
          </div>
        </div>
      </Panel>

      <Panel title="AUDIO MONITOR" class="tt-panel-full">
        <div class="audio-box">
          <div class="audio-sw-row">
            <Switch
              label="SONIFY"
              checked={audioOn}
              oncommit={() => onToggleAudio()}
              om={omMode === "SIG" ? { label: true } : { label: true, state: true }}
            />
            <span class={audioOn ? "c-mint" : "muted"}>{audioOn ? "ACTIVE" : "MUTED"}</span>
          </div>
          <Fader
            label="GAIN"
            bind:value={localGain}
            min={0}
            max={100}
            step={5}
            oninput={() => onChangeGain(localGain)}
            oncommit={(v) => onChangeGain(v)}
            om={omMode === "SIG" ? { label: true, value: true } : { label: true, value: true, scale: true }}
          />
          <div class="vu-row">
            <span class="muted">OUT VU</span>
            <Meter
              value={audioOn ? audioLevel : 0}
              min={0}
              max={100}
              fill="segmented"
              om={omMode === "OMRO" ? { threshold: 82 } : false}
            />
          </div>
        </div>
      </Panel>
    </div>
  </div>

  <div class="rf-tables">
    <div class="tbl-wrap">
      <div class="tbl-bar">
        <span class="tab-badge">ACTIVE WSPR CARRIERS ({carriers.length})</span>
        <span class="muted">CLICK ROW TO LOCK ON MAP</span>
      </div>
      <table class="tt-table">
        <thead>
          <tr>
            <th>CALLSIGN</th>
            <th>SUB-BAND</th>
            <th>ALT</th>
            <th>RX</th>
            <th>MAX KM</th>
            <th>ECMWF Δ</th>
            <th>ZONE</th>
          </tr>
        </thead>
        <tbody>
          {#each carriers.slice(0, 16) as c (c.balloon.id)}
            <tr class="click-row" onclick={() => onInspectBalloon(c.balloon)}>
              <td class="c-mint">{c.balloon.callsign}</td>
              <td>{c.offsetHz} Hz</td>
              <td>{(c.balloon.alt_m / 1000).toFixed(1)} km</td>
              <td>{c.balloon.rx_count ?? 1}</td>
              <td>{Math.round(c.balloon.max_rx_km ?? 0).toLocaleString()}</td>
              <td class={c.hot ? "c-red" : "c-blue"}>
                {c.balloon.models?.err_ecmwf_vec_kt != null ? `${c.balloon.models.err_ecmwf_vec_kt.toFixed(1)} kt` : "—"}
              </td>
              <td class="muted">{c.balloon.zone}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>

    <div class="tbl-wrap">
      <div class="tbl-bar">
        <span class="tab-badge">WIDEBAND HF RX ARRAY · {selectedBand.label}</span>
        <span class="muted">&gt;= {minReachKm.toLocaleString()} KM</span>
      </div>
      <table class="tt-table">
        <thead>
          <tr>
            <th>STATION</th>
            <th>GRID</th>
            <th>SPOTS/24H</th>
            <th>TX</th>
            <th>MAX KM</th>
            <th>DECODER</th>
            <th>ZONE</th>
          </tr>
        </thead>
        <tbody>
          {#each filteredRx.slice(0, 16) as st (st.id)}
            <tr>
              <td class="c-blue">{st.callsign}</td>
              <td>{st.loc || "—"}</td>
              <td class="c-mint">{st.spots_24h.toLocaleString()}</td>
              <td>{st.uniq_tx_24h}</td>
              <td>{Math.round(st.max_dist_km).toLocaleString()}</td>
              <td class="muted">{(st.receiver_sw || "—").slice(0, 12)}</td>
              <td class="muted">{st.zone}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  </div>
</div>

<style>
  .rf-view {
    padding: 12px;
    display: flex;
    flex-direction: column;
    gap: 12px;
    max-width: 1680px;
    margin: 0 auto;
    width: 100%;
  }
  .rf-top {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 320px;
    gap: 12px;
    align-items: start;
  }
  .rf-main {
    border: 1px solid var(--line);
    background: var(--bg);
    padding: 10px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .rf-head {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    align-items: center;
    gap: 10px;
  }
  .rf-title,
  .rf-spots {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
  }
  .tab-badge {
    background: var(--ink);
    color: var(--bg);
    padding: 2px 7px;
  }
  .band-note { color: var(--muted); }

  .band-bar {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(122px, 1fr));
    gap: 6px;
  }
  .band-btn {
    background: var(--surface);
    border: 1px solid var(--line-dim);
    padding: 6px 8px;
    text-align: left;
    cursor: pointer;
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .band-btn:hover { border-color: var(--blue); }
  .band-btn.active {
    border-color: var(--green);
    background: rgba(62, 224, 168, 0.08);
  }
  .b-top {
    display: flex;
    justify-content: space-between;
    align-items: center;
  }
  .b-lbl { color: var(--ink); }
  .b-cnt { color: var(--muted); }
  .b-dial { color: var(--green); }

  .scope-frame {
    border: 1px solid var(--line-dim);
    background: var(--bg);
    width: 100%;
    overflow: hidden;
  }
  .rf-canvas {
    display: block;
    width: 100%;
    aspect-ratio: 960 / 320;
    height: auto;
    image-rendering: pixelated;
  }
  .rf-side {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .gap-stack,
  .fader-box {
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-height: 126px;
  }
  .audio-box {
    display: flex;
    flex-direction: column;
    gap: 10px;
    min-height: 146px;
  }
  .audio-sw-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
  }
  .vu-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }
  .gap-row {
    display: flex;
    flex-direction: column;
    gap: 5px;
    min-height: 46px;
  }
  .gap-lbl {
    display: flex;
    justify-content: space-between;
  }
  .gap-note,
  .fader-sub {
    margin: 0;
    color: var(--muted);
    line-height: 17px;
  }
  .rf-tables {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 12px;
  }
  .tbl-wrap {
    border: 1px solid var(--line);
    background: var(--bg);
    overflow-x: auto;
  }
  .tbl-bar {
    display: flex;
    justify-content: space-between;
    align-items: center;
    padding: 7px 10px;
    border-bottom: 1px solid var(--line-dim);
    gap: 8px;
  }
  .tt-table {
    width: 100%;
    border-collapse: collapse;
  }
  .tt-table th {
    text-align: left;
    padding: 7px 9px;
    color: var(--muted);
    border-bottom: 1px solid var(--line-dim);
    font-weight: 400;
  }
  .tt-table td {
    padding: 7px 9px;
    border-bottom: 1px solid rgba(60, 60, 68, 0.35);
    white-space: nowrap;
  }
  .click-row { cursor: pointer; }
  .click-row:hover { background: rgba(122, 168, 255, 0.12); }
  .c-mint { color: var(--green); }
  .c-blue { color: var(--blue); }
  .c-red { color: var(--red); }
  .c-ink { color: var(--ink); }
  .muted { color: var(--muted); }

  @media (max-width: 1080px) {
    .rf-top,
    .rf-tables {
      grid-template-columns: 1fr;
    }
  }
</style>
