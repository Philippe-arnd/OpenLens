// Dashboard check in a real browser, under the real CSP: every page, light
// and dark, must load with no console error (CSP violations are console
// errors in Chromium), and a full-page screenshot of each is saved.
// Usage: node scripts/e2e/screens.mjs <server-url> <admin-token> <out-dir>
// The server should hold demo data (`xtask demo`).
import { chromium } from "playwright";
import { mkdirSync } from "node:fs";
import { createRequire } from "node:module";
import { plant as decide, walk } from "./decisions.mjs";
import { dirname, join } from "node:path";
import { plant } from "./screens-data.mjs";
import { cards, firstDays, mockups } from "./screens-mockups.mjs";
import { typing } from "./typing.mjs";
import { ADMIN_PAGES, PROJECT_PAGES, eachState, withoutScript } from "./settings-states.mjs";

// axe-core is injected by this test only (the dashboard ships no script).
const axePath = createRequire(import.meta.url).resolve("axe-core/axe.min.js");

const [server, token, out] = process.argv.slice(2);
mkdirSync(out, { recursive: true });
const pages = ["", "/events", "/pages", "/heatmap", "/heatmap?mode=rage", "/heatmap?mode=scroll", "/errors", "/replays", "/flags", "/surveys", "/digest", "/audience", "/audience?period=quarter&state=left", "/audience/visitors", "/accounts", "/accounts?sort=change", "/flows", "/features", "/map", ...PROJECT_PAGES.map((p) => p.replace("/p/default", "")), "/breakdown?by=role", "/acquisition", "/acquisition?view=lifecycle&by=channel", "/churn", "/live", "/uptime", "/rules", "/rules?drafts=1", "/rules/edit", "/goals", "/revenue", "/forms", "/retention", "/actions", "/actions/history", "/releases", "/handbook", "/ask"];
// Pages outside a project (the owner is an admin, so /users is allowed).
const global = ["/projects", ...ADMIN_PAGES, "/welcome", "/setup", "/setup/agent"];

const browser = await chromium.launch();
const ctx = await browser.newContext({ viewport: { width: 1360, height: 900 }, deviceScaleFactor: 2, reducedMotion: "reduce" });
const tab = await ctx.newPage();
const problems = [];
// A step that throws must not hide what was found before it.
process.on("uncaughtExceptionMonitor", () => console.error(problems.join("\n")));
tab.on("console", (m) => m.type() === "error" && problems.push(`${tab.url()}: ${m.text()}`));
tab.on("pageerror", (e) => problems.push(`${tab.url()}: ${e.message}`));

await tab.goto(`${server}/login`);
await tab.fill("input[name=token]", token);
await Promise.all([tab.waitForNavigation(), tab.click("button[type=submit]")]);

// One screenshot per mockup of UI v4 (#1294): Home before the feature map
// first, then the data that the other pages and every check below read.
await firstDays(browser, server, token, out, problems);
await plant(server, token, join(dirname(out), "demo", "meta.db"), problems);
await mockups(browser, server, token, out, problems);
await decide(tab, server, token, problems);

