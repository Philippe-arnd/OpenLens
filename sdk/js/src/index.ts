/**
 * OpenLens browser SDK.
 *
 * One call (`init`) and everything a PM needs is captured: page views,
 * clicks, form submits and SPA routes, sessions, errors, Web Vitals, failed
 * requests, plus environment and release. `identify` adds the user's role.
 * No cookies. Input values are never captured.
 */

import { buildFingerprint, detectEnvironment, detectRelease, fnv, pageAssets } from "./env";
import { type At, authorLabel, failFacts, netFacts, personal, selector, unnamed } from "./attribution";
import { trackVitals } from "./vitals";
import type { Bridge } from "./replay";
import { Rage } from "./rage";
import { Repeats, errorKey } from "./repeats";
import { type Decision, type Draw, decide, drawEvents, sample, validRate } from "./sampling";
import { type Sender, type Store, UnloadBudget, clearParked, park, takeParked } from "./unload";
import { mayAdopt, takeAnon, validSisters, withAnon } from "./link";
import { type MoodBridge, due } from "./mood-rules";
import { type AiAnswer, type AiOutcome, aiProps, searchProps } from "./signals";

declare global {
  interface Window {
    __openlensReplay?: Bridge;
    __openlensMood?: MoodBridge;
  }
}

export type Props = Record<string, unknown>;

export interface Config {
  /** Store nothing on the device (no cookie, no localStorage): the server
   * derives anonymous visitors and sessions from a hash that changes every
   * day. Session replay is off in this mode. (#273) */
  cookieless?: boolean;
  /** OpenLens server URL, e.g. https://lens.example.com */
  host: string;
  /** Project capture key (pk_…). */
  key: string;
  /** Release of the app (version or commit). */
  release?: string;
  /** Override the detected environment. */
  environment?: string;
  /** Capture page views, clicks, submits, errors, vitals and failed requests (default true). */
  autocapture?: boolean;
  /** "pending" queues events until consent(true); "denied" captures nothing. Default "granted". */
  consent?: "granted" | "pending" | "denied";
  /** Record sessions for replay, inputs masked (default true). Loads `/r.js` lazily. */
  replay?: boolean;
  /** Other origins (`https://api.example.com`) whose requests carry the
   * `x-openlens-session` header that ties a server error to this session
   * (#593, #601). The page's own origin always does; another origin must
   * allow that header in its CORS answer. */
  traceOrigins?: string[];
}

export interface Dimensions {
  role?: string;
  account?: string;
  plan?: string;
  /** The team's own account (staff, testers): left out of the board by default. */
  internal?: boolean;
  /** When the account was created (RFC 3339 or a Date): its signup, so a
   * user who signed up long before the wiring is not counted as new. Sent
   * on `$identify` only, never stored on the device. */
  created_at?: string | Date;
  /** The seats the account pays (#1103). Sent on `$identify` only. */
  seats?: number;
  /** Other properties flag rules can target (`seats`, `beta_tester`…): sent
   * to `/flags` to decide, never stored on events. At most 20. */
  properties?: Record<string, string | number | boolean>;
}

interface State {
  anon: string;
  uid?: string;
  dims: Dimensions;
  sid: string;
  last: number;
  /** Is this session recorded for replay (#327)? Drawn once per session,
   * shared by its tabs. */
  rs?: Decision;
  /** Does this session send the distribution-only events (#702)? Drawn
   * once per session, shared by its tabs. */
  es?: Draw;
  /** Hash of the user id and traits last identified, and the UTC day it
   * was sent: `$identify` goes out again only when they change, or once a
   * day. */
  ih?: string;
  iday?: string;
}

/** `$lib_version`. The bundles are built and committed on `main`, whose
 * manifests lag the release (its version comes from the tag, #808), so the
 * build keeps this token and the version is written in where it is known:
 * the server replaces it in `/c.js` with its own version (the SDK it serves
 * is the one it was released with), and the npm release replaces it in
 * `dist/index.js` with the tag's. Kept in step with
 * `sdk_bundles::SDK_VERSION_TOKEN` and `.github/workflows/npm.yml`. */
const VERSION = "0.0.0-openlens-version";
const SESSION_GAP = 30 * 60 * 1000;
const MAX_QUEUE = 500;

let cfg: Config | undefined;
let state: State;
let queue: Props[] = [];
let consent: Config["consent"] = "granted";
let timer: ReturnType<typeof setInterval> | undefined;
let lastPath = "";
let activeFlags: string[] = [];
let activeVariants: Record<string, string> = {};
/** Share of sessions recorded from their start, from `/flags` (#327). */
let replayRate: number | undefined;
/** Share of sessions sending the distribution-only events, from `/flags`
 * (#702, D-107). Unknown: every session. */
let sampleRate: number | undefined;
/** Errors and failed requests already sent in the session (#703). */
const repeats = new Repeats();
/** Fingerprint of the build this page runs (`$build`, #495), computed once
 * per page load in `init`. */
let build: string | undefined;
/** The project's other hosts in this environment, from `/flags` (#710). */
let sisterHosts: string[] = [];

