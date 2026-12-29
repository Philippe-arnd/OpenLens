// What a request counts as, and its route name under mounted Express
// routers. `dispatch` below assigns `req.params`, `req.baseUrl` and
// `req.route` in the order Express 4 and 5 do, and puts the first two back
// when a router is left: the SDK has no dependency, not even for its tests.
import { test } from "node:test";
import assert from "node:assert/strict";
import { EventEmitter } from "node:events";
import { OpenLens } from "../src/index.js";

function client() {
  const got = [];
  const fetch = async (_url, init) => {
    got.push(...JSON.parse(init.body).batch);
    return new Response(`{"accepted":1}`);
  };
  return { got, ol: new OpenLens({ host: "http://x", key: "k", flushInterval: 60000, fetch }) };
}

/** One request through routers mounted in each other, to a route that
 * answers or, with `fails`, to `next(err)`. `routers`: the text of the URL
 * and the parameters of each mount, and `param`, what the app's own
 * `app.param` does to them; `route`: the path as the app declared it. */
function dispatch(ol, { routers = [], route, url = "/", fails = false, mergeParams = false }) {
  const res = Object.assign(new EventEmitter(), { statusCode: 200, headersSent: false });
  const text = routers.map((r) => r.url).join("");
  const req = { method: "GET", url: `${text}${url}`, originalUrl: `${text}${url}`, params: {}, headers: {} };
  ol.express()(req, res, () => {});
  const enter = (rest) => {
    const parent = { baseUrl: req.baseUrl || "", params: req.params };
    req.baseUrl = parent.baseUrl;
    // A middleware of this router ran first, with parameters of its own.
    req.params = mergeParams ? { ...parent.params } : {};
    if (rest.length === 0) {
      req.url = url;
      req.route = { path: route };
      req.params = mergeParams ? { ...parent.params } : {};
    } else {
      const [first, ...inner] = rest;
      req.params = mergeParams ? { ...parent.params, ...first.params } : { ...first.params };
      // Express runs `app.param` after it set the parameters, and before the
      // router is entered.
      first.param?.(req.params);
      req.baseUrl = parent.baseUrl + first.url;
      enter(inner);
    }
    if (fails) {
      req.baseUrl = parent.baseUrl;
      req.params = parent.params;
    }
  };
  enter(routers);
  if (fails) {
    res.statusCode = 500;
    ol.expressErrors()(new Error(`boom ${text}${url}`), req, res, () => {});
  }
  res.headersSent = true;
  res.emit("finish");
  res.emit("close");
  return req;
}

const routesOf = (got) => got.filter((e) => e.event === "$request_stats").map((e) => e.properties["http.route"]);

test("a router mounted with parameters gives one route, whatever their values", async () => {
  const { got, ol } = client();
  for (const org of ["42", "acme", "orgs", "a%2Fb"]) {
    const orgId = decodeURIComponent(org);
    dispatch(ol, { routers: [{ url: `/orgs/${org}`, params: { orgId } }], route: "/users/:id", url: "/users/7" });
  }
  await ol.shutdown();
  const stats = got.filter((e) => e.event === "$request_stats");
  assert.deepEqual(routesOf(got), ["/orgs/:orgId/users/:id"]);
  assert.equal(stats[0].properties.count, 4);
});

