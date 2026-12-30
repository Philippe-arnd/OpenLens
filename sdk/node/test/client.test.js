import { test } from "node:test";
import assert from "node:assert/strict";
import http from "node:http";
import { inspect } from "node:util";
import { OpenLens, detectRelease, requestContext, BOUNDS_S, isHealthRoute, isMonitorAgent } from "../src/index.js";

function server(handler) {
  return new Promise((resolve) => {
    const s = http.createServer(handler).listen(0, () => resolve(s));
  });
}

test("batches events with key, release and role, and checks flags", async () => {
  const got = [];
  const s = await server((req, res) => {
    let body = "";
    req.on("data", (c) => (body += c));
    req.on("end", () => {
      if (req.url.startsWith("/capture")) {
        got.push({ key: req.headers["x-openlens-key"], body: JSON.parse(body) });
        res.end('{"accepted":3}');
      } else if (req.url.startsWith("/flags")) {
        const u = new URL(req.url, "http://x");
        const flags = u.searchParams.get("role") === "admin" ? ["beta"] : [];
        if (u.searchParams.get("plan") === "pro" && u.searchParams.get("p.seats") === "12") flags.push("pro-only");
        res.end(JSON.stringify({ flags }));
      }
    });
  });
  const ol = new OpenLens({ host: `http://localhost:${s.address().port}/`, key: "pk_t", release: "v9", flushInterval: 60000 });
  ol.identify("u1", { role: "admin", seats: 12, display_name: "Lena Fischer" });
  ol.capture("u1", "invoice_sent", { amount_bucket: "100-500" });
  ol.feature("u1", "export");
  await ol.shutdown();
  assert.equal(got.length, 1);
  assert.equal(got[0].key, "pk_t");
  const evs = got[0].body.batch;
  assert.deepEqual(evs.map((e) => e.event), ["$identify", "invoice_sent", "$feature"]);
  assert.equal(evs[0].properties.$role, "admin");
  assert.equal(evs[0].properties.$seats, 12);
  assert.equal(evs[0].properties.$display_name, "Lena Fischer");
  assert.equal(evs[1].properties.$release, "v9");
  assert.equal(evs[2].properties.$feature, "export");
  assert.equal(await ol.isEnabled("beta", "u1", { role: "admin" }), true);
  assert.equal(await ol.isEnabled("beta", "u2", { role: "member" }), false);
  assert.equal(await ol.isEnabled("pro-only", "u1", { plan: "pro", properties: { Seats: 12 } }), true);
  assert.equal(await ol.isEnabled("pro-only", "u1", { plan: "free", properties: { seats: 12 } }), false);
  s.close();
});

test("a flag that cannot be checked is off, and reported", async () => {
  const s = await server((_, res) => {
    res.statusCode = 503;
    res.end('{"error":"the flags could not be read now, try again"}');
  });
  const errors = [];
  const ol = new OpenLens({ host: `http://localhost:${s.address().port}`, key: "pk_t", onError: (e) => errors.push(e), flushInterval: 60000 });
  assert.equal(await ol.isEnabled("beta", "u1"), false);
  assert.match(String(errors[0]), /503/);
  await ol.shutdown();
  s.close();
});

test("never throws when the server is down", async () => {
  const errors = [];
  const ol = new OpenLens({ host: "http://127.0.0.1:9", key: "pk_t", onError: (e) => errors.push(e), flushInterval: 60000 });
  ol.capture("u1", "x");
  await ol.shutdown();
  assert.equal(await ol.isEnabled("beta", "u1"), false);
  assert.ok(errors.length >= 1);
});

