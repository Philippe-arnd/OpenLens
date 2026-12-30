// The decisions in a real browser (#1329, #1330, #1331, #1332, #1338), for
// screens.mjs: the cards of Next actions, one opened, why it is dismissed, the
// undo bar, the history, one recommendation, and the dialog of a goal.

const PAGE = "/p/default/actions";

/** Two findings that ask for a decision, so the pages show cards. */
export async function plant(tab, server, token, problems) {
  const found = [
    ["Half of the people leave the address page.", "high"],
    ["The search finds nothing one time out of three.", "medium"],
  ];
  for (const [reason, priority] of found) {
    const r = await tab.request.post(`${server}/api/projects/default/findings`, {
      headers: { authorization: `Bearer ${token}` },
      data: { kind: "app", conclusion: "problem", reason, priority },
    });
    if (!r.ok()) problems.push(`decisions: a finding is not recorded: ${r.status()} ${(await r.text()).slice(0, 200)}`);
  }
}

/** The card on screen: its element id. */
const shown = (tab) => tab.evaluate(() => [...document.querySelectorAll(".ncard")].find((c) => c.checkVisibility())?.id ?? "");

/** A finger moves by `by` pixels on the title of the card. */
const swipe = (tab, by) =>
  tab.evaluate((by) => {
    const card = [...document.querySelectorAll(".ncard")].find((c) => c.checkVisibility());
    const title = card.querySelector("h2");
    const at = (type, x) => title.dispatchEvent(new PointerEvent(type, { bubbles: true, isPrimary: true, pointerId: 1, pointerType: "touch", clientX: x, clientY: 300 }));
    at("pointerdown", 200);
    at("pointermove", 200 + by);
    at("pointerup", 200 + by);
  }, by);

/** Walk through the decisions, with a screenshot of each step. */
export async function walk(tab, server, out, size, problems) {
  const say = (what) => problems.push(`decisions (${size}): ${what}`);
  for (const theme of ["light", "dark"]) {
    const shoot = (name) => tab.screenshot({ path: `${out}/${name}-${size}-${theme}.png`, fullPage: true });
    await tab.goto(`${server}/theme/${theme}`);
    await tab.goto(`${server}${PAGE}`);
    const first = await shown(tab);
    if (!first) {
      say("no card on Next actions");
      return;
    }
    // A swipe and an arrow key show another card, and decide nothing.
    await swipe(tab, -150);
    const second = await shown(tab);
    if (second === first) say("a swipe to the left does not show the next card");
    await swipe(tab, 20);
    if ((await shown(tab)) !== second) say("a short move changes the card");
    await tab.focus(`#${second}`);
    await tab.keyboard.press("ArrowLeft");
    if ((await shown(tab)) !== first) say("the left arrow does not show the previous card");

    await tab.goto(`${server}${PAGE}`);
    const card = `#${await shown(tab)}`;
    await tab.click(`${card} .nc-open > summary`);
    await shoot("actions-open");
    await tab.click(`${card} [popovertarget^=why-]:not([popovertargetaction])`);
    if (!(await tab.isVisible(`${card} .nc-why`))) say("Dismiss does not ask why");
    await shoot("actions-why");
    await Promise.all([tab.waitForNavigation(), tab.click(`${card} .nc-reasons button >> nth=0`)]);
    if (!(await tab.isVisible(".nc-done"))) say("no bar says that it is dismissed");
    await shoot("actions-done");
    await tab.goto(`${server}${PAGE}/history`);
    await shoot("actions-history-dismissed");
    await tab.click(".h-what a");
    await shoot("recommendation");
    await Promise.all([tab.waitForNavigation(), tab.click("form[action$='/undo'] button")]);
    if ((await shown(tab)) === "") say("Undo does not bring the card back");
    await tab.goto(`${server}/p/default/goals?set`);
    await shoot("goal-dialog");
  }
}
