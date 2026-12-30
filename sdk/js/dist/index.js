// src/env.ts
function detectEnvironment(host) {
  const h = host.toLowerCase();
  if (/^(localhost$|0\.0\.0\.0$|\[::1\]$|127\.)|\.(local|localhost|test)$/.test(h)) return "development";
  if (/(^|[.-])(staging|stage|stg)([.-]|$)/.test(h)) return "staging";
  if (/(^|[.-])(preview|pr-\d+|review)([.-]|$)|\.(vercel|netlify)\.app$/.test(h)) return "preview";
  return "unknown";
}
function detectRelease(script2) {
  if (script2 && script2.dataset.release) return script2.dataset.release;
  for (const name of ["openlens-release", "release"]) {
    const meta = document.querySelector(`meta[name="${name}"]`);
    if (meta && meta.content) return meta.content;
  }
  return void 0;
}
var OWN_BUNDLES = ["/c.js", "/r.js", "/s.js", "/m.js"];
function buildFingerprint(urls, origin, host) {
  const own = host ? OWN_BUNDLES.map((b) => host.replace(/\/$/, "") + b) : [];
  const kept2 = /* @__PURE__ */ new Set();
  for (const raw of urls) {
    let u;
    try {
      u = new URL(raw, origin);
    } catch {
      continue;
    }
    if (u.origin !== origin || own.includes(u.origin + u.pathname)) continue;
    kept2.add(u.pathname + u.search);
  }
  if (kept2.size === 0) return void 0;
  return fnv([...kept2].sort().join("\n"));
}
function fnv(text) {
  let h = 2166136261;
  for (let i = 0; i < text.length; i++) {
    h ^= text.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return (h >>> 0).toString(16).padStart(8, "0");
}
function pageAssets() {
  const urls = [];
  document.querySelectorAll("script[src]").forEach((s) => urls.push(s.src));
  document.querySelectorAll('link[rel~="stylesheet"][href]').forEach((l) => urls.push(l.href));
  return urls;
}

// src/attribution.ts
var MAX_SELECTOR = 120;
function stable(name) {
  if (!/^[a-zA-Z][\w-]{0,39}$/.test(name) || /\d/.test(name)) return false;
  if (/^(css|sc|jsx|svelte|emotion|chakra|mui|tw)-/i.test(name)) return false;
  const tail = name.split(/[-_]+/).pop() || "";
  return tail === name || !(/[a-z]/.test(tail) && /[A-Z]/.test(tail));
}
function step(el2, masked) {
  const tag = el2.tagName.toLowerCase();
  if (masked) return tag;
  if (el2.id && stable(el2.id)) return `${tag}#${el2.id}`;
  const cls = (el2.getAttribute("class") || "").split(/\s+/).filter(stable).slice(0, 2);
  return tag + cls.map((c) => "." + c).join("");
}
function hidden(el2) {
  let h = 0;
  for (let n = el2; n; n = n.parentElement) {
    if (n.hasAttribute("data-openlens-ignore")) return 2;
    if (n.hasAttribute("data-openlens-mask")) h = 1;
  }
  return h;
}
function personal(text) {
  return text.includes("@") || /\d{7,}/.test(text);
}
var MAX_LABEL = 60;
function authorLabel(up) {
  if (up.some((x) => x.hasAttribute("data-openlens-ignore") || x.getAttribute("data-openlens-mask") === "all")) return "";
  for (const x of up.slice(0, 4)) {
    const raw = x.getAttribute("aria-label") || x.getAttribute("title") || "";
    const label = raw.replace(/\s+/g, " ").trim().slice(0, MAX_LABEL);
    if (label) return personal(label) ? "" : label;
  }
  return "";
}
function unnamed(el2, name) {
  return !name && !el2.matches("[aria-labelledby]") && !el2.querySelector("[aria-label],[title],[alt]");
}
function selector(el2) {
  const h = hidden(el2);
  if (!el2 || h > 1) return "";
  const up = [];
  for (let n = el2; n; n = n.parentElement) up.push(n);
  const masked = h > 0;
  const parts2 = [];
  for (const n of up.slice(0, 3)) {
    const s = step(n, masked);
    if (parts2.length && [s, ...parts2].join(" > ").length > MAX_SELECTOR) break;
    parts2.unshift(s);
    if (s.includes("#")) break;
  }
  return parts2.join(" > ").slice(-MAX_SELECTOR);
}
function resourcePath(url, page, max = 200) {
  try {
    const u = new URL(url, page);
    if (!/^https?:$/.test(u.protocol)) return u.protocol;
    const p = u.host === new URL(page).host ? u.pathname : u.host + u.pathname;
    return p.slice(0, max);
  } catch {
    return "";
  }
}
function lcpParts(lcp, ttfb, loadStart, loadEnd) {
  const t = Math.min(Math.max(ttfb, 0), lcp);
  const start2 = loadStart ? Math.min(Math.max(loadStart, t), lcp) : t;
  const end = loadEnd ? Math.min(Math.max(loadEnd, start2), lcp) : start2;
  return [t, start2 - t, end - start2, lcp - end].map(Math.round);
}
function inpParts(start2, procStart, procEnd, duration) {
  const end = start2 + duration;
  const a = Math.min(Math.max(procStart, start2), end);
  const b = Math.min(Math.max(procEnd, a), end);
  return [a - start2, b - a, end - b].map(Math.round);
}
function deviceClass(coarse, shortSide) {
  return !coarse ? "desktop" : shortSide < 600 ? "phone" : "tablet";
}
function ttfbParts(n) {
  const a = n.activationStart || 0;
  const t = (x) => Math.max(x - a, 0);
  const d = (from, to) => Math.round(Math.max(t(to) - t(from), 0));
  const f = {
    $wait: Math.round(t(n.domainLookupStart)),
    $dns: d(n.domainLookupStart, n.domainLookupEnd),
    $connect: d(n.connectStart, n.connectEnd),
    $server: d(n.requestStart, n.responseStart),
    $nav_type: a > 0 ? "prerender" : n.type || "navigate"
  };
  if (n.secureConnectionStart > 0) f.$tls = d(n.secureConnectionStart, n.connectEnd);
  return f;
}
function failFacts(start2, end, err) {
  return {
    $ms: Math.min(Math.max(Math.round(end.t - start2.t), 0), 36e5),
    $hidden: !!end.hidden || end.h !== start2.h,
    $aborted: !!err && err.name === "AbortError"
  };
}
function netFacts(nav) {
  const f = {};
  const c = nav.connection;
  if (c && typeof c.effectiveType === "string" && /^[a-z0-9-]{1,12}$/.test(c.effectiveType)) f.$network = c.effectiveType;
  if (c && typeof c.rtt === "number") f.$rtt = c.rtt;
  if (typeof nav.onLine === "boolean") f.$online = nav.onLine;
  return f;
}

// src/vitals.ts
var THRESHOLDS = {
  LCP: [2500, 4e3],
  INP: [200, 500],
  CLS: [0.1, 0.25],
  FCP: [1800, 3e3],
  TTFB: [800, 1800]
};
function rate(name, v) {
  const t = THRESHOLDS[name];
  return v <= t[0] ? "good" : v <= t[1] ? "needs-improvement" : "poor";
}
function observe(type, cb, extra) {
  try {
    const po = new PerformanceObserver((list) => cb(list.getEntries()));
    po.observe({ type, buffered: true, ...extra });
  } catch {
  }
}
var el = (n) => selector(n instanceof Element ? n : null);
var parts = (f, names, p) => names.forEach((k, i) => f[k] = p[i]);
function lcpFacts(e, lcp, ttfb, since) {
  var _a;
  const f = {};
  const s = el(e.element);
  if (s) f.$el = s;
  const tag = (_a = e.element) == null ? void 0 : _a.tagName;
  f.$el_type = !e.url ? "text" : tag === "IMG" || tag === "image" ? "image" : tag === "VIDEO" ? "video" : "background";
  let res;
  if (e.url && !hidden(e.element)) {
    f.$res = resourcePath(e.url, location.href);
    res = performance.getEntriesByName(e.url, "resource")[0];
  }
  const p = lcpParts(lcp, ttfb, res && since(res.requestStart || res.startTime), res && since(res.responseEnd));
  parts(f, ["$ttfb", "$load_delay", "$load_time", "$render_delay"], p);
  return f;
}
function trackVitals(report) {
  if (typeof PerformanceObserver === "undefined") return;
  const values = {};
  const facts = {};
  const doc = document;
  const background = doc.visibilityState === "hidden" && !doc.prerendering;
  const nav = performance.getEntriesByType("navigation")[0];
  const act = (nav == null ? void 0 : nav.activationStart) || 0;
  const since = (t) => Math.max(t - act, 0);
  const ttfb = nav && nav.responseStart > 0 ? since(nav.responseStart) : 0;
  if (ttfb) {
    values.TTFB = ttfb;
    facts.TTFB = ttfbParts(nav);
  }
  observe("paint", (es) => {
    for (const e of es) {
      if (e.name !== "first-contentful-paint") continue;
      if (!background) values.FCP = since(e.startTime);
      if (/layout-shift/.test(String(PerformanceObserver.supportedEntryTypes))) values.CLS = values.CLS || 0;
    }
  });
  observe("largest-contentful-paint", (es) => {
    const last = es.pop();
    if (!last || background) return;
    const lcp = since(last.startTime);
    values.LCP = lcp;
    facts.LCP = lcpFacts(last, lcp, ttfb, since);
  });
  let win = 0;
  let winStart = 0;
  let lastTs = 0;
  let top = 0;
  let topEl = "";
  observe("layout-shift", (es) => {
    for (const e of es) {
      if (e.hadRecentInput) continue;
      if (e.startTime - lastTs > 1e3 || e.startTime - winStart > 5e3) {
        win = 0;
        top = 0;
        winStart = e.startTime;
      }
      win += e.value;
      lastTs = e.startTime;
      if (e.value > top) {
        top = e.value;
        let big;
        let area = -1;
        for (const s of e.sources || []) {
          const a = s.currentRect.width * s.currentRect.height;
          if (a > area) [area, big] = [a, s.node];
        }
        topEl = el(big);
      }
      if (win > (values.CLS || 0)) {
        values.CLS = win;
        facts.CLS = topEl ? { $el: topEl } : {};
      }
    }
  });
  const interactions = (es) => {
    for (const e of es) {
      if (!(e.interactionId || e.entryType === "first-input" && "interactionId" in e) || e.duration <= values.INP) continue;
      values.INP = e.duration;
      const f = facts.INP = { $input: e.name.startsWith("key") ? "keyboard" : "pointer" };
      parts(f, ["$input_delay", "$processing", "$presentation"], inpParts(e.startTime, e.processingStart, e.processingEnd, e.duration));
      const s = el(e.target);
      if (s) f.$el = s;
    }
  };
  observe("event", interactions, { durationThreshold: 40 });
  observe("first-input", interactions);
  let sent = false;
  const flush2 = () => {
    if (sent) return;
    sent = true;
    const all = netFacts(navigator);
    try {
      all.$device = deviceClass(matchMedia("(pointer: coarse)").matches, Math.min(screen.width, screen.height));
    } catch {
    }
    for (const name of Object.keys(values)) {
      const v = values[name];
      const value = name === "CLS" ? Math.round(v * 1e3) / 1e3 : Math.round(v);
      report(name, value, rate(name, value), { ...facts[name], ...all });
    }
  };
  addEventListener("visibilitychange", () => doc.visibilityState === "hidden" && flush2(), true);
  addEventListener("pagehide", flush2, true);
}

// src/rage.ts
var RAGE_MS = 1e3;
var DOUBLE_MS = 500;
var Rage = class {
  constructor() {
    this.el = null;
    this.n = 0;
    this.t = 0;
    /** The last click closed a double-click: the next one starts a gesture. */
    this.paired = false;
  }
  /** A click on `el` at `now` (ms): is it a rage click? */
  hit(el2, now) {
    const dt = now - this.t;
    if (this.el !== el2 || dt >= RAGE_MS) {
      this.el = el2;
      this.n = 1;
      this.paired = false;
    } else if (dt < DOUBLE_MS && !this.paired) {
      this.paired = true;
    } else {
      this.n++;
      this.paired = false;
    }
    this.t = now;
    return this.n >= 3;
  }
};

// src/repeats.ts
var MAX = 200;
var Repeats = class {
  constructor() {
    this.seen = /* @__PURE__ */ new Map();
  }
  /** Is this the first `event` with fingerprint `key` in session `sid`?
   * Then send it; else it is counted. `props` are what its repeat event
   * will carry. */
  first(event, key, sid, props) {
    const k = `${event} ${key}`;
    const s = this.seen.get(k);
    if (s && s.sid === sid) {
      s.n++;
      return false;
    }
    if (s || this.seen.size < MAX) this.seen.set(k, { sid, event, props, n: 0 });
    return true;
  }
  /** The repeat events to send now; the counts start again. */
  take() {
    const out = [];
    for (const s of this.seen.values()) {
      if (s.n > 0) {
        out.push({ sid: s.sid, event: s.event, props: { ...s.props, $repeat: true, $repeats: s.n } });
        s.n = 0;
      }
    }
    return out;
  }
  /** Forget everything (consent withdrawn). */
  clear() {
    this.seen.clear();
  }
};
function errorKey(kind, message, stack) {
  const frame = (stack || "").split("\n").map((l) => l.trim()).find((l) => /:\d+:\d+\)?$/.test(l));
  return `${kind} ${message.slice(0, 200)} ${frame || ""}`;
}
function withoutQueries(text) {
  return text.replace(/(https?:\/\/[^\s?#"'<>]*)[?#][^\s"'<>]*?((:\d{1,7}:\d{1,7})?[)\]},.;:\\]*)(?=[\s"'<>]|$)/gi, "$1$2");
}

// src/sampling.ts
function decide(prev, sid, rate2, rand) {
  if (prev && prev.sid === sid) return prev;
  if (rate2 === void 0) return void 0;
  return { sid, on: rand() < rate2 };
}
function drawEvents(prev, sid, rate2, rand) {
  if (prev && prev.sid === sid) return prev;
  const r = rate2 != null ? rate2 : 1;
  return { sid, on: r >= 1 || rand() < r, r };
}
var SAMPLED = ["$vital", "$scroll", "$field"];
function sample(event, props, d) {
  if (event === "$click") {
    if (d.on) return props;
    const p = { ...props };
    delete p.$x;
    delete p.$y;
    delete p.$vw;
    return p;
  }
  if (!SAMPLED.includes(event)) return props;
  if (!d.on) return null;
  return d.r < 1 ? { ...props, $sample: d.r } : props;
}
function validRate(v, or) {
  return typeof v === "number" && v >= 0 && v <= 1 ? v : or;
}

// src/unload.ts
var KEY = "openlens_unsent";
var UNLOAD_BUDGET = 6e4;
var PARK_CAP = 256e3;
var PARK_TTL_MS = 24 * 3600 * 1e3;
function bytes(s) {
  return new Blob([s]).size;
}
function read(store, now) {
  try {
    const list = JSON.parse(store.getItem(KEY) || "[]");
    if (!Array.isArray(list)) return [];
    return list.filter(
      (p) => p && typeof p.url === "string" && typeof p.body === "string" && now - p.at < PARK_TTL_MS
    );
  } catch {
    return [];
  }
}
var nameless = (body) => body.replace(/("\$display_name":)"(?:[^"\\]|\\.)+"/g, "$1null");
function park(store, item) {
  item.body = nameless(item.body);
  if (bytes(item.body) > PARK_CAP) return;
  const list = read(store, item.at);
  list.push(item);
  while (bytes(list.map((p) => p.body).join("")) > PARK_CAP) {
    const i = list.findIndex((p) => /\/r\?/.test(p.url));
    list.splice(Math.max(i, 0), 1);
  }
  try {
    store.setItem(KEY, JSON.stringify(list));
  } catch {
  }
}
function takeParked(store, now) {
  const list = read(store, now);
  try {
    store.removeItem(KEY);
  } catch {
  }
  return list;
}
var UnloadBudget = class {
  constructor() {
    this.spent = 0;
  }
  /** A new unload can spend the whole budget again (the page came back). */
  reset() {
    this.spent = 0;
  }
  /** Send `body` to `url` if it fits in what is left, else park it.
   * Returns how it went. */
  send(s, url, body) {
    const n = bytes(body);
    if (this.spent + n <= UNLOAD_BUDGET && (s.beacon ? s.beacon(url, body) : (s.keepalive(url, body), true))) {
      this.spent += n;
      return "sent";
    }
    if (s.store) {
      park(s.store, { url, body, at: s.now() });
      return "parked";
    }
    s.keepalive(url, body);
    return "dropped";
  }
};

// src/link.ts
var ANON_PARAM = "_ol";
var MAX_SISTERS = 20;
var UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
var HOST = /^[a-z0-9.\-:[\]_]{1,253}$/;
function validAnon(v) {
  return typeof v === "string" && UUID.test(v);
}
function validSisters(raw) {
  if (!Array.isArray(raw)) return [];
  return raw.filter((h) => typeof h === "string").map((h) => h.toLowerCase()).filter((h) => HOST.test(h)).slice(0, MAX_SISTERS);
}
function withAnon(href, base2, anon, sisters) {
  if (!validAnon(anon)) return null;
  let u;
  let here;
  try {
    u = new URL(href, base2);
    here = new URL(base2);
  } catch {
    return null;
  }
  if (!/^https?:$/.test(u.protocol)) return null;
  const host = u.hostname.toLowerCase();
  if (host === here.hostname.toLowerCase() || !sisters.includes(host)) return null;
  u.searchParams.set(ANON_PARAM, anon);
  return u.href;
}
function takeAnon(href) {
  let u;
  try {
    u = new URL(href);
  } catch {
    return null;
  }
  if (!u.searchParams.has(ANON_PARAM)) return null;
  const v = u.searchParams.get(ANON_PARAM);
  u.searchParams.delete(ANON_PARAM);
  return { id: validAnon(v) ? v.toLowerCase() : null, clean: u.href };
}
function mayAdopt(s) {
  return !s.uid && !s.last;
}

// src/mood-rules.ts
var EVERY_DAYS = 30;
var DAY_MS = 864e5;
function due(last, now) {
  const t = Number(last);
  if (!last || !Number.isFinite(t)) return true;
  return now - t >= EVERY_DAYS * DAY_MS;
}

// src/signals.ts
function aiProps(feature2, outcome, a = {}) {
  return { $about: feature2, $outcome: outcome, $prompt_version: a.promptVersion, $model: a.model, $interaction: a.id };
}
function searchProps(query, results) {
  return { $results: results, $text: results === 0 ? query : void 0 };
}

// src/index.ts
var VERSION = "0.0.0-openlens-version";
var SESSION_GAP = 30 * 60 * 1e3;
var MAX_QUEUE = 500;
var cfg;
var state;
var queue = [];
var consent;
var who;
var paused = 0;
var mode;
var anonymous = false;
var tabs;
var timer;
var lastPath = "";
var activeFlags = [];
var activeVariants = {};
var replayRate;
var sampleRate;
var repeats = new Repeats();
var build;
var sisterHosts = [];
var activeSurveys = [];
var surveyOpen = false;
var asked = /* @__PURE__ */ new Set();
var sawPage = false;
function uuid() {
  if (crypto.randomUUID) return crypto.randomUUID();
  const hex = (from = 0) => fnv("" + Math.random()).slice(from);
  return `${hex()}-${hex(4)}-4${hex(5)}-a${hex(5)}-${hex()}${hex(4)}`;
}
var COOKIELESS = "$cookieless";
var bare = () => anonymous || cfg.cookieless;
function storageKey() {
  return `openlens_${cfg.key}`;
}
function kept(name) {
  try {
    return bare() ? null : JSON.parse(localStorage.getItem(storageKey() + name));
  } catch {
    return null;
  }
}
function keep(name, value) {
  try {
    deviceStore().setItem(storageKey() + name, JSON.stringify(value));
  } catch {
  }
}
var removed = {};
function move(back) {
  try {
    const from = back ? removed : localStorage;
    const to = back ? deviceStore() : removed;
    for (const k of Object.keys(from)) {
      if (k.startsWith(storageKey()) || /^openlens_(unsent$|rseq_)/.test(k)) {
        to[k] = to[k] || from[k];
        delete from[k];
      }
    }
  } catch {
  }
}
function fresh() {
  const id = () => bare() ? COOKIELESS : uuid();
  return { anon: id(), dims: {}, sid: id(), last: 0 };
}
function refresh() {
  if (consent === "granted") load();
}
function load(s = kept("")) {
  if (s && s.dims && s.last >= state.last) state = s;
}
function route() {
  const hash = /^#!?(\/[^?#]*)/.exec(location.hash);
  return hash ? location.pathname.replace(/\/$/, "") + hash[1] : location.pathname;
}
function refuses() {
  const n = navigator;
  return n.doNotTrack === "1" || n.globalPrivacyControl === true || /bot\b|crawler|spider|slurp|facebookexternalhit|lighthouse|pingdom|uptime|prerender/i.test(n.userAgent);
}
function save() {
  keep("", state);
}
function touchSession(now) {
  const dayChanged = new Date(now).toISOString().slice(0, 10) !== new Date(state.last).toISOString().slice(0, 10);
  if (!state.last || now - state.last > SESSION_GAP || dayChanged) state.sid = fresh().sid;
  state.last = now;
}
function cleanUrl(href) {
  const [base2, query] = href.split("#")[0].split("?");
  const kept2 = (query || "").split("&").filter((kv) => /^(utm_|(ref|gclid)(=|$))/i.test(kv)).map((kv) => bare() ? kv.replace(/^gclid=.*/i, "gclid=1") : kv);
  return kept2.length ? `${base2}?${kept2.join("&")}` : base2;
}
var DIMS = ["role", "account", "plan"];
function base() {
  const p = {
    $current_url: cleanUrl(location.href),
    $pathname: route(),
    $environment: cfg.environment || detectEnvironment(location.hostname),
    $lib: "web",
    $lib_version: VERSION
  };
  if (cfg.release) p.$release = cfg.release;
  if (build) p.$build = build;
  for (const k of DIMS) if (state.dims[k]) p["$" + k] = state.dims[k];
  if (state.dims.internal && !anonymous) p.$internal = true;
  if (navigator.webdriver) p.$agent = "unknown";
  if (activeFlags.length) p.$flags = activeFlags.join(",");
  const vs = Object.entries(activeVariants);
  if (vs.length) p.$variants = vs.map(([k, v]) => `${k}=${v}`).join(",");
  return p;
}
function touch(at = Date.now()) {
  refresh();
  touchSession(at);
  save();
}
var input = 0;
var used = () => Math.max(input, state.last);
var idle = () => Date.now() - used() > SESSION_GAP;
function writable(props) {
  const out = {};
  props = props || {};
  for (const k of Object.keys(props)) {
    try {
      JSON.stringify(props[k]);
      out[k] = props[k];
    } catch {
    }
  }
  return out;
}
function enqueue(event, sid, props) {
  queue.push(
    JSON.stringify({
      event,
      distinct_id: state.uid || state.anon,
      session_id: sid,
      uuid: uuid(),
      timestamp: (/* @__PURE__ */ new Date()).toISOString(),
      properties: { ...base(), ...writable(props) }
    })
  );
  queue.splice(0, queue.length - MAX_QUEUE);
}
function track(event, props) {
  if (!cfg || consent === "denied") return;
  props = props || {};
  touch();
  const d = drawEvents(state.es, state.sid, sampleRate, Math.random);
  if (d !== state.es) {
    state.es = d;
    save();
  }
  const sent = sample(event, props, d);
  if (sent) enqueue(event, state.sid, sent);
  after(event, props.$rage === true);
}
function after(event, rage2) {
  if (queue.length >= 20) flush();
  if (rage2 || event === "$error" && !idle()) {
    state.rs = { sid: state.sid, on: true };
    save();
    wake();
  }
  if (event === "$pageview") sawPage = true;
  maybeSurvey(event);
  const m = window.__openlensMood;
  if (m && m.seen) m.seen(event);
}
function wake() {
  const r = window.__openlensReplay;
  if (r && r.wake) r.wake();
}
function script(file) {
  const s = document.createElement("script");
  s.src = cfg.host + file;
  s.async = true;
  document.head.appendChild(s);
}
function startMood(after2) {
  if (!cfg || !deviceStore() || state.dims.internal || !Array.isArray(after2) || window.__openlensMood || !due(kept("_mood"), Date.now())) return;
  window.__openlensMood = {
    after: after2.filter((e) => typeof e === "string"),
    key: storageKey(),
    allowed: () => !!deviceStore() && !state.dims.internal,
    busy: () => surveyOpen,
    track,
    flush
  };
  script("/m.js");
}
function maybeSurvey(event) {
  if (surveyOpen || window.__openlensMood && window.__openlensMood.open || consent !== "granted" || state.dims.internal) return;
  if ((anonymous || !cfg.cookieless) && !deviceStore()) return;
  const s = activeSurveys.find((x) => x.trigger === event && !asked.has(x.key) && !kept(`_survey_${x.key}`));
  if (!s) return;
  surveyOpen = true;
  const close = (props) => {
    asked.add(s.key);
    keep(`_survey_${s.key}`, 1);
    surveyOpen = false;
    track("$survey", { $survey: s.key, ...props });
    flush();
  };
  const w = window;
  w.__openlensSurvey = { survey: s, answer: (v) => close({ $answer: v }), dismiss: () => close({ $dismissed: true }) };
  setTimeout(() => {
    if (anonymous || consent !== "granted") surveyOpen = false;
    else if (w.__openlensSurveyShow) w.__openlensSurveyShow();
    else script("/s.js");
  }, 1200);
}
function search(query, opts) {
  track("$search", searchProps(query, opts.results));
}
function aiOutcome(feature2, outcome, answer2) {
  track("$ai_outcome", aiProps(feature2, outcome, answer2));
}
function feature(key, props) {
  track("$feature", { ...writable(props), $feature: key });
}
function feedback(text, opts = {}) {
  track("$feedback", { $text: String(text).slice(0, 1e3), $about: opts.feature, $rating: opts.rating });
  flush();
}
var flagsAsked = 0;
function loadFlags() {
  if (!origFetch || consent !== "granted") return;
  const q = new URLSearchParams({ key: cfg.key, distinct_id: state.uid || state.anon });
  for (const k of DIMS) if (state.dims[k]) q.set(k, state.dims[k]);
  for (const [k, v] of Object.entries(state.dims.properties || {}).slice(0, 20)) {
    if (v != null && v !== "") q.set(`p.${k.toLowerCase()}`, String(v).slice(0, 100));
  }
  const n = ++flagsAsked;
  origFetch(`${cfg.host}/flags?${q}`).then((r) => r.ok ? r.json() : null).then((j) => {
    if (!j || n !== flagsAsked) return;
    if (Array.isArray(j.surveys)) {
      activeSurveys = j.surveys;
      if (sawPage) maybeSurvey("$pageview");
    }
    sisterHosts = validSisters(j.sister_hosts);
    startMood(j.mood);
    keep("_rate", replayRate = validRate(j.replay_rate, 1));
    keep("_srate", sampleRate = validRate(j.sample_rate, 1));
    wake();
    if (j.flags) {
      keep("_flags", activeFlags = j.flags);
      keep("_variants", activeVariants = j.variants || {});
    }
  }).catch(() => void 0);
}
function isEnabled(key) {
  return activeFlags.includes(key);
}
function variant(key) {
  var _a;
  return (_a = activeVariants[key]) != null ? _a : null;
}
function createdAt(v) {
  const t = new Date(v instanceof Date ? v : String(v));
  return isNaN(+t) ? void 0 : t.toISOString();
}
function identify(id, dims = {}) {
  if (!cfg || !id) return;
  id = String(id);
  if (anonymous) {
    if (who && who[0] !== id) reset();
    who = [id, { ...who && who[1], ...writable(dims) }];
    sign(who[1].internal || state.dims.internal);
    return;
  }
  refresh();
  const anon = state.ih ? void 0 : state.anon;
  if (state.uid && state.uid !== id) reset();
  if (consent === "denied") {
    who = [id, dims];
    return;
  }
  const { created_at, seats, display_name, ...traits } = writable(dims);
  state.uid = id;
  state.dims = { ...state.dims, ...traits };
  const created = createdAt(created_at);
  const h = fnv(id + JSON.stringify(state.dims) + (created || "") + (seats || "") + (display_name == null ? "" : "n" + display_name));
  const day = (/* @__PURE__ */ new Date()).toISOString().slice(0, 10);
  const same = h === state.ih && day === state.iday;
  state.ih = h;
  state.iday = day;
  save();
  if (same) return;
  who = [id, dims];
  const props = anon ? { $anon_distinct_id: anon } : {};
  if (created) props.$created_at = created;
  if (seats) props.$seats = seats;
  if (display_name != null) props.$display_name = display_name;
  track("$identify", props);
  loadFlags();
}
function sign(internal) {
  state.user = true;
  state.dims = { internal };
  state.anon = COOKIELESS + (internal ? "" : "_user");
  queue = queue.map((e) => e.replace(`"distinct_id":"${COOKIELESS}"`, `"distinct_id":"${state.anon}"`));
}
function reset() {
  if (leave() && anonymous) tell(void 0, "left");
}
function leave() {
  who = void 0;
  if (!cfg || !(state.uid || state.user)) return false;
  for (const name of ["", "_flags", "_variants"]) delete removed[storageKey() + name];
  flush();
  state = { ...fresh(), last: Date.now() };
  save();
  keep("_flags", activeFlags = []);
  keep("_variants", activeVariants = {});
  activeSurveys = [];
  loadFlags();
  return true;
}
function setConsent(granted) {
  answer(granted);
  tell(void 0, consent);
}
function answer(granted) {
  const before = consent;
  paused = 0;
  if (cfg && refuses()) granted = false;
  consent = granted ? "granted" : "denied";
  if (!cfg) return;
  if (!granted) {
    queue = [];
    lastPath = "";
    repeats.clear();
    flagsAsked++;
    if (who) state.ih = void 0;
    move();
  } else {
    if (before !== "granted") start();
    flush();
  }
  wake();
}
function setMode(to) {
  mode = to;
  if (!cfg) return;
  listen();
  if (to !== "detailed" === anonymous) return;
  change(!anonymous, true);
  tell(anonymous);
}
function change(on2, here) {
  turn(on2, here);
  if (on2) delete removed.openlens_unsent;
  if (consent !== "denied") start();
  wake();
}
function turn(on2, here) {
  if (on2) {
    refresh();
    if (who) state.ih = void 0;
    queue = [];
    activeFlags = [];
    activeVariants = {};
    move();
    removed[storageKey()] = JSON.stringify(state);
  } else {
    if (here && lastPath) {
      let again = true;
      queue = queue.reverse().filter((e) => {
        const { event, properties } = JSON.parse(e);
        const drop = again && /^\$(pageview|scroll|vital)$/.test(event) && properties.$pathname === route();
        if (event === "$pageview") again = false;
        return !drop;
      }).reverse();
    }
    flush();
  }
  anonymous = on2;
  repeats.clear();
  activeSurveys = [];
  if (here) lastPath = "";
  const { uid, dims, last } = state;
  state = fresh();
  if (on2) {
    state.last = last;
    if (uid) sign(dims.internal);
  } else load(JSON.parse(removed[storageKey()] || "null"));
}
function listen() {
  if (tabs) return;
  try {
    tabs = new BroadcastChannel(storageKey());
  } catch {
    return;
  }
  tabs.onmessage = (e) => {
    const [on2, said, theirs, live, starts] = e.data;
    if (said === "left") {
      if (anonymous) leave();
      return;
    }
    const back = paused === 1 && live;
    if (on2 === !anonymous) {
      if (back) {
        paused = 0;
        consent = "granted";
      }
      if (starts && said !== "denied") flush();
      Object.assign(removed, theirs);
      const { uid } = state;
      if (on2) load(JSON.parse(removed[storageKey()] || "null"));
      if (!on2 || state.uid !== uid) who = void 0;
      change(on2);
    }
    if (said === "denied") pause(2);
    else if (paused && (said || back)) answer(true);
  };
}
function tell(on2, said, live = consent === "granted", starts) {
  if (tabs) tabs.postMessage([on2, said, on2 ? removed : on2 === false && { [storageKey()]: JSON.stringify(state) }, live, starts]);
}
function pause(why = 1) {
  if (consent !== "granted" && !paused) return;
  consent = "denied";
  paused = Math.max(paused, why);
  wake();
}
function flush(beacon = false) {
  if (!cfg || consent !== "granted") return;
  if (!anonymous) who = void 0;
  for (const r of repeats.take()) enqueue(r.event, r.sid, r.props);
  if (!queue.length) return;
  const batch = queue;
  const nameless2 = anonymous;
  const body = `{"sent_at":"${(/* @__PURE__ */ new Date()).toISOString()}","batch":[${batch}]}`;
  queue = [];
  const url = `${cfg.host}/capture?key=${encodeURIComponent(cfg.key)}`;
  if (beacon) {
    unloadBudget.send(unloadSender(), url, body);
    return;
  }
  const retry = () => {
    if (consent === "granted" && (nameless2 || !anonymous)) queue = batch.concat(queue).slice(-MAX_QUEUE);
  };
  post(url, body, body.length < 6e4, retry);
}
var origFetch;
function post(url, body, keepalive, failed) {
  if (origFetch)
    origFetch(url, { method: "POST", body, keepalive, headers: { "content-type": "text/plain" } }).then(
      (r) => (r.status >= 500 || r.status === 429) && failed(),
      failed
    );
}
var unloadBudget = new UnloadBudget();
function deviceStore() {
  try {
    return bare() || consent !== "granted" ? void 0 : localStorage;
  } catch {
    return void 0;
  }
}
function unloadSender() {
  const beacon = navigator.sendBeacon ? (url, body) => navigator.sendBeacon(url, new Blob([body], { type: "text/plain" })) : void 0;
  return {
    beacon,
    keepalive: (url, body) => post(url, body, true, () => void 0),
    store: deviceStore(),
    now: Date.now
  };
}
function resendParked() {
  const s = deviceStore();
  if (!s) return;
  for (const p of takeParked(s, Date.now())) {
    if (!p.url.startsWith(`${cfg.host}/`)) continue;
    post(p.url, p.body, false, () => deviceStore() && park(s, p));
  }
}
var maxScroll = 0;
function depth(whole) {
  const page = document.scrollingElement || document.documentElement;
  let el2 = page.scrollHeight > innerHeight || !document.elementFromPoint ? null : document.elementFromPoint(innerWidth / 2, innerHeight / 2);
  while (el2 && !(el2.scrollHeight > el2.clientHeight && /auto|scroll/.test(getComputedStyle(el2).overflowY))) el2 = el2.parentElement;
  el2 = el2 || page;
  const h = el2.scrollHeight - el2.clientHeight;
  return h > 0 ? Math.min(100, Math.round(el2.scrollTop / h * 100)) : whole;
}
var reached = () => Math.max(maxScroll, depth(maxScroll ? 0 : 100));
function reportScroll(deepest = reached()) {
  if (lastPath) track("$scroll", { $depth: deepest, $pathname: lastPath });
  maxScroll = 0;
}
function pageview(left) {
  const path = route();
  if (path === lastPath || consent === "denied") return;
  reportScroll(left);
  const first = !lastPath;
  lastPath = path;
  track(
    "$pageview",
    first ? { $referrer: document.referrer.split("/", 3).join("/") || void 0, ...utm(), $lang: navigator.language, $sw: screen.width } : {}
  );
}
function utm() {
  const out = {};
  new URLSearchParams(location.search).forEach((v, k) => {
    if (/^(utm_(source|medium|campaign|term|content)|gclid|fbclid|msclkid)$/.test(k)) out["$" + k] = /^(fb|ms)/.test(k) ? "1" : v.slice(0, 100);
  });
  if (bare() && out.$gclid) out.$gclid = "1";
  return out;
}
function lineage(el2, path) {
  const from = path ? path.indexOf(el2) : -1;
  if (from >= 0) return path.slice(from).filter((x) => x instanceof Element);
  const out = [];
  for (let n = el2; n; n = n instanceof ShadowRoot ? n.host : n.parentNode) {
    if (n instanceof Element) out.push(n);
  }
  return out;
}
var marked = (up, mark) => up.some((x) => x.hasAttribute(`data-openlens-${mark}`));
function describe(el2, path) {
  const up = lineage(el2, path);
  const p = { $tag: el2.tagName.toLowerCase() };
  const f = up.find((x) => x.hasAttribute("data-feature"));
  if (f) p.$feature = f.getAttribute("data-feature");
  if (marked(up, "help")) p.$help = true;
  const id = el2.getAttribute("id");
  if (id) p.$id = id;
  const typed = up.some((x) => x.matches(TYPED)) || el2.matches("input,form") || el2.querySelector(TYPED);
  const masked = marked(up, "mask");
  const text = (el2.textContent || "").replace(/\s+/g, " ").trim().slice(0, 60);
  if (!typed && !masked && text && (f || !personal(text))) p.$text = text;
  const label = authorLabel(up);
  if (label) p.$label = label;
  if (!typed && unnamed(el2, text + label)) p.$unnamed = selector(el2);
  const href = !typed && !masked && el2.getAttribute("href") || "";
  const to = href.split(/[?#]/)[0].slice(0, 200);
  if (to && resourcePath(href, "http://a").includes("/")) p.$href = to;
  return p;
}
var gone = () => document.visibilityState === "hidden";
var on = (type, f) => addEventListener(type, f, { capture: true, passive: true });
var TYPED = "textarea,select,[contenteditable]";
var CLICKABLE = "a,button,[role=button],input[type=submit],input[type=button],summary,label,[data-feature],[data-openlens-help]";
var rage = new Rage();
var formName = (form) => form.getAttribute("name") || form.getAttribute("id") || void 0;
function autocapture() {
  pageview();
  for (const m of ["pushState", "replaceState"]) {
    const orig = history[m];
    history[m] = function(...args) {
      const r = orig.apply(this, args);
      if (lastPath && route() !== lastPath) {
        const left = reached();
        setTimeout(() => pageview(left), 0);
      }
      return r;
    };
  }
  for (const type of ["popstate", "hashchange"]) on(type, () => pageview());
  addEventListener("pageshow", (e) => {
    if (e.persisted) {
      if (deviceStore() && !kept("")) pause();
      lastPath = "";
      pageview();
    }
  });
  const seen = () => input = Date.now();
  for (const type of ["pointerdown", "keydown", "wheel"]) on(type, seen);
  on("scroll", () => maxScroll = Math.max(maxScroll, depth(0)));
  let hides = 0;
  on("visibilitychange", () => {
    if (!gone()) return;
    hides++;
    reportScroll();
  });
  on(
    "click",
    (e) => {
      const path = e.composedPath();
      const target = path.find((x) => x instanceof Element && x.matches(CLICKABLE));
      if (!target || marked(lineage(target, path), "ignore")) return;
      const raged = rage.hit(target, Date.now());
      const pos = e instanceof MouseEvent && innerWidth > 0 ? { $x: Math.round(e.clientX / innerWidth * 1e3) / 1e3, $y: Math.round(e.pageY), $vw: innerWidth } : {};
      track("$click", { ...describe(target, path), ...pos, ...raged ? { $rage: true } : {} });
    }
  );
  const onSubmit = (e) => {
    const form = e.target instanceof HTMLFormElement ? e.target : null;
    if (!form || marked(lineage(form), "ignore")) return;
    track("$submit", { ...describe(form), $form: formName(form) });
  };
  on("submit", onSubmit);
  const fields = /* @__PURE__ */ new WeakMap();
  const fieldOf = (e) => {
    const el2 = e.composedPath()[0];
    if (!(el2 instanceof Element && el2.matches("input,textarea,select"))) return null;
    if (/^(password|hidden|submit|button|reset|image|file)$/.test(el2.type)) return null;
    const form = el2.form;
    const up = lineage(el2);
    return !form || marked(up, "ignore") || marked(up, "mask") ? null : { el: el2, form };
  };
  on(
    "focusin",
    (e) => {
      const f = fieldOf(e);
      if (f) fields.set(f.el, { t: Date.now(), v: f.el.value });
    }
  );
  on(
    "focusout",
    (e) => {
      const f = fieldOf(e);
      const start2 = f && fields.get(f.el);
      if (!f || !start2) return;
      fields.delete(f.el);
      const [label] = f.el.labels || [];
      const name = (f.el.getAttribute("name") || f.el.id || f.el.getAttribute("aria-label") || label && !label.querySelector(TYPED) && label.textContent.trim() || f.el.type).slice(0, 60);
      track("$field", {
        $form: formName(f.form),
        $field: name,
        $ms: Math.min(Date.now() - start2.t, 36e5),
        $changed: f.el.value !== start2.v
      });
    }
  );
  const watched = /* @__PURE__ */ new WeakSet();
  const watch = (e) => {
    for (const n of e.composedPath()) {
      if (n instanceof ShadowRoot && !watched.has(n)) {
        watched.add(n);
        n.addEventListener("submit", onSubmit, true);
      }
    }
  };
  on("focusin", watch);
  on("pointerdown", watch);
  const report = (kind, message, stack, source) => once("$error", errorKey(kind, message, stack), {
    $kind: kind,
    $message: withoutQueries(message.slice(0, 500)),
    $stack: stack && withoutQueries(stack.slice(0, 4e3)),
    $source: source && withoutQueries(source)
  });
  addEventListener("error", (e) => {
    if (e instanceof ErrorEvent) report("error", e.message || "error", e.error && e.error.stack, `${e.filename}:${e.lineno}:${e.colno}`);
  });
  addEventListener("unhandledrejection", (e) => {
    const r = e.reason;
    report("unhandledrejection", r instanceof Error ? r.message : String(r), r instanceof Error ? r.stack : void 0);
  });
  const loaded = lastPath;
  trackVitals((name, value, rating, facts) => track("$vital", { ...facts, $name: name, $value: value, $rating: rating, $pathname: loaded }));
  const own = (u) => u.startsWith(cfg.host);
  const at = () => ({ t: Date.now(), h: hides, hidden: gone() });
  const failed = (method, rawUrl, status, trace, start2, err) => {
    const { $ms, ...how } = failFacts(start2, at(), err);
    const props = { $method: method.toUpperCase(), $path: resourcePath(rawUrl, location.href, 300) || rawUrl.slice(0, 300), $status: status, ...how };
    const key = `${props.$method} ${props.$path} ${status}${how.$hidden || how.$aborted ? " i" : ""}`;
    once("$request_failed", key, props, { trace_id: trace, $ms, ...netFacts(navigator) });
  };
  if (origFetch) {
    const f = origFetch;
    window.fetch = function(input2, init2) {
      let url = "";
      let method = "GET";
      let trace;
      let ours = true;
      try {
        const r = input2;
        url = r.url || String(input2);
        method = init2 && init2.method || r.method || method;
        ours = own(url);
        if (!ours && traced(url)) {
          const h = new Headers(init2 && init2.headers || r.headers);
          trace = linkHeaders(h);
          init2 = { ...init2, headers: h };
        }
      } catch {
      }
      const start2 = at();
      const p = f.call(window, input2, init2);
      if (!ours) {
        p.then(
          (r) => r.status >= 500 && failed(method, url, r.status, trace, start2),
          (e) => failed(method, url, 0, trace, start2, e)
        );
      }
      return p;
    };
  }
  const ends = /* @__PURE__ */ new WeakMap();
  const open = XMLHttpRequest.prototype.open;
  XMLHttpRequest.prototype.open = function(method, url, ...rest) {
    const u = String(url);
    const r = open.call(this, method, url, ...rest);
    if (!own(u)) {
      let trace;
      if (traced(u)) {
        try {
          linkHeaders({ get: () => null, set: (k, v) => this.setRequestHeader(k, v) });
        } catch {
        }
      }
      const start2 = at();
      if (!ends.has(this)) {
        let err;
        this.addEventListener("abort", () => err = { name: "AbortError" });
        this.addEventListener("loadend", () => {
          ends.get(this)(err);
          err = void 0;
        });
      }
      ends.set(this, (err) => {
        if (this.readyState > 3 && (this.status >= 500 || !this.status)) failed(method, u, this.status, trace, start2, err);
      });
    }
    return r;
  };
}
function once(event, key, props, own = {}) {
  if (consent === "denied") return;
  refresh();
  const sid = idle() ? void 0 : (touch(used()), state.sid);
  if (!repeats.first(event, key, sid, props)) return;
  enqueue(event, sid, { ...props, ...own });
  after(event);
}
function traced(rawUrl) {
  if (consent !== "granted" && !anonymous) return false;
  try {
    const o = new URL(rawUrl, location.href).origin;
    return o === location.origin || (cfg.traceOrigins || []).some((t) => t.replace(/\/$/, "") === o);
  } catch {
    return false;
  }
}
function linkHeaders(h) {
  const says = anonymous ? "$anonymous" : !bare() && !idle() && state.sid;
  if (says && !h.get("x-openlens-session")) h.set("x-openlens-session", says);
  const m = /^[0-9a-f]{2}-([0-9a-f]{32})-[0-9a-f]{16}-[0-9a-f]{2}$/.exec((h.get("traceparent") || "").trim());
  return m && !/^0+$/.test(m[1]) ? m[1] : void 0;
}
function arrive() {
  const got = takeAnon(location.href);
  if (!got) return;
  if (got.id && consent !== "denied" && !bare() && mayAdopt(state)) {
    state.anon = got.id;
    save();
  }
  try {
    history.replaceState(history.state, "", got.clean);
  } catch {
  }
}
function linkOut(e) {
  const a = e.composedPath().find((x) => x instanceof HTMLAnchorElement);
  if (!a || consent !== "granted") return;
  refresh();
  if (state.uid) return;
  const orig = a.getAttribute("href");
  const next = withAnon(a.href, location.href, state.anon, sisterHosts);
  if (!next) return;
  a.href = next;
  setTimeout(() => a.setAttribute("href", orig), 0);
}
function init(config) {
  if (cfg || typeof window === "undefined") return;
  if (!config.host || !config.key) return;
  cfg = { ...config, host: config.host.replace(/\/$/, ""), release: config.release || detectRelease() };
  const said = consent;
  const refused = said === "denied";
  consent = refused || config.consent === "denied" || refuses() ? "denied" : consent || config.consent || "granted";
  try {
    build = buildFingerprint(pageAssets(), location.origin, config.host);
  } catch {
    build = void 0;
  }
  origFetch = window.fetch && window.fetch.bind(window);
  state = fresh();
  load();
  activeFlags = kept("_flags") || [];
  activeVariants = kept("_variants") || {};
  replayRate = validRate(kept("_rate"));
  sampleRate = validRate(kept("_srate"));
  if (refused) move();
  mode = mode != null ? mode : config.mode;
  if (mode != null) {
    listen();
    const nameless2 = mode !== "detailed";
    if (nameless2) turn(true);
    tell(nameless2 || void 0, said === consent ? said : void 0, consent !== "denied" && state.last > 0, true);
  }
  arrive();
  if (consent === "denied") return;
  start();
}
function start() {
  refresh();
  move(true);
  activeFlags = kept("_flags") || activeFlags;
  activeVariants = kept("_variants") || activeVariants;
  save();
  const auto = cfg.autocapture !== false;
  if (!timer) {
    on("click", linkOut);
    on("auxclick", linkOut);
    const doc = document;
    if (auto) {
      if (doc.prerendering) document.addEventListener("prerenderingchange", autocapture, { once: true });
      else autocapture();
    }
    timer = setInterval(() => flush(), 5e3);
    addEventListener("visibilitychange", () => gone() ? flush(true) : unloadBudget.reset());
    addEventListener("pagehide", () => flush(true));
    addEventListener("pageshow", () => unloadBudget.reset());
    addEventListener("storage", (e) => {
      if (e.key !== storageKey() || anonymous) return;
      if (!e.newValue) pause();
      else if (paused === 1) answer(true);
    });
  } else if (auto && sawPage) pageview();
  if (consent !== "granted") return;
  loadFlags();
  resendParked();
  if (who) identify(...who);
  if (cfg.replay !== false && !bare()) startReplay();
}
function startReplay() {
  if (window.__openlensReplay) return;
  const c = cfg;
  window.__openlensReplay = {
    host: c.host,
    key: c.key,
    ids: () => ({ sid: state.sid, uid: state.uid || state.anon }),
    allowed: () => consent === "granted" && !anonymous,
    fetch: origFetch,
    unload: (url, body) => unloadBudget.send(unloadSender(), url, body),
    touch,
    sampled: () => {
      refresh();
      const d = decide(state.rs, state.sid, replayRate, Math.random);
      if (d && d !== state.rs) {
        state.rs = d;
        save();
      }
      return d && d.on;
    }
  };
  const recorder = () => script("/r.js");
  const later = () => (window.requestIdleCallback || setTimeout)(recorder);
  if (document.readyState === "complete") later();
  else addEventListener("load", later);
}
function shutdown() {
  if (timer) clearInterval(timer);
  if (tabs) tabs.close();
  tabs = void 0;
  flush(true);
}
var index_default = { init, identify, track, feature, feedback, search, isEnabled, variant, reset, flush, setConsent, setMode, shutdown };
export {
  aiOutcome,
  index_default as default,
  feature,
  feedback,
  flush,
  identify,
  init,
  isEnabled,
  reset,
  search,
  setConsent,
  setMode,
  shutdown,
  track,
  variant
};
