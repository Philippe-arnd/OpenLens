// OpenLens server SDK for Node (>= 18): a thin client over the HTTP API.
// Events are queued and sent in batches (every `flushInterval` ms or
// `flushAt` events). Errors never throw into the app: they go to `onError`,
// except those of `forget()`.

// Node 18 has no global `crypto` in modules.
import { randomUUID } from "node:crypto";
import { monitorEventLoopDelay } from "node:perf_hooks";
import diagnostics from "node:diagnostics_channel";
import { AsyncLocalStorage, AsyncResource } from "node:async_hooks";
import { MAX_BATCH, MAX_BODY, encodeEvent } from "./batch.js";
import { Labels, isLabel } from "./labels.js";
import { contentType, followRouters, routeOf, safeCall, unawaited } from "./routes.js";
import { TraceFilters } from "./seen.js";

/** @typedef {{ role?: string, account?: string, plan?: string }} Dimensions */

/** Data-store kinds measured per route (#772): `db.system.name` values of
 * the OpenTelemetry semantic conventions, plus `http` for outgoing calls.
 * One adapter per driver adds its kind here and in the server. */
export const STORE_KINDS = ["postgresql", "http"];
/** Marks a `pg` pool or client already wrapped by `instrumentPg`. */
const PG_WRAPPED = Symbol("openlens.pg");

/** Distinct id of server events tied to no user: left out of user counts (#593). */
export const SERVER_ID = "$server";
/** Default length of one stats window (#593, decision 1): one event per
 * (method, route, status code) per window, never one per request. The
 * server may advertise a finer one (#628, D-091). */
export const STATS_WINDOW_MS = 10 * 60 * 1000;
/** The response header in which the server advertises the stats window, seconds (#628). */
export const STATS_WINDOW_HEADER = "x-openlens-stats-window";
/** Stats windows the server may advertise and `statsWindowSeconds` may set, seconds. */
const STATS_WINDOWS_S = [60, 300, 600];
/** Explicit bounds (seconds) of the `http.server.request.duration` histogram:
 * OpenTelemetry's defaults for it (#601). One more bucket holds the rest. */
export const BOUNDS_S = [0.005, 0.01, 0.025, 0.05, 0.075, 0.1, 0.25, 0.5, 0.75, 1, 2.5, 5, 7.5, 10];
/** The header that carries the OpenLens session id: ours, so no tracing
 * instrumentation forwards it to other services (#601). */
export const SESSION_HEADER = "x-openlens-session";
/** What that header says when the browser SDK measures the person anonymously
 * (D-331): no session, and nobody to name. */
const ANONYMOUS = "$anonymous";
/** Length of one runtime-health window (#726, D-110): `$runtime_stats` every
 * 10 minutes whatever the stats window, so an idle app sends 144 a day. */
export const RUNTIME_WINDOW_MS = 10 * 60 * 1000;
/** Health-check route templates never counted as route stats (#726, D-110):
 * compared without case and without a trailing slash; `/health/*` is any
 * route under `/health/`. The server also drops the project's own uptime
 * health path. */
export const HEALTH_ROUTES = [
  "/health",
  "/healthz",
  "/health/*",
  "/api/health",
  "/api/healthz",
  "/livez",
  "/readyz",
  "/ready",
  "/live",
  "/ping",
  "/status",
];
/** User agents of uptime monitors and load-balancer probes whose requests
 * are not route stats (#861): OpenLens's own uptime probe first. Compared
 * by prefix, without case. Only read, never stored or sent; a `$error` on
 * such a request is still captured. */
export const MONITOR_AGENTS = [
  "OpenLens uptime probe",
  "Uptime-Kuma/",
  "kube-probe/",
  "UptimeRobot/",
  "Better Uptime",
  "ELB-HealthChecker/",
  "GoogleHC/",
  "Pingdom",
  "StatusCake",
  "Coolify",
];
/** Distinct (method, route, status code) keys kept per window: a bound on memory. */
const MAX_STATS_KEYS = 500;
/** Events kept while the server is away: past it, the oldest go. */
const MAX_AWAY = 5000;
/** Events and bytes that may wait at all, in a burst: a bound on memory. */
const MAX_QUEUE = 50_000;
const MAX_QUEUE_BYTES = 32_000_000;
/** How long `forget()` sends the same call again, and how long it waits for
 * one answer: OpenLens answers within 2 minutes. */
const FORGET_MS = 300_000;
const FORGET_ANSWER_MS = 130_000;
/** Same error message sent at most this many times per minute. */
const MAX_SAME_ERROR = 5;
/** The clients that may have something to send when the process has nothing
 * else to do: a script that ends without `shutdown()`. The timer does not
 * keep a process alive, so it would end with events waiting. */
const OPEN = new Set();
/** Each request sent then makes Node ask again whether it can end. An app that
 * captures an event each time would go on for ever: a client answers this
 * many times, the first for what waits and the next for what came meanwhile. */
const MAX_ENDS = 3;
process.on("beforeExit", () => {
  for (const ol of OPEN) if (++ol.ends <= MAX_ENDS) void ol.finish();
});
/** Sampling resolution of the event-loop delay histogram, ms (#610): every
 * sample includes it, so it is taken off what is sent (#862). */
const LOOP_RESOLUTION_MS = 20;
/** Largest event-loop delay sent, seconds: a bound, not a measure. */
const MAX_LOOP_DELAY_S = 3600;
/** Whether a client already sent this process's start (#610): once per process. */
let processStartSent = false;
/** Distinct external hosts kept per window by `captureOutgoing()` (#608):
 * calls to any other host count under `_OTHER`. */
export const MAX_CLIENT_HOSTS = 50;
/** Distinct (method, host, status, error) keys kept per window: a bound on memory. */
const MAX_CLIENT_KEYS = 500;
/** Node's documented diagnostics channels for outgoing HTTP requests (#608):
 * `http`/`https` client requests, and undici's, which the global `fetch` uses. */
const CLIENT_CHANNELS = {
  httpStart: "http.client.request.start",
  httpResponse: "http.client.response.finish",
  httpError: "http.client.request.error",
  undiciCreate: "undici:request:create",
  undiciHeaders: "undici:request:headers",
  undiciError: "undici:request:error",
};

/** Variables hosts set to the deployed commit, in order of preference (#495). */
const COMMIT_VARS = [
  "SOURCE_COMMIT",
  "GITHUB_SHA",
  "VERCEL_GIT_COMMIT_SHA",
  "CF_PAGES_COMMIT_SHA",
  "RENDER_GIT_COMMIT",
  "HEROKU_SLUG_COMMIT",
];

/**
 * The release the host exposes: the deployed commit (shortened to 12
 * characters when it is a full hash), else the package version npm or a
 * script runner sets. `undefined` when the host says nothing.
 * @param {Record<string, string | undefined>} env
 * @returns {string | undefined}
 */
export function detectRelease(env) {
  for (const name of COMMIT_VARS) {
    const v = (env[name] || "").trim();
    if (v) return /^[0-9a-f]{13,64}$/i.test(v) ? v.slice(0, 12).toLowerCase() : v.slice(0, 200);
  }
  const version = (env.npm_package_version || "").trim();
  return version ? version.slice(0, 200) : undefined;
}

/** What a token is made of: anything else in a header is an error. */
const TOKEN = /^[!-~]+$/;

/**
 * What `forget()` throws: OpenLens did not say that the person is erased.
 * `status` is its answer, 0 without one; `retryable`: the same call may work
 * later. Its text has neither the person's id nor the token.
 */
export class ForgetError extends Error {
  constructor(message, status = 0, retryable = false) {
    super(`OpenLens: forget() ${message}`);
    this.name = "ForgetError";
    this.status = status;
    this.retryable = retryable;
  }
}

