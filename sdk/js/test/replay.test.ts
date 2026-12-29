// The recorder around rrweb: sessions, consent and failed uploads (S12,
// S42, S43, S55), under `node --test` with rrweb and the page replaced by
// small fakes.
import assert from "node:assert/strict";
import { test } from "node:test";

import { type Bridge, start } from "../src/replay";

interface Ev {
  type: number;
  timestamp: number;
  data?: unknown;
}
interface Chunk {
  session_id: string;
  distinct_id: string;
  seq: number;
  events: Ev[];
}

/** Let the pending promises run. */
const settle = () => new Promise((r) => setImmediate(r));

/** The real one, which a page here does not have. */
const Gzip = globalThis.CompressionStream;

/** A page with the recorder started on it. */
function page(opts: { sampled?: () => boolean } = {}) {
  const on: Record<string, (() => void)[]> = {};
  const ticks: { f: () => void; ms: number }[] = [];
  const stored = new Map<string, string>();
  let now = 1_000_000;
  const doc = { visibilityState: "visible" };
  const loc = { href: "https://app.test/home" };
  const set = (k: string, value: unknown) => Object.defineProperty(globalThis, k, { value, configurable: true, writable: true });
  set("document", doc);
  set("location", loc);
  set("CompressionStream", undefined);
  set("addEventListener", (t: string, f: () => void) => (on[t] ??= []).push(f));
  set("setInterval", (f: () => void, ms: number) => ticks.push({ f, ms }));
  set("localStorage", { getItem: (k: string) => stored.get(k) ?? null, setItem: (k: string, v: string) => void stored.set(k, v) });
  Date.now = () => now;

  // rrweb: a full snapshot when it starts or when asked, then what the test emits.
  let emit: ((e: Ev) => void) | undefined;
  const snapshot = () => {
    emit?.({ type: 4, timestamp: now, data: { href: loc.href } });
    emit?.({ type: 2, timestamp: now, data: { node: { type: 0, id: 1, childNodes: [] } } });
  };
  const rr = Object.assign(
    (o: object) => {
      emit = (o as { emit: (e: Ev) => void }).emit;
      snapshot();
      return () => void (emit = undefined);
    },
    { takeFullSnapshot: snapshot, mirror: { getNode: () => null } },
  );

  const me = { sid: "s1", uid: "anna", ok: true };
  const sent: Chunk[] = [];
  const left: Chunk[] = [];
  const server = { status: 200 as number | "down" };
  const bridge: Bridge = {
    host: "https://lens.test",
    key: "pk",
    ids: () => ({ sid: me.sid, uid: me.uid }),
    allowed: () => me.ok,
    sampled: opts.sampled,
    unload: (_url, body) => left.push(JSON.parse(body) as Chunk),
    fetch: ((_url: string, init: { body: string }) => {
      sent.push(JSON.parse(init.body) as Chunk);
      return server.status === "down" ? Promise.reject(new TypeError("Failed to fetch")) : Promise.resolve({ status: server.status });
    }) as unknown as typeof fetch,
  };
  start(bridge, rr);
  return {
    me,
    sent,
    left,
    server,
    bridge,
    doc,
    loc,
    recording: () => emit !== undefined,
    /** Something happens on the page. */
    happens: (n = 1, chars = 0) => emit?.({ type: 3, timestamp: now, data: { source: 3, n, more: "x".repeat(chars) } }),
    fire: (t: string) => on[t]?.forEach((f) => f()),
    /** The recorder's 10-second tick. */
    async tick() {
      now += 10_000;
      for (const t of ticks) if (t.ms === 10_000) t.f();
      await settle();
    },
    wait: (ms: number) => void (now += ms),
  };
}

const types = (c: Chunk | undefined) => c?.events.map((e) => e.type);

test("what one user did is never sent under the next user's id", async () => {
  const p = page();
  p.happens();
  // Signs out, and someone else signs in before the next flush.
  p.me.sid = "s2";
  p.me.uid = "bob";
  await p.tick();
  p.happens();
  await p.tick();
  const of = (sid: string) => p.sent.filter((c) => c.session_id === sid);
  assert.ok(of("s1").length > 0 && of("s1").every((c) => c.distinct_id === "anna"));
  assert.ok(of("s2").length > 0 && of("s2").every((c) => c.distinct_id === "bob"));
  // Bob's recording starts with its own picture of the page.
  assert.deepEqual(types(of("s2")[0])?.slice(0, 2), [4, 2]);
});

