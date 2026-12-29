// What is said of a page once the visitor has left it, in an app whose
// router draws the next one without a page load.
import assert from "node:assert/strict";
import { test } from "node:test";

import { CONFIG, type FakeElement, type Page, el, open } from "./page";

const AUTO = { ...CONFIG, autocapture: true };
const size = (e: FakeElement, scrollHeight: number, clientHeight = 600, scrollTop = 0) => Object.assign(e, { scrollHeight, clientHeight, scrollTop });
const push = (url: string) => (globalThis as unknown as { history: History }).history.pushState(null, "", url);
const later = () => new Promise((r) => setTimeout(r, 5));
const depths = async (p: Page) => (await p.events("$scroll")).map((e) => [e.properties.$pathname, e.properties.$depth]);

test("the depth of a page is measured before the next one is drawn", async () => {
  const p = await open({ url: "https://app.example.com/article" });
  p.sdk.init(AUTO);
  size(p.root, 6600, 600, 600);
  p.fire("scroll");
  push("/short");
  // The app draws a page that fits the window.
  size(p.root, 600);
  await later();
  push("/next");
  size(p.root, 6600);
  await later();
  assert.deepEqual(await depths(p), [
    ["/article", 10],
    ["/short", 100],
  ]);
  p.sdk.shutdown();
});

test("in a fixed layout, the part that scrolls is measured", async () => {
  const p = await open({ url: "https://app.example.com/board" });
  const main = size(el("main", { scrolls: "" }, el("p")), 2600);
  const paragraph = size(main.children[0] as FakeElement, 2600, 2600);
  p.root.children = [main];
  main.parentNode = p.root;
  (p.window.document as { elementFromPoint: unknown }).elementFromPoint = () => paragraph;
  p.sdk.init(AUTO);
  // Never scrolled: only the top was seen.
  push("/list");
  await later();
  main.scrollTop = 1000;
  p.fire("scroll", main);
  main.scrollTop = 0;
  push("/end");
  await later();
  assert.deepEqual(await depths(p), [
    ["/board", 0],
    ["/list", 50],
  ]);
  p.sdk.shutdown();
});

test("an address that changes on the same page costs no measure of the page", async () => {
  const p = await open({ url: "https://app.example.com/map" });
  p.sdk.init(AUTO);
  let measured = 0;
  Object.defineProperty(p.root, "scrollHeight", { get: () => (measured++, 600) });
  for (let i = 0; i < 20; i++) push(`/map?zoom=${i}`);
  await later();
  assert.equal(measured, 0);
  push("/list");
  assert.ok(measured > 0);
  await later();
  assert.deepEqual(await depths(p), [["/map", 100]]);
  p.sdk.shutdown();
});

test("a page that cannot say what is shown at a point still navigates", async () => {
  const p = await open({ url: "https://app.example.com/a" });
  delete (p.window.document as { elementFromPoint?: unknown }).elementFromPoint;
  p.sdk.init(AUTO);
  push("/b");
  await later();
  assert.deepEqual(
    (await p.events("$pageview")).map((e) => e.properties.$pathname),
    ["/a", "/b"],
  );
  p.sdk.shutdown();
});

test("a vital is about the page that was loaded", async () => {
  const p = await open({ url: "https://app.example.com/home" });
  p.window.PerformanceObserver = class {
    observe() {}
  };
  Object.defineProperty(performance, "getEntriesByType", { value: () => [{ responseStart: 900 }], configurable: true });
  p.sdk.init(AUTO);
  push("/settings");
  await later();
  p.fire("pagehide");
  await later();
  const vitals = await p.events("$vital");
  assert.ok(vitals.length > 0);
  for (const v of vitals) assert.equal(v.properties.$pathname, "/home");
  p.sdk.shutdown();
});
