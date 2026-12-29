<script lang="ts">
  import { onMount, onDestroy } from "svelte";
  import {
    Callout,
    Counter,
    Delta,
    EventLanes,
    Live,
    Meter,
    Panel,
    Scope,
    Sparkline,
    StateLamp,
    Status,
    Time,
    Value,
  } from "@totemui/svelte";
  import MapStage from "./lib/MapStage.svelte";
  import { createStratosphereAudio } from "./lib/audio";
  import { initAnalytics, trackEvent, trackFirstInteraction } from "./lib/analytics";
  import { getInitialLocalSector, resolveVisitorIpSector } from "./lib/geo";
  import RfSpectrum from "./lib/RfSpectrum.svelte";
  import type {
    Balloon,
    FleetData,
    JetGrid,
    OmMode,
    RxStation,
    SectorPreset,
    Sonde,
    TimeseriesData,
    TrackFile,
    ViewTab,
  } from "./lib/types";
  import { SECTORS } from "./lib/types";
  import {
    buildEventLanes,
    buildScopeBlips,
    fetchAllData,
    fetchTrack,
    fmtAge,
    fmtCoord,
    haversineKm,
  } from "./lib/data";

  let fleet = $state<FleetData | null>(null);
  let rx = $state<RxStation[]>([]);
  let jet = $state<JetGrid | null>(null);
  let ts = $state<TimeseriesData | null>(null);
  let disagreement = $state<ModelDisagreementData | null>(null);
  let blindspots = $state<ReceptionBlindspotData | null>(null);
  let loadError = $state<string | null>(null);

  let activeTab = $state<ViewTab>("SECTOR");
  let omMode = $state<OmMode>("OMRO");
  let stillMode = $state(false);
  let localSector = $state<SectorPreset>(getInitialLocalSector());
  const allSectors = $derived<SectorPreset[]>([localSector, ...SECTORS]);
  let activeSectorId = $state<string>("LOCAL");
  const sector = $derived(allSectors.find((s) => s.id === activeSectorId) ?? localSector);

  let selectedBalloon = $state<Balloon | null>(null);
  let selectedSonde = $state<Sonde | null>(null);
  let selectedTrack = $state<TrackFile | null>(null);
  let trackLoading = $state(false);
  let flyVersion = $state(0);

  let rosterFilter = $state<"FLOATS" | "ERR" | "NEAR" | "SONDES">("FLOATS");
  let searchQuery = $state("");
  let nowUtc = $state(new Date());
  const audio = createStratosphereAudio();
  let audioOn = $state(false);
  let audioGain = $state(70);
  let audioLevel = $state(0);
  let rfBandMhz = $state(14);
  let vuTimer = 0;

  function toggleAudio() {
    audioOn = audio.toggle();
    trackFirstInteraction("audio_toggle");
    trackEvent("audio_toggle", { enabled: audioOn });
    if (audioOn) {
      audio.setGain(audioGain);
      audio.setRfMode(activeTab === "RF", rfBandMhz);
      audio.ping(selectedBalloon ? selectedBalloon.alt_m / 1000 : 12, "float");
    }
  }

  function setAudioGain(pct: number) {
    audioGain = pct;
    audio.setGain(pct);
  }

  function switchTab(tab: ViewTab) {
    activeTab = tab;
    trackFirstInteraction("view_tab");
    trackEvent("view_tab", { tab });
    audio.clickTick(tab === "SECTOR" ? 580 : tab === "RF" ? 720 : 480);
    audio.setRfMode(tab === "RF", rfBandMhz);
  }


  function onKeydown(e: KeyboardEvent) {
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    const target = e.target as HTMLElement | null;
    if (target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.tagName === "SELECT" || target.isContentEditable)) return;
    if (e.key === "1") switchTab("SECTOR");
    else if (e.key === "2") switchTab("RF");
    else if (e.key === "3") switchTab("ARCHIVE");
    else if (e.key === "m" || e.key === "M") toggleAudio();
    else if (e.key === "Escape") {
      selectedBalloon = null;
      selectedSonde = null;
      selectedTrack = null;
      target?.blur?.();
    }
  }

  let pollTimer = 0;
  let clockTimer = 0;
  let trackReqSeq = 0;

  async function refresh() {
    try {
      const data = await fetchAllData();
      fleet = data.fleet;
      rx = data.rx;
      jet = data.jet;
      ts = data.ts;
      loadError = null;
      if (!selectedBalloon && !selectedSonde && data.fleet.balloons.length) {
        const best =
          data.fleet.balloons.find((b) => b.models?.err_ecmwf_vec_kt != null && b.track_file) ??
          data.fleet.balloons[0];
        selectBalloon(best, false);
      }
    } catch (e) {
      loadError = e instanceof Error ? e.message : "Telemetry fetch error";
    }
  }

  async function selectBalloon(b: Balloon, fly = true) {
    selectedSonde = null;
    selectedBalloon = b;
    if (fly) {
      flyVersion++;
      audio.ping((b.alt_m || 12000) / 1000, "float", b.models?.err_ecmwf_vec_kt ?? 0);
      trackFirstInteraction("craft_select");
      trackEvent("craft_select", { kind: "float", id: b.callsign || "unknown" });
    }
    const seq = ++trackReqSeq;
    if (b.track_file) {
      trackLoading = true;
      const loaded = await fetchTrack(b.track_file);
      if (seq === trackReqSeq) {
        selectedTrack = loaded;
        trackLoading = false;
      }
    } else {
      selectedTrack = null;
      trackLoading = false;
    }
  }

  function selectSonde(s: Sonde, fly = true) {
    trackReqSeq++;
    selectedBalloon = null;
    selectedTrack = null;
    trackLoading = false;
    selectedSonde = s;
    if (fly) {
      flyVersion++;
      audio.ping((s.alt_m || 15000) / 1000, "sonde", s.models?.err_ecmwf_vec_kt ?? 0);
      trackFirstInteraction("craft_select");
      trackEvent("craft_select", { kind: "sonde", id: s.serial || "unknown" });
    }
  }

  function inspectBalloonFromRf(b: Balloon) {
    activeTab = "SECTOR";
    selectBalloon(b, true);
  }

  onMount(() => {
    window.addEventListener("keydown", onKeydown);
    initAnalytics();
    refresh();
    resolveVisitorIpSector(localSector).then((resolved) => {
      localSector = resolved;
    });
    pollTimer = window.setInterval(refresh, 60000);
    clockTimer = window.setInterval(() => {
      nowUtc = new Date();
    }, 1000);
    vuTimer = window.setInterval(() => {
      audioLevel = audioOn ? audio.getLevel() : 0;
    }, Math.round(1000 / 15));
  });

  onDestroy(() => {
    window.removeEventListener("keydown", onKeydown);
    clearInterval(pollTimer);
    clearInterval(clockTimer);
    clearInterval(vuTimer);
    audio.dispose();
  });

  const balloons = $derived(fleet?.balloons ?? []);
  const sondes = $derived(fleet?.sondes ?? []);
  const stats = $derived(fleet?.stats);

  const selectedId = $derived(selectedBalloon?.id ?? selectedSonde?.id ?? null);
  const scopeBlips = $derived(buildScopeBlips(sector, balloons, sondes, selectedId));
  const eventLaneData = $derived(buildEventLanes(fleet, ts));

  const sectorSummary = $derived.by(() => {
    if (sector.id === "GLOBAL") {
      return { flt: balloons.length, snd: sondes.length, rxC: rx.length, nearestKm: 0 };
    }
    let flt = 0;
    let nearestKm = Infinity;
    for (const b of balloons) {
      const d = haversineKm(sector.lat, sector.lon, b.lat, b.lon);
      if (d < nearestKm) nearestKm = d;
      if (d <= sector.rangeKm) flt++;
    }
    const snd = sondes.filter((s) => haversineKm(sector.lat, sector.lon, s.lat, s.lon) <= sector.rangeKm).length;
    const rxC = rx.filter((r) => haversineKm(sector.lat, sector.lon, r.lat, r.lon) <= sector.rangeKm).length;
    return { flt, snd, rxC, nearestKm: Number.isFinite(nearestKm) ? Math.round(nearestKm) : 0 };
  });

  const trackAltSamples = $derived.by(() => {
    if (!selectedTrack?.points?.length) return [];
    return selectedTrack.points.slice(-36).map((p) => Math.round((p.alt_m / 1000) * 10) / 10);
  });

  const hourlyEcmwfSamples = $derived((ts?.hourly_7d ?? []).slice(-36).filter((h) => h.ecmwf_mae_kt != null).map((h) => Number((h.ecmwf_mae_kt as number).toFixed(1))));
  const hourlyGfsSamples = $derived((ts?.hourly_7d ?? []).slice(-36).filter((h) => h.gfs_mae_kt != null).map((h) => Number((h.gfs_mae_kt as number).toFixed(1))));
  const archiveSpanTitle = $derived((ts?.span_label || "ARCHIVE").toUpperCase());
  const rs41Val = $derived(stats?.scoreboard?.rs41_validation ?? null);

  const filteredRoster = $derived.by(() => {
    const q = searchQuery.trim().toLowerCase();
    if (rosterFilter === "SONDES") {
      return sondes
        .filter((s) => !q || s.serial.toLowerCase().includes(q) || s.zone.toLowerCase().includes(q))
        .slice(0, 40)
        .map((s) => ({
          id: s.id,
          kind: "sonde" as const,
          title: s.serial,
          altKm: s.alt_m / 1000,
          errKt: s.models?.err_ecmwf_vec_kt ?? null,
          ageMin: s.age_min,
          raw: s,
        }));
    }
    let list = balloons;
    if (rosterFilter === "ERR") {
      list = [...balloons]
        .filter((b) => (b.models?.err_ecmwf_vec_kt ?? 0) >= 12)
        .sort((a, b) => (b.models?.err_ecmwf_vec_kt ?? 0) - (a.models?.err_ecmwf_vec_kt ?? 0));
    } else if (rosterFilter === "NEAR") {
      list = [...balloons].sort(
        (a, b) => haversineKm(sector.lat, sector.lon, a.lat, a.lon) - haversineKm(sector.lat, sector.lon, b.lat, b.lon),
      );
    }
    return list
      .filter((b) => !q || b.callsign.toLowerCase().includes(q) || b.zone.toLowerCase().includes(q))
      .slice(0, 45)
      .map((b) => ({
        id: b.id,
        kind: "balloon" as const,
        title: b.callsign,
        altKm: b.alt_m / 1000,
        errKt: b.models?.err_ecmwf_vec_kt ?? null,
        ageMin: b.age_min,
        raw: b,
      }));
  });

  const statusItems = $derived(
    stats
      ? [
          { label: "FLOATS 6H", value: stats.active_6h_balloons ?? stats.active_balloons },
          { label: "AIR SONDES", value: stats.airborne_soundings ?? stats.global_sondes_24h },
          { label: "RX MESH", value: stats.global_wspr_rx_24h },
          {
            label: `ECMWF (N=${stats.scoreboard.samples})`,
            value: stats.scoreboard.ecmwf_mae_kt != null ? `${stats.scoreboard.ecmwf_mae_kt.toFixed(1)}KT` : "—",
          },
        ]
      : [
          { label: "FLOATS", value: "—" },
          { label: "SONDES", value: "—" },
          { label: "RX MESH", value: "—" },
          { label: "ECMWF", value: "—" },
        ],
  );

  // Unified 4-channel telemetry model for BOTH Pico Floats and Radiosondes -> ZERO height jump on craft change!
  const locked = $derived.by(() => {
    if (selectedBalloon) {
      const b = selectedBalloon;
      return {
        kind: "PICO FLOAT",
        id: b.callsign,
        meta: `${b.modulation || "WSPR"} · ${b.hardware_type || b.source.toUpperCase()}`,
        loc: b.locator || "—",
        coord: fmtCoord(b.lat, b.lon),
        age: fmtAge(b.age_min),
        altKm: b.alt_m / 1000,
        pressure: b.pressure_hpa ? `${Math.round(b.pressure_hpa)} hPa` : "—",
        errEcmwf: b.models?.err_ecmwf_vec_kt ?? 0,
        errGfs: b.models?.err_gfs_vec_kt ?? 0,
        ch3Label: `SOLAR BUS${b.temp_c != null ? ` · ${b.temp_c.toFixed(0)}°C` : ""}`,
        ch3Val: Math.min(6, b.batt_v || 3.8),
        ch3Max: 6,
        ch3Thresh: 3.3,
        ch3Text: b.batt_v ? `${b.batt_v.toFixed(1)} V` : "SOLAR",
        ch4Label: `SKYWAVE (${b.rx_count ?? 0} RX)`,
        ch4Val: Math.min(20000, b.max_rx_km ?? 0),
        ch4Max: 20000,
        ch4Text: `${Math.round(b.max_rx_km ?? 0).toLocaleString()}`,
      };
    }
    if (selectedSonde) {
      const s = selectedSonde;
      return {
        kind: "RADIOSONDE",
        id: s.serial,
        meta: `${s.manufacturer || "WMO"} ${s.sonde_type || "RS41"} · ${s.phase || "ASCENT"}`,
        loc: s.locator || "—",
        coord: fmtCoord(s.lat, s.lon),
        age: fmtAge(s.age_min),
        altKm: s.alt_m / 1000,
        pressure: s.frequency_mhz ? `${s.frequency_mhz.toFixed(2)} MHz` : "403 MHz",
        errEcmwf: s.models?.err_ecmwf_vec_kt ?? 0,
        errGfs: s.models?.err_gfs_vec_kt ?? 0,
        ch3Label: `SONDE BATT (${s.sats ?? 0} SATS)`,
        ch3Val: Math.min(6, s.batt_v || 3.0),
        ch3Max: 6,
        ch3Thresh: 2.4,
        ch3Text: s.batt_v ? `${s.batt_v.toFixed(1)} V` : "NOMINAL",
        ch4Label: "MAX ASCENT (KM)",
        ch4Val: Math.min(36, (s.max_alt_m ?? s.alt_m) / 1000),
        ch4Max: 36,
        ch4Text: `${((s.max_alt_m ?? s.alt_m) / 1000).toFixed(1)} KM`,
      };
    }
    return null;
  });
