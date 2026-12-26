let gaReady = false;
let firstInteracted = false;
const loadStartedAt = Date.now();

function isProdHost(): boolean {
  const h = window.location.hostname;
  if (/^(100\.|127\.|10\.|192\.168\.)/.test(h) || h === "localhost" || h.endsWith(".ts.net") || h.endsWith(".local")) {
    return false;
  }
  return true;
}

export function getDeviceType(): "mobile" | "desktop" {
  const w = window.innerWidth || 1280;
  return w <= 900 || (navigator.maxTouchPoints > 0 && w <= 1024) ? "mobile" : "desktop";
}

export function getRefBucket(): string {
  try {
    const cached = sessionStorage.getItem("ambar_ref");
    if (cached) return cached;
  } catch (_) {}

  let bucket = "direct";
  try {
    const params = new URLSearchParams(window.location.search);
    const utm = (params.get("utm_source") || params.get("ref") || "").toLowerCase();
    const raw = (utm || document.referrer || "").toLowerCase();
    if (!raw) {
      bucket = "direct";
    } else if (raw.includes("t.co") || raw.includes("twitter.com") || raw.includes("x.com")) {
      bucket = "t.co";
    } else if (raw.includes("maplore.in")) {
      bucket = "maplore.in";
    } else if (raw.includes("opennisar.org")) {
      bucket = "opennisar.org";
    } else if (raw.includes("github.com")) {
      bucket = "github";
    } else if (raw.includes("reddit.com")) {
      bucket = "reddit";
    } else if (raw.includes("ycombinator.com")) {
      bucket = "hn";
    } else if (raw.includes("google.") || raw.includes("bing.") || raw.includes("duckduckgo.")) {
      bucket = "search";
    } else if (raw.includes("ambarmesh.com")) {
      bucket = "direct";
    } else {
      bucket = "other";
    }
    sessionStorage.setItem("ambar_ref", bucket);
  } catch (_) {}
  return bucket;
}

function sendFirstParty(name: string, params: Record<string, unknown>): void {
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

export async function initAnalytics(): Promise<void> {
  try {
    sendFirstParty("landing_view", { vw: window.innerWidth || 0 });
    const res = await fetch("/site-config.json", { cache: "no-cache" });
    if (!res.ok) return;
    const cfg = await res.json();
    if (!cfg || cfg.private_preview || !cfg.ga4_measurement_id) return;
    if (!isProdHost()) return;
    const id = String(cfg.ga4_measurement_id).trim();
    if (!/^G-[A-Z0-9]+$/i.test(id)) return;

    const w = window as unknown as { dataLayer?: unknown[]; gtag?: (...args: unknown[]) => void };
    w.dataLayer = w.dataLayer || [];
    w.gtag = function gtag() {
      // gtag.js strictly requires [object Arguments]; pushing a rest-param Array is silently ignored!
      // eslint-disable-next-line prefer-rest-params
      w.dataLayer!.push(arguments);
    };
    w.gtag("js", new Date());
    w.gtag("config", id, { anonymize_ip: true, send_page_view: true });

    const s = document.createElement("script");
    s.async = true;
    s.src = `https://www.googletagmanager.com/gtag/js?id=${encodeURIComponent(id)}`;
    document.head.appendChild(s);
    gaReady = true;
    w.gtag("event", "landing_view", { page: window.location.pathname || "/", device: getDeviceType(), ref: getRefBucket() });
  } catch (_) {}
}

export function trackEvent(name: string, params: Record<string, unknown> = {}): void {
  const enriched = { device: getDeviceType(), ref: getRefBucket(), ...params };
  sendFirstParty(name, enriched);
  const w = window as unknown as { gtag?: (...args: unknown[]) => void };
  if (!gaReady || typeof w.gtag !== "function") return;
  try {
    w.gtag("event", name, enriched);
  } catch (_) {}
}

export function trackFirstInteraction(action: string): void {
  if (firstInteracted) return;
  firstInteracted = true;
  trackEvent("first_interaction", { action, ms_to_interact: Math.max(0, Date.now() - loadStartedAt) });
}
