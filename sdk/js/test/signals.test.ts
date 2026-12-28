// What `search()` sends (#1104), under `node --test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { searchProps } from "../src/signals";

test("only a search with no result carries its text", () => {
  assert.equal(searchProps("export to pdf", 0).$text, "export to pdf");
  for (const n of [1, 40, NaN, undefined as unknown as number]) {
    const sent = JSON.stringify(searchProps("secret plan", n));
    assert.ok(!sent.includes("secret plan"), sent);
  }
});