</script>

<!-- Rock-solid 3-column grid masthead (center tabs NEVER shift even 1px!) -->
<header class="masthead">
  <div class="mast-left">
    <span class="brand-grp">
      <span class="wordmark">AMBAR MESH</span>
      <a
        class="by-maplore"
        href="https://maplore.in/"
        target="_blank"
        rel="noopener"
        title="Maplore — India Ground, Climate & Civic Observatory"
        onclick={() => trackEvent("maplore_click", { loc: "masthead" })}
      >MAPLORE ↗</a>
    </span>
    <span class="live-slot">
      <Live state={loadError ? "offline" : stillMode ? "held" : "live"} om={{ word: true }} />
    </span>
    <span class="utc-slot">
      <Time format="clock" value={nowUtc} om={{ label: "UTC" }} />
    </span>
  </div>

  <nav class="mast-nav" aria-label="Instrumentation views">
    <button type="button" class={["nav-tab", activeTab === "SECTOR" && "active"]} aria-label="Sector view (shortcut 1)" aria-pressed={activeTab === "SECTOR"} onclick={() => switchTab("SECTOR")}>
      SECTOR
    </button>
    <button type="button" class={["nav-tab", activeTab === "RF" && "active"]} aria-label="RF intercept view (shortcut 2)" aria-pressed={activeTab === "RF"} onclick={() => switchTab("RF")}>
      RF INTERCEPT
    </button>
    <button type="button" class={["nav-tab", activeTab === "ARCHIVE" && "active"]} aria-label="Archive view (shortcut 3)" aria-pressed={activeTab === "ARCHIVE"} onclick={() => switchTab("ARCHIVE")}>
      ARCHIVE
    </button>
  </nav>

  <div class="mast-right">
    <div class="om-group" role="group" aria-label="Optionally Maximal density">
      <span class="om-lbl">OM</span>
      {#each ["SIG", "RO", "OMRO"] as mode (mode)}
        <button
          type="button"
          class={["om-btn", omMode === mode && "active"]}
          aria-label={`Density mode ${mode}`} aria-pressed={omMode === mode} onclick={() => (omMode = mode as OmMode)}
        >
          {mode}
        </button>
      {/each}
    </div>
    <button
      type="button"
      class={["snd-btn", audioOn && "on"]}
      aria-pressed={audioOn}
      aria-label="Toggle stratospheric sonification (shortcut M)"
      title="Toggle stratospheric Web Audio sonification"
      onclick={toggleAudio}
    >
      {audioOn ? "SND:ON" : "SND:OFF"}
    </button>
    <button type="button" class={["fps-btn", stillMode && "still"]} aria-label="Toggle still mode" aria-pressed={stillMode} onclick={() => { stillMode = !stillMode; audio.clickTick(520); }}>
      {stillMode ? "STILL" : "15 FPS"}
    </button>
    <a class="live-link" href="/guide/" onclick={() => trackEvent("guide_click", { loc: "masthead" })}>GUIDE</a>
    <a class="live-link" href="/mcp/" onclick={() => trackEvent("mcp_click", { loc: "masthead" })}>MCP</a>
    <a class="live-link gh-link" href="https://github.com/maplore/ambar-mesh" target="_blank" rel="noopener" onclick={() => trackEvent("github_click", { loc: "masthead" })}>GH</a>
  </div>
</header>

{#if loadError}
  <div class="err-banner">FEED ERROR: {loadError}</div>
{/if}

<!-- Locked workspace stage: ALL 3 views remain mounted so tab switches are 0ms, zero-flash, zero-scrollbar-jump! -->
<div class="stage-root">
  <!-- VIEW 1: SECTOR COMMAND DECK -->
  <section class={["view-pane deck-pane", activeTab === "SECTOR" && "is-active"]} aria-hidden={activeTab !== "SECTOR"}>
    <div class="deck">
      <!-- Left Column -->
      <aside class="col-left">
        <Panel title="SECTOR TRAFFIC" class="tt-panel-full">
          <div class="scope-box">
            <div class="scope-meta">
              <span class="c-blue">{sector.label}</span>
              <span class="muted">{sector.rangeKm} KM</span>
            </div>
            <div class="scope-stage">
              <span class="cardinal n">N</span>
              <span class="cardinal e">E</span>
              <span class="cardinal s">S</span>
              <span class="cardinal w">W</span>
              <Scope
                blips={scopeBlips}
                sweep={stillMode || activeTab !== "SECTOR" ? "still" : "scanning"}
                om={omMode === "SIG"
                  ? { rangeGrid: true, tags: false, caption: false }
                  : { rangeGrid: true, tags: omMode === "OMRO", caption: omMode === "OMRO" }}
              />
            </div>
            <div class="scope-legend">
              <span><i class="lg mint"></i>FLT</span>
              <span><i class="lg blue"></i>SND</span>
              <span><i class="lg red"></i>ERR</span>
              <span class="muted">{scopeBlips.length} IN RNG</span>
            </div>
          </div>
        </Panel>

        <div class="callout-slot">
          <Callout
            class="tt-callout-full"
            lines={[
              `${sector.code}: ${sectorSummary.flt} FLT · ${sectorSummary.snd} SND`,
              `RX: ${sectorSummary.rxC} / ${rx.length} GLOBAL`,
              sector.id === "GLOBAL"
                ? `PLANETARY 10-35 KM SKY`
                : `NEAREST FLT ${sectorSummary.nearestKm.toLocaleString()} KM`,
            ]}
            accent={sectorSummary.flt === 0 || sectorSummary.rxC < 15 ? "secondary" : "signal"}
            om={{ third: omMode === "OMRO" }}
          />
        </div>

        <Panel title="FLEET TELEMETRY" class="tt-panel-full">
          <div class="status-pad">
            <div class="status-slot">
              <Status
                class="tt-status-full"
                items={statusItems}
                treatment="inverse"
                om={omMode === "SIG"
                  ? false
                  : {
                      footer: {
                        rate: "5M POLL",
                        depth: `${ts?.archive?.total_obs?.toLocaleString() ?? "99K"} OBS`,
                      },
                    }}
              />
            </div>
            <div class="model-delta-row">
              <span class="muted">GFS VS ECMWF (0.25° · N={stats?.scoreboard.samples ?? 0})</span>
              {#if stats && stats.scoreboard.ecmwf_mae_kt != null && stats.scoreboard.gfs_mae_kt != null}
                <Delta
                  baseline={Number(stats.scoreboard.ecmwf_mae_kt.toFixed(1))}
                  current={Number(stats.scoreboard.gfs_mae_kt.toFixed(1))}
                  format={(v) => `${v.toFixed(1)}`}
                  om={{ current: omMode !== "SIG" }}
                />
              {:else}
                <span class="muted">—</span>
              {/if}
            </div>
          </div>
        </Panel>

        <Panel title="24H EVENT LANES" class="tt-panel-full">
          <div class="lanes-pad">
            <div class="lanes-center">
              <EventLanes
                tracks={eventLaneData.tracks}
                window={[0, 60]}
                density={omMode === "SIG" ? "sparse" : "full"}
                om={{
                  labels: true,
                  playhead: omMode === "SIG" ? false : { at: eventLaneData.nowSec },
                }}
              />
            </div>
            <div class="lanes-cap">
              <span>-24H</span>
              <span>UTC WINDOW</span>
              <span class="c-mint">NOW</span>
            </div>
          </div>
        </Panel>
              <Panel title="PARTICIPATE" class="tt-panel-full">
          <div class="action-links">
            <a class="act-btn" href="/guide/" onclick={() => trackEvent("guide_click", { loc: "panel" })}>
              <span>DIY FEEDER / BALLOON GUIDE</span><span class="c-mint">↗</span>
            </a>
            <a class="act-btn" href="/mcp/" onclick={() => trackEvent("mcp_click", { loc: "panel" })}>
              <span>AI AGENT MCP · REST API</span><span class="c-blue">↗</span>
            </a>
            <a class="act-btn" href="/api/v1/openapi.json" target="_blank" rel="noopener" onclick={() => trackEvent("openapi_click", { loc: "panel" })}>
              <span>OPENAPI 3.1 / SCORECARD</span><span class="c-mint">↗</span>
            </a>
            <a class="act-btn" href="https://github.com/maplore/ambar-mesh" target="_blank" rel="noopener" onclick={() => trackEvent("github_click", { loc: "panel" })}>
              <span>OPEN SOURCE / STAR GITHUB</span><span class="muted">↗</span>
            </a>
            <a class="act-btn" href="https://maplore.in/" target="_blank" rel="noopener" onclick={() => trackEvent("maplore_click", { loc: "panel" })}>
              <span>MAPLORE OBSERVATORY · INDIA</span><span class="c-mint">↗</span>
            </a>
            <a class="act-btn" href="https://opennisar.org/" target="_blank" rel="noopener" onclick={() => trackEvent("opennisar_click", { loc: "panel" })}>
              <span>OPENNISAR · 747 KM RADAR</span><span class="c-blue">↗</span>
            </a>
            <a class="act-btn" href="mailto:hello@maplore.in?subject=Ambar%20Mesh%20—%20Institutional%20%2F%20Feeder%20Inquiry" onclick={() => trackEvent("contact_click", { loc: "panel" })}>
              <span>RESEARCH / GRANT INQUIRY</span><span class="muted">✉</span>
            </a>
          </div>
        </Panel>
      </aside>

      <!-- Center Stage (stays mounted permanently — zero WebGL reload flash!) -->
      <section class="col-center" aria-label="Live planetary upper-air map">
        <MapStage
          {fleet}
          sectors={allSectors}
          {balloons}
          {sondes}
          {rx}
          {jet}
          {sector}
          {selectedBalloon}
          {selectedSonde}
          {selectedTrack}
          {omMode}
          {stillMode}
          {flyVersion}
          active={activeTab === "SECTOR"}
          onSelectSector={(s) => { activeSectorId = s.id; audio.clickTick(660); trackFirstInteraction("sector_jump"); trackEvent("sector_jump", { sector: s.code }); }}
          onMapInteract={(act) => trackFirstInteraction(act)}
          onSelectBalloon={(b) => selectBalloon(b, true)}
          onSelectSonde={(s) => selectSonde(s, true)}
          onHoverCraft={(altKm, kind, errKt) => audio.ping(altKm, kind, errKt)}
        />
      </section>

      <!-- Right Column (fixed-height intercept card -> Craft Roster NEVER jumps!) -->
      <aside class="col-right">
        <Panel title="SIGNAL INTERCEPT" class="tt-panel-full">
          <div class="intercept-body">
            <div class="id-head">
              <div class="id-left">
                <div class="id-call">{locked ? locked.id : "NO TARGET"}</div>
                <div class="id-meta">{locked ? locked.meta : "SELECT A CRAFT"}</div>
              </div>
              <div class="lamp-slot">
                <StateLamp
                  state={locked ? (locked.errEcmwf >= 15 ? "pending" : "on") : "off"}
                  om={omMode === "SIG" ? false : { word: true }}
                />
              </div>
            </div>

            <div class="kv-grid">
              <div><span class="k">GRID</span><span class="v">{locked ? locked.loc : "—"}</span></div>
              <div><span class="k">AGE</span><span class="v c-mint">{locked ? locked.age : "—"}</span></div>
              <div><span class="k">POS</span><span class="v">{locked ? locked.coord : "—"}</span></div>
              <div><span class="k">BARO</span><span class="v">{locked ? locked.pressure : "—"}</span></div>
            </div>

            <!-- 4 fixed-height channel slots (never resize on OM toggle or Float<->Sonde switch!) -->
            <div class="meter-stack">
              <div class="m-channel">
                <div class="m-label">ALTITUDE</div>
                <div class="m-line">
                  <Meter
                    value={locked ? Math.min(18, locked.altKm) : 0}
                    min={0}
                    max={18}
                    fill="segmented"
                    om={omMode === "SIG"
                      ? false
                      : { threshold: 10, peak: locked ? Math.min(18, locked.altKm) : 0, scale: omMode === "OMRO" }}
                  />
                  <span class="m-val c-mint">{locked ? `${locked.altKm.toFixed(1)} KM` : "—"}</span>
                </div>
              </div>

              <div class="m-channel">
                <div class="m-label">ECMWF ERR {locked ? `(GFS ${locked.errGfs.toFixed(1)})` : ""}</div>
                <div class="m-line">
                  <Meter
                    value={locked ? Math.min(30, locked.errEcmwf) : 0}
                    min={0}
                    max={30}
                    fill="segmented"
                    om={omMode === "SIG"
                      ? false
                      : {
                          threshold: 15,
                          peak: locked ? Math.min(30, Math.max(locked.errEcmwf, locked.errGfs)) : 0,
                          scale: omMode === "OMRO",
                        }}
                  />
                  <span class={["m-val", (locked?.errEcmwf ?? 0) >= 15 ? "c-red" : "c-blue"]}>
                    {locked ? `${locked.errEcmwf.toFixed(1)} KT` : "—"}
                  </span>
                </div>
              </div>

              <div class="m-channel">
                <div class="m-label">{locked ? locked.ch3Label : "POWER"}</div>
                <div class="m-line">
                  <Meter
                    value={locked ? locked.ch3Val : 0}
                    min={0}
                    max={locked ? locked.ch3Max : 6}
                    fill="segmented"
                    om={omMode === "OMRO" ? { threshold: locked?.ch3Thresh ?? 3.3, scale: true } : false}
                  />
                  <span class="m-val">{locked ? locked.ch3Text : "—"}</span>
                </div>
              </div>

              <div class="m-channel">
                <div class="m-label">{locked ? locked.ch4Label : "SKYWAVE"}</div>
                <div class="m-line">
                  <Meter
                    value={locked ? locked.ch4Val : 0}
                    min={0}
                    max={locked ? locked.ch4Max : 20000}
                    fill="segmented"
                    om={omMode === "OMRO" ? { scale: true } : false}
                  />
                  <span class="m-val c-blue">{locked ? locked.ch4Text : "—"}</span>
                </div>
              </div>
            </div>

            <!-- Fixed-height Sparkline slot (ZERO collapse/pop bounce while switching crafts!) -->
            <div class="spark-block">
              <div class="spark-head">
                <span class="muted">ALTITUDE PROFILE (KM)</span>
                <span class="muted">
                  {#if trackLoading}
                    LOADING
                  {:else if selectedTrack?.points?.length}
                    {selectedTrack.points.length} FIXES
                  {:else}
                    POINT FIX
                  {/if}
                </span>
              </div>
              <div class="spark-row">
                {#if trackAltSamples.length > 2}
                  <Sparkline
                    samples={trackAltSamples}
                    plot="stepped"
                    om={omMode === "SIG" ? false : { latest: true, extrema: omMode === "OMRO" }}
                  />
                  <div class="spark-side">
                    <span class="muted">TRACK</span>
                    <span class="c-mint">LIVE WAL</span>
                  </div>
                {:else}
                  <div class="spark-placeholder">
                    {trackLoading ? "FETCHING TRACK HISTORY..." : "LIVE SINGLE-ASCENT / POINT TELEMETRY"}
                  </div>
                {/if}
              </div>
            </div>
          </div>
        </Panel>

        <div class="roster-box">
          <div class="roster-head">
            <div class="roster-tabs" role="group" aria-label="Roster filter">
              <button type="button" class={["r-tab", rosterFilter === "FLOATS" && "active"]} aria-label="Filter roster: floats" aria-pressed={rosterFilter === "FLOATS"} onclick={() => (rosterFilter = "FLOATS")}>
                FLT {balloons.length}
              </button>
              <button type="button" class={["r-tab", rosterFilter === "ERR" && "active"]} aria-label="Filter roster: errors" aria-pressed={rosterFilter === "ERR"} onclick={() => (rosterFilter = "ERR")}>
                ERR
              </button>
              <button type="button" class={["r-tab", rosterFilter === "NEAR" && "active"]} aria-label="Filter roster: near" aria-pressed={rosterFilter === "NEAR"} onclick={() => (rosterFilter = "NEAR")}>
                NEAR
              </button>
              <button type="button" class={["r-tab", rosterFilter === "SONDES" && "active"]} aria-label="Filter roster: sondes" aria-pressed={rosterFilter === "SONDES"} onclick={() => (rosterFilter = "SONDES")}>
                SND {sondes.length}
              </button>
            </div>
            <input
              type="search"
              class="roster-search"
              bind:value={searchQuery}
              placeholder="FILTER CALLSIGN OR ZONE..."
              aria-label="Filter crafts"
            />
            <div class="roster-cols">
              <span>CALLSIGN</span>
              <span class="tr">ALT</span>
              <span class="tr">ΔERR</span>
              <span class="tr">AGE</span>
            </div>
          </div>

          <div class="roster-list">
            {#each filteredRoster as item (item.id)}
              <button
                type="button"
                class={["roster-row", selectedId === item.id && "selected"]}
                onclick={() =>
                  item.kind === "balloon"
                    ? selectBalloon(item.raw as Balloon, true)
                    : selectSonde(item.raw as Sonde, true)}
              >
                <span class="rr-id">
                  <i class={["lg", item.kind === "balloon" && "mint", item.kind === "sonde" && "blue", (item.errKt ?? 0) >= 15 && "red"]}></i>
                  {item.title}
                </span>
                <span class="rr-alt">{item.altKm.toFixed(1)}K</span>
                <span class={["rr-err", (item.errKt ?? 0) >= 15 && "c-red"]}>
                  {item.errKt != null ? `${item.errKt.toFixed(1)}K` : "—"}
                </span>
                <span class="rr-age">{fmtAge(item.ageMin)}</span>
              </button>
            {/each}
          </div>
        </div>
      </aside>
    </div>
  </section>

  <!-- VIEW 2: RF INTERCEPT -->
  <section class={["view-pane scroll-pane", activeTab === "RF" && "is-active"]} aria-hidden={activeTab !== "RF"}>
    <RfSpectrum
      {balloons}
      {rx}
      wsprSpots24h={stats?.wspr_spots_24h ?? 0}
      {localSector}
      {omMode}
      {stillMode}
      active={activeTab === "RF"}
      {audioOn}
      {audioGain}
      {audioLevel}
      onToggleAudio={toggleAudio}
      onChangeGain={setAudioGain}
      onBandChange={(mhz) => { rfBandMhz = mhz; audio.clickTick(500 + mhz * 12); audio.setRfMode(true, mhz); }}
      onInspectBalloon={inspectBalloonFromRf}
    />
  </section>

  <!-- VIEW 3: ARCHIVE -->
  <section class={["view-pane scroll-pane", activeTab === "ARCHIVE" && "is-active"]} aria-hidden={activeTab !== "ARCHIVE"}>
    <div class="arch-view">
      {#if ts?.methodology_revision_note}
        <div class="method-notice">
          <span class="mn-tag">METHODOLOGY v0.3 · NATIVE 0.25° GRIB2</span>
          <span class="mn-text">{ts.methodology_revision_note}</span>
        </div>
      {/if}
      {#if rs41Val}
        <div class="rs41-strip">
          <span class="mn-tag">VAISALA RS41 VALIDATION (N={rs41Val.n_sondes})</span>
          <span>ECMWF <strong class="c-blue">{rs41Val.ecmwf_mae_kt != null ? `${rs41Val.ecmwf_mae_kt.toFixed(1)}±${(rs41Val.ecmwf_ci95_kt ?? 0).toFixed(1)}` : "—"} KT</strong></span>
          <span>GFS <strong class="c-mint">{rs41Val.gfs_mae_kt != null ? `${rs41Val.gfs_mae_kt.toFixed(1)}±${(rs41Val.gfs_ci95_kt ?? 0).toFixed(1)}` : "—"} KT</strong></span>
          <span>ECMWF–GFS Δ <strong>{rs41Val.model_diff_mae_kt != null ? `${rs41Val.model_diff_mae_kt.toFixed(1)} KT` : "—"}</strong></span>
          <span class="muted">STATUS: {rs41Val.better_model.replaceAll("_", " ").toUpperCase()} · {rs41Val.outliers_excluded} OUTLIERS &gt;85 KT EXCLUDED</span>
        </div>
      {/if}
      <div class="arch-top">
        <Panel title="SQLITE WAL ARCHIVE" class="tt-panel-full">
          {#if ts?.archive}
            <div class="arch-kpis">
              <div class="kpi"><span class="k">TOTAL OBS</span><Value value={ts.archive.total_obs.toLocaleString()} treatment="inverse" /></div>
              <div class="kpi"><span class="k">VERIFIED FIXES</span><Value value={ts.archive.verified_err_obs.toLocaleString()} treatment="accent" /></div>
              <div class="kpi"><span class="k">UNIQUE CRAFTS</span><Value value={ts.archive.unique_crafts} treatment="plain" /></div>
              <div class="kpi"><span class="k">TICKS</span><Counter current={ts.archive.benchmark_ticks} total={ts.archive.benchmark_ticks} /></div>
              <div class="kpi"><span class="k">DB SIZE</span><Value value={`${(ts.archive.db_bytes / 1048576).toFixed(1)} MB`} treatment="plain" /></div>
            </div>
          {/if}
        </Panel>

        <Panel title={`HOURLY ECMWF MAE · ${archiveSpanTitle}`} class="tt-panel-full">
          <div class="arch-spark-row">
            {#if hourlyEcmwfSamples.length}
              <Sparkline
                samples={hourlyEcmwfSamples}
                plot="bars"
                om={omMode === "SIG" ? false : { latest: true, extrema: true }}
              />
              <div class="spark-meta">
                <div><span class="k">NOW (N={stats?.scoreboard.samples ?? 0})</span><span class="c-blue">{stats?.scoreboard.ecmwf_mae_kt != null ? `${stats.scoreboard.ecmwf_mae_kt.toFixed(1)}±${(stats.scoreboard.ecmwf_ci95_kt ?? 0).toFixed(1)}` : "—"} KT</span></div>
                <div><span class="k">RMSE</span><span>{stats?.scoreboard.ecmwf_rmse_kt != null ? `${stats.scoreboard.ecmwf_rmse_kt.toFixed(1)} KT` : "—"}</span></div>
                <div><span class="k">SPAN</span><span>{ts?.span_label ?? `${hourlyEcmwfSamples.length}H`}</span></div>
              </div>
            {:else}
              <span class="muted">BUILDING CLEAN v0.3 ARCHIVE</span>
            {/if}
          </div>
        </Panel>

        <Panel title={`HOURLY GFS MAE · ${archiveSpanTitle}`} class="tt-panel-full">
          <div class="arch-spark-row">
            {#if hourlyGfsSamples.length}
              <Sparkline
                samples={hourlyGfsSamples}
                plot="stepped"
                om={omMode === "SIG" ? false : { latest: true, extrema: true }}
              />
              <div class="spark-meta">
                <div><span class="k">NOW (N={stats?.scoreboard.samples ?? 0})</span><span class="c-mint">{stats?.scoreboard.gfs_mae_kt != null ? `${stats.scoreboard.gfs_mae_kt.toFixed(1)}±${(stats.scoreboard.gfs_ci95_kt ?? 0).toFixed(1)}` : "—"} KT</span></div>
                <div><span class="k">RMSE</span><span>{stats?.scoreboard.gfs_rmse_kt != null ? `${stats.scoreboard.gfs_rmse_kt.toFixed(1)} KT` : "—"}</span></div>
                <div><span class="k">EXCL &gt;85KT</span><span class="c-red">{ts?.outliers_excluded_total ?? 0}</span></div>
              </div>
            {:else}
              <span class="muted">BUILDING CLEAN v0.3 ARCHIVE</span>
            {/if}
          </div>
        </Panel>
      </div>

      <div class="corridor-wrap">
        <div class="tbl-bar">
          <span class="tab-badge">REGIONAL PER-CRAFT VERIFICATION · {archiveSpanTitle}</span>
          <span class="muted">PER-CRAFT MEAN ± 95% CI · NATIVE 0.25° GRIB2 · PINK FRAME = DATA-SPARSE</span>
        </div>
        <div class="corridor-grid">
          {#each (ts?.corridors_7d ?? []).slice().sort((a, b) => (b.ecmwf_mae_kt ?? 0) - (a.ecmwf_mae_kt ?? 0)) as c (c.zone)}
            <div class={["corr-card", c.sparse && "sparse"]}>
              <div class="corr-head">
                <span class="corr-name">{c.zone}</span>
                {#if c.sparse}<span class="sparse-tag">SPARSE</span>{/if}
              </div>
              <div class="corr-sub">
                <span>{c.crafts} CRAFTS ({c.n_obs} OBS){c.outliers_excluded ? ` · ${c.outliers_excluded} EXCL` : ""}</span>
                <span class="c-red">{c.better_model ? c.better_model.replaceAll("_", " ").toUpperCase() : "—"}</span>
              </div>
              <div class="m-channel">
                <div class="m-label">ECMWF IFS 0.25°</div>
                <div class="m-line">
                  <Meter
                    value={Math.min(30, c.ecmwf_mae_kt ?? 0)}
                    min={0}
                    max={30}
                    fill="segmented"
                    om={omMode === "SIG" ? false : { threshold: 15, scale: omMode === "OMRO" }}
                  />
                  <span class="m-val c-blue">{c.ecmwf_mae_kt != null ? `${c.ecmwf_mae_kt.toFixed(1)}${c.ecmwf_ci95_kt != null ? `±${c.ecmwf_ci95_kt.toFixed(1)}` : ""}` : "—"} KT</span>
                </div>
              </div>
              <div class="m-channel">
                <div class="m-label">NOAA GFS 0.25°</div>
                <div class="m-line">
                  <Meter
                    value={Math.min(30, c.gfs_mae_kt ?? 0)}
                    min={0}
                    max={30}
                    fill="segmented"
                    om={omMode === "SIG" ? false : { threshold: 15 }}
                  />
                  <span class="m-val c-mint">{c.gfs_mae_kt != null ? `${c.gfs_mae_kt.toFixed(1)}${c.gfs_ci95_kt != null ? `±${c.gfs_ci95_kt.toFixed(1)}` : ""}` : "—"} KT</span>
                </div>
              </div>
            </div>
          {/each}
        </div>
      </div>

      {#if disagreement}
        <div class="corridor-wrap">
          <div class="tbl-bar">
            <span class="tab-badge">LIVE |ECMWF − GFS| 250 HPA DISAGREEMENT &amp; PHYSICAL TIE-BREAKERS</span>
            <span class="muted">
              MEAN {disagreement.global_mean_kt.toFixed(1)} KT · P95 {disagreement.global_p95_kt.toFixed(1)} KT · PEAK {disagreement.global_max_kt.toFixed(1)} KT ·
              TIE-BREAKERS: ECMWF {disagreement.tie_breaker_counts.ecmwf_wins} / GFS {disagreement.tie_breaker_counts.gfs_wins} / TIE {disagreement.tie_breaker_counts.unresolved}
            </span>
          </div>
          {#if disagreement.tie_breakers.length}
            <div class="tb-grid">
              {#each disagreement.tie_breakers.slice(0, 6) as tb (tb.craft_id + tb.timestamp_utc)}
                <div class="tb-card">
                  <div class="corr-head">
                    <span class="corr-name">{tb.craft_id} · {tb.zone}</span>
                    <span class={["tb-badge", tb.winner === "ecmwf" ? "win-e" : tb.winner === "gfs" ? "win-g" : "win-t"]}>
                      {tb.winner === "ecmwf" ? "ECMWF VERIFIED" : tb.winner === "gfs" ? "GFS VERIFIED" : "WITHIN UNC"}
                    </span>
                  </div>
                  <div class="tb-summary">{tb.summary}</div>
                </div>
              {/each}
            </div>
          {/if}
        </div>
      {/if}

      {#if blindspots}
        <div class="corridor-wrap">
          <div class="tbl-bar">
            <span class="tab-badge">INDIA &amp; MONSOON OPEN UPPER-AIR RECEPTION BLIND SPOTS</span>
            <span class="muted">
              {blindspots.india_monsoon_rx_total} HF RX · {blindspots.india_monsoon_sondes_24h} OPEN SONDES / 24H ·
              <a class="c-mint" href="/guide/">HOST AN SDR RECEIVER ↗</a>
            </span>
          </div>
          <div class="bs-grid">
            {#each blindspots.india_monsoon_sectors as sec (sec.id)}
              <div class={["bs-card", sec.severity]}>
                <div class="corr-head">
                  <span class="corr-name">{sec.name}</span>
                  <span class="sparse-tag">{sec.severity.toUpperCase()}</span>
                </div>
                <div class="corr-sub">
                  <span>{sec.rx_stations_24h} HF RX · {sec.sondes_heard_24h} SONDES · {sec.balloons_24h} FLOATS</span>
                  <span>NEAREST RX {sec.nearest_rx_km != null ? `${Math.round(sec.nearest_rx_km)} KM` : "—"}</span>
                </div>
                <div class="tb-summary">{sec.recruitment_note}</div>
              </div>
            {/each}
          </div>
        </div>
      {/if}
    </div>
  </section>
</div>

<style>
  /* Strict 3-column grid masthead: center nav is mathematically pinned at 50% regardless of left/right text! */
  .masthead {
    height: 46px;
    flex: none;
    display: grid;
    grid-template-columns: 1fr auto 1fr;
    align-items: center;
    gap: 12px;
    padding: 0 12px;
    border-bottom: 1px solid var(--line);
    background: var(--bg);
    white-space: nowrap;
  }
  .mast-left {
    justify-self: start;
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
  }
  .mast-nav {
    justify-self: center;
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .mast-right {
    justify-self: end;
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .brand-grp {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }
  .wordmark {
    font-size: 16px;
    line-height: 20px;
    color: var(--ink);
    letter-spacing: 0.14em;
  }
  .by-maplore {
    font-size: 10px;
    line-height: 1;
    letter-spacing: 0.08em;
    color: var(--muted);
    border: 1px solid var(--line-dim);
    padding: 3px 6px;
    text-decoration: none;
    white-space: nowrap;
  }
  .by-maplore:hover {
    border-color: var(--green);
    color: var(--green);
    text-decoration: none;
  }
  .live-slot {
    display: inline-flex;
    align-items: center;
    width: 142px;
    overflow: hidden;
  }
  .utc-slot {
    display: inline-flex;
    align-items: center;
    width: 112px;
  }

  .nav-tab {
    background: transparent;
    border: 1px solid var(--line-dim);
    color: var(--muted);
    padding: 5px 12px;
    cursor: pointer;
    transition: border-color 120ms ease-out, background-color 120ms ease-out, color 120ms ease-out;
  }
  .nav-tab:hover { border-color: var(--blue); color: var(--ink); }
  .nav-tab.active {
    background: var(--ink);
    border-color: var(--ink);
    color: var(--bg);
  }

  .om-group {
    display: inline-flex;
    align-items: center;
    border: 1px solid var(--line);
  }
  .om-lbl {
    padding: 4px 7px;
    color: var(--muted);
    border-right: 1px solid var(--line);
  }
  .om-btn {
    background: transparent;
    border: 0;
    color: var(--muted);
    padding: 4px 7px;
    cursor: pointer;
  }
  .om-btn.active {
    background: var(--green);
    color: var(--bg);
  }
  /* Fixed width so 15 FPS <-> STILL never shifts adjacent controls */
  .snd-btn {
    width: 72px;
    text-align: center;
    background: transparent;
    border: 1px solid var(--line);
    color: var(--muted);
    padding: 4px 0;
    cursor: pointer;
    transition: border-color 120ms ease-out, background-color 120ms ease-out, color 120ms ease-out;
  }
  .snd-btn:hover {
    border-color: var(--green);
    color: var(--ink);
  }
  .snd-btn.on {
    background: var(--green);
    border-color: var(--green);
    color: var(--bg);
  }
  .fps-btn {
    width: 64px;
    text-align: center;
    background: transparent;
    border: 1px solid var(--line);
    color: var(--green);
    padding: 4px 0;
    cursor: pointer;
  }
  .fps-btn.still {
    color: var(--pink);
    border-color: var(--pink);
  }
  .live-link {
    border: 1px solid var(--line-dim);
    padding: 4px 8px;
    color: var(--ink-dim);
  }
  .live-link:hover {
    border-color: var(--green);
    color: var(--green);
    text-decoration: none;
  }
  .err-banner {
    background: rgba(255, 92, 92, 0.16);
    border-bottom: 1px solid var(--red);
    color: var(--red);
    padding: 8px 12px;
  }

  /* Persistent Multi-View Stage: ZERO unmount/remount jank, ZERO root scrollbar jump! */
  .stage-root {
    position: relative;
    flex: 1;
    min-height: 0;
    width: 100%;
    overflow: hidden;
  }
  .view-pane {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    visibility: hidden;
    pointer-events: none;
    z-index: 0;
  }
  .view-pane.is-active {
    visibility: visible;
    pointer-events: auto;
    z-index: 1;
  }
  .deck-pane {
    overflow: hidden;
  }
  .scroll-pane {
    overflow-y: auto;
    scrollbar-gutter: stable;
  }

  /* 3-Column ATC Command Deck */
  .deck {
    width: 100%;
    height: 100%;
    display: grid;
    grid-template-columns: 292px minmax(0, 1fr) 352px;
    grid-template-rows: minmax(0, 1fr);
    overflow: hidden;
  }
  .col-left,
  .col-right {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 10px;
    overflow-y: auto;
    scrollbar-gutter: stable;
    background: var(--bg);
    min-height: 0;
  }
  .col-left { border-right: 1px solid var(--line); }
  .col-right { border-left: 1px solid var(--line); }
  .col-center {
    position: relative;
    min-width: 0;
    min-height: 0;
    height: 100%;
    overflow: hidden;
  }

  /* Left Scope & Telemetry — fixed vertical slots so OM toggle NEVER shifts siblings */
  .scope-box {
    display: flex;
    flex-direction: column;
    gap: 8px;
    width: 100%;
  }
  .scope-meta,
  .scope-legend,
  .lanes-cap,
  .model-delta-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
    width: 100%;
  }
  .scope-stage {
    position: relative;
    width: 100%;
    height: 168px;
    display: flex;
    align-items: center;
    justify-content: center;
    background: var(--bg);
    border: 1px solid var(--line-dim);
  }
  .cardinal {
    position: absolute;
    color: var(--muted);
  }
  .cardinal.n { top: 4px; left: 50%; transform: translateX(-50%); }
  .cardinal.s { bottom: 4px; left: 50%; transform: translateX(-50%); }
  .cardinal.e { right: 8px; top: 50%; transform: translateY(-50%); }
  .cardinal.w { left: 8px; top: 50%; transform: translateY(-50%); }

  .callout-slot {
    min-height: 54px;
    display: flex;
    align-items: flex-start;
  }

  .lg {
    display: inline-block;
    width: 6px;
    height: 6px;
    margin-right: 5px;
    vertical-align: middle;
  }
  .lg.mint { background: var(--green); }
  .lg.blue { background: var(--blue); }
  .lg.red { background: var(--red); }

  .status-pad,
  .lanes-pad {
    display: flex;
    flex-direction: column;
    gap: 8px;
    width: 100%;
  }
  .status-slot {
    height: 122px; overflow: hidden;
  }
  .lanes-center {
    display: flex;
    justify-content: center;
    align-items: center;
    width: 100%;
    height: 92px;
  }
  .model-delta-row {
    border-top: 1px solid var(--line-dim);
    padding-top: 8px;
    height: 38px; overflow: hidden;
  }

  /* Right Intercept Panel — fixed slot geometry so Craft Roster stays 100% stationary! */
  .intercept-body {
    display: flex;
    flex-direction: column;
    gap: 8px;
    width: 100%;
  }
  .id-head {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 8px;
    border-bottom: 1px solid var(--line-dim);
    padding-bottom: 8px;
    height: 48px;
    overflow: hidden;
  }
  .id-left { min-width: 0; }
  .id-call {
    font-size: 16px;
    line-height: 20px;
    color: var(--ink);
    letter-spacing: 0.08em;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .id-meta {
    color: var(--blue);
    margin-top: 2px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .lamp-slot {
    flex: none;
    min-width: 66px;
    display: flex;
    justify-content: flex-end;
  }
  .kv-grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 4px 10px;
    border-bottom: 1px solid var(--line-dim);
    padding-bottom: 8px;
    height: 44px;
  }
  .kv-grid > div {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .kv-grid .k { color: var(--muted); margin-right: 6px; }
  .kv-grid .v { color: var(--ink); }

  /* Fixed-height channel strip meters (OM scale never pushes height!) */
  .meter-stack {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .m-channel {
    display: flex;
    flex-direction: column;
    gap: 3px;
    height: 54px;
  }
  .m-label {
    color: var(--muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .m-line {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 10px;
    height: 34px;
  }
  .m-val {
    white-space: nowrap;
    text-align: right;
    color: var(--ink);
    min-width: 68px;
    padding-top: 1px;
  }

  /* Fixed-height Sparkline slot -> ZERO collapse/reopen bounce while clicking crafts */
  .spark-block {
    border-top: 1px solid var(--line-dim);
    padding-top: 8px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    height: 92px;
  }
  .spark-head,
  .spark-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 10px;
  }
  .spark-row {
    height: 58px;
  }
  .spark-side {
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    gap: 4px;
  }
  .spark-placeholder {
    color: var(--muted);
    border: 1px dashed var(--line-dim);
    width: 100%;
    height: 44px;
    display: flex;
    align-items: center;
    justify-content: center;
  }

  /* Craft Roster */
  .roster-box {
    border: 1px solid var(--line);
    display: flex;
    flex-direction: column;
    flex: 1;
    min-height: 180px;
    overflow: hidden;
  }
  .roster-head {
    padding: 8px;
    border-bottom: 1px solid var(--line-dim);
    display: flex;
    flex-direction: column;
    gap: 7px;
    background: var(--surface);
  }
  .roster-tabs {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 4px;
  }
  .r-tab {
    background: var(--bg);
    border: 1px solid var(--line-dim);
    color: var(--muted);
    padding: 4px 2px;
    cursor: pointer;
  }
  .r-tab:hover { border-color: var(--blue); color: var(--ink); }
  .r-tab.active {
    background: var(--blue);
    border-color: var(--blue);
    color: var(--bg);
  }
  .roster-search {
    width: 100%;
    background: var(--bg);
    border: 1px solid var(--line);
    padding: 5px 8px;
    color: var(--ink);
    outline: none;
  }
  .roster-search:focus { border-color: var(--green); }
  .roster-search::placeholder { color: var(--muted); }
  .roster-cols {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 48px 52px 42px;
    gap: 6px;
    color: var(--muted);
    padding: 2px 2px 0;
  }
  .tr { text-align: right; }

  .roster-list {
    flex: 1;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
  }
  .roster-row {
    background: transparent;
    border: 0;
    border-bottom: 1px solid rgba(60, 60, 68, 0.35);
    padding: 7px 8px;
    display: grid;
    grid-template-columns: minmax(0, 1fr) 48px 52px 42px;
    gap: 6px;
    align-items: center;
    text-align: left;
    cursor: pointer;
  }
  .roster-row:hover { background: rgba(122, 168, 255, 0.12); }
  .roster-row.selected {
    background: var(--ink);
    color: var(--bg);
  }
  .rr-id {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .rr-alt,
  .rr-err,
  .rr-age {
    text-align: right;
    color: var(--ink-dim);
  }
  .roster-row.selected .rr-alt,
  .roster-row.selected .rr-err,
  .roster-row.selected .rr-age {
    color: var(--bg);
  }

  /* Archive View */
  .arch-view {
    padding: 12px;
    display: flex;
    flex-direction: column;
    gap: 12px;
    max-width: 1680px;
    margin: 0 auto;
    width: 100%;
  }
  .arch-top {
    display: grid;
    grid-template-columns: minmax(0, 1.35fr) minmax(0, 1fr) minmax(0, 1fr);
    gap: 12px;
  }
  .arch-kpis {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(115px, 1fr));
    gap: 12px;
    min-height: 76px;
  }
  .kpi {
    display: flex;
    flex-direction: column;
    gap: 5px;
  }
  .kpi .k { color: var(--muted); }
  .arch-spark-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 14px;
    min-height: 76px;
  }
  .spark-meta {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .spark-meta .k {
    color: var(--muted);
    margin-right: 8px;
  }

  .corridor-wrap {
    border: 1px solid var(--line);
    background: var(--bg);
  }
  .tbl-bar {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    align-items: center;
    padding: 8px 10px;
    border-bottom: 1px solid var(--line-dim);
    gap: 8px;
  }
  .tab-badge {
    background: var(--ink);
    color: var(--bg);
    padding: 2px 7px;
  }
  .corridor-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(310px, 1fr));
    gap: 10px;
    padding: 10px;
  }
  .corr-card {
    border: 1px solid var(--line-dim);
    background: var(--surface);
    padding: 10px;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .corr-card.sparse { border-color: var(--pink); }
  .corr-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
    min-height: 22px;
  }
  .corr-name { color: var(--ink); }
  .sparse-tag {
    background: var(--pink);
    color: var(--bg);
    padding: 1px 5px;
  }
  .corr-sub {
    display: flex;
    justify-content: space-between;
    color: var(--muted);
    border-bottom: 1px solid var(--line-dim);
    padding-bottom: 6px;
  }

  .c-mint { color: var(--green); }
  .c-blue { color: var(--blue); }
  .c-red { color: var(--red); }
  .muted { color: var(--muted); }

  @media (max-width: 1180px) {
    .stage-root {
      position: static;
      overflow: visible;
    }
    .view-pane {
      position: static;
      display: none;
      height: auto;
    }
    .view-pane.is-active {
      display: block;
      visibility: visible;
    }
    .deck {
      grid-template-columns: 1fr;
      grid-template-rows: auto;
      height: auto;
      overflow: visible;
    }
    .col-center {
      order: -1;
      height: 58dvh;
      min-height: 400px;
    }
    .col-left,
    .col-right {
      border: 0;
      border-top: 1px solid var(--line);
      overflow: visible;
    }
    .arch-top {
      grid-template-columns: 1fr;
    }
  }

  @media (max-width: 900px) {
    .masthead {
      height: auto;
      display: flex;
      flex-wrap: wrap;
      padding: 8px 10px;
      gap: 8px;
    }
    .mast-left {
      width: 100%;
      justify-content: space-between;
    }
    .live-slot { width: auto; }
    .utc-slot { display: none; }
    .mast-nav {
      width: 100%;
      display: grid;
      grid-template-columns: repeat(3, 1fr);
      gap: 4px;
    }
    .nav-tab {
      padding: 6px 4px;
      text-align: center;
    }
    .mast-right {
      width: 100%;
      justify-content: space-between;
    }
  }

  .action-links {
    display: flex;
    flex-direction: column;
    gap: 5px;
    padding: 2px 0;
  }
  .act-btn {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 7px 9px;
    min-height: 32px;
    border: 1px solid var(--line-dim);
    background: var(--bg);
    color: var(--ink);
    text-decoration: none;
    font-size: 10.5px;
    letter-spacing: 0.06em;
  }
  .act-btn:hover {
    border-color: var(--green);
    color: var(--green);
  }
  @media (max-width: 900px) {
    .nav-tab {
      min-height: 38px;
      display: inline-flex;
      align-items: center;
      justify-content: center;
    }
    .live-link,
    .snd-btn,
    .fps-btn {
      min-height: 36px;
      display: inline-flex;
      align-items: center;
      justify-content: center;
      padding: 0 9px;
    }
    .act-btn {
      min-height: 40px;
      padding: 8px 10px;
      font-size: 11px;
    }
    .mast-right {
      flex-wrap: wrap;
      gap: 6px;
      justify-content: flex-start;
    }
  }
  @media (max-width: 640px) {
    .om-group,
    .fps-btn {
      display: none;
    }
    .mast-right {
      display: grid;
      grid-template-columns: repeat(4, minmax(0, 1fr));
      gap: 4px;
    }
    .col-center {
      height: 52dvh;
      min-height: 350px;
    }
  }

  .method-notice,
  .rs41-strip {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px 16px;
    padding: 9px 12px;
    border: 1px solid var(--line);
    background: rgba(10, 14, 24, 0.85);
    font-size: 11px;
    line-height: 1.45;
    margin-bottom: 10px;
  }
  .method-notice {
    border-left: 3px solid var(--blue, #60a5fa);
  }
  .rs41-strip {
    border-left: 3px solid var(--mint, #34d399);
  }
  .mn-tag {
    font-weight: 700;
    letter-spacing: 0.08em;
    color: var(--ink, #e5e7eb);
    white-space: nowrap;
  }
  .mn-text {
    color: var(--muted, #9ca3af);
    flex: 1 1 320px;
  }

  .tb-grid,
  .bs-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(290px, 1fr));
    gap: 10px;
    margin-top: 8px;
  }
  .tb-card,
  .bs-card {
    padding: 10px 12px;
    border: 1px solid var(--line);
    background: rgba(10, 14, 24, 0.78);
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .bs-card.critical {
    border-left: 3px solid #f43f5e;
  }
  .bs-card.severe {
    border-left: 3px solid #f59e0b;
  }
  .tb-summary {
    font-size: 11px;
    line-height: 1.45;
    color: var(--muted, #9ca3af);
  }
  .tb-badge {
    font-size: 10px;
    font-weight: 700;
    padding: 2px 6px;
    letter-spacing: 0.06em;
    border: 1px solid var(--line);
  }
  .tb-badge.win-e { color: #60a5fa; border-color: rgba(96,165,250,0.45); }
  .tb-badge.win-g { color: #34d399; border-color: rgba(52,211,153,0.45); }
  .tb-badge.win-t { color: #9ca3af; }
</style>
