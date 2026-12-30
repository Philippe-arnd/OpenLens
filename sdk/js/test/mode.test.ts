// The two modes (#1233, D-295, D-296): what the anonymous one sends and
// keeps, and what a switch leaves on each side.
import assert from "node:assert/strict";
import { mock, test } from "node:test";

import { CONFIG, type Options, type Page, open, settled, storage } from "./page";

const KEY = "openlens_pk_t";
const LENS = "https://lens.example.com";
const AUTO = { ...CONFIG, autocapture: true, replay: true } as const;
const ANONYMOUS = { ...AUTO, mode: "anonymous" } as const;
const DETAILED = { ...AUTO, mode: "detailed" } as const;
const FLAGS: Options["answer"] = (url) => (url.includes("/flags?") ? new Response('{"flags":["f"],"replay_rate":1}') : undefined);
const names = (events: { event: string }[]) => events.map((e) => e.event);

/** All a page sent: addresses, bodies and headers. */
const wire = (p: Page) => JSON.stringify(p.requests.map((r) => [r.url, r.body, r.headers && [...new Headers(r.headers)]]));

/** A browser as 0.19.1 left it: a known user, `ago` ms after the last use. */
const from0191 = (ago = 1000) =>
  storage({
    theme: "dark",
    [KEY]: JSON.stringify({ anon: "a-1", uid: "user-1", dims: { role: "admin", account: "acme" }, sid: "s-1", last: Date.now() - ago, ih: "h", iday: "2026-12-01" }),
    [`${KEY}_flags`]: '["mine"]',
    [`${KEY}_variants`]: "{}",
    [`${KEY}_rate`]: "1",
    [`${KEY}_srate`]: "1",
    [`${KEY}_survey_nps`]: "1",
    [`${KEY}_mood`]: "1",
    "openlens_rseq_s-1": "4",
    openlens_unsent: JSON.stringify([{ url: `${LENS}/r?key=pk_t`, body: '{"distinct_id":"user-1","events":["parked"]}', at: Date.now() }]),
  });

test("an advert's click id is sent in the detailed mode only", async () => {
  const landing = async (options: Record<string, unknown>) => {
    const p = await open({ url: "https://app.example.com/?utm_term=sale&gclid=Cj0K-7" });
    p.sdk.init({ ...CONFIG, autocapture: true, ...options });
    const { $current_url, $gclid } = (await p.events())[0]!.properties;
    p.sdk.shutdown();
    return [$current_url, $gclid];
  };
  const one = ["https://app.example.com/?utm_term=sale&gclid=1", "1"];
  assert.deepEqual(await landing({ mode: "anonymous" }), one);
  assert.deepEqual(await landing({ cookieless: true }), one);
  assert.deepEqual(await landing({}), ["https://app.example.com/?utm_term=sale&gclid=Cj0K-7", "Cj0K-7"]);
});

test("anonymous: somebody is signed in, and nothing says who", async () => {
  const p = await open({ answer: FLAGS });
  p.sdk.init(ANONYMOUS);
  p.sdk.track("visited");
  p.sdk.identify("user-1", { role: "admin", account: "acme", plan: "pro", seats: 7, created_at: "2020-02-02", properties: { beta: "yes" } });
  p.sdk.track("used");
  p.sdk.reset();
  p.sdk.track("left");
  const sent = await p.events();
  assert.deepEqual(names(sent), ["$pageview", "visited", "used", "left"]);
  // What waited for the login is that person's too (#1234).
  assert.deepEqual(sent.map((e) => e.distinct_id), ["$cookieless_user", "$cookieless_user", "$cookieless_user", "$cookieless"]);
  assert.ok(sent.every((e) => e.session_id === "$cookieless"));
  assert.ok(p.flags().length > 0 && p.flags().every((u) => u.searchParams.get("distinct_id")!.startsWith("$cookieless")));
  assert.doesNotMatch(wire(p), /user-1|admin|acme|"pro"|2020-02-02|beta|x-openlens-session/);
  assert.deepEqual([Object.keys(p.kept), Object.keys(sessionStorage)], [[], []]);
  assert.equal(p.window.__openlensReplay, undefined);
  p.sdk.shutdown();
});