/** A micro-survey the server says this user may be asked (see survey.ts). */
export interface SurveyDef {
  key: string;
  question: string;
  kind: "rating" | "yes_no" | "choice" | "text";
  choices: string[];
  trigger: string;
}
let activeSurveys: SurveyDef[] = [];
let surveyOpen = false;
/** A page view was sent: `$pageview` surveys are checked again once
 * `/flags` answers (#1131). */
let sawPage = false;

function uuid(): string {
  if (typeof crypto !== "undefined" && "randomUUID" in crypto) return crypto.randomUUID();
  return "xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx".replace(/[xy]/g, (c) => {
    const r = (Math.random() * 16) | 0;
    return (c === "x" ? r : (r & 3) | 8).toString(16);
  });
}

/** Where the SDK keeps its state: the browser's localStorage, or memory
 * only in cookieless mode (#273), so nothing is written to the device. */
const memory = new Map<string, string>();
const memStore = {
  getItem: (k: string) => memory.get(k) ?? null,
  setItem: (k: string, v: string) => void memory.set(k, v),
  removeItem: (k: string) => void memory.delete(k),
};
function store(): Pick<Storage, "getItem" | "setItem" | "removeItem"> {
  return cfg?.cookieless ? memStore : localStorage;
}

/** In cookieless mode the server derives the anonymous visitor and the
 * session from a daily rotating hash: the SDK sends this placeholder. */
const COOKIELESS = "$cookieless";

function storageKey(): string {
  return `openlens_${cfg?.key ?? ""}`;
}

function load(): State {
  try {
    const raw = store().getItem(storageKey());
    if (raw) return JSON.parse(raw) as State;
  } catch {
    // Storage blocked: fall back to memory only.
  }
  if (cfg?.cookieless) return { anon: COOKIELESS, dims: {}, sid: COOKIELESS, last: 0 };
  return { anon: uuid(), dims: {}, sid: uuid(), last: 0 };
}

/** Pick up what another tab of the same app saved (login, logout, the
 * current session), so tabs share one visitor and one session. */
function refresh(): void {
  try {
    const raw = store().getItem(storageKey());
    if (raw) state = { ...state, ...(JSON.parse(raw) as State) };
  } catch {
    // Storage blocked: this tab keeps its own state.
  }
}

/** The page's route. Hash routers (`#/notes`, `#!/notes`) count as paths. */
function route(): string {
  const h = location.hash;
  const hashRoute = h.startsWith("#/") ? h.slice(1) : h.startsWith("#!/") ? h.slice(2) : "";
  if (!hashRoute) return location.pathname;
  return location.pathname.replace(/\/$/, "") + (hashRoute.split("?")[0] ?? "");
}

/** Crawlers and monitoring robots that run JavaScript are not visitors. */
function isBot(): boolean {
  return /bot\b|crawler|spider|slurp|facebookexternalhit|lighthouse|pingdom|uptime|prerender/i.test(navigator.userAgent || "");
}

function save(): void {
  try {
    store().setItem(storageKey(), JSON.stringify(state));
  } catch {
    // Storage blocked or full: keep going in memory.
  }
}

/** New session after 30 min of inactivity or when the UTC day changes. */
function touchSession(now: number): void {
  const dayChanged = new Date(now).toISOString().slice(0, 10) !== new Date(state.last).toISOString().slice(0, 10);
  if (!state.last || now - state.last > SESSION_GAP || dayChanged) state.sid = cfg?.cookieless ? COOKIELESS : uuid();
  state.last = now;
}

/** Query parameters kept in a page URL: campaign tags only. Reset tokens,
 * magic links and e-mail addresses travel in query strings: never sent. */
function cleanUrl(href: string): string {
  const [base, query] = (href.split("#")[0] || "").split("?");
  if (!query) return base || "";
  const kept = query.split("&").filter((kv) => {
    const k = (kv.split("=")[0] || "").toLowerCase();
    return k.startsWith("utm_") || k === "ref" || k === "gclid";
  });
  return kept.length ? `${base}?${kept.join("&")}` : base || "";
}

function base(): Props {
  const p: Props = {
    $current_url: cleanUrl(location.href),
    $pathname: route(),
    $environment: cfg?.environment || detectEnvironment(location.hostname),
    $lib: "web",
    $lib_version: VERSION,
  };
  if (cfg?.release) p.$release = cfg.release;
  if (build) p.$build = build;
  if (state.dims.role) p.$role = state.dims.role;
  if (state.dims.account) p.$account = state.dims.account;
  if (state.dims.plan) p.$plan = state.dims.plan;
  if (state.dims.internal) p.$internal = true;
  // An automated browser says so (WebDriver); the server decides (D-233).
  if (navigator.webdriver) p.$agent = "unknown";
  if (activeFlags.length) p.$flags = activeFlags.join(",");
  const vs = Object.entries(activeVariants);
  if (vs.length) p.$variants = vs.map(([k, v]) => `${k}=${v}`).join(",");
  return p;
}

/** Refresh the state from other tabs and extend the session. */
function touch(): void {
  refresh();
  touchSession(Date.now());
  save();
}

