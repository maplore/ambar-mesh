// Lightweight GA4 & interaction telemetry loader (dormant while private_preview=true or ID unset)
let gaReady = false;

export async function initAnalytics() {
  try {
    const cfg = await fetch("/site-config.json", { cache: "no-cache" }).then((r) => (r.ok ? r.json() : null));
    if (!cfg || cfg.private_preview || !cfg.ga4_measurement_id) return;
    const h = window.location.hostname;
    if (/^(100\.|127\.|10\.|192\.168\.)/.test(h) || h === "localhost" || h.endsWith(".ts.net") || h.endsWith(".local")) return;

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
  } catch (_) {}
}

export function trackEvent(name, params = {}) {
  if (!gaReady || typeof window.gtag !== "function") return;
  try { window.gtag("event", name, params); } catch (_) {}
}
