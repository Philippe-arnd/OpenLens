// A search that applies while it is typed (D-450), in a real browser, for
// screens.mjs: with a keyboard, on a touch screen, and what stops it. And a
// card of Next actions that the mouse left before it moved.

const PAUSE = 900; // Longer than the delay of filters.js.
const FIELD = ".search-row input[name=search]";

/** What the address asks for. */
const asked = (tab) => new URL(tab.url()).searchParams.get("search");

/** `tab` has a mouse, `phone` has none. */
export async function typing(tab, phone, server, problems) {
  const say = (what) => problems.push(`typing: ${what}`);
  const events = `${server}/p/default/events`;

  // A part of a name finds, and the field keeps the focus on the next page.
  await tab.goto(events);
  await tab.locator(FIELD).last().click();
  await tab.keyboard.type("pagev", { delay: 40 });
  try {
    await tab.waitForURL((u) => u.searchParams.get("search") === "pagev", { timeout: 15_000 });
    await tab.waitForFunction(() => {
      const x = document.activeElement;
      return x?.name === "search" && x.value === "pagev" && x.checkVisibility() && x.selectionStart === 5;
    }, undefined, { timeout: 15_000 });
    if (!(await tab.locator(".ev-list .lline").count())) say("a part of the name of an event finds nothing");
  } catch (e) {
    say(`the search does not apply, or its field loses the focus: ${e.message.split("\n")[0]}`);
  }

  // A whole name waits for Enter, with its button there.
  await tab.goto(events);
  await tab.locator("details.ev-add > summary").last().click();
  await tab.locator("details.ev-add input[name=person]").last().fill("u");
  await tab.waitForTimeout(PAUSE);
  if (new URL(tab.url()).searchParams.has("person")) say("the id of a person applies before Enter");
  if (!(await tab.locator("details.ev-add button[type=submit]").last().isVisible())) say("the filters with a whole name lost their button");

  // A word being composed is not finished.
  await tab.goto(events);
  await tab.locator(FIELD).last().fill("ab");
  await tab.locator(FIELD).last().dispatchEvent("compositionstart");
  await tab.waitForTimeout(PAUSE);
  if (asked(tab) !== null) say("a word applies while it is composed");

  // Each page would close the keyboard of a phone.
  await phone.goto(events);
  await phone.locator(FIELD).last().fill("pagev");
  await phone.waitForTimeout(PAUSE);
  if (asked(phone) !== null) say("a search applies by itself on a touch screen");
  if (!(await phone.locator(".search-row button[type=submit]").last().isVisible())) say("the search of a touch screen has no button");
  await Promise.all([phone.waitForURL((u) => u.searchParams.get("search") === "pagev"), phone.locator(FIELD).last().press("Enter")]);

  // The button of the mouse was let go outside of the card.
  await tab.goto(`${server}/p/default/actions`);
  const moved = await tab.evaluate(() => {
    const card = [...document.querySelectorAll(".ncard")].find((c) => c.checkVisibility());
    if (!card) return "no card";
    const title = card.querySelector("h2");
    const at = (type, x, buttons) => title.dispatchEvent(new PointerEvent(type, { bubbles: true, isPrimary: true, pointerId: 1, pointerType: "mouse", buttons, clientX: x, clientY: 300 }));
    at("pointerdown", 400, 1);
    at("pointermove", 250, 0);
    return card.querySelector(".nc-card").style.translate;
  });
  if (moved) say(`a card follows a mouse that holds nothing: ${moved}`);
}
