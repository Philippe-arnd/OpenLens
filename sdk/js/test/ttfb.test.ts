// TTFB's parts, the network facts and how a request failed (#958), under
// `node --test`.
import assert from "node:assert/strict";
import { test } from "node:test";

import { failFacts, netFacts, ttfbParts, type NavTimes } from "../src/attribution";

const nav: NavTimes = {
  type: "navigate",
  domainLookupStart: 10,
  domainLookupEnd: 60,
  connectStart: 60,
  connectEnd: 400,
  secureConnectionStart: 200,
  requestStart: 400,
  responseStart: 430,
};

test("a navigation's timings give each part of the first byte", () => {
  const p = ttfbParts(nav);
  assert.deepEqual(p, { $wait: 10, $dns: 50, $connect: 340, $tls: 200, $server: 30, $nav_type: "navigate" });
  // The parts cover the whole wait for the first byte here.
  assert.equal(Number(p.$wait) + Number(p.$dns) + Number(p.$connect) + Number(p.$server), nav.responseStart);
  // A reused or plain-http connection has no TLS part.
  assert.ok(!("$tls" in ttfbParts({ ...nav, secureConnectionStart: 0 })));
});

test("a prerendered page counts from its activation", () => {
  const plain = ttfbParts(nav);
  const pre = ttfbParts({ ...nav, activationStart: 300 });
  assert.equal(pre.$nav_type, "prerender");
  assert.ok(Number(pre.$wait) < Number(plain.$wait) || Number(pre.$connect) < Number(plain.$connect));
  for (const k of ["$wait", "$dns", "$connect", "$server"]) assert.ok(Number(pre[k]) >= 0, k);
  // Fetched before activation: nothing left of its parts but what came after.
  const before = ttfbParts({ ...nav, activationStart: 1000 });
  assert.equal(Number(before.$wait) + Number(before.$dns) + Number(before.$connect) + Number(before.$server), 0);
});

test("a request that fails while the page is hidden, or aborted, says so", () => {
  const start = { t: 1000, h: 0 };
  const plain = failFacts(start, { t: 24_000, h: 0 }, new TypeError("Failed to fetch"));
  assert.deepEqual([plain.$hidden, plain.$aborted], [false, false]);
  assert.ok(plain.$ms > 0);
  assert.equal(failFacts(start, { t: 2000, h: 0, hidden: true }).$hidden, true, "hidden at the failure");
  assert.equal(failFacts(start, { t: 2000, h: 1 }).$hidden, true, "hidden during the request, shown again");
  assert.equal(failFacts(start, { t: 2000, h: 0 }, { name: "AbortError" }).$aborted, true);
});

test("the network is sent only as far as the browser tells it", () => {
  assert.deepEqual(netFacts({ onLine: true }), { $online: true });
  const c = netFacts({ onLine: false, connection: { effectiveType: "3g", rtt: 450 } });
  assert.deepEqual(c, { $network: "3g", $rtt: 450, $online: false });
  assert.ok(!("$network" in netFacts({ connection: { effectiveType: "<script>" } })));
});