test("release defaults to the host's commit, shortened, and an explicit one wins", () => {
  const sha = "0123456789ABCDEF0123456789abcdef01234567";
  const short = sha.slice(0, 12).toLowerCase();
  assert.equal(detectRelease({ GITHUB_SHA: sha }), short);
  assert.equal(detectRelease({ RENDER_GIT_COMMIT: "abc", GITHUB_SHA: sha, npm_package_version: "1.2.3" }), short, "earlier variable first");
  assert.equal(detectRelease({ SOURCE_COMMIT: "", npm_package_version: "1.2.3" }), "1.2.3");
  assert.equal(detectRelease({}), undefined);
  const saved = process.env.SOURCE_COMMIT;
  process.env.SOURCE_COMMIT = sha;
  try {
    const auto = new OpenLens({ host: "http://x", key: "k", flushInterval: 60000 });
    const explicit = new OpenLens({ host: "http://x", key: "k", release: "v2", flushInterval: 60000 });
    clearInterval(auto.timer);
    clearInterval(explicit.timer);
    assert.equal(auto.release, short);
    assert.equal(explicit.release, "v2");
  } finally {
    if (saved === undefined) delete process.env.SOURCE_COMMIT;
    else process.env.SOURCE_COMMIT = saved;
  }
});

function collector() {
  const got = [];
  return server((req, res) => {
    let body = "";
    req.on("data", (c) => (body += c));
    req.on("end", () => {
      if (req.url.startsWith("/capture")) got.push(...JSON.parse(body).batch);
      res.end('{"accepted":1}');
    });
  }).then((s) => ({ s, got, host: `http://localhost:${s.address().port}` }));
}

test("a server exception is a $error of kind server, grouped by the app's own frame", async () => {
  const { s, got, host } = await collector();
  const ol = new OpenLens({ host, key: "k", flushInterval: 60000 });
  const err = new TypeError("boom 42");
  err.stack = "TypeError: boom 42\n    at x (node:internal/foo:1:2)\n    at y (/app/node_modules/lib/i.js:3:4)\n    at handler (/app/dist/routes/entries.js:12:5)";
  ol.captureException(err, { sessionId: "s1", traceId: "a".repeat(32), route: "/api/entries/:id" });
  ol.captureException(err); // the same object is reported once
  for (let i = 0; i < 10; i++) ol.captureException(new Error("same"));
  await ol.shutdown();
  s.close();
  const errs = got.filter((e) => e.event === "$error");
  const boom = errs.filter((e) => e.properties.$message.includes("boom"));
  assert.equal(boom.length, 1);
  assert.equal(boom[0].properties.$kind, "server");
  assert.equal(boom[0].properties.$source, "/app/dist/routes/entries.js:12:5");
  assert.equal(boom[0].session_id, "s1");
  assert.equal(boom[0].distinct_id, "$server");
  assert.ok(errs.filter((e) => e.properties.$message === "Error: same").length < 10, "the same message is damped");
});

test("requests are an OpenTelemetry http.server.request.duration histogram per route and status code", async () => {
  const { s, got, host } = await collector();
  const ol = new OpenLens({ host, key: "k", flushInterval: 60000 });
  for (let i = 0; i < 50; i++) ol.recordRequest({ method: "get", route: "/api/entries/:id", status: 200, ms: i });
  ol.recordRequest({ method: "GET", route: "/api/entries/:id", status: 503, ms: 9000 });
  ol.recordRequest({ method: "POST", route: "/api/login", status: 500, ms: 3 });
  await ol.shutdown();
  s.close();
  const stats = got.filter((e) => e.event === "$request_stats");
  assert.ok(stats.length < 51, "aggregated");
  const by = (code) => stats.find((e) => e.properties["http.route"] === "/api/entries/:id" && e.properties["http.response.status_code"] === code);
  const ok = by(200);
  const bad = by(503);
  assert.equal(ok.properties.$metric, "http.server.request.duration");
  assert.equal(ok.properties.$unit, "s");
  assert.equal(ok.properties["http.request.method"], "GET");
  assert.equal(ok.properties.count, 50);
  assert.equal(ok.properties.bucket_counts.length, BOUNDS_S.length + 1);
  assert.equal(ok.properties.bucket_counts.reduce((a, b) => a + b, 0), 50);
  assert.ok(ok.properties.max < 1, "seconds, not milliseconds");
  assert.ok(bad.properties.max > ok.properties.max);
  assert.ok(stats.every((e) => e.distinct_id === "$server"));
});