/** Queue an event of session `sid`. */
function enqueue(event: string, sid: string, props: Props): void {
  queue.push({
    event,
    distinct_id: state.uid ?? state.anon,
    session_id: sid,
    uuid: uuid(),
    timestamp: new Date().toISOString(),
    properties: { ...base(), ...props },
  });
  if (queue.length > MAX_QUEUE) queue = queue.slice(-MAX_QUEUE);
}

/** Record an event. */
export function track(event: string, props?: Props): void {
  if (!cfg || consent === "denied") return;
  touch();
  // The daily budget of distribution-only events (#702): drawn once per
  // session, stored with it so every tab agrees.
  const d = drawEvents(state.es, state.sid, sampleRate, Math.random);
  if (d !== state.es) {
    state.es = d;
    save();
  }
  const sent = sample(event, props ?? {}, d);
  if (sent) enqueue(event, state.sid, sent);
  if (queue.length >= 20) flush();
  // An error or a rage click: the recorder sends what it buffered and
  // records the rest of the session (#327).
  if (event === "$error" || props?.$rage === true) {
    state.rs = { sid: state.sid, on: true };
    save();
    window.__openlensReplay?.wake?.();
  }
  if (event === "$pageview") sawPage = true;
  maybeSurvey(event);
  window.__openlensMood?.seen?.(event);
}

/** Load one of OpenLens's lazy bundles (`/r.js`, `/s.js`, `/m.js`: the
 * server serves `/c.js` with their hashed URLs in their place). */
function script(host: string, file: string): void {
  const s = document.createElement("script");
  s.src = host.replace(/\/$/, "") + file;
  s.async = true;
  document.head.appendChild(s);
}

/** The mood check (#1083, D-177): `/flags` lists the success events it may
 * follow while the project has it on. Its prompt (`/m.js`) loads only when
 * it may show: consent granted, not cookieless, not internal, and this
 * browser due (asked 30 days ago or more). */
function startMood(after: unknown): void {
  if (!cfg || cfg.cookieless || consent !== "granted" || state.dims.internal || !Array.isArray(after) || window.__openlensMood) return;
  const key = storageKey();
  try {
    if (!due(localStorage.getItem(`${key}_mood`), Date.now())) return;
  } catch {
    return;
  }
  window.__openlensMood = {
    after: after.filter((e): e is string => typeof e === "string"),
    key,
    allowed: () => consent === "granted" && !state.dims.internal,
    busy: () => surveyOpen,
    track,
    flush,
  };
  script(cfg.host, "/m.js");
}

/** Show a micro-survey after its trigger event, once per user, never to
 * the team (#1131). */
function maybeSurvey(event: string): void {
  if (surveyOpen || window.__openlensMood?.open || consent !== "granted" || !cfg || state.dims.internal) return;
  const done = (k: string) => {
    try {
      return store().getItem(`${storageKey()}_survey_${k}`) === "1";
    } catch {
      return true;
    }
  };
  const s = activeSurveys.find((x) => x.trigger === event && !done(x.key));
  if (!s) return;
  surveyOpen = true;
  const close = (props: Props) => {
    try {
      store().setItem(`${storageKey()}_survey_${s.key}`, "1");
    } catch {
      // memory only
    }
    surveyOpen = false;
    track("$survey", { $survey: s.key, ...props });
    flush();
  };
  const w = window as unknown as {
    __openlensSurvey?: { survey: SurveyDef; answer: (v: string | number) => void; dismiss: () => void };
    __openlensSurveyShow?: () => void;
  };
  w.__openlensSurvey = { survey: s, answer: (v) => close({ $answer: v }), dismiss: () => close({ $dismissed: true }) };
  const host = cfg.host;
  setTimeout(() => {
    if (w.__openlensSurveyShow) w.__openlensSurveyShow();
    else script(host, "/s.js");
  }, 1200);
}

/** A search in the app and how many results it gave. Its text is sent only when it found nothing. */
export function search(query: string, opts: { results: number }): void {
  track("$search", searchProps(query, opts.results));
}

/**
 * What became of one answer of an AI feature (#1101). Never the prompt nor
 * the answer. An import of the npm package only, not a method of the default
 * export: the script-tag bundle has no room for it, and sends the same event
 * with `openlens.track("$ai_outcome", { feature, outcome, prompt_version, model, interaction })`.
 */
export function aiOutcome(feature: string, outcome: AiOutcome, answer?: AiAnswer): void {
  track("$ai_outcome", aiProps(feature, outcome, answer));
}

/** Mark a use of a feature (a task start), for features without a data-feature control. */
export function feature(key: string, props?: Props): void {
  track("$feature", { ...props, $feature: key });
}

/** What the user says (#718): a free text (1,000 characters kept), optionally about a feature
 * key of the map and with a rating from 1 to 5. Never sampled; sent at once. */
export function feedback(text: string, opts: { feature?: string; rating?: number } = {}): void {
  track("$feedback", { $text: String(text).slice(0, 1000), $about: opts.feature, $rating: opts.rating });
  flush();
}