test("anonymous: the page view that waits is the user's, what was sent or belongs to the team stays a visitor's", async () => {
  const p = await open();
  p.sdk.init(ANONYMOUS);
  p.sdk.track("sent");
  const before = await p.events();
  p.sdk.track("waiting", { distinct_id: "$cookieless", note: '"distinct_id":"$cookieless"' });
  p.sdk.identify("user-1");
  const [waiting] = await p.events("waiting");
  assert.ok(before.every((e) => e.distinct_id === "$cookieless"));
  assert.equal(waiting?.distinct_id, "$cookieless_user");
  assert.deepEqual([waiting?.properties.distinct_id, waiting?.properties.note], ["$cookieless", '"distinct_id":"$cookieless"']);
  assert.doesNotMatch(wire(p), /user-1/);
  p.sdk.shutdown();

  const team = await open();
  team.sdk.init(ANONYMOUS);
  team.sdk.identify("staff", { internal: true });
  assert.ok((await team.events()).every((e) => e.distinct_id === "$cookieless"));
  team.sdk.shutdown();
});

test("anonymous: the team stays out of the users, however it is named", async () => {
  const p = await open();
  p.sdk.init(ANONYMOUS);
  p.sdk.identify("staff", { internal: true });
  p.sdk.identify("staff", { role: "admin" });
  p.sdk.track("tested");
  p.sdk.identify("customer", {});
  p.sdk.track("used");
  const [tested] = await p.events("tested");
  assert.equal(tested?.distinct_id, "$cookieless");
  assert.equal(tested?.properties.$internal, undefined);
  assert.equal((await p.events("used"))[0]?.distinct_id, "$cookieless_user");
  p.sdk.shutdown();
});

test("anonymous: a browser that holds the data of 0.19.1 is emptied, and none of it is sent", async () => {
  for (const consent of ["granted", "pending", "denied"] as const) {
    const p = await open({ kept: from0191() });
    p.sdk.init({ ...ANONYMOUS, consent });
    assert.deepEqual(Object.keys(p.kept), ["theme"], consent);
    p.sdk.track("used");
    const sent = await p.events();
    if (consent === "granted") assert.equal(sent.at(-1)?.distinct_id, "$cookieless_user");
    else assert.deepEqual(p.requests, []);
    p.fire("pagehide");
    await settled();
    assert.doesNotMatch(wire(p), /user-1|acme|parked|s-1|mine/);
    assert.deepEqual(Object.keys(p.kept), ["theme"]);
    p.sdk.shutdown();
  }
});

test("to detailed and back, without a reload", async () => {
  const p = await open({ answer: FLAGS });
  p.sdk.init(ANONYMOUS);
  p.sdk.identify("user-1", { role: "admin" });
  p.sdk.track("before");
  await p.events();

  p.sdk.setMode("detailed");
  p.sdk.track("during");
  const [login] = await p.events("$identify");
  const [during] = await p.events("during");
  assert.equal(login?.distinct_id, "user-1");
  assert.equal(login?.properties.$role, "admin");
  // Linked to the visitor the detailed mode began with, not to the day's.
  assert.doesNotMatch(String(login?.properties.$anon_distinct_id), /cookieless/);
  assert.notEqual(during?.session_id, "$cookieless");
  assert.equal(JSON.parse(p.kept[KEY]!).uid, "user-1");
  const recorder = p.window.__openlensReplay as { allowed(): boolean; wake?: () => void };
  assert.equal(recorder.allowed(), true);

  // Not sent yet: dropped.
  p.sdk.track("unsent");
  const heard: boolean[] = [];
  recorder.wake = () => heard.push(recorder.allowed());
  p.sdk.setMode("anonymous");
  assert.deepEqual([heard.at(-1), Object.keys(p.kept)], [false, []]);
  // The flags were that user's, until the server answers for the day's id.
  assert.equal(p.sdk.isEnabled("f"), false);
  await settled();
  p.sdk.track("after");
  p.sdk.flush();
  await settled();
  const sent = await p.events();
  assert.deepEqual(names(sent).filter((n) => !n.startsWith("$")), ["before", "during", "after"]);
  assert.equal(sent.at(-1)?.distinct_id, "$cookieless_user");
  assert.equal(sent.at(-1)?.properties.$role, undefined);
  assert.equal(sent.at(-1)?.properties.$flags, "f");
  p.fire("pagehide");
  assert.deepEqual(Object.keys(p.kept), []);
  p.sdk.shutdown();
});

