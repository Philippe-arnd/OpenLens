// Who the events belong to: login, logout, another user, another tab.
import assert from "node:assert/strict";
import { test } from "node:test";

import { CONFIG, open, settled } from "./page";

const KEY = "openlens_pk_t";

test("a logout in one tab is a logout in the others", async () => {
  const a = await open();
  a.sdk.init(CONFIG);
  a.sdk.identify("user-1", { role: "admin" });
  // The other tab loads with the same storage, then this one logs out.
  const b = await open({ kept: a.kept });
  b.sdk.init(CONFIG);
  b.sdk.track("before");
  a.sdk.reset();
  b.sdk.track("after");
  const [before, after] = [await b.events("before"), await b.events("after")];
  assert.equal(before[0]?.distinct_id, "user-1");
  assert.notEqual(after[0]?.distinct_id, "user-1");
  assert.equal(after[0]?.properties.$role, undefined);
  assert.equal(JSON.parse(b.kept[KEY]!).uid, undefined, "nor saved back");
  a.sdk.shutdown();
  b.sdk.shutdown();
});

test("a cookieless logout keeps the placeholder the server turns into the daily id", async () => {
  const p = await open();
  p.sdk.init({ ...CONFIG, cookieless: true });
  p.sdk.identify("user-1");
  p.sdk.reset();
  p.sdk.track("after");
  const [e] = await p.events("after");
  assert.equal(e?.distinct_id, "$cookieless");
  assert.equal(e?.session_id, "$cookieless");
  assert.deepEqual(Object.keys(p.kept), []);
  p.sdk.shutdown();
});

test("a logout drops the user's flags and asks for the visitor's", async () => {
  const p = await open({
    answer: (url) =>
      url.includes("/flags?") ? new Response(JSON.stringify(url.includes("distinct_id=user-1") ? { flags: ["beta"], variants: { beta: "b" } } : { flags: ["open"] })) : undefined,
  });
  p.sdk.init(CONFIG);
  p.sdk.identify("user-1");
  await settled();
  assert.equal(p.sdk.isEnabled("beta"), true);
  p.sdk.reset();
  assert.equal(p.sdk.isEnabled("beta"), false);
  assert.equal(p.sdk.variant("beta"), null);
  assert.equal(p.kept[`${KEY}_flags`], "[]");
  await settled();
  assert.equal(p.sdk.isEnabled("open"), true);
  p.sdk.shutdown();
});

test("another user takes over nothing of the one before", async () => {
  const p = await open();
  p.sdk.init(CONFIG);
  p.sdk.identify("staff", { internal: true, account: "acme" });
  p.sdk.identify("staff", { role: "admin" });
  p.sdk.track("staff_event");
  p.sdk.identify("customer", { role: "owner" });
  p.sdk.track("customer_event");
  // The same user's traits still add up.
  const [staff] = await p.events("staff_event");
  assert.equal(staff?.properties.$internal, true);
  assert.equal(staff?.properties.$role, "admin");
  const [customer] = await p.events("customer_event");
  assert.equal(customer?.properties.$internal, undefined);
  assert.equal(customer?.properties.$account, undefined);
  assert.equal(customer?.properties.$role, "owner");
  // One session, so one recording, is one person's.
  assert.equal((await p.events("$identify"))[1]?.session_id, staff?.session_id);
  assert.notEqual(customer?.session_id, staff?.session_id);
  p.sdk.shutdown();
});

test("a late answer for the visitor does not replace the user's flags", async () => {
  let visitor = (_: Response) => {};
  const p = await open({
    answer: (url) => {
      if (!url.includes("/flags?")) return undefined;
      return url.includes("distinct_id=user-1") ? new Response('{"flags":["mine"]}') : new Promise((r) => (visitor = r));
    },
  });
  p.sdk.init(CONFIG);
  p.sdk.identify("user-1");
  await settled();
  assert.equal(p.sdk.isEnabled("mine"), true);
  visitor(new Response('{"flags":["theirs"]}'));
  await settled();
  assert.equal(p.sdk.isEnabled("mine"), true);
  assert.equal(p.sdk.isEnabled("theirs"), false);
  p.sdk.shutdown();
});

test("a name goes on $identify only when it is given, and is never kept on the device", async () => {
  const p = await open();
  p.sdk.init(CONFIG);
  p.sdk.identify("user-1", { role: "admin", name: "Not sent" } as Parameters<typeof p.sdk.identify>[1]);
  p.sdk.identify("user-1", { role: "admin", display_name: "Lena Fischer" });
  p.sdk.identify("user-1", { role: "admin" });
  p.sdk.identify("user-1", { role: "admin", display_name: "" });
  p.sdk.track("used");
  const sent = await p.events();
  const given = sent.filter((e) => e.event === "$identify").map((e) => e.properties.$display_name);
  assert.deepEqual(given, [undefined, "Lena Fischer", undefined, ""], "an empty one takes the name away");
  assert.doesNotMatch(JSON.stringify(sent.filter((e) => e.event !== "$identify")), /Lena/);
  assert.doesNotMatch(JSON.stringify(p.kept), /Lena/);
  assert.doesNotMatch(JSON.stringify(sent), /Not sent/);
  p.sdk.shutdown();
});
