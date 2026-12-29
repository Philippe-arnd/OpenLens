// What an event holds, and that a capture never breaks the page.
import assert from "node:assert/strict";
import { test } from "node:test";

import { CONFIG, open } from "./page";

test("a property JSON cannot write is left out, and capture goes on", async () => {
  const p = await open();
  p.sdk.init(CONFIG);
  const loop: Record<string, unknown> = {};
  loop.self = loop;
  const props = {
    id: BigInt(10),
    loop,
    get gone() {
      throw new Error("not readable");
    },
    amount: 5,
  };
  // More than a batch: `track` flushes on its own, in the app's handler.
  for (let i = 0; i < 25; i++) p.sdk.track("order", props);
  p.sdk.identify("user-1", { role: "admin", properties: { n: BigInt(1) as never } });
  p.sdk.feature("orders.pay", props);
  // As plain JavaScript may call it.
  p.sdk.identify("user-1", null as never);
  p.sdk.track("after");
  const orders = await p.events("order");
  assert.equal(orders.length, 25);
  assert.equal(orders[0]?.properties.amount, 5);
  assert.ok(!("id" in orders[0]!.properties) && !("loop" in orders[0]!.properties));
  const [after] = await p.events("after");
  assert.equal(after?.distinct_id, "user-1");
  assert.equal(after?.properties.$role, "admin");
  const [paid] = await p.events("$feature");
  assert.equal(paid?.properties.$feature, "orders.pay");
  assert.equal(paid?.properties.amount, 5);
  p.sdk.shutdown();
});