test("a request that fails after the switch does not bring back what was seen in detail", async () => {
  let fail: () => void = () => {};
  let away = true;
  const p = await open({ kept: from0191(), answer: (url) => (away && !url.includes("/flags?") ? new Promise((_, no) => (fail = ((f) => () => (f(), no(new Error("offline"))))(fail))) : undefined) });
  p.sdk.init({ ...DETAILED, autocapture: false });
  p.sdk.track("seen");
  p.sdk.flush();
  p.sdk.setMode("anonymous");
  const before = p.requests.length;
  away = false;
  fail();
  await settled();
  p.sdk.flush();
  p.fire("pagehide");
  await settled();
  assert.doesNotMatch(JSON.stringify(p.requests.slice(before)), /seen|parked|user-1/);
  assert.deepEqual(Object.keys(p.kept), ["theme"]);
  p.sdk.shutdown();
});

test("an app that reads the choice just after init counts the page once, for the visitor it knew", async () => {
  const p = await open({ kept: from0191(), answer: FLAGS });
  p.sdk.init(ANONYMOUS);
  p.sdk.track("signed_up");
  p.sdk.setMode("detailed");
  const sent = await p.events();
  assert.deepEqual(sent.map((e) => [e.event, e.distinct_id]), [["signed_up", "$cookieless_user"], ["$pageview", "user-1"]]);
  assert.equal(sent[1]?.session_id, "s-1", "the same session, so the same recording");
  assert.equal(p.kept["openlens_rseq_s-1"], "4", "and its chunks go on");
  assert.equal(p.kept[`${KEY}_survey_nps`], "1");
  // What the page before could not send was seen in detail, and is.
  assert.ok(p.requests.some((r) => r.body?.includes("parked")));
  p.sdk.shutdown();
});

test("the detailed mode finds the flags the browser kept, before the server answers", async () => {
  const p = await open({ kept: from0191(), answer: (url) => (url.includes("/flags?") ? new Response("", { status: 503 }) : undefined) });
  p.sdk.init(ANONYMOUS);
  assert.equal(p.sdk.isEnabled("mine"), false);
  p.sdk.setMode("detailed");
  assert.equal(p.sdk.isEnabled("mine"), true);
  const [view] = await p.events("$pageview");
  assert.deepEqual([view?.distinct_id, view?.properties.$flags], ["user-1", "mine"]);
  p.sdk.shutdown();
});

test("the pages seen before the one that changes the mode stay, for a visitor", async () => {
  for (const consent of ["granted", "pending"] as const) {
    const p = await open({ url: "https://app.example.com/?utm_source=news" });
    p.sdk.init({ ...ANONYMOUS, consent });
    // Back on the first page in the end: it counts again, its first view stays.
    for (const to of ["/pricing", "/"]) {
      history.pushState(null, "", to);
      await new Promise((r) => setTimeout(r, 5));
    }
    p.sdk.track("$vital", { $name: "LCP", $pathname: "/pricing" });
    p.sdk.track("$vital", { $name: "CLS", $pathname: "/" });
    p.sdk.setMode("detailed");
    p.sdk.setConsent(true);
    const seen = (await p.events()).map((e) => [e.event, e.properties.$pathname, e.distinct_id === "$cookieless"]);
    assert.deepEqual(
      seen,
      [
        ["$pageview", "/", true],
        ["$scroll", "/", true],
        ["$pageview", "/pricing", true],
        ["$scroll", "/pricing", true],
        ["$vital", "/pricing", true],
        ["$pageview", "/", false],
      ],
      consent,
    );
    p.sdk.shutdown();
  }
});

