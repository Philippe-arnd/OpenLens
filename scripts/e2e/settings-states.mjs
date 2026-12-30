// The settings of a project and Administration, in each state a person can
// open (#1432): every line in edit, every dialog, every menu and explanation,
// and a refused form. Nothing is listed here twice: the states are read from
// the links and buttons of the pages, so a new line is checked by itself.
export const PROJECT_PAGES = ["", "/install", "/alerts", "/sharing", "/environments", "/data"].map((t) => `/p/default/settings${t}`);
export const ADMIN_PAGES = ["/users", "/settings/tokens", "/settings/ai", "/settings/alerts", "/settings/status-page", "/settings/storage", "/audit", "/settings/about"];

// Rows of one list share a shape: one of them is opened, not all of them.
const shape = (href) => {
  const u = new URL(href, "http://x");
  const edit = u.searchParams.get("edit")?.split("-")[0] ?? "";
  return `${u.pathname.replace(/^\/users\/[^/]+/, "/users/one")} ${edit} ${u.searchParams.get("confirm") ?? ""}`;
};

// Forms sent with something the server refuses, past the browser's own check:
// where it is, its action, its field and what is typed.
const REFUSED = [
  ["/p/default/settings?edit=address", "/p/default/settings", "app_url", "not an address"],
  ["/p/default/settings/alerts?edit=down", "/p/default/settings/alerts", "down_wait", "0"],
  ["/p/default/settings/install?edit=github", "/p/default/tickets/target", "repo", "not a repository"],
  ["/settings/storage?edit=keep", "/settings/storage/backups", "keep", "0"],
  ["/users", "/users", "email", "nobody"],
  ["/settings/tokens", "/settings/tokens", "label", " "],
  ["/settings/alerts", "/settings/alerts/channels", "target", "not an address"],
];

// Opens each state on `tab` (signed in as an admin) and calls
// `look(name)` while it shows. Returns how many states it opened, by kind.
export async function eachState(tab, server, problems, look) {
  const count = { links: 0, popovers: 0, refused: 0 };
  const seen = new Set();
  for (const page of [...PROJECT_PAGES, ...ADMIN_PAGES]) {
    await tab.goto(`${server}${page}`);
    const links = await tab.$$eval("main a[href*='edit='], main a[href*='confirm=']", (l) => l.map((a) => a.getAttribute("href")));
    const popovers = await tab.$$eval("main [popovertarget]", (l) => [...new Set(l.map((b) => b.getAttribute("popovertarget")))]);
    for (const [n, id] of popovers.entries()) {
      const key = `${page}#${id.replace(/-\d+$/, "")}`;
      if (seen.has(key)) continue;
      seen.add(key);
      // One at a time, from a page as it first shows.
      await tab.goto(`${server}${page}`);
      const open = await tab.evaluate((n) => {
        // By its place: the id of a column's explanation changes on each load.
        const ids = [...new Set([...document.querySelectorAll("main [popovertarget]")].map((b) => b.getAttribute("popovertarget")))];
        const p = document.getElementById(ids[n]);
        if (p && !p.matches(":popover-open")) p.showPopover();
        return p?.matches(":popover-open") ?? false;
      }, n);
      if (!open) problems.push(`${key}: its button opens nothing`);
      else await look(key);
      count.popovers++;
    }
    for (const href of links) {
      const key = shape(href);
      if (seen.has(key)) continue;
      seen.add(key);
      const r = await tab.goto(`${server}${href}`);
      if (!r || r.status() !== 200) problems.push(`${href}: HTTP ${r ? r.status() : "none"}`);
      const opened = await tab.locator(href.includes("confirm=") ? "dialog[open]" : "main .srow-open").count();
      if (!opened) problems.push(`${href}: nothing is open`);
      await look(key);
      count.links++;
    }
  }
  for (const [page, action, field, typed] of REFUSED) {
    await tab.goto(`${server}${page}`);
    await Promise.all([
      tab.waitForNavigation(),
      tab.evaluate(([a, f, v]) => {
        const input = document.querySelector(`main form[action="${a}"][method=post] [name="${f}"]`);
        input.value = v;
        input.form.noValidate = true;
        input.form.requestSubmit(input.form.querySelector("button[type=submit]"));
      }, [action, field, typed]),
    ]);
    const name = `${page} refused`;
    if (!(await tab.locator("main .error-summary").first().isVisible().catch(() => false))) problems.push(`${name}: the page does not say what is wrong`);
    await look(name);
    count.refused++;
  }
  return count;
}

// The four things that the ticket asks to do with JavaScript off. Each
// change is put back.
export async function withoutScript(tab, server, problems) {
  const send = (button) => Promise.all([tab.waitForNavigation(), button.click()]);
  const say = (what) => problems.push(`JS off, settings: ${what}`);
  // Edit a name.
  const rename = async (to) => {
    await tab.goto(`${server}/p/default/settings`);
    await send(tab.locator("#line-name a"));
    const was = await tab.inputValue("#project-name");
    await tab.fill("#project-name", to);
    await send(tab.locator("#line-name button[type=submit]"));
    await tab.goto(`${server}/p/default/settings`);
    if (!(await tab.locator("#line-name").innerText()).includes(to)) say(`the name did not become "${to}"`);
    return was;
  };
  await rename(await rename("A name for a moment"));
  // Turn a switch, and back.
  const cert = "main button.sw-btn[aria-label='The certificate ends']";
  for (let i = 0; i < 2; i++) {
    await tab.goto(`${server}/p/default/settings/alerts`);
    const was = await tab.getAttribute(cert, "aria-checked");
    await send(tab.locator(cert));
    await tab.goto(`${server}/p/default/settings/alerts`);
    if ((await tab.getAttribute(cert, "aria-checked")) === was) say("the switch did not turn");
  }
  // An invitation that the server refuses. The browser's own check is off, as
  // in a browser that has none: the server's answer is what is read here.
  await tab.goto(`${server}/users`);
  await tab.click("main button[popovertarget=invite]:not([popovertargetaction=hide])");
  await tab.locator("#invite form[action='/users']").evaluate((f) => { f.noValidate = true; });
  await tab.fill("#invite-email", "nobody");
  await send(tab.locator("#invite form[action='/users'] button[type=submit]"));
  if (!(await tab.locator("#invite .error-summary").isVisible())) say("a refused invitation does not say why");
  if ((await tab.inputValue("#invite-email")) !== "nobody") say("a refused invitation loses what was typed");
  // Ask to erase, then cancel.
  await tab.goto(`${server}/p/default/settings/data`);
  await send(tab.locator("main a[href*='confirm=erase-data']"));
  if (!(await tab.locator("dialog[open] input[name=confirm]").isVisible())) say("the erasure does not ask for the name");
  await send(tab.locator("dialog[open] a", { hasText: "Cancel" }));
  if (tab.url().includes("confirm=") || (await tab.locator("dialog[open]").count())) say("Cancel leaves the erasure open");
}