export class OpenLens {
  /** For `forget()` only. Private: not in what `console.log` shows. */
  #eraseToken;
  /** For `subscription()` only. Private, too. */
  #token;

  /**
   * @param {{ host: string, key: string, release?: string, environment?: string,
   *   flushAt?: number, flushInterval?: number, timeout?: number, onError?: (e: unknown) => void,
   *   fetch?: typeof fetch, statsWindowSeconds?: number,
   *   token?: string, eraseToken?: string, project?: string }} opts
   */
  constructor(opts) {
    if (!opts || !opts.host || !opts.key) throw new Error("OpenLens: host and key are required");
    this.host = opts.host.replace(/\/$/, "");
    this.key = opts.key;
    // An API token with the `write` scope on this project, for
    // `subscription()` only (#1102): a secret, unlike the key.
    this.#token = String(opts.token ?? "").trim();
    this.#eraseToken = String(opts.eraseToken ?? "").trim();
    this.project = opts.project ?? "default";
    // An explicit release wins; else what the host exposes (#495).
    this.release = opts.release || detectRelease(process.env);
    this.environment = opts.environment ?? process.env.NODE_ENV ?? "production";
    this.flushAt = opts.flushAt ?? 50;
    // Nothing the app's handler does stops the SDK: an error of its own, or
    // a call to flush() (`reporting`), which would fail and report again.
    // Without a handler an error is silent, unless it is `loud`: no event
    // arrives until the settings change, and nobody would know (D-319).
    const { onError } = opts;
    this.reporting = false;
    this.onError = (e, loud = false) => {
      const before = this.reporting;
      this.reporting = true;
      try {
        if (onError) unawaited(onError(e));
        else if (loud) console.warn(e.message);
      } catch {
        // the app's own handler failed
      } finally {
        this.reporting = before;
      }
    };
    // Every call gives up after `timeout` ms: a server that does not answer
    // must not hold what the app awaits.
    // A redirect is followed for a question only: of a POST, it makes a GET
    // without the events, which any page answers.
    const send = opts.fetch ?? globalThis.fetch;
    this.timeout = opts.timeout ?? 5000;
    this.fetch = (url, init, timeout = this.timeout) =>
      send(url, { ...init, redirect: init?.method ? "manual" : "follow", signal: AbortSignal.timeout(timeout) });
    // The stats window (#628, D-091): an explicit `statsWindowSeconds`
    // (60, 300 or 600) wins; else the one the server advertises; else 10 minutes.
    this.statsWindowOverride = windowMs(opts.statsWindowSeconds);
    this.statsWindowMs = this.statsWindowOverride ?? STATS_WINDOW_MS;
    /** Each event as JSON. @type {string[]} */
    this.queue = [];
    this.bytes = 0;
    // Events the full queue lost since the last report.
    this.dropped = 0;
    /** The requests being sent, one at a time. @type {Promise<void> | undefined} */
    this.sending = undefined;
    // The last request failed and its events are queued again: the timer
    // tries again, a full queue does not.
    this.failing = false;
    // What `onError` was told of an answer that is not OpenLens's: a mistake
    // of the settings is said once, until OpenLens answers.
    this.misled = undefined;
    // When `shutdown()` stops starting requests (ms).
    this.deadline = Infinity;
    /** @type {Map<string, any>} */
    this.stats = new Map();
    // The points of requests with a label (#1239), apart: when they are too
    // many, a request counts without its label, never not at all.
    /** @type {Map<string, any>} */
    this.labelled = new Map();
    this.labels = new Labels();
    this.badLabel = false;
    /** @type {Map<string, any>} */
    this.clientStats = new Map();
    // The trace ids received per 10-minute window (#959, D-157).
    this.traceFilters = new TraceFilters();
    this.seenErrors = new Map();
    this.reported = new WeakSet();
    this.seenMinute = 0;
    // The request each data-store call belongs to (#772): opened by
    // `express()`, read by `instrumentPg` and the outgoing-call listeners.
    this.requests = new AsyncLocalStorage();
    this.timer = setInterval(() => {
      this.collect(false);
      void this.send();
    }, opts.flushInterval ?? 5000);
    this.timer.unref?.();
    this.ends = 0;
    OPEN.add(this);
  }

  /** Record an event for a user. */
  capture(distinctId, event, properties = {}) {
    if (!distinctId || !event) return;
    this.push(event, distinctId, properties);
  }

  /** Mark a use of a feature (a task start), as `openlens.feature()` does in the browser. */
  feature(distinctId, key, properties = {}) {
    this.capture(distinctId, "$feature", { ...properties, $feature: key });
  }

  /**
   * What became of one answer of an AI feature: shown, accepted, edited,
   * rejected, retried or abandoned. Never the prompt nor the answer: only
   * the labels named here are sent. `id` is your own id of the answer (its
   * outcomes count once); `sessionId` comes from `req.openlens`.
   * @param {{ promptVersion?: string, model?: string, id?: string, sessionId?: string }} opts
   */
  aiOutcome(distinctId, feature, outcome, opts) {
    if (!distinctId) return;
    const { promptVersion, model, id, sessionId } = opts ?? {};
    const labels = { $about: feature, $outcome: outcome, $prompt_version: promptVersion, $model: model, $interaction: id };
    this.push("$ai_outcome", distinctId, labels, /^[A-Za-z0-9_-]{1,100}$/.test(sessionId || "") ? sessionId : undefined);
  }

  /** Set the user's role (and account, plan): what OpenLens slices every KPI by. */
  identify(distinctId, dims) {
    dims ??= {};
    const p = {};
    if (dims.role) p.$role = dims.role;
    if (dims.account) p.$account = dims.account;
    if (dims.plan) p.$plan = dims.plan;
    // When the account was created (RFC 3339 or a Date): its signup (#707).
    if (dims.created_at) {
      const t = dims.created_at instanceof Date ? dims.created_at : new Date(String(dims.created_at));
      if (!isNaN(t.getTime())) p.$created_at = t.toISOString();
    }
    // The seats the account pays (#1103).
    if (Number.isInteger(dims.seats) && dims.seats >= 0) p.$seats = dims.seats;
    // The name that the pages show instead of the id, only when it is given.
    if (typeof dims.display_name === "string") p.$display_name = dims.display_name;
    this.capture(distinctId, "$identify", p);
  }

  /** Is a flag on for this user? Resolves to false on any error.
   * `dims`: { role, account, plan, properties: { seats: 12, … } } for rules. */
  async isEnabled(flag, distinctId, dims) {
    dims ??= {};
    try {
      const q = new URLSearchParams({ key: this.key, distinct_id: String(distinctId) });
      if (dims.role) q.set("role", dims.role);
      if (dims.account) q.set("account", dims.account);
      if (dims.plan) q.set("plan", dims.plan);
      for (const [k, v] of Object.entries(dims.properties || {}).slice(0, 20)) {
        if (v !== undefined && v !== null && v !== "") q.set(`p.${k.toLowerCase()}`, String(v));
      }
      // Built apart: the error of a wrong `host` quotes the URL it was given.
      const url = new URL(`${this.host}/flags`);
      url.search = q.toString();
      const r = await this.fetch(url.href);
      if (!r.ok) throw new Error(`OpenLens: flags returned ${r.status}`);
      const j = await r.json();
      return Array.isArray(j.flags) && j.flags.includes(flag);
    } catch (e) {
      this.onError(e);
      return false;
    }
  }

