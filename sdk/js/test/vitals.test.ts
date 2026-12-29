// What `trackVitals` reports for one page load (#956), under `node --test`
// with the browser globals it reads replaced by a small fake page.
import assert from "node:assert/strict";
import { test } from "node:test";

import { trackVitals, type Facts } from "../src/vitals";

type Listener = (e: { timeStamp: number }) => void;

/** A fake page: `hidden` at load or not, with this navigation entry, in a
 * browser that measures `types`. */
function page(opts: { hidden: boolean; nav?: Record<string, number>; types?: string[] }) {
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
      static supportedEntryTypes = opts.types ?? ["layout-shift", "event", "first-input"];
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
    /** Deliver entries of one kind. */
    entries: (type: string, es: object[]) => observers[type]?.(es.map((e) => ({ entryType: type, ...e }))),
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

const painted = [{ name: "first-contentful-paint", startTime: 900 }];

test("a page where nothing moves reports a layout shift of 0, where the browser can tell", () => {
  const still = page({ hidden: false });
  still.entries("paint", painted);
  still.unload();
  assert.equal(still.sent.CLS?.value, 0);

  // A shift that came before the paint entry is not lost.
  const moved = page({ hidden: false });
  moved.entries("layout-shift", [{ startTime: 50, value: 0.2, hadRecentInput: false, sources: [] }]);
  moved.entries("paint", painted);
  moved.unload();
  assert.ok(moved.sent.CLS!.value > 0);

  // Not measured is not 0: another browser, a page never drawn.
  const other = page({ hidden: false, types: ["event", "first-input"] });
  other.entries("paint", painted);
  other.unload();
  assert.ok("FCP" in other.sent && !("CLS" in other.sent));
  const unseen = page({ hidden: true });
  unseen.unload();
  assert.ok(!("CLS" in unseen.sent));
});

test("a visit where every interaction is fast reports the first one", () => {
  const first = { name: "pointerdown", startTime: 1000, processingStart: 1001, processingEnd: 1003, duration: 16, interactionId: 0 };
  const fast = page({ hidden: false });
  fast.entries("first-input", [first]);
  fast.unload();
  assert.equal(fast.sent.INP?.value, first.duration);

  // A slower one, whichever comes first, is the visit's.
  const slow = { ...first, name: "click", duration: 300, interactionId: 7 };
  for (const order of [["first-input", "event"], ["event", "first-input"]]) {
    const p = page({ hidden: false });
    for (const type of order) p.entries(type, [type === "event" ? slow : first]);
    p.unload();
    assert.equal(p.sent.INP?.value, slow.duration, order.join());
  }

  // A browser without interaction ids cannot say which one is slowest.
  const { interactionId: _, ...plain } = first;
  const old = page({ hidden: false });
  old.entries("first-input", [plain]);
  old.unload();
  assert.ok(!("INP" in old.sent));
  // And a visit without any interaction has none.
  const read = page({ hidden: false });
  read.entries("paint", painted);
  read.unload();
  assert.ok(!("INP" in read.sent));
});
