// A session lasts as long as someone uses the app.
import assert from "node:assert/strict";
import { mock, test } from "node:test";

import { CONFIG, open, settled } from "./page";

const MINUTE = 60_000;

test("a page that fails on its own does not keep a session open", async () => {
  mock.timers.enable({ apis: ["Date", "setInterval"], now: Date.parse("2026-12-29T09:00:00Z") });
  try {
    const p = await open({ answer: (url) => (url.includes("/poll") ? new Response("", { status: 500 }) : undefined) });
    p.sdk.init({ ...CONFIG, autocapture: true });
    const poll = async () => {
      mock.timers.tick(10 * MINUTE);
      await fetch("https://app.example.com/poll");
      await settled();
    };
    // Someone types for an hour, without a click or a new page.
    for (let i = 0; i < 6; i++) {
      p.fire("keydown");
      await poll();
    }
    const present = (await p.events("$request_failed")).at(-1);
    assert.ok(present?.session_id);
    // Then leaves the tab open for the night.
    for (let i = 0; i < 40; i++) await poll();
    const alone = (await p.events("$request_failed")).at(-1);
    assert.equal(alone?.session_id, undefined, "still counted, in no session");
    assert.equal(alone?.properties.$repeat, true);
    assert.equal(p.requests.filter((r) => r.url.includes("/poll")).at(-1)?.headers?.get("x-openlens-session"), null);
    // Back in the morning: a session of its own.
    p.fire("keydown");
    p.sdk.track("back");
    const [back] = await p.events("back");
    assert.ok(back?.session_id && back.session_id !== present?.session_id);
    p.sdk.shutdown();
  } finally {
    mock.timers.reset();
  }
});

test("someone who reads is still there", async () => {
  for (const type of ["wheel", "pointerdown"]) {
    mock.timers.enable({ apis: ["Date", "setInterval"], now: Date.parse("2026-12-29T09:00:00Z") });
    try {
      const p = await open({ answer: (url) => (url.includes("/poll") ? new Response("", { status: 500 }) : undefined) });
      p.sdk.init({ ...CONFIG, autocapture: true });
      for (let i = 0; i < 4; i++) {
        mock.timers.tick(10 * MINUTE);
        p.fire(type);
      }
      await fetch("https://app.example.com/poll");
      await settled();
      assert.ok((await p.events("$request_failed"))[0]?.session_id, type);
      p.sdk.shutdown();
    } finally {
      mock.timers.reset();
    }
  }
});