  /**
   * Report a server exception. It is sent as `$error` with `$kind: "server"`,
   * so it is grouped and compared per release like a browser error.
   * `ctx` comes from `req.openlens` (the middleware) or is given by hand.
   * With `anonymous`, the error names nobody: `distinctId` is not sent.
   * @param {unknown} err
   * @param {{ distinctId?: string, sessionId?: string, traceId?: string, anonymous?: boolean,
   *   route?: string, method?: string, properties?: Record<string, unknown> }} [ctx]
   */
  captureException(err, ctx) {
    ctx ??= {};
    try {
      if (err && typeof err === "object") {
        if (this.reported.has(err)) return;
        this.reported.add(err);
      }
      const e = err instanceof Error ? err : new Error(typeof err === "string" ? err : safeString(err));
      const message = `${e.name || "Error"}: ${e.message || ""}`.slice(0, 500);
      if (!this.allowError(message)) return;
      const stack = typeof e.stack === "string" ? e.stack.slice(0, 4000) : undefined;
      const props = { ...(ctx.properties || {}), $kind: "server", $message: message };
      if (stack) props.$stack = stack;
      const source = appFrame(stack);
      if (source) props.$source = source;
      // OpenTelemetry semantic-convention names next to OpenLens's own (#601).
      props["exception.type"] = (e.name || "Error").slice(0, 200);
      if (ctx.route) props["http.route"] = String(ctx.route).slice(0, 300);
      if (ctx.method) props["http.request.method"] = String(ctx.method).toUpperCase().slice(0, 10);
      if (ctx.traceId) props.trace_id = ctx.traceId;
      this.push("$error", (!ctx.anonymous && ctx.distinctId) || SERVER_ID, props, ctx.sessionId);
    } catch (e) {
      this.onError(e);
    }
  }

  /** Report uncaught exceptions and unhandled rejections, then let the
   * process fail as it would have. Opt-in. A crash exits at once, so its
   * event is sent only if the flush wins the race (best effort); a
   * rejection is flushed before the process fails. */
  captureUncaught() {
    process.on("uncaughtExceptionMonitor", (err) => {
      this.captureException(err);
      void this.flush();
    });
    process.on("unhandledRejection", (reason) => {
      this.captureException(reason);
      void this.flush().finally(() => {
        // Node's default for an unhandled rejection (since v15) is to crash.
        if (process.listenerCount("unhandledRejection") === 1) {
          setImmediate(() => {
            throw reason instanceof Error ? reason : new Error(safeString(reason));
          });
        }
      });
    });
  }

  /**
   * Count one request in its route's stats (any framework). `route` is the
   * route template (`/api/entries/:id`), never the raw URL. Health checks
   * ({@link HEALTH_ROUTES}) are not counted. `traceId` and
   * `sessionId` describe the request if it becomes an exemplar (#607): the
   * slowest of its key's window, or the first answered 5xx. An exemplar
   * keeps the session, never the user (D-089). `userAgent`, when given,
   * only says whether the request is a monitor's probe
   * ({@link MONITOR_AGENTS}), which is not counted; it is never kept.
   * `label` splits the route's numbers (`"token"`, `"mcp:list_tasks"`, see
   * `express({ label })`).
   * @param {{ method: string, route: string, status: number, ms: number,
   *   traceId?: string, sessionId?: string, userAgent?: string, label?: string }} r
   */
  recordRequest(r) {
    this.countRequest(r, true);
  }

  /** @private {@link recordRequest}; `note`: put its trace id in the
   * window's trace filter now (`express()` noted it on arrival). */
  countRequest(r, note) {
    try {
      if (!r || !r.route) return;
      // Health checks are not route stats (#726, D-110).
      if (isHealthRoute(r.route)) return;
      // Nor are uptime monitors' probes, whatever their path (#861).
      if (isMonitorAgent(r.userAgent)) return;
      const now = Date.now();
      // Received: its trace id goes in the window's trace filter (#959),
      // whatever happens to its stats below.
      if (note) this.traceFilters.note(r.traceId, now);
      const len = this.statsWindowMs;
      const start = windowStart(now, len);
      const method = String(r.method || "GET").toUpperCase().slice(0, 10);
      const route = String(r.route).slice(0, 300);
      const raw = Math.trunc(Number(r.status) || 0);
      const status = raw >= 100 && raw < 600 ? raw : 0;
      let key = `${start} ${len} ${method} ${route} ${status}`;
      let stats = this.stats;
      let label = this.labelOf(r.label, `${start} ${len}`);
      if (label !== undefined) {
        const own = `${key} ${label}`;
        if (this.labelled.has(own) || this.labelled.size < MAX_STATS_KEYS) [stats, key] = [this.labelled, own];
        else label = undefined;
      }
      let s = stats.get(key);
      const secs = Math.max(0, Number(r.ms) || 0) / 1000;
      if (!s) {
        if (stats.size >= MAX_STATS_KEYS) return;
        s = { start, len, method, route, status, label, count: 0, sum: 0, min: secs, max: 0, buckets: new Array(BOUNDS_S.length + 1).fill(0) };
        stats.set(key, s);
      }
      s.count += 1;
      s.sum += secs;
      if (secs < s.min) s.min = secs;
      if (secs > s.max) s.max = secs;
      let i = BOUNDS_S.findIndex((b) => secs <= b);
      if (i < 0) i = BOUNDS_S.length;
      s.buckets[i] += 1;
      // Data-store time of this request (#772), per kind.
      const used = storesOf(r.stores);
      for (const [kind, u] of Object.entries(used)) {
        s.stores ??= {};
        const a = (s.stores[kind] ??= { calls: 0, callsMax: 0, time: 0, wait: 0 });
        a.calls += u.calls;
        a.callsMax = Math.max(a.callsMax, u.calls);
        a.time += u.time;
        a.wait += u.wait;
      }
      // Exemplars (#607): the slowest request and, for 5xx, the first; two
      // small objects per key at most, built only when kept.
      const slower = !s.slowest || secs > s.slowest.value;
      const first = status >= 500 && !s.first;
      if (slower || first) {
        const ex = exemplar(r, secs, now, used);
        if (slower) s.slowest = ex;
        if (first) s.first = ex;
      }
    } catch (e) {
      this.onError(e);
    }
  }

  /**
   * Express (4 and 5) middleware: route stats for every request, and
   * `req.openlens` = { traceId, sessionId, anonymous }: the trace id of the
   * incoming W3C `traceparent` (read, never written) and the session the
   * browser SDK sends in `x-openlens-session`, or that the person is
   * measured anonymously. Mount it first; mount
   * `expressErrors()` last. `opts.route(req)` may name a request that no
   * route template covers (static files, a middleware that answered), as
   * `"/assets/*"`; it is not called when a template exists. Otherwise a
   * GET or HEAD that no route answered with a 2xx or 3xx and a
   * `Content-Type` (or a 304), as `express.static` does, is `(static)`;
   * anything else is `(unmatched)` (#861). A request that the client or the
   * proxy gave up on counts too, with the time it had taken and, when
   * nothing was answered yet, the status 0; only an event stream
   * (`text/event-stream`), which always ends that way, does not.
   * `opts.label(req, res)` splits the numbers of each route (#1239), by who
   * calls or by what is called behind one address: `"token"`, `"web"`,
   * `"mcp:list_tasks"`. It is read when the response ends. Never a user's id
   * nor free text: past 50 labels a window, or when it is not 1 to 64 letters,
   * digits and `-_.:/`, it is `(other)`.
   */
  express(opts = {}) {
    // Runtime health comes with the middleware (#610).
    this.captureRuntime();
    return (req, res, next) => {
      const t0 = process.hrtime.bigint();
      try {
        req.openlens = requestContext(req.headers || {});
      } catch {
        req.openlens = {};
      }
      // Received now (#959, D-157): noted on arrival, so a request that
      // hangs or never finishes still counts as seen. Monitors' probes
      // are not app requests.
      try {
        if (!isMonitorAgent((req.headers || {})["user-agent"])) this.traceFilters.note(req.openlens.traceId, Date.now());
      } catch (e) {
        this.onError(e);
      }
      // The signed-in user, when the app says how to read it (read when
      // the error happens: auth runs later). No user id travels in a header,
      // and a page load carries none: `opts.user` itself must name nobody who
      // is measured anonymously.
      if (typeof opts.user === "function") req.openlens.user = () => safeCall(opts.user, req);
      // The request's data-store calls (#772), filled by `instrumentPg` and
      // the outgoing-call listeners while the request runs.
      const stores = Object.create(null);
      try {
        followRouters(req);
      } catch (e) {
        this.onError(e);
      }
      let counted = false;
      const count = (status) => {
        if (counted) return;
        counted = true;
        try {
          const ms = Number(process.hrtime.bigint() - t0) / 1e6;
          const ctx = req.openlens || {};
          this.countRequest({
            method: req.method,
            route: routeOf(req, opts.route, res),
            status,
            ms,
            traceId: ctx.traceId,
            sessionId: ctx.sessionId,
            userAgent: (req.headers || {})["user-agent"],
            label: typeof opts.label === "function" ? safeCall(opts.label, req, res) : undefined,
            stores,
          }, false);
        } catch (e) {
          this.onError(e);
        }
      };
      res.on("finish", () => count(res.statusCode));
      // The connection closed first: the client or the proxy gave up.
      res.on("close", () => {
        if (!res.headersSent) count(0);
        // The type is not always readable: then what the client asked for.
        else if (!/^text\/event-stream/i.test(contentType(res) || (req.headers || {}).accept)) count(res.statusCode);
      });
      this.requests.run(stores, next);
    };
  }

