// How events travel: one bad value, a server that is away, and the shutdown.
import { test } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createServer } from "node:http";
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
    return status instanceof Response ? status : new Response('{"accepted":1,"rejected":[]}', { status });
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

test("what the server would refuse is said, not lost in silence", async () => {
  const { ol, requests, errors } = client();
  const nested = (lists, inner) => { for (let i = 0; i < lists; i++) inner = [inner]; return inner; };
  // The server counts a text as 1 and takes 10.
  ol.capture("u1", "deep", { fits: nested(9, "x"), empty: nested(9, []), over: nested(10, "x") });
  // It takes 64 KB of properties, in UTF-8, without those it stores apart.
  const room = 64 * 1024 - Buffer.byteLength('{"$lib":"node","text":""}');
  ol.capture("u1", "fits", { text: "é".repeat(room / 2 - 1), $role: "r".repeat(2000) });
  ol.capture("u1", "over", { text: "é".repeat(room / 2 + 1) });
  ol.capture("u1", "$feedback", { $text: "a".repeat(100_000) }); // which it cuts itself
  await ol.shutdown();
  assert.deepEqual(requests.flatMap(names), ["deep", "fits", "$feedback"]);
  const deep = requests[0][0].properties;
  assert.deepEqual([deep.fits, deep.empty, deep.over], [nested(9, "x"), nested(9, []), undefined]);
  assert.equal(errors.length, 2);
  assert.match(errors[0].message, /"over" of "deep" left out/);
  assert.match(errors[1].message, /"over" dropped: its properties pass 64 KB/);
});

test("the events that the server refuses in an answer 200 are counted", async () => {
  const errors = [];
  const answer = { accepted: 1, rejected: [{ index: 1, reason: "distinct_id is too long" }, { index: 2, reason: "distinct_id is too long" }] };
  const fetch = async () => new Response(JSON.stringify(answer));
  const ol = new OpenLens({ host: "http://x", key: "k", flushInterval: 60000, fetch, onError: (e) => errors.push(e.message) });
  for (const id of ["u1", "a".repeat(300), "b".repeat(300)]) ol.capture(id, "a");
  await ol.shutdown();
  assert.deepEqual(errors, ["OpenLens: 2 events refused by the server"]);
});

test("a burst is sent whole while the server answers", async () => {
  const { ol, requests, errors } = client(() => new Promise((r) => setTimeout(r, 2, 200)));
  for (let i = 0; i < 20_000; i++) ol.capture("u1", `e${i}`);
  await ol.shutdown();
  assert.deepEqual(requests.flatMap(names), Array.from({ length: 20_000 }, (_, i) => `e${i}`));
  assert.deepEqual(errors, []);
});

test("full batches go one after the other, without the timer", async () => {
  const { ol, requests } = client(() => new Promise((r) => setTimeout(r, 2, 200)));
  for (let i = 0; i < 1010; i++) ol.capture("u1", "a");
  await new Promise((r) => setTimeout(r, 200));
  assert.equal(requests.flat().length, 1010);
  await ol.shutdown();
});

test("the queue has a bound in bytes too", async () => {
  const { ol, errors } = client(() => 503);
  for (let i = 0; i < 700; i++) ol.capture("u1", `e${i}`, { text: "x".repeat(60_000) });
  await ol.flush();
  assert.ok(ol.queue.length > 400 && ol.queue.reduce((sum, line) => sum + line.length, 0) <= 32_000_000);
  assert.equal(JSON.parse(ol.queue.at(-1)).event, "e699", "the oldest go");
  assert.ok(errors.some((e) => /dropped/.test(e.message)));
  await ol.shutdown();
});

/** Runs a script with a client `ol` of a real server; its events, and how
 * long it took. */