test("routers in routers, lists of paths, wildcards and RegExps are named too, never by the URL", async () => {
  const { got, ol } = client();
  const teams = [
    { url: "/orgs/acme", params: { orgId: "acme" } },
    { url: "/teams/teams", params: { teamId: "teams" } },
  ];
  dispatch(ol, { routers: teams, route: "/" });
  // `mergeParams`: the outer router's parameters come again.
  const same = [
    { url: "/a/same", params: { id: "same" } },
    { url: "/b/same", params: { id: "same" } },
  ];
  dispatch(ol, { routers: same, route: "/x", mergeParams: true });
  dispatch(ol, { routers: [{ url: "/o/a", params: { o: "a" } }, { url: "/api" }], route: "/y", mergeParams: true });
  dispatch(ol, { routers: [{ url: "/v3", params: { version: "3" } }], route: "/entries" });
  dispatch(ol, { routers: [{ url: "/files/one/two", params: { path: ["one", "two"] } }], route: "/raw" });
  // RegExps: with a group, then with nothing that names the id.
  dispatch(ol, { routers: [{ url: "/t/secret-slug", params: { 0: "secret-slug" } }], route: "/entries" });
  dispatch(ol, { routers: [{ url: "/n/123" }], route: "/entries" });
  dispatch(ol, { routers: [{ url: "/k/9f1c2d3e-0000-4000-8000-aabbccddeeff" }], route: "/entries" });
  // Fixed prefixes keep the name they had.
  dispatch(ol, { routers: [{ url: "/api/v2" }, { url: "/auth0-callback" }], route: "/entries/:id", url: "/entries/5" });
  await ol.shutdown();
  assert.deepEqual(routesOf(got), [
    "/orgs/:orgId/teams/:teamId/",
    "/a/:id/b/:id/x",
    "/o/:o/api/y",
    "/v:version/entries",
    "/files/*path/raw",
    "/t/*/entries",
    "/n/:id/entries",
    "/k/:id/entries",
    "/api/v2/auth0-callback/entries/:id",
  ]);
});

test("an error counts under the route that raised it, after Express has left its router", async () => {
  const { got, ol } = client();
  dispatch(ol, { routers: [{ url: "/api" }], route: "/entries/:id", url: "/entries/5" });
  dispatch(ol, { routers: [{ url: "/api" }], route: "/entries/:id", url: "/entries/5", fails: true });
  dispatch(ol, { routers: [{ url: "/orgs/42", params: { orgId: "42" } }], route: "/fail", url: "/fail", fails: true });
  // Without its prefix this one is a health check, which is not counted.
  dispatch(ol, { routers: [{ url: "/api/orders" }], route: "/status", url: "/status", fails: true });
  await ol.shutdown();
  const keys = got
    .filter((e) => e.event === "$request_stats")
    .map((e) => `${e.properties["http.route"]} ${e.properties["http.response.status_code"]}`);
  assert.deepEqual(keys, ["/api/entries/:id 200", "/api/entries/:id 500", "/orgs/:orgId/fail 500", "/api/orders/status 500"]);
  const errors = got.filter((e) => e.event === "$error").map((e) => e.properties["http.route"]);
  assert.deepEqual(errors, ["/api/entries/:id", "/orgs/:orgId/fail", "/api/orders/status"]);
});

test("of a route declared with several paths, the one that matched names the request", async () => {
  const { got, ol } = client();
  const people = ["/users", "/people"];
  dispatch(ol, { route: people, url: "/users" });
  dispatch(ol, { route: people, url: "/People?page=2" });
  const one = ["/u/:id", "/p/:id/edit", /^\/legacy\/.*/g];
  dispatch(ol, { route: one, url: "/p/7/edit" });
  dispatch(ol, { route: one, url: "/legacy/7" });
  // Nothing tells which one: still a template, never the URL.
  dispatch(ol, { route: one, url: "/other/7" });
  await ol.shutdown();
  assert.deepEqual(routesOf(got), ["/users", "/people", "/p/:id/edit", "/legacy/*", "/u/:id"]);
  assert.equal(one[2].lastIndex, 0, "the app's RegExp is left as it was");
});

test("following the routers changes nothing for the app", async () => {
  const { ol } = client();
  const req = dispatch(ol, { routers: [{ url: "/orgs/42", params: { orgId: "42" } }], route: "/users/:id" });
  assert.equal(req.baseUrl, "/orgs/42");
  assert.equal(req.route.path, "/users/:id");
  const copy = Object.create(req);
  copy.baseUrl = "/mine";
  assert.equal(copy.baseUrl, "/mine");
  assert.equal(req.baseUrl, "/orgs/42", "an object made from the request keeps its own value");
  await ol.shutdown();
});

