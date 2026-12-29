// Whose key it is, and where a recording shows a page (S13, S35), under
// `node --test`.
import assert from "node:assert/strict";
import { test } from "node:test";

import { keepDrawn, needsFocus, pictureOf, takesKey } from "../src/player-rules";

test("a key typed in a field, or Space on a button, is not the player's", () => {
  for (const key of [" ", "j", "k", "l", "z", "ArrowLeft"]) {
    for (const t of [{ tagName: "TEXTAREA" }, { tagName: "SELECT" }, { tagName: "INPUT", type: "text" }, { tagName: "DIV", isContentEditable: true }]) {
      assert.ok(takesKey(t, key), `${t.tagName} ${key}`);
    }
    // Nothing focused, or the seek bar: the player's shortcuts.
    assert.ok(!takesKey({ tagName: "BODY" }, key), key);
    assert.ok(!takesKey({ tagName: "INPUT", type: "range" }, key), key);
  }
  assert.ok(takesKey({ tagName: "BUTTON" }, " "));
  assert.ok(!takesKey({ tagName: "BUTTON" }, "j"));
});

test("a key that types a character needs the focus in the player", () => {
  for (const key of ["j", "k", "l", "z", "+", "-"]) assert.ok(needsFocus(key), key);
  for (const key of [" ", "ArrowLeft", "ArrowRight"]) assert.ok(!needsFocus(key), key);
});

const T = 1_000_000;
const meta = (t: number, href: string) => ({ type: 4, timestamp: T + t, data: { href, width: 1280, height: 800 } });
const full = (t: number) => ({ type: 2, timestamp: T + t, data: {} });
const change = (t: number) => ({ type: 3, timestamp: T + t, data: { source: 0 } });
const routed = (t: number, href: string) => ({ type: 5, timestamp: T + t, data: { tag: "page", payload: { href } } });

test("the picture of a page is taken while the recording shows it", () => {
  const events = [
    meta(0, "https://app.test/home"),
    full(5),
    routed(10_000, "https://app.test/reports"),
    change(10_050),
    routed(60_000, "https://app.test/home"),
    change(60_050),
  ];
  const at = pictureOf(events, "/reports");
  assert.ok(at !== undefined && at > 10_050 && at < 60_000, String(at));
  const home = pictureOf(events, "/home");
  assert.ok(home !== undefined && home > 5 && home < 10_000, String(home));
});

test("a page the recording does not show has no picture, never another page's", () => {
  // An older recording: no route changes in it.
  const events = [meta(0, "https://app.test/home"), full(5), change(10_050)];
  assert.equal(pictureOf(events, "/reports"), undefined);
  assert.equal(pictureOf([], "/reports"), undefined);
});

test("hash routes are pages, in old recordings with their whole address too", () => {
  const events = [meta(0, "https://app.test/?a=1#/home?x=2"), full(5), routed(5_000, "https://app.test/#/reports")];
  assert.ok(pictureOf(events, "/home") !== undefined);
  assert.ok((pictureOf(events, "/reports") ?? 0) > 5_000);
  assert.equal(pictureOf(events, "/"), undefined);
});

test("a visit too short to be drawn gives way to a longer one, and never runs into the next page", () => {
  const short = [meta(0, "https://app.test/a"), full(5), routed(3_000, "https://app.test/b"), routed(3_100, "https://app.test/a")];
  const at = pictureOf(short, "/b");
  assert.ok(at !== undefined && at >= 3_000 && at < 3_100, String(at));
  const later = pictureOf([...short, routed(9_000, "https://app.test/b"), change(9_050)], "/b");
  assert.ok((later ?? 0) > 9_050, String(later));
});

test("of the links of a recorded page, only its style sheets are kept", () => {
  const link = (rel: string) => ({ type: 2, tagName: "link", attributes: { REL: rel, href: "/x" }, childNodes: [] });
  const kept = [link("stylesheet"), link("Alternate StyleSheet")];
  const others = ["icon", "manifest", "preconnect", "stylesheet preconnect"].map(link);
  const frame = { type: 2, tagName: "iframe", attributes: { srcdoc: "<p>a</p>", width: "10" }, childNodes: [] };
  const changed = { id: 4, attributes: { rel: "icon", class: "a" } };
  // Very deep, as a broken recording can be.
  let deep: object = others[0] as object;
  for (let i = 0; i < 50_000; i++) deep = { type: 2, tagName: "div", attributes: {}, childNodes: [deep] };
  keepDrawn([
    { type: 2, timestamp: T, data: { node: { type: 0, childNodes: [deep, ...kept] } } },
    { type: 3, timestamp: T + 1, data: { source: 0, adds: [...others.slice(1), frame].map((node) => ({ node })), attributes: [changed] } },
  ]);
  for (const l of kept) assert.ok("REL" in l.attributes);
  for (const l of others) assert.deepEqual(l.attributes, { href: "/x" });
  assert.deepEqual(frame.attributes, { width: "10" });
  assert.deepEqual(changed.attributes, { class: "a" });
});

test("a broken event is left as it is", () => {
  const broken = [null, { type: 2 }, { type: 3, data: { adds: [null, {}], attributes: [null, { attributes: "x" }] } }, { type: 2, data: { node: "x" } }];
  const before = JSON.stringify(broken);
  keepDrawn(broken as unknown as Parameters<typeof keepDrawn>[0]);
  assert.equal(JSON.stringify(broken), before);
});