test("nobody is found again after a logout in the anonymous mode", async () => {
  for (const dims of [{}, { internal: true }]) {
    const p = await open();
    p.sdk.init(DETAILED);
    p.sdk.identify("user-1", dims);
    await p.events();
    p.sdk.setMode("anonymous");
    p.sdk.reset();
    p.sdk.setMode("detailed");
    p.sdk.track("after");
    const [after] = await p.events("after");
    assert.doesNotMatch(String(after?.distinct_id), /user-1|cookieless/);
    assert.equal(JSON.parse(p.kept[KEY]!).uid, undefined);
    p.sdk.shutdown();
  }
  // Nor the flags, when the server gives no others.
  const theirs = await open({ kept: from0191(), answer: (url) => (url.includes("/flags?") ? new Response("", { status: 503 }) : undefined) });
  theirs.sdk.init(ANONYMOUS);
  theirs.sdk.identify("user-1");
  theirs.sdk.reset();
  theirs.sdk.setMode("detailed");
  await theirs.events();
  assert.equal(theirs.kept[`${KEY}_flags`], undefined);
  theirs.sdk.shutdown();
  // A visitor nobody signed in stays the same one, though some apps call
  // `reset` on every page without a login.
  const kept = storage({ [KEY]: '{"anon":"a-1","dims":{},"sid":"s-1","last":1}' });
  const p = await open({ kept });
  p.sdk.init(ANONYMOUS);
  p.sdk.reset();
  p.sdk.setMode("detailed");
  p.sdk.track("after");
  assert.equal((await p.events("after"))[0]?.distinct_id, "a-1");
  p.sdk.shutdown();
});

test("a logout in the anonymous mode is one in the other tabs too", async () => {
  const a = await open();
  a.sdk.init(DETAILED);
  a.sdk.identify("user-1");
  await a.events();
  const b = await open({ kept: a.kept });
  b.sdk.init(DETAILED);
  b.sdk.identify("user-1");
  await b.events();
  a.sdk.setMode("anonymous");
  await settled();
  b.sdk.track("there");
  assert.equal((await b.events("there"))[0]?.distinct_id, "$cookieless_user");
  a.sdk.reset();
  await settled();
  b.sdk.track("left");
  assert.equal((await b.events("left"))[0]?.distinct_id, "$cookieless");
  // Somebody else, on the same screen, does not find them again.
  b.sdk.setMode("detailed");
  b.sdk.track("after");
  assert.doesNotMatch(String((await b.events("after"))[0]?.distinct_id), /user-1|cookieless/);
  assert.equal(JSON.parse(b.kept[KEY]!).uid, undefined);
  a.sdk.shutdown();
  b.sdk.shutdown();
});

test("a logout just before the anonymous mode is one in the other tabs too", async () => {
  // The browser tells the removal before or after the tabs tell the mode, and
  // the other tab has sent its `$identify` or not.
  for (const first of ["storage", "mode"]) {
    for (const sent of [true, false]) {
      const a = await open();
      a.sdk.init(DETAILED);
      a.sdk.identify("user-1");
      const b = await open({ kept: a.kept });
      b.sdk.init(DETAILED);
      b.sdk.identify("user-1", { role: "admin" });
      if (sent) await b.events();
      const emptied = () => b.fire("storage", undefined, { key: KEY, newValue: null });

      a.sdk.reset();
      a.sdk.setMode("anonymous");
      if (first === "storage") emptied();
      await settled();
      if (first === "mode") emptied();
      b.sdk.track("left");
      assert.equal((await b.events("left"))[0]?.distinct_id, "$cookieless", `${first} ${sent}`);
      // Nor does the detailed mode find them again.
      b.sdk.setMode("detailed");
      b.sdk.track("after");
      assert.doesNotMatch(String((await b.events("after"))[0]?.distinct_id), /user-1|cookieless/);
      assert.equal(JSON.parse(b.kept[KEY]!).uid, undefined);
      a.sdk.shutdown();
      b.sdk.shutdown();
    }
  }
});

test("the other open tabs follow, both ways", async () => {
  // The browser tells the removal before or after the tabs tell the mode.
  for (const first of ["storage", "mode"]) {
    const a = await open();
    a.sdk.init(DETAILED);
    a.sdk.identify("user-1");
    const b = await open({ kept: a.kept });
    b.sdk.init(DETAILED);
    b.sdk.identify("user-1");
    await b.events();
    const emptied = () => b.fire("storage", undefined, { key: KEY, newValue: null });

    b.sdk.track("unsent");
    a.sdk.setMode("anonymous");
    if (first === "storage") emptied();
    await settled();
    if (first === "mode") emptied();
    b.sdk.track("hidden");
    assert.equal((await b.events("hidden"))[0]?.distinct_id, "$cookieless_user", first);
    assert.deepEqual(await b.events("unsent"), []);
    assert.deepEqual(Object.keys(b.kept), []);

    // Somebody else signs in there, and chooses the detailed mode.
    a.sdk.identify("user-2");
    a.sdk.setMode("detailed");
    await settled();
    b.sdk.track("shown");
    const [shown] = await b.events("shown");
    assert.equal(shown?.distinct_id, "user-2");
    assert.equal(shown?.session_id, JSON.parse(a.kept[KEY]!).sid);
    assert.equal((await b.events("$pageview")).length, 1, "that page was not opened again");
    a.sdk.shutdown();
    b.sdk.shutdown();
  }
});

