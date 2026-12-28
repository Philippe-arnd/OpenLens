// What `search()` sends (#1104), under `node --test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { type AiAnswer, aiProps, searchProps } from "../src/signals";

test("only a search with no result carries its text", () => {
  assert.equal(searchProps("export to pdf", 0).$text, "export to pdf");
  for (const n of [1, 40, NaN, undefined as unknown as number]) {
    const sent = JSON.stringify(searchProps("secret plan", n));
    assert.ok(!sent.includes("secret plan"), sent);
  }
});

test("an AI outcome carries its labels and no content", () => {
  const answer = { promptVersion: "v2", model: "large", id: "a1", prompt: "SECRET", answer: "SECRET" } as AiAnswer;
  const sent = JSON.stringify(aiProps("summary", "edited", answer));
  assert.deepEqual(JSON.parse(sent), { $about: "summary", $outcome: "edited", $prompt_version: "v2", $model: "large", $interaction: "a1" });
});
