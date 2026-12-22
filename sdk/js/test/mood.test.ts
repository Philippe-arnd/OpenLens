// The mood check's rules (#1083, D-177), under `node --test`: when a
// browser is due, the page's language, and when a moment is calm.
import assert from "node:assert/strict";
import { test } from "node:test";

import { AFTER_SUCCESS_MS, ENGAGED_INPUTS, ENGAGED_MS, EVERY_DAYS, type Moment, QUIET_MS, WORDS, calm, due, lang } from "../src/mood-rules";

const DAY = 86_400_000;

test("a browser is due once, then again 30 days after it was asked", () => {
  const now = 100 * DAY;
  assert.equal(due(null, now), true);
  assert.equal(due("", now), true);
  assert.equal(due("not a time", now), true);
  assert.equal(due(String(now - DAY), now), false);
  assert.equal(due(String(now - (EVERY_DAYS - 1) * DAY), now), false);
  assert.equal(due(String(now - EVERY_DAYS * DAY), now), true);
  // A clock set back waits until the stored time has passed.
  assert.equal(due(String(now + DAY), now), false);
});

test("the page's language picks the words, English otherwise", () => {
  assert.equal(lang("fr-CA"), "fr");
  assert.equal(lang(" DE "), "de");
  assert.equal(lang("pt-BR"), "pt");
  assert.equal(lang("es"), "es");
  assert.equal(lang("it"), "en");
  assert.equal(lang(""), "en");
  assert.equal(lang(undefined), "en");
  for (const w of Object.values(WORDS)) {
    assert.equal(w.levels.length, 3);
    assert.ok(w.question && w.why && w.send && w.thanks && w.close && w.optional);
  }
});

const base: Moment = { now: 0, lastInput: 0, since: 0, inputs: 0, typing: false, hidden: false };

test("a success event, then a short quiet, is a calm moment", () => {
  const at = 5_000;
  const m = { ...base, now: at + AFTER_SUCCESS_MS, lastInput: at, success: at };
  assert.equal(calm(m), true);
  assert.equal(calm({ ...m, lastInput: m.now - 100 }), false, "still clicking");
  assert.equal(calm({ ...m, typing: true }), false, "never while typing");
  assert.equal(calm({ ...m, hidden: true }), false, "never in a hidden tab");
});

test("without a success, only a long quiet after real use is calm", () => {
  const now = ENGAGED_MS + QUIET_MS;
  const used = { ...base, now, lastInput: now - QUIET_MS, inputs: ENGAGED_INPUTS };
  assert.equal(calm(used), true);
  assert.equal(calm({ ...used, inputs: ENGAGED_INPUTS - 1 }), false, "barely used");
  assert.equal(calm({ ...used, since: now - ENGAGED_MS + 1 }), false, "just arrived");
  assert.equal(calm({ ...used, lastInput: now - QUIET_MS + 1 }), false, "not quiet yet");
});