  /** @private The label of a request as it counts in `window`, if it has one.
   * `onError` is told once of one that cannot be kept, never what it is. */
  labelOf(label, window) {
    if (label === undefined || label === null || label === "") return undefined;
    const text = String(label);
    if (!this.badLabel && !isLabel(text)) {
      this.badLabel = true;
      this.onError(new Error("OpenLens: a request's label counts as (other): it must be 1 to 64 letters, digits and -_.:/ without an id"));
    }
    return this.labels.in(window, text);
  }

  /**
   * Data-store time per route (#772): counts the queries of `pool` (a `pg`
   * Pool) made while an `express()` request runs, their time, and the time
   * spent waiting for a free connection, under kind `postgresql`. Wraps
   * `pool.connect` and the clients it hands out (`pool.query` goes through
   * them), for this pool only; calling it again does nothing. Queries made
   * outside a request (scripts, migrations, timers) are not counted. Only
   * measures: arguments and results pass through unchanged; if its own
   * bookkeeping fails, it reports once to `onError` and stops measuring.
   * @param {any} pool
   */
  instrumentPg(pool) {
    try {
      if (!pool || typeof pool.connect !== "function" || pool[PG_WRAPPED]) return;
      const requests = this.requests;
      const state = { broken: false };
      const fail = (e) => {
        if (state.broken) return;
        state.broken = true;
        this.onError(e);
      };
      const current = () => {
        if (state.broken) return undefined;
        try {
          return requests.getStore();
        } catch (e) {
          fail(e);
          return undefined;
        }
      };
      const wrapClient = (client) => {
        try {
          if (!client || typeof client.query !== "function" || client[PG_WRAPPED]) return;
          const query = client.query;
          Object.defineProperty(client, PG_WRAPPED, { value: true });
          client.query = function wrappedQuery(...args) {
            const stores = current();
            if (!stores) return query.apply(this, args);
            const t0 = process.hrtime.bigint();
            let counted = false;
            const done = () => {
              if (counted) return;
              counted = true;
              try {
                addStoreUse(stores, "postgresql", Number(process.hrtime.bigint() - t0) / 1e9, 0);
              } catch (e) {
                fail(e);
              }
            };
            try {
              const last = args.length - 1;
              if (last >= 0 && typeof args[last] === "function") {
                const cb = args[last];
                args[last] = function queryDone(...res) {
                  done();
                  return cb.apply(this, res);
                };
              } else if (args[0] && typeof args[0] === "object" && typeof args[0].callback === "function") {
                const cfg = args[0];
                const cb = cfg.callback;
                cfg.callback = function queryDone(...res) {
                  done();
                  return cb.apply(this, res);
                };
              }
            } catch (e) {
              fail(e);
            }
            const out = query.apply(this, args);
            try {
              if (out && typeof out.then === "function") out.then(done, done);
              else if (out && typeof out.once === "function") {
                out.once("end", done);
                out.once("error", done);
              }
            } catch (e) {
              fail(e);
            }
            return out;
          };
        } catch (e) {
          fail(e);
        }
      };
      const connect = pool.connect;
      Object.defineProperty(pool, PG_WRAPPED, { value: true });
      pool.connect = function wrappedConnect(cb) {
        const stores = current();
        const t0 = process.hrtime.bigint();
        const got = (client) => {
          wrapClient(client);
          if (!stores) return;
          try {
            addStoreUse(stores, "postgresql", 0, Number(process.hrtime.bigint() - t0) / 1e9);
          } catch (e) {
            fail(e);
          }
        };
        if (typeof cb === "function") {
          // The pool may hand the client over later, from another
          // request's release: keep the caller's context (#772).
          const resume = stores ? AsyncResource.bind(cb) : cb;
          return connect.call(this, function connected(err, client, release) {
            if (!err) got(client);
            return resume.call(this, err, client, release);
          });
        }
        const p = connect.call(this);
        if (!p || typeof p.then !== "function") return p;
        return p.then((client) => {
          got(client);
          return client;
        });
      };
    } catch (e) {
      this.onError(e);
    }
  }

  /** Express error handler: reports the error with its route and request
   * context, then hands it on (`next(err)`). Mount it after the routes. */
  expressErrors() {
    return (err, req, _res, next) => {
      const ctx = req.openlens || {};
      const user = ctx.user ? ctx.user() : undefined;
      this.captureException(err, { ...ctx, distinctId: user, route: routeOf(req), method: req.method });
      next(err);
    };
  }

  /**
   * Outgoing calls (#608): per external host, the duration and outcome of
   * the app's HTTP calls (global `fetch` and `http`/`https`), read from
   * Node's diagnostics channels; one `$client_stats` per (method, host,
   * status) per stats window, with OpenTelemetry's
   * `http.client.request.duration` histogram. Only the host is kept, never
   * the path, the query or credentials. Calls to the OpenLens host are not
   * counted. Opt-in; calling it again does nothing; `shutdown()` stops it.
   * Does nothing where Node has no diagnostics channels.
   */
  captureOutgoing() {
    if (this.outgoing) return;
    try {
      if (!diagnostics || typeof diagnostics.channel !== "function") return;
      let own = "";
      try {
        own = new URL(this.host).hostname.toLowerCase();
      } catch {
        own = "";
      }
      const started = new WeakMap();
      // A call starts in the code that makes it, so in its request's
      // context (#772); it may end elsewhere, so the request is kept.
      const begin = (request) => {
        if (request && typeof request === "object") {
          started.set(request, { t0: process.hrtime.bigint(), stores: this.requests.getStore() });
        }
      };
      const end = (request, method, host, status, error) => {
        if (!request || typeof request !== "object") return;
        const st = started.get(request);
        if (st === undefined) return;
        started.delete(request);
        const h = clientHost(host);
        if (!h || h === own) return;
        const ms = Number(process.hrtime.bigint() - st.t0) / 1e6;
        this.recordCall({ method, host: h, status, error, ms });
        if (st.stores) addStoreUse(st.stores, "http", ms / 1000, 0);
      };
      const undiciHost = (request) => {
        try {
          return new URL(String(request.origin)).hostname;
        } catch {
          return undefined;
        }
      };
      /** @type {[string, (m: any) => void][]} */
      const handlers = [
        [CLIENT_CHANNELS.httpStart, (m) => begin(m && m.request)],
        [
          CLIENT_CHANNELS.httpResponse,
          (m) => m && m.request && end(m.request, m.request.method, m.request.host, m.response && m.response.statusCode),
        ],
        [
          CLIENT_CHANNELS.httpError,
          (m) => m && m.request && end(m.request, m.request.method, m.request.host, 0, errorType(m.error)),
        ],
        [CLIENT_CHANNELS.undiciCreate, (m) => begin(m && m.request)],
        [
          CLIENT_CHANNELS.undiciHeaders,
          (m) => m && m.request && end(m.request, m.request.method, undiciHost(m.request), m.response && m.response.statusCode),
        ],
        [
          CLIENT_CHANNELS.undiciError,
          (m) => m && m.request && end(m.request, m.request.method, undiciHost(m.request), 0, errorType(m.error)),
        ],
      ];
      const subscribed = [];
      for (const [name, fn] of handlers) {
        const safe = (message) => {
          try {
            fn(message);
          } catch (e) {
            this.onError(e);
          }
        };
        try {
          // The module's `subscribe()` (Node >= 18.7) keeps the channel
          // alive; on older Node the channel object is kept here.
          const ch = diagnostics.channel(name);
          if (typeof diagnostics.subscribe === "function") diagnostics.subscribe(name, safe);
          else ch.subscribe(safe);
          subscribed.push([name, safe, ch]);
        } catch (e) {
          this.onError(e);
        }
      }
      this.outgoing = subscribed;
    } catch (e) {
      this.onError(e);
    }
  }

