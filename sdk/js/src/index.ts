/**
 * OpenLens browser SDK.
 *
 * One call (`init`) and everything a PM needs is captured: page views,
 * clicks, form submits and SPA routes, sessions, errors, Web Vitals, failed
 * requests, plus environment and release. `identify` adds the user's role.
 * No cookies. Input values are never captured.
 */

import { buildFingerprint, detectEnvironment, detectRelease, fnv, pageAssets } from "./env";
import { type At, authorLabel, failFacts, netFacts, personal, resourcePath, selector, unnamed } from "./attribution";
import { trackVitals } from "./vitals";
import type { Bridge } from "./replay";
import { Rage } from "./rage";
import { Repeats, errorKey, withoutQueries } from "./repeats";
import { type Decision, type Draw, decide, drawEvents, sample, validRate } from "./sampling";
import { type Sender, type Store, UnloadBudget, park, takeParked } from "./unload";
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

/** How much is measured of the person in front of the page (D-295). */
export type Mode = "anonymous" | "detailed";

export interface Config {
  /** `"detailed"` (the default): everything the other options allow.
   * `"anonymous"`: nothing is stored on the device (as with `cookieless`),
   * no session is recorded, and `identify` only says that somebody is
   * signed in, never who. `setMode` changes it at any time. */
  mode?: Mode;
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
  /** The name that the pages show beside the id. Only when you pass it;
   * never an email address. Sent on `$identify` only. */
  display_name?: string;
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
  /** In the anonymous mode: somebody is signed in. */
  user?: boolean;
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
/** The events to send, each already written as JSON. */
let queue: string[] = [];
/** What the visitor answered, or how `init` starts; unset before both. */
let consent: Config["consent"];
/** The last `identify` whose event has not left, for a visitor who accepts
 * later: in memory only. */
let who: [string, Dimensions] | undefined;
/** Stopped by another tab. 1: it emptied the browser, and the SDK that
 * writes there again starts this one. 2: it said that the visitor refused,
 * and only their yes does. */
let paused = 0;
/** The mode the app asked for, kept for `init` when it comes first. */
let mode: Config["mode"];
/** The anonymous mode is on (D-295). */
let anonymous = false;
/** The other open tabs that use a mode: the anonymous one keeps nothing in
 * the browser, so there is no `storage` event to tell them. */
let tabs: BroadcastChannel | undefined;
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
/** Surveys closed in this page (kept in the browser too, when it may be). */
const asked = new Set<string>();
/** A page view was sent: `$pageview` surveys are checked again once
 * `/flags` answers (#1131). */
let sawPage = false;

function uuid(): string {
  // Only in a secure context.
  if (crypto.randomUUID as unknown) return crypto.randomUUID();
  const hex = (from = 0) => fnv("" + Math.random()).slice(from);
  return `${hex()}-${hex(4)}-4${hex(5)}-a${hex(5)}-${hex()}${hex(4)}`;
}

/** In cookieless mode the server derives the anonymous visitor and the
 * session from a daily rotating hash: the SDK sends this placeholder. */
const COOKIELESS = "$cookieless";

/** Nothing is kept on the device: the `cookieless` option, or the anonymous
 * mode. */
const bare = () => anonymous || cfg!.cookieless;

function storageKey(): string {
  return `openlens_${cfg!.key}`;
}

/** What the browser keeps for the SDK under `name`, as it was given to
 * [`keep`]; null when there is none, storage is blocked, or in cookieless
 * mode (#273). */
function kept<T>(name: string): T | null {
  try {
    return bare() ? null : (JSON.parse(localStorage.getItem(storageKey() + name)!) as T);
  } catch {
    return null;
  }
}

/** Keep `value` in the browser under `name`; in memory only when storage is
 * blocked or full, in cookieless mode, and until the visitor accepts. */
function keep(name: string, value: unknown): void {
  try {
    deviceStore()!.setItem(storageKey() + name, JSON.stringify(value));
  } catch {
    // No storage, or a full one: keep going in memory.
  }
}

/** What a no took out of the browser: in the page's memory only. */
const removed: Record<string, string> = {};

/** Everything the SDK kept leaves the browser (the state, the flags, the
 * surveys answered, the numbers of the replay chunks, what was parked for
 * the next visit), or comes `back` when the same page hears a yes: some
 * apps say no on every page until they have read the visitor's answer. */
function move(back?: boolean): void {
  try {
    const from: Record<string, string> = back ? removed : localStorage;
    const to = back ? (deviceStore() as unknown as typeof removed) : removed;
    for (const k of Object.keys(from)) {
      if (k.startsWith(storageKey()) || /^openlens_(unsent$|rseq_)/.test(k)) {
        // What another tab kept since then is newer.
        to[k] = to[k] || from[k]!;
        delete from[k];
      }
    }
  } catch {
    // Storage blocked or full.
  }
}

/** A visitor nobody knows yet. */
function fresh(): State {
  const id = () => (bare() ? COOKIELESS : uuid());
  return { anon: id(), dims: {}, sid: id(), last: 0 };
}

/** Pick up what another tab of the same app saved (login, logout, the
 * current session), so tabs share one visitor and one session: the whole
 * state, or a user who logged out there would come back here. An older one
 * is what a full storage could not replace: this tab keeps its own. */
function refresh(): void {
  if (consent === "granted") load();
}

function load(s = kept<State>("")): void {
  if (s && s.dims && s.last >= state.last) state = s;
}

/** The page's route. Hash routers (`#/notes`, `#!/notes`) count as paths. */
function route(): string {
  const hash = /^#!?(\/[^?#]*)/.exec(location.hash);
  return hash ? location.pathname.replace(/\/$/, "") + hash[1] : location.pathname;
}

/** Never captured, whatever the app says: a browser that asks not to be
 * tracked (Do Not Track, Global Privacy Control), and the crawlers and
 * monitoring robots that run JavaScript. */
function refuses(): boolean {
  const n = navigator as Navigator & { globalPrivacyControl?: boolean };
  return (
    n.doNotTrack === "1" ||
    n.globalPrivacyControl === true ||
    /bot\b|crawler|spider|slurp|facebookexternalhit|lighthouse|pingdom|uptime|prerender/i.test(n.userAgent)
  );
}

function save(): void {
  keep("", state);
}

/** New session after 30 min of inactivity or when the UTC day changes. */
function touchSession(now: number): void {
  const dayChanged = new Date(now).toISOString().slice(0, 10) !== new Date(state.last).toISOString().slice(0, 10);
  if (!state.last || now - state.last > SESSION_GAP || dayChanged) state.sid = fresh().sid;
  state.last = now;
}

/** Query parameters kept in a page URL: campaign tags only. Reset tokens,
 * magic links and e-mail addresses travel in query strings: never sent. Of a
 * click id, only that there was one when nothing is kept on the device. */
function cleanUrl(href: string): string {
  const [base, query] = href.split("#")[0]!.split("?") as [string, string?];
  const kept = (query || "").split("&").filter((kv) => /^(utm_|(ref|gclid)(=|$))/i.test(kv)).map((kv) => (bare() ? kv.replace(/^gclid=.*/i, "gclid=1") : kv));
  return kept.length ? `${base}?${kept.join("&")}` : base;
}

/** The traits the board slices by, on every event. */
const DIMS = ["role", "account", "plan"] as const;

function base(): Props {
  const p: Props = {
    $current_url: cleanUrl(location.href),
    $pathname: route(),
    $environment: cfg!.environment || detectEnvironment(location.hostname),
    $lib: "web",
    $lib_version: VERSION,
  };
  if (cfg!.release) p.$release = cfg!.release;
  if (build) p.$build = build;
  for (const k of DIMS) if (state.dims[k]) p["$" + k] = state.dims[k];
  if (state.dims.internal && !anonymous) p.$internal = true;
  // An automated browser says so (WebDriver); the server decides (D-233).
  if (navigator.webdriver) p.$agent = "unknown";
  if (activeFlags.length) p.$flags = activeFlags.join(",");
  const vs = Object.entries(activeVariants);
  if (vs.length) p.$variants = vs.map(([k, v]) => `${k}=${v}`).join(",");
  return p;
}

/** Refresh the state from other tabs and extend the session. */
function touch(at = Date.now()): void {
  refresh();
  touchSession(at);
  save();
}

/** The last click, key or scroll in this page, in ms. */
let input = 0;

/** When someone last used the app, as far as this tab knows. */
const used = () => Math.max(input, state.last);

/** Nobody is there any more: what the page does on its own is no session. */
const idle = () => Date.now() - used() > SESSION_GAP;

/** `props` without what JSON cannot write (a BigInt, an object that holds
 * itself, a getter that throws): one bad property costs neither its event
 * nor the others of the batch. */
function writable(props?: Props): Props {
  const out: Props = {};
  props = props || {};
  for (const k of Object.keys(props)) {
    try {
      JSON.stringify(props[k]);
      out[k] = props[k];
    } catch {
      // Left out.
    }
  }
  return out;
}

/** Queue an event of session `sid`, if it has one. */
function enqueue(event: string, sid: string | undefined, props: Props): void {
  queue.push(
    JSON.stringify({
      event,
      distinct_id: state.uid || state.anon,
      session_id: sid,
      uuid: uuid(),
      timestamp: new Date().toISOString(),
      properties: { ...base(), ...writable(props) },
    }),
  );
  queue.splice(0, queue.length - MAX_QUEUE);
}

/** Record an event. */
export function track(event: string, props?: Props): void {
  if (!cfg || consent === "denied") return;
  props = props || {};
  touch();
  // The daily budget of distribution-only events (#702): drawn once per
  // session, stored with it so every tab agrees.
  const d = drawEvents(state.es, state.sid, sampleRate, Math.random);
  if (d !== state.es) {
    state.es = d;
    save();
  }
  const sent = sample(event, props, d);
  if (sent) enqueue(event, state.sid, sent);
  after(event, props.$rage === true);
}

/** What follows an event: the flush of a full batch, the recorder, the
 * surveys. */
function after(event: string, rage?: boolean): void {
  if (queue.length >= 20) flush();
  // An error or a rage click: the recorder sends what it buffered and
  // records the rest of the session (#327).
  if (rage || (event === "$error" && !idle())) {
    state.rs = { sid: state.sid, on: true };
    save();
    wake();
  }
  if (event === "$pageview") sawPage = true;
  maybeSurvey(event);
  const m = window.__openlensMood;
  if (m && m.seen) m.seen(event);
}

/** Tell the recorder of a trigger, the rate or the visitor's answer. */
function wake(): void {
  const r = window.__openlensReplay;
  if (r && r.wake) r.wake();
}

/** Load one of OpenLens's lazy bundles (`/r.js`, `/s.js`, `/m.js`: the
 * server serves `/c.js` with their hashed URLs in their place). */
function script(file: string): void {
  const s = document.createElement("script");
  s.src = cfg!.host + file;
  s.async = true;
  document.head.appendChild(s);
}

/** The mood check (#1083, D-177): `/flags` lists the success events it may
 * follow while the project has it on. Its prompt (`/m.js`) loads only when
 * it may show: consent granted, not cookieless, not internal, and this
 * browser due (asked 30 days ago or more). */
function startMood(after: unknown): void {
  if (!cfg || !deviceStore() || state.dims.internal || !Array.isArray(after) || window.__openlensMood || !due(kept("_mood"), Date.now())) return;
  window.__openlensMood = {
    after: after.filter((e): e is string => typeof e === "string"),
    key: storageKey(),
    allowed: () => !!deviceStore() && !state.dims.internal,
    busy: () => surveyOpen,
    track,
    flush,
  };
  script("/m.js");
}

/** Show a micro-survey after its trigger event, once per user, never to
 * the team (#1131). */
function maybeSurvey(event: string): void {
  if (surveyOpen || (window.__openlensMood && window.__openlensMood.open) || consent !== "granted" || state.dims.internal) return;
  // Storage blocked, or a mode everybody may be in: once per user could not
  // be kept.
  if ((anonymous || !cfg!.cookieless) && !deviceStore()) return;
  const s = activeSurveys.find((x) => x.trigger === event && !asked.has(x.key) && !kept(`_survey_${x.key}`));
  if (!s) return;
  surveyOpen = true;
  const close = (props: Props) => {
    asked.add(s.key);
    keep(`_survey_${s.key}`, 1);
    surveyOpen = false;
    track("$survey", { $survey: s.key, ...props });
    flush();
  };
  const w = window as unknown as {
    __openlensSurvey?: { survey: SurveyDef; answer: (v: string | number) => void; dismiss: () => void };
    __openlensSurveyShow?: () => void;
  };
  w.__openlensSurvey = { survey: s, answer: (v) => close({ $answer: v }), dismiss: () => close({ $dismissed: true }) };
  setTimeout(() => {
    // The anonymous mode, or a no, may have come meanwhile.
    if (anonymous || consent !== "granted") surveyOpen = false;
    else if (w.__openlensSurveyShow) w.__openlensSurveyShow();
    else script("/s.js");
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
  track("$feature", { ...writable(props), $feature: key });
}

/** What the user says (#718): a free text (1,000 characters kept), optionally about a feature
 * key of the map and with a rating from 1 to 5. Never sampled; sent at once. */
export function feedback(text: string, opts: { feature?: string; rating?: number } = {}): void {
  track("$feedback", { $text: String(text).slice(0, 1000), $about: opts.feature, $rating: opts.rating });
  flush();
}

/** `/flags` requests so far: only the answer to the last one counts, an
 * earlier one may be another user's. */
let flagsAsked = 0;

/** Fetch the flags that are on for the current user. */
function loadFlags(): void {
  if (!origFetch || consent !== "granted") return;
  const q = new URLSearchParams({ key: cfg!.key, distinct_id: state.uid || state.anon });
  for (const k of DIMS) if (state.dims[k]) q.set(k, state.dims[k]!);
  for (const [k, v] of Object.entries(state.dims.properties || {}).slice(0, 20)) {
    if (v != null && v !== "") q.set(`p.${k.toLowerCase()}`, String(v).slice(0, 100));
  }
  const n = ++flagsAsked;
  origFetch(`${cfg!.host}/flags?${q}`)
    .then((r) => (r.ok ? r.json() : null))
    .then((j: { flags?: string[]; variants?: Record<string, string>; surveys?: SurveyDef[]; replay_rate?: unknown; sample_rate?: unknown; sister_hosts?: unknown; mood?: unknown } | null) => {
      if (!j || n !== flagsAsked) return;
      if (Array.isArray(j.surveys)) {
        activeSurveys = j.surveys;
        // The page view may have gone before the answer (#1131).
        if (sawPage) maybeSurvey("$pageview");
      }
      sisterHosts = validSisters(j.sister_hosts);
      startMood(j.mood);
      // A server without sampling (no `replay_rate`) records every session,
      // and without a budget (no `sample_rate`) every session sends all.
      keep("_rate", (replayRate = validRate(j.replay_rate, 1)));
      keep("_srate", (sampleRate = validRate(j.sample_rate, 1)));
      wake();
      if (j.flags) {
        keep("_flags", (activeFlags = j.flags));
        keep("_variants", (activeVariants = j.variants || {}));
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
  const t = new Date(v instanceof Date ? v : String(v));
  return isNaN(+t) ? undefined : t.toISOString();
}

/** Identify the logged-in user and the dimensions OpenLens slices by.
 * `$identify` is sent when it links an anonymous visitor, when the id or a
 * trait changed since the last one of this browser, and at most once a day
 * otherwise (#702, D-107): apps call this on every page load. In the
 * anonymous mode nothing of it is sent, only that somebody is signed in: it
 * stays in the page's memory, for a person who chooses the detailed one. */
export function identify(id: string, dims: Dimensions = {}): void {
  if (!cfg || !id) return;
  id = String(id);
  if (anonymous) {
    if (who && who[0] !== id) reset();
    // The same user's traits add up, as below.
    who = [id, { ...(who && who[1]), ...(writable(dims as Props) as Dimensions) }];
    sign(who[1].internal || state.dims.internal);
    return;
  }
  refresh();
  const anon = state.ih ? undefined : state.anon;
  // Another user takes over nothing of the one before: the same as a logout.
  if (state.uid && state.uid !== id) reset();
  if (consent === "denied") {
    who = [id, dims];
    return;
  }
  const { created_at, seats, display_name, ...traits } = writable(dims as Props) as Dimensions;
  state.uid = id;
  state.dims = { ...state.dims, ...traits };
  const created = createdAt(created_at);
  const h = fnv(id + JSON.stringify(state.dims) + (created || "") + (seats || "") + (display_name == null ? "" : "n" + display_name));
  const day = new Date().toISOString().slice(0, 10);
  const same = h === state.ih && day === state.iday;
  state.ih = h;
  state.iday = day;
  save();
  if (same) return;
  who = [id, dims];
  const props: Props = anon ? { $anon_distinct_id: anon } : {};
  if (created) props.$created_at = created;
  if (seats) props.$seats = seats;
  if (display_name != null) props.$display_name = display_name;
  track("$identify", props);
  loadFlags();
}

/** Anonymous mode: the events that follow are those of somebody signed in,
 * and say nothing else of them. Those still in the queue too: an app knows
 * who is there only after the page view, and it is the same person (D-322).
 * The team is not counted among the users (D-295): its events stay a
 * visitor's. */
function sign(internal?: boolean): void {
  state.user = true;
  state.dims = { internal };
  state.anon = COOKIELESS + (internal ? "" : "_user");
  // The first match is the event's own: its properties come after.
  queue = queue.map((e) => e.replace(`"distinct_id":"${COOKIELESS}"`, `"distinct_id":"${state.anon}"`));
}

/** Forget the user (call on logout). A no-op while nobody is identified, so
 * calling it on every logged-out page load does not mint a new visitor. */
export function reset(): void {
  // In the anonymous mode nothing in the browser tells the other tabs.
  if (leave() && anonymous) tell(undefined, "left");
}

/** The user logged out, here or in another tab. False if there was none. */
function leave(): boolean {
  who = undefined;
  if (!cfg || !(state.uid || state.user)) return false;
  // Nor is that user found again by a yes or by the detailed mode.
  for (const name of ["", "_flags", "_variants"]) delete removed[storageKey() + name];
  flush();
  state = { ...fresh(), last: Date.now() };
  save();
  // The flags and the surveys were that user's.
  keep("_flags", (activeFlags = []));
  keep("_variants", (activeVariants = {}));
  activeSurveys = [];
  loadFlags();
  return true;
}

/** Grant or withdraw consent at runtime. An answer given before `init` is
 * kept for it. Yes starts what waited for it; no also removes what the SDK
 * kept in the browser. */
export function setConsent(granted: boolean): void {
  answer(granted);
  tell(undefined, consent);
}

/** The visitor's answer, given here or in another tab. */
function answer(granted: boolean): void {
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
    // Its `$identify` was in the queue: a yes sends it again.
    if (who) state.ih = undefined;
    move();
  } else {
    if (before !== "granted") start();
    flush();
  }
  // The recorder stops and empties its buffer (#327), or starts afresh.
  wake();
}

/** Measure the person anonymously or in detail from now on (D-295), without
 * a reload; the other open tabs follow. Call it with the choice the app keeps
 * for the account. Do Not Track, Global Privacy Control and `setConsent` win
 * over it, and what was done anonymously is never linked to the person. */
export function setMode(to: Mode): void {
  mode = to;
  if (!cfg) return;
  listen();
  if ((to !== "detailed") === anonymous) return;
  change(!anonymous, true);
  tell(anonymous);
}

/** Change the mode while the page runs. `here`: the person chose it in this
 * page, which is seen again, in the new mode. */
function change(on: boolean, here?: boolean): void {
  turn(on, here);
  // What the last page could not send was seen in detail: dropped too.
  if (on) delete removed.openlens_unsent;
  if (consent !== "denied") start();
  wake();
}

/** The state of the new mode, and nothing of the other one's. */
function turn(on: boolean, here?: boolean): void {
  if (on) {
    refresh();
    // Its `$identify` goes with the queue: sent if the person comes back.
    if (who) state.ih = undefined;
    queue = [];
    // They were that user's.
    activeFlags = [];
    activeVariants = {};
    // It comes back with the detailed mode, if this page is still open then:
    // some apps read the choice after `init`, on every page.
    move();
    removed[storageKey()] = JSON.stringify(state);
  } else {
    // The app reads the choice just after `init`: this page counts once, in
    // detail. The pages seen before it, and what else was done, stay anonymous.
    if (here && lastPath) {
      let again = true;
      queue = queue
        .reverse()
        .filter((e) => {
          const { event, properties } = JSON.parse(e) as { event: string; properties: Props };
          const drop = again && /^\$(pageview|scroll|vital)$/.test(event) && properties.$pathname === route();
          if (event === "$pageview") again = false;
          return !drop;
        })
        .reverse();
    }
    flush();
  }
  anonymous = on;
  repeats.clear();
  activeSurveys = [];
  if (here) lastPath = "";
  const { uid, dims, last } = state;
  state = fresh();
  if (on) {
    state.last = last;
    if (uid) sign(dims.internal);
  } else load(JSON.parse(removed[storageKey()] || "null"));
}

/** What a tab tells the others of the person: their answer, or a logout. */
type Said = Config["consent"] | "left";

/** Follow the other open tabs that use a mode. */
function listen(): void {
  if (tabs) return;
  try {
    tabs = new BroadcastChannel(storageKey());
  } catch {
    // An older browser: a tab stops when another one empties the browser.
    return;
  }
  tabs.onmessage = (e) => {
    const [on, said, theirs, live, starts] = e.data as [boolean?, Said?, Record<string, string>?, boolean?, boolean?];
    if (said === "left") {
      if (anonymous) leave();
      return;
    }
    // Stopped by the change, which emptied the browser, and not by a no.
    const back = paused === 1 && live;
    if (on === !anonymous) {
      if (back) {
        paused = 0;
        consent = "granted";
      }
      // Nobody chose anything: what was done here in detail is still sent.
      if (starts && said !== "denied") flush();
      Object.assign(removed, theirs);
      // Who is there now is what that tab says, not what this one knew: a
      // logout there may be too recent, and the browser is empty by now.
      const { uid } = state;
      if (on) load(JSON.parse(removed[storageKey()] || "null"));
      if (!on || state.uid !== uid) who = undefined;
      change(on);
    }
    if (said === "denied") pause(2);
    else if (paused && (said || back)) answer(true);
  };
}

/** Tell the other open tabs the mode, if it was set, and what the visitor
 * `said`, if they did. With the mode goes who is there now, or what was taken
 * out of the browser: any of them may put it back, and the numbers of the
 * replay chunks go on. `live`: those that the change has stopped go on; how a
 * page `starts` is no yes for the others. */
function tell(on?: boolean, said?: Said, live = consent === "granted", starts?: boolean): void {
  if (tabs) tabs.postMessage([on, said, on ? removed : on === false && { [storageKey()]: JSON.stringify(state) }, live, starts]);
}

/** Another tab emptied the browser, or said no: nothing is captured, sent or
 * written back here either, until it says otherwise. */
function pause(why = 1): void {
  if (consent !== "granted" && !paused) return;
  consent = "denied";
  paused = Math.max(paused, why);
  wake();
}

/** Send queued events now. */
export function flush(beacon = false): void {
  if (!cfg || consent !== "granted") return;
  if (!anonymous) who = undefined;
  // The repeats counted since the last flush (#703), one event per
  // fingerprint, in the session of the first.
  for (const r of repeats.take()) enqueue(r.event, r.sid, r.props);
  if (!queue.length) return;
  const batch = queue;
  const nameless = anonymous;
  const body = `{"sent_at":"${new Date().toISOString()}","batch":[${batch}]}`;
  queue = [];
  const url = `${cfg.host}/capture?key=${encodeURIComponent(cfg.key)}`;
  // The page is going away: send within the unload budget, or park it
  // for the next visit (#433).
  if (beacon) {
    unloadBudget.send(unloadSender(), url, body);
    return;
  }
  // Offline or server unavailable: keep the events for the next flush (same
  // uuids), so a network blip loses nothing. Not what was seen in detail once
  // the mode is anonymous.
  const retry = () => {
    if (consent === "granted" && (nameless || !anonymous)) queue = batch.concat(queue).slice(-MAX_QUEUE);
  };
  post(url, body, body.length < 60000, retry);
}

let origFetch: typeof fetch | undefined;

/** POST `body`; `failed` when the server is away or asks to come back.
 * text/plain keeps it a "simple" request: no CORS preflight. */
function post(url: string, body: string, keepalive: boolean, failed: () => unknown): void {
  if (origFetch)
    origFetch(url, { method: "POST", body, keepalive, headers: { "content-type": "text/plain" } }).then(
      (r) => (r.status >= 500 || r.status === 429) && failed(),
      failed,
    );
}

/** What a leaving page may still send, shared with the replay bundle (#433). */
const unloadBudget = new UnloadBudget();

/** localStorage, when the SDK may write to the device at all: not in
 * cookieless or anonymous mode, not without consent. */
function deviceStore(): Store | undefined {
  try {
    return bare() || consent !== "granted" ? undefined : localStorage;
  } catch {
    return undefined;
  }
}

function unloadSender(): Sender {
  const beacon = navigator.sendBeacon
    ? (url: string, body: string) => navigator.sendBeacon(url, new Blob([body], { type: "text/plain" }))
    : undefined;
  return {
    beacon,
    keepalive: (url, body) => post(url, body, true, () => undefined),
    store: deviceStore(),
    now: Date.now,
  };
}

/** Send what the last visit could not, before anything else. */
function resendParked(): void {
  const s = deviceStore();
  if (!s) return;
  for (const p of takeParked(s, Date.now())) {
    if (!p.url.startsWith(`${cfg!.host}/`)) continue;
    post(p.url, p.body, false, () => deviceStore() && park(s, p));
  }
}

// Deepest scroll on the current page, as % of what scrolls.
let maxScroll = 0;

/** Where the page is scrolled now, in %: the window, or in an app with a
 * fixed layout the part under the middle of the window. `whole` when
 * nothing scrolls. */
function depth(whole: number): number {
  const page = document.scrollingElement || document.documentElement;
  // Not every page can be asked (jsdom, where apps run their tests).
  let el = page.scrollHeight > innerHeight || !(document.elementFromPoint as unknown) ? null : document.elementFromPoint(innerWidth / 2, innerHeight / 2);
  while (el && !(el.scrollHeight > el.clientHeight && /auto|scroll/.test(getComputedStyle(el).overflowY))) el = el.parentElement;
  el = el || page;
  const h = el.scrollHeight - el.clientHeight;
  return h > 0 ? Math.min(100, Math.round((el.scrollTop / h) * 100)) : whole;
}

/** The depth reached, asked while the page is still shown: one that never
 * scrolled was seen whole if nothing in it scrolls. */
const reached = () => Math.max(maxScroll, depth(maxScroll ? 0 : 100));

function reportScroll(deepest = reached()): void {
  if (lastPath) track("$scroll", { $depth: deepest, $pathname: lastPath });
  maxScroll = 0;
}

/** The route is another one: `left` is how far the page before was read. */
function pageview(left?: number): void {
  const path = route();
  if (path === lastPath || consent === "denied") return;
  reportScroll(left);
  const first = !lastPath;
  lastPath = path;
  // The first view of a page load also says the language and screen width
  // (#225; the server adds country, device, browser and OS, never the IP).
  track(
    "$pageview",
    first
      ? { $referrer: document.referrer.split("/", 3).join("/") || undefined, ...utm(), $lang: navigator.language, $sw: screen.width }
      : {},
  );
}

/** Campaign parameters of the landing URL (#226): `utm_*` and the common
 * click ids, as `$utm_source`... (values cut to 100 characters). Of an
 * `fbclid` or a `msclkid`, only that there was one. */
function utm(): Record<string, string> {
  const out: Record<string, string> = {};
  new URLSearchParams(location.search).forEach((v, k) => {
    if (/^(utm_(source|medium|campaign|term|content)|gclid|fbclid|msclkid)$/.test(k)) out["$" + k] = /^(fb|ms)/.test(k) ? "1" : v.slice(0, 100);
  });
  if (bare() && out.$gclid) out.$gclid = "1";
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

/** Is one of these elements marked `data-openlens-<mark>`? */
const marked = (up: Element[], mark: string) => up.some((x) => x.hasAttribute(`data-openlens-${mark}`));

function describe(el: Element, path?: EventTarget[]): Props {
  const up = lineage(el, path);
  const p: Props = { $tag: el.tagName.toLowerCase() };
  const f = up.find((x) => x.hasAttribute("data-feature"));
  if (f) p.$feature = f.getAttribute("data-feature");
  if (marked(up, "help")) p.$help = true;
  const id = el.getAttribute("id");
  if (id) p.$id = id;
  // What people write or choose may be in there: never read as a label.
  const typed = up.some((x) => x.matches(TYPED)) || el.matches("input,form") || el.querySelector(TYPED);
  // Text under data-openlens-mask is private (e.g. decrypted user content): never sent.
  const masked = marked(up, "mask");
  const text = (el.textContent || "").replace(/\s+/g, " ").trim().slice(0, 60);
  // Under data-feature the text is the app's own label; elsewhere it may
  // be data shown to the user, kept only when it names nobody.
  if (!typed && !masked && text && (f || !personal(text))) p.$text = text;
  // The authors' own label (aria-label, title) names the element even
  // under a bare data-openlens-mask; mask="all" drops it too (D-158).
  const label = authorLabel(up);
  if (label) p.$label = label;
  // No accessible name: where it is, never what it holds (D-233).
  if (!typed && unnamed(el, text + label)) p.$unnamed = selector(el);
  // Where a link leads in the web: a mail or phone link names a person.
  const href = (!typed && !masked && el.getAttribute("href")) || "";
  const to = href.split(/[?#]/)[0]!.slice(0, 200);
  if (to && resourcePath(href, "http://a").includes("/")) p.$href = to;
  return p;
}

const gone = () => document.visibilityState === "hidden";

/** Hear `type` before the page does; never stops or delays it. */
const on = (type: string, f: (e: Event) => void) => addEventListener(type, f, { capture: true, passive: true });

/** What holds text a person typed, or the choices of a list. */
const TYPED = "textarea,select,[contenteditable]";

const CLICKABLE = "a,button,[role=button],input[type=submit],input[type=button],summary,label,[data-feature],[data-openlens-help]";
const rage = new Rage<Element>();

/** From the attributes: `form.id` is the field named `id` when there is one. */
const formName = (form: Element) => form.getAttribute("name") || form.getAttribute("id") || undefined;

function autocapture(): void {
  pageview();
  for (const m of ["pushState", "replaceState"] as const) {
    const orig = history[m];
    history[m] = function (this: History, ...args: Parameters<History["pushState"]>) {
      const r = orig.apply(this, args);
      if (lastPath && route() !== lastPath) {
        // Before the app draws the next page.
        const left = reached();
        setTimeout(() => pageview(left), 0);
      }
      return r;
    };
  }
  for (const type of ["popstate", "hashchange"]) on(type, () => pageview());
  // Back/forward cache: the page is shown again without loading.
  addEventListener("pageshow", (e) => {
    if (e.persisted) {
      // A no since then was not heard here.
      if (deviceStore() && !kept("")) pause();
      lastPath = "";
      pageview();
    }
  });
  const seen = () => (input = Date.now());
  for (const type of ["pointerdown", "keydown", "wheel"]) on(type, seen);
  on("scroll", () => (maxScroll = Math.max(maxScroll, depth(0))));
  let hides = 0;
  on("visibilitychange", () => {
    if (!gone()) return;
    hides++;
    reportScroll();
  });

  on(
    "click",
    (e) => {
      // The composed path reaches inside open shadow roots, where e.target
      // is only the component's host element.
      const path = e.composedPath();
      const target = path.find((x): x is Element => x instanceof Element && x.matches(CLICKABLE));
      if (!target || marked(lineage(target, path), "ignore")) return;
      // A double-click is one gesture: rage needs 3 of them (#998).
      const raged = rage.hit(target, Date.now());
      // Position for heatmaps: x as a share of the viewport width (layouts
      // reflow with width), y in page pixels.
      const pos = e instanceof MouseEvent && innerWidth > 0
        ? { $x: Math.round((e.clientX / innerWidth) * 1000) / 1000, $y: Math.round(e.pageY), $vw: innerWidth }
        : {};
      track("$click", { ...describe(target, path), ...pos, ...(raged ? { $rage: true } : {}) });
    },
  );
  const onSubmit = (e: Event) => {
    const form = e.target instanceof HTMLFormElement ? e.target : null;
    if (!form || marked(lineage(form), "ignore")) return;
    track("$submit", { ...describe(form), $form: formName(form) });
  };
  on("submit", onSubmit);
  // Form fields (#232): one `$field` event when a field is left, with the
  // time spent in it and whether it changed. The value never leaves the
  // page; passwords and ignored or masked fields send nothing.
  const fields = new WeakMap<Element, { t: number; v: string }>();
  const fieldOf = (e: Event) => {
    const el = e.composedPath()[0] as HTMLInputElement;
    if (!(el instanceof Element && el.matches("input,textarea,select"))) return null;
    if (/^(password|hidden|submit|button|reset|image|file)$/.test(el.type)) return null;
    const form = el.form;
    const up = lineage(el);
    return !form || marked(up, "ignore") || marked(up, "mask") ? null : { el, form };
  };
  on(
    "focusin",
    (e) => {
      const f = fieldOf(e);
      if (f) fields.set(f.el, { t: Date.now(), v: f.el.value });
    },
  );
  on(
    "focusout",
    (e) => {
      const f = fieldOf(e);
      const start = f && fields.get(f.el);
      if (!f || !start) return;
      fields.delete(f.el);
      const [label] = f.el.labels || [];
      const name = (f.el.getAttribute("name") || f.el.id || f.el.getAttribute("aria-label") || (label && !label.querySelector(TYPED) && label.textContent!.trim()) || f.el.type).slice(0, 60);
      track("$field", {
        $form: formName(f.form),
        $field: name,
        $ms: Math.min(Date.now() - start.t, 3_600_000),
        $changed: f.el.value !== start.v,
      });
    },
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
  on("focusin", watch);
  on("pointerdown", watch);

  // Errors: one per session and fingerprint, then a count (#703).
  const report = (kind: string, message: string, stack?: string, source?: string) =>
    once("$error", errorKey(kind, message, stack), {
      $kind: kind,
      $message: withoutQueries(message.slice(0, 500)),
      $stack: stack && withoutQueries(stack.slice(0, 4000)),
      $source: source && withoutQueries(source),
    });
  addEventListener("error", (e) => {
    if (e instanceof ErrorEvent) report("error", e.message || "error", e.error && e.error.stack, `${e.filename}:${e.lineno}:${e.colno}`);
  });
  addEventListener("unhandledrejection", (e) => {
    const r = e.reason;
    report("unhandledrejection", r instanceof Error ? r.message : String(r), r instanceof Error ? r.stack : undefined);
  });

  // About the page that was loaded, wherever the visitor is when they go.
  const loaded = lastPath;
  trackVitals((name, value, rating, facts) => track("$vital", { ...facts, $name: name, $value: value, $rating: rating, $pathname: loaded }));

  // Failed requests: path and status only, never bodies. Our own calls are
  // skipped. How they failed (#958): time to failure, hidden page, aborted,
  // the network as the browser says it.
  const own = (u: string) => u.startsWith(cfg!.host);
  const at = (): At => ({ t: Date.now(), h: hides, hidden: gone() });
  const failed = (method: string, rawUrl: string, status: number, trace: string | undefined, start: At, err?: unknown) => {
    const { $ms, ...how } = failFacts(start, at(), err);
    const props = { $method: method.toUpperCase(), $path: resourcePath(rawUrl, location.href, 300) || rawUrl.slice(0, 300), $status: status, ...how };
    // One per session, method, path, status and interruption, then a count
    // (#703). The repeats carry no trace id: they are not one request.
    const key = `${props.$method} ${props.$path} ${status}${how.$hidden || how.$aborted ? " i" : ""}`;
    once("$request_failed", key, props, { trace_id: trace, $ms, ...netFacts(navigator as Navigator & { connection?: object }) });
  };
  if (origFetch) {
    const f = origFetch;
    window.fetch = function (input: RequestInfo | URL, init?: RequestInit) {
      let url = "";
      let method = "GET";
      let trace: string | undefined;
      let ours = true;
      try {
        // A request, of this page or of a frame, else an address, as the
        // browser reads it.
        const r = input as Partial<Request>;
        url = r.url || String(input);
        method = (init && init.method) || r.method || method;
        ours = own(url);
        if (!ours && traced(url)) {
          const h = new Headers((init && init.headers) || r.headers);
          trace = linkHeaders(h);
          init = { ...init, headers: h };
        }
      } catch {
        // leave the request as the app wrote it
      }
      const start = at();
      const p = f.call(window, input, init);
      if (!ours) {
        p.then(
          (r) => r.status >= 500 && failed(method, url, r.status, trace, start),
          (e) => failed(method, url, 0, trace, start, e),
        );
      }
      return p;
    } as typeof fetch;
  }
  // An object can be opened again for each request: it is heard once, for
  // the request it was last opened for.
  const ends = new WeakMap<XMLHttpRequest, (err: unknown) => void>();
  const open = XMLHttpRequest.prototype.open;
  XMLHttpRequest.prototype.open = function (this: XMLHttpRequest, method: string, url: string | URL, ...rest: unknown[]) {
    const u = String(url);
    const r = (open as (...a: unknown[]) => void).call(this, method, url, ...rest);
    if (!own(u)) {
      let trace: string | undefined;
      if (traced(u)) {
        try {
          // XHR headers cannot be read back: only the session header is added.
          linkHeaders({ get: () => null, set: (k, v) => this.setRequestHeader(k, v) });
        } catch {
          // not opened, or a header the browser refuses
        }
      }
      const start = at();
      if (!ends.has(this)) {
        let err: unknown;
        this.addEventListener("abort", () => (err = { name: "AbortError" }));
        this.addEventListener("loadend", () => {
          ends.get(this)!(err);
          err = undefined;
        });
      }
      ends.set(this, (err) => {
        // Opened again by the app's own `load` handler: it has no status yet.
        if (this.readyState > 3 && (this.status >= 500 || !this.status)) failed(method, u, this.status, trace, start, err);
      });
    }
    return r;
  } as typeof XMLHttpRequest.prototype.open;
}

/** Send `event` the first time its fingerprint `key` is seen in the
 * session; afterwards only count it (#703). `props` go on the repeat event
 * too, `own` only on the first. */
function once(event: string, key: string, props: Props, own: Props = {}): void {
  if (consent === "denied") return;
  refresh();
  // A page fails without anyone there (a dashboard that polls all night):
  // that never extends a session past the last click, key, scroll or event.
  const sid = idle() ? undefined : (touch(used()), state.sid);
  if (!repeats.first(event, key, sid, props)) return;
  enqueue(event, sid, { ...props, ...own });
  after(event);
}

/** Should this request carry our header? Same origin, or one the app listed
 * in `traceOrigins`, and only with consent (#593): in the anonymous mode it
 * names nobody and asks for less, so it waits for no answer. */
function traced(rawUrl: string): boolean {
  if (consent !== "granted" && !anonymous) return false;
  try {
    const o = new URL(rawUrl, location.href).origin;
    return o === location.origin || (cfg!.traceOrigins || []).some((t) => t.replace(/\/$/, "") === o);
  } catch {
    return false;
  }
}

/** Add the `x-openlens-session` header (none in cookieless mode, which
 * has no session id of its own, nor in a tab nobody uses) and return the trace id of the app's own
 * W3C `traceparent`, if it set one. In the anonymous mode the header says so
 * instead, and the server SDK then reports an error without its user
 * (D-331). OpenLens reads trace context and never
 * writes it: a `traceparent` of ours would decide the sampling of the
 * app's OpenTelemetry, and `baggage` is forwarded to other services (#601). */
function linkHeaders(h: Pick<Headers, "get" | "set">): string | undefined {
  const says = anonymous ? "$anonymous" : !bare() && !idle() && state.sid;
  if (says && !h.get("x-openlens-session")) h.set("x-openlens-session", says);
  const m = /^[0-9a-f]{2}-([0-9a-f]{32})-[0-9a-f]{16}-[0-9a-f]{2}$/.exec((h.get("traceparent") || "").trim());
  return m && !/^0+$/.test(m[1]!) ? m[1] : undefined;
}

/** A landing on another host of the project passed its anonymous id
 * (`_ol`, #710, D-112): adopt it when this visitor has no history here,
 * never in cookieless mode or without consent, then take the parameter
 * out of the address bar (before the router hooks are installed). */
function arrive(): void {
  const got = takeAnon(location.href);
  if (!got) return;
  if (got.id && consent !== "denied" && !bare() && mayAdopt(state)) {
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
 * own address back right after. Left click, Enter and middle click. The
 * placeholder of cookieless mode is no id, so nothing is added there. */
function linkOut(e: Event): void {
  const a = e.composedPath().find((x): x is HTMLAnchorElement => x instanceof HTMLAnchorElement);
  if (!a || consent !== "granted") return;
  refresh();
  if (state.uid) return;
  const orig = a.getAttribute("href")!;
  const next = withAnon(a.href, location.href, state.anon, sisterHosts);
  if (!next) return;
  a.href = next;
  setTimeout(() => a.setAttribute("href", orig), 0);
}

/** Start OpenLens. Safe to call once; later calls are ignored. */
export function init(config: Config): void {
  if (cfg || typeof window === "undefined") return;
  if (!config.host || !config.key) return;
  cfg = { ...config, host: config.host.replace(/\/$/, ""), release: config.release || detectRelease() };
  // The visitor's answer wins over how the app starts; a no wins over all.
  const said = consent;
  const refused = said === "denied";
  consent = refused || config.consent === "denied" || refuses() ? "denied" : consent || config.consent || "granted";
  try {
    build = buildFingerprint(pageAssets(), location.origin, config.host);
  } catch {
    build = undefined;
  }
  origFetch = window.fetch && window.fetch.bind(window);
  state = fresh();
  load();
  activeFlags = kept("_flags") || [];
  activeVariants = kept("_variants") || {};
  replayRate = validRate(kept("_rate"));
  sampleRate = validRate(kept("_srate"));
  if (refused) move();
  mode = mode ?? config.mode;
  if (mode != null) {
    listen();
    // Whatever is not the one word that allows more.
    const nameless = mode !== "detailed";
    if (nameless) turn(true);
    // It stopped the others only if there was something to take away.
    tell(nameless || undefined, said === consent ? said : undefined, consent !== "denied" && state.last > 0, true);
  }
  arrive();
  if (consent === "denied") return;
  start();
}

/** Capture: at `init`, or once a visitor who had refused accepts. What is
 * kept in the browser or asked of the server waits for a yes. */
function start(): void {
  // First: the page view below asks which surveys were answered.
  refresh();
  move(true);
  // The anonymous mode took them out of the memory as well.
  activeFlags = kept("_flags") || activeFlags;
  activeVariants = kept("_variants") || activeVariants;
  save();
  const auto = cfg!.autocapture !== false;
  if (!timer) {
    on("click", linkOut);
    on("auxclick", linkOut);
    // A prerendered page (speculation rules) is not a visit until it is shown.
    const doc = document as Document & { prerendering?: boolean };
    if (auto) {
      if (doc.prerendering) document.addEventListener("prerenderingchange", autocapture, { once: true });
      else autocapture();
    }
    timer = setInterval(() => flush(), 5000);
    addEventListener("visibilitychange", () => (gone() ? flush(true) : unloadBudget.reset()));
    addEventListener("pagehide", () => flush(true));
    addEventListener("pageshow", () => unloadBudget.reset());
    // Only a no removes the state: a logout stores another one, and an app
    // that clears the whole storage names no key.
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
  if (cfg!.replay !== false && !bare()) startReplay();
}

/** Load the replay recorder once the page is idle (it is a separate, larger bundle). */
function startReplay(): void {
  if (window.__openlensReplay) return;
  const c = cfg!;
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
    },
  };
  const recorder = () => script("/r.js");
  const later = () => ((window as { requestIdleCallback?: (f: () => void) => void }).requestIdleCallback || setTimeout)(recorder);
  if (document.readyState === "complete") later();
  else addEventListener("load", later);
}

/** Stop timers (tests, single-page teardown). */
export function shutdown(): void {
  if (timer) clearInterval(timer);
  if (tabs) tabs.close();
  tabs = undefined;
  flush(true);
}

export default { init, identify, track, feature, feedback, search, isEnabled, variant, reset, flush, setConsent, setMode, shutdown };