test("a request that cannot be followed is counted all the same", async () => {
  const { got, ol } = client();
  const req = { method: "GET", headers: {}, baseUrl: "/orgs/acme", params: { orgId: "acme" } };
  Object.defineProperty(req, "route", { value: { path: "/users/:id" }, writable: true });
  const res = Object.assign(new EventEmitter(), { statusCode: 200, headersSent: true });
  let passed = false;
  ol.express()(req, res, () => (passed = true));
  assert.ok(passed);
  res.emit("finish");
  await ol.shutdown();
  assert.deepEqual(routesOf(got), ["/orgs/:orgId/users/:id"]);
});

test("app.param may change the parameters of a router: no error in the app, no id in the name", async () => {
  const { got, ol } = client();
  const row = (id) => Object.assign(Object.create(null), { id }); // as `node:sqlite` gives them
  const changes = {
    "a row without a prototype": (p) => (p.slug = row("acme")),
    "an object": (p) => (p.slug = { id: 1, name: "acme" }),
    "a list of rows": (p) => (p.slug = [row("acme")]),
    "another text": (p) => (p.slug = p.slug.toUpperCase()),
    "nothing": (p) => (p.slug = null),
    "a number that is in the fixed part": (p) => (p.slug = 2),
    "a value that throws when read": (p) => Object.defineProperty(p, "slug", { enumerable: true, get: () => { throw new Error("read"); } }),
  };
  for (const param of Object.values(changes)) {
    const req = dispatch(ol, { routers: [{ url: "/v2/acme", params: { slug: "acme" }, param }], route: "/users/:id", url: "/users/7" });
    assert.equal(req.baseUrl, "/v2/acme", "the app reads what Express set");
  }
  // The number that the URL has, and an object of the router in front.
  dispatch(ol, { routers: [{ url: "/orgs/7", params: { org: "7" }, param: (p) => (p.org = Number(p.org)) }], route: "/users" });
  dispatch(ol, {
    routers: [{ url: "/s/acme", params: { slug: "acme" }, param: (p) => (p.slug = row("acme")) }, { url: "/teams/red", params: { team: "red" } }],
    route: "/users",
    mergeParams: true,
  });
  await ol.shutdown();
  assert.deepEqual(routesOf(got).sort(), ["/*/teams/:team/users", "/*/users/:id", "/orgs/:org/users"]);
});

test("a request that the client gave up on counts once, with its time", async () => {
  const { ol, got } = client();
  const mw = ol.express();
  const open = (path, headers = {}) => {
    const res = Object.assign(new EventEmitter(), { statusCode: 200, headersSent: false, type: "", getHeader: () => res.type });
    mw({ method: "GET", route: { path }, headers }, res, () => {});
    return res;
  };
  const slow = open("/slow");
  await new Promise((r) => setTimeout(r, 30));
  slow.emit("close"); // nothing was answered
  const half = open("/half");
  half.headersSent = true;
  half.emit("close");
  const whole = open("/whole");
  whole.headersSent = true;
  whole.emit("finish");
  whole.emit("close");
  // An event stream lives until its page is closed: no response time in that.
  const stream = open("/stream");
  Object.assign(stream, { headersSent: true, type: "text/event-stream; charset=utf-8" });
  stream.emit("close");
  const quiet = open("/quiet-stream", { accept: "text/event-stream" });
  quiet.headersSent = true;
  quiet.emit("close");
  await ol.shutdown();
  const stats = got.filter((e) => e.event === "$request_stats").map((e) => e.properties);
  assert.deepEqual(
    stats.map((p) => [p["http.route"], p["http.response.status_code"], p.count]),
    [["/slow", 0, 1], ["/half", 200, 1], ["/whole", 200, 1]],
  );
  assert.ok(stats[0].max > stats[1].max, "with the time it had taken");
});