test("a tab that follows to the detailed mode keeps the page view it did not send yet", async () => {
  const a = await open();
  a.sdk.init(ANONYMOUS);
  a.sdk.identify("user-1");
  const b = await open({ kept: a.kept });
  b.sdk.init(ANONYMOUS);
  await settled();
  a.sdk.setMode("detailed");
  await settled();
  // It was seen before the change, and nobody opens that page again.
  assert.deepEqual((await b.events("$pageview")).map((e) => e.distinct_id), ["$cookieless"]);
  b.sdk.track("used");
  assert.equal((await b.events("used"))[0]?.distinct_id, "user-1");
  a.sdk.shutdown();
  b.sdk.shutdown();
});

test("a tab opened in the anonymous mode empties the browser: the others turn anonymous, they do not stop", async () => {
  const a = await open();
  a.sdk.init(DETAILED);
  await a.events();
  const b = await open({ kept: a.kept });
  b.sdk.init(ANONYMOUS);
  a.fire("storage", undefined, { key: KEY, newValue: null });
  await settled();
  a.sdk.track("still");
  assert.equal((await a.events("still"))[0]?.distinct_id, "$cookieless");
  // A tab that did not hear in time writes its state: nobody chose anything.
  b.fire("storage", undefined, { key: KEY, newValue: '{"anon":"a-1","dims":{},"sid":"s-1","last":1}' });
  b.sdk.track("other");
  assert.equal((await b.events("other"))[0]?.distinct_id, "$cookieless");
  a.sdk.shutdown();
  b.sdk.shutdown();
});

test("a no wins over the mode, here and in the other tabs", async () => {
  const a = await open();
  a.sdk.init(ANONYMOUS);
  const b = await open({ kept: a.kept });
  b.sdk.init(ANONYMOUS);
  await b.events();
  a.sdk.setConsent(false);
  await settled();
  const sent = b.requests.length;
  // Neither a mode chosen there nor here is a yes.
  a.sdk.setMode("detailed");
  await settled();
  b.sdk.setMode("anonymous");
  await settled();
  a.sdk.identify("user-1");
  for (const p of [a, b]) {
    p.sdk.track("refused");
    p.sdk.flush();
    p.fire("pagehide");
  }
  await settled();
  assert.equal(b.requests.length, sent);
  assert.doesNotMatch(wire(a), /refused|user-1/);
  assert.deepEqual(Object.keys(a.kept), []);

  a.sdk.setConsent(true);
  await settled();
  b.sdk.track("accepted");
  assert.equal((await b.events("accepted")).length, 1);
  a.sdk.shutdown();
  b.sdk.shutdown();
});

test("a page that starts costs the other tabs nothing of what they did not send", async () => {
  // The browser tells the removal before or after the tabs tell the mode.
  for (const first of ["storage", "mode"]) {
    const a = await open();
    a.sdk.init(DETAILED);
    a.sdk.identify("user-1");
    a.sdk.track("unsent");
    // The app reads the choice after `init`, on every page.
    const b = await open({ kept: a.kept });
    b.sdk.init(ANONYMOUS);
    const emptied = () => a.fire("storage", undefined, { key: KEY, newValue: null });
    if (first === "storage") emptied();
    await settled();
    if (first === "mode") emptied();
    b.sdk.setMode("detailed");
    await settled();
    a.sdk.track("after");
    const sent = await a.events();
    assert.deepEqual(names(sent), ["$pageview", "$identify", "unsent", "after"], first);
    assert.deepEqual(sent.slice(1).map((e) => e.distinct_id), ["user-1", "user-1", "user-1"], first);
    a.sdk.shutdown();
    b.sdk.shutdown();
  }
  // It starts with the visitor's no: nothing more leaves the others.
  const a = await open();
  a.sdk.init(DETAILED);
  a.sdk.track("unsent");
  const b = await open({ kept: a.kept });
  b.sdk.setConsent(false);
  b.sdk.init(ANONYMOUS);
  await settled();
  assert.deepEqual(await a.events(), []);
  a.sdk.shutdown();
  b.sdk.shutdown();
});