/** Fetch the flags that are on for the current user. */
function loadFlags(): void {
  if (!cfg || !origFetch) return;
  const q = new URLSearchParams({ key: cfg.key, distinct_id: state.uid ?? state.anon });
  if (state.dims.role) q.set("role", state.dims.role);
  if (state.dims.account) q.set("account", state.dims.account);
  if (state.dims.plan) q.set("plan", state.dims.plan);
  for (const [k, v] of Object.entries(state.dims.properties ?? {}).slice(0, 20)) {
    if (v !== undefined && v !== null && v !== "") q.set(`p.${k.toLowerCase()}`, String(v).slice(0, 100));
  }
  origFetch(`${cfg.host.replace(/\/$/, "")}/flags?${q}`)
    .then((r) => (r.ok ? r.json() : null))
    .then((j: { flags?: string[]; variants?: Record<string, string>; surveys?: SurveyDef[]; replay_rate?: unknown; sample_rate?: unknown } | null) => {
      if (Array.isArray(j?.surveys)) {
        activeSurveys = j.surveys;
        // The page view may have gone before the answer (#1131).
        if (sawPage) maybeSurvey("$pageview");
      }
      if (j) sisterHosts = validSisters((j as Record<string, unknown>).sister_hosts);
      if (j) startMood((j as Record<string, unknown>).mood);
      // A server without sampling (no `replay_rate`) records every session.
      const rate = j ? (validRate(j.replay_rate) ?? 1) : undefined;
      // And without a budget (no `sample_rate`) every session sends all.
      if (j) {
        sampleRate = validRate(j.sample_rate) ?? 1;
        try {
          store().setItem(`${storageKey()}_srate`, String(sampleRate));
        } catch {
          // memory only
        }
      }
      if (rate !== undefined) {
        replayRate = rate;
        try {
          store().setItem(`${storageKey()}_rate`, String(rate));
        } catch {
          // memory only
        }
        window.__openlensReplay?.wake?.();
      }
      if (j?.flags) {
        activeFlags = j.flags;
        activeVariants = j.variants ?? {};
        try {
          store().setItem(`${storageKey()}_flags`, JSON.stringify(activeFlags));
          store().setItem(`${storageKey()}_variants`, JSON.stringify(activeVariants));
        } catch {
          // memory only
        }
      }
    })
    .catch(() => undefined);
}

/** Is a feature flag on for this user? Uses the last known answer (cached across page loads). */
export function isEnabled(key: string): boolean {
  return activeFlags.includes(key);
}

/** The variant of an experiment flag this user gets (null when the flag is
 * off or has no variants). Events carry it, so arms can be compared. */
export function variant(key: string): string | null {
  return activeVariants[key] ?? null;
}

/** `created_at` as RFC 3339, or nothing when it is not a date. */
function createdAt(v: string | Date | undefined): string | undefined {
  if (v === undefined || v === null) return undefined;
  const t = v instanceof Date ? v : new Date(String(v));
  return isNaN(t.getTime()) ? undefined : t.toISOString();
}

/** Identify the logged-in user and the dimensions OpenLens slices by.
 * `$identify` is sent when it links an anonymous visitor, when the id or a
 * trait changed since the last one of this browser, and at most once a day
 * otherwise (#702, D-107): apps call this on every page load. */
export function identify(id: string, dims: Dimensions = {}): void {
  if (!cfg || !id) return;
  refresh();
  const anon = state.uid ? undefined : state.anon;
  const { created_at, seats, ...traits } = dims;
  state.uid = String(id);
  state.dims = { ...state.dims, ...traits };
  const created = createdAt(created_at);
  const h = fnv(state.uid + JSON.stringify(state.dims) + (created ?? "") + (seats ?? ""));
  const day = new Date().toISOString().slice(0, 10);
  const same = !anon && h === state.ih && day === state.iday;
  // Without consent nothing is sent: nothing to remember either.
  if (!same && consent !== "denied") {
    state.ih = h;
    state.iday = day;
  }
  save();
  if (same) return;
  const props: Props = anon ? { $anon_distinct_id: anon } : {};
  if (created) props.$created_at = created;
  if (seats) props.$seats = seats;
  track("$identify", props);
  loadFlags();
}

/** Forget the user (call on logout). A no-op while nobody is identified, so
 * calling it on every logged-out page load does not mint a new visitor. */
export function reset(): void {
  if (!cfg || !state.uid) return;
  flush();
  state = { anon: uuid(), dims: {}, sid: uuid(), last: 0 };
  save();
}

/** Grant or withdraw consent at runtime. */
export function setConsent(granted: boolean): void {
  consent = granted ? "granted" : "denied";
  if (!granted) {
    queue = [];
    repeats.clear();
    // The recorder empties its buffer (#327).
    window.__openlensReplay?.wake?.();
    // Forget what was parked for the next visit (#433). Not through
    // deviceStore(): consent is already withdrawn here.
    if (cfg && !cfg.cookieless) {
      try {
        clearParked(localStorage);
      } catch {
        // storage blocked: nothing was parked
      }
    }
  }
  else {
    flush();
    if (cfg?.replay !== false && !cfg?.cookieless) startReplay();
  }
}

