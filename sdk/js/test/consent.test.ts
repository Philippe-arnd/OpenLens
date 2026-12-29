// What waits for the visitor's yes, and what a no takes away (D-288).
import assert from "node:assert/strict";
import { test } from "node:test";

import { CONFIG, type Options, open, settled, storage } from "./page";

const AUTO = { ...CONFIG, autocapture: true };
const names = (events: { event: string }[]) => events.map((e) => e.event);
const FLAGS: Options["answer"] = (url) => (url.includes("/flags?") ? new Response('{"flags":["f"],"replay_rate":1}') : undefined);

test("before an answer nothing is kept nor asked; a yes sends what was held", async () => {
  const p = await open({ answer: FLAGS });
  p.sdk.init({ ...AUTO, consent: "pending" });
  p.sdk.identify("user-1", { role: "admin" });
  p.sdk.track("held");
  p.sdk.flush();
  await settled();
  assert.deepEqual(p.requests, []);
  assert.deepEqual(Object.keys(p.kept), []);

  p.sdk.setConsent(true);
  const sent = await p.events();
  assert.deepEqual(names(sent), ["$pageview", "$identify", "held"]);
  assert.equal(sent[2]?.distinct_id, "user-1");
  assert.equal(p.flags().at(-1)?.searchParams.get("distinct_id"), "user-1");
  assert.equal(p.sdk.isEnabled("f"), true);
  assert.equal(JSON.parse(p.kept.openlens_pk_t!).uid, "user-1");
  p.sdk.shutdown();
});

test("a visitor known from an earlier yes stays the same one after an answer that comes late", async () => {
  const before = await open();
  before.sdk.init(CONFIG);
  before.sdk.track("x");
  const [x] = await before.events("x");
  before.sdk.shutdown();
  const p = await open({ kept: before.kept });
  p.sdk.init({ ...AUTO, consent: "pending" });
  p.sdk.setConsent(true);
  assert.equal((await p.events("$pageview"))[0]?.distinct_id, x?.distinct_id);
  p.sdk.shutdown();
});

test("identify after a no is neither kept nor sent, and counts if the visitor accepts later", async () => {
  const p = await open();
  p.sdk.init({ ...AUTO, consent: "denied" });
  p.sdk.identify("user-42", { role: "admin", account: "acme" });
  await settled();
  assert.deepEqual(p.requests, []);
  assert.deepEqual(Object.keys(p.kept), []);

  // The first yes starts everything the page does.
  p.sdk.setConsent(true);
  const sent = await p.events();
  assert.deepEqual(names(sent), ["$pageview", "$identify"]);
  assert.equal(sent[1]?.properties.$anon_distinct_id, sent[0]?.distinct_id);
  assert.equal(sent[1]?.properties.$account, "acme");
  assert.ok(p.flags().length > 0);
  // The page going away sends the rest.
  p.sdk.track("last");
  p.fire("pagehide");
  await settled();
  assert.ok(p.requests.some((r) => r.body?.includes('"last"')));
  p.sdk.shutdown();
});

test("a no given before init holds, and a yes too", async () => {
  const no = await open({ kept: storage({ openlens_pk_t: '{"anon":"a","dims":{},"sid":"s","last":1,"uid":"user-1"}' }) });
  no.sdk.setConsent(false);
  no.sdk.init(AUTO);
  no.sdk.track("x");
  assert.deepEqual(await no.events(), []);
  assert.deepEqual(no.requests, []);
  assert.deepEqual(Object.keys(no.kept), []);
  no.sdk.shutdown();

  const yes = await open();
  yes.sdk.setConsent(true);
  yes.sdk.init({ ...AUTO, consent: "pending" });
  assert.deepEqual(names(await yes.events()), ["$pageview"]);
  yes.sdk.shutdown();
});

test("a no after a yes empties the browser, and a later yes is a new visitor", async () => {
  const p = await open({ answer: FLAGS, kept: storage({ theme: "dark", openlens_unsent: "[]", openlens_pk_t_survey_nps: "1" }) });
  p.sdk.init(AUTO);
  p.sdk.identify("user-1", { account: "acme" });
  const [view] = await p.events("$pageview");
  assert.ok(Object.keys(p.kept).length > 3);
  p.sdk.setConsent(false);
  await settled();
  assert.deepEqual(Object.keys(p.kept), ["theme"]);

  const sent = p.requests.length;
  p.sdk.track("refused");
  p.sdk.flush();
  assert.equal(p.requests.length, sent);
  p.sdk.setConsent(true);
  const again = (await p.events("$pageview"))[1];
  assert.ok(again, "a new session has its page view");
  assert.notEqual(again.distinct_id, view?.distinct_id);
  assert.notEqual(again.session_id, view?.session_id);
  assert.deepEqual(await p.events("refused"), []);
  p.sdk.shutdown();
});

test("the recorder hears both answers", async () => {
  const p = await open();
  p.sdk.init({ ...CONFIG, replay: true });
  const heard: boolean[] = [];
  const bridge = p.window.__openlensReplay as { wake?: () => void; allowed(): boolean };
  bridge.wake = () => heard.push(bridge.allowed());
  p.sdk.setConsent(false);
  assert.deepEqual(heard, [false]);
  p.sdk.setConsent(true);
  assert.equal(heard.at(-1), true);
  p.sdk.shutdown();
});

test("a request that fails after the no is not sent again, now or on the next visit", async () => {
  let fail = () => {};
  const p = await open({
    kept: storage({ openlens_unsent: JSON.stringify([{ url: "https://lens.example.com/capture?key=pk_t", body: '{"batch":[]}', at: Date.now() }]) }),
    answer: (url) => (url.includes("/capture?") ? new Promise((_, no) => (fail = ((f) => () => (f(), no(new Error("offline"))))(fail))) : undefined),
  });
  p.sdk.init(CONFIG);
  p.sdk.track("in_flight");
  p.sdk.flush();
  p.sdk.setConsent(false);
  fail();
  await settled();
  assert.deepEqual(Object.keys(p.kept), []);
  const before = p.requests.length;
  p.sdk.setConsent(true);
  p.sdk.flush();
  await settled();
  assert.ok(!p.requests.slice(before).some((r) => r.url.includes("/capture?")));
  p.sdk.shutdown();
});

test("a browser that asks not to be tracked, and a robot, are left alone even with a yes", async () => {
  for (const navigator of [{ doNotTrack: "1" }, { globalPrivacyControl: true }, { userAgent: "Mozilla/5.0 (compatible; Examplebot/2.1)" }]) {
    const p = await open({ navigator });
    p.sdk.init(AUTO);
    p.sdk.setConsent(true);
    p.sdk.identify("user-1");
    p.sdk.track("x");
    p.sdk.flush();
    await settled();
    assert.deepEqual(p.requests, [], JSON.stringify(navigator));
    assert.deepEqual(Object.keys(p.kept), []);
    p.sdk.shutdown();
  }
});
