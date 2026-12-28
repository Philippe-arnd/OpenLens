// The real journeys of the Notes app as tests (docs/agents/wire.md, step 5f).
// journeys.json is what `openlens-cli journeys` gives for this app; the test
// walks each of its paths and expects the path's success event at the end.
// Notes has no framework and no build, so neither has its test:
//   node --test examples/notes-ssr/e2e/journeys.test.mjs
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import net from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import vm from "node:vm";

const spec = JSON.parse(await readFile(new URL("journeys.json", import.meta.url), "utf8"));
const source = await readFile(new URL("../server.mjs", import.meta.url), "utf8");
const paths = spec.successes.flatMap((s) => s.paths.map((p) => ({ ...p, event: s.event })));

async function freePort() {
  const s = net.createServer().listen(0, "127.0.0.1");
  await once(s, "listening");
  const { port } = s.address();
  s.close();
  await once(s, "close");
  return port;
}

/** Run the app from `code`, give its address to `use`, and stop it. */
async function withApp(code, use) {
  const dir = await mkdtemp(join(tmpdir(), "notes-"));
  const file = join(dir, "server.mjs");
  await writeFile(file, code);
  const port = await freePort();
  const app = spawn(process.execPath, [file], {
    env: { ...process.env, PORT: String(port), OPENLENS_HOST: "", OPENLENS_KEY: "" },
    stdio: ["ignore", "pipe", "inherit"],
  });
  const exited = once(app, "exit");
  try {
    const first = await Promise.race([once(app.stdout, "data"), exited.then(() => null)]);
    assert.ok(first, "the app did not start");
    return await use(`http://127.0.0.1:${port}`);
  } finally {
    app.kill();
    await exited;
    await rm(dir, { recursive: true, force: true });
  }
}

/** A person with a session: opens pages, clicks, and keeps what the pages track. */
class Visitor {
  tracked = [];

  constructor(base) {
    this.base = base;
  }

  async open(path, init = {}) {
    let to = new URL(path, this.url ?? this.base);
    for (let hop = 0; hop < 5; hop++) {
      const res = await fetch(to, { ...init, redirect: "manual", headers: { ...init.headers, cookie: this.cookie ?? "" } });
      this.cookie = res.headers.get("set-cookie")?.split(";")[0] ?? this.cookie;
      const next = res.headers.get("location");
      if (!next) {
        assert.equal(res.status, 200, `${to.pathname} answers`);
        this.url = to;
        this.html = await res.text();
        return this.runScripts();
      }
      to = new URL(next, to);
      init = {};
    }
    assert.fail(`${path} redirects forever`);
  }

  runScripts() {
    const openlens = { identify() {}, track: (event) => this.tracked.push(event) };
    const addEventListener = (type, run) => type === "load" && run();
    for (const [, code] of this.html.matchAll(/<script>([\s\S]*?)<\/script>/g)) {
      vm.runInNewContext(code, { openlens, addEventListener });
    }
  }

  /** Click the element named `feature`: the page's own first, then the menu's. */
  async click(feature) {
    const named = `data-feature="${feature}"`;
    const main = this.html.split("<main>")[1] ?? "";
    for (const [, attrs, inside] of main.matchAll(/<form([^>]*)>([\s\S]*?)<\/form>/g)) {
      if (!inside.includes(named)) continue;
      // The spec never says what people typed: the test brings its own text.
      const fields = [...inside.matchAll(/<(?:input|textarea)[^>]* name="([^"]+)"/g)].map((m) => [m[1], "milk"]);
      const body = new URLSearchParams(fields);
      const action = /action="([^"]*)"/.exec(attrs)?.[1] ?? this.url.pathname;
      return /method="post"/.test(attrs) ? this.open(action, { method: "POST", body }) : this.open(`${action}?${body}`);
    }
    const link = [...this.html.matchAll(/<a ([^>]*)>/g)].map((m) => m[1]).find((a) => a.includes(named));
    assert.ok(link, `nothing named ${feature} on ${this.url.pathname}`);
    return this.open(/href="([^"]*)"/.exec(link)[1]);
  }
}

async function walk(base, path) {
  const v = new Visitor(base);
  await v.open("/login?as=u1:owner");
  if (v.url.pathname !== path.steps[0].page) await v.open(path.steps[0].page);
  v.tracked = [];
  for (const step of path.steps) {
    assert.equal(v.url.pathname, step.page, `the path goes through ${step.page}`);
    for (const c of step.clicks) await v.click(c.feature);
  }
  assert.ok(v.tracked.includes(path.event), `${path.event} is sent at the end`);
}

for (const path of paths) {
  test(`${path.event} through ${path.steps.map((s) => s.page).join(" > ")} (${path.id})`, () =>
    withApp(source, (base) => walk(base, path)));
}

// The tests above are worth keeping only if they fail when a release breaks
// the journey: each planted change below breaks one.
const planted = [
  {
    name: "the save button is gone",
    event: "note_saved",
    from: '<button type="submit" data-feature="write-note">Save</button>',
    to: "",
  },
  { name: "a saved note no longer says so", event: "note_saved", from: 'location: "/?saved=1"', to: 'location: "/"' },
  { name: "the search page moved", event: "search_done", from: 'href="/search"', to: 'href="/find"' },
];
for (const change of planted) {
  test(`a broken journey fails: ${change.name}`, async () => {
    assert.ok(source.includes(change.from), "the change applies");
    const path = paths.find((p) => p.event === change.event);
    await withApp(source.replace(change.from, change.to), (base) =>
      assert.rejects(walk(base, path), { name: "AssertionError" }),
    );
  });
}
