// Browser end-to-end check: a page with one script tag reports to a real
// OpenLens server. Usage: node scripts/e2e/browser.mjs <server-url> <capture-key> <admin-token>
// Requires Playwright with Chromium installed next to this script (CI does
// `npm install playwright@1` in scripts/e2e; ESM ignores NODE_PATH).
import { chromium } from "playwright";
// These scripts play people: without this, the browser says it is automated
// and its sessions count as an agent's (#1094).
const PERSON = { args: ["--disable-blink-features=AutomationControlled"] };
import http from "node:http";
import { createRequire } from "node:module";
import { OpenLens } from "../../sdk/node/src/index.js";

const [server, key, admin] = process.argv.slice(2);
// A micro-survey shown after any click, to check the widget end to end.
if (admin) {
  const r = await fetch(`${server}/api/projects/default/surveys/e2e`, {
    method: "PUT",
    headers: { authorization: `Bearer ${admin}`, "content-type": "application/json" },
    body: JSON.stringify({ key: "e2e", question: "How was it?", kind: "rating", trigger: "$click", enabled: true, sample: 100 }),
  });
  if (!r.ok) throw new Error(`survey setup failed: ${r.status}`);
}
const page = `<!doctype html><html><head><meta name="openlens-release" content="e2e-1"></head><body>
<button data-feature="export">Export</button>
<div data-openlens-mask><button id="secret">Dear diary, private words</button></div>
<button id="mail">jean@exemple.fr</button>
<lens-card data-feature="share"></lens-card>
<script>customElements.define("lens-card", class extends HTMLElement {
  constructor() { super(); this.attachShadow({ mode: "open" }).innerHTML =
    '<button id="share-btn">Share</button><span data-feature="like"><button id="like-btn">Like</button></span>' +
    '<form name="invite" data-feature="invite"><input id="invite-email" name="email"><button id="invite-send">Send</button></form>';
    this.shadowRoot.querySelector("form").addEventListener("submit", (e) => e.preventDefault()); }
});</script>
<script src="${server}/c.js" data-key="${key}"></script>
<script>openlens.reset(); openlens.identify("e2e-user", { role: "owner" });</script>
</body></html>`;
// A page that loads OpenLens through the site's own domain (/_l/ → server),
// as with an ad-blocker proxy: no host attribute, only the key.
const proxied = `<!doctype html><html><body><button data-feature="export">Export</button>
<script src="/_l/c.js" data-key="${key}" data-replay="off"></script></body></html>`;
// The privacy profiles of docs/privacy.md (#316): what each one keeps on
// the device and sends, checked below.
const profiles = { exempt: 'data-cookieless data-replay="off"', standard: 'data-replay="off"' };
// The mood check's page (#1083): served under a strict CSP, no inline
// script or style, its scripts from the server only.
const moodPage = `<!doctype html><html lang="en"><head><title>Notes</title></head><body><main>
<h1>Notes</h1><button data-feature="export">Export</button>
<script src="${server}/c.js" data-key="${key}" data-replay="off"></script></main></body></html>`;
const moodCsp = `default-src 'none'; script-src ${server}; connect-src ${server}; style-src 'self'; img-src 'self'`;
const profilePage = (attrs) => `<!doctype html><html><body><button data-feature="export">Export</button>
<script src="${server}/c.js" data-key="${key}" ${attrs}></script></body></html>`;
// The anonymous mode (#1233, D-295), in an app that calls `identify` on
// every page as it always did.
const anna = { id: "anna-4711", dims: { role: "role-4711", account: "account-4711", properties: { beta: "beta-4711" } } };
const anonymousPage = `<!doctype html><html><body><button data-feature="export">Export</button>
<script src="${server}/c.js" data-key="${key}" data-mode="anonymous"></script>
<script>openlens.identify("${anna.id}", ${JSON.stringify(anna.dims)});</script></body></html>`;
// The app's own API (#1236, D-331): each call throws, and its server names
// everybody. The Node SDK reports the error as in an Express app.
const api = new OpenLens({ host: server, key, release: "e2e-api", environment: "development", flushInterval: 500 });
const named = api.express({ user: () => anna.id });
const reported = api.expressErrors();
const fail = (req, res) => {
  req.route = { path: "/api/fail" };
  named(req, res, () => reported(new Error(`e2e ${req.url.split("?")[1]}`), req, res, () => {
    res.statusCode = 500;
    res.end();
  }));
};
const site = http
  .createServer((req, res) => {
    if (req.url.startsWith("/_l/")) {
      const up = http.request(new URL(req.url.slice(3), server), { method: req.method, headers: { "content-type": req.headers["content-type"] || "text/plain" } }, (r) => {
        res.writeHead(r.statusCode, r.headers);
        r.pipe(res);
      });
      req.pipe(up);
      return;
    }
    if (req.url === "/mood") {
      res.setHeader("content-security-policy", moodCsp);
      return res.end(moodPage);
    }
    if (req.url.startsWith("/api/fail?")) return fail(req, res);
    if (req.url === "/anonymous") return res.end(anonymousPage);
    if (profiles[req.url.slice(1)]) return res.end(profilePage(profiles[req.url.slice(1)]));
    res.end(req.url === "/proxied" ? proxied : page);
  })
  .listen(0);
