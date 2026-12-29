// The type file against the options the code takes, with the compiler of
// `sdk/js` (CI installs it first).
import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const path = (p) => fileURLToPath(new URL(p, import.meta.url));
const tsc = path("../../js/node_modules/typescript/bin/tsc");

test("the documented options compile", { skip: existsSync(tsc) ? false : "no compiler: npm ci in sdk/js" }, () => {
  const args = ["--noEmit", "--strict", "--module", "nodenext", "--target", "es2022", "--lib", "es2022,dom", "--types", "", path("types.ts")];
  const r = spawnSync(process.execPath, [tsc, ...args], { encoding: "utf8" });
  assert.equal(r.status, 0, r.stdout + r.stderr);
});