for (const theme of ["light", "dark"]) {
  await tab.goto(`${server}/theme/${theme}`);
  for (const p of pages) {
    const url = `${server}/p/default${p}`;
    const r = await tab.goto(url);
    if (!r || r.status() !== 200) problems.push(`${url}: HTTP ${r ? r.status() : "none"}`);
    // The icon sprite must not take space, and meters must have a length.
    // Matrix cells must carry their heat class, bucketed by tenths (UI v2,
    // #543: no inline style under the CSP, so the shade is a class).
    // Wherever a heat table shows (the roles × features matrix moved from
    // the board to the feature map page with UI v2.1, #618, #620), each of
    // its cells carries one.
    const [cells, shaded] = await tab.evaluate(() => {
      const all = [...document.querySelectorAll("table.heat .hc")];
      return [all.length, all.filter((c) => /\bp(10|\d)\b/.test(c.className)).length];
    });
    if (shaded < cells) problems.push(`${url}: ${cells - shaded} heat cells have no heat class`);
    const spriteHeight = await tab.evaluate(() => document.querySelector("svg.sprite")?.getBoundingClientRect().height ?? 0);
    if (spriteHeight > 0) problems.push(`${url}: icon sprite is visible`);
    const name = (p || "/board").slice(1).replace(/[\/?=]/g, "-");
    await tab.screenshot({ path: `${out}/${name}-${theme}.png`, fullPage: true });
  }
}
// Sidebar collapsed to icons (#170): remembered by a cookie, no script.
await tab.goto(`${server}/theme/light`);
await tab.goto(`${server}/p/default/events`);
await tab.goto(`${server}/nav/collapsed`);
const rail = await tab.evaluate(() => document.querySelector(".side")?.getBoundingClientRect().width ?? 0);
if (rail === 0 || rail > 80) problems.push(`sidebar did not collapse (width ${rail})`);
const current = await tab.locator('.side-nav a[aria-current="page"]').count();
if (current !== 1) problems.push(`the current page is not marked in the sidebar (${current})`);
await tab.screenshot({ path: `${out}/events-collapsed-light.png`, fullPage: true });
await tab.goto(`${server}/nav/expanded`);
// The sidebar fits without scrolling at laptop sizes (#402): Collapse stays on screen.
for (const [w, h] of [[1366, 768], [1280, 720]]) {
  await tab.setViewportSize({ width: w, height: h });
  await tab.goto(`${server}/p/default/events`);
  const fit = await tab.evaluate(() => {
    const side = document.querySelector(".side");
    // UI v2 (#540): the collapse link sits in the account menu, opened by
    // the account button at the bottom of the sidebar; that button must show.
    const c = document.querySelector(".side .me")?.getBoundingClientRect();
    return { scrolls: side ? side.scrollHeight > side.clientHeight + 1 : true, visible: !!c && c.bottom <= innerHeight && c.height > 0 };
  });
  if (fit.scrolls || !fit.visible) problems.push(`sidebar does not fit at ${w}x${h} (scrolls: ${fit.scrolls}, account menu visible: ${fit.visible})`);
  const tabs = await tab.locator('nav.section-tabs a[aria-current="page"]').count();
  if (tabs !== 1) problems.push(`the current tab is not marked at ${w}x${h} (${tabs})`);
}
// The palette (#1306): the shortcut opens it, the first line that matches is
// announced and Enter opens it; the Search link opens it too.
await tab.goto(`${server}/p/default/events`);
await tab.keyboard.press("Control+k");
await tab.keyboard.type("retention");
const active = await tab.evaluate(() => {
  const q = document.activeElement;
  const line = document.getElementById(q?.getAttribute("aria-activedescendant") ?? "");
  return { field: q?.id, line: line?.getAttribute("href"), on: line?.getAttribute("aria-selected") };
});
if (active.field !== "palette-q" || active.line !== "/p/default/retention" || active.on !== "true") problems.push(`palette: "retention" does not have its page ready (${JSON.stringify(active)})`);
await Promise.all([tab.waitForNavigation().catch(() => {}), tab.keyboard.press("Enter")]);
if (!tab.url().endsWith("/p/default/retention")) problems.push(`palette: Enter stayed on ${tab.url()}`);
await tab.click(".side .search-link");
if (!(await tab.evaluate(() => document.querySelector("#palette").matches(":popover-open")))) problems.push("palette: the Search link did not open it");
await tab.keyboard.type("zzqx");
if (!(await tab.isVisible("#palette-none"))) problems.push("palette: an unknown name says nothing");
await tab.keyboard.press("Escape");
for (const g of global) {
  const r = await tab.goto(`${server}${g}`);
  if (!r || r.status() !== 200) problems.push(`${g}: HTTP ${r ? r.status() : "none"}`);
  await tab.screenshot({ path: `${out}/global-${g.slice(1).replace(/\//g, "-")}.png`, fullPage: true });
}

