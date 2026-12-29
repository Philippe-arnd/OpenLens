// Erasing a person (D-300, D-301, D-320): the one call whose outcome the app
// must learn.
import { test } from "node:test";
import assert from "node:assert/strict";
import http from "node:http";
import { inspect } from "node:util";
import { ForgetError, OpenLens } from "../src/index.js";

const TOKEN = "olt_s3cr3t";
const done = () => new Response('{"done":true}');

/** A client whose calls get `answers`, one after the other, the last one
 * again and again; the clock goes forward by what it waits, at once. */
function client(t, answers, opts = {}) {
  const seen = { calls: [], waits: [], told: [] };
  let now = 0;
  t.mock.restoreAll(); // one clock at a time
  t.mock.method(performance, "now", () => now);
  t.mock.method(globalThis, "setTimeout", (go, ms) => {
    seen.waits.push(ms);
    now += ms;
    queueMicrotask(go);
  });
  const fetch = async (url, init) => {
    seen.calls.push({ url: String(url), ...init });
    return answers[Math.min(seen.calls.length, answers.length) - 1]();
  };
  const ol = new OpenLens({
    host: "https://lens.example.com", key: "pk_t", project: "shop", eraseToken: TOKEN, flushInterval: 60000,
    onError: (e) => seen.told.push(e), fetch, ...opts,
  });
  return [ol, seen];
}

async function refusal(promise) {
  try {
    await promise;
  } catch (e) {
    return e;
  }
  assert.fail("it said that the person is erased");
}

test("forget sends the same call again until it is done, and waits as long as it is asked to", async (t) => {
  const [ol, seen] = client(t, [
    () => new Response("later", { status: 503, headers: { "retry-after": "60" } }),
    () => Promise.reject(new TypeError("fetch failed")),
    () => new Response("", { status: 429, headers: { "retry-after": "7" } }),
    () => new Response("", { status: 504 }),
    done,
  ]);
  await ol.forget("u1", "withdraw");
  assert.equal(seen.calls.length, 5);
  assert.equal(new Set(seen.calls.map((c) => c.url)).size, 1, "the same call");
  assert.equal(seen.waits[0], 60_000);
  assert.ok(seen.waits[1] >= 1000 && seen.waits[2] >= 7000 && seen.waits[3] >= 1000, String(seen.waits));
  await ol.shutdown();
});

test("forget never says that it is done when it is not", async (t) => {
  for (const [answer, status, text] of [
    ...[400, 401, 403, 404].map((s) => [() => new Response("no", { status: s }), s, `HTTP ${s}`]),
    [() => new Response("<html>Sign in</html>"), 200, "not as OpenLens does"],
    [() => new Response('{"done":false}'), 200, "not as OpenLens does"],
    [() => new Response("null"), 200, "not as OpenLens does"],
    [() => new Response(null, { status: 204 }), 204, "HTTP 204"],
    [() => new Response(null, { status: 301, headers: { location: "https://new.example.com/ol/api/projects/shop/people/u%2F42/forget?reason=leave" } }), 301, "a redirect to https://new.example.com/ol: "],
    [() => new Response(null, { status: 302, headers: { location: "https://sso.example.com/login/u%2F42" } }), 302, "a redirect to https://sso.example.com: "],
  ]) {
    const [ol, seen] = client(t, [answer, done]);
    const e = await refusal(ol.forget("u/42"));
    assert.ok(e instanceof ForgetError && e.status === status && !e.retryable, inspect(e));
    assert.ok(e.message.includes(text), e.message);
    assert.ok(!/u(\/|%2F)42/.test(inspect(e)), "without the id");
    assert.equal(seen.calls.length, 1, "asked once");
    assert.equal(seen.calls[0].redirect, "manual");
    await ol.shutdown();
  }
});

test("forget gives up in the end, and says that it may be sent again", async (t) => {
  for (const [answer, status] of [
    [() => new Response("", { status: 503, headers: { "retry-after": "60" } }), 503],
    [() => new Response("", { status: 500 }), 500],
    [() => Promise.reject(new TypeError("fetch failed")), 0],
  ]) {
    const [ol, seen] = client(t, [answer]);
    const e = await refusal(ol.forget("u1"));
    assert.ok(e instanceof ForgetError && e.status === status && e.retryable, inspect(e));
    assert.ok(seen.calls.length > 1);
    assert.ok(seen.waits.reduce((a, b) => a + b, 0) <= 300_000, String(seen.waits));
    await ol.shutdown();
  }
  // No use to wait for longer than that.
  const [ol, seen] = client(t, [() => new Response("", { status: 503, headers: { "retry-after": "3600" } })]);
  assert.equal((await refusal(ol.forget("u1"))).status, 503);
  assert.deepEqual(seen.waits, []);
  await ol.shutdown();
});

