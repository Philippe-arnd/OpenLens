// More demo data for screens.mjs, so that no screen of UI v4 is empty: what
// `xtask demo` does not write. A feature map, a month of visits with forms,
// feedback, payments, searches and requests, a few recordings, people here
// now, goals, alert rules, flags, surveys, jobs, releases, findings and
// people of the team. Every name and number is made up.
//
// `basics` is the part that the pictures of the README need too: the map, the
// people, two months of visits and what the releases changed.
//
// Everything goes through the public API. The day the map was saved, the
// deploys and the history of the uptime checks and of the changes are the
// exception: nothing can send the past, so it is written in the demo's own
// `meta.db` when it is there.
import { existsSync } from "node:fs";

const P = "/api/projects/default";
const DAY = 86_400_000;
const PEOPLE = 60;
// Those who came for the first time in the last days.
const NEW = Array.from({ length: 12 }, (_, i) => 300 + i);
const KNOWN = Array.from({ length: PEOPLE }, (_, u) => u);

const MAP = `version: 1
roles:
  - { key: member, match: ["member"] }
  - { key: admin, match: ["admin"] }
  - { key: viewer, match: ["viewer"] }
features:
  - { key: dashboard, name: Dashboard, area: Follow, purpose: "See the week at a glance.", entry: { routes: ["/home"] }, paths: ["src/home/**"] }
  - { key: reports, name: Reports, area: Follow, cadence: weekly, purpose: "Read the numbers of the month.", entry: { routes: ["/reports"] }, success: report_read, paths: ["src/reports/**"] }
  - { key: search, name: Search, area: Buy, cadence: daily, purpose: "Find an order or a customer.", entry: { routes: ["/search"] }, success: result_opened, paths: ["src/search/**"] }
  - { key: export, name: Export, area: Follow, cadence: monthly, purpose: "Take the numbers out.", entry: { routes: ["/export"] }, success: export_done, paths: ["src/export/**"] }
  - { key: checkout, name: Checkout, area: Buy, cadence: weekly, purpose: "Pay for a cart in a few steps.", says: [cart, payment, order], entry: { routes: ["/checkout"] }, success: order_paid, paths: ["src/checkout/**"] }
  - { key: billing, name: Billing, area: Buy, purpose: "Get the invoice of an order.", entry: { routes: ["/billing"] }, paths: ["src/billing/**"] }
`;

