// What `trackVitals` reports for one page load (#956), under `node --test`
// with the browser globals it reads replaced by a small fake page.
import assert from "node:assert/strict";
import { test } from "node:test";

import { trackVitals, type Facts } from "../src/vitals";

type Listener = (e: { timeStamp: number }) => void;

/** A fake page: `hidden` at load or not, with this navigation entry. */
function page(opts: { hidden: boolean; nav?: Record<string, number> }) {
  const observers: Record<string, (es: object[]) => void> = {};
  const on: Record<string, Listener[]> = {};
  const doc = { visibilityState: opts.hidden ? "hidden" : "visible" };
  const set = (k: string, value: unknown) => Object.defineProperty(globalThis, k, { value, configurable: true, writable: true });
  set("document", doc);
  set("Element", class {});
  set("addEventListener", (type: string, f: Listener) => (on[type] ??= []).push(f));
  set("performance", { getEntriesByType: () => [{ responseStart: 120, ...opts.nav }], getEntriesByName: () => [] });
  set(
    "PerformanceObserver",
    class {
      constructor(private cb: (l: { getEntries(): object[] }) => void) {}
      observe(o: { type: string }) {
        observers[o.type] = (es) => this.cb({ getEntries: () => es });
      }
    },
  );
  const sent: Record<string, { value: number; facts: Facts }> = {};
  trackVitals((name, value, _rating, facts) => (sent[name] = { value, facts }));
  return {
    sent,
    /** Deliver every kind of entry a page load produces. */
    load(paintAt: number) {
      observers.paint?.([{ name: "first-contentful-paint", startTime: paintAt }]);
      observers["largest-contentful-paint"]?.([{ startTime: paintAt + 100 }]);
      observers["layout-shift"]?.([{ startTime: 50, value: 0.2, hadRecentInput: false, sources: [] }]);
      observers.event?.([{ name: "click", interactionId: 1, startTime: 50, processingStart: 60, processingEnd: 200, duration: 300 }]);
    },
    unload: () => on.pagehide?.forEach((f) => f({ timeStamp: 0 })),
  };
}

test("a page opened in a background tab reports no FCP or LCP, the rest still goes", () => {
  const p = page({ hidden: true });
  p.load(862_000);
  p.unload();
  assert.ok(!("FCP" in p.sent) && !("LCP" in p.sent), JSON.stringify(p.sent));
  for (const name of ["TTFB", "CLS", "INP"]) assert.ok(name in p.sent, name);

  // The same load in a shown tab reports both.
  const shown = page({ hidden: false });
  shown.load(900);
  shown.unload();
  assert.ok("FCP" in shown.sent && "LCP" in shown.sent);
});

test("a prerendered page counts from its activation", () => {
  const plain = page({ hidden: false, nav: { responseStart: 1500 } });
  plain.load(1800);
  plain.unload();
  const pre = page({ hidden: false, nav: { responseStart: 1500, activationStart: 1000 } });
  pre.load(1800);
  pre.unload();
  for (const name of ["FCP", "LCP", "TTFB"]) assert.ok(pre.sent[name]!.value < plain.sent[name]!.value, name);
  // LCP's parts still add up to LCP.
  const parts = ["$ttfb", "$load_delay", "$load_time", "$render_delay"].reduce((n, k) => n + Number(pre.sent.LCP!.facts[k]), 0);
  assert.equal(parts, pre.sent.LCP!.value);
});