test("health checks are not route stats (#726): nothing is sent for them, a real route still is", async () => {
  const { s, got, host } = await collector();
  const ol = new OpenLens({ host, key: "k", flushInterval: 60000 });
  for (const route of ["/health", "/api/health/", "/HEALTHZ", "/health/live", "/readyz", "/ping"]) {
    ol.recordRequest({ method: "HEAD", route, status: 200, ms: 1 });
    ol.recordRequest({ method: "GET", route, status: 503, ms: 1 });
  }
  ol.recordRequest({ method: "GET", route: "/api/items", status: 200, ms: 4 });
  ol.recordRequest({ method: "GET", route: "/healthy", status: 200, ms: 4 });
  await ol.shutdown();
  s.close();
  const routes = got.filter((e) => e.event === "$request_stats").map((e) => e.properties["http.route"]);
  assert.ok(routes.includes("/api/items") && routes.includes("/healthy"), "real routes are kept");
  assert.ok(!routes.some((r) => isHealthRoute(r)), `no health route sent: ${routes}`);
});

test("monitors' probes are not route stats whatever their path, their errors still are captured (#861)", async () => {
  const { s, got, host } = await collector();
  const ol = new OpenLens({ host, key: "k", flushInterval: 60000 });
  const mw = ol.express();
  const hit = (ua, req = {}) => {
    const h = {};
    const res = { statusCode: 200, on: (ev, f) => (h[ev] = f), getHeader: () => "text/html" };
    const r = { method: "GET", route: { path: "/" }, headers: ua ? { "user-agent": ua } : {}, ...req };
    mw(r, res, () => {});
    h.finish();
    return r;
  };
  for (const ua of ["OpenLens uptime probe", "Uptime-Kuma/2.0.0", "kube-probe/1.29", "uptimerobot/2.0"]) hit(ua);
  const probe = hit("OpenLens uptime probe", { route: { path: "/api/items" } });
  ol.expressErrors()(new Error("db down"), probe, { statusCode: 500 }, () => {});
  hit("Mozilla/5.0 (X11; Linux x86_64)");
  await ol.shutdown();
  s.close();
  const stats = got.filter((e) => e.event === "$request_stats");
  assert.equal(stats.length, 1, `only the browser's request: ${stats.map((e) => e.properties["http.route"])}`);
  assert.equal(stats[0].properties.count, 1);
  assert.ok(got.some((e) => e.event === "$error"), "a probe's error is still captured");
  assert.ok(!JSON.stringify(got).includes("Uptime-Kuma") && !JSON.stringify(got).includes("Mozilla"), "the user agent is never sent");
  assert.ok(isMonitorAgent("ELB-HealthChecker/2.0") && !isMonitorAgent("Mozilla/5.0") && !isMonitorAgent(undefined));
});

test("a file served by express.static is (static), a 404 with no route stays (unmatched), and `route` still wins (#861)", async () => {
  const { s, got, host } = await collector();
  const ol = new OpenLens({ host, key: "k", flushInterval: 60000 });
  const hit = (mw, method, status, type) => {
    const h = {};
    const res = { statusCode: status, on: (ev, f) => (h[ev] = f), getHeader: (n) => (n === "content-type" ? type : undefined) };
    mw({ method, originalUrl: "/app.js", headers: {} }, res, () => {});
    h.finish();
  };
  const plain = ol.express();
  hit(plain, "GET", 200, "text/javascript");
  hit(plain, "HEAD", 304, undefined);
  hit(plain, "GET", 404, "text/html");
  hit(plain, "POST", 200, "application/json");
  hit(ol.express({ route: () => "/assets/*" }), "GET", 200, "text/javascript");
  await ol.shutdown();
  s.close();
  const keys = got
    .filter((e) => e.event === "$request_stats")
    .map((e) => `${e.properties["http.request.method"]} ${e.properties["http.route"]} ${e.properties["http.response.status_code"]}`);
  for (const k of ["GET (static) 200", "HEAD (static) 304", "GET (unmatched) 404", "POST (unmatched) 200", "GET /assets/* 200"]) {
    assert.ok(keys.includes(k), `${k} in ${keys}`);
  }
});