  /** @private Count one outgoing call in its host's stats. */
  recordCall(c) {
    try {
      const len = this.statsWindowMs;
      const start = windowStart(Date.now(), len);
      const method = clientMethod(c.method);
      const raw = Math.trunc(Number(c.status) || 0);
      const status = raw >= 100 && raw < 600 ? raw : 0;
      const error = status === 0 ? c.error || "_OTHER" : "";
      // A bound on hosts per window: the rest count together.
      if (!this.clientHosts || this.clientHosts.start !== start || this.clientHosts.len !== len) {
        this.clientHosts = { start, len, hosts: new Set() };
      }
      const seen = this.clientHosts.hosts;
      let host = c.host;
      if (!seen.has(host)) {
        if (seen.size >= MAX_CLIENT_HOSTS) host = "_OTHER";
        else seen.add(host);
      }
      const key = `${start} ${len} ${method} ${host} ${status} ${error}`;
      let s = this.clientStats.get(key);
      const secs = Math.max(0, Number(c.ms) || 0) / 1000;
      if (!s) {
        if (this.clientStats.size >= MAX_CLIENT_KEYS) return;
        s = { start, len, method, host, status, error, count: 0, sum: 0, min: secs, max: 0, buckets: new Array(BOUNDS_S.length + 1).fill(0) };
        this.clientStats.set(key, s);
      }
      addSample(s, secs);
    } catch (e) {
      this.onError(e);
    }
  }

  /** @private Turn the outgoing calls of closed windows (all of them when `all`) into events. */
  drainClientStats(all) {
    const now = Date.now();
    for (const [key, s] of this.clientStats) {
      if (!all && !this.closed(s, now)) continue;
      this.clientStats.delete(key);
      // One data point of OpenTelemetry's `http.client.request.duration`.
      const props = {
        $metric: "http.client.request.duration",
        $unit: "s",
        "http.request.method": s.method,
        "server.address": s.host,
        "http.response.status_code": s.status,
        count: s.count,
        sum: round6(s.sum),
        min: round6(s.min),
        max: round6(s.max),
        bucket_counts: s.buckets,
        $window_s: s.len / 1000,
      };
      if (s.error) props["error.type"] = s.error;
      this.push("$client_stats", SERVER_ID, props, undefined, new Date(s.start));
    }
  }

  /**
   * Runtime health (#610): event-loop delay, memory and process starts.
   * At once, one `$runtime_stats` with `process.start: true` (sent by the
   * next flush, so a process that crash-loops is still counted); then, every
   * 10 minutes whatever the stats window (#726, D-110), one `$runtime_stats`
   * with the event-loop delay p50 and p99 (seconds) and the largest RSS and
   * heap used (bytes) of those 10 minutes, sampled on each flush. On with `express()`; call it for other
   * frameworks. Calling it again does nothing.
   */
  captureRuntime() {
    if (this.runtime) return;
    try {
      let loop;
      try {
        loop = monitorEventLoopDelay({ resolution: LOOP_RESOLUTION_MS });
        loop.enable();
      } catch {
        loop = undefined;
      }
      const len = RUNTIME_WINDOW_MS;
      this.runtime = { start: windowStart(Date.now(), len), len, loop, rss: 0, heap: 0 };
      this.sampleRuntime();
      if (!processStartSent) {
        processStartSent = true;
        this.push("$runtime_stats", SERVER_ID, { "process.start": true, ...memoryProps(this.runtime) });
      }
    } catch (e) {
      this.onError(e);
    }
  }

  /** @private Keep the window's largest RSS and heap used. */
  sampleRuntime() {
    const r = this.runtime;
    if (!r) return;
    try {
      const m = process.memoryUsage();
      if (m.rss > r.rss) r.rss = m.rss;
      if (m.heapUsed > r.heap) r.heap = m.heapUsed;
    } catch (e) {
      this.onError(e);
    }
  }

  /** @private Turn the runtime of a closed window (the open one too when `all`) into an event. */
  drainRuntime(all) {
    const r = this.runtime;
    if (!r) return;
    const now = Date.now();
    // Its own 10-minute window (#726): the stats window does not close it.
    if (!all && r.start + r.len > now) return;
    // OpenTelemetry runtime metric names (#610): `nodejs.eventloop.delay.*`
    // in seconds, `process.memory.usage` (RSS) and `v8js.memory.heap.used`
    // in bytes, here the largest sample of the window.
    const props = { ...memoryProps(r), $window_s: r.len / 1000 };
    if (r.loop && r.loop.count > 0) {
      props["nodejs.eventloop.delay.p50"] = loopDelaySeconds(r.loop.percentile(50));
      props["nodejs.eventloop.delay.p99"] = loopDelaySeconds(r.loop.percentile(99));
    }
    r.loop?.reset();
    this.push("$runtime_stats", SERVER_ID, props, undefined, new Date(r.start));
    // The next 10-minute window, aligned on it.
    r.start = windowStart(now, r.len);
    r.rss = 0;
    r.heap = 0;
  }

  /** @private Queue one event. */
  push(event, distinctId, properties, sessionId, timestamp) {
    try {
      const props = { $lib: "node", $environment: this.environment, ...properties };
      if (this.release) props.$release = this.release;
      const ev = {
        event: String(event),
        distinct_id: String(distinctId),
        uuid: randomUUID(),
        timestamp: (timestamp || new Date()).toISOString(),
        properties: props,
      };
      if (sessionId) ev.session_id = String(sessionId);
      const line = encodeEvent(ev, this.onError);
      if (line === undefined) return;
      this.queue.push(line);
      this.bytes += Buffer.byteLength(line);
      this.bound();
      if (this.reporting) return; // an error handler that captures would go on for ever
      OPEN.add(this);
      if (this.queue.length >= this.flushAt && !this.failing) void this.send();
    } catch (e) {
      this.onError(e);
    }
  }

  /** @private Keep the latest events. */
  bound() {
    const most = this.failing ? MAX_AWAY : MAX_QUEUE;
    let over = 0;
    while (this.queue.length - over > most || this.bytes > MAX_QUEUE_BYTES) this.bytes -= Buffer.byteLength(this.queue[over++]);
    if (over === 0) return;
    this.queue.splice(0, over);
    this.dropped += over;
  }