test("another tab that goes back to the detailed mode goes on with the same recording", async () => {
  const a = await open({ kept: from0191() });
  a.sdk.init(DETAILED);
  const b = await open({ kept: a.kept });
  b.sdk.init(DETAILED);
  await b.events();
  a.sdk.setMode("anonymous");
  await settled();
  assert.deepEqual(Object.keys(b.kept), ["theme"]);
  b.sdk.setMode("detailed");
  assert.equal(JSON.parse(b.kept[KEY]!).sid, "s-1");
  // From 0, its chunks would take the place of the first ones.
  assert.equal(b.kept["openlens_rseq_s-1"], "4");
  assert.equal(b.kept[`${KEY}_survey_nps`], "1");
  a.sdk.shutdown();
  b.sdk.shutdown();
});

test("a tab stopped by a no waits for a yes, not for a page that starts", async () => {
  for (const config of [ANONYMOUS, DETAILED]) {
    const a = await open();
    a.sdk.init(DETAILED);
    const b = await open({ kept: a.kept });
    b.sdk.init(DETAILED);
    await b.events();
    a.sdk.setConsent(false);
    b.fire("storage", undefined, { key: KEY, newValue: null });
    await settled();
    const sent = b.requests.length;

    const c = await open({ kept: a.kept });
    c.sdk.init(config);
    await settled();
    c.sdk.setMode("detailed");
    b.fire("storage", undefined, { key: KEY, newValue: c.kept[KEY] });
    await settled();
    b.sdk.track("refused");
    b.sdk.flush();
    await settled();
    assert.equal(b.requests.length, sent, config.mode);

    c.sdk.setConsent(true);
    await settled();
    b.sdk.track("accepted");
    assert.equal((await b.events("accepted")).length, 1, config.mode);
    assert.deepEqual(await b.events("refused"), []);
    for (const p of [a, b, c]) p.sdk.shutdown();
  }
});

test("Do Not Track and Global Privacy Control win over the detailed mode", async () => {
  for (const navigator of [{ doNotTrack: "1" }, { globalPrivacyControl: true }]) {
    const p = await open({ navigator, kept: from0191() });
    p.sdk.init(ANONYMOUS);
    p.sdk.setMode("detailed");
    p.sdk.identify("user-1");
    p.sdk.setConsent(true);
    p.sdk.track("x");
    p.sdk.flush();
    await settled();
    assert.deepEqual(p.requests, []);
    assert.deepEqual(Object.keys(p.kept), ["theme"]);
    p.sdk.shutdown();
  }
});

test("a mode chosen before the answer or before init holds", async () => {
  const p = await open({ kept: from0191() });
  p.sdk.init({ ...ANONYMOUS, consent: "pending" });
  p.sdk.setMode("detailed");
  assert.deepEqual([Object.keys(p.kept), p.requests], [["theme"], []]);
  p.sdk.setConsent(true);
  assert.deepEqual((await p.events()).map((e) => [e.event, e.distinct_id, e.session_id]), [["$pageview", "user-1", "s-1"]]);
  p.sdk.shutdown();

  const early = await open({ kept: from0191() });
  early.sdk.setMode("anonymous");
  early.sdk.init(DETAILED);
  early.sdk.track("x");
  assert.equal((await early.events("x"))[0]?.distinct_id, "$cookieless_user");
  early.sdk.shutdown();

  // A word nobody knows allows nothing more, nor does `data-mode=""`.
  for (const mode of ["Detailed", ""]) {
    const typo = await open();
    typo.sdk.init({ ...AUTO, mode: mode as "detailed" });
    typo.sdk.track("x");
    assert.equal((await typo.events("x"))[0]?.distinct_id, "$cookieless", mode);
    typo.sdk.shutdown();
  }
});