test("the Express middleware records the route template and reads, never writes, trace context", async () => {
  const { s, got, host } = await collector();
  const ol = new OpenLens({ host, key: "k", flushInterval: 60000 });
  const mw = ol.express({ user: () => "u7" });
  const handlers = {};
  const headers = { traceparent: `00-${"b".repeat(32)}-${"c".repeat(16)}-01`, "x-openlens-session": "s9" };
  const res = { statusCode: 500, on: (ev, f) => (handlers[ev] = f) };
  const req = { method: "POST", baseUrl: "/api", route: { path: "/entries/:id" }, headers };
  mw(req, res, () => {});
  assert.equal(req.openlens.traceId, "b".repeat(32));
  assert.equal(req.openlens.sessionId, "s9");
  assert.equal(headers.traceparent, `00-${"b".repeat(32)}-${"c".repeat(16)}-01`, "untouched");
  ol.expressErrors()(new TypeError("db down"), req, res, () => {});
  handlers.finish();
  // A raw URL never becomes a route.
  const req2 = { method: "GET", originalUrl: "/users/123", headers: {} };
  const h2 = {};
  ol.express()(req2, { statusCode: 404, on: (ev, f) => (h2[ev] = f) }, () => {});
  h2.finish();
  await ol.shutdown();
  s.close();
  const err = got.find((e) => e.event === "$error");
  assert.equal(err.distinct_id, "u7");
  assert.equal(err.session_id, "s9");
  assert.equal(err.properties.trace_id, "b".repeat(32));
  assert.equal(err.properties["exception.type"], "TypeError");
  assert.equal(err.properties["http.route"], "/api/entries/:id");
  const routes = got.filter((e) => e.event === "$request_stats").map((e) => e.properties["http.route"]);
  assert.ok(routes.includes("/api/entries/:id") && routes.includes("(unmatched)"));
  assert.ok(!routes.some((r) => r.includes("123")));
});

test("RegExp routes get a readable template, other RegExps never their source, and `route` names only what has none (#662)", async () => {
  const { s, got, host } = await collector();
  const ol = new OpenLens({ host, key: "k", flushInterval: 60000 });
  const named = [];
  const mw = ol.express({
    route: (req) => {
      named.push(req.originalUrl);
      return req.originalUrl.startsWith("/assets/") ? "/assets/*" : undefined;
    },
  });
  const hit = (req) => {
    const h = {};
    mw({ method: "GET", headers: {}, ...req }, { statusCode: 200, on: (ev, f) => (h[ev] = f) }, () => {});
    h.finish();
  };
  hit({ route: { path: /^\/api\/auth\/.*/ }, originalUrl: "/api/auth/get-session" });
  hit({ route: { path: /^\/auth(\/.*)?$/ }, originalUrl: "/auth" });
  hit({ route: { path: /^\/x\/.*/ }, baseUrl: "/v1", originalUrl: "/v1/x/9" });
  hit({ route: { path: /.*/ }, originalUrl: "/boards/123" });
  hit({ route: { path: /^\/users\/\d+$/ }, originalUrl: "/users/123" });
  hit({ route: { path: "/entries/:id" }, originalUrl: "/entries/5" });
  hit({ originalUrl: "/assets/app-9f3.js" });
  hit({ originalUrl: "/users/123" });
  await ol.shutdown();
  s.close();
  const routes = got.filter((e) => e.event === "$request_stats").map((e) => e.properties["http.route"]);
  for (const r of ["/api/auth/*", "/auth/*", "/v1/x/*", "/*", "(regex)", "/entries/:id", "/assets/*", "(unmatched)"]) {
    assert.ok(routes.includes(r), `${r} in ${routes}`);
  }
  assert.ok(!routes.some((r) => r.includes("\\d") || r.includes("123")), "no source, no id");
  assert.deepEqual(named, ["/assets/app-9f3.js", "/users/123"], "called only when no template was found");
});