// A slow page is sent before its content, and the lists of its filters come
// with it (D-371). Made here from a whole page: the bar keeps the values in use
// alone, and the whole bar follows in the template.
await tab.goto(`${server}/p/default/pages`);
const optionsOf = () => tab.$$eval(".page-tools select", (l) => l.map((s) => `${s.closest("[popover]")?.id} ${s.name}: ${[...s.options].map((o) => o.value)}`).join("\n"));
const wholeBar = await optionsOf();
await tab.route("**/p/default/pages", async (route) => {
  const whole = await (await route.fetch()).text();
  const [, bar] = whole.match(/<!--filters-->([^]*?)<!--\/filters-->/);
  const short = bar.replace(/<option value="[^"]*">[^<]*<\/option>/g, "");
  if (short === bar) problems.push("the filters of a slow page: nothing to complete, so nothing is checked");
  const slow = whole.replace(bar, () => short).replace("<!--page-->", (page) => `${page}<template id="filters-full">${bar}</template>`);
  await route.fulfill({ contentType: "text/html; charset=utf-8", body: slow });
});
await tab.goto(`${server}/p/default/pages`);
if ((await optionsOf()) !== wholeBar) problems.push("the lists of the filters of a slow page are not completed");
await tab.unroute("**/p/default/pages");