/** Send queued events now. */
export function flush(beacon = false): void {
  if (!cfg || consent !== "granted") return;
  // The repeats counted since the last flush (#703), one event per
  // fingerprint, in the session of the first.
  for (const r of repeats.take()) enqueue(r.event, r.sid, r.props);
  if (queue.length === 0) return;
  const batch = queue;
  const body = JSON.stringify({ sent_at: new Date().toISOString(), batch });
  queue = [];
  const url = `${cfg.host.replace(/\/$/, "")}/capture?key=${encodeURIComponent(cfg.key)}`;
  // The page is going away: send within the unload budget, or park it
  // for the next visit (#433).
  if (beacon) {
    unloadBudget.send(unloadSender(), url, body);
    return;
  }
  // Offline or server unavailable: keep the events for the next flush (same
  // uuids), so a network blip loses nothing.
  const retry = () => {
    queue = batch.concat(queue).slice(-MAX_QUEUE);
  };
  origFetch?.(url, { method: "POST", body, keepalive: body.length < 60000, headers: { "content-type": "text/plain" } }).then(
    (r) => (r.status >= 500 || r.status === 429) && retry(),
    retry,
  );
}

let origFetch: typeof fetch | undefined;

/** What a leaving page may still send, shared with the replay bundle (#433). */
const unloadBudget = new UnloadBudget();

/** localStorage, when the SDK may write to the device at all: not in
 * cookieless mode, not without consent. */
function deviceStore(): Store | undefined {
  if (!cfg || cfg.cookieless || consent !== "granted") return undefined;
  try {
    return localStorage;
  } catch {
    return undefined;
  }
}

function unloadSender(): Sender {
  // text/plain keeps these "simple" requests: no CORS preflight.
  const beacon = navigator.sendBeacon
    ? (url: string, body: string) => navigator.sendBeacon(url, new Blob([body], { type: "text/plain" }))
    : undefined;
  return {
    beacon,
    keepalive: (url, body) =>
      void origFetch?.(url, { method: "POST", body, keepalive: true, headers: { "content-type": "text/plain" } }).catch(
        () => undefined,
      ),
    store: deviceStore(),
    now: Date.now,
  };
}

/** Send what the last visit could not, before anything else. */
function resendParked(): void {
  const s = deviceStore();
  if (!s || !cfg) return;
  const host = cfg.host.replace(/\/$/, "");
  for (const p of takeParked(s, Date.now())) {
    if (!p.url.startsWith(`${host}/`)) continue;
    const again = () => park(s, p);
    origFetch?.(p.url, { method: "POST", body: p.body, headers: { "content-type": "text/plain" } }).then(
      (r) => (r.status >= 500 || r.status === 429) && again(),
      again,
    );
  }
}

// Deepest scroll on the current page, as % of the document height.
let maxScroll = 0;
function measureScroll(): void {
  const doc = document.documentElement;
  const h = Math.max(doc.scrollHeight - window.innerHeight, 1);
  maxScroll = Math.max(maxScroll, Math.min(100, Math.round(((window.scrollY || doc.scrollTop) / h) * 100)));
}
function reportScroll(): void {
  if (lastPath && maxScroll >= 0) track("$scroll", { $depth: document.documentElement.scrollHeight <= window.innerHeight ? 100 : maxScroll, $pathname: lastPath });
  maxScroll = 0;
}

function pageview(): void {
  const path = route();
  if (path === lastPath) return;
  if (lastPath) reportScroll();
  const first = lastPath === "";
  lastPath = path;
  // The first view of a page load also says the language and screen width
  // (#225; the server adds country, device, browser and OS, never the IP).
  track(
    "$pageview",
    first
      ? { ...(document.referrer ? { $referrer: document.referrer } : {}), ...utm(), $lang: navigator.language, $sw: screen.width }
      : {},
  );
}

/** Campaign parameters of the landing URL (#226): `utm_*` and the common
 * click ids, as `$utm_source`... (values cut to 100 characters). */
function utm(): Record<string, string> {
  const out: Record<string, string> = {};
  const q = new URLSearchParams(location.search);
  for (const k of ["utm_source", "utm_medium", "utm_campaign", "utm_term", "utm_content", "gclid", "fbclid", "msclkid"]) {
    const v = q.get(k);
    if (v) out["$" + k] = v.slice(0, 100);
  }
  return out;
}

/** `el` and its ancestors, crossing open shadow roots (web components):
 * from the event's composed path when there is one. */
function lineage(el: Element, path?: EventTarget[]): Element[] {
  const from = path ? path.indexOf(el) : -1;
  if (from >= 0) return path!.slice(from).filter((x): x is Element => x instanceof Element);
  const out: Element[] = [];
  for (let n: Node | null = el; n; n = n instanceof ShadowRoot ? n.host : n.parentNode) {
    if (n instanceof Element) out.push(n);
  }
  return out;
}