/** The same numbers on every run (mulberry32). */
function dice(seed) {
  let a = seed;
  return () => {
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const ACCOUNTS = ["acme", "globex", "initech", "umbrella", "hooli"];
const roleOf = (u) => (u % 9 === 0 ? "admin" : u % 5 === 0 ? "viewer" : "member");
const planOf = (u) => (u % 5 < 2 ? "team" : "free");

const FIRST = ["Lena", "Hugo", "Ines", "Omar", "Clara", "Jonas", "Maya", "Pablo", "Nora", "Felix", "Alma", "Tariq"];
const LAST = ["Fischer", "Moreau", "Santos", "Haddad", "Nilsson", "Keller", "Rossi"];
/** A made-up name; one person in six has none, and shows as an id. */
const nameOf = (u) => (u % 6 === 5 ? {} : { display_name: `${FIRST[u % FIRST.length]} ${LAST[u % LAST.length]}` });
/** The days since a person made an account. */
const ageOf = (u) => (u < PEOPLE ? 56 + (u % 5) * 6 : 13);

/** The people of the visits, as the app's own data has them. */
const people = (now) => [...KNOWN, ...NEW].map((u) =>
  JSON.stringify({ type: "person", id: `u${u}`, ...nameOf(u), role: roleOf(u), account: ACCOUNTS[u % 5], plan: planOf(u), created_at: new Date(now - ageOf(u) * DAY).toISOString() }));

/** The visits of `who`, from `first` to `last` days ago; `checkout` is the
 * share of them that reach it. */
function visits(now, { who: ids, first, last, seed, checkout }) {
  const next = dice(seed);
  // Apart, so that the clicks on Checkout change no other number.
  const spot = dice(seed + 5);
  const of = (list) => list[Math.floor(next() * list.length)];
  const lines = [];
  for (const u of ids) {
    const who = `u${u}`;
    const about = {
      $role: roleOf(u),
      $account: ACCOUNTS[u % 5],
      $plan: planOf(u),
      $environment: u % 20 === 19 ? "staging" : "production",
      $browser: ["Chrome", "Safari", "Firefox", "Edge"][u % 4],
      $device: u % 3 === 0 ? "mobile" : "desktop",
      $country: ["FR", "DE", "ES", "GB"][u % 4],
      $lang: ["fr", "de", "es", "en"][u % 4],
    };
    // As the server stores them: an import is not read again for its channel.
    const from = {
      ...[{ $channel: "search", $ref_host: "www.google.com" }, { $channel: "email", $utm_source: "newsletter", $utm_campaign: "autumn" }, { $channel: "referral", $ref_host: "news.example" }, { $channel: "direct" }][u % 4],
      $os: ["Windows", "macOS", "Linux", "Android"][u % 4],
      $sw: [390, 1920, 1366][u % 3],
    };
    for (let d = first; d >= last; d -= 1 + Math.floor(next() * 4)) {
      const release = d < 10 ? "v2" : "v1";
      const session = `demo-${who}-${d}`;
      let at = now - d * DAY + Math.floor(next() * 5) * 3_600_000;
      const say = (event, path, properties = {}) => {
        at += 4_000 + Math.floor(next() * 40_000);
        lines.push(JSON.stringify({ event, distinct_id: who, session_id: session, timestamp: new Date(at).toISOString(), properties: { ...about, $release: release, $pathname: path, ...properties } }));
      };
      const click = (path, label, more = {}) => say("$click", path, { $tag: "button", $text: label, $x: Math.round(next() * 900) / 1000, $y: 80 + Math.floor(next() * 900), $vw: about.$device === "mobile" ? 390 : 1360, ...more });
      say("$pageview", "/home", from);
      say("$vital", "/home", { $name: "LCP", $value: 900 + Math.floor(next() * 2600), $rating: "good" });
      say("$vital", "/home", { $name: "CLS", $value: 0.02, $rating: "good" });
      say("$scroll", "/home", { $depth: 25 * (1 + Math.floor(next() * 4)) });
      click("/home", "Open the reports");
      if (next() < 0.8) {
        say("$pageview", "/search");
        say("$search", "/search", { $text: of(["blue shoes", "refund", "invoice", "gift card"]), $results: next() < 0.25 ? 0 : 7 });
        if (next() < 0.8) say("result_opened", "/search");
      }
      if (next() < 0.5) {
        say("$pageview", "/reports");
        click("/reports", "Sort", next() < 0.3 ? { $rage: true } : {});
        if (next() < 0.7) say("report_read", "/reports");
      }
      if (next() < checkout) {
        say("$pageview", "/checkout");
        for (const field of ["name", "street", "postcode"]) say("$field", "/checkout", { $form: "address", $field: field, $ms: 1500 + Math.floor(next() * 9000), $changed: true });
        for (const [label, x, y, share] of [["Name", 0.2, 190, 0.8], ["Street", 0.22, 270, 0.75], ["Postcode", 0.2, 350, 0.8], ["Continue", 0.24, 480, 0.9], ["Order summary", 0.75, 190, 0.15], ["Back to the cart", 0.14, 560, 0.2]]) {
          if (spot() > share) continue;
          const there = { $tag: "button", $text: label, $x: Math.round((x + (spot() - 0.5) * 0.18) * 1000) / 1000, $y: Math.round(y + (spot() - 0.5) * 24), $vw: 1360 };
          lines.push(JSON.stringify({ event: "$click", distinct_id: who, session_id: session, timestamp: new Date(at).toISOString(), properties: { ...about, $release: release, $pathname: "/checkout", ...there } }));
        }
        const broken = release === "v2" && next() < 0.35;
        if (broken) say("$error", "/checkout", { $kind: "error", $message: "TypeError: cart.items is undefined", $source: "https://shop.example/app.js:12:4" });
        else if (next() < 0.8) {
          say("$submit", "/checkout", { $form: "address" });
          say("order_paid", "/checkout", { revenue: 20 + Math.floor(next() * 90), currency: "EUR" });
        }
        if (next() < 0.1) say("$request_failed", "/checkout", { $method: "POST", $status: 502, $url: "https://shop.example/api/orders" });
      }
      if (next() < 0.25) {
        say("$pageview", "/export");
        say("export_done", "/export");
      }
      if (next() < 0.12) say("$error", "/reports", { $kind: "error", $message: "Timeout while loading the report", $source: "https://shop.example/reports.js:88:2" });
      if (next() < 0.1) say("$feedback", "/reports", { $text: of(["I cannot sort my reports any more.", "The new search is much faster, thank you.", "Export forgets my filters."]), $rating: 1 + Math.floor(next() * 5), $about: of(["reports", "search", "export"]) });
      if (next() < 0.12) say("$survey", "/export", { $survey: "useful", ...(next() < 0.3 ? { $dismissed: true } : { $answer: 1 + Math.floor(next() * 5) }) });
      if (next() < 0.06) say("$survey", "/reports", { $survey: "why", $answer: of(["Too slow on my phone", "I do not find the monthly view"]) });
      if (next() < 0.1) say("$mood", "/checkout", { $level: 1 + Math.floor(next() * 3) });
    }
  }
  return lines;
}

/** What a server SDK sends: one hour of a few routes, over a week. */
function requests(now) {
  const lines = [];
  const bucket = (n, at) => Array.from({ length: 15 }, (_, i) => (i === at ? n : i === at + 1 ? Math.round(n / 5) : 0));
  const routes = [["GET", "/api/search", 6, 0], ["POST", "/api/orders", 8, 4], ["GET", "/api/reports", 9, 1], ["GET", "/api/me", 3, 0]];
  for (let h = 1; h < 24 * 7; h += 3) {
    for (const [method, route, at, failed] of routes) {
      for (const [status, count] of [[200, 90], [502, failed]]) {
        if (!count) continue;
        const counts = bucket(count, at);
        lines.push(JSON.stringify({
          event: "$request_stats", distinct_id: "$server", timestamp: new Date(now - h * 3_600_000).toISOString(),
          properties: { $lib: "node", $environment: "production", $release: h < 100 ? "v2" : "v1", $metric: "http.server.request.duration", $unit: "s", "http.request.method": method, "http.route": route, "http.response.status_code": status, count: counts.reduce((a, b) => a + b, 0), sum: count * 0.05, min: 0.001, max: 0.9, bucket_counts: counts, $window_s: 600 },
        }));
      }
    }
  }
  return lines;
}

/** A recording: one page, a click, some scrolling. */
function recording(at, path) {
  const text = (id, textContent) => ({ type: 3, textContent, id });
  const el = (id, tagName, childNodes, attributes = {}) => ({ type: 2, tagName, attributes, childNodes, id });
  const body = el(5, "body", [
    el(6, "h1", [text(7, "Delivery address")]),
    el(8, "p", [text(9, "Where should we send your order?")]),
    el(10, "button", [text(11, "Continue")]),
  ], { style: "margin:0;padding:48px;font:16px sans-serif;background:#fff;color:#222" });
  const doc = { type: 0, id: 1, childNodes: [{ type: 1, name: "html", publicId: "", systemId: "", id: 2 }, el(3, "html", [el(4, "head", []), body])] };
  return [
    { type: 4, data: { href: `https://shop.example${path}`, width: 1280, height: 720 }, timestamp: at },
    { type: 2, data: { node: doc, initialOffset: { left: 0, top: 0 } }, timestamp: at + 50 },
    ...Array.from({ length: 12 }, (_, i) => ({ type: 3, data: { source: 1, positions: [{ x: 60 + i * 12, y: 80 + i * 8, id: 10, timeOffset: 0 }] }, timestamp: at + 2_000 + i * 2_500 })),
    { type: 3, data: { source: 2, type: 2, id: 10, x: 90, y: 170 }, timestamp: at + 40_000 },
  ];
}

/** The calls of the public API. What is refused is said in `problems`. */
const caller = (server, token, problems) => async (method, path, body, type = "application/json") => {
    const r = await fetch(`${server}${path}`, { method, headers: { authorization: `Bearer ${token}`, "content-type": type }, body: typeof body === "string" || body === undefined ? body : JSON.stringify(body) });
    const answer = await r.text();
    if (!r.ok) problems.push(`demo data: ${method} ${path}: ${r.status} ${answer.slice(0, 200)}`);
    try { return JSON.parse(answer); } catch { return {}; }
  };

/** The map, the people, and two months of visits: this month and the one
 * before, so that a page has something to compare with. Fewer people reached
 * Checkout the month before. */
export async function basics(server, token, metaDb, problems) {
  const now = Date.now();
  const call = caller(server, token, problems);
  await call("PUT", `${P}/feature-map`, MAP, "text/plain");
  if (metaDb && existsSync(metaDb)) await shipped(server, token, metaDb, now, problems);
  else console.log("demo data: no meta.db to write past releases in");
  const all = [
    ...people(now),
    ...visits(now, { who: KNOWN, first: 55, last: 28, seed: 21, checkout: 0.25 }),
    ...visits(now, { who: KNOWN, first: 27, last: 1, seed: 4, checkout: 0.6 }),
    ...visits(now, { who: NEW, first: 12, last: 1, seed: 33, checkout: 0.6 }),
    ...requests(now),
  ];
  const sent = await call("POST", `${P}/import`, all.join("\n"), "text/plain");
  if (sent.rejected?.length) problems.push(`demo data: refused: ${JSON.stringify(sent.rejected.slice(0, 3))}`);
}

/** The map as saved before the visits (a feature that is new in the map has
 * no month before), and two releases with the files that each one changed, as
 * the server reads them from GitHub. The API address leads nowhere, so that
 * the demo asks GitHub for nothing. */
async function shipped(server, token, metaDb, now, problems) {
  try {
    const { DatabaseSync } = await import("node:sqlite");
    const db = new DatabaseSync(metaDb);
    const ago = (d) => Math.floor((now - d * DAY) / 1000);
    db.exec("PRAGMA busy_timeout = 10000; BEGIN IMMEDIATE");
    db.prepare("UPDATE feature_maps SET created_at = ? WHERE project = 'default'").run(new Date(now - 90 * DAY).toISOString());
    db.exec("INSERT OR REPLACE INTO settings (key, value) VALUES ('github_api', 'http://127.0.0.1:9')");
    const deploy = db.prepare("INSERT INTO deploys (project, environment, release, sha, status, at, source, received_at, from_sha, first_commit_at) VALUES ('default', 'production', ?, ?, 'succeeded', ?, 'api', ?, ?, ?)");
    const read = db.prepare("INSERT OR REPLACE INTO release_reads (project, environment, release, from_sha, sha, attempts, tried_at, fetched_at, commits_total, prs_total, files_total, first_commit_at) VALUES ('default', 'production', ?, ?, ?, 1, ?, ?, 0, 0, ?, ?)");
    const matched = db.prepare("INSERT OR REPLACE INTO release_attribution (project, environment, release, from_sha, sha, map_version, features_with_paths, files, unmatched, skipped, features_total, computed_at) SELECT 'default', 'production', ?, ?, ?, max(version), 6, ?, 0, 0, ?, ? FROM feature_maps WHERE project = 'default'");
    const touched = db.prepare("INSERT INTO release_attribution_features (project, environment, release, seq, feature, files) VALUES ('default', 'production', ?, ?, ?, ?)");
    for (const [release, from, sha, at, changed] of [
      ["v1", "00000009", "0000000a", 50, { search: 14, export: 9, billing: 6 }],
      ["v2", "0000000a", "0000000b", 10, { reports: 8, search: 5, export: 3, checkout: 4 }],
    ]) {
      const features = Object.entries(changed);
      const files = features.reduce((n, [, f]) => n + f, 0);
      deploy.run(release, sha, ago(at), ago(at), from, ago(at + 3));
      read.run(release, from, sha, ago(at), ago(at), files, ago(at + 3));
      matched.run(release, from, sha, files, features.length, ago(at));
      features.forEach(([feature, f], i) => touched.run(release, i, feature, f));
    }
    db.exec("COMMIT");
    db.close();
    // The token is stored sealed, so it goes through the form of the page.
    const form = (path, body, cookie = "") => fetch(`${server}${path}`, { method: "POST", redirect: "manual", headers: { cookie }, body: new URLSearchParams(body) });
    const session = (await form("/login", { token })).headers.getSetCookie().map((c) => c.split(";")[0]).join("; ");
    const linked = await form("/p/default/tickets/target", { repo: "example/shop", token: "made-up" }, session);
    if (!(linked.headers.get("location") ?? "").includes("done=github")) problems.push(`demo data: the repository was not linked: ${linked.status}`);
  } catch (e) {
    problems.push(`demo data: the past releases: ${e.message}`);
  }
}

/** Fill the project at `server`. What is refused is said in `problems`. */
export async function plant(server, token, metaDb, problems) {
  const now = Date.now();
  const call = caller(server, token, problems);
  const day = (n) => new Date(now + n * DAY).toISOString().slice(0, 10);

  await basics(server, token, metaDb, problems);

  const key = (await call("GET", "/api/projects")).projects?.find((p) => p.id === "default")?.key;
  if (!key) problems.push("demo data: the project has no key in GET /api/projects");
  const send = (batch) => call("POST", "/capture", { key, batch });
  // People here now, and one of them met an error.
  const here = [];
  for (let u = 0; u < 14; u++) {
    const say = (event, path, back, more = {}) => here.push({ event, distinct_id: u % 4 === 3 ? `visitor-${u}` : `u${u}`, session_id: `now-${u}`, timestamp: new Date(now - back).toISOString(), properties: { $environment: "production", $release: "v2", $pathname: path, ...more } });
    say("$pageview", ["/search", "/home", "/checkout", "/export"][u % 4], 1_500_000 - u * 100_000);
    say("$pageview", ["/search", "/home", "/checkout"][u % 3], 20_000 * (u + 1));
    if (u === 2) say("$error", "/checkout", 30_000, { $kind: "error", $message: "TypeError: cart.items is undefined" });
  }
  await send(here);

  // Recordings of the latest visits, some with an error.
  for (let u = 0; u < 10; u++) {
    const at = now - (u + 1) * 5_400_000;
    const [who, session] = [`u${u}`, `recorded-${u}`];
    const say = (event, path, after, more = {}) => ({ event, distinct_id: who, session_id: session, timestamp: new Date(at + after).toISOString(), properties: { $environment: "production", $release: "v2", $pathname: path, ...more } });
    await send([
      say("$pageview", "/search", 0), say("$click", "/search", 9_000, { $text: "Add to cart", $tag: "button" }), say("$pageview", "/checkout", 15_000),
      say("$field", "/checkout", 22_000, { $form: "address", $field: "postcode", $ms: 4000, $changed: true }),
      say("$click", "/checkout", 40_000, { $text: "Continue", $tag: "button", ...(u % 3 === 1 ? { $rage: true } : {}) }),
      ...(u % 2 === 0 ? [say("$error", "/checkout", 41_000, { $kind: "error", $message: "TypeError: cart.items is undefined" })] : [say("order_paid", "/checkout", 44_000, { revenue: 40, currency: "EUR" })]),
    ]);
    await call("POST", "/r", { key, session_id: session, distinct_id: who, seq: 0, events: recording(at, "/checkout") });
  }

  for (const [kpi, target] of [["error_rate", 0.03], ["task_completion", 0.8], ["success:checkout", 0.9], ["weekly_retention", 0.5]]) await call("POST", `${P}/goals`, { kpi, target, deadline: day(60) });

  const why = { reason: "Agreed with the web team" };
  await call("PUT", `${P}/alert-rules/checkout-errors`, { measure: "error_sessions", condition: "above", value: 5, window_minutes: 1440, ...why });
  await call("PUT", `${P}/alert-rules/new-errors`, { measure: "new_error", value: 5, ...why });
  await call("PUT", `${P}/alert-rules/search-time`, { measure: "route_p95", subject: "GET /api/search", condition: "above", value: 1000, window_minutes: 60, ...why });
  await call("PUT", `${P}/alert-rules/silence`, { measure: "events", condition: "nothing", window_minutes: 120, ...why });

  await call("PUT", `${P}/flags/new-search`, { key: "new-search", enabled: true, rollout: 50, description: "Search as you type" });
  await call("PUT", `${P}/flags/gift-cards`, { key: "gift-cards", enabled: false, rollout: 0, description: "Pay with a gift card" });
  await call("PUT", `${P}/surveys/useful`, { key: "useful", question: "Did the export have what you need?", kind: "rating", trigger: "export_done", enabled: true, sample: 50 });
  await call("PUT", `${P}/surveys/why`, { key: "why", question: "What is missing in the reports?", kind: "text", trigger: "report_read", enabled: true, sample: 20 });

  for (const [slug, every] of [["nightly-backup", 86_400], ["sync-stock", 3_600], ["send-invoices", 0]]) await call("POST", `${P}/jobs/${slug}/check-in`, { status: "ok", ms: 1200, ...(every ? { expect_every: every } : {}) });
  await call("PUT", `${P}/uptime/target`, { target: 0.999 });

  await call("POST", `${P}/releases`, { release: "v2", commit: "0000000b", from: "0000000a" });
  // A year of subscriptions: what an account became, and how many days ago.
  const paid = [
    ["acme", 160, "starter", 330], ["globex", 90, "starter", 270], ["hooli", 140, "team", 215], ["initech", 60, "starter", 150], ["acme", 240, "team", 95],
    ["globex", 180, "team", 21], ["hooli", 100, "starter", 14], ["umbrella", 120, "team", 9], ["initech", 0, "starter", 5],
  ];
  for (const [account, amount, plan, ago] of paid) await call("POST", `${P}/subscriptions`, { account, amount, currency: "EUR", status: amount ? "active" : "canceled", plan, at: new Date(now - ago * DAY).toISOString() });

  const finding = (kind, subject, reason, priority) => call("POST", `${P}/findings`, { kind, ...(subject ? { subject } : {}), conclusion: subject ? "broken" : "problem", reason, priority });
  await finding("feature", "reports", "Fewer people read their reports since v2. Sorting disappeared in it.", "high");
  await finding("feature", "checkout", "Continue fails for some people on the address page.", "high");
  await finding("app", undefined, "The search finds nothing one time out of four.", "medium");
  await proposals(call, day);

  await team(server, call, problems);
  await call("POST", "/api/alert-channels", { target: "https://hooks.example.com/on-call", label: "On call" });
  await call("PUT", `${P}/status-page`, { slug: "demo-shop", enabled: true });
  await call("PUT", "/api/status-page", { enabled: true, projects: [{ project: "default", name: "", link: false }] });

  if (metaDb && existsSync(metaDb)) {
    await checks(metaDb, now, problems);
    await past(metaDb, day, problems);
  }
  else console.log("demo data: no meta.db to write past uptime checks in");
}

/** What the agent proposes on two of the findings; the third one waits for it. */
async function proposals(call, day) {
  const { actions = [] } = await call("GET", `${P}/next-actions`);
  const on = (word) => actions.find((a) => JSON.stringify(a).includes(word));
  const all = [
    ["Sorting disappeared", {
      title: "Bring back sorting in Reports?", work: "2 days", note: "Sort the list by any column",
      recommendation: "v2 replaced the table with cards, and cards cannot be sorted.",
      expected: { metric: "success:reports", value: 0.45, by: day(30) }, prediction: { direction: "improve", confidence: 0.7 },
      options: [{ what: "Go back to the table", cost: "1 day, loses the new filters" }, { what: "Wait two weeks", cost: "no work" }],
      paths: ["src/reports/list.ts"],
    }],
    ["Continue fails", {
      title: "Repair Continue on Checkout?", work: "Half a day", note: "Wait for the address before reading the cart",
      recommendation: "The button reads the cart before the address is saved. A second click works.",
      expected: { metric: "error_rate", value: 0.03, by: day(20) }, prediction: { direction: "improve", confidence: 0.85 },
      options: [{ what: "Hide the button until it is ready", cost: "1 hour, people wait" }],
      paths: ["src/checkout/address.ts"],
    }],
  ];
  for (const [word, body] of all) {
    const a = on(word);
    if (a) await call("POST", `${P}/next-actions/${a.id}/propose`, body);
    else console.log(`demo data: no action about "${word}" to propose on`);
  }
}

/** Changes of the past weeks, for the History of Next actions: in a release,
 * with what was expected and what was read since, one still open. */
async function past(metaDb, day, problems) {
  try {
    const { DatabaseSync } = await import("node:sqlite");
    const db = new DatabaseSync(metaDb);
    db.exec("PRAGMA busy_timeout = 10000");
    const change = (n, title, created, more) => ({ fp: String(n).repeat(12), kind: "error", subject: `past-${n}`, title, created: day(created), recorded: true, ...more });
    const shipped = (metric, at, baseline, expected, count, total) => ({
      metric, baseline, closed: day(at), shipped_in: `v1|${day(at)}`,
      after: { metric, from: day(at + 1), to: day(-1), count, total, expected: { metric, value: expected, by: day(-1) } },
    });
    const all = [
      change(1, "Say the delivery date before payment", -4, { issue: [12, "https://git.example/shop/issues/12"] }),
      change(2, "Shorten the delivery form", -21, shipped("success:checkout", -18, 0.91, 0.94, 372, 400)),
      change(3, "Show search results while typing", -36, shipped("success:search", -33, 0.62, 0.7, 320, 400)),
      change(4, "Send a weekly summary", -44, shipped("task_completion", -41, 0.6, 0.7, 230, 400)),
      change(5, "Remove the old invoice page", -48, { dropped: "not_planned" }),
    ];
    db.prepare("INSERT OR REPLACE INTO settings (key, value) VALUES ('project:default:tickets', ?)").run(JSON.stringify(all));
    db.close();
  } catch (e) {
    problems.push(`demo data: the past decisions: ${e.message}`);
  }
}

/** A team and its tokens: two people who signed in, one who did not yet. */
async function team(server, call, problems) {
  const at = (name) => `${name}${String.fromCharCode(64)}example.com`;
  for (const [name, email, role, signsIn] of [["Mia Torres", "mia", "admin", true], ["Leo Brandt", "leo", "maintainer", true], ["Noor Haddad", "noor", "viewer", false]]) {
    const { url, user } = await call("POST", "/api/login-links", { email: at(email), role, ...(role === "maintainer" ? { projects: ["default"] } : {}) });
    if (!user) continue;
    await call("PATCH", `/api/users/${user.id}`, { name });
    if (!signsIn) continue;
    const r = await fetch(`${server}${new URL(url).pathname}`, { method: "POST", redirect: "manual" });
    if (r.status >= 400) problems.push(`demo data: ${name} could not sign in: ${r.status}`);
  }
  await call("POST", "/api/tokens", { scope: "write", label: "Coding agent", owner: at("mia") });
  await call("POST", "/api/tokens", { scope: "read", label: "Weekly report", projects: ["default"], owner: at("leo") });
}

/** Ninety days of uptime checks, three of them with time down. */
async function checks(metaDb, now, problems) {
  try {
    const { DatabaseSync } = await import("node:sqlite");
    const db = new DatabaseSync(metaDb);
    db.exec("PRAGMA busy_timeout = 10000; BEGIN IMMEDIATE");
    const down = new Map([[24, 18], [28, 11], [76, 9]]);
    const keep = db.prepare("INSERT OR REPLACE INTO uptime_days (project, environment, day, checks, failed, down_seconds, measured_seconds, incidents, p50_ms, p95_ms, max_ms) VALUES ('default', 'production', ?, 1440, ?, ?, 86400, ?, 180, 420, 900)");
    const outage = db.prepare("INSERT INTO incidents (project, rule, started_at, ended_at, cause, notified_at) VALUES ('default', 'down', ?, ?, ?, ?)");
    for (let d = 89; d >= 1; d--) {
      const min = down.get(d) ?? 0;
      keep.run(new Date(now - d * DAY).toISOString().slice(0, 10), min, min * 60, min ? 1 : 0);
      if (!min) continue;
      const at = Math.floor(Date.parse(`${new Date(now - d * DAY).toISOString().slice(0, 10)}T10:12:00Z`) / 1000);
      outage.run(at, at + min * 60, d === 28 ? "HTTP 502" : "no answer", at + 120);
    }
    const one = db.prepare("INSERT INTO uptime_checks (project, environment, at, ok, status, ms, error, kept) VALUES ('default', 'production', ?, 1, 200, ?, NULL, 0)");
    const next = dice(7);
    for (let m = 24 * 60; m >= 1; m--) one.run(Math.floor(now / 1000) - m * 60, 150 + Math.floor(next() * 60) + (m > 900 && m < 1000 ? 80 : 0));
    db.exec("COMMIT");
    db.close();
  } catch (e) {
    problems.push(`demo data: the past uptime checks: ${e.message}`);
  }
}