// Phones (#170): every page at 390 px wide must not scroll sideways (wide
// tables scroll inside their card), with a screenshot of each.
const phone = await browser.newContext({ viewport: { width: 390, height: 844 }, deviceScaleFactor: 2, isMobile: true, hasTouch: true, reducedMotion: "reduce" });
const pt = await phone.newPage();
await pt.goto(`${server}/login`);
await pt.fill("input[name=token]", token);
await Promise.all([pt.waitForNavigation(), pt.click("button[type=submit]")]);
for (const theme of ["light", "dark"]) {
  await pt.goto(`${server}/theme/${theme}`);
  for (const p of [...pages.map((x) => `/p/default${x}`), ...global]) {
    await pt.goto(`${server}${p}`);
    const over = await pt.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
    if (over > 1) {
      // Name the outermost elements that stick out, to fix them quickly.
      const culprits = await pt.evaluate(() => {
        const w = document.documentElement.clientWidth;
        const out = [];
        for (const el of document.querySelectorAll("body *")) {
          const r = el.getBoundingClientRect();
          // Skip what a scrolling box clips (it does not widen the page).
          let clipped = false;
          for (let a = el.parentElement; a; a = a.parentElement) {
            const s = getComputedStyle(a);
            if (s.overflowX === "auto" || s.overflowX === "hidden" || s.overflowX === "scroll") { clipped = true; break; }
          }
          if (!clipped && r.right > w + 1 && !(el.parentElement && el.parentElement.getBoundingClientRect().right > w + 1)) {
            out.push(`${el.tagName.toLowerCase()}${el.className && typeof el.className === "string" ? "." + el.className.trim().replace(/\s+/g, ".") : ""} (${Math.round(r.right - w)}px)`);
          }
        }
        return out.slice(0, 4).join(", ");
      });
      problems.push(`${p} (phone, ${theme}): the page scrolls sideways by ${over}px: ${culprits}`);
    }
    await pt.screenshot({ path: `${out}/phone${p.replace("/p/default", "").replace(/[\/?=]/g, "-") || "-board"}-${theme}.png`, fullPage: true });
  }
}
await typing(tab, pt, server, problems);
await walk(tab, server, out, "wide", problems);
await walk(pt, server, out, "phone", problems);
// The settings and Administration in each state they can open (#1432): none
// of them widens a phone, and nothing that opens over the page leaves it.
await pt.goto(`${server}/theme/light`);
const onPhone = await eachState(pt, server, problems, async (name) => {
  const bad = await pt.evaluate(() => {
    const w = document.documentElement.clientWidth;
    const over = document.documentElement.scrollWidth - w;
    const outside = [...document.querySelectorAll("main [popover], dialog[open]")].filter((e) => {
      const b = e.getBoundingClientRect();
      return b.width > 0 && (b.left < -1 || b.right > w + 1);
    });
    return [over > 1 ? `scrolls sideways by ${over}px` : "", ...outside.map((e) => `#${e.id || "dialog"} leaves the screen`)].filter(Boolean);
  });
  if (bad.length) problems.push(`${name} (phone): ${bad.join(", ")}`);
  await pt.screenshot({ path: `${out}/phone-state-${name.replace(/[^a-z0-9]+/gi, "-")}.png` });
});
console.log(`settings on a phone: ${onPhone.links} lines and dialogs, ${onPhone.popovers} menus and explanations, ${onPhone.refused} refused forms`);
// Phones, one line at the top (#801): at 375 × 667 the sticky header is a
// single row of at most 56 px on the board, a feature page, the settings
// and the setup, with no sidebar; the logo leads home and the Menu button
// opens the menu (Esc closes it, #1028), and the environment changes from
// the filters sheet.
const se = await phone.newPage();
await se.setViewportSize({ width: 375, height: 667 });
await se.goto(`${server}/theme/light`);
await se.goto(`${server}/p/default/map`);
const featureHref = await se.evaluate(() => document.querySelector("main a[href*='/features/']:not([href*='/features/map.'])")?.getAttribute("href") ?? "");
const phonePages = ["/p/default", featureHref || "/p/default/map", "/p/default/settings", "/setup"];
for (const p of phonePages) {
  await se.goto(`${server}${p}`);
  const head = await se.evaluate(() => {
    const t = document.querySelector("header.topbar");
    const side = document.querySelector(".side");
    return { h: t ? t.getBoundingClientRect().height : -1, side: side ? side.getBoundingClientRect().width : 0 };
  });
  if (head.h <= 0 || head.h > 56) problems.push(`${p} (375 px): the header is ${head.h}px high, not one line of at most 56 px`);
  if (head.side > 0) problems.push(`${p} (375 px): the sidebar still takes ${head.side}px`);
  await se.screenshot({ path: `${out}/se${p.replace(/[\/?=]/g, "-")}.png` });
}
await se.goto(`${server}/p/default`);
const home = await se.getAttribute(".logo-btn", "href");
if (home !== "/") problems.push(`375 px: the logo leads to ${home}, not home`);
await se.click(".bar-btn[popovertarget=nav-drawer]");
const menuOpen = await se.evaluate(() => document.querySelector("#nav-drawer")?.matches(":popover-open") ?? false);
if (!menuOpen) problems.push("375 px: the Menu button did not open the menu");
await se.keyboard.press("Tab");
const inMenu = await se.evaluate(() => !!document.activeElement?.closest("#nav-drawer"));
if (!inMenu) problems.push("375 px: Tab after the Menu button does not go into the menu");
await se.screenshot({ path: `${out}/se-menu.png` });
await se.keyboard.press("Escape");
const menuClosed = await se.evaluate(() => !document.querySelector("#nav-drawer")?.matches(":popover-open"));
if (!menuClosed) problems.push("375 px: Esc did not close the menu");
await se.click(".bar-btn[popovertarget=nav-drawer]");
await se.click("#nav-drawer .drawer-x");
const crossed = await se.evaluate(() => [document.querySelector("#nav-drawer")?.matches(":popover-open"), document.activeElement?.getAttribute("popovertarget")]);
if (crossed[0] || crossed[1] !== "nav-drawer") problems.push(`375 px: the close button of the menu: still open (${crossed[0]}), or the focus is not back on Menu (${crossed[1]})`);
await se.click(".filters-btn");
const envs = await se.$$eval("#ctx-sheet select[name=env] option", (os) => os.map((o) => ({ v: o.value, on: o.selected })));
const other = envs.find((o) => !o.on);
if (!(await se.isVisible("#ctx-sheet select[name=env]"))) problems.push("375 px: the filters sheet did not open");
else if (other) {
  await se.selectOption("#ctx-sheet select[name=env]", other.v);
  await se.screenshot({ path: `${out}/se-filters.png` });
  await Promise.all([se.waitForNavigation(), se.click("#ctx-sheet button[type=submit]")]);
  const badge = (await se.textContent(".page-tools .env-badge"))?.trim() ?? "";
  if (!se.url().includes(`env=${encodeURIComponent(other.v)}`)) problems.push(`375 px: Apply did not set the environment (${se.url()})`);
  if (!badge.endsWith(other.v)) problems.push(`375 px: the filters show "${badge}", not the environment ${other.v}`);
  if (!(await se.textContent(".filters-btn"))?.includes("·")) problems.push("375 px: the Filters button does not count the changed environment");
} else console.log("375 px: one environment only, the change from the sheet is not checked");
await phone.close();

