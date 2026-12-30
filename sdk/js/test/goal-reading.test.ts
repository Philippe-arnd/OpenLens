// The reading of the goal dialog (`crates/ui/assets/goal.js`) says the same
// as the server: the cases are those of the Rust test
// (`crates/ui/src/goals/dialog_tests.rs`).
import assert from "node:assert/strict";
import { test } from "node:test";

import * as goal from "../../../crates/ui/assets/goal.js";
import cases from "../../../crates/ui/src/goals/cases.json";

const { standing, stepped } = (goal as any).default ?? goal;

test("the script says of each case what the engine says", () => {
  for (const c of cases as any[]) assert.equal(standing(c, c.target), c.reading, c.why);
});

test("a step goes to the next multiple, and never under zero", () => {
  for (const [value, step, by, next] of [
    [84, 1, 1, 85],
    [84.5, 1, 1, 85],
    [84.5, 1, -1, 84],
    [84, 1, -1, 83],
    [2.7, 0.1, 1, 2.8],
    [0.3, 0.1, -1, 0.2],
    [343, 10, 1, 350],
    [0, 1, -1, 0],
  ]) {
    assert.equal(stepped(value, step, by), next, `${value} ${by}`);
  }
});
