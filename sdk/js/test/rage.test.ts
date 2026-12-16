// Rage clicks count gestures, a double-click being one (#998), under
// `node --test`.
import assert from "node:assert/strict";
import { test } from "node:test";

import { DOUBLE_MS, RAGE_MS, Rage } from "../src/rage";

const clicks = (r: Rage<string>, el: string, times: number[]) => times.map((t) => r.hit(el, t));

test("three quick clicks on the same element are rage", () => {
  const gap = (DOUBLE_MS + RAGE_MS) / 2;
  const out = clicks(new Rage(), "a", [0, gap, 2 * gap]);
  assert.deepEqual(out, [false, false, true]);
});

test("two double-clicks in quick succession are not rage", () => {
  const fast = DOUBLE_MS / 3;
  const slow = (DOUBLE_MS + RAGE_MS) / 2;
  const out = clicks(new Rage(), "a", [0, fast, fast + slow, 2 * fast + slow]);
  assert.ok(out.every((x) => !x), String(out));
  // A third gesture makes it rage.
  const r = new Rage<string>();
  const more = clicks(r, "a", [0, fast, fast + slow, 2 * fast + slow, 2 * fast + 2 * slow]);
  assert.equal(more[more.length - 1], true);
});

test("another element or a pause starts over", () => {
  const gap = (DOUBLE_MS + RAGE_MS) / 2;
  const r = new Rage<string>();
  assert.deepEqual([r.hit("a", 0), r.hit("a", gap), r.hit("b", 2 * gap)], [false, false, false]);
  assert.deepEqual([r.hit("b", 2 * gap + RAGE_MS), r.hit("b", 3 * gap + RAGE_MS)], [false, false]);
});