function describe(el: Element, path?: EventTarget[]): Props {
  const up = lineage(el, path);
  const p: Props = { $tag: el.tagName.toLowerCase() };
  const f = up.find((x) => x.hasAttribute("data-feature"));
  if (f) p.$feature = f.getAttribute("data-feature");
  if (up.some((x) => x.hasAttribute("data-openlens-help"))) p.$help = true;
  if (el.id) p.$id = el.id;
  const isInput = el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement;
  // Text under data-openlens-mask is private (e.g. decrypted user content): never sent.
  const masked = up.some((x) => x.hasAttribute("data-openlens-mask"));
  const text = (el.textContent || "").replace(/\s+/g, " ").trim().slice(0, 60);
  if (!isInput && !masked) {
    // Under data-feature the text is the app's own label; elsewhere it may
    // be data shown to the user, kept only when it names nobody.
    if (text && (f || !personal(text))) p.$text = text;
  }
  // The authors' own label (aria-label, title) names the element even
  // under a bare data-openlens-mask; mask="all" drops it too (D-158).
  const label = authorLabel(up);
  if (label) p.$label = label;
  // No accessible name: where it is, never what it holds (D-233).
  if (!isInput && unnamed(el, text + label)) p.$unnamed = selector(el);
  const href = masked ? null : el.getAttribute("href");
  if (href) p.$href = href.split("?")[0]?.slice(0, 200);
  return p;
}

const CLICKABLE = "a,button,[role=button],input[type=submit],input[type=button],summary,label,[data-feature],[data-openlens-help]";
const rage = new Rage<Element>();

function autocapture(): void {
  pageview();
  for (const m of ["pushState", "replaceState"] as const) {
    const orig = history[m];
    history[m] = function (this: History, ...args: Parameters<History["pushState"]>) {
      const r = orig.apply(this, args);
      setTimeout(pageview, 0);
      return r;
    };
  }
  addEventListener("popstate", pageview);
  addEventListener("hashchange", pageview);
  // Back/forward cache: the page is shown again without loading.
  addEventListener("pageshow", (e) => {
    if (e.persisted) {
      lastPath = "";
      pageview();
    }
  });
  addEventListener("scroll", measureScroll, { passive: true });
  addEventListener("visibilitychange", () => document.visibilityState === "hidden" && reportScroll(), true);

  document.addEventListener(
    "click",
    (e) => {
      // The composed path reaches inside open shadow roots, where e.target
      // is only the component's host element.
      const path = e.composedPath();
      const target = path.find((x): x is Element => x instanceof Element && x.matches(CLICKABLE));
      if (!target || lineage(target, path).some((x) => x.hasAttribute("data-openlens-ignore"))) return;
      // A double-click is one gesture: rage needs 3 of them (#998).
      const raged = rage.hit(target, Date.now());
      // Position for heatmaps: x as a share of the viewport width (layouts
      // reflow with width), y in page pixels.
      const pos = e instanceof MouseEvent && innerWidth > 0
        ? { $x: Math.round((e.clientX / innerWidth) * 1000) / 1000, $y: Math.round(e.pageY), $vw: innerWidth }
        : {};
      track("$click", { ...describe(target, path), ...pos, ...(raged ? { $rage: true } : {}) });
    },
    true,
  );
  const onSubmit = (e: Event) => {
    const form = e.target instanceof HTMLFormElement ? e.target : null;
    if (!form || lineage(form).some((x) => x.hasAttribute("data-openlens-ignore"))) return;
    track("$submit", { ...describe(form), $form: form.getAttribute("name") || form.id || undefined });
  };
  document.addEventListener("submit", onSubmit, true);
  // Form fields (#232): one `$field` event when a field is left, with the
  // time spent in it and whether it changed. The value never leaves the
  // page; passwords and ignored or masked fields send nothing.
  const fields = new WeakMap<Element, { t: number; v: string }>();
  const fieldOf = (e: Event) => {
    const el = e.composedPath()[0];
    if (!(el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement || el instanceof HTMLSelectElement)) return null;
    if (el instanceof HTMLInputElement && ["password", "hidden", "submit", "button", "reset", "image", "file"].includes(el.type)) return null;
    const form = el.form;
    if (!form || lineage(el).some((x) => x.hasAttribute("data-openlens-ignore") || x.hasAttribute("data-openlens-mask"))) return null;
    return { el, form };
  };
  document.addEventListener(
    "focusin",
    (e) => {
      const f = fieldOf(e);
      if (f) fields.set(f.el, { t: Date.now(), v: f.el.value });
    },
    true,
  );
  document.addEventListener(
    "focusout",
    (e) => {
      const f = fieldOf(e);
      const start = f && fields.get(f.el);
      if (!f || !start) return;
      fields.delete(f.el);
      const label = f.el.labels?.[0]?.textContent?.trim();
      const name = (f.el.getAttribute("name") || f.el.id || f.el.getAttribute("aria-label") || label || f.el.type || "field").slice(0, 60);
      track("$field", {
        $form: f.form.getAttribute("name") || f.form.id || undefined,
        $field: name,
        $ms: Math.min(Date.now() - start.t, 3_600_000),
        $changed: f.el.value !== start.v,
      });
    },
    true,
  );
  // `submit` does not leave a shadow root: listen on each open root the
  // user reaches (focus or click inside it comes before any submit).
  const watched = new WeakSet<ShadowRoot>();
  const watch = (e: Event) => {
    for (const n of e.composedPath()) {
      if (n instanceof ShadowRoot && !watched.has(n)) {
        watched.add(n);
        n.addEventListener("submit", onSubmit, true);
      }
    }
  };
  document.addEventListener("focusin", watch, true);
  document.addEventListener("pointerdown", watch, true);

  // Errors: one per session and fingerprint, then a count (#703).
  const report = (kind: string, message: string, stack?: string, source?: string) =>
    once("$error", errorKey(kind, message, stack), {
      $kind: kind,
      $message: message.slice(0, 500),
      $stack: stack?.slice(0, 4000),
      $source: source,
    });
  addEventListener("error", (e) => {
    if (e instanceof ErrorEvent) report("error", e.message || "error", e.error?.stack, `${e.filename}:${e.lineno}:${e.colno}`);
  });
  addEventListener("unhandledrejection", (e) => {
    const r = e.reason;
    report("unhandledrejection", r instanceof Error ? r.message : String(r), r instanceof Error ? r.stack : undefined);
  });

  trackVitals((name, value, rating, facts) => track("$vital", { ...facts, $name: name, $value: value, $rating: rating }));

  // Failed requests: path and status only, never bodies. Our own calls are
  // skipped. How they failed (#958): time to failure, hidden page, aborted,
  // the network as the browser says it.
  const own = (u: string) => !!cfg && u.startsWith(cfg.host);
  let hides = 0;
  addEventListener("visibilitychange", () => document.visibilityState === "hidden" && hides++, true);
  const at = (): At => ({ t: Date.now(), h: hides, hidden: document.visibilityState === "hidden" });
  const failed = (method: string, rawUrl: string, status: number, trace: string | undefined, start: At, err?: unknown) => {
    let path = rawUrl;
    try {
      const u = new URL(rawUrl, location.href);
      path = u.host === location.host ? u.pathname : u.host + u.pathname;
    } catch {
      // keep the raw value
    }
    const { $ms, ...how } = failFacts(start, at(), err);
    const props = { $method: method.toUpperCase(), $path: path.slice(0, 300), $status: status, ...how };
    // One per session, method, path, status and interruption, then a count
    // (#703). The repeats carry no trace id: they are not one request.
    const key = `${props.$method} ${props.$path} ${status}${how.$hidden || how.$aborted ? " i" : ""}`;
    once("$request_failed", key, props, { trace_id: trace, $ms, ...netFacts(navigator as Navigator & { connection?: object }) });
  };
  if (origFetch) {
    const f = origFetch;
    window.fetch = function (input: RequestInfo | URL, init?: RequestInit) {
      const url = typeof input === "string" ? input : input instanceof URL ? input.href : input.url;
      const method = init?.method || (input instanceof Request ? input.method : "GET");
      let trace: string | undefined;
      if (!own(url) && traced(url)) {
        try {
          const h = new Headers(init?.headers ?? (input instanceof Request ? input.headers : undefined));
          trace = linkHeaders((k) => h.get(k), (k, v) => h.set(k, v));
          init = { ...init, headers: h };
        } catch {
          // leave the request as the app wrote it
        }
      }
      const start = at();
      const p = f.call(window, input, init);
      if (!own(url)) {
        p.then(
          (r) => r.status >= 500 && failed(method, url, r.status, trace, start),
          (e) => failed(method, url, 0, trace, start, e),
        );
      }
      return p;
    } as typeof fetch;
  }
  const open = XMLHttpRequest.prototype.open;
  XMLHttpRequest.prototype.open = function (this: XMLHttpRequest, method: string, url: string | URL, ...rest: unknown[]) {
    const u = String(url);
    const r = (open as (...a: unknown[]) => void).call(this, method, url, ...rest);
    if (!own(u)) {
      let trace: string | undefined;
      if (traced(u)) {
        try {
          // XHR headers cannot be read back: only the session header is added.
          linkHeaders(() => null, (k, v) => this.setRequestHeader(k, v));
        } catch {
          // not opened, or a header the browser refuses
        }
      }
      const start = at();
      let aborted: unknown;
      this.addEventListener("abort", () => (aborted = { name: "AbortError" }));
      this.addEventListener("loadend", () => {
        if (this.status >= 500 || this.status === 0) failed(method, u, this.status, trace, start, aborted);
      });
    }
    return r;
  } as typeof XMLHttpRequest.prototype.open;
}

