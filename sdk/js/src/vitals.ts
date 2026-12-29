/**
 * Core Web Vitals from the W3C Performance APIs (our own implementation,
 * docs/kpis.md). Reported once per page load, when the page is hidden.
 *
 * Each `$vital` also says where it comes from (#467, raw facts only):
 * `$device` (phone, tablet, desktop) on every vital; LCP `$el`, `$el_type`
 * (image, text, video, background), `$res` and the parts `$ttfb`,
 * `$load_delay`, `$load_time`, `$render_delay`; INP `$el`, `$input`
 * (pointer, keyboard) and the parts `$input_delay`, `$processing`,
 * `$presentation`; CLS `$el`, the element that moved most in the worst
 * burst. Selectors carry no text (see attribution.ts). TTFB's parts
 * `$wait`, `$dns`, `$connect`, `$tls`, `$server` and `$nav_type` (#958);
 * on every vital the network as the browser says it (`$network`, `$rtt`
 * where it has them, `$online`).
 *
 * FCP and LCP are a visitor waiting only while the page is shown: a paint
 * after the first time the page was hidden (a tab opened in the
 * background) is not reported, and a prerendered page counts from its
 * activation (#956; Page Visibility and Prerendering specs).
 */
import { deviceClass, hidden, inpParts, lcpParts, netFacts, resourcePath, selector, ttfbParts } from "./attribution";

export type Facts = Record<string, string | number | boolean>;
type Report = (name: string, value: number, rating: string, facts: Facts) => void;

const THRESHOLDS = {
  LCP: [2500, 4000],
  INP: [200, 500],
  CLS: [0.1, 0.25],
  FCP: [1800, 3000],
  TTFB: [800, 1800],
} as const;
type Name = keyof typeof THRESHOLDS;

function rate(name: Name, v: number): string {
  const t = THRESHOLDS[name];
  return v <= t[0] ? "good" : v <= t[1] ? "needs-improvement" : "poor";
}

function observe(type: string, cb: (entries: PerformanceEntry[]) => void, extra?: object): void {
  try {
    const po = new PerformanceObserver((list) => cb(list.getEntries()));
    po.observe({ type, buffered: true, ...extra } as PerformanceObserverInit);
  } catch {
    // Unsupported entry type: this vital is simply not reported.
  }
}

type Lcp = PerformanceEntry & { element?: Element | null; url?: string };
type Shift = PerformanceEntry & { value: number; hadRecentInput: boolean; sources?: Array<{ node?: Node | null; currentRect: DOMRectReadOnly }> };
type Ev = PerformanceEntry & { interactionId?: number; target?: Node | null; processingStart: number; processingEnd: number };

const el = (n: Node | null | undefined) => selector(n instanceof Element ? n : null);

/** Write the parts of a vital under their names. */
const parts = (f: Facts, names: string[], p: number[]) => names.forEach((k, i) => (f[k] = p[i]!));

/** LCP's facts: what the element is, its resource and the four parts.
 * `since` turns a page time into time since activation. */
function lcpFacts(e: Lcp, lcp: number, ttfb: number, since: (t: number) => number): Facts {
  const f: Facts = {};
  const s = el(e.element);
  if (s) f.$el = s;
  const tag = e.element?.tagName;
  f.$el_type = !e.url ? "text" : tag === "IMG" || tag === "image" ? "image" : tag === "VIDEO" ? "video" : "background";
  let res: PerformanceResourceTiming | undefined;
  // A masked or ignored element's resource may name a person: not sent.
  if (e.url && !hidden(e.element)) {
    f.$res = resourcePath(e.url, location.href);
    res = (performance.getEntriesByName(e.url, "resource") as PerformanceResourceTiming[])[0];
  }
  // A cross-origin resource without Timing-Allow-Origin has no requestStart.
  const p = lcpParts(lcp, ttfb, res && since(res.requestStart || res.startTime), res && since(res.responseEnd));
  parts(f, ["$ttfb", "$load_delay", "$load_time", "$render_delay"], p);
  return f;
}

