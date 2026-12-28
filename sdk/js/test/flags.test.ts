// The stored flags when `/flags` fails (#1186), under `node --test`: an
// answer that is not a success never replaces what the browser knew.
import assert from "node:assert/strict";
import { test } from "node:test";

import { identify, init, isEnabled, shutdown, variant } from "../src/index";

test("an error on /flags keeps the stored flags and variants, an answer replaces them", async () => {
  const kept = new Map([
    ["openlens_pk_t_flags", '["checkout"]'],
    ["openlens_pk_t_variants", '{"checkout":"short"}'],
  ]);
  let answer = () => new Response('{"error":"the flags could not be read now, try again"}', { status: 503 });
  let asked = 0;
  const fetch = async (url: string) => {
    if (!String(url).includes("/flags?")) return new Response("{}");
    asked += 1;
    return answer();
  };
  const page: Record<string, unknown> = {
    fetch,
    location: new URL("https://app.example.com/"),
    document: { addEventListener() {}, visibilityState: "visible", referrer: "", title: "" },
    navigator: { userAgent: "Mozilla/5.0", language: "en" },
    localStorage: {
      getItem: (k: string) => kept.get(k) ?? null,
      setItem: (k: string, v: string) => void kept.set(k, v),
      removeItem: (k: string) => void kept.delete(k),
    },
    addEventListener() {},
  };
  page.window = page;
  for (const [k, value] of Object.entries(page)) {
    Object.defineProperty(globalThis, k, { value, configurable: true, writable: true });
  }
  const settled = () => new Promise((r) => setTimeout(r, 20));

  init({ host: "https://lens.example.com", key: "pk_t", release: "v1", autocapture: false, replay: false });
  await settled();
  assert.equal(asked, 1);
  assert.equal(isEnabled("checkout"), true);
  assert.equal(variant("checkout"), "short");
  assert.equal(kept.get("openlens_pk_t_flags"), '["checkout"]');
  assert.equal(kept.get("openlens_pk_t_variants"), '{"checkout":"short"}');

  answer = () => new Response('{"flags":[],"variants":{}}');
  identify("u1");
  await settled();
  assert.equal(asked, 2);
  assert.equal(isEnabled("checkout"), false);
  shutdown();
});