/** Send `event` the first time its fingerprint `key` is seen in the
 * session; afterwards only count it (#703). `props` go on the repeat event
 * too, `own` only on the first. */
function once(event: string, key: string, props: Props, own: Props = {}): void {
  if (!cfg || consent === "denied") return;
  touch();
  if (repeats.first(event, key, state.sid, props)) track(event, { ...props, ...own });
}

/** Should this request carry the session header? Same origin, or one the
 * app listed in `traceOrigins`, and only with consent (#593). */
function traced(rawUrl: string): boolean {
  if (!cfg || consent !== "granted") return false;
  try {
    const o = new URL(rawUrl, location.href).origin;
    return o === location.origin || (cfg.traceOrigins ?? []).some((t) => t.replace(/\/$/, "") === o);
  } catch {
    return false;
  }
}

/** Add the `x-openlens-session` header (none in cookieless mode, which
 * has no session id of its own) and return the trace id of the app's own
 * W3C `traceparent`, if it set one. OpenLens reads trace context and never
 * writes it: a `traceparent` of ours would decide the sampling of the
 * app's OpenTelemetry, and `baggage` is forwarded to other services (#601). */
function linkHeaders(get: (k: string) => string | null, set: (k: string, v: string) => void): string | undefined {
  if (!cfg?.cookieless && !get("x-openlens-session")) set("x-openlens-session", state.sid);
  const m = /^[0-9a-f]{2}-([0-9a-f]{32})-[0-9a-f]{16}-[0-9a-f]{2}$/.exec((get("traceparent") ?? "").trim());
  const id = m?.[1];
  return id && !/^0+$/.test(id) ? id : undefined;
}