test("exemplars: the slowest request and the first 5xx of each key are kept, never a user id", async () => {
  const { s, got, host } = await collector();
  const ol = new OpenLens({ host, key: "k", flushInterval: 60000 });
  const trace = (c) => c.repeat(32);
  let asked = 0;
  const user = (name) => () => {
    asked += 1;
    return name;
  };
  // A user (as a value or a callback) given anyway is ignored (D-089).
  const rec = (status, ms, sessionId, name) =>
    ol.recordRequest({ method: "GET", route: "/api/report", status, ms, traceId: trace("a"), sessionId, user: user(name), userId: name });
  rec(200, 40, "s-fast", "u1");
  rec(200, 1800, "s-slow", "u2");
  rec(200, 90, "s-mid", "u3");
  rec(503, 120, "s-first", "u4");
  rec(503, 3000, "s-slowest-5xx", "u5");
  rec(503, 50, "s-last", "u6");
  await ol.shutdown();
  s.close();
  const stats = got.filter((e) => e.event === "$request_stats");
  const by = (code) => stats.find((e) => e.properties["http.response.status_code"] === code).properties.exemplars;
  const ok = by(200);
  assert.equal(ok.length, 1, "below 500: the slowest only");
  assert.equal(ok[0].filtered_attributes["session.id"], "s-slow");
  assert.equal(ok[0].trace_id, trace("a"));
  assert.equal(ok[0].value, 1.8, "seconds");
  assert.ok(!Number.isNaN(Date.parse(ok[0].time)));
  const bad = by(503);
  assert.equal(bad.length, 2, "5xx: the slowest and the first");
  const sessions = bad.map((e) => e.filtered_attributes["session.id"]).sort();
  assert.deepEqual(sessions, ["s-first", "s-slowest-5xx"]);
  assert.equal(asked, 0, "the user callback is never called for an exemplar");
  for (const e of [...ok, ...bad]) {
    assert.deepEqual(Object.keys(e).sort().filter((k) => !["filtered_attributes", "time", "trace_id", "value"].includes(k)), []);
    assert.deepEqual(Object.keys(e.filtered_attributes), ["session.id"], "the session only, never the user");
  }
  const sent = JSON.stringify(stats);
  for (const name of ["u1", "u2", "u3", "u4", "u5", "u6"]) assert.ok(!sent.includes(`"${name}"`), "no user id is ever kept");
});

test("an exemplar never keeps a user id, request body, header, cookie or query string", async () => {
  const { s, got, host } = await collector();
  const ol = new OpenLens({ host, key: "k", flushInterval: 60000 });
  const secret = "s3cr3t-value";
  let asked = 0;
  const mw = ol.express({
    user: (req) => {
      asked += 1;
      return req.user.id;
    },
  });
  const handlers = {};
  const req = {
    method: "POST",
    baseUrl: "/api",
    route: { path: "/login" },
    url: `/api/login?token=${secret}`,
    originalUrl: `/api/login?token=${secret}`,
    query: { token: secret },
    body: { password: secret },
    cookies: { sid: secret },
    user: { id: "u7-user-id" },
    headers: {
      authorization: `Bearer ${secret}`,
      cookie: `sid=${secret}`,
      "x-api-key": secret,
      "x-openlens-session": "s9",
      traceparent: `00-${"b".repeat(32)}-${"c".repeat(16)}-01`,
    },
  };
  mw(req, { statusCode: 500, on: (ev, f) => (handlers[ev] = f) }, () => {});
  handlers.finish();
  await ol.shutdown();
  s.close();
  const stats = got.filter((e) => e.event === "$request_stats");
  assert.equal(stats.length, 1);
  const ex = stats[0].properties.exemplars;
  assert.ok(ex.length >= 1);
  assert.equal(ex[0].filtered_attributes["session.id"], "s9");
  assert.deepEqual(Object.keys(ex[0].filtered_attributes), ["session.id"]);
  assert.equal(asked, 0, "the user callback is not called for an exemplar");
  assert.ok(!JSON.stringify(stats).includes("u7-user-id"), "no user id");
  assert.equal(ex[0].trace_id, "b".repeat(32));
  assert.ok(!JSON.stringify(stats).includes(secret), "no body, header, cookie or query string");
});

