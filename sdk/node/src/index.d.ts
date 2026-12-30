export interface Dimensions {
  role?: string;
  account?: string;
  plan?: string;
  /** When the account was created (RFC 3339 or a Date): its signup. `identify` only. */
  created_at?: string | Date;
  /** The seats the account pays. `identify` only. */
  seats?: number;
  /** The name that the pages show instead of the id; never an email address. `identify` only. */
  display_name?: string;
  /** What the flag's rules read, 20 at most, never stored. `isEnabled` only. */
  properties?: Record<string, string | number | boolean | null | undefined>;
}
export interface Options {
  host: string;
  key: string;
  /** Default: the commit the host exposes (SOURCE_COMMIT, GITHUB_SHA, ...), else npm_package_version. */
  release?: string;
  environment?: string;
  flushAt?: number;
  flushInterval?: number;
  /** How long a call may take, in milliseconds, before it fails. Default: 5000. */
  timeout?: number;
  /** Told what goes wrong. Without it only one error is said, with `console.warn`: something else than
   * OpenLens answers at `host`. */
  onError?: (e: unknown) => void;
  fetch?: typeof fetch;
  /** Stats window in seconds: 60, 300 or 600 (anything else is ignored). Default: the window the
   * server advertises in `x-openlens-stats-window`, else 600. Set it only to pin one (D-091). */
  statsWindowSeconds?: number;
  /** An API token with the `write` scope on the project, for `subscription()` only. Keep it secret. */
  token?: string;
  /** An API token with the `erase` scope on the project, for `forget()` only. Keep it secret. */
  eraseToken?: string;
  /** The project's id, for `subscription()` and `forget()`. Default: "default". */
  project?: string;
}
/** What a subscription became, for `subscription()`. No card, no billing address. */
export interface Subscription {
  /** The account that pays, as `identify` names it. */
  account: string;
  /** The subscription's id. Default: the account. */
  subscription?: string;
  plan?: string;
  /** What one interval costs, seats included, in units of the currency (49.9, not 4990). */
  amount: number;
  /** ISO 4217 code. */
  currency: string;
  /** Default: "month". */
  interval?: "month" | "quarter" | "year";
  status: "trialing" | "active" | "past_due" | "paused" | "canceled";
  seats?: number;
  /** When it changed (RFC 3339 or a Date). Default: now. */
  at?: string | Date;
}
/** Request context the middleware puts on `req.openlens`. */
export interface RequestContext { traceId?: string; sessionId?: string;
  /** The browser SDK measures this person anonymously: an error then names nobody (D-331). */
  anonymous?: boolean }
export interface ExceptionContext extends RequestContext {
  distinctId?: string;
  route?: string;
  method?: string;
  properties?: Record<string, unknown>;
}
/** One request; `traceId` and `sessionId` are kept if it becomes an exemplar (never a user id). */
export interface RequestRecord { method: string; route: string; status: number; ms: number; traceId?: string; sessionId?: string;
  /** Only read to skip monitors' probes (`MONITOR_AGENTS`); never kept or sent. */
  userAgent?: string;
  /** Splits the route's numbers (`"token"`, `"mcp:list_tasks"`), as `label` of `express()`. */
  label?: string }
