// How events travel: one bad value, a server that is away, and the shutdown.
import { test } from "node:test";
import assert from "node:assert/strict";
import { OpenLens } from "../src/index.js";

/** A client whose server answers what `answer(n)` says to its `n`th request:
 * a status, or a promise of one; an Error is a server that does not answer. */
function client(answer = () => 200, opts = {}) {
  const requests = [];
  const errors = [];
  const fetch = async (_url, init) => {
    const { batch } = JSON.parse(init.body);
    requests.push(batch);
    const status = await answer(requests.length);
    if (status instanceof Error) throw status;
    return { ok: status < 300, status };
  };
  const ol = new OpenLens({ host: "http://x", key: "k", flushInterval: 60000, fetch, onError: (e) => errors.push(e), ...opts });
  return { ol, requests, errors };
}
const names = (batch) => batch.map((e) => e.event);

test("capture works without a global crypto, as in the modules of Node 18", async () => {
  const { ol, requests } = client();
  const own = Object.getOwnPropertyDescriptor(globalThis, "crypto");
  Object.defineProperty(globalThis, "crypto", { value: undefined, configurable: true });
  try {
    ol.capture("u1", "a");
    ol.capture("u1", "b");
  } finally {
    if (own) Object.defineProperty(globalThis, "crypto", own);
    else delete globalThis.crypto;
  }
  await ol.shutdown();
  const ids = requests[0].map((e) => e.uuid);
  assert.match(ids[0], /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/);
  assert.notEqual(ids[0], ids[1]);
});

test("a value that JSON cannot hold costs its property, and the other events are sent", async () => {
  const { ol, requests, errors } = client();
  const loop = { name: "x" };
  loop.self = loop;
  let deep = {};
  for (let i = 0; i < 500; i++) deep = { deep };
  const broken = { toJSON: () => { throw new Error("no"); } };
  ol.capture("u1", "before");
  ol.capture("u1", "paid", { total: 10n, id: 2n ** 70n, when: new Date(0), loop, deep, broken, plan: "pro" });
  ol.capture("u1", 42, { name: "half \ud83d", path: "C:\\ud83d", ok: "\u{1f600}" });
  ol.capture("u1", "after");
  await ol.shutdown();
  assert.deepEqual(requests.flatMap(names), ["before", "paid", "42", "after"]);
  const paid = requests[0][1].properties;
  assert.equal(paid.total, 10);
  assert.equal(paid.id, String(2n ** 70n), "text when a number would round it");
  assert.equal(paid.when, "1970-01-01T00:00:00.000Z");
  assert.equal(paid.plan, "pro");
  assert.equal(paid.$lib, "node");
  for (const k of ["loop", "deep", "broken"]) assert.ok(!(k in paid), k);
  assert.equal(errors.length, 3, "one report per property left out");
  const text = requests[0][2].properties;
  assert.equal(text.name, "half \ufffd", "half a character would make the server refuse the body");
  assert.equal(text.path, "C:\\ud83d");
  assert.equal(text.ok, "\u{1f600}");
});

test("shutdown waits for a request already running, and sends what came since", async () => {
  let answered = 0;
  const { ol, requests } = client(async () => {
    await new Promise((r) => setTimeout(r, 30));
    answered += 1;
    return 200;
  }, { flushAt: 2 });
  ol.capture("u1", "a");
  ol.capture("u1", "b");
  assert.equal(requests.length, 1, "a full queue is sent at once");
  await ol.shutdown();
  assert.equal(answered, 1, "the request has its answer");
  const second = client(() => new Promise((r) => setTimeout(() => r(200), 30)), { flushAt: 2 });
  second.ol.capture("u1", "a");
  second.ol.capture("u1", "b");
  second.ol.capture("u1", "c");
  await second.ol.flush();
  assert.deepEqual(second.requests.map(names), [["a", "b"], ["c"]]);
  await second.ol.shutdown();
});