const port = site.address().port;

const browser = await chromium.launch(PERSON);
const tab = await browser.newPage();
const sent = [];
tab.on("request", (r) => r.url().includes("/capture") && sent.push(r.postData()));
// The first capture request fails (offline): its events must be sent again.
let dropped = null;
await tab.route("**/capture*", (r) => {
  if (dropped === null) {
    dropped = r.request().postData();
    return r.abort();
  }
  return r.continue();
});
// Wait for the flags answer (it carries the surveys) before clicking.
await Promise.all([
  tab.waitForResponse((r) => r.url().includes("/flags?"), { timeout: 10000 }).catch(() => null),
  // A reset link: its token must never leave the page; campaign tags may.
  tab.goto(`http://localhost:${port}/?token=abc123&utm_source=e2e`),
]);
await tab.evaluate(() => openlens.flush());
await tab.waitForTimeout(300);
await tab.click("button[data-feature=export]");
// Hash routers: a #/route change is a page view of that route.
await tab.evaluate(() => { location.hash = "#/notes"; });
await tab.click("#secret");
await tab.click("#mail");
// Web components: clicks inside an open shadow root keep their feature.
await tab.click("#share-btn");
await tab.click("#like-btn");
// and a form inside it: typing then Enter submits it.
await tab.fill("#invite-email", "x@example.com");
// Leaving the field sends a `$field` event (#232): name and time, never the value.
await tab.locator("#invite-email").blur();
await tab.press("#invite-email", "Enter");
await tab.evaluate(() => { setTimeout(() => { throw new Error("e2e boom"); }, 0); });
await tab.waitForTimeout(200);
await tab.evaluate(() => openlens.flush());
await tab.waitForTimeout(500);
if (admin) {
  // The survey card appears after the click; answer 4.
  const four = tab.locator("#openlens-survey").locator("button", { hasText: "4" });
  await four.click({ timeout: 10000 });
  await tab.evaluate(() => openlens.flush());
  await tab.waitForTimeout(500);
}
// Replay: the recorder loads lazily and sends its first chunk within ~10 s.
const chunk = await tab
  .waitForResponse((r) => r.url().includes("/r?"), { timeout: 20000 })
  .catch(() => null);
await browser.close();
if (!chunk || chunk.status() !== 200) {
  console.error("replay chunk not stored:", chunk ? chunk.status() : "no request");
  process.exit(1);
}
console.log("replay chunk stored");