// Accessibility (#161): axe-core on every page, light and dark. Injecting a
// script needs a context that bypasses the CSP; the checks above ran under it.
const advice = [];
const a11y = await browser.newContext({ viewport: { width: 1360, height: 900 }, bypassCSP: true, reducedMotion: "reduce" });
const at = await a11y.newPage();
await at.goto(`${server}/login`);
const loginIssues = await audit(at, "/login");
await at.fill("input[name=token]", token);
await Promise.all([at.waitForNavigation(), at.click("button[type=submit]")]);
const found = [...loginIssues];
for (const theme of ["light", "dark"]) {
  await at.goto(`${server}/theme/${theme}`);
  for (const p of [...pages.map((x) => `/p/default${x}`), ...global]) {
    await at.goto(`${server}${p}`);
    found.push(...(await audit(at, `${p} (${theme})`)));
  }
  await eachState(at, server, problems, async (name) => found.push(...(await audit(at, `${name} (${theme})`))));
}
// WCAG 2.2 AA (#303): every impact fails, minor included. Best practices
// are listed as warnings and do not fail the run.
async function audit(page, label) {
  await page.addScriptTag({ path: axePath });
  const res = await page.evaluate(() =>
    window.axe.run(document, { runOnly: ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa", "best-practice"], resultTypes: ["violations"] }),
  );
  const line = (v) => `${label}: ${v.id} (${v.impact}) x${v.nodes.length}: ${v.help}; e.g. ${v.nodes[0]?.target?.join(" ")}`;
  const wcag = (v) => v.tags.some((t) => /^wcag2(1|2)?a{1,2}$/.test(t));
  advice.push(...res.violations.filter((v) => !wcag(v)).map(line));
  return res.violations.filter(wcag).map(line);
}
// Keyboard (#303): every sidebar link and the board's filter button can be
// reached with Tab, and Enter on a sidebar link opens its page.
const keys = await a11y.newPage();
await keys.goto(`${server}/p/default`);
const targets = await keys.$$eval("nav.side-nav a, form.filters button", (els) => els.map((e) => e.getAttribute("href") || e.textContent.trim()));
const reached = new Set();
for (let i = 0; i < 80 && reached.size < targets.length; i++) {
  await keys.keyboard.press("Tab");
  const t = await keys.evaluate(() => { const e = document.activeElement; return e ? e.getAttribute("href") || e.textContent.trim() : ""; });
  if (targets.includes(t)) reached.add(t);
}
const missed = targets.filter((t) => !reached.has(t));
if (missed.length) problems.push(`keyboard: not reachable with Tab: ${missed.join(", ")}`);
await keys.focus("nav.side-nav a[href$='/events']").catch(() => {});
await Promise.all([keys.waitForNavigation().catch(() => {}), keys.keyboard.press("Enter")]);
if (!keys.url().endsWith("/events")) problems.push(`keyboard: Enter on the Events link stayed on ${keys.url()}`);
console.log(`keyboard: ${reached.size}/${targets.length} controls reached with Tab`);
if (advice.length) console.log("accessibility advice (best practice, not failing):\n" + advice.join("\n"));
if (found.length) {
  problems.push("accessibility (axe, WCAG 2.2 AA):", ...found);
} else {
  console.log("accessibility: no WCAG 2.2 AA axe violation");
}

// JavaScript off (#892, D-136): first-party scripts only enhance, so every
// page signs in, renders and posts its forms without them. Its own context:
// the Appearance post below changes this context's cookies only.
const noJs = await browser.newContext({ viewport: { width: 1360, height: 900 }, javaScriptEnabled: false, reducedMotion: "reduce" });
const nj = await noJs.newPage();
await nj.goto(`${server}/login`);
await nj.fill("form[action='/login'] input[name=token]", token);
await Promise.all([nj.waitForNavigation(), nj.click("form[action='/login'] button[type=submit]")]);
if (new URL(nj.url()).pathname === "/login") problems.push(`JS off: the sign-in form did not sign in (still on ${nj.url()})`);
// Path and the title it opens (the `<title>` starts with it).
const noJsPages = [
  ["/p/default", "Home"],
  ["/p/default/events", "Events"],
  ["/p/default/setup", "Setup progress"],
  // Where the Search link leads without the palette's script.
  ["/p/default/go", "Go to"],
  // Administration: /settings opens its first tab.
  // A project's settings, tab by tab.
  ["/p/default/settings", "Settings"],
  ["/p/default/settings/install", "Install"],
  ["/p/default/settings/alerts", "Alert settings"],
  ["/p/default/settings/sharing", "Share links"],
  ["/p/default/settings/environments", "Environments"],
  ["/p/default/settings/data", "Project data"],
  ["/settings", "Team"],
  ["/users", "Team"],
  ["/settings/tokens", "API tokens"],
  ["/settings/ai", "AI"],
  ["/settings/alerts", "Alert channels"],
  ["/settings/status-page", "Instance status page"],
  ["/settings/storage", "Storage and backups"],
  ["/audit", "Audit log"],
  ["/settings/about", "About"],
  // My profile.
  ["/me", "My profile"],
  ["/me/sign-in", "Sign-in"],
  ["/me/appearance", "Appearance"],
  ["/me/tokens", "Your API tokens"],
];
let forms = 0;
let scriptControls = 0;
for (const [p, title] of noJsPages) {
  const r = await nj.goto(`${server}${p}`);
  const where = `JS off: ${p}`;
  if (!r || r.status() !== 200) {
    problems.push(`${where}: HTTP ${r ? r.status() : "none"}`);
    continue;
  }
  const got = await nj.title();
  if (!got.startsWith(title)) problems.push(`${where}: the title is "${got}", not "${title}"`);
  const h1 = (await nj.locator("main h1").first().textContent().catch(() => ""))?.trim() ?? "";
  const main = (await nj.locator("main").first().innerText().catch(() => "")).trim();
  if (!h1) problems.push(`${where}: no heading in main`);
  if (main.length <= h1.length) problems.push(`${where}: main shows nothing beyond its heading`);
  // Every form on screen can be sent without a script: it has a visible submit control.
  for (const f of await nj.locator("main form").all()) {
    if (!(await f.isVisible())) continue;
    forms++;
    const submit = f.locator("button:not([type]), button[type=submit], input[type=submit]");
    let shown = false;
    for (const b of await submit.all()) shown ||= await b.isVisible();
    if (!shown) problems.push(`${where}: a form (action ${await f.getAttribute("action")}) has no visible submit button`);
  }
  // A control a script reveals (D-136: rendered hidden) stays hidden here.
  for (const c of await nj.locator("button.pw-toggle, button.copy").all()) {
    scriptControls++;
    if (await c.isVisible()) problems.push(`${where}: a script-revealed control shows with JavaScript off`);
  }
}
// A settings form posts: the Appearance theme changes and is shown checked.
await nj.goto(`${server}/me/appearance`);
const before = await nj.locator("form[action='/me/appearance'] input[name=theme]:checked").getAttribute("value").catch(() => null);
const next = before === "dark" ? "light" : "dark";
// The form opens behind the card's Edit button, a native popover (#1049).
await nj.click("button[popovertarget='look-edit']:not([popovertargetaction=hide])");
// Click the option's label, as a person does: its swatch covers the radio.
await nj.click(`form[action='/me/appearance'] label:has(input[name=theme][value=${next}])`);
await Promise.all([nj.waitForNavigation(), nj.click("form[action='/me/appearance'] button[type=submit]")]);
const after = await nj.locator("form[action='/me/appearance'] input[name=theme]:checked").getAttribute("value").catch(() => null);
if (after !== next || after === before) problems.push(`JS off: the Appearance form did not save (theme ${before} -> ${after}, wanted ${next})`);
await withoutScript(nj, server, problems);
await noJs.close();
console.log(`JS off: ${noJsPages.length} pages, ${forms} forms with a submit button, ${scriptControls} script controls hidden, theme ${before} -> ${after}`);
await cards(browser, server, token, out, problems);
await browser.close();

if (problems.length) {
  console.error(problems.join("\n"));
  process.exit(1);
}
console.log(`ok: ${pages.length * 2 + global.length} pages, no console errors; screenshots in ${out}`);
