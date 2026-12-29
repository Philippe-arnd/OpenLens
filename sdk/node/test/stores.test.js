// Data-store time per route (#772). Its own file, so its own process: the
// outgoing-call listeners are global to the process.
import { test } from "node:test";
import assert from "node:assert/strict";
import http from "node:http";
import { EventEmitter } from "node:events";
import { OpenLens } from "../src/index.js";

async function collector() {
  const got = [];
  const s = http.createServer((req, res) => {
    let body = "";
    req.on("data", (c) => (body += c));
    req.on("end", () => {
      if (req.url.startsWith("/capture")) got.push(...JSON.parse(body).batch);
      res.end('{"accepted":1}');
    });
  });
  await new Promise((r) => s.listen(0, "127.0.0.1", r));
  return { s, got, host: `http://127.0.0.1:${s.address().port}` };
}

const tick = (ms) => new Promise((r) => setTimeout(r, ms));

/** A pool shaped like pg-pool: `max` clients, a wait queue served on
 * release (from the releasing request's context), `query` through
 * `connect`, callback and promise forms. */
function fakePool(max, queryMs) {
  const idle = [];
  const waiting = [];
  let made = 0;
  const pool = {
    connect(cb) {
      if (typeof cb !== "function") {
        return new Promise((resolve, reject) => pool.connect((e, c) => (e ? reject(e) : resolve(c))));
      }
      const give = (c) => cb(undefined, c, () => c.release());
      if (idle.length > 0) setImmediate(() => give(idle.pop()));
      else if (made < max) {
        made += 1;
        const c = {
          query(text, values, done) {
            if (typeof values === "function") [values, done] = [undefined, values];
            const run = new Promise((r) => setTimeout(() => r({ rows: [{ text }] }), queryMs));
            if (typeof done === "function") {
              run.then((r) => done(undefined, r));
              return undefined;
            }
            return run;
          },
          release() {
            const next = waiting.shift();
            if (next) next(c);
            else idle.push(c);
          },
        };
        setImmediate(() => give(c));
      } else waiting.push(give);
      return undefined;
    },
    query(text, values, done) {
      return new Promise((resolve, reject) => {
        pool.connect((err, client, release) => {
          if (err) return reject(err);
          client.query(text, values, (e, r) => {
            release();
            if (typeof done === "function") done(e, r);
            if (e) reject(e);
            else resolve(r);
          });
        });
      });
    },
  };
  return pool;
}

/** Run one request through the middleware: `work` is the route handler. */
function request(mw, route, work) {
  const res = new EventEmitter();
  res.statusCode = 200;
  const req = { method: "GET", route: { path: route }, headers: {} };
  return new Promise((resolve, reject) => {
    mw(req, res, () => {
      Promise.resolve()
        .then(work)
        .then(() => {
          res.emit("finish");
          resolve();
        }, reject);
    });
  });
}

const statsOf = (got, route) =>
  got.filter((e) => e.event === "$request_stats" && e.properties["http.route"] === route).map((e) => e.properties);

test("queries are counted on their own request's route, in and out of transactions, never outside a request", async () => {
  const { s, got, host } = await collector();
  const ol = new OpenLens({ host, key: "k", flushInterval: 60000 });
  const pool = fakePool(5, 5);
  ol.instrumentPg(pool);
  ol.instrumentPg(pool); // again: nothing more
  const mw = ol.express();
  await pool.query("SELECT 0"); // outside any request
  await request(mw, "/three", async () => {
    await pool.query("SELECT 1");
    const c = await pool.connect(); // a transaction
    await c.query("BEGIN");
    await c.query("COMMIT");
    c.release();
  });
  await request(mw, "/one", async () => {
    await new Promise((r) => pool.query("SELECT 1", [], r)); // callback form
  });
  await request(mw, "/none", async () => {});
  await ol.shutdown();
  s.close();
  const [three] = statsOf(got, "/three");
  const [one] = statsOf(got, "/one");
  const [none] = statsOf(got, "/none");
  assert.equal(three["store.postgresql.calls"], 3);
  assert.equal(one["store.postgresql.calls"], 1);
  assert.ok(three["store.postgresql.time"] > one["store.postgresql.time"]);
  assert.equal(none["store.postgresql.calls"], undefined, "no store, no field");
  const ex = three.exemplars?.[0]?.filtered_attributes ?? {};
  assert.equal(ex["store.postgresql.calls"], 3);
});

test("a saturated pool shows as wait, not as query time, and every query lands on its own route", async () => {
  const { s, got, host } = await collector();
  const ol = new OpenLens({ host, key: "k", flushInterval: 60000 });
  const pool = fakePool(1, 30);
  ol.instrumentPg(pool);
  const mw = ol.express();
  // Four requests at once on one connection: three wait in the queue and
  // are handed the client by another request's release.
  await Promise.all(
    ["/a", "/b", "/c", "/d"].map((r) =>
      request(mw, r, async () => {
        await pool.query(`SELECT '${r}'`);
      }),
    ),
  );
  await ol.shutdown();
  s.close();
  let waits = 0;
  for (const r of ["/a", "/b", "/c", "/d"]) {
    const [p] = statsOf(got, r);
    assert.equal(p["store.postgresql.calls"], 1, `${r}: its own query only`);
    assert.ok(p["store.postgresql.time"] < 0.2, `${r}: query time is not the wait`);
    waits += p["store.postgresql.wait"];
  }
  assert.ok(waits > 0.05, `the queue shows as wait (${waits})`);
});

test("a failure in the bookkeeping never changes a result and is reported once", async () => {
  const { s, host } = await collector();
  const errors = [];
  const ol = new OpenLens({ host, key: "k", flushInterval: 60000, onError: (e) => errors.push(e) });
  const pool = fakePool(2, 1);
  ol.instrumentPg(pool);
  // A request whose use cannot be written: every bookkeeping step throws.
  const results = [];
  try {
    await ol.requests.run(Object.freeze(Object.create(null)), async () => {
      results.push(await pool.query("SELECT 1"));
      const c = await pool.connect();
      results.push(await c.query("SELECT 2"));
      c.release();
    });
  } finally {
    await ol.shutdown();
    s.close();
  }
  assert.deepEqual(
    results.map((r) => r.rows[0].text),
    ["SELECT 1", "SELECT 2"],
  );
  assert.equal(errors.length, 1, "reported once, then measuring stops");
});

test("outgoing calls made during a request count on its route under http", async () => {
  const { s, got, host } = await collector();
  const api = http.createServer((_req, res) => setTimeout(() => res.end("ok"), 10));
  await new Promise((r) => api.listen(0, "127.0.0.1", r));
  const ol = new OpenLens({ host: host.replace("127.0.0.1", "localhost"), key: "k", flushInterval: 60000 });
  ol.captureOutgoing();
  const mw = ol.express();
  await request(mw, "/calls", async () => {
    const r = await fetch(`http://127.0.0.1:${api.address().port}/v1`);
    await r.text();
  });
  await fetch(`http://127.0.0.1:${api.address().port}/outside`).then((r) => r.text());
  await tick(5);
  await ol.shutdown();
  s.close();
  api.close();
  const [p] = statsOf(got, "/calls");
  assert.equal(p["store.http.calls"], 1);
  assert.ok(p["store.http.time"] > 0);
});