test("the error of a person measured anonymously names nobody, and keeps its route and release (#1236)", async () => {
  const { s, got, host } = await collector();
  const ol = new OpenLens({ host, key: "k", release: "v7", flushInterval: 60000 });
  const mw = ol.express({ user: () => "u7" });
  const res = { statusCode: 500, on: () => {} };
  const fails = (name, session) => {
    const req = { method: "POST", baseUrl: "/api", route: { path: `/${name}/:id` }, headers: { "x-openlens-session": session } };
    mw(req, res, () => {});
    ol.expressErrors()(new Error(name), req, res, () => {});
  };
  fails("anonymous", "$anonymous");
  fails("detailed", "s9");
  await ol.shutdown();
  s.close();
  const of = (name) => got.find((e) => e.event === "$error" && e.properties.$message === `Error: ${name}`);
  const { distinct_id, session_id, properties } = of("anonymous");
  assert.deepEqual([distinct_id, session_id], ["$server", undefined]);
  assert.deepEqual([properties["http.route"], properties.$release], ["/api/anonymous/:id", "v7"]);
  assert.ok(!JSON.stringify(of("anonymous")).includes("u7"));
  assert.equal(of("detailed").distinct_id, "u7");
});

test("hostile trace and session headers are ignored", () => {
  assert.deepEqual(requestContext({ traceparent: `00-${"0".repeat(32)}-${"c".repeat(16)}-01` }), {});
  assert.deepEqual(requestContext({ traceparent: `ff-${"a".repeat(32)}-${"c".repeat(16)}-01` }), {});
  assert.deepEqual(requestContext({ traceparent: "garbage", "x-openlens-session": "a b;c" }), {});
  assert.deepEqual(requestContext({ "x-openlens-session": "x".repeat(5000) }), {});
  assert.deepEqual(requestContext({ "x-openlens-session": "$anonymously" }), {});
});

test("subscription posts with the token, without other fields, and never throws", async () => {
  const got = [];
  const s = await server((req, res) => {
    let body = "";
    req.on("data", (c) => (body += c));
    req.on("end", () => {
      got.push({ url: req.url, headers: req.headers, body: JSON.parse(body) });
      res.statusCode = got.length === 1 ? 200 : 422;
      res.end("{}");
    });
  });
  const errors = [];
  const opts = { host: `http://localhost:${s.address().port}`, key: "pk_t", environment: "production", flushInterval: 60000, onError: (e) => errors.push(e) };
  const ol = new OpenLens({ ...opts, token: "olt_t", project: "shop" });
  const change = { account: "acme", plan: "pro", amount: 49.9, currency: "EUR", status: "active", seats: 3, at: new Date(0), card: "x" };
  assert.equal(await ol.subscription(change), true);
  assert.equal(got[0].url, "/api/projects/shop/subscriptions");
  assert.equal(got[0].headers.authorization, "Bearer olt_t");
  assert.equal(got[0].headers["x-openlens-key"], undefined);
  assert.deepEqual(got[0].body, {
    account: "acme", plan: "pro", amount: 49.9, currency: "EUR", status: "active", seats: 3,
    at: "1970-01-01T00:00:00.000Z", environment: "production",
  });
  assert.equal(await ol.subscription(change), false, "a refusal resolves to false");
  await ol.shutdown();
  const bare = new OpenLens(opts);
  assert.equal(await bare.subscription(change), false, "no token, nothing sent");
  await bare.shutdown();
  s.close();
  assert.equal(got.length, 2);
  assert.equal(errors.length, 2);
});