export declare const SERVER_ID: "$server";
/** The default stats window (10 minutes), used until the server advertises another. */
export declare const STATS_WINDOW_MS: number;
/** The capture response header that carries the server's stats window, seconds. */
export declare const STATS_WINDOW_HEADER: "x-openlens-stats-window";
export declare const BOUNDS_S: number[];
/** Length of one runtime-health window: `$runtime_stats` every 10 minutes, whatever the stats window. */
export declare const RUNTIME_WINDOW_MS: number;
/** Health-check route templates never counted as route stats (`/health/*`: any route under `/health/`). */
export declare const HEALTH_ROUTES: readonly string[];
/** User-agent prefixes of uptime monitors and load-balancer probes (OpenLens's own first), compared without case: their requests are not route stats. */
export declare const MONITOR_AGENTS: readonly string[];
export declare const SESSION_HEADER: "x-openlens-session";
/** Distinct external hosts kept per stats window by `captureOutgoing()`; the rest count as `_OTHER`. */
export declare const MAX_CLIENT_HOSTS: number;
/** Data-store kinds measured per route by `instrumentPg` and `captureOutgoing` (#772). */
export declare const STORE_KINDS: readonly string[];
/** What a person did with an answer of an AI feature. */
export type AiOutcome = "shown" | "accepted" | "edited" | "rejected" | "retried" | "abandoned";
/** Labels of the answer: letters, digits and `-_.:/@+`, 64 at most. */
export interface AiOutcomeOptions {
  promptVersion?: string;
  model?: string;
  /** Your own id of the answer: its outcomes count once. */
  id?: string;
  /** From `req.openlens`: whether the success event followed is read per session. */
  sessionId?: string;
}
/** What `forget()` throws: OpenLens did not say that the person is erased. Never holds their id or the token. */
export declare class ForgetError extends Error {
  /** OpenLens's answer; 0 without one. */
  readonly status: number;
  /** The same call may work later. */
  readonly retryable: boolean;
}
export declare class OpenLens {
  constructor(opts: Options);
  capture(distinctId: string, event: string, properties?: Record<string, unknown>): void;
  feature(distinctId: string, key: string, properties?: Record<string, unknown>): void;
  /** What became of one answer of an AI feature (`$ai_outcome`). Never the prompt nor the answer. */
  aiOutcome(distinctId: string, feature: string, outcome: AiOutcome, opts?: AiOutcomeOptions): void;
  identify(distinctId: string, dims?: Dimensions): void;
  isEnabled(flag: string, distinctId: string, dims?: Dimensions): Promise<boolean>;
  /** Send a server exception as `$error` (`$kind: "server"`). */
  captureException(err: unknown, ctx?: ExceptionContext): void;
  /** Report uncaught exceptions and unhandled rejections (opt-in). */
  captureUncaught(): void;
  /** Count one request in its route's stats window (any framework); `ms` in milliseconds.
   * Health checks (`HEALTH_ROUTES`) and monitors' probes (`MONITOR_AGENTS`, by `userAgent`) are not counted. */
  recordRequest(r: RequestRecord): void;
  /** Runtime health: one `$runtime_stats` at the process start, then one every 10 minutes
   * (event-loop delay p50/p99, largest RSS and heap used of those 10 minutes). On with `express()`. */
  captureRuntime(): void;
  /** Outgoing calls (global `fetch`, `http`/`https`) per external host: one `$client_stats` per
   * method, host and status per stats window. The host only, never the path or query; calls to
   * the OpenLens host are not counted. Opt-in; `shutdown()` stops it. */
  captureOutgoing(): void;
  /** Data-store time per route (#772): counts the queries of a `pg` Pool made during an
   * `express()` request, their time and the wait for a free connection (kind `postgresql`).
   * Only measures; calling it again on the same pool does nothing. */
  instrumentPg(pool: unknown): void;
  /** Express middleware: route stats, runtime health and `req.openlens`. `user` reads the signed-in user's id for
   * server errors, never for exemplars: return nothing for somebody measured anonymously. `route` names a request that no route template covers (static files), with a
   * template (`"/assets/*"`), never a URL. `label` splits each route's numbers by who calls or what is called
   * (`"token"`, `"mcp:list_tasks"`): 1 to 64 letters, digits and `-_.:/`, 50 per stats window, never a user's id. */
  express(opts?: { user?: (req: any) => string | undefined | null; route?: (req: any) => string | undefined | null; label?: (req: any, res: any) => string | undefined | null }): (req: any, res: any, next: (err?: unknown) => void) => void;
  /** Express error handler: reports the error, then `next(err)`. */
  expressErrors(): (err: unknown, req: any, res: any, next: (err?: unknown) => void) => void;
  /** Job check-in at the end of a cron or background job; false on any error, never throws. */
  checkIn(slug: string, opts?: { status?: "ok" | "error"; ms?: number; expectEvery?: number }): Promise<boolean>;
  /** What a subscription became, from your billing webhooks; needs `token`. False on any error, never throws. */
  subscription(change: Subscription): Promise<boolean>;
  /** Erase a person, for good (`"leave"`, the default) or up to now (`"withdraw"`); needs `eraseToken`.
   * Resolves once OpenLens says that it is done; rejects with a `ForgetError` otherwise, after 5 minutes of tries at most. */
  forget(who: string, reason?: "leave" | "withdraw"): Promise<void>;
  /** Send queued events now; `all` also sends the stats of the open window. */
  flush(all?: boolean): Promise<void>;
  /** Send everything and stop; gives up after two `timeout`s at most. */
  shutdown(): Promise<void>;
}
export declare function requestContext(headers: Record<string, string | string[] | undefined>): RequestContext;
/** Is `route` a health check: one of `HEALTH_ROUTES`, without case, query or trailing slash? */
export declare function isHealthRoute(route: string): boolean;
/** Is `ua` an uptime monitor's or load balancer's probe: starts with one of `MONITOR_AGENTS`, without case? */
export declare function isMonitorAgent(ua: string | undefined): boolean;
export declare function appFrame(stack?: string): string | undefined;
export declare function detectRelease(env: Record<string, string | undefined>): string | undefined;
export default OpenLens;
