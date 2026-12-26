// Lightweight dual GA4 + privacy-safe first-party funnel beacon (dormant on localhost/Tailnet)
let gaReady = false;

function isProdHost() {
  const h = window.location.hostname;
  return !(/^(100\.|127\.|10\.|192\.168\.)/.test(h) || h === "localhost" || h.endsWith(".ts.net") || h.endsWith(".local"));
}

export function getDeviceType() {
  const w = window.innerWidth || 1280;
  return w <= 900 || (navigator.maxTouchPoints > 0 && w <= 1024) ? "mobile" : "desktop";
}

export function getRefBucket() {
  try {
    const cached = sessionStorage.getItem("ambar_ref");
    if (cached) return cached;
  } catch (_) {}
  let bucket = "direct";
  try {
    const params = new URLSearchParams(window.location.search);
    const utm = (params.get("utm_source") || params.get("ref") || "").toLowerCase();
    const raw = (utm || document.referrer || "").toLowerCase();
    if (!raw || raw.includes("ambarmesh.com")) bucket = "direct";
    else if (raw.includes("t.co") || raw.includes("twitter.com") || raw.includes("x.com")) bucket = "t.co";
    else if (raw.includes("maplore.in")) bucket = "maplore.in";
    else if (raw.includes("opennisar.org")) bucket = "opennisar.org";
    else if (raw.includes("github.com")) bucket = "github";
    else if (raw.includes("reddit.com")) bucket = "reddit";
    else if (raw.includes("ycombinator.com")) bucket = "hn";
    else if (raw.includes("google.") || raw.includes("bing.") || raw.includes("duckduckgo.")) bucket = "search";
    else bucket = "other";
    sessionStorage.setItem("ambar_ref", bucket);
  } catch (_) {}
  return bucket;
}

function sendFirstParty(name, params = {}) {
  if (!isProdHost()) return;
  try {
    const payload = JSON.stringify({
      ev: name,
      page: window.location.pathname || "/",
      device: getDeviceType(),
      ref: getRefBucket(),
      vw: window.innerWidth || 0,
      meta: params,
    });
    if (navigator.sendBeacon) {
      navigator.sendBeacon("/api/funnel", new Blob([payload], { type: "application/json" }));
    } else {
      fetch("/api/funnel", { method: "POST", body: payload, headers: { "Content-Type": "application/json" }, keepalive: true }).catch(() => {});
    }
  } catch (_) {}
}

export async function initAnalytics() {
  try {
    sendFirstParty("landing_view", { vw: window.innerWidth || 0 });
    const cfg = await fetch("/site-config.json", { cache: "no-cache" }).then((r) => (r.ok ? r.json() : null));
    if (!cfg || cfg.private_preview || !cfg.ga4_measurement_id || !isProdHost()) return;

    const id = cfg.ga4_measurement_id.trim();
    if (!/^G-[A-Z0-9]+$/i.test(id)) return;

    window.dataLayer = window.dataLayer || [];
    window.gtag = function gtag() { window.dataLayer.push(arguments); };
    window.gtag("js", new Date());
    window.gtag("config", id, { anonymize_ip: true, send_page_view: true });

    const s = document.createElement("script");
    s.async = true;
    s.src = `https://www.googletagmanager.com/gtag/js?id=${encodeURIComponent(id)}`;
    document.head.appendChild(s);
    gaReady = true;
    window.gtag("event", "landing_view", { page: window.location.pathname || "/", device: getDeviceType(), ref: getRefBucket() });
  } catch (_) {}
}

export function trackEvent(name, params = {}) {
  const enriched = { device: getDeviceType(), ref: getRefBucket(), ...params };
  sendFirstParty(name, enriched);
  if (!gaReady || typeof window.gtag !== "function") return;
  try { window.gtag("event", name, enriched); } catch (_) {}
}