  /** @private Take the events of one request from the queue, `most` at most. */
  take(most) {
    let n = 0;
    let size = 0;
    while (n < most && n < this.queue.length) {
      const bytes = Buffer.byteLength(this.queue[n]);
      if (n > 0 && size + bytes + n > MAX_BODY) break;
      size += bytes;
      n++;
    }
    this.bytes -= size;
    return { lines: this.queue.splice(0, n), size };
  }

  /** @private At most MAX_SAME_ERROR of one message per minute. */
  allowError(message) {
    const minute = Math.floor(Date.now() / 60000);
    if (minute !== this.seenMinute) {
      this.seenMinute = minute;
      this.seenErrors.clear();
    }
    const k = message.slice(0, 200);
    const n = (this.seenErrors.get(k) || 0) + 1;
    if (this.seenErrors.size < 1000 || this.seenErrors.has(k)) this.seenErrors.set(k, n);
    return n <= MAX_SAME_ERROR;
  }

  /** @private Is this window closed: it ended, or the window length changed
   * since it opened (#628)? Either way it is sent with its own length. */
  closed(w, now) {
    return w.start + w.len <= now || w.len !== this.statsWindowMs;
  }

  /** @private Follow the window the server advertises in a capture
   * response (#628, D-091), unless `statsWindowSeconds` is set. The windows
   * being filled close on the next flush; new ones use the new length. */
  followWindow(r) {
    if (this.statsWindowOverride !== undefined) return;
    try {
      const h = r && r.headers && typeof r.headers.get === "function" ? r.headers.get(STATS_WINDOW_HEADER) : null;
      const ms = h === null || h === undefined ? undefined : windowMs(Number(h));
      if (ms !== undefined) this.statsWindowMs = ms;
    } catch (e) {
      this.onError(e);
    }
  }

  /** @private Turn the stats of closed windows (all of them when `all`) into events. */
  drainStats(all) {
    const now = Date.now();
    for (const stats of [this.stats, this.labelled]) {
      for (const [key, s] of stats) {
        if (!all && !this.closed(s, now)) continue;
        stats.delete(key);
        // One data point of OpenTelemetry's `http.server.request.duration`
        // histogram, with its semantic-convention attributes (#601).
        this.push(
          "$request_stats",
          SERVER_ID,
          {
            $metric: "http.server.request.duration",
            $unit: "s",
            "http.request.method": s.method,
            "http.route": s.route,
            "http.response.status_code": s.status,
            ...(s.label && { $request_label: s.label }),
            count: s.count,
            sum: round6(s.sum),
            min: round6(s.min),
            max: round6(s.max),
            bucket_counts: s.buckets,
            $window_s: s.len / 1000,
            ...storesProp(s.stores),
            ...exemplarsProp(s),
          },
          undefined,
          new Date(s.start),
        );
      }
    }
    // The trace filters of closed windows (#959, D-157), with the stats.
    for (const f of this.traceFilters.drain(now, all)) {
      this.push("$trace_filter", SERVER_ID, f.props(), undefined, new Date(f.start));
    }
  }

  /**
   * Job check-in (#609): call it at the end of a cron or background job, so
   * OpenLens alerts when the job does not run, fails or gets slower. Sent at
   * once (not queued); resolves to false on any error, never throws.
   * @param {string} slug 1 to 64 of a-z, 0-9, `_` and `-`
   * @param {{ status?: "ok" | "error", ms?: number, expectEvery?: number }} [opts]
   *   `ms`: the run's duration; `expectEvery`: seconds between runs, instead
   *   of the schedule OpenLens learns.
   */
  async checkIn(slug, opts) {
    opts ??= {};
    try {
      const q = new URLSearchParams();
      if (opts.status) q.set("status", opts.status);
      if (opts.ms !== undefined) q.set("ms", String(Math.max(0, Math.round(opts.ms))));
      if (opts.expectEvery !== undefined) q.set("expectEvery", String(Math.round(opts.expectEvery)));
      const qs = q.toString();
      const r = await this.fetch(
        `${this.host}/check-in/${encodeURIComponent(String(slug ?? ""))}${qs ? `?${qs}` : ""}`,
        { method: "POST", headers: { "x-openlens-key": this.key } },
      );
      if (!r.ok) this.onError(new Error(`OpenLens check-in failed: HTTP ${r.status}`));
      return r.ok;
    } catch (e) {
      this.onError(e);
      return false;
    }
  }