test("while the server is away events are kept, and sent again with the same uuids", async () => {
  for (const away of [500, 503, 429, new Error("refused")]) {
    const { ol, requests, errors } = client((n) => (n <= 2 ? away : 200), { flushAt: 2 });
    ol.capture("u1", "a");
    ol.capture("u1", "b"); // the queue is full: first request, refused
    await ol.sending;
    ol.capture("u1", "c");
    ol.capture("u1", "d");
    assert.equal(requests.length, 1, "a server that is away is not asked again at each event");
    await ol.flush();
    await ol.flush();
    assert.equal(requests.length, 3);
    assert.deepEqual(names(requests[2]), ["a", "b", "c", "d"], "in order");
    assert.deepEqual(requests[2].slice(0, 2).map((e) => e.uuid), requests[0].map((e) => e.uuid));
    assert.equal(errors.length, 2);
    // Back: a full queue is sent at once again.
    ol.capture("u1", "e");
    ol.capture("u1", "f");
    assert.equal(requests.length, 4);
    await ol.shutdown();
  }
});

test("what the server refuses is dropped, not sent again", async () => {
  const { ol, requests, errors } = client((n) => (n === 1 ? 400 : 200));
  ol.capture("u1", "a");
  await ol.flush();
  ol.capture("u1", "b");
  await ol.shutdown();
  assert.deepEqual(requests.map(names), [["a"], ["b"]]);
  assert.equal(errors.length, 1);
});

test("the queue has a bound: the oldest events go, and the loss is reported", async () => {
  let away = true;
  const { ol, requests, errors } = client(() => (away ? 503 : 200));
  for (let i = 0; i < 6000; i++) ol.capture("u1", `e${i}`);
  await ol.flush();
  const kept = ol.queue.length;
  assert.ok(kept < 6000);
  for (let i = 6000; i < 7000; i++) ol.capture("u1", `e${i}`);
  assert.equal(ol.queue.length, kept);
  away = false;
  requests.length = 0;
  await ol.shutdown();
  const sent = requests.flatMap(names);
  assert.equal(sent.length, kept);
  assert.equal(sent.at(-1), "e6999");
  assert.ok(errors.some((e) => /dropped/.test(e.message)));
});

test("shutdown starts no request after its time, even on a slow server", async () => {
  const { ol, requests, errors } = client(() => new Promise((r) => setTimeout(r, 160, 200)), { flushAt: 2500, timeout: 200 });
  for (let i = 0; i < 2500; i++) ol.capture("u1", "a");
  await ol.shutdown();
  // One in the first timeout, one started just before its end.
  assert.ok(requests.length <= 2, `${requests.length} requests`);
  assert.match(errors.at(-1).message, /not sent before the shutdown/);
});

test("a body stays under what the server takes", async () => {
  const { ol, requests } = client(() => 200, { flushAt: 1000 });
  for (let i = 0; i < 40; i++) ol.capture("u1", `e${i}`, { text: "é".repeat(30_000) });
  await ol.shutdown();
  assert.ok(requests.length > 1);
  for (const batch of requests) assert.ok(Buffer.byteLength(JSON.stringify({ sent_at: "", batch })) < 1024 * 1024);
  assert.deepEqual(requests.flatMap(names), Array.from({ length: 40 }, (_, i) => `e${i}`));
});

test("nothing an error handler does breaks the SDK or loops", async () => {
  let calls = 0;
  const { ol, requests } = client(() => 503, {
    onError: () => {
      calls += 1;
      void ol.flush();
      ol.capture("u1", "noted");
      throw new Error("the handler's own");
    },
    flushAt: 1,
  });
  ol.capture("u1", "a");
  await ol.flush();
  await new Promise((r) => setTimeout(r, 20));
  assert.ok(requests.length <= 2 && calls <= 2, `${requests.length} requests, ${calls} reports`);
  await ol.shutdown();
});

test("the error of a wrong host does not quote the user", async () => {
  const { ol, errors } = client(() => 200, { host: "lens.example.com", fetch: globalThis.fetch });
  assert.equal(await ol.isEnabled("beta", "user-42", { account: "acme" }), false);
  assert.equal(errors.length, 1);
  assert.ok(!/user-42|acme/.test(`${errors[0].message} ${errors[0].cause?.input} ${errors[0].input}`));
  await ol.shutdown();
});
