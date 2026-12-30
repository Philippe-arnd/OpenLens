// UX audit screenshots: every dashboard page on demo data, full page, plus
// a JSON report of what each page says (word counts, long help text,
// empty-looking cells). Taken twice: on the demo as it comes (setup under
// way), then once the first-hour steps are done (feature map pushed, app
// address set), so a review sees what stays on screen after setup. For
// design reviews only: kept as the `audit-shots` artifact of the
// "Screenshots" workflow, never published, and never fails the run.
// Usage: node scripts/e2e/audit-shots.mjs <server-url> <admin-token> <out-dir>
import { chromium, devices } from "playwright";
import { mkdirSync, writeFileSync } from "node:fs";

const [server, token, out] = process.argv.slice(2);
if (!server || !token || !out) {
  console.error("usage: audit-shots.mjs <server-url> <admin-token> <out-dir>");
  process.exit(2);
}
mkdirSync(out, { recursive: true });

const P = "/p/default";
const PAGES = [
  "/projects", "/portfolio", "/settings/ai", "/settings/tokens", "/settings/storage", "/settings/status-page", "/users", "/audit", "/me",
  P, `${P}/ask`, `${P}/releases`, `${P}/live`,
  `${P}/errors`, `${P}/routes`, `${P}/replays`, `${P}/uptime`,
  `${P}/events`, `${P}/pages`, `${P}/heatmap`, `${P}/forms`, `${P}/flows`,
  `${P}/audience`, `${P}/retention`, `${P}/churn`, `${P}/revenue`, `${P}/acquisition`,
  `${P}/features`, `${P}/map`, `${P}/goals`, `${P}/flags`, `${P}/surveys`, `${P}/actions`, `${P}/actions/history`, `${P}/digest`, `${P}/timeline`,
  `${P}/setup`, `${P}/settings`, `${P}/settings/install`, `${P}/settings/alerts`, `${P}/settings/sharing`,
  `${P}/settings/environments`, `${P}/settings/data`,
];
const PHONE_PAGES = [P, `${P}/errors`, `${P}/events`, `${P}/settings`];

const slug = (p) => (p.replace(/^\/p\/default/, "p").replace(/\//g, "_").replace(/^_/, "") || "root");
const browser = await chromium.launch();

async function context(device) {
  const ctx = await browser.newContext({ reducedMotion: "reduce", ...device });
  const tab = await ctx.newPage();
  await tab.goto(`${server}/login`);
  const fold = tab.locator("details.token-login");
  if ((await fold.count()) > 0 && !(await fold.evaluate((d) => d.open))) await fold.locator("summary").click();
  await tab.fill("input[name=token]", token);
  await Promise.all([tab.waitForNavigation(), tab.locator("input[name=token]").press("Enter")]);
  await tab.goto(`${server}/theme/light`);
  return tab;
}

const report = [];
async function shoot(tab, path, suffix) {
  const name = `${slug(path)}${suffix}`;
  let status = 0;
  try {
    const r = await tab.goto(`${server}${path}`, { timeout: 60_000 });
    status = r ? r.status() : 0;
    await tab.waitForLoadState("networkidle", { timeout: 60_000 });
    for (let i = 0; i < 30 && (await tab.locator(".board-waiting:visible").count()) > 0; i++) await tab.waitForTimeout(2000);
    await tab.evaluate(() => document.fonts.ready);
    const facts = await tab.evaluate(() => {
      const words = (el) => (el?.innerText || "").split(/\s+/).filter(Boolean).length;
      const main = document.querySelector("main");
      const muted = [...document.querySelectorAll("main p.muted, main .muted p, main p.hint, main footer p")]
        .map((p) => ({ words: words(p), text: p.innerText.slice(0, 160) }))
        .filter((m) => m.words >= 15);
      const cells = [...document.querySelectorAll("main td")];
      const dash = cells.filter((td) => /^[—–-]?$/.test(td.innerText.trim())).length;
      return {
        title: document.title,
        h1: document.querySelector("main h1")?.innerText || "",
        main_words: words(main),
        height: document.documentElement.scrollHeight,
        long_help: muted,
        cells: cells.length,
        empty_cells: dash,
        sections: [...document.querySelectorAll("main h2")].map((h) => h.innerText.slice(0, 80)),
      };
    });
    await tab.screenshot({ path: `${out}/${name}.png`, fullPage: true });
    report.push({ name, path, status, ...facts });
  } catch (e) {
    report.push({ name, path, status, error: String(e).slice(0, 300) });
  }
}

// The demo's map: its planted features and roles (crates/testkit).
const MAP = `version: 1
roles:
  - { key: member, match: ["member"] }
  - { key: admin, match: ["admin"] }
  - { key: viewer, match: ["viewer"] }
  - { key: billing, match: ["billing"] }
features:
  - { key: dashboard, name: Dashboard, entry: { routes: ["/home"] }, success: $pageview }
  - { key: reports, name: Reports, entry: { routes: ["/reports"] }, success: $pageview }
  - { key: search, name: Search, entry: { routes: ["/search"], selectors: ['[data-feature="search"]'] }, success: $click }
  - { key: export, name: Export, entry: { selectors: ['[data-feature="export"]'] }, success: $click }
  - { key: billing, name: Billing, entry: { routes: ["/billing"] }, success: $pageview }
`;

// Second pass: the steps a person finishes in the first hour, so the
// pages show what stays once setup is done.
async function finishSetup(tab) {
  const log = {};
  const r = await tab.request.put(`${server}/api/projects/default/feature-map`, {
    headers: { authorization: `Bearer ${token}`, "content-type": "text/plain" },
    data: MAP,
  });
  log.map = `${r.status()} ${(await r.text()).slice(0, 300)}`;
  try {
    await tab.goto(`${server}/p/default/settings?edit=address`);
    await tab.fill("#project-url", "https://app.example.com");
    await Promise.all([tab.waitForNavigation(), tab.locator("#project-url").press("Enter")]);
    log.app_url = "submitted";
  } catch (e) {
    log.app_url = String(e).slice(0, 200);
  }
  return log;
}

try {
  const desk = await context({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 1 });
  for (const p of PAGES) await shoot(desk, p, "");
  const phone = await context(devices["iPhone 13"]);
  for (const p of PHONE_PAGES) await shoot(phone, p, "-phone");
  const setup = await finishSetup(desk);
  for (const p of PAGES.filter((x) => x.startsWith(P))) await shoot(desk, p, "-done");
  for (const p of PHONE_PAGES) await shoot(phone, p, "-phone-done");
  writeFileSync(`${out}/report.json`, JSON.stringify({ setup, pages: report }, null, 2));
  console.log(`${report.length} pages, ${report.filter((r) => r.error).length} errors`);
} finally {
  await browser.close();
}
