// One screenshot per mockup of UI v4, under the mockup's own name, so that a
// person can put the two side by side: `mockups/<Name>-<theme>.png` for the
// wide screen, `mockups/<Name>Phone-<theme>.png` at 390 px.
//
// These shots compare looks; the checks are in screens.mjs. A page that does
// not answer is a problem, but a dialog or a row that is not there is only
// said in the log: a mockup may be ahead of the product.
import { mkdirSync } from "node:fs";
import { asked } from "./screens-ask.mjs";

const P = "/p/default";
const FEW = "/p/first-days";

/** Click the first of `selectors` that shows. */
const press = (...selectors) => async (tab) => {
  for (const s of selectors) {
    const it = tab.locator(s).filter({ visible: true }).first();
    if (await it.count()) {
      await it.click();
      return;
    }
  }
  throw new Error(`nothing to press: ${selectors.join(" or ")}`);
};
/** The handbook once its numbers are read in the background, one line open. */
const written = async (tab) => {
  for (let i = 0; i < 30 && (await tab.getByText("Being read", { exact: true }).count()); i++) {
    await tab.waitForTimeout(1_000);
    await tab.reload();
  }
  await press("#f-checkout > summary")(tab);
};
/** Home once it is counted with the demo data: the server first shows what it
 * counted before, where no end event had come. */
const settled = async (tab) => {
  for (let i = 0; i < 30 && (await tab.getByText("Not received", { exact: true }).count()); i++) {
    await tab.waitForTimeout(1_000);
    await tab.reload();
  }
};
/** Churn once its rates are counted in the background. */
const churned = async (tab) => {
  for (let i = 0; i < 30 && (await tab.getByText("These numbers are being counted").count()); i++) {
    await tab.waitForTimeout(1_000);
    await tab.reload();
  }
};
/** The cards of Next actions once their curves are there: the server counts
 * the days every ten minutes. It waits once, three minutes at most. */
let patience = 36;
const drawn = async (tab) => {
  for (; patience > 0 && !(await tab.locator(".nc-card .mchart").count()); patience--) {
    await tab.waitForTimeout(5_000);
    await tab.reload();
  }
  if (!(await tab.locator(".nc-card .mchart").count())) throw new Error("no curve on a card yet");
};
/** The page of one recommendation: of the first card, else of a past one. */
const recommendation = async (tab) => {
  const card = tab.locator(".ncard");
  if (await card.count()) {
    await tab.goto(new URL(`${P}/actions/${(await card.first().getAttribute("id")).replace("card-", "")}`, tab.url()).href);
    return;
  }
  await tab.goto(new URL(`${P}/actions/history`, tab.url()).href);
  await press(".h-what a")(tab);
};
/** Drag the first decision to the left, as a thumb does. */
const swipe = async (tab) => {
  // The page has finished to come in.
  await tab.waitForTimeout(800);
  const box = await tab.locator(".nc-card").first().boundingBox();
  if (!box) throw new Error("no decision to swipe");
  const y = box.y + Math.min(60, box.height / 2);
  const cdp = await tab.context().newCDPSession(tab);
  const touch = (type, x) => cdp.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x, y }] });
  await touch("touchStart", 320);
  for (const x of [280, 230, 180, 150]) await touch("touchMove", x);
};

