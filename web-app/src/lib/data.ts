import type { ScopeBlip, Track } from "@totemui/svelte";
import type { Balloon, FleetData, JetGrid, RxStation, SectorPreset, Sonde, TimeseriesData, TrackFile } from "./types";

const DEG2RAD = Math.PI / 180;

export function haversineKm(lat1: number, lon1: number, lat2: number, lon2: number): number {
  const dLat = (lat2 - lat1) * DEG2RAD;
  const dLon = (lon2 - lon1) * DEG2RAD;
  const a =
    Math.sin(dLat / 2) ** 2 +
    Math.cos(lat1 * DEG2RAD) * Math.cos(lat2 * DEG2RAD) * Math.sin(dLon / 2) ** 2;
  return 6371 * 2 * Math.atan2(Math.sqrt(a), Math.sqrt(Math.max(0, 1 - a)));
}

export function bearingDeg(lat1: number, lon1: number, lat2: number, lon2: number): number {
  const y = Math.sin((lon2 - lon1) * DEG2RAD) * Math.cos(lat2 * DEG2RAD);
  const x =
    Math.cos(lat1 * DEG2RAD) * Math.sin(lat2 * DEG2RAD) -
    Math.sin(lat1 * DEG2RAD) * Math.cos(lat2 * DEG2RAD) * Math.cos((lon2 - lon1) * DEG2RAD);
  return ((Math.atan2(y, x) * 180) / Math.PI + 360) % 360;
}

export function isInIndiaSector(lat: number, lon: number): boolean {
  return lat >= 6 && lat <= 37 && lon >= 66 && lon <= 99;
}

export function sampleJet250(grid: JetGrid | null, lat: number, lon: number): { speedKt: number; dirDeg: number; u: number; v: number } | null {
  if (!grid || !grid.u.length) return null;
  let normLon = lon;
  while (normLon < grid.lon0) normLon += 360;
  while (normLon >= grid.lon0 + 360) normLon -= 360;
  const fy = (lat - grid.lat0) / grid.dlat;
  const fx = (normLon - grid.lon0) / grid.dlon;
  const y0 = Math.max(0, Math.min(grid.ny - 2, Math.floor(fy)));
  const y1 = y0 + 1;
  const wy = Math.max(0, Math.min(1, fy - y0));
  const x0 = ((Math.floor(fx) % grid.nx) + grid.nx) % grid.nx;
  const x1 = (x0 + 1) % grid.nx;
  const wx = fx - Math.floor(fx);

  const idx = (y: number, x: number) => y * grid.nx + x;
  const bilerp = (arr: number[]) => {
    const a = arr[idx(y0, x0)] * (1 - wx) + arr[idx(y0, x1)] * wx;
    const b = arr[idx(y1, x0)] * (1 - wx) + arr[idx(y1, x1)] * wx;
    return a * (1 - wy) + b * wy;
  };
  const u = bilerp(grid.u);
  const v = bilerp(grid.v);
  const speedKt = Math.hypot(u, v);
  const dirDeg = ((Math.atan2(u, v) * 180) / Math.PI + 360) % 360;
  return { speedKt, dirDeg, u, v };
}

export function buildScopeBlips(
  sector: SectorPreset,
  balloons: Balloon[],
  sondes: Sonde[],
  selectedId: string | null,
): ScopeBlip[] {
  const blips: ScopeBlip[] = [];
  const maxR = 56; // Scope padRange is [-64, 64]; keep cleanly inside outer ring

  const projectToScope = (lat: number, lon: number) => {
    const km = haversineKm(sector.lat, sector.lon, lat, lon);
    if (km > sector.rangeKm) return null;
    const brg = bearingDeg(sector.lat, sector.lon, lat, lon) * DEG2RAD;
    const r = (km / sector.rangeKm) * maxR;
    return {
      x: Math.round(Math.sin(brg) * r),
      y: Math.round(Math.cos(brg) * r),
    };
  };

  const taggedPts: { x: number; y: number }[] = [];
  const canTag = (pt: { x: number; y: number }, force: boolean) => {
    if (force) {
      taggedPts.push(pt);
      return true;
    }
    if (taggedPts.length >= 2) return false;
    if (taggedPts.some((o) => Math.abs(o.y - pt.y) < 22)) return false;
    taggedPts.push(pt);
    return true;
  };

  // Prioritize selected and highest-error crafts for clean non-overlapping tags
  const sortedB = [...balloons].sort((a, b) => {
    if (a.id === selectedId) return -1;
    if (b.id === selectedId) return 1;
    return (b.models?.err_ecmwf_vec_kt ?? 0) - (a.models?.err_ecmwf_vec_kt ?? 0);
  });

  for (const b of sortedB) {
    const pt = projectToScope(b.lat, b.lon);
    if (!pt) continue;
    const err = b.models?.err_ecmwf_vec_kt ?? 0;
    const isSel = b.id === selectedId;
    const showTag = canTag(pt, isSel);
    blips.push({
      id: `b-${b.id}`,
      point: pt,
      kind: isSel ? "cross" : err >= 15 ? "dot" : "diamond",
      tone: isSel ? "paper" : err >= 15 ? "red" : "green",
      tag: showTag ? b.callsign.slice(0, 8) : undefined,
    });
  }

  let sondeCount = 0;
  for (const s of sondes) {
    if (sondeCount >= 22) break;
    const pt = projectToScope(s.lat, s.lon);
    if (!pt) continue;
    const isSel = s.id === selectedId;
    const err = s.models?.err_ecmwf_vec_kt ?? 0;
    blips.push({
      id: `s-${s.id}`,
      point: pt,
      kind: isSel ? "cross" : err >= 15 ? "dot" : "tick",
      tone: isSel ? "paper" : err >= 15 ? "red" : "blue",
      tag: isSel ? s.serial.slice(0, 8) : undefined,
    });
    sondeCount++;
  }

  return blips;
}