/** A landing on another host of the project passed its anonymous id
 * (`_ol`, #710, D-112): adopt it when this visitor has no history here,
 * never in cookieless mode or without consent, then take the parameter
 * out of the address bar (before the router hooks are installed). */
function arrive(): void {
  let got: ReturnType<typeof takeAnon>;
  try {
    got = takeAnon(location.href);
  } catch {
    return;
  }
  if (!got) return;
  if (got.id && consent !== "denied" && !cfg?.cookieless && mayAdopt(state)) {
    state.anon = got.id;
    save();
  }
  try {
    history.replaceState(history.state, "", got.clean);
  } catch {
    // a sandboxed frame: the parameter stays visible, nothing else changes
  }
}

/** An anonymous visitor follows a link to a sister host (#710, D-112):
 * the link carries the anonymous id for this one navigation and gets its
 * own address back right after. Left click, Enter and middle click. */
function linkOut(e: Event): void {
  if (!cfg || cfg.cookieless || consent !== "granted" || sisterHosts.length === 0) return;
  const a = e.composedPath().find((x): x is HTMLAnchorElement => x instanceof HTMLAnchorElement && x.hasAttribute("href"));
  if (!a) return;
  refresh();
  if (state.uid) return;
  const orig = a.getAttribute("href") ?? "";
  const next = withAnon(a.href, location.href, state.anon, sisterHosts);
  if (!next) return;
  a.href = next;
  setTimeout(() => a.setAttribute("href", orig), 0);
}

/** Start OpenLens. Safe to call once; later calls are ignored. */
export function init(config: Config): void {
  if (cfg || typeof window === "undefined") return;
  if (!config.host || !config.key) return;
  const gpc = (navigator as Navigator & { globalPrivacyControl?: boolean }).globalPrivacyControl === true;
  if (navigator.doNotTrack === "1" || gpc || config.consent === "denied") consent = "denied";
  else consent = config.consent ?? "granted";
  cfg = { ...config, release: config.release || detectRelease() };
  try {
    build = buildFingerprint(pageAssets(), location.origin, config.host);
  } catch {
    build = undefined;
  }
  origFetch = window.fetch?.bind(window);
  state = load();
  try {
    activeFlags = JSON.parse(store().getItem(`${storageKey()}_flags`) || "[]") as string[];
    activeVariants = JSON.parse(store().getItem(`${storageKey()}_variants`) || "{}") as Record<string, string>;
    replayRate = validRate(Number(store().getItem(`${storageKey()}_rate`) ?? NaN));
    sampleRate = validRate(Number(store().getItem(`${storageKey()}_srate`) ?? NaN));
  } catch {
    activeFlags = [];
    activeVariants = {};
  }
  if (isBot()) consent = "denied";
  arrive();
  if (consent === "denied") return;
  if (!config.cookieless) {
    document.addEventListener("click", linkOut, true);
    document.addEventListener("auxclick", linkOut, true);
  }
  loadFlags();
  // A prerendered page (speculation rules) is not a visit until it is shown.
  const doc = document as Document & { prerendering?: boolean };
  if (config.autocapture !== false) {
    if (doc.prerendering) document.addEventListener("prerenderingchange", autocapture, { once: true });
    else autocapture();
  }
  resendParked();
  if (config.replay !== false && !config.cookieless && consent === "granted") startReplay();
  timer = setInterval(() => flush(), 5000);
  addEventListener("visibilitychange", () =>
    document.visibilityState === "hidden" ? flush(true) : unloadBudget.reset(),
  );
  addEventListener("pagehide", () => flush(true));
  addEventListener("pageshow", () => unloadBudget.reset());
}

/** Load the replay recorder once the page is idle (it is a separate, larger bundle). */
function startReplay(): void {
  if (!cfg || window.__openlensReplay) return;
  const c = cfg;
  window.__openlensReplay = {
    host: c.host,
    key: c.key,
    ids: () => ({ sid: state.sid, uid: state.uid ?? state.anon }),
    allowed: () => consent === "granted",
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
      return d?.on;
    },
  };
  const load = () => script(c.host, "/r.js");
  const idle = (window as { requestIdleCallback?: (f: () => void) => void }).requestIdleCallback;
  if (document.readyState === "complete") (idle ?? setTimeout)(load);
  else addEventListener("load", () => (idle ?? setTimeout)(load));
}

/** Stop timers (tests, single-page teardown). */
export function shutdown(): void {
  if (timer) clearInterval(timer);
  flush(true);
}

export default { init, identify, track, feature, feedback, search, isEnabled, variant, reset, flush, setConsent, shutdown };