// The replay player (#170): markers for the session's events, the event
// list, keyboard control, on a desktop and on a phone.
if (admin) {
  const sid = sent.flatMap((b) => JSON.parse(b).batch).find((e) => e.session_id)?.session_id;
  const b = await chromium.launch(PERSON);
  for (const [name, opts] of [["desktop", { viewport: { width: 1280, height: 900 } }], ["phone", { viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true }]]) {
    const ctx = await b.newContext(opts);
    const p = await ctx.newPage();
    await p.goto(`${server}/login`);
    await p.fill("input[name=token]", admin);
    await Promise.all([p.waitForNavigation(), p.click("button[type=submit]")]);
    // Events become queryable after the server's flush (~10 s).
    // A dead click read from the recording marks the bar before that, so
    // wait for the event list, not for the first marker (#1061).
    let marks = 0;
    let rows = 0;
    for (let i = 0; i < 8 && rows === 0; i++) {
      await p.goto(`${server}/p/default/replays/${sid}`);
      await p.waitForSelector("#ol-player .ol-controls", { timeout: 15000 });
      await p.waitForTimeout(800);
      marks = await p.locator("#ol-player .ol-mark").count();
      rows = await p.locator("#ol-player .ol-log li").count();
      if (rows === 0) await p.waitForTimeout(2000);
    }
    const legend = await p.locator("#ol-player .ol-legend li").count();
    if (!marks || !rows || !legend) {
      console.error(`player (${name}): markers ${marks}, events ${rows}, legend ${legend}`);
      process.exit(1);
    }
    const overflow = await p.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
    if (overflow > 1) {
      console.error(`player (${name}): the page scrolls sideways by ${overflow}px`);
      process.exit(1);
    }
    if (name === "desktop") {
      // A letter is the player's only while the focus is in it (WCAG 2.1.4).
      const seek = p.locator("#ol-player input[type=range]");
      await p.keyboard.press("l");
      if (Number(await seek.inputValue()) > 0) {
        console.error("player: L moved it without the focus");
        process.exit(1);
      }
      await seek.focus();
      await p.keyboard.press("l");
      const t = await seek.inputValue();
      if (Number(t) <= 0) {
        console.error("player: L did not jump forward");
        process.exit(1);
      }
      // A screen reader hears a time, not milliseconds, and the frame's name.
      const said = await p.locator("#ol-player input[type=range]").getAttribute("aria-valuetext");
      const frame = await p.locator("#ol-player iframe").getAttribute("title");
      if (!said?.includes(":") || !frame) {
        console.error(`player: the position reads "${said}", the frame "${frame}"`);
        process.exit(1);
      }
    }
    await p.screenshot({ path: `${process.env.RUNNER_TEMP ?? "/tmp"}/player-${name}.png`, fullPage: true });
    await ctx.close();
    console.log(`player (${name}): ${marks} markers, ${rows} events, ${legend} legend entries`);
  }
  await b.close();
}
// Through the proxy: the SDK posts to /_l/capture on the site itself.
{
  const b = await chromium.launch(PERSON);
  const t = await b.newPage();
  const via = [];
  t.on("request", (r) => r.url().includes("/capture") && via.push(r.url()));
  await t.goto(`http://localhost:${port}/proxied`);
  await t.click("button[data-feature=export]");
  const [ok] = await Promise.all([
    t.waitForResponse((r) => r.url().includes("/_l/capture"), { timeout: 10000 }).catch(() => null),
    t.evaluate(() => openlens.flush()),
  ]);
  await b.close();
  if (!ok || ok.status() !== 200 || !via.every((u) => u.startsWith(`http://localhost:${port}/_l/capture`))) {
    console.error("proxied capture failed:", ok ? ok.status() : "no request", via);
    process.exit(1);
  }
  console.log("proxied capture ok");
}
{
  const b = await chromium.launch(PERSON);
  for (const [name, storesState] of [["exempt", false], ["standard", true]]) {
    const ctx = await b.newContext();
    const t = await ctx.newPage();
    const urls = [];
    const bodies = [];
    t.on("request", (r) => { urls.push(r.url()); if (r.url().includes("/capture")) bodies.push(r.postData() || ""); });
    await t.goto(`http://localhost:${port}/${name}`);
    await t.click("button[data-feature=export]");
    await t.evaluate(() => openlens.flush());
    await t.waitForTimeout(3000);
    const stored = await t.evaluate(() => localStorage.length);
    const cookies = (await ctx.cookies()).length;
    const replay = urls.some((u) => u.includes("/r.js") || u.includes("/sdk/r/") || u.includes("/r?"));
    const ids = bodies.flatMap((x) => { try { return JSON.parse(x).batch.map((e) => e.distinct_id); } catch { return []; } });
    const problems = [];
    if (cookies) problems.push(`${cookies} cookie(s)`);
    if (storesState !== stored > 0) problems.push(storesState ? "no state in localStorage" : `${stored} localStorage item(s)`);
    if (replay) problems.push("the replay recorder loaded");
    if (!ids.length) problems.push("no event sent");
    if (name === "exempt" && ids.some((d) => d !== "$cookieless")) problems.push("a device id was sent");
    if (problems.length) {
      console.error(`privacy profile "${name}": ${problems.join("; ")}`);
      process.exit(1);
    }
    console.log(`privacy profile "${name}" ok: ${stored} localStorage item(s), no cookie, no replay`);
  }
  await b.close();
}
// The anonymous mode (#1233, D-295, D-296): a browser that 0.19.1 filled is
// emptied, no request says who is signed in, nothing is recorded; then in
// detail and back without a reload, with a second tab that follows.
{
  const b = await chromium.launch(PERSON);
  const ctx = await b.newContext();
  const watch = async (path) => {
    const page = await ctx.newPage();
    const out = { page, seen: [] };
    page.on("request", (r) => r.url().startsWith(server) && out.seen.push({ url: r.url(), body: r.postData() || "", headers: JSON.stringify(r.headers()) }));
    await page.goto(`http://localhost:${port}/${path}`);
    return out;
  };
  const events = (list) => list.filter((r) => r.url.includes("/capture")).flatMap((r) => { try { return JSON.parse(r.body).batch; } catch { return []; } });
  const recorder = (list) => list.some((r) => /\/r\.js|\/sdk\/r\/|\/r\?/.test(r.url));
  const kept = (page) => page.evaluate(() => [...Object.keys(localStorage), ...Object.keys(sessionStorage), ...(document.cookie ? ["a cookie"] : [])]);
  const problems = [];
  const anonymous = async (when, page, list) => {
    const left = [...(await kept(page)), ...(await ctx.cookies()).map((c) => c.name)];
    if (left.length) problems.push(`${when}: the browser keeps ${left.join(", ")}`);
    if (list.some((r) => /4711/.test(decodeURIComponent(r.url) + r.body + r.headers))) problems.push(`${when}: a request says who is signed in`);
    if (recorder(list)) problems.push(`${when}: the replay recorder loaded or sent`);
    const ids = events(list).map((e) => e.distinct_id);
    if (!ids.includes("$cookieless_user")) problems.push(`${when}: nobody is signed in (${ids.join(", ") || "no event"})`);
    if (ids.some((d) => !d.startsWith("$cookieless"))) problems.push(`${when}: a device id was sent`);
  };

  const old = await watch("exempt");
  await old.page.evaluate(({ key, anna, server }) => {
    const k = `openlens_${key}`;
    const state = { anon: "device-4711", uid: anna.id, dims: anna.dims, sid: "session-4711", last: Date.now(), ih: "4711", iday: "2026-12-01", rs: { sid: "session-4711", on: true } };
    const all = { [k]: state, [`${k}_flags`]: ["flag-4711"], [`${k}_variants`]: {}, [`${k}_rate`]: 1, [`${k}_srate`]: 1, [`${k}_survey_nps`]: 1, [`${k}_mood`]: 1, "openlens_rseq_session-4711": 3, openlens_unsent: [{ url: `${server}/capture?key=${key}`, body: '{"batch":[{"event":"parked","distinct_id":"anna-4711"}]}', at: Date.now() }] };
    for (const [name, v] of Object.entries(all)) localStorage.setItem(name, JSON.stringify(v));
  }, { key, anna, server });
  await old.page.close();

  const one = await watch("anonymous");
  await one.page.click("button[data-feature=export]");
  await one.page.evaluate(() => openlens.flush());
  await one.page.evaluate(() => fetch("/api/fail?anonymous"));
  await one.page.waitForTimeout(3000);
  await anonymous("anonymous", one.page, one.seen);
  // The survey set up above, which a browser that keeps nothing would show
  // on every page.
  if (await one.page.locator("#openlens-survey").count()) problems.push("anonymous: a survey was shown");

  // A second tab, then the first one goes to detailed.
  const two = await watch("anonymous");
  await two.page.waitForTimeout(500);
  let from = one.seen.length;
  const recorded = one.page.waitForResponse((r) => r.url().includes("/r?"), { timeout: 25000 }).catch(() => null);
  await one.page.bringToFront();
  await one.page.evaluate(() => { openlens.setMode("detailed"); openlens.track("in_detail"); openlens.flush(); });
  await one.page.click("button[data-feature=export]");
  if ((await recorded)?.status() !== 200) problems.push("detailed: no recording was stored");
  const login = events(one.seen.slice(from)).find((e) => e.event === "$identify");
  if (login?.distinct_id !== anna.id || login.properties.$role !== anna.dims.role) problems.push("detailed: nobody was identified");
  if (JSON.stringify(login?.properties.$anon_distinct_id || "").includes("cookieless")) problems.push("detailed: linked to the anonymous visit");
  if (!(await kept(one.page)).length) problems.push("detailed: no state in localStorage");
  await one.page.evaluate(() => fetch("/api/fail?detailed"));
  await two.page.evaluate(() => { openlens.track("in_the_other_tab"); openlens.flush(); });
  await two.page.waitForTimeout(500);
  if (events(two.seen).find((e) => e.event === "in_the_other_tab")?.distinct_id !== anna.id) problems.push("detailed: the other tab did not follow");

  // And back. What was already on its way may still arrive.
  await one.page.evaluate(() => { openlens.track("never_sent"); openlens.setMode("anonymous"); });
  await one.page.waitForTimeout(1000);
  from = one.seen.length;
  const other = two.seen.length;
  for (const t of [one, two]) {
    await t.page.bringToFront();
    await t.page.click("button[data-feature=export]");
    await t.page.evaluate(() => { openlens.track("back"); openlens.flush(); });
    // Longer than the recorder waits between two chunks.
    await t.page.waitForTimeout(11000);
  }
  await anonymous("anonymous again", one.page, one.seen.slice(from));
  await anonymous("the other tab", two.page, two.seen.slice(other));
  if (events([...one.seen, ...two.seen]).some((e) => e.event === "never_sent")) problems.push("anonymous again: what was seen in detail was still sent");
  await one.page.evaluate(() => fetch("/api/fail?again"));
  await b.close();
  // What OpenLens stored of the three server errors.
  if (admin) {
    await api.flush();
    const query = { sql: "SELECT distinct_id, session_id, release, properties FROM events WHERE event = '$error' AND release = 'e2e-api'" };
    let rows = [];
    for (let i = 0; i < 20 && rows.length < 3; i++) {
      await new Promise((r) => setTimeout(r, 1000));
      const r = await fetch(`${server}/api/projects/default/sql`, {
        method: "POST",
        headers: { authorization: `Bearer ${admin}`, "content-type": "application/json" },
        body: JSON.stringify(query),
      });
      rows = r.ok ? (await r.json()).rows : [];
    }
    for (const [step, who] of [["anonymous", "$server"], ["detailed", anna.id], ["again", "$server"]]) {
      const e = rows.map((r) => ({ ...r, properties: JSON.parse(r.properties) })).find((r) => r.properties.$message === `Error: e2e ${step}`);
      if (!e) problems.push(`server error, ${step}: not stored`);
      else if (e.distinct_id !== who) problems.push(`server error, ${step}: of ${e.distinct_id}, not ${who}`);
      else if (e.properties["http.route"] !== "/api/fail") problems.push(`server error, ${step}: route ${e.properties["http.route"]}`);
      else if (!e.session_id !== (who === "$server")) problems.push(`server error, ${step}: session ${e.session_id}`);
    }
  }
  if (problems.length) {
    console.error(`anonymous mode: ${problems.join("; ")}`);
    process.exit(1);
  }
  console.log("anonymous mode ok: emptied, nobody named, by the server neither, no recording; detailed and back without a reload, both tabs");
}
// The mood check (#1083, D-177): turned on, with a success event to
// follow. Under the strict CSP it shows after that event, styled, and its
// answer is one event, no click; under reduced motion it does not move,
// and axe finds no WCAG 2.2 AA violation in it.
if (admin) {
  const api = (path, body, type) =>
    fetch(`${server}${path}`, { method: "PUT", headers: { authorization: `Bearer ${admin}`, "content-type": type }, body });
  const map = "features:\n  - key: export\n    name: Export\n    entry: { routes: ['/mood'] }\n    success: export_done\n";
  if (!(await api("/api/projects/default/feature-map", map, "text/plain")).ok) throw new Error("map push failed");
  if (!(await api("/api/projects/default/mood", JSON.stringify({ on: true }), "application/json")).ok) throw new Error("mood check not turned on");
  const b = await chromium.launch(PERSON);
  const open = async (opts) => {
    const ctx = await b.newContext(opts);
    const p = await ctx.newPage();
    const out = { ctx, p, sent: [], refused: [] };
    p.on("request", (r) => r.url().includes("/capture") && out.sent.push(r.postData()));
    p.on("console", (m) => /Content Security Policy/i.test(m.text()) && /script|style/i.test(m.text()) && out.refused.push(m.text()));
    await p.goto(`http://localhost:${port}/mood`);
    await p.waitForFunction(() => !!window.__openlensMood?.seen, null, { timeout: 15000 });
    await p.evaluate(() => openlens.track("export_done"));
    await p.locator("#openlens-mood .card").waitFor({ timeout: 15000 });
    return out;
  };
  const problems = [];
  const strict = await open({});
  const position = await strict.p.evaluate(() => getComputedStyle(document.querySelector("#openlens-mood").shadowRoot.querySelector(".card")).position);
  if (position !== "fixed") problems.push(`not styled under the strict CSP (position ${position})`);
  if (strict.refused.length) problems.push(`CSP refusals: ${strict.refused.join(" | ")}`);
  await strict.p.locator("#openlens-mood button", { hasText: "Not great" }).click();
  await strict.p.locator("#openlens-mood textarea").fill("Search is slow");
  await strict.p.locator("#openlens-mood button", { hasText: "Send" }).click();
  await strict.p.waitForTimeout(1500);
  const batch = strict.sent.flatMap((x) => JSON.parse(x).batch);
  const answer = batch.find((e) => e.event === "$mood");
  if (!batch.some((e) => e.event === "$mood_shown" && e.properties.$after === "export_done")) problems.push("no $mood_shown after the success event");
  if (answer?.properties?.$level !== 1 || answer.properties.$text !== "Search is slow") problems.push(`answer sent as ${JSON.stringify(answer?.properties)}`);
  if (batch.filter((e) => e.event === "$mood").length !== 1) problems.push("more than one $mood event");
  if (batch.some((e) => e.event === "$click" && ["Not great", "Send"].includes(e.properties.$text))) problems.push("the prompt's buttons were captured as clicks");
  await strict.ctx.close();
  const calm = await open({ bypassCSP: true, reducedMotion: "reduce" });
  const moving = await calm.p.evaluate(() => getComputedStyle(document.querySelector("#openlens-mood").shadowRoot.querySelector(".card")).animationName);
  if (moving !== "none") problems.push(`it moves under reduced motion (${moving})`);
  await calm.p.addScriptTag({ path: createRequire(import.meta.url).resolve("axe-core/axe.min.js") });
  const res = await calm.p.evaluate(() => window.axe.run(document, { runOnly: ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"], resultTypes: ["violations"] }));
  for (const v of res.violations) problems.push(`axe: ${v.id} (${v.impact}) ${v.help}; e.g. ${v.nodes[0]?.target?.join(" ")}`);
  await calm.ctx.close();
  await b.close();
  if (problems.length) {
    console.error(`mood check: ${problems.join("; ")}`);
    process.exit(1);
  }
  console.log("mood check: shown after a success under a strict CSP, one answer, still under reduced motion, no axe violation");
}
site.close();
await api.shutdown();

const events = sent.flatMap((b) => JSON.parse(b).batch.map((e) => e.event));
if (admin) {
  const answered = sent.flatMap((b) => JSON.parse(b).batch).some((e) => e.event === "$survey" && e.properties.$answer === 4);
  if (!answered) {
    console.error("survey answer not sent");
    process.exit(1);
  }
  console.log("survey answered");
}
if (sent.some((b) => b.includes("abc123") || b.includes("jean@exemple.fr"))) {
  console.error("a query-string token or an e-mail shown on the page was sent");
  process.exit(1);
}
if (!sent.some((b) => b.includes("utm_source=e2e"))) {
  console.error("campaign tags were dropped from the page URL");
  process.exit(1);
}
if (sent.some((b) => b.includes("private words"))) {
  console.error("masked text was sent");
  process.exit(1);
}
const resent = sent.slice(1).flatMap((b) => JSON.parse(b).batch.map((e) => e.uuid));
const lost = dropped ? JSON.parse(dropped).batch.filter((e) => !resent.includes(e.uuid)) : [{ event: "no failed request" }];
if (lost.length) {
  console.error("events of a failed request were lost:", lost.map((e) => e.event).join(", "));
  process.exit(1);
}
if (!sent.flatMap((b) => JSON.parse(b).batch).some((e) => e.event === "$pageview" && e.properties.$pathname === "/notes")) {
  console.error("hash route change not counted as a page view");
  process.exit(1);
}
const clicks = sent.flatMap((b) => JSON.parse(b).batch).filter((e) => e.event === "$click");
for (const [feature, text] of [["share", "Share"], ["like", "Like"]]) {
  if (!clicks.some((c) => c.properties.$feature === feature && c.properties.$tag === "button" && c.properties.$text === text)) {
    console.error(`shadow DOM click not captured with its feature: ${feature}`);
    process.exit(1);
  }
}
const submits = sent.flatMap((b) => JSON.parse(b).batch).filter((e) => e.event === "$submit");
if (!submits.some((e) => e.properties.$form === "invite" && e.properties.$feature === "invite")) {
  console.error("shadow DOM form submit not captured");
  process.exit(1);
}
if (!sent.flatMap((b) => JSON.parse(b).batch).some((e) => e.event === "$field" && typeof e.properties.$ms === "number")) {
  console.error("leaving a form field sent no $field event");
  process.exit(1);
}
if (sent.some((b) => b.includes("x@example.com"))) {
  console.error("an input value was sent");
  process.exit(1);
}
// identify links the anonymous visit (reset while anonymous is a no-op), so
// the events sent before login belong to the user.
const all = sent.flatMap((b) => JSON.parse(b).batch);
const ident = all.find((e) => e.event === "$identify");
const anon = ident?.properties?.$anon_distinct_id;
const early = all.find((e) => e.distinct_id !== "e2e-user");
if (!anon || (early && early.distinct_id !== anon)) {
  console.error("identify does not link the anonymous visit:", anon, early?.distinct_id);
  process.exit(1);
}
const need = ["$pageview", "$identify", "$click", "$error"];
const missing = need.filter((n) => !events.includes(n));
console.log("sent:", events.join(", "));
if (missing.length) {
  console.error("missing:", missing.join(", "));
  process.exit(1);
}