// [mockup, address, what to do first, where: "wide", "phone" or both]
const SCREENS = [
  ["HomeA3", P, settled],
  ["HomeFirstDays", FEW],
  ["HomeA3Perf", `${P}?m=performance`],
  ["HomeErrors", `${P}?m=errors`],
  ["HomeInfo", P, press(".kpi-info", "main .info-btn", "main button[popovertarget]"), "phone"],
  ["Ask", `${P}/ask`],
  ["Releases", `${P}/releases`],
  ["Timeline", `${P}/timeline`],
  ["Live", `${P}/live`],
  ["Uptime", `${P}/uptime`],
  ["Errors", `${P}/errors`],
  ["Routes", `${P}/routes`],
  ["Replays", `${P}/replays`],
  ["Replay", `${P}/replays/recorded-0`],
  ["Events", `${P}/events`],
  ["Pages", `${P}/pages`],
  ["Heatmap", `${P}/heatmap?path=/checkout`],
  ["Forms", `${P}/forms`],
  ["Flow", `${P}/flows`],
  ["Audience", `${P}/audience`],
  // Three pages without a mockup.
  ["AudienceVisitors", `${P}/audience/visitors`],
  ["Accounts", `${P}/accounts`],
  ["AcquisitionLifecycle", `${P}/acquisition?view=lifecycle`],
  ["Person", `${P}/people/u2`],
  ["Retention", `${P}/retention`],
  ["Acquisition", `${P}/acquisition`],
  ["Revenue", `${P}/revenue`],
  ["Features", `${P}/features`],
  ["Feature", `${P}/features/checkout`],
  ["Goals", `${P}/goals`],
  ["GoalsSet", `${P}/goals?set`, undefined, "wide"],
  ["Flags", `${P}/flags`],
  ["Surveys", `${P}/surveys`],
  ["Feedback", `${P}/feedback`],
  ["Handbook", `${P}/handbook`, written],
  ["Digest", `${P}/digest`],
  ["Settings", `${P}/settings`],
  ["SettingsInstall", `${P}/settings/install`],
  ["SettingsAlerts", `${P}/settings/alerts`],
  ["SettingsSharing", `${P}/settings/sharing`],
  ["SettingsEnv", `${P}/settings/environments`],
  ["SettingsData", `${P}/settings/data`],
  ["Admin", "/settings/storage"],
  ["Team", "/users"],
  ["TeamInvite", "/users", press("[popovertarget=invite]", "main .heading button", "main button[popovertarget]")],
  ["AdminTokens", "/settings/tokens"],
  ["AdminAI", "/settings/ai"],
  ["AdminAlerts", "/settings/alerts"],
  ["AdminStatus", "/settings/status-page"],
  ["AdminAbout", "/settings/about"],
  ["AdminAudit", "/audit"],
  // Late: the server reads the rules and the churn in the background first.
  ["NextDetail", `${P}/actions`, press(".nc-open > summary")],
  ["NextWhy", `${P}/actions`, press("[popovertarget^=why-]")],
  ["NextHistory", `${P}/actions/history`],
  ["NextSwipe", `${P}/actions`, swipe, "phone"],
  // One recommendation has a page of its own, without a mockup.
  ["NextOne", `${P}/actions`, recommendation],
  ["AlertRules", `${P}/rules`],
  ["AlertRuleNew", `${P}/rules/edit`],
  ["Palette", P, (tab) => tab.keyboard.press("Control+k"), "wide"],
  ["Nav", P, press(".bar-btn[popovertarget=nav-drawer]"), "phone"],
];
// A dialog and a menu stand over the page: only what the screen shows.
const ONE_SCREEN = new Set(["HomeInfo", "NextWhy", "NextSwipe", "GoalsSet", "AlertRuleNew", "TeamInvite", "Palette", "Nav"]);

/** Home before anything is set up, and a project of a few days. To call
 * before the demo data is planted. */
export async function firstDays(browser, server, token, out, problems) {
  mkdirSync(`${out}/mockups`, { recursive: true });
  const headers = { authorization: `Bearer ${token}`, "content-type": "application/json" };
  const made = await fetch(`${server}/api/projects`, { method: "POST", headers, body: JSON.stringify({ name: "First days" }) });
  const project = made.ok ? await made.json() : {};
  if (project.id !== "first-days") problems.push(`mockups: the project of the first days: ${made.status} ${project.id}`);
  const now = Date.now();
  const batch = Array.from({ length: 24 }, (_, i) => ({
    event: "$pageview", distinct_id: `p${i % 6}`, session_id: `first-${i % 6}`, timestamp: new Date(now - i * 240_000).toISOString(),
    properties: { $pathname: ["/home", "/orders", "/settings"][i % 3], $environment: "production" },
  }));
  const sent = await fetch(`${server}/capture`, { method: "POST", headers, body: JSON.stringify({ key: project.key, batch }) });
  if (!sent.ok) problems.push(`mockups: the events of the first days: ${sent.status}`);
  await each(browser, server, token, out, problems, [["HomeMissing", P]]);
}

