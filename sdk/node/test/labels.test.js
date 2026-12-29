// The label an app gives its requests (#1239, D-321): it splits the numbers
// of a route and never adds to them.
import { test } from "node:test";
import assert from "node:assert/strict";
import { EventEmitter } from "node:events";
import { OpenLens } from "../src/index.js";
import { MAX_LABELS, isLabel } from "../src/labels.js";

function client() {
  const got = [];
  const told = [];
  const fetch = async (_url, init) => {
    got.push(...JSON.parse(init.body).batch);
    return new Response(`{"accepted":1}`);
  };
  const ol = new OpenLens({ host: "http://x", key: "k", flushInterval: 60000, fetch, onError: (e) => told.push(e.message) });
  /** The requests of each label sent, "" without one. */
  const counts = async () => {
    await ol.shutdown();
    const all = {};
    for (const { event, properties: p } of got) {
      if (event !== "$request_stats") continue;
      assert.equal(p.bucket_counts.reduce((a, b) => a + b, 0), p.count);
      const label = p.$request_label ?? "";
      all[label] = (all[label] ?? 0) + p.count;
    }
    return all;
  };
  return { ol, got, told, counts };
}

function request(ol, opts, { url = "/mcp", headers = {}, end = "finish" } = {}) {
  const res = Object.assign(new EventEmitter(), { statusCode: 200, headersSent: false, locals: {} });
  const req = { method: "POST", url, originalUrl: url, params: {}, headers, route: { path: url } };
  ol.express(opts)(req, res, () => {
    res.locals.tool = headers.tool; // known once the request is handled
  });
  res.headersSent = end === "finish";
  if (end === "finish") res.emit("finish");
  res.emit("close");
}

test("a label is read when the response ends, and splits the route without a request more", async () => {
  const { ol, got, told, counts } = client();
  const label = (req, res) => (res.locals.tool ? `mcp:${res.locals.tool}` : req.headers.authorization ? "token" : undefined);
  for (const headers of [{ tool: "list_tasks" }, { tool: "list_tasks" }, { tool: "add-task" }, { authorization: "x" }, {}]) {
    request(ol, { label }, { headers });
  }
  request(ol, { label }, { headers: { tool: "slow" }, end: "gave up" });
  ol.recordRequest({ method: "POST", route: "/mcp", status: 200, ms: 5, label: "web" });
  assert.deepEqual(await counts(), { "mcp:list_tasks": 2, "mcp:add-task": 1, token: 1, "": 1, "mcp:slow": 1, web: 1 });
  assert.ok(got.filter((e) => e.event === "$request_stats").every((e) => e.properties["http.route"] === "/mcp"));
  assert.deepEqual(told, []);
});

test("without a label nothing changes in what is sent", async () => {
  const { ol, got, counts } = client();
  for (const label of [undefined, "not a function", () => undefined, () => null, () => "", () => { throw new Error("app"); }]) request(ol, { label });
  assert.deepEqual(await counts(), { "": 6 });
  assert.ok(got.every((e) => !("$request_label" in e.properties)));
});

test("a label that may name somebody or hold a secret counts as (other), and is told once without its text", async () => {
  const { ol, got, told, counts } = client();
  const bad = [
    `jane${String.fromCharCode(64)}example.com`, "Jane Doe", "user:42", "42", "org/7f3b8c1e-0d4a-4c55-9d1e-2b7a1c9e0f11", "4bf92f3577b34da6a3ce929d0e0e4736",
    `ghp_${"4bQx".repeat(9)}`, "x".repeat(65), "a\nb", "é", { toString: () => "a b" },
  ];
  for (const label of bad) request(ol, { label: () => label });
  assert.deepEqual(await counts(), { "(other)": bad.length });
  assert.equal(told.length, 1);
  assert.ok(!bad.some((label) => told[0].includes(String(label)) || JSON.stringify(got).includes(JSON.stringify(String(label)))));
  for (const good of ["token", "web", "mcp:list_tasks", "v2", "partner/acme", "GraphQL.Query", "a".repeat(64)]) assert.ok(isLabel(good), good);
});

test("past the labels of a window the others count together, and every request counts", async () => {
  const { ol, counts } = client();
  for (let i = 0; i < 80; i++) request(ol, { label: () => `tool:t${i}` });
  request(ol, { label: () => "tool:t0" });
  const all = await counts();
  assert.equal(Object.keys(all).length, MAX_LABELS + 1);
  assert.equal(all["tool:t0"], 2, "one of them is still known");
  assert.equal(Object.values(all).reduce((a, b) => a + b, 0), 81);
});

test("labels never cost a request its place: past the bound it counts without its label", async () => {
  const { ol, counts } = client();
  for (let r = 0; r < 20; r++) for (let i = 0; i < 40; i++) request(ol, { label: () => `t${i}` }, { url: `/r${r}` });
  const all = await counts();
  assert.ok(all[""] > 0);
  assert.equal(Object.values(all).reduce((a, b) => a + b, 0), 800);
});