export function trackVitals(report: Report): void {
  if (typeof PerformanceObserver === "undefined") return;
  const values: Partial<Record<Name, number>> = {};
  const facts: Partial<Record<Name, Facts>> = {};

  // Loaded in a background tab (a prerendered page is hidden until shown,
  // which is not that): it paints when it is shown, which is no wait. The
  // first time a shown page is hidden, everything is sent (see the end).
  const doc = document as Document & { prerendering?: boolean };
  const background = doc.visibilityState === "hidden" && !doc.prerendering;

  const nav = performance.getEntriesByType("navigation")[0] as (PerformanceNavigationTiming & { activationStart?: number }) | undefined;
  const act = nav?.activationStart || 0;
  const since = (t: number) => Math.max(t - act, 0);
  const ttfb = nav && nav.responseStart > 0 ? since(nav.responseStart) : 0;
  if (ttfb) {
    values.TTFB = ttfb;
    facts.TTFB = ttfbParts(nav!);
  }

  observe("paint", (es) => {
    for (const e of es) {
      if (e.name !== "first-contentful-paint") continue;
      if (!background) values.FCP = since(e.startTime);
      // A page that was drawn has a layout shift score: 0 until something
      // moves (left out, only the pages that move would count). A browser
      // that cannot measure it sends nothing, never a 0.
      if (/layout-shift/.test(String(PerformanceObserver.supportedEntryTypes))) values.CLS = values.CLS || 0;
    }
  });
  observe("largest-contentful-paint", (es) => {
    const last = es.pop() as Lcp | undefined;
    if (!last || background) return;
    const lcp = since(last.startTime);
    values.LCP = lcp;
    facts.LCP = lcpFacts(last, lcp, ttfb, since);
  });

  // CLS: largest session window (gap < 1 s, window < 5 s), ignoring shifts
  // right after user input. The window's largest shift names the element.
  let win = 0;
  let winStart = 0;
  let lastTs = 0;
  let top = 0;
  let topEl = "";
  observe("layout-shift", (es) => {
    for (const e of es as Shift[]) {
      if (e.hadRecentInput) continue;
      if (e.startTime - lastTs > 1000 || e.startTime - winStart > 5000) {
        win = 0;
        top = 0;
        winStart = e.startTime;
      }
      win += e.value;
      lastTs = e.startTime;
      if (e.value > top) {
        top = e.value;
        // The source that covers most of the screen after the shift.
        let big: Node | null | undefined;
        let area = -1;
        for (const s of e.sources || []) {
          const a = s.currentRect.width * s.currentRect.height;
          if (a > area) [area, big] = [a, s.node];
        }
        topEl = el(big);
      }
      if (win > (values.CLS || 0)) {
        values.CLS = win;
        facts.CLS = topEl ? { $el: topEl } : {};
      }
    }
  });

  // INP: the slowest interaction (a close proxy for the p98 at the
  // interaction counts typical of one page view). The browser lists only
  // those of 40 ms or more, and the first one whatever it took: that one
  // speaks for a visit where all were fast. A browser that does not tell
  // interactions apart (no `interactionId`) would give its first input for
  // its slowest interaction: it sends nothing.
  const interactions = (es: PerformanceEntry[]) => {
    for (const e of es as Ev[]) {
      // Nothing is slower than no value yet: the comparison is false then.
      if (!(e.interactionId || (e.entryType === "first-input" && "interactionId" in e)) || e.duration <= values.INP!) continue;
      values.INP = e.duration;
      const f: Facts = (facts.INP = { $input: e.name.startsWith("key") ? "keyboard" : "pointer" });
      parts(f, ["$input_delay", "$processing", "$presentation"], inpParts(e.startTime, e.processingStart, e.processingEnd, e.duration));
      const s = el(e.target);
      if (s) f.$el = s;
    }
  };
  observe("event", interactions, { durationThreshold: 40 });
  observe("first-input", interactions);

  let sent = false;
  const flush = () => {
    if (sent) return;
    sent = true;
    const all = netFacts(navigator as Navigator & { connection?: object });
    try {
      all.$device = deviceClass(matchMedia("(pointer: coarse)").matches, Math.min(screen.width, screen.height));
    } catch {
      // No matchMedia: the device is left out.
    }
    for (const name of Object.keys(values) as Name[]) {
      const v = values[name]!;
      const value = name === "CLS" ? Math.round(v * 1000) / 1000 : Math.round(v);
      report(name, value, rate(name, value), { ...facts[name], ...all });
    }
  };
  // Registered before the SDK's own flush listeners, so vitals join the
  // final beacon.
  addEventListener("visibilitychange", () => doc.visibilityState === "hidden" && flush(), true);
  addEventListener("pagehide", flush, true);
}