  /**
   * What a subscription became (#1102): call it from your billing webhooks.
   * It is sent at once with the `token` option, never with the public key.
   * `amount` is what one `interval` costs, seats included, in units of the
   * currency (49.9, not 4990). Never pass a card or a billing address: the
   * call is refused. False on any error, never throws.
   */
  async subscription(change) {
    try {
      // Checked here: `fetch` says a token it cannot send in its error.
      if (!TOKEN.test(this.#token)) throw new Error("OpenLens: subscription() needs the `token` option: an API token with the `write` scope");
      const { account, subscription, plan, amount, currency, interval, status, seats, at } = change;
      const r = await this.fetch(`${this.host}/api/projects/${encodeURIComponent(this.project)}/subscriptions`, {
        method: "POST",
        headers: { "content-type": "application/json", authorization: `Bearer ${this.#token}` },
        body: JSON.stringify({
          account, subscription, plan, amount, currency, interval, status, seats,
          at: at instanceof Date ? at.toISOString() : at,
          environment: this.environment,
        }),
      });
      if (!r.ok) this.onError(new Error(`OpenLens subscription failed: HTTP ${r.status}`));
      return r.ok;
    } catch (e) {
      this.onError(e);
      return false;
    }
  }

  /**
   * Erase a person: what they did, their profile, their recordings, and the
   * rest of the list in docs/privacy.md (D-300, D-301). What your team wrote
   * about them, such as a ticket, stays.
   * `"leave"`: they close their account, and nothing about this id is ever
   * kept again. `"withdraw"`: they take back the detailed measurement, and may
   * accept again later; change the mode in the browser first.
   *
   * The one call that throws: it resolves only once OpenLens says that it is
   * done, and rejects with a {@link ForgetError} otherwise. It sends the same
   * call again for up to 5 minutes, so call it from a job that can run again,
   * not from a request.
   * @param {string} who the id given to `capture` and `identify`
   * @param {"leave" | "withdraw"} [reason]
   */
  async forget(who, reason = "leave") {
    const id = String(who ?? "").replace(AROUND, ""); // as the id of an event is
    if (!id) throw new ForgetError("needs the id of a person");
    if (reason !== "leave" && reason !== "withdraw") throw new ForgetError('takes the reason "leave" or "withdraw"');
    if (!TOKEN.test(this.#eraseToken)) throw new ForgetError("needs the `eraseToken` option: an API token with the `erase` scope");
    const path = `/api/projects/${segment(this.project)}/people/${segment(id)}/forget`;
    const end = performance.now() + FORGET_MS;
    for (let pause = 1000; ; pause = Math.min(2 * pause, 60_000)) {
      const left = Math.max(1, Math.ceil(end - performance.now()));
      const [error, after] = await this.tryForget(path, reason, Math.min(left, FORGET_ANSWER_MS));
      if (!error) return;
      const wait = Math.max(pause, after);
      if (!error.retryable || performance.now() + wait >= end) throw error;
      await new Promise((go) => setTimeout(go, wait));
    }
  }

  /** @private One call of `forget()`: why it is not done, and how long the
   * server asks to wait (ms). What `fetch` throws is never shown: its text may
   * hold the address or the token. */
  async tryForget(path, reason, timeout) {
    const url = `${this.host}${path}?reason=${reason}`;
    let r, said;
    try {
      r = await this.fetch(url, { method: "DELETE", headers: { authorization: `Bearer ${this.#eraseToken}` } }, timeout);
      said = await r.text();
    } catch (e) {
      return [new ForgetError(`got no answer: ${errorType(e)}`, 0, true), 0];
    }
    if (isRedirect(r)) {
      return [new ForgetError(`answered HTTP ${r.status}, a redirect${leadsTo(r, url, path)}: \`host\` must be the final address of OpenLens`, r.status), 0];
    }
    if (r.status !== 200) {
      const after = /^\d{1,6}$/.exec(r.headers.get("retry-after") ?? "");
      return [new ForgetError(`answered HTTP ${r.status}`, r.status, r.status === 429 || r.status >= 500), after ? 1000 * Number(after[0]) : 0];
    }
    if (!isDone(said)) {
      return [new ForgetError("answered HTTP 200, but not as OpenLens does: check `host` and the proxy in front of it", 200), 0];
    }
    return [undefined, 0];
  }

  /** @private Queue the stats of closed windows (of the open ones too when `all`). */
  collect(all) {
    this.sampleRuntime();
    this.drainRuntime(all);
    this.drainStats(all);
    this.drainClientStats(all);
  }

  /** Send queued events now, once the request being sent has ended. */
  async flush(all = false) {
    if (this.reporting) return;
    this.collect(all);
    if (this.sending) await this.sending;
    await this.send();
  }

  /** @private Send what is queued, one request at a time: joins the one running. Never rejects. */
  send() {
    this.sending ??= this.sendQueue().catch(this.onError).then((taken) => {
      this.sending = undefined;
      // What came meanwhile fills a batch: not at the next interval. Apart
      // from this pass, which `flush()` waits for.
      if (taken && this.queue.length >= this.flushAt) void this.send();
    });
    return this.sending;
  }

  /** @private The events queued now, in as many requests as they need. When
   * the server is away (no answer, 429, 5xx, or something else answers in its
   * place), they are queued again, with the same uuids, so none counts twice;
   * what it refuses is dropped.
   * True when the server took all of the last request. */
  async sendQueue() {
    let taken = false;
    for (let left = this.queue.length; left > 0 && this.queue.length > 0 && Date.now() < this.deadline; ) {
      const { lines, size } = this.take(Math.min(left, MAX_BATCH));
      left -= lines.length;
      try {
        const url = `${this.host}/capture`;
        const r = await this.fetch(url, {
          method: "POST",
          headers: { "content-type": "application/json", "x-openlens-key": this.key },
          body: `{"sent_at":${JSON.stringify(new Date())},"batch":[${lines.join(",")}]}`,
        });
        const refused = r.ok ? refusedBy(await r.text()) : 0;
        taken = r.ok && refused === 0;
        const misled = isRedirect(r)
          ? `answered HTTP ${r.status}, a redirect${leadsTo(r, url, "/capture")}: \`host\` must be the final address of OpenLens`
          : refused === undefined
            ? `answered HTTP ${r.status}, but not as OpenLens does: check \`host\` and the proxy in front of it`
            : undefined;
        this.failing = misled !== undefined || r.status === 429 || r.status >= 500;
        if (misled !== undefined) {
          if (misled !== this.misled) this.onError(new Error(`OpenLens: /capture ${misled}`), true);
          this.misled = misled;
        } else {
          if (!this.failing) this.misled = undefined;
          if (r.ok) this.followWindow(r);
          if (!r.ok) this.onError(new Error(`OpenLens capture failed: HTTP ${r.status}`));
          else if (refused > 0) this.onError(new Error(`OpenLens: ${refused} events refused by the server`));
        }
      } catch (e) {
        this.failing = true;
        taken = false;
        this.onError(e);
      }
      if (this.failing) {
        this.queue.unshift(...lines);
        this.bytes += size;
        this.bound();
        break;
      }
    }
    if (this.dropped > 0) {
      this.onError(new Error(`OpenLens: ${this.dropped} events dropped, the oldest of a full queue`));
      this.dropped = 0;
    }
    return taken;
  }

  /** Send everything, the requests already running included, and stop the
   * timer (call on shutdown). It gives up after two `timeout`s at most, and
   * reports the events it could not send. */
  async shutdown() {
    clearInterval(this.timer);
    for (const [name, fn, ch] of this.outgoing || []) {
      try {
        if (typeof diagnostics.unsubscribe === "function") diagnostics.unsubscribe(name, fn);
        else ch.unsubscribe(fn);
      } catch {
        // already gone
      }
    }
    this.outgoing = undefined;
    await this.finish();
    this.runtime?.loop?.disable();
    this.runtime = undefined;
  }

  /** @private Send everything, for two `timeout`s at most. Joins the call
   * running: an error handler may shut down at what this one reports. */
  finish() {
    this.finishing ??= this.finishNow().finally(() => {
      this.finishing = undefined;
    });
    return this.finishing;
  }

  /** @private */
  async finishNow() {
    // The last windows first: what they queue puts this client back in `OPEN`.
    if (!this.reporting) this.collect(true);
    OPEN.delete(this);
    this.deadline = Date.now() + this.timeout;
    await this.flush();
    this.deadline = Infinity;
    // A server that is away was reported by this last try.
    if (this.queue.length > 0 && (!this.failing || this.misled)) this.onError(new Error(`OpenLens: ${this.queue.length} events not sent before the shutdown`));
  }
}

/** How many events of a batch the server took but could not store: a name or
 * an id too long. `undefined` when the answer is not the one of `/capture`: a
 * page that something in front of it gave. */
function refusedBy(answer) {
  try {
    const { accepted, rejected } = JSON.parse(answer);
    if (typeof accepted !== "number") return undefined;
    return Array.isArray(rejected) ? rejected.length : 0;
  } catch {
    return undefined;
  }
}

/** Does this answer to `forget()` say that the person is erased? */
function isDone(answer) {
  try {
    return JSON.parse(answer).done === true;
  } catch {
    return false;
  }
}

/** What the server takes away around an id: `trim` also takes U+FEFF, which
 * would name another person. */
const AROUND = /^\p{White_Space}+|\p{White_Space}+$/gu;

/** One segment of a path, with every reserved character encoded. Half of a
 * character is replaced, as in the events. */
function segment(text) {
  return encodeURIComponent(text.replace(/\p{Surrogate}/gu, "\ufffd")).replace(/[!'()*]/g, (c) => `%${c.charCodeAt(0).toString(16).toUpperCase()}`);
}

/** Is it a redirect, not followed? Some runtimes hide its status. */
function isRedirect(response) {
  return (response.status >= 300 && response.status < 400) || response.type === "opaqueredirect";
}

/** " to <address>" for a redirect of `url`: the one to give as `host` when it
 * leads to the same `path`, else the site alone. Never its query, nor another
 * path: they may name someone. */
function leadsTo(response, url, path) {
  try {
    const to = new URL(response.headers.get("location"), url);
    const base = to.pathname.endsWith(path) ? to.pathname.slice(0, -path.length) : "";
    return ` to ${to.protocol}//${to.host}${base}`;
  } catch {
    return "";
  }
}

/** The trace id of a W3C `traceparent` (version 00 layout; `ff` and
 * all-zero ids are invalid) and the OpenLens session header: a session, or
 * `anonymous`. */
export function requestContext(headers) {
  const ctx = {};
  const tp = String(headers.traceparent || "").trim();
  const m = /^([0-9a-f]{2})-([0-9a-f]{32})-([0-9a-f]{16})-[0-9a-f]{2}$/.exec(tp);
  if (m && m[1] !== "ff" && !/^0+$/.test(m[2]) && !/^0+$/.test(m[3])) ctx.traceId = m[2];
  const sid = String(headers[SESSION_HEADER] || "").trim();
  if (/^[A-Za-z0-9_-]{1,100}$/.test(sid)) ctx.sessionId = sid;
  if (sid === ANONYMOUS) ctx.anonymous = true;
  return ctx;
}

/**
 * One exemplar (#607), in OpenTelemetry's shape: the duration (seconds),
 * when it ended, the trace id and, as its only filtered attribute, the
 * session. Never the user (D-089: `$request_stats` belongs to `$server`, so
 * erasing a person would not reach a user id kept here; the session is
 * erased with the person). Nothing else of the request is ever read: no
 * body, header, cookie, URL or query string.
 */
function exemplar(r, secs, now, stores = {}) {
  const ex = { value: secs, time: new Date(now).toISOString() };
  const trace = typeof r.traceId === "string" ? r.traceId : "";
  if (/^[0-9a-f]{32}$/.test(trace) && !/^0+$/.test(trace)) ex.trace_id = trace;
  const attrs = {};
  const sid = typeof r.sessionId === "string" ? r.sessionId : "";
  if (/^[A-Za-z0-9_-]{1,100}$/.test(sid)) attrs["session.id"] = sid;
  // This request's data-store use (#772): numbers only.
  for (const [kind, u] of Object.entries(stores)) {
    attrs[`store.${kind}.calls`] = u.calls;
    attrs[`store.${kind}.time`] = round6(u.time);
    if (u.wait > 0) attrs[`store.${kind}.wait`] = round6(u.wait);
  }
  if (Object.keys(attrs).length > 0) ex.filtered_attributes = attrs;
  return ex;
}

/** The `exemplars` of a key's window: its slowest and its first 5xx, once each. */
function exemplarsProp(s) {
  const kept = [s.slowest, s.first].filter((ex, i, all) => ex && all.indexOf(ex) === i);
  const list = kept.map((ex) => ({ ...ex, value: round6(ex.value) }));
  return list.length > 0 ? { exemplars: list } : {};
}

/** Add one data-store call to a request's use (#772): `time` and `wait`
 * in seconds; a call counts when it has time (a connection handed over is
 * wait only). Unknown kinds are ignored. */
function addStoreUse(stores, kind, time, wait) {
  if (!STORE_KINDS.includes(kind)) return;
  const u = (stores[kind] ??= { calls: 0, time: 0, wait: 0 });
  if (wait > 0) u.wait += wait;
  else {
    u.calls += 1;
    u.time += Math.max(0, time);
  }
}

/** A request's data-store use, bounded: known kinds and finite numbers only. */
function storesOf(stores) {
  const out = {};
  if (!stores || typeof stores !== "object") return out;
  for (const kind of STORE_KINDS) {
    const u = stores[kind];
    if (!u) continue;
    const calls = Math.max(0, Math.trunc(Number(u.calls) || 0));
    const time = Math.max(0, Number(u.time) || 0);
    const wait = Math.max(0, Number(u.wait) || 0);
    if (calls > 0 || wait > 0) out[kind] = { calls, time, wait };
  }
  return out;
}

/** The data-store properties of a route's window (#772), flat so the
 * server reads them like the histogram: per kind, the calls (sum and the
 * most in one request), their time and the wait for a connection. */
function storesProp(stores) {
  const out = {};
  for (const [kind, a] of Object.entries(stores || {})) {
    out[`store.${kind}.calls`] = a.calls;
    out[`store.${kind}.calls_max`] = a.callsMax;
    out[`store.${kind}.time`] = round6(a.time);
    out[`store.${kind}.wait`] = round6(a.wait);
  }
  return out;
}

/** Add one duration (seconds) to a histogram data point. */
function addSample(s, secs) {
  s.count += 1;
  s.sum += secs;
  if (secs < s.min) s.min = secs;
  if (secs > s.max) s.max = secs;
  let i = BOUNDS_S.findIndex((b) => secs <= b);
  if (i < 0) i = BOUNDS_S.length;
  s.buckets[i] += 1;
}

/** The host of an outgoing call, lowercased: a DNS name or an IP address
 * only (brackets of an IPv6 address dropped), at most 253 characters;
 * `undefined` for anything else. Never a path, a query or credentials. */
function clientHost(raw) {
  if (typeof raw !== "string") return undefined;
  const h = raw.trim().replace(/^\[|\]$/g, "").toLowerCase();
  return /^[a-z0-9._:-]{1,253}$/.test(h) ? h : undefined;
}

/** `GET`, `POST`…, else `_OTHER` (OpenTelemetry's value for an unknown method). */
function clientMethod(raw) {
  const m = String(raw || "GET").toUpperCase();
  return /^[A-Z]{1,10}$/.test(m) ? m : "_OTHER";
}

/** The class of a failed call: the error's code (`ECONNREFUSED`), else its
 * name (`TimeoutError`), at most 64 characters; never its message. */
function errorType(err) {
  const pick = (v) => (typeof v === "string" && /^[A-Za-z0-9._:-]{1,64}$/.test(v) ? v : undefined);
  if (!err || typeof err !== "object") return "_OTHER";
  return pick(err.code) || pick(err.cause && err.cause.code) || pick(err.name) || "_OTHER";
}

/** Is `ua` an uptime monitor's or a load balancer's probe
 * ({@link MONITOR_AGENTS}, by prefix, without case)? */
export function isMonitorAgent(ua) {
  if (typeof ua !== "string" || !ua) return false;
  const u = ua.trim().toLowerCase();
  return MONITOR_AGENTS.some((m) => u.startsWith(m.toLowerCase()));
}

/** Is `route` a health check (#726, D-110): one of HEALTH_ROUTES, without
 * case, query or trailing slash? */
export function isHealthRoute(route) {
  const r = String(route).trim().split(/[?#]/)[0].replace(/\/+$/, "").toLowerCase();
  if (!r) return false;
  return HEALTH_ROUTES.some((h) => (h.endsWith("/*") ? r.startsWith(h.slice(0, -1)) : r === h));
}

/** Start of the stats window of length `len` (ms) that holds `ms`:
 * windows are aligned on multiples of their length. */
function windowStart(ms, len) {
  return ms - (ms % len);
}

/** A stats window in seconds (60, 300 or 600) as ms; `undefined` for anything else. */
function windowMs(seconds) {
  return typeof seconds === "number" && STATS_WINDOWS_S.includes(seconds) ? seconds * 1000 : undefined;
}

/** The window's largest RSS and heap used, when sampled. */
function memoryProps(r) {
  const p = {};
  if (r.rss > 0) p["process.memory.usage"] = r.rss;
  if (r.heap > 0) p["v8js.memory.heap.used"] = r.heap;
  return p;
}

/** An event-loop delay histogram value (nanoseconds) in seconds, bounded.
 * Node samples with a timer every `LOOP_RESOLUTION_MS` and records the
 * time elapsed, interval included: the delay is what is above it (#862),
 * never below 0. */
function loopDelaySeconds(ns) {
  const s = Math.max(0, (Number(ns) || 0) / 1e6 - LOOP_RESOLUTION_MS) / 1000;
  return round6(Math.min(s, MAX_LOOP_DELAY_S));
}

function round6(v) {
  return Math.round(v * 1e6) / 1e6;
}

function safeString(v) {
  try {
    return typeof v === "object" ? JSON.stringify(v).slice(0, 500) : String(v);
  } catch {
    return "non-error value";
  }
}

/** First stack frame outside node_modules and Node's own modules, as
 * `file:line:col`: the error's group is its message @ this file. */
export function appFrame(stack) {
  if (!stack) return undefined;
  for (const line of stack.split("\n").slice(1, 50)) {
    const m = /\(?((?:file:\/\/)?[^()\s]+):(\d+):(\d+)\)?\s*$/.exec(line.trim());
    if (!m) continue;
    const file = m[1];
    if (file.includes("node_modules") || file.startsWith("node:") || !file.includes("/")) continue;
    return `${file.replace(/^file:\/\//, "")}:${m[2]}:${m[3]}`;
  }
  return undefined;
}

export default OpenLens;