test("the subscription token is in no error and in no text of the client", async (t) => {
  const got = [];
  const s = await server((req, res) => {
    req.resume();
    got.push(req.headers.authorization);
    res.end("{}");
  });
  t.after(() => {
    s.closeAllConnections();
    s.close();
  });
  const change = { account: "acme", amount: 1, currency: "EUR", status: "active" };
  const opts = { host: `http://localhost:${s.address().port}`, key: "pk_t", flushInterval: 60000 };
  for (const token of ["olt_a\nolt_b", "olt_a olt_b", "olt_é", " \n"]) {
    const told = [];
    const ol = new OpenLens({ ...opts, token, onError: (e) => told.push(e) });
    assert.equal(await ol.subscription(change), false);
    assert.equal(told.length, 1);
    assert.match(told[0].message, /`token`/);
    assert.ok(!inspect(told, { showHidden: true }).includes("olt_"));
    await ol.shutdown();
  }
  assert.deepEqual(got, []);
  // As a secret read from a file is: with the line break at its end.
  const ol = new OpenLens({ ...opts, token: "olt_w\n" });
  assert.equal(await ol.subscription(change), true);
  assert.deepEqual(got, ["Bearer olt_w"]);
  assert.ok(!inspect(ol, { showHidden: true, depth: 9 }).includes("olt_w"));
  await ol.shutdown();
});

test("a server that never answers does not hold the app", async () => {
  const s = await server(() => {});
  const errors = [];
  const ol = new OpenLens({ host: `http://localhost:${s.address().port}`, key: "pk_t", token: "olt_t", timeout: 100, flushInterval: 60000, onError: (e) => errors.push(e.name) });
  assert.equal(await ol.isEnabled("beta", "u1"), false);
  assert.equal(await ol.checkIn("nightly-export"), false);
  assert.equal(await ol.subscription({ account: "acme", amount: 1, currency: "EUR", status: "active" }), false);
  ol.capture("u1", "invoice_sent");
  await ol.shutdown();
  s.closeAllConnections();
  s.close();
  assert.deepEqual(errors, Array(4).fill("TimeoutError"));
});

test("an answer whose body never comes does not hold the app, with the app's own fetch too", async () => {
  const s = await server((req, res) => {
    res.writeHead(200, { "content-type": "application/json" });
    res.write('{"flags":');
  });
  const errors = [];
  const urls = [];
  const own = (url, init) => {
    urls.push(String(url));
    return fetch(url, init);
  };
  for (const opts of [{}, { fetch: own }]) {
    const ol = new OpenLens({ host: `http://localhost:${s.address().port}`, key: "pk_t", token: "olt_t", timeout: 100, flushInterval: 60000, onError: (e) => errors.push(e.name), ...opts });
    assert.equal(await ol.isEnabled("beta", "u1"), false);
    // The status is all these need.
    assert.equal(await ol.checkIn("nightly-export"), true);
    assert.equal(await ol.subscription({ account: "acme", amount: 1, currency: "EUR", status: "active" }), true);
    ol.capture("u1", "invoice_sent");
    await ol.shutdown();
  }
  s.closeAllConnections();
  s.close();
  // Nor does the answer to the events say that they were taken.
  assert.deepEqual(errors, Array(4).fill("TimeoutError"));
  assert.equal(urls.length, 4, "each call went through the app's fetch");
});