test("an app without a mode opens no channel and works as before", async () => {
  const p = await open();
  let opened = 0;
  const Channel = p.window.BroadcastChannel as new (n: string) => object;
  p.window.BroadcastChannel = class extends Channel {
    constructor(n: string) {
      super(n);
      opened++;
    }
  };
  p.sdk.init(CONFIG);
  p.sdk.identify("user-1");
  await p.events();
  assert.equal(opened, 0);
  // The `cookieless` option keeps sending what `identify` is given.
  p.sdk.shutdown();
  const c = await open();
  c.sdk.init({ ...CONFIG, cookieless: true });
  c.sdk.identify("user-1", { role: "admin" });
  const [login] = await c.events("$identify");
  assert.deepEqual([login?.distinct_id, login?.properties.$role], ["user-1", "admin"]);
  c.sdk.shutdown();
});

test("anonymous: no survey, since the browser cannot know it was answered", async () => {
  const p = await open({
    answer: (url) => (url.includes("/flags?") ? new Response('{"surveys":[{"key":"nps","question":"?","kind":"rating","choices":[],"trigger":"$pageview"}]}') : undefined),
  });
  p.window.__openlensSurvey = undefined;
  p.sdk.init(ANONYMOUS);
  await settled();
  p.sdk.track("$pageview");
  assert.equal(p.window.__openlensSurvey, undefined);
  p.sdk.setMode("detailed");
  await settled();
  assert.ok(p.window.__openlensSurvey);
  p.sdk.shutdown();
});

test("a survey about to show does not once the mode is anonymous, and is asked later", async () => {
  const p = await open({
    answer: (url) => (url.includes("/flags?") ? new Response('{"surveys":[{"key":"nps","question":"?","kind":"rating","choices":[],"trigger":"$pageview"}]}') : undefined),
  });
  let shown = 0;
  p.window.__openlensSurveyShow = () => shown++;
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    p.sdk.init({ ...DETAILED, replay: false });
    await settled();
    p.sdk.setMode("anonymous");
    mock.timers.tick(1200);
    assert.equal(shown, 0);
    p.sdk.setMode("detailed");
    await settled();
    mock.timers.tick(1200);
    assert.equal(shown, 1);
  } finally {
    mock.timers.reset();
    delete p.window.__openlensSurveyShow;
  }
  p.sdk.shutdown();
});

test("the app's own requests say that the person is anonymous, and nothing else", async () => {
  const p = await open();
  const said = async (url = "https://app.example.com/data") => {
    await fetch(url);
    return p.requests.filter((r) => r.url === url).at(-1)?.headers?.get("x-openlens-session") ?? null;
  };
  // It asks the app's server to say less, so it waits for no answer.
  p.sdk.init({ ...ANONYMOUS, consent: "pending" });
  p.sdk.identify("user-1", { role: "admin" });
  assert.equal(await said(), "$anonymous");
  assert.equal(await said("https://other.example.com/data"), null);
  p.sdk.setConsent(false);
  assert.equal(await said(), "$anonymous");
  p.sdk.setConsent(true);
  p.sdk.setMode("detailed");
  const session = await said();
  assert.equal(session, (await p.events("$pageview")).at(-1)?.session_id);
  assert.notEqual(session, "$cookieless");
  p.sdk.shutdown();

  // Nor does it say anything where the SDK never started to measure.
  for (const [options, more] of [[{ navigator: { doNotTrack: "1" } }, {}], [{ navigator: { globalPrivacyControl: true } }, {}], [{}, { consent: "denied" }], [{}, { autocapture: false }]] as const) {
    const quiet = await open(options);
    quiet.sdk.init({ ...ANONYMOUS, ...more });
    await fetch("https://app.example.com/data");
    const app = quiet.requests.filter((r) => r.url === "https://app.example.com/data");
    assert.deepEqual(app.map((r) => r.headers?.get("x-openlens-session") ?? null), [null]);
    quiet.sdk.shutdown();
  }

  // The `cookieless` option names who is signed in: it says nothing here.
  const c = await open();
  c.sdk.init({ ...AUTO, cookieless: true });
  await fetch("https://app.example.com/data");
  assert.equal(c.requests.at(-1)?.headers?.get("x-openlens-session") ?? null, null);
  c.sdk.shutdown();
});
