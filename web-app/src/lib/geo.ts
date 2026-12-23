import type { SectorPreset } from "./types";

const TZ_MAP: Record<string, { lat: number; lon: number; label: string }> = {
  "Asia/Kolkata": { lat: 21.5, lon: 79.0, label: "INDIA" },
  "Asia/Calcutta": { lat: 21.5, lon: 79.0, label: "INDIA" },
  "Asia/Dubai": { lat: 25.2, lon: 55.3, label: "DUBAI, AE" },
  "Asia/Singapore": { lat: 1.35, lon: 103.8, label: "SINGAPORE" },
  "Asia/Tokyo": { lat: 35.68, lon: 139.76, label: "TOKYO, JP" },
  "Asia/Seoul": { lat: 37.56, lon: 126.97, label: "SEOUL, KR" },
  "Asia/Shanghai": { lat: 31.23, lon: 121.47, label: "SHANGHAI, CN" },
  "Asia/Hong_Kong": { lat: 22.32, lon: 114.17, label: "HONG KONG" },
  "Asia/Bangkok": { lat: 13.75, lon: 100.5, label: "BANGKOK, TH" },
  "Asia/Jakarta": { lat: -6.2, lon: 106.8, label: "JAKARTA, ID" },
  "Asia/Kathmandu": { lat: 27.7, lon: 85.3, label: "KATHMANDU, NP" },
  "Asia/Colombo": { lat: 6.93, lon: 79.85, label: "COLOMBO, LK" },
  "Asia/Dhaka": { lat: 23.81, lon: 90.41, label: "DHAKA, BD" },
  "Europe/London": { lat: 51.51, lon: -0.13, label: "LONDON, GB" },
  "Europe/Berlin": { lat: 52.52, lon: 13.4, label: "BERLIN, DE" },
  "Europe/Paris": { lat: 48.86, lon: 2.35, label: "PARIS, FR" },
  "Europe/Amsterdam": { lat: 52.37, lon: 4.9, label: "AMSTERDAM, NL" },
  "Europe/Zurich": { lat: 47.37, lon: 8.54, label: "ZURICH, CH" },
  "Europe/Madrid": { lat: 40.42, lon: -3.7, label: "MADRID, ES" },
  "Europe/Rome": { lat: 41.9, lon: 12.5, label: "ROME, IT" },
  "Europe/Stockholm": { lat: 59.33, lon: 18.07, label: "STOCKHOLM, SE" },
  "Europe/Warsaw": { lat: 52.23, lon: 21.01, label: "WARSAW, PL" },
  "Europe/Moscow": { lat: 55.75, lon: 37.62, label: "MOSCOW, RU" },
  "America/New_York": { lat: 40.71, lon: -74.01, label: "NEW YORK, US" },
  "America/Chicago": { lat: 41.88, lon: -87.63, label: "CHICAGO, US" },
  "America/Denver": { lat: 39.74, lon: -104.99, label: "DENVER, US" },
  "America/Los_Angeles": { lat: 37.77, lon: -122.42, label: "SAN FRANCISCO, US" },
  "America/Toronto": { lat: 43.65, lon: -79.38, label: "TORONTO, CA" },
  "America/Vancouver": { lat: 49.28, lon: -123.12, label: "VANCOUVER, CA" },
  "America/Sao_Paulo": { lat: -23.55, lon: -46.63, label: "SAO PAULO, BR" },
  "America/Mexico_City": { lat: 19.43, lon: -99.13, label: "MEXICO CITY, MX" },
  "America/Argentina/Buenos_Aires": { lat: -34.6, lon: -58.38, label: "BUENOS AIRES, AR" },
  "Australia/Sydney": { lat: -33.87, lon: 151.21, label: "SYDNEY, AU" },
  "Australia/Melbourne": { lat: -37.81, lon: 144.96, label: "MELBOURNE, AU" },
  "Pacific/Auckland": { lat: -36.85, lon: 174.76, label: "AUCKLAND, NZ" },
  "Africa/Nairobi": { lat: -1.29, lon: 36.82, label: "NAIROBI, KE" },
  "Africa/Johannesburg": { lat: -26.2, lon: 28.05, label: "JOHANNESBURG, ZA" },
  "Africa/Cairo": { lat: 30.04, lon: 31.24, label: "CAIRO, EG" },
  "Africa/Lagos": { lat: 6.52, lon: 3.38, label: "LAGOS, NG" },
};

export function getInitialLocalSector(): SectorPreset {
  try {
    const params = new URLSearchParams(window.location.search);
    const raw = params.get("loc");
    if (raw) {
      const [latS, lonS, ...lblParts] = raw.split(",");
      const lbl = lblParts.join(",").trim();
      const lat = parseFloat(latS);
      const lon = parseFloat(lonS);
      if (Number.isFinite(lat) && Number.isFinite(lon)) {
        const clean = (lbl || "CUSTOM").toUpperCase().slice(0, 18);
        return { id: "LOCAL", code: "LOC", label: clean, lat, lon, zoom: 2.35, rangeKm: 2500, note: `VISITOR SECTOR · ${clean}` };
      }
    }
  } catch (_) {}

  try {
    const tz = Intl.DateTimeFormat().resolvedOptions().timeZone;
    const hit = TZ_MAP[tz];
    if (hit) {
      return { id: "LOCAL", code: "LOC", label: hit.label, lat: hit.lat, lon: hit.lon, zoom: 2.2, rangeKm: 2500, note: `LOCAL SECTOR (${tz})` };
    }
    const offsetHrs = -new Date().getTimezoneOffset() / 60;
    const approxLon = Math.max(-165, Math.min(165, offsetHrs * 15));
    return {
      id: "LOCAL",
      code: "LOC",
      label: tz ? tz.split("/").pop()!.replace(/_/g, " ").toUpperCase().slice(0, 16) : "LOCAL SKY",
      lat: 24.0,
      lon: approxLon,
      zoom: 2.1,
      rangeKm: 2500,
      note: "LOCAL VISITOR SECTOR",
    };
  } catch (_) {
    return { id: "LOCAL", code: "LOC", label: "GLOBAL SKY", lat: 22.0, lon: 20.0, zoom: 1.85, rangeKm: 3000, note: "PLANETARY UPPER-AIR SECTOR" };
  }
}

export async function resolveVisitorIpSector(fallback: SectorPreset): Promise<SectorPreset> {
  try {
    if (new URLSearchParams(window.location.search).has("loc")) return fallback;
  } catch (_) {}

  const ctrl = new AbortController();
  const timer = window.setTimeout(() => ctrl.abort(), 3200);
  try {
    const res = await fetch("https://get.geojs.io/v1/ip/geo.json", { signal: ctrl.signal });
    if (!res.ok) return fallback;
    const d = await res.json();
    const lat = parseFloat(d.latitude);
    const lon = parseFloat(d.longitude);
    if (!Number.isFinite(lat) || !Number.isFinite(lon)) return fallback;
    const city = typeof d.city === "string" && d.city.trim() ? d.city.trim().toUpperCase() : "";
    const cc = typeof d.country_code === "string" && d.country_code.trim() ? d.country_code.trim().toUpperCase() : "";
    const country = typeof d.country === "string" && d.country.trim() ? d.country.trim().toUpperCase() : "";
    const label = city && cc ? `${city}, ${cc}`.slice(0, 18) : (country || fallback.label).slice(0, 18);
    return { id: "LOCAL", code: "LOC", label, lat, lon, zoom: 2.25, rangeKm: 2500, note: `VISITOR IP SECTOR · ${label}` };
  } catch (_) {
    return fallback;
  } finally {
    clearTimeout(timer);
  }
}
