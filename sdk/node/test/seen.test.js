// The trace filter (#959, D-157): the same algorithm as the server and
// every other SDK (the shared vector), saturation, and one `$trace_filter`
// per closed 10-minute window beside the route stats.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { OpenLens } from "../src/index.js";
import { FILTER_CAPACITY, FILTER_WINDOW_MS, TraceFilter, fnv1a32, positions } from "../src/seen.js";

const VECTOR = JSON.parse(readFileSync(new URL("../../trace-filter-vector.json", import.meta.url), "utf8"));

test("the filter matches the shared test vector", () => {
  for (const { input, value } of VECTOR.fnv1a32) assert.equal(fnv1a32(input), value, input);
  const f = new TraceFilter(0);
  for (const { trace_id, positions: want } of VECTOR.ids) {
    assert.deepEqual(positions(trace_id), want, trace_id);
    f.add(trace_id);
  }
  const nonzero = [];
  f.bits.forEach((v, i) => v && nonzero.push([i, v]));
  assert.deepEqual(nonzero, VECTOR.filter_nonzero_bytes);
  for (const { trace_id } of VECTOR.ids) assert.ok(f.has(trace_id), trace_id);
  for (const id of VECTOR.absent) assert.ok(!f.has(id), id);
  // The bytes travel as standard base64.
  assert.equal(Buffer.from(f.props().bits, "base64").length, VECTOR.bits / 8);
});

test("past its capacity a filter is saturated and holds no more ids", () => {
  const f = new TraceFilter(0);
  const id = (i) => i.toString(16).padStart(32, "0");
  for (let i = 1; i <= FILTER_CAPACITY; i++) f.add(id(i));
  assert.equal(f.saturated, false);
  const before = Buffer.from(f.bits);
  f.add("abcdef0123456789abcdef0123456789");
  assert.equal(f.saturated, true);
  assert.equal(f.n, FILTER_CAPACITY);
  assert.ok(before.equals(Buffer.from(f.bits)), "no bit set past the capacity");
});

test("received trace ids are sent as one filter per closed window", async () => {
  const got = [];
  const fetch = async (_url, init) => {
    got.push(...JSON.parse(init.body).batch);
    return { ok: true, status: 200, headers: new Headers() };
  };
  const ol = new OpenLens({ host: "http://x", key: "k", flushInterval: 60000, fetch });
  const traced = "4bf92f3577b34da6a3ce929d0e0e4736";
  ol.recordRequest({ method: "PUT", route: "/api/tasks/:id", status: 200, ms: 40, traceId: traced });
  ol.recordRequest({ method: "GET", route: "/api/tasks", status: 200, ms: 5, traceId: "not-a-trace" });
  // A health check is not a received app request (D-110).
  ol.recordRequest({ method: "GET", route: "/health", status: 200, ms: 1, traceId: VECTOR.ids[1].trace_id });
  await ol.shutdown();
  const filters = got.filter((e) => e.event === "$trace_filter");
  assert.equal(filters.length, 1);
  const [e] = filters;
  assert.equal(e.distinct_id, "$server");
  assert.equal(Date.parse(e.timestamp) % FILTER_WINDOW_MS, 0, "stamped with its window's start");
  assert.equal(e.properties.$window_s, FILTER_WINDOW_MS / 1000);
  assert.equal(e.properties.$filter, VECTOR.algorithm);
  assert.equal(e.properties.n, 1, "only the valid trace id went in");
  assert.equal(e.properties.saturated, false);
  const f = new TraceFilter(0);
  f.bits = new Uint8Array(Buffer.from(e.properties.bits, "base64"));
  assert.ok(f.has(traced));
  assert.ok(!f.has(VECTOR.ids[1].trace_id), "the health check's trace is not in");
  // Nothing of the request but its trace id: no route, user or session.
  assert.ok(!JSON.stringify(e.properties).includes("/api/tasks"));
});

test("express() notes a request on arrival, once, even if it never finishes", async () => {
  const got = [];
  const fetch = async (_url, init) => {
    got.push(...JSON.parse(init.body).batch);
    return { ok: true, status: 200, headers: new Headers() };
  };
  const ol = new OpenLens({ host: "http://x", key: "k", flushInterval: 60000, fetch });
  const mw = ol.express();
  const hit = (trace, ua) => {
    const h = {};
    const res = { statusCode: 200, on: (ev, f) => (h[ev] = f), getHeader: () => "application/json" };
    const headers = { traceparent: `00-${trace}-00f067aa0ba902b7-01` };
    if (ua) headers["user-agent"] = ua;
    mw({ method: "PUT", route: { path: "/api/tasks/:id" }, headers }, res, () => {});
    return h;
  };
  const hung = VECTOR.ids[0].trace_id;
  const done = VECTOR.ids[2].trace_id;
  hit(hung); // the app never answers it: no `finish`
  hit(done).finish();
  hit(VECTOR.ids[4].trace_id, "kube-probe/1.29").finish();
  await ol.shutdown();
  const sent = got.filter((x) => x.event === "$trace_filter");
  assert.ok(sent.length > 0, "a filter was sent");
  const n = sent.reduce((sum, x) => sum + x.properties.n, 0);
  assert.equal(n, 2, "noted once each, the probe not at all");
  const has = (id) =>
    sent.some((x) => {
      const f = new TraceFilter(0);
      f.bits = new Uint8Array(Buffer.from(x.properties.bits, "base64"));
      return f.has(id);
    });
  assert.ok(has(hung), "a request that never finished was still received");
  assert.ok(has(done));
  assert.ok(!has(VECTOR.ids[4].trace_id));
});