/** Every other screen. To call once the demo data is there. */
export async function mockups(browser, server, token, out, problems) {
  mkdirSync(`${out}/mockups`, { recursive: true });
  // The address of the app, without which Uptime asks for it. The server then
  // asks this one (reserved for examples) every minute.
  const first = await signedIn(browser, server, token, "wide");
  await first.tab.goto(`${server}${P}/settings?edit=address`);
  await first.tab.fill("main input[name=app_url]", "https://example.com");
  await Promise.all([first.tab.waitForNavigation(), first.tab.locator("main form:has(input[name=app_url]) button[type=submit]").first().click()]);
  // A link to read only and the rule of an address: only forms make them.
  await send(first.tab, `${server}${P}/settings/sharing`, "#share-new form[method=post]", { note: "For the partners" }, problems);
  await send(first.tab, `${server}${P}/settings/environments`, "#add-rule form[method=post]", { host: "*.qa.example.com", env: "staging" }, problems);
  await first.ctx.close();
  await each(browser, server, token, out, problems, SCREENS);
  const { ctx, tab } = await signedIn(browser, server, token, "wide");
  // Ask with a model, against the mockup of an answer; then without, as before.
  await asked(tab, server, P, problems, () => each(browser, server, token, out, problems, [["AskAnswer", `${P}/ask`]]));
  for (const theme of ["light", "dark"]) {
    await tab.goto(`${server}/theme/${theme}`);
    await tab.goto(`${server}${P}`);
    await tab.goto(`${server}/nav/collapsed`);
    await tab.goto(`${server}${P}`);
    await tab.screenshot({ path: `${out}/mockups/Rail-${theme}.png` });
    await tab.goto(`${server}/nav/expanded`);
  }
  await ctx.close();
}

/** What the server counts in the background first: the churn, the curves of
 * Next actions. To call last. */
export const cards = (browser, server, token, out, problems) =>
  each(browser, server, token, out, problems, [
    ["Churn", `${P}/churn`, churned],
    ["HomeChurn", `${P}?m=churn`],
    ["NextActions", `${P}/actions`, drawn],
  ]);

/** Fills the fields of a form of a page and sends it. */
async function send(tab, page, form, fields, problems) {
  await tab.goto(page);
  await Promise.all([tab.waitForNavigation(), tab.evaluate(([where, values]) => {
    const f = document.querySelector(where);
    for (const [name, value] of Object.entries(values)) f.elements[name].value = value;
    f.requestSubmit(f.querySelector("button[type=submit]"));
  }, [form, fields])]);
  if (await tab.locator("main .error-summary").count()) problems.push(`mockups: ${page}: the form was refused`);
}

async function signedIn(browser, server, token, size) {
  const phone = { viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true };
  const ctx = await browser.newContext({ ...(size === "phone" ? phone : { viewport: { width: 1440, height: 900 } }), deviceScaleFactor: 1, reducedMotion: "reduce" });
  const tab = await ctx.newPage();
  tab.setDefaultTimeout(15_000);
  await tab.goto(`${server}/login`);
  await tab.fill("input[name=token]", token);
  await Promise.all([tab.waitForNavigation(), tab.click("button[type=submit]")]);
  return { ctx, tab };
}

async function each(browser, server, token, out, problems, screens) {
  const notes = new Set();
  for (const size of ["wide", "phone"]) {
    const { ctx, tab } = await signedIn(browser, server, token, size);
    for (const theme of ["light", "dark"]) {
      await tab.goto(`${server}/theme/${theme}`);
      for (const [name, address, act, only] of screens) {
        if (only && only !== size) continue;
        const shown = `${name}${size === "phone" ? "Phone" : ""}`;
        // The card follows the thumb unless less motion is asked for.
        await tab.emulateMedia({ reducedMotion: name === "NextSwipe" ? "no-preference" : "reduce" });
        const status = (await tab.goto(`${server}${address}`))?.status() ?? 0;
        if (status !== 200) problems.push(`mockups: ${shown}: HTTP ${status}`);
        try {
          await act?.(tab);
        } catch (e) {
          notes.add(`${shown}: ${e.message.split("\n")[0]}`);
        }
        await tab.screenshot({ path: `${out}/mockups/${shown}-${theme}.png`, fullPage: !ONE_SCREEN.has(name) });
      }
    }
    await ctx.close();
  }
  if (notes.size) console.log(`mockups not reached (not failing):\n${[...notes].join("\n")}`);
}