test("what is sent follows no redirect, neither the token nor the events; a question does", async () => {
  const seen = [];
  const other = await server((req, res) => {
    seen.push(`${req.method} ${new URL(req.url, "http://x").pathname}`);
    res.end('{"accepted":1,"flags":["beta"]}');
  });
  for (const status of [301, 302, 307, 308]) {
    const errors = [];
    const s = await server((req, res) => {
      req.resume();
      res.writeHead(status, { location: `http://127.0.0.1:${other.address().port}${req.url}` }).end();
    });
    const ol = new OpenLens({ host: `http://localhost:${s.address().port}`, key: "pk_t", token: "olt_t", flushInterval: 60000, onError: (e) => errors.push(e.message) });
    assert.equal(await ol.subscription({ account: "acme", amount: 1, currency: "EUR", status: "active" }), false);
    assert.equal(await ol.checkIn("nightly-export"), false);
    ol.capture("u1", "a");
    await ol.flush();
    assert.deepEqual(seen.splice(0), [], `${status} was followed`);
    assert.equal(errors.length, 3);
    assert.ok(errors[2].includes(`a redirect to http://127.0.0.1:${other.address().port}: `), errors[2]);
    assert.equal(await ol.isEnabled("beta", "u1"), true);
    assert.deepEqual(seen.splice(0), ["GET /flags"]);
    await ol.shutdown();
    s.closeAllConnections();
    s.close();
  }
  other.closeAllConnections();
  other.close();
});

test("checkIn posts the slug with the key in a header, and never throws", async () => {
  const got = [];
  const s = await server((req, res) => {
    got.push({ method: req.method, url: req.url, key: req.headers["x-openlens-key"] });
    res.statusCode = got.length === 1 ? 200 : 429;
    res.end("{}");
  });
  const errors = [];
  const ol = new OpenLens({ host: `http://localhost:${s.address().port}`, key: "pk_t", flushInterval: 60000, onError: (e) => errors.push(e) });
  assert.equal(await ol.checkIn("nightly-export", { status: "error", ms: 1234.4, expectEvery: 86400 }), true);
  assert.equal(got[0].method, "POST");
  assert.equal(got[0].key, "pk_t");
  assert.ok(!got[0].url.includes("pk_t"), "the key is not in the URL");
  const u = new URL(got[0].url, "http://x");
  assert.equal(u.pathname, "/check-in/nightly-export");
  assert.equal(u.searchParams.get("status"), "error");
  assert.equal(u.searchParams.get("ms"), "1234");
  assert.equal(u.searchParams.get("expectEvery"), "86400");
  assert.equal(await ol.checkIn("nightly-export"), false, "a refusal resolves to false");
  await ol.shutdown();
  s.close();
  const down = new OpenLens({ host: "http://127.0.0.1:9", key: "pk_t", flushInterval: 60000, onError: (e) => errors.push(e) });
  assert.equal(await down.checkIn("backup"), false);
  await down.shutdown();
  assert.ok(errors.length >= 2);
});

test("an AI outcome carries its labels, its session and no content", async () => {
  const ol = new OpenLens({ host: "http://127.0.0.1:9", key: "pk_t", onError: () => {}, flushInterval: 60000 });
  ol.aiOutcome("u1", "summary", "edited", { promptVersion: "v2", id: "a1", sessionId: "s-1", prompt: "SECRET" });
  ol.aiOutcome("u1", "summary", "shown");
  const [a, b] = ol.queue.map((line) => JSON.parse(line));
  assert.equal(a.event, "$ai_outcome");
  assert.equal(a.session_id, "s-1");
  assert.equal(a.properties.$outcome, "edited");
  assert.equal(a.properties.$prompt_version, "v2");
  assert.ok(!("$model" in a.properties));
  assert.ok(!JSON.stringify(a).includes("SECRET"));
  assert.equal(b.session_id, undefined);
  await ol.shutdown();
});