test("the events after a sign-out start the next recording, without waiting for the tick", async () => {
  const p = page();
  p.me.sid = "s2";
  p.me.uid = "bob";
  p.happens(1);
  p.happens(2);
  await p.tick();
  const mine = p.sent.filter((c) => c.distinct_id === "bob").flatMap((c) => c.events);
  assert.ok(mine.some((e) => (e.data as { n?: number }).n === 2));
});

test("a visitor who signs in during a session is recorded under that name", async () => {
  const p = page();
  p.me.uid = "anon-1";
  p.happens();
  p.me.uid = "anna";
  await p.tick();
  assert.deepEqual([...new Set(p.sent.map((c) => c.distinct_id))], ["anna"]);
});

test("a session that starts after a pause has its own draw, and nothing of the one before", async () => {
  const drawn: Record<string, boolean> = { s1: false, s2: true, s3: false };
  let me = { sid: "s1" };
  const p = page({ sampled: () => drawn[me.sid]! });
  me = p.me;
  p.happens(1);
  // Not drawn: kept in memory. The tab is left for longer than a session.
  p.doc.visibilityState = "hidden";
  p.fire("visibilitychange");
  assert.ok(!p.recording());
  p.wait(40 * 60_000);
  p.bridge.touch = () => void (p.me.sid = "s2");
  p.doc.visibilityState = "visible";
  p.fire("visibilitychange");
  await p.tick();
  assert.deepEqual([...new Set(p.sent.map((c) => c.session_id))], ["s2"], "s2 is drawn, s1 was not");
  assert.ok(!p.sent.flatMap((c) => c.events).some((e) => (e.data as { n?: number }).n === 1), "s1's events are not s2's");
  assert.deepEqual(types(p.sent[0]), [4, 2], "no idle mark: another replay");

  // And the other way round: s2 was recorded, s3 is not drawn.
  p.doc.visibilityState = "hidden";
  p.fire("visibilitychange");
  p.wait(40 * 60_000);
  p.bridge.touch = () => void (p.me.sid = "s3");
  p.doc.visibilityState = "visible";
  p.fire("visibilitychange");
  const before = p.sent.length;
  p.happens();
  await p.tick();
  assert.equal(p.sent.length, before, "nothing of s3 is sent");
});

test("the same session resumed goes on, with the gap marked", async () => {
  const p = page();
  await p.tick();
  p.doc.visibilityState = "hidden";
  p.fire("visibilitychange");
  p.wait(60_000);
  p.doc.visibilityState = "visible";
  p.fire("visibilitychange");
  await p.tick();
  assert.deepEqual(types(p.sent[p.sent.length - 1]), [5, 4, 2]);
});

test("a chunk the server could not take is sent again with its number, a refused one is not", async () => {
  for (const status of ["down", 503, 429] as const) {
    const p = page();
    p.server.status = status;
    await p.tick();
    const lost = p.sent[0]!;
    p.server.status = 200;
    await p.tick();
    assert.deepEqual(p.sent.slice(1), [lost], `${status}: the same chunk, whole`);
    await p.tick();
    assert.equal(p.sent.length, 2, "and not once more when it is stored");
  }
  const p = page();
  p.server.status = 413;
  await p.tick();
  await p.tick();
  assert.equal(p.sent.length, 1);
});

test("a server that stays down gets few requests, and is given up on", async () => {
  const p = page();
  p.server.status = "down";
  // One chunk a tick waits.
  for (let i = 0; i < 5; i++) {
    p.happens();
    await p.tick();
  }
  const before = p.sent.length;
  await p.tick();
  assert.equal(p.sent.length - before, 1, "one try a tick, not one a chunk");
  // An idle page: the chunks that wait run out of tries.
  for (let i = 0; i < 100; i++) await p.tick();
  const after = p.sent.length;
  for (let i = 0; i < 5; i++) await p.tick();
  assert.equal(p.sent.length, after);
});

test("a page that goes away hands over the chunks that wait", async () => {
  const p = page();
  p.server.status = "down";
  await p.tick();
  p.fire("pagehide");
  assert.deepEqual(p.left.map((c) => c.seq), [p.sent[0]!.seq]);
});

