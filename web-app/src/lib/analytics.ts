let gaReady = false;

export async function initAnalytics(): Promise<void> {
  try {
    const res = await fetch("/site-config.json", { cache: "no-cache" });
    if (!res.ok) return;
    const cfg = await res.json();
    if (!cfg || cfg.private_preview || !cfg.ga4_measurement_id) return;
    const h = window.location.hostname;
    if (/^(100\.|127\.|10\.|192\.168\.)/.test(h) || h === "localhost" || h.endsWith(".ts.net") || h.endsWith(".local")) {
      return;
    }
    const id = String(cfg.ga4_measurement_id).trim();
    if (!/^G-[A-Z0-9]+$/i.test(id)) return;

    const w = window as unknown as { dataLayer?: unknown[]; gtag?: (...args: unknown[]) => void };
    w.dataLayer = w.dataLayer || [];
    w.gtag = function gtag() {
      // gtag.js strictly checks [object Arguments]; pushing a rest-param Array is silently ignored!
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
  } catch (_) {}
}

export function trackEvent(name: string, params: Record<string, unknown> = {}): void {
  const w = window as unknown as { gtag?: (...args: unknown[]) => void };
  if (!gaReady || typeof w.gtag !== "function") return;
  try {
    w.gtag("event", name, params);
  } catch (_) {}
}