test("forget asks nothing without a person, a reason it knows or its token", async (t) => {
  const [ol, seen] = client(t, [done]);
  for (const args of [[""], ["  "], [undefined], [null], ["u1", "bye"], ["u1", ""]]) {
    const e = await refusal(ol.forget(...args));
    assert.ok(e instanceof ForgetError && e.status === 0 && !e.retryable, inspect(e));
  }
  for (const eraseToken of [undefined, "", " \n", "olt_a\nolt_b", "olt_é"]) {
    const [bare, asked] = client(t, [done], { eraseToken, token: "olt_w" });
    const e = await refusal(bare.forget("u1"));
    assert.match(e.message, /`eraseToken`/);
    assert.ok(!e.message.includes("olt_"));
    assert.equal(asked.calls.length, 0);
  }
  assert.equal(seen.calls.length, 0);
});

test("forget names the person as the events do", async (t) => {
  for (const [who, sent] of [
    ["\ufeff42", "%EF%BB%BF42"], // another person than 42: the server keeps it
    ["\u00a0\u0085u1\u2003\n", "u1"],
    ["u\ud83d", "u%EF%BF%BD"], // half of an emoji
    ["u\ud83d\ude00", "u%F0%9F%98%80"],
  ]) {
    const [ol, seen] = client(t, [done]);
    await ol.forget(who);
    assert.equal(seen.calls[0].url, `https://lens.example.com/api/projects/shop/people/${sent}/forget?reason=leave`);
    await ol.shutdown();
  }
});

test("the erase token and the person are in no error, and the token in no text of the client", async (t) => {
  const [ol, seen] = client(t, [
    () => Promise.reject(Object.assign(new Error(`bad header "Bearer ${TOKEN}" for /people/u42/forget`), { code: "ERR_X" })),
  ]);
  const e = await refusal(ol.forget("u42"));
  assert.match(e.message, /ERR_X/);
  assert.equal(e.cause, undefined);
  for (const text of [inspect(e, { showHidden: true }), e.stack, String(e), inspect(ol, { showHidden: true, depth: 9 }), JSON.stringify(Object.entries(ol).filter(([, v]) => typeof v === "string"))]) {
    assert.ok(!text.includes(TOKEN) && !text.includes("u42"), text);
  }
  assert.deepEqual(seen.told, [], "the caller has the error");
  assert.equal(ol.queue.length, 0);
  await ol.shutdown();
});

// Last: the connections of `fetch` have timers, which the clock above would run.
test("forget names the person in one segment of the path, says why, and sends the erase token only", async (t) => {
  const got = [];
  const s = await new Promise((resolve) => {
    const s = http.createServer((req, res) => {
      got.push({ method: req.method, url: req.url, headers: req.headers });
      res.end('{"done":true}');
    });
    s.listen(0, () => resolve(s));
  });
  t.after(() => {
    s.closeAllConnections();
    s.close();
  });
  const ol = new OpenLens({ host: `http://localhost:${s.address().port}/`, key: "pk_t", token: "olt_w", eraseToken: `${TOKEN}\n`, project: "shop", flushInterval: 60000 });
  ol.captureOutgoing();
  const odd = "a/b c?d#e&f=%+é!'()*:;,@$[]";
  assert.equal(await ol.forget(` ${odd} `), undefined);
  await ol.forget("u1", "withdraw");
  assert.equal(ol.clientStats.size, 0, "not among the app's own calls");
  assert.equal(ol.queue.length, 0, "nor an event");
  await ol.shutdown();
  assert.deepEqual(got.map((r) => r.method), ["DELETE", "DELETE"]);
  const [, who, reason] = /^\/api\/projects\/shop\/people\/([A-Za-z0-9_.~%-]+)\/forget\?reason=(\w+)$/.exec(got[0].url);
  assert.equal(decodeURIComponent(who), odd, "without the spaces around, as in an event");
  assert.equal(reason, "leave");
  assert.equal(got[1].url, "/api/projects/shop/people/u1/forget?reason=withdraw");
  for (const { headers } of got) {
    assert.equal(headers.authorization, `Bearer ${TOKEN}`);
    assert.equal(headers["x-openlens-key"], undefined);
  }
});