async function script(code) {
  const got = [];
  const server = createServer(async (req, res) => {
    let body = "";
    for await (const part of req) body += part;
    got.push(...JSON.parse(body).batch.map((e) => e.event));
    setTimeout(() => res.end('{"accepted":1,"rejected":[]}'), 5);
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  const url = new URL("../src/index.js", import.meta.url);
  const setup = `import { OpenLens } from ${JSON.stringify(url)}; const ol = new OpenLens({ host: "http://127.0.0.1:${server.address().port}", key: "k", timeout: 2000 });`;
  const t0 = Date.now();
  const child = spawn(process.execPath, ["--input-type=module", "-e", `${setup} ${code}`], { stdio: ["ignore", "ignore", "inherit"], timeout: 10_000 });
  const status = await new Promise((r) => child.on("close", r));
  server.closeAllConnections?.();
  server.close();
  return { got, status, ms: Date.now() - t0 };
}

test("a script that ends without shutdown() sends its events", async () => {
  const burst = await script('for (let i = 0; i < 1010; i++) ol.capture("u1", "e" + i);');
  assert.deepEqual([burst.status, burst.got.length, new Set(burst.got).size], [0, 1010, 1010]);
  // An event captured after a shutdown, too.
  const late = await script('ol.capture("u1", "a"); await ol.shutdown(); ol.capture("u1", "b");');
  assert.deepEqual([late.status, late.got], [0, ["a", "b"]]);
});

test("a client does not keep a process alive", async () => {
  // Its interval is 5 s. The second one cannot send, and says so each time.
  const idle = await script("");
  assert.ok(idle.status === 0 && idle.got.length === 0 && idle.ms < 4000, `${idle.ms} ms`);
  const refused = await script('ol.host = "http://127.0.0.1:9"; ol.onError = () => ol.capture("u1", "noted"); ol.capture("u1", "a");');
  assert.ok(refused.status === 0 && refused.ms < 4000, `${refused.ms} ms`);
});

test("the last stats do not keep a process alive either", async () => {
  for (const code of [
    "ol.captureRuntime();",
    'ol.express(); ol.recordRequest({ method: "GET", route: "/a", status: 200, ms: 3 });',
    'ol.captureRuntime(); process.on("beforeExit", () => ol.capture("u1", "end"));',
  ]) {
    const { got, status, ms } = await script(code);
    assert.ok(status === 0 && ms < 4000, `${code} ${status} ${ms} ms`);
    assert.ok(got.length > 0 && got.length <= 6, `${code} ${got}`);
  }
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

test("events wait when something else answers in place of OpenLens, and it is said once", async () => {
  const moved = (status, location) => () => new Response(null, { status, headers: { location } });
  for (const [other, said] of [
    [moved(301, "https://user:pw@lens.example.com/ol/capture?key=s3cr3t"), /HTTP 301, a redirect to https:\/\/lens\.example\.com\/ol: /],
    [moved(308, "/capture?key=s3cr3t"), /HTTP 308, a redirect to http:\/\/x: /],
    [moved(302, "https://sso.example.com/login/user-42?next=s3cr3t"), /HTTP 302, a redirect to https:\/\/sso\.example\.com: /],
    [moved(302, "http://"), /HTTP 302, a redirect: /],
    [() => new Response("<html>Sign in</html>"), /HTTP 200, but not as OpenLens does/],
    [() => new Response("{}"), /HTTP 200, but not as OpenLens does/],
  ]) {
    const { ol, requests, errors } = client((n) => (n === 3 ? 200 : other()));
    ol.capture("u1", "a");
    await ol.flush();
    ol.capture("u1", "b");
    await ol.flush();
    assert.equal(errors.length, 1, "said once");
    assert.match(errors[0].message, said);
    assert.doesNotMatch(errors[0].message, /s3cr3t|user|pw/);
    await ol.flush();
    assert.deepEqual(requests.map(names), [["a"], ["a", "b"], ["a", "b"]], "kept, and sent when OpenLens answers");
    ol.capture("u1", "c");
    await ol.shutdown();
    assert.equal(errors.length, 3, "said again, with what is lost at the end");
    assert.match(errors[2].message, /1 events not sent/);
  }
});

test("an app without a handler reads in its log, once, that something else answers", async (t) => {
  const log = t.mock.method(console, "warn", () => {});
  const moved = () => new Response(null, { status: 307, headers: { location: "https://lens.example.com/ol/capture?key=s3cr3t" } });
  for (const [onError, lines] of [[undefined, 1], [() => {}, 0]]) {
    log.mock.resetCalls();
    let answer = () => 503;
    const { ol, requests } = client(() => answer(), { onError });
    const send = async () => {
      ol.capture("u1", "a");
      await ol.flush();
    };
    await send();
    assert.equal(log.mock.callCount(), 0, "any other error is silent");
    answer = moved;
    await send();
    await send();
    assert.equal(requests.length, 3);
    assert.equal(log.mock.callCount(), lines, "once for two sends");
    answer = () => 200;
    await ol.flush();
    answer = moved;
    await send();
    assert.equal(log.mock.callCount(), 2 * lines, "again after OpenLens answered");
    answer = () => 200;
    await ol.shutdown();
    for (const { arguments: said } of log.mock.calls) {
      assert.match(said.join(" "), /HTTP 307, a redirect to https:\/\/lens\.example\.com\/ol: /);
      assert.doesNotMatch(said.join(" "), /s3cr3t|u1/);
    }
  }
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

test("an error handler may capture and shut down", async () => {
  let calls = 0;
  const { ol, requests } = client(() => 400, {
    onError: () => {
      calls += 1;
      ol.capture("u1", "noted");
      if (calls < 50) void ol.shutdown();
    },
    flushAt: 1,
  });
  ol.capture("u1", "a");
  await new Promise((r) => setTimeout(r, 50));
  assert.ok(requests.length <= 2 && calls <= 2, `${requests.length} requests, ${calls} reports`);
});

test("the error of a wrong host does not quote the user", async () => {
  const { ol, errors } = client(() => 200, { host: "lens.example.com", fetch: globalThis.fetch });
  assert.equal(await ol.isEnabled("beta", "user-42", { account: "acme" }), false);
  assert.equal(errors.length, 1);
  assert.ok(!/user-42|acme/.test(`${errors[0].message} ${errors[0].cause?.input} ${errors[0].input}`));
  await ol.shutdown();
});

test("an async function of the app that fails does not end the process", async () => {
  const code = `import { OpenLens } from ${JSON.stringify(new URL("../src/index.js", import.meta.url).href)};
    import { EventEmitter } from "node:events";
    const late = async () => { throw new Error("app"); };
    const sent = [];
    const fetch = async (_url, init) => { sent.push(...JSON.parse(init.body).batch); return new Response("{}", { status: sent.length > 9 ? 200 : 500 }); };
    const ol = new OpenLens({ host: "http://x", key: "k", fetch, onError: late });
    const res = Object.assign(new EventEmitter(), { statusCode: 200, headersSent: true, getHeader: () => "text/html" });
    const req = { method: "GET", url: "/a", headers: {} };
    ol.express({ user: late, label: late, route: late })(req, res, () => {});
    res.emit("finish");
    ol.expressErrors()(new Error("boom"), req, res, () => {});
    await ol.flush();
    await new Promise((go) => setTimeout(go, 20));
    const [error] = sent.filter((e) => e.event === "$error");
    console.log(error.distinct_id);
    process.exit(0);`;
  const child = spawn(process.execPath, ["--input-type=module", "-e", code], { stdio: ["ignore", "pipe", "pipe"] });
  let out = "", err = "";
  child.stdout.on("data", (d) => (out += d));
  child.stderr.on("data", (d) => (err += d));
  assert.equal(await new Promise((done) => child.on("close", done)), 0, err);
  assert.equal(out.trim(), "$server");
});

test("null in place of what is optional is as nothing given", async () => {
  const urls = [];
  const { ol, requests, errors } = client(() => 200, {
    fetch: async (url, init) => {
      urls.push(url);
      if (init.body) requests.push(JSON.parse(init.body).batch);
      return new Response('{"accepted":1,"flags":["f"]}');
    },
  });
  ol.capture("u1", "a", null);
  ol.identify("u1", null);
  ol.aiOutcome("u1", "chat", "kept", null);
  ol.captureException(new Error("x"), null);
  assert.equal(await ol.isEnabled("f", "u1", null), true);
  assert.equal(await ol.checkIn("job", null), true);
  // No name: refused by the server, and never a job called "undefined".
  await ol.checkIn(undefined);
  await ol.flush();
  assert.deepEqual(names(requests[0]), ["a", "$identify", "$ai_outcome", "$error"]);
  assert.deepEqual(urls.filter((u) => u.includes("check-in")), ["http://x/check-in/job", "http://x/check-in/"]);
  assert.deepEqual(errors, []);
});