test("the chunks handed over leave room for the events, and the others wait", async () => {
  const p = page();
  p.server.status = "down";
  await p.tick();
  for (let i = 0; i < 8; i++) p.happens(i, 31_000);
  p.happens(8, 200_000);
  await p.tick();
  p.fire("pagehide");
  const size = p.left.reduce((n, c) => n + JSON.stringify(c).length, 0);
  assert.ok(size > 90_000 && size <= 128_000, `${size}`);
  // The page comes back, and the server too: the rest is sent, once.
  p.server.status = 200;
  const before = p.sent.length;
  for (let i = 0; i < 3; i++) await p.tick();
  const all = [...p.left, ...p.sent.slice(before)].flatMap((c) => c.events).filter((e) => e.type === 3);
  assert.deepEqual(all.map((e) => (e.data as { n: number }).n).sort(), [0, 1, 2, 3, 4, 5, 6, 7, 8]);
});

test("a chunk that is lost is followed by a new picture, once the server is back", async () => {
  const pictures = (p: ReturnType<typeof page>, from = 0) => p.sent.slice(from).filter((c) => types(c)?.includes(2)).length;
  // Lost for want of room: the oldest goes, and it is the picture.
  let p = page();
  p.server.status = "down";
  for (let i = 0; i < 5; i++) {
    p.happens(i, 300_000);
    await p.tick();
  }
  p.server.status = 200;
  let from = p.sent.length;
  for (let i = 0; i < 4; i++) await p.tick();
  assert.equal(pictures(p, from), 1, "one, not one a chunk");
  // Lost for want of tries.
  p = page();
  p.server.status = "down";
  for (let i = 0; i < 10; i++) await p.tick();
  p.server.status = 200;
  from = p.sent.length;
  p.happens();
  for (let i = 0; i < 4; i++) await p.tick();
  assert.equal(pictures(p, from), 1);
  // Not while the server refuses: the picture could be what is too large.
  p = page();
  p.server.status = "down";
  for (let i = 0; i < 10; i++) await p.tick();
  p.server.status = 413;
  from = p.sent.length;
  for (let i = 0; i < 4; i++) {
    p.happens();
    await p.tick();
  }
  assert.equal(pictures(p, from), 0);
  // Nothing lost: no other picture.
  p = page();
  p.server.status = "down";
  await p.tick();
  p.server.status = 200;
  from = p.sent.length;
  for (let i = 0; i < 4; i++) await p.tick();
  assert.equal(pictures(p, from), 1, "the first picture, sent again");
});

test("without consent nothing is recorded or sent; given again, it starts from a fresh picture", async () => {
  const p = page();
  p.server.status = "down";
  await p.tick();
  p.happens();
  p.me.ok = false;
  p.bridge.wake?.();
  assert.ok(!p.recording(), "stopped at once");
  p.server.status = 200;
  const before = p.sent.length;
  p.fire("mousemove");
  await p.tick();
  assert.ok(!p.recording());
  assert.equal(p.sent.length, before, "neither the buffer nor the chunk that waited");

  p.me.ok = true;
  p.fire("mousemove");
  assert.ok(p.recording());
  p.happens();
  await p.tick();
  const back = types(p.sent[p.sent.length - 1]) ?? [];
  assert.ok(back.indexOf(2) >= 0 && back.indexOf(2) < back.indexOf(3), `a full snapshot first: ${back}`);
});

test("a chunk that was being compressed when the visitor said no is not sent", async () => {
  const p = page();
  Object.defineProperty(globalThis, "CompressionStream", { value: Gzip, configurable: true, writable: true });
  const tick = p.tick();
  p.me.ok = false;
  await tick;
  // One that started later is done: so is the recorder's.
  await new Response(new Blob(["x"]).stream().pipeThrough(new Gzip("gzip"))).blob();
  for (let i = 0; i < 20; i++) await settle();
  assert.deepEqual(p.sent, []);
});

test("consent given again is followed by a recording, even before the visitor moves", async () => {
  const p = page();
  p.me.ok = false;
  p.bridge.wake?.();
  p.me.ok = true;
  await p.tick();
  assert.ok(p.recording());
});

test("a route change is written in the recording, without its query string", async () => {
  const p = page();
  p.happens();
  p.loc.href = "https://app.test/reports?token=abc";
  p.happens();
  p.happens();
  await p.tick();
  const marks = p.sent.flatMap((c) => c.events).filter((e) => e.type === 5);
  assert.deepEqual(marks.map((e) => e.data), [{ tag: "page", payload: { href: "https://app.test/reports" } }]);
  assert.ok(!JSON.stringify(p.sent).includes("token"));
});