export function buildEventLanes(fleet: FleetData | null, ts: TimeseriesData | null): { tracks: Track[]; nowSec: number } {
  // Normalize 24h ticks into a 0..60 timeline window so TOTEMui EventLanes renders crisp real events
  const ticks = ts?.ticks_24h ?? [];
  const fltEvents: { time: number; shape: "diamond" | "square" | "tick" | "dot" | "plus"; tone: "green" | "blue" | "red" | "pink" | "paper"; detail?: boolean }[] = [];
  const sndEvents: typeof fltEvents = [];
  const errEvents: typeof fltEvents = [];
  const rxEvents: typeof fltEvents = [];

  if (ticks.length > 1) {
    const t0 = ticks[0].ts;
    const t1 = ticks[ticks.length - 1].ts;
    const span = Math.max(1, t1 - t0);
    const step = Math.max(1, Math.floor(ticks.length / 18));
    for (let i = 0; i < ticks.length; i += step) {
      const k = ticks[i];
      const pos = Math.round(((k.ts - t0) / span) * 56);
      fltEvents.push({ time: pos, shape: "diamond", tone: "green", detail: i % (step * 2) !== 0 });
      sndEvents.push({ time: pos, shape: "tick", tone: "blue", detail: i % (step * 2) !== 0 });
      if (k.high_error_gt15kt >= 3 || k.ecmwf_mae_kt >= 11) {
        errEvents.push({ time: pos, shape: "dot", tone: "red" });
      } else {
        errEvents.push({ time: pos, shape: "tick", tone: "pink", detail: true });
      }
      rxEvents.push({ time: pos, shape: "plus", tone: "paper", detail: i % (step * 3) !== 0 });
    }
  } else if (fleet) {
    for (let i = 0; i < 8; i++) {
      const pos = i * 7;
      fltEvents.push({ time: pos, shape: "diamond", tone: "green" });
      sndEvents.push({ time: pos + 2, shape: "tick", tone: "blue" });
      errEvents.push({ time: pos + 4, shape: "dot", tone: "red" });
      rxEvents.push({ time: pos + 1, shape: "plus", tone: "paper" });
    }
  }

  return {
    nowSec: 56,
    tracks: [
      { id: "flt", label: "FLT", events: fltEvents },
      { id: "snd", label: "SND", events: sndEvents },
      { id: "err", label: "ERR", events: errEvents },
      { id: "rx", label: "RX", events: rxEvents },
    ],
  };
}

export async function fetchAllData(): Promise<{
  fleet: FleetData;
  rx: RxStation[];
  jet: JetGrid;
  ts: TimeseriesData;
  disagreement: ModelDisagreementData | null;
  blindspots: ReceptionBlindspotData | null;
}> {
  const bust = `?t=${Math.floor(Date.now() / 60000)}`;
  const optJson = async <T>(url: string): Promise<T | null> => {
    try {
      const r = await fetch(url);
      return r.ok ? ((await r.json()) as T) : null;
    } catch {
      return null;
    }
  };
  const [fleet, rxRaw, jet, ts, disagreement, blindspots] = await Promise.all([
    fetch(`./data/fleet.json${bust}`).then((r) => r.json()),
    fetch(`./data/rx_stations.json${bust}`).then((r) => r.json()),
    fetch(`./data/jet_250.json${bust}`).then((r) => r.json()),
    fetch(`./data/timeseries.json${bust}`).then((r) => r.json()),
    optJson<ModelDisagreementData>(`./data/disagreement.json${bust}`),
    optJson<ReceptionBlindspotData>(`./data/blindspots.json${bust}`),
  ]);
  const rx: RxStation[] = Array.isArray(rxRaw) ? rxRaw : rxRaw.stations ?? [];
  return { fleet, rx, jet, ts, disagreement, blindspots };
}

const trackCache = new Map<string, TrackFile>();

export async function fetchTrack(trackFile: string): Promise<TrackFile | null> {
  if (trackCache.has(trackFile)) return trackCache.get(trackFile)!;
  try {
    const clean = `./${trackFile.replace(/^\/+/, "")}`;
    const res = await fetch(clean);
    if (!res.ok) return null;
    const data: TrackFile = await res.json();
    trackCache.set(trackFile, data);
    return data;
  } catch {
    return null;
  }
}

export function fmtAge(min: number): string {
  if (!Number.isFinite(min)) return "—";
  if (min < 1) return "<1M";
  if (min < 60) return `${Math.round(min)}M`;
  return `${(min / 60).toFixed(1)}H`;
}

export function fmtCoord(lat: number, lon: number): string {
  const ns = lat >= 0 ? "N" : "S";
  const ew = lon >= 0 ? "E" : "W";
  return `${Math.abs(lat).toFixed(2)}${ns} ${Math.abs(lon).toFixed(2)}${ew}`;
}
