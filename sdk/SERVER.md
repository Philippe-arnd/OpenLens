# Server SDKs

Thin clients for events that happen on the server: a payment confirmed, an export generated, a job that finished. They are also for flags checked server-side. They have no dependencies, batch their events, and never throw into your app. Two things do: creating the client without a `host` or a `key`, and [`forget`](#forget-a-person), because you must know its outcome.

| Language | Path | Install (once published) |
| --- | --- | --- |
| Node ≥ 18 | `sdk/node` | `npm install @openlens-obs/node` |
| Python ≥ 3.9 | `sdk/python` | `pip install openlens-obs` |
| Go ≥ 1.21 | `sdk/go` | `go get github.com/Philippe-arnd/OpenLens/sdk/go@v0.12.0` |
| Ruby ≥ 3.0 | `sdk/ruby` | `gem install openlens-obs` |
| PHP ≥ 8.1 | `sdk/php` | `composer require openlens/openlens` |
| Java ≥ 11 | no SDK | the OpenTelemetry Java agent and the HTTP API, see [Java](#java-spring-boot-quarkus-micronaut) |

The Python and Ruby packages are named `openlens-obs`, like the npm ones (D-146); the code still imports `openlens` (`from openlens import OpenLens`, `require "openlens"`). Do not run `pip install openlens`: that name on PyPI belongs to an unrelated project. The Python package is published to PyPI from the next release on; the Ruby gem is not published yet.

Until they are published, copy the source: the folder `sdk/node/src`, or one file for the others, `sdk/python/openlens/__init__.py`, `sdk/go/openlens.go`, `sdk/ruby/lib/openlens.rb` or `sdk/php/src/OpenLens.php`. The Go module is published already: each release also tags it as `sdk/go/vX.Y.Z`, so `go get github.com/Philippe-arnd/OpenLens/sdk/go@vX.Y.Z` (or `@latest`) gets that release.

What each SDK covers:

| | Node | Python | Go | Ruby | PHP | Java |
| --- | --- | --- | --- | --- | --- | --- |
| Events, identify, flags, job check-ins | ✅ | ✅ | ✅ | ✅ | ✅ | HTTP API |
| Subscriptions, for recurring revenue | ✅ | ✅ | ✅ | ✅ | ✅ | HTTP API |
| Forget a person | ✅ | ✅ | ✅ | ✅ | ✅ | HTTP API |
| Release read from the host's commit | ✅ | ✅ | ✅ | ✅ | ✅ | you pass it |
| Server errors, with the session and trace | ✅ | ✅ | ✅ | ✅ | ✅ | HTTP API |
| Route stats and their exemplars | ✅ | over OTLP | over OTLP | over OTLP | over OTLP | over OTLP |
| [Route labels](#server-errors-route-stats-and-runtime-health-node) | ✅ | over OTLP | over OTLP | over OTLP | over OTLP | over OTLP |
| Trace filter: did the server see a failed request? | ✅ | — | — | — | — | — |
| Outgoing calls per host | opt-in | over OTLP | over OTLP | over OTLP | over OTLP | over OTLP |
| Runtime health (restarts, memory, loop delay) | ✅ | — | — | — | — | — |

*Over OTLP* means the SDK does not count it itself: an app whose OpenTelemetry exports `http.server.request.duration` (and `http.client.request.duration`) sends them to OpenLens as described in [Already on OpenTelemetry](#already-on-opentelemetry), and gets the same routes, release comparisons and alert rules. Route stats need one process that lives across requests to fill a stats window, which PHP under PHP-FPM does not have; for the other languages each web framework would need its own middleware, which OpenTelemetry's instrumentation already provides. *HTTP API* means there is no SDK: the app calls `POST /capture` and `GET /flags` itself, as shown in [Java](#java-spring-boot-quarkus-micronaut).

```js
import { OpenLens } from "@openlens-obs/node";
const ol = new OpenLens({ host: process.env.OPENLENS_HOST, key: process.env.OPENLENS_KEY, release: process.env.GIT_SHA });
ol.identify(user.id, { role: user.role, account: user.orgId, created_at: user.createdAt });
ol.capture(user.id, "invoice_sent");
if (await ol.isEnabled("new-billing", user.id, { role: user.role })) { /* … */ }
// Flag rules on plan or other properties (never stored):
await ol.isEnabled("pro-export", user.id, { plan: "pro", properties: { seats: 12 } });
await ol.shutdown(); // before process.exit(), and when a signal stops the server
```

```python
from openlens import OpenLens
ol = OpenLens(host=os.environ["OPENLENS_HOST"], key=os.environ["OPENLENS_KEY"], release=os.environ.get("GIT_SHA"))
ol.capture(str(user.id), "invoice_sent")
```

```go
ol, err := openlens.New(openlens.Config{Host: os.Getenv("OPENLENS_HOST"), Key: os.Getenv("OPENLENS_KEY"), Release: os.Getenv("GIT_SHA")})
if err != nil {
	log.Fatal(err) // Host or Key is missing: there is no client to call
}
defer ol.Shutdown()
ol.Capture(userID, "invoice_sent", nil)
if ol.IsEnabled(ctx, "new-billing", userID, openlens.Traits{Role: role}) { /* … */ }
```

```ruby
OL = OpenLens::Client.new(host: ENV["OPENLENS_HOST"], key: ENV["OPENLENS_KEY"], release: ENV["GIT_SHA"])
OL.capture(user.id.to_s, "invoice_sent")
```

```php
$ol = new \OpenLens\OpenLens(getenv('OPENLENS_HOST'), getenv('OPENLENS_KEY'), ['release' => getenv('GIT_SHA') ?: null]);
$ol->capture((string) $user->id, 'invoice_sent'); // sent at the end of the request
```

**Where OpenLens is not set up,** such as on a developer's machine or in your tests, create no client: without a `host` or a `key`, Node, Python, Ruby and PHP throw, and Go returns an error and no client.

**When events are sent:** every 5 seconds, and as soon as 50 are queued, from the background: `capture` and `identify` never wait for the OpenLens server. What does wait is what gives an answer (`isEnabled`, `checkIn`, `subscription`, `forget`), `flush`, `shutdown` and the report of a crash. In Python and Ruby the background thread starts with the first event of each process, so a server that forks its workers (gunicorn with `--preload`, Celery, `multiprocessing`, Puma) needs nothing more to send on time: each worker sends its own events, never those its parent had queued. uWSGI needs `enable-threads`.

PHP has no background thread: events are sent every 50 events and at the end of the request, by the request itself. Under PHP-FPM, the end of the request comes after the response if the app calls `fastcgi_finish_request()`.

**When the program ends,** Node, Python, Ruby and PHP send what is left, without a call to `shutdown`. Some ends give them no time for it, and there you call `shutdown` before:

- a process that is killed, and in Node and Python one stopped by a `SIGTERM` that the app does not handle: servers get one at each deployment;
- in Node, `process.exit()` and an uncaught error;
- in Python, `os._exit()`; a `multiprocessing.Pool` ended by `terminate()`, which the end of `with Pool()` does, unlike `close()` then `join()`; and a Celery worker process, which leaves without the hooks of Python: call `shutdown` from the signal `worker_process_shutdown`;
- in Ruby, `exit!`.

**Go sends nothing by itself at the end:** call `Shutdown` or `Flush` before `main` returns and before `os.Exit`. That holds with `FlushAt: 1` too: the event is sent from the background, and a short program ends first. In Go, an event captured after `Shutdown` waits for a `Flush`, and `OnError` is told. In a signal handler of Ruby (`trap`), `shutdown` works and `capture` does not: Ruby lets a handler take no lock, and `on_error` is told.

**When OpenLens does not answer,** a call gives up after 5 seconds, except `forget`. The `timeout` option changes it: milliseconds in Node, seconds in Python, Ruby and PHP, a duration (`Timeout`) in Go, where it is by default that of your own `HTTPClient`, if it has one. The error goes to `onError` (`on_error` in Python and Ruby, `OnError` in Go), and a flag that could not be checked is off. An error's text never holds the query of a request, which names the user.

**Events wait for the server to come back** (D-290). When a batch gets no answer, a 429 or a 5xx, its events are queued again and sent later, in order and with the same ids, so none counts twice: 5 seconds later, or in PHP after 50 more events and at the end of the request. Meanwhile at most 5,000 events are kept (1,000 in PHP); past that the oldest go, and `onError` is told how many. A batch that the server refuses for another reason is dropped, and `onError` gets the status.

**`host` must be the final address of OpenLens** (D-319). What the SDK sends goes there and follows no redirect: not from `http` to `https` either. When a redirect answers, or a page that is not OpenLens's (a proxy that asks to sign in), the events wait as above, and `onError` is told once, with the address to use when the redirect gives it. Without an `onError`, the same message is in your app's log, once until OpenLens answers (in PHP, once for each request that sends events): it is the only error that the SDK writes there. Only reading a flag follows a redirect.

**A burst waits for its turn:** while the server answers, up to 50,000 events may be queued, one request of at most 500 events after the other. At any time the queue holds at most 32 MB (8 MB in PHP, which sends as it goes). `shutdown` starts no request after one timeout and waits for the one that runs, so it ends within about two; the end of the program does the same. With a large queue and a slow server that may be too short: the events left are lost, and `onError` is told how many. After a large burst, call `flush` first: it sends all that is queued, as long as the server answers (in PHP it gives up after about two timeouts).

**A value that JSON cannot hold costs its property, nothing else:** the event is sent without it, with the others, and `onError` is told the names of the event and of the property, never the value. That is a value that contains itself, one that nests more than 10 deep, one whose own conversion to JSON or to text fails, and NaN or an infinite number (`null` in Node, as `JSON.stringify` writes them). Dates are sent as RFC 3339, and a Python date without a time zone is read as UTC, in `created_at` and a subscription's `at` too; in PHP, format the dates of your own properties (`$date->format(DATE_ATOM)`). Text that is not valid Unicode keeps its other characters. A Node `BigInt` is a number, or text when a number would round it; other types are sent as each language's JSON writes them, or as text in Python and Ruby.

**What the server would not store is said, not lost in silence.** It stores values up to 10 deep, where a text or a number counts for 1 and each list or object around it for 1 more, and 64 KB of properties per event, as JSON. A deeper value costs its property, as above. An event with more properties than that is dropped when it is captured, and `onError` is told its name. `$current_url`, `$pathname`, `$feature`, `$role`, `$account`, `$plan`, `$environment`, `$release` and `$flags` do not count in the 64 KB, and the server itself shortens the texts of feedback, moods, AI outcomes, searches and invitations. When it takes a batch but refuses some of its events, such as a name or an id that is too long, `onError` is told how many.

## Server errors, route stats and runtime health (Node)

```js
import express from "express";
import { OpenLens } from "@openlens-obs/node";
const ol = new OpenLens({ host: process.env.OPENLENS_HOST, key: process.env.OPENLENS_KEY });
const app = express();
app.use(ol.express({ user: (req) => req.user?.id })); // first: route stats, runtime health, trace context
// … routes …
app.use(ol.expressErrors()); // last: reports the error, then next(err)
ol.captureUncaught(); // optional: crashes and unhandled rejections
```

`user` puts the person's id on the errors. It answers at once, like `label` and `route` below: what an `async` function returns is not waited for, and counts as nothing. If you measure people anonymously, it must return nothing for those who did not choose the detailed mode: see [People measured anonymously](#people-measured-anonymously).

- **Route stats:** each request counts in its route template (`/api/entries/:id`, never the raw URL) and status code, in one stats window (see **Stats window** below), as one data point of OpenTelemetry's `http.server.request.duration` histogram: the semantic-convention attributes `http.request.method`, `http.route`, `http.response.status_code`, seconds, and the default explicit bounds (5 ms to 10 s). Every request counts: nothing is sampled. One that the client or the proxy gave up on counts with the time it had taken, and with the status `0` when nothing was answered yet; only an event stream (`text/event-stream`), which always ends that way, does not. Other frameworks call `ol.recordRequest({ method, route, status, ms })`.
- **Mounted routers** (D-290): a route keeps the template of every router in front of it, never their part of the URL: with `app.use("/orgs/:org", orgs)`, the route `/entries/:id` of `orgs` is `/orgs/:org/entries/:id`, also when its error is handled outside the router. A route declared with a list of paths is named by the one that matched. Of a router mounted with a RegExp, each group is `*`, and a segment that looks like an id (a number, a UUID, a token) is `:id`. A word there cannot be told from a fixed part: put what varies in a group, or mount the router with a parameter. When `app.param` replaced a parameter with something else, such as the row it names, that router is `/*`.
- **Routes mounted with a RegExp** (D-120): Express 5 apps mount better-auth, Auth.js or a SPA fallback that way (`app.all(/^\/api\/auth\/.*/, …)`, `app.get(/.*/, …)`). A RegExp with a literal prefix and a wildcard tail is counted as `/api/auth/*` (under a router, after the router's own template; a catch-all is `/*`); any other RegExp is `(regex)`, never its source, which can embed ids. A GET or HEAD that no route answered but a middleware served with a 2xx or 3xx and a `Content-Type`, or a 304 (`express.static`), is `(static)`. Any other request that no route answered (a middleware that ended it, a CORS preflight, a 404) is `(unmatched)`. `(static)`, `(unmatched)` and `(regex)` are shown on *Quality › Routes* and left out of a release's comparison. Either can be named with the one optional `route` function: `ol.express({ route: (req) => req.path.startsWith("/assets/") ? "/assets/*" : undefined })`. It is called only when no template was found, and what it returns becomes a key as is: return a template, never a URL with ids.
- **Health checks are not route stats** (D-110): requests to `/health`, `/healthz`, `/health/*` (any route under `/health/`), `/api/health`, `/api/healthz`, `/livez`, `/readyz`, `/ready`, `/live`, `/ping` and `/status` (the route template, without case and with or without a trailing slash) are not counted, so the SDK sends nothing for them. The OpenLens server also drops the route stats of these routes, and of the project's own uptime health path (Project settings › Alerts, unless it is `/`), from any SDK and from OTLP. A server error (`$error`) on a health route is still kept: a failing health check matters. There is no switch.
- **Monitors' probes are not route stats** (#861): a request whose `User-Agent` starts with `OpenLens uptime probe` (OpenLens's own uptime check), `Uptime-Kuma/`, `kube-probe/`, `UptimeRobot/`, `Better Uptime`, `ELB-HealthChecker/`, `GoogleHC/`, `Pingdom`, `StatusCake` or `Coolify` (without case) is not counted, whatever its path. The user agent is only read, never stored or sent; a `$error` on such a request is still kept. Other frameworks pass `userAgent` to `recordRequest`; any other SDK or OTLP exporter that sends route stats follows the same rule. Still, **point every monitor at a health route, not at `/`**: OpenLens finds `/api/health` and the other health routes by itself (D-139), and an external monitor with an unknown user agent on `/` counts as app traffic. `verify` warns when one sessionless route holds more than half of a day's requests.
- **Labels** (#1239, D-321): one address may serve callers that have nothing in common, such as people and API tokens, or every tool of an MCP server behind `POST /mcp`. Give each request a label, and OpenLens shows each route's requests, 5xx share, p50 and p95 per label, on *Quality › Routes*, in the routes API (`labels`) and in MCP `routes`:

  ```js
  app.use(ol.express({
    label: (req, res) => {
      if (res.locals.tool) return `mcp:${res.locals.tool}`; // set by the handler
      return req.headers.authorization ? "token" : "web";
    },
  }));
  ```

  It is read when the response ends, so it may use what the handler found out. A label splits the numbers of a route and never adds a request to them; a request for which it returns nothing counts without one. **It must name a kind of caller or of call, never a person: no user id, no account, no free text.** It is 1 to 64 letters, digits and `-_.:/`. A label that is anything else, or that looks like an id or a secret, counts as `(other)`, and so do those past 50 different labels in one stats window. `onError` is told once, without the text; the server applies the same rule. Each label is one more small summary per route and status code: a dozen is fine, a label per customer is not. Other frameworks pass `label` to `recordRequest`. The other SDKs send no route stats, so they take no label: an app that sends its route stats with OpenTelemetry adds the attribute `openlens.label` to them (see [Already on OpenTelemetry](#already-on-opentelemetry)).
- **Exemplars:** each route stats point also carries up to two real requests, OpenTelemetry's *exemplars*: the **slowest** request of its route, status code and window, and for a 5xx code the **first** one. An exemplar holds the duration, the time, the `trace_id` (when the app's OpenTelemetry sent `traceparent`), and the session (`x-openlens-session`), and nothing else. **Never kept:** the user (the session leads to them, and is erased with them), the request body, its headers, cookies, URL or query string. The routes API and MCP `routes` return each route's `slowest` and `first_5xx` of the period with their session, so the replay opens at that time; a release whose route got slower names its slowest request in the release report. Other frameworks pass `traceId` and `sessionId` to `recordRequest`.
- **Errors:** `ol.captureException(err, { distinctId, route })` anywhere else. A server error is grouped with the other errors and compared per release; an alert rule on `new_error` warns about a new one.
- **Session link:** the browser SDK adds one header, `x-openlens-session`, to requests to its own origin, so a server error carries the session and its replay. An API on another origin needs `traceOrigins: ["https://api.example.com"]` in the browser config, and its CORS must allow that header. No user id travels in a header: pass `user` to `express()`.
- **OpenTelemetry:** OpenLens reads W3C trace context and never writes it. When the app's own OpenTelemetry sends `traceparent`, the trace id lands on server errors and failed requests as `trace_id`, so you can open the same request in your tracing tool. OpenLens adds no `traceparent` and no `baggage`: your server keeps its own sampling, and nothing of OpenLens is forwarded to other services.
- **Runtime health:** `express()` also sends `$runtime_stats` (other frameworks call `ol.captureRuntime()` once at start-up). At start, one event with `process.start: true`, sent by the next flush; then every 10 minutes, whatever the stats window (D-110), one event with OpenTelemetry's runtime names: `nodejs.eventloop.delay.p50` and `.p99` (seconds, from `perf_hooks.monitorEventLoopDelay`, over those 10 minutes: the event-loop delay above the 20 ms sampling interval, so an idle loop reads near 0), and their largest `process.memory.usage` (RSS) and `v8js.memory.heap.used` (bytes), sampled on each flush. No new timer, nothing keeps the process alive, `shutdown()` sends the open window. The release report compares the restarts per day with the days before; memory and loop delay are shown per release. There is no switch to turn it off: it costs one small event per process every 10 minutes, 144 a day, plus one per start (D-087, D-110).
- **Outgoing calls (opt-in):** `ol.captureOutgoing()` once at start-up counts the app's own HTTP calls to other services (the global `fetch` and `http`/`https`, through Node's diagnostics channels) per external host: one `$client_stats` per method, host and status code every stats window, as OpenTelemetry's `http.client.request.duration` histogram (`server.address`, `http.request.method`, `http.response.status_code`, and `error.type`, the error's code such as `ECONNREFUSED`, when a call got no response). **Recorded:** the host name, the method, the status code or error code, the duration to the response headers. **Never recorded:** the path, the query, the port, headers, bodies, credentials or error messages; calls to the OpenLens host itself; more than 50 hosts per window (the rest count as `_OTHER`). A call fails on a 5xx or no response. The release report shows how each dependency moved since the release before; to be alerted, make a rule on `dependency_failures`. Calls made outside `fetch` and `http`/`https` (raw sockets, native gRPC clients) are not seen. Apps on OpenTelemetry send `http.client.request.duration` over OTLP instead (D-090).
- **Data-store time per route (opt-in):** `ol.instrumentPg(pool)` once per `pg` Pool, right after creating it (`lens?.instrumentPg(pool)` keeps it a no-op without OpenLens). Each query made while an `express()` request runs counts on that request's route, with its time, and the time spent waiting for a free connection counts apart, so a saturated pool is not read as slow SQL. With `captureOutgoing()`, the request's outgoing HTTP calls count on its route too, under `http`. Sent on the route's stats point: `store.postgresql.calls`, `.calls_max`, `.time` and `.wait` (seconds), the same per kind for `http`, and the slowest request's own numbers on its exemplar. **Never recorded:** the SQL, its parameters, results or errors. Queries outside a request (scripts, migrations, timers) are not counted. It only measures: arguments, callbacks and results pass through unchanged, and if its bookkeeping fails it reports once to `onError` and stops measuring that pool (D-122).
- **Release:** keep the same release name on both sides. The browser SDK and every server SDK read the host's commit when `release` is not set: `SOURCE_COMMIT`, `GITHUB_SHA`, `VERCEL_GIT_COMMIT_SHA`, `CF_PAGES_COMMIT_SHA`, `RENDER_GIT_COMMIT` or `HEROKU_SLUG_COMMIT`, the first one set, shortened to 12 characters. When none is set, Node falls back to `npm_package_version` and Go to the commit it stamped into the binary (`vcs.revision`); Python, Ruby and PHP send no release.
- **Stats window:** route stats and outgoing calls are counted in windows of 10 minutes by default (runtime health always in 10-minute windows, D-110). The OpenLens server picks the window from its disk budget, hourly: 1 or 5 minutes when the room left after the floor (D-088) holds the extra stats points for 400 days and the busiest project has few active routes, else 10 minutes. It says so in every capture response, `x-openlens-stats-window: 60` (seconds), and the SDK follows it: on the next flush the windows being filled are sent with their own length, and new ones use the new length, aligned on it. Each stats event says its window in `$window_s`, and OpenLens reads any mix of windows, so totals, alert rules and release comparisons do not change with it. To pin one window, pass `statsWindowSeconds: 60`, `300` or `600` to `new OpenLens(...)` (anything else is ignored); it wins over the header (D-091). `GET /api/capacity` (admin) and the MCP `capacity` tool show the window in force and why (`stats_window`).
- **Trace filter** (#959, D-157): with its route stats, the SDK sends one `$trace_filter` per 10-minute window in which a request with a W3C `traceparent` arrived: a Bloom filter of those trace ids (16 KiB, about 22 KB in base64), and nothing else of the requests. OpenLens checks each failed request the browser reported (`$request_failed` with the app's own `trace_id`) against it: **received** (probably: about 0.2 % false positives per filter), **never reached the server** (the network or the device: counted apart on the Errors page, never a regression, never a failing-requests alert) or **unknown** (no trace id, no filter for that time, a full filter, a path that matches none of your routes, a restart, or less than about 12 minutes ago). `express()` notes a request when it arrives, so one that hangs still counts as received; `recordRequest()` notes it when you call it. Uptime monitors' probes are not noted. At most 10 000 ids per window: past it the filter is marked saturated and its absences answer "unknown". The algorithm is below, under [Trace filter algorithm](#trace-filter-algorithm-ol-bloom-1). No switch: an app whose browser requests carry no `traceparent` sends no filter.
- **Volume:** a server sends one batch every 5 s and one stats event per route and status code per window, every 10 minutes by default (and one runtime event per process every 10 minutes, and with `captureOutgoing()` one per host, method and status code), far below the capture limits, whatever the traffic.

### Trace filter algorithm (`ol-bloom-1`)

Any SDK or app that sends route stats can send the trace filter; it must compute it exactly so (D-157), and test against `sdk/trace-filter-vector.json`:

- **Window:** 10 minutes, aligned on multiples of 600 s (UTC), whatever the stats window. One filter per process and window, created when the first request with a valid trace id (32 lowercase hex digits, not all zero, from `traceparent` version `00`) arrives; sent once the window has ended.
- **Filter:** 131 072 bits (16 384 bytes), all zero. Bit `p` is bit `p & 7` (least significant first) of byte `p >> 3`.
- **Hash:** FNV-1a 32 bits over the trace id's 32 ASCII bytes: `h = 0x811c9dc5`, then for each byte `h = ((h XOR byte) × 0x01000193) mod 2^32`. `h1` over the id, `h2` over the id's bytes in reverse order.
- **Positions:** `a = h1 >> 15`, `b = (h2 >> 15) | 1`; for `i` from 0 to 6, set bit `(a + i × b) mod 131072`.
- **Capacity:** after 10 000 ids, add no more and set `saturated: true`.
- **Event:** `{"event": "$trace_filter", "distinct_id": "$server", "timestamp": <window start, RFC 3339>, "properties": {"$filter": "ol-bloom-1", "$window_s": 600, "bits": <the 16 384 bytes in standard base64 with padding>, "n": <ids added>, "saturated": <bool>}}`, in the same `POST /capture` batches as the route stats. Anything else in the properties is dropped; a filter of another shape, or not from `$server`, is not stored.

Use the same `distinct_id` as the browser SDK's `identify()`, so server and browser events belong to the same person. Every SDK's `identify` also takes the account's creation date, its signup (#707): `created_at` in Node, Python (`created_at=`), Ruby (`created_at:`) and PHP (`['created_at' => …]`), `Traits{CreatedAt: t}` in Go, as a date or an RFC 3339 string; it is sent as `$created_at` on `$identify` (a raw `POST /capture` can send that property too). A date in the future or before 1990 is ignored, and the earliest valid one is kept. `seats` (`Traits{Seats: n}` in Go) is the number of seats the account pays, a whole number, sent as `$seats` (#1103). `display_name` (`Traits{DisplayName: n}` in Go) is the name that the pages show beside the id (D-451), and an empty one takes it away (`ClearDisplayName: true` in Go): only when you pass it, never an email address, and only to a server of version 0.22 or later, since an older one would keep it in the event. Success events sent from the server count for the feature map like any other event.

## AI outcomes

What became of one answer of an AI feature (#1101): `shown`, `accepted`, `edited`, `rejected`, `retried` or `abandoned`. Send labels only, never the prompt or the answer: capture drops every other field. With the session id of the request context, OpenLens also reads whether the feature's success event followed.

```js
ol.aiOutcome(userId, "summary", "accepted", { promptVersion: "v3", model: "large", id: answerId, sessionId: req.openlens.sessionId });
```

`ai_outcome(...)` in Python and Ruby (`prompt_version`, `model`, `id`, `session_id`), `AIOutcome(..., AIAnswer{...})` in Go, `aiOutcome(..., [...])` in PHP.

## Server errors in Python, Go, Ruby and PHP

The same `$error` of kind *server* as Node: grouped with the browser's errors, compared per release, and linked to the session and its replay when the browser SDK sent `x-openlens-session`. Report an error where your app or framework handles it, and turn on the crash report once at start-up.

```python
from openlens import request_context
ol.capture_uncaught()  # once: uncaught exceptions, main thread and other threads

try:
    export(entry_id)
except Exception as e:
    ol.capture_exception(e, distinct_id=user_id, route="/entries/<id>", method="POST",
                         **request_context(request.headers))
    raise
```

```go
defer ol.CapturePanic() // in main and in each goroutine: reports the panic, then panics again

if err := export(ctx); err != nil {
    ec := openlens.RequestContext(r.Header)
    ec.Route, ec.Method, ec.DistinctID = "/entries/{id}", r.Method, userID
    ol.CaptureException(err, ec)
}
```

```ruby
OL.capture_uncaught # once: the exception that ends the process

begin
  export(entry_id)
rescue StandardError => e
  OL.capture_exception(e, distinct_id: user_id, route: "/entries/:id", method: "POST",
                          **OpenLens.request_context(request.env)) # a Rack env or plain headers
  raise
end
```

```php
$ol->captureUncaught(); // once: an uncaught exception or fatal error, sent at the end of the request

try {
    export($entryId);
} catch (\Throwable $e) {
    $ol->captureException($e, OpenLens::requestContext($_SERVER) + ['distinctId' => $userId, 'route' => '/entries/{id}', 'method' => 'POST']);
    throw $e;
}
```

In a web framework, call it from the framework's own error-reporting hook (one place for every request) rather than around each call. `request_context` reads `traceparent` and `x-openlens-session` from plain headers, a Rack env or `$_SERVER`. Pass all it returns: for somebody [measured anonymously](#people-measured-anonymously) it holds `anonymous`, and the user id is then not sent.

- **What is sent:** the type and message (`exception.type`, `$message`, 500 characters), the stack trace (4000 characters), the first frame of your own code as `$source` (outside installed packages, the standard library and `vendor/`; the error's group is its message @ this file), the route template and method when given, `trace_id` when the app's OpenTelemetry sent `traceparent`, and the session. The user only when you pass `distinct_id`, otherwise `$server`: [People measured anonymously](#people-measured-anonymously) says when not to pass it.
- **Never in the way:** the call never raises or panics. The same exception object is reported once, also when it is thrown again and ends the process (Go errors are values: each call counts), and one message at most 5 times a minute.
- **Crashes:** Python's own report, Ruby's exit status and PHP's fatal error are kept: OpenLens reports, sends at once, then lets the process fail as it would have. `CapturePanic` panics again with the same value, so `net/http`'s own recovery still answers 500.
- **Route:** pass the template (`/entries/{id}`, `/entries/:id`), never the raw URL: a URL can carry ids and tokens.

## Subscriptions

For an app that sells subscriptions (#1102). Call it from your billing webhooks each time a subscription starts, changes or ends, and OpenLens shows recurring revenue month by month. It needs an **API token** with the `write` scope, best limited to the project (Administration → API tokens). The project key is public, so it cannot write revenue. Keep the token on the server, and give the server's final address as `host`: the token follows no redirect.

```js
const ol = new OpenLens({ host, key, token: process.env.OPENLENS_BILLING_TOKEN, project: "shop" });
await ol.subscription({ account: "acme", subscription: "s_42", plan: "pro", amount: 49.9, currency: "EUR", status: "active", seats: 12 });
```

```python
ol = OpenLens(host=host, key=key, token=os.environ["OPENLENS_BILLING_TOKEN"], project="shop")
ol.subscription(account="acme", plan="pro", amount=49.9, currency="EUR", status="active")
```

```go
ol, _ := openlens.New(openlens.Config{Host: host, Key: key, Token: os.Getenv("OPENLENS_BILLING_TOKEN"), Project: "shop"})
ol.Subscription(ctx, openlens.SubscriptionChange{Account: "acme", Plan: "pro", Amount: 49.9, Currency: "EUR", Status: "active"})
```

```ruby
OL = OpenLens::Client.new(host: host, key: key, token: ENV["OPENLENS_BILLING_TOKEN"], project: "shop")
OL.subscription(account: "acme", plan: "pro", amount: 49.9, currency: "EUR", status: "active")
```

```php
$ol = new \OpenLens\OpenLens($host, $key, ['token' => getenv('OPENLENS_BILLING_TOKEN'), 'project' => 'shop']);
$ol->subscription(['account' => 'acme', 'plan' => 'pro', 'amount' => 49.9, 'currency' => 'EUR', 'status' => 'active']);
```

- **Amount:** what one `interval` (`month`, the default, `quarter` or `year`) costs, seats included, in units of the currency: 49.9, not 4990.
- **Status:** `trialing`, `active`, `past_due`, `paused` or `canceled`. Only `active` and `past_due` count as revenue.
- **Never a card, an address or a name:** any other field refuses the call.
- **Environment:** the client's own, so a test environment stays out of production's numbers.
- **Never in the way:** sent at once, false on any error, never throws. Sending the same state twice adds nothing, so a webhook can be retried.

## People measured anonymously

An app can measure everybody anonymously, and in detail only the people who choose it: that is the [`mode` of the browser SDK](js/README.md#anonymous-or-detailed) (D-295). **The server SDKs do not know who chose what.** They send the user's id each time you give it to them, whatever the mode in the browser, but for one case below. So your app must hold it back: for a person who did not choose the detailed mode, `user` returns nothing, and `distinct_id` is not given.

```js
// `detailedMeasurement` is the choice that your app keeps with the account.
const measured = (user) => (user?.detailedMeasurement ? user.id : undefined);

app.use(ol.express({ user: (req) => measured(req.user) })); // read by expressErrors()
ol.captureException(err, { distinctId: measured(user), route: "/api/entries/:id" });
if (measured(user)) ol.capture(user.id, "invoice_sent");
```

```python
measured = user.id if user.detailed_measurement else None
ol.capture_exception(e, distinct_id=measured, route="/entries/<id>")
if measured:
    ol.capture(measured, "invoice_sent")
```

Same rule in Go (leave `DistinctID` empty), Ruby (`distinct_id: nil`) and PHP (`'distinctId' => null`).

- **The one case is an error of a request that the browser SDK marked** (D-331): in the anonymous mode it sends `x-openlens-session: $anonymous` instead of a session, and the error then names nobody, whatever `user` or `distinct_id` says. This is a safety net, not the rule: a page load and a form carry no header, and there is none on a page where the browser SDK never started to measure (Do Not Track, Global Privacy Control, `consent: "denied"`, `autocapture: false`).
- **An error without a user still counts,** with its route, its release and its trace, under `$server`.
- **`capture`, `feature`, `aiOutcome` and `identify` always name someone.** Do not call them for a person who is measured anonymously: the browser SDK measures what they do. Never give another id in place of theirs, such as a hash of it: it would follow them from one day to the next just as well.
- **Route stats, runtime health and outgoing calls name nobody,** in both modes.

## Forget a person

For an app that must erase what it knows about someone (D-300, D-320). It needs an API token of its own, with the `erase` scope and this one project (Administration → API tokens): it erases people of that project and can do nothing else. Keep it on the server. It is not the key, which is public, nor the `token` of the subscriptions. The OpenLens server must be 0.20 or later: an older one makes no such token, and the call fails.

```js
const ol = new OpenLens({ host, key, eraseToken: process.env.OPENLENS_ERASE_TOKEN, project: "shop" });
await ol.forget(user.id);             // they close their account
await ol.forget(user.id, "withdraw"); // they take back the detailed measurement
```

```python
ol = OpenLens(host=host, key=key, erase_token=os.environ["OPENLENS_ERASE_TOKEN"], project="shop")
ol.forget(user.id)  # or ol.forget(user.id, "withdraw")
```

```go
ol, _ := openlens.New(openlens.Config{Host: host, Key: key, EraseToken: os.Getenv("OPENLENS_ERASE_TOKEN"), Project: "shop"})
err := ol.Forget(ctx, userID, openlens.Leave) // or openlens.Withdraw
```

```ruby
OL = OpenLens::Client.new(host: host, key: key, erase_token: ENV["OPENLENS_ERASE_TOKEN"], project: "shop")
OL.forget(user.id) # or OL.forget(user.id, "withdraw")
```

```php
$ol = new \OpenLens\OpenLens($host, $key, ['eraseToken' => getenv('OPENLENS_ERASE_TOKEN'), 'project' => 'shop']);
$ol->forget((string) $user->id); // or $ol->forget((string) $user->id, 'withdraw')
```

The id is the one you give to `identify` and `capture`. The two reasons do not erase the same thing (D-301):

- **`leave`**, the default: the person closes their account. Their events, their profile, their recordings and the rest of [this list](../docs/privacy.md#rights-of-the-people-you-measure) go, and whatever this id sends later is dropped, for ever. What your team wrote about them, such as a ticket, stays: it is yours to check.
- **`withdraw`**: the person takes back the detailed measurement, and may accept it again later. What they did up to the call goes; what they do after it is kept. **Change the mode first,** in the browser (`openlens.setMode("anonymous")`) and [on your server](#people-measured-anonymously), then call: otherwise both go on sending what they no longer want.

**It returns only when it is done, and throws otherwise.** Nothing goes to `onError`. When OpenLens is busy, away or not finished (no answer, 429, 5xx), the SDK sends the same call again for up to 5 minutes, and waits as long as OpenLens asks. After that, or at once for a mistake such as a wrong token, it throws a `ForgetError` (in Go, it returns one) with:

- `status`: the HTTP status, 0 without an answer;
- `retryable`: true when the same call may work later. False means a mistake to repair in the settings or in the call.

An error means that the person is **not known to be erased**. So call it from a job that is stored and can run again, not from the request where the person clicks, and tell someone when it keeps failing:

```js
async function forgetJob({ userId, reason }) {
  if (reason === "withdraw" && (await choseDetailedAgain(userId))) return; // see below
  await ol.forget(userId, reason); // throws: the queue runs the job again later
}
```

- **Stop once the person accepts again.** A call with `withdraw` erases up to its own moment. A retry that comes after they accepted again would erase what they did since: check their choice before each run of the job.
- **Any call can be sent again.** The answer is the same for someone erased before, or never seen.
- **The person's id is in the address of this call.** The SDK writes it nowhere, nor the token: not in its errors, nor in the outgoing calls that Node counts. What else sees the requests of your server may write it, such as its tracing (OpenTelemetry records the address of outgoing calls) or a proxy's log: leave OpenLens's address out of those. On PHP 8.1, the stack of a `ForgetError` shows the first 15 characters of the id, unless `zend.exception_ignore_args` is on, as in PHP's own `php.ini-production`.
- **Java, or no SDK:** `DELETE /api/projects/{project}/people/{id}/forget?reason=leave` with `Authorization: Bearer <token>` and the id percent-encoded, `/` included. Only a 200 with `{"done":true}` means that it is done. Wait at least 2 minutes for the answer, and send the same call again after a 429, a 5xx or no answer.

## Job check-ins

A cron job, a queue worker or a nightly export that stops running sends no request and raises no error. Make it check in at the end of each run, and OpenLens alerts on the project's channels when a run **failed** (the check-in said `error`) or is **missed**: the job declared its schedule with `expectEvery`, and 1.5 times that gap went by with no check-in. Each alert is sent once and closes with the next check-in that clears it. The jobs are listed on the Uptime page. To be told when a job is late on the schedule OpenLens learned, or slower than usual, add an alert rule (`job_gap`, `job_time`) with your own value.

From a shell script or a crontab line:

```sh
0 3 * * * /opt/app/export.sh && curl -fsS -X POST "https://lens.example.com/check-in/$OPENLENS_KEY/nightly-export"
# a failure, with the run's duration in milliseconds:
curl -fsS -X POST "https://lens.example.com/check-in/$OPENLENS_KEY/nightly-export?status=error&ms=81234"
```

From a server SDK (the key travels in the `X-OpenLens-Key` header, `POST /check-in/<slug>`):

```js
await ol.checkIn("nightly-export", { status: "ok", ms: Date.now() - started });
```

```python
ol.check_in("nightly-export", status="ok", ms=elapsed_ms)
```

```go
ol.CheckIn(ctx, "nightly-export", openlens.CheckInOptions{Duration: time.Since(start)})
```

```ruby
OL.check_in("nightly-export", status: "ok", ms: elapsed_ms)
```

```php
$ol->checkIn('nightly-export', ['status' => 'ok', 'ms' => $elapsedMs]);
```

- **Schedule:** learned, no cron expression to type: the median gap between the last check-ins, once there are four. One long pause or a manual rerun does not move it. A learned schedule is shown and alerts nobody by itself. To declare it, add `expectEvery` (seconds, 10 to 31 days) to a check-in (`expect_every` in Python and Ruby, `ExpectEvery` in Go); `expectEvery=0` goes back to learning.
- **Slug:** 1 to 64 lowercase letters, digits, `_` or `-`. One check-in per job every 10 seconds (a 429 with `Retry-After` beyond); at most 200 jobs per project (remove one on the Uptime page).
- **Never in the way:** the SDK call is sent at once, returns false on any error and never throws. The `curl` line's `-f` makes a refused check-in fail the cron line, so the cron's own mail shows it.
- **Key in the path:** the `curl` form puts the project key in the URL. OpenLens never logs it, but a reverse proxy in front may: prefer the header form (`curl -H "X-OpenLens-Key: $OPENLENS_KEY" -X POST https://lens.example.com/check-in/nightly-export`) when your proxy logs paths.
- **Availability:** jobs are not counted in the Uptime page's availability unless an admin ticks *Count jobs in availability* on the Jobs card. Then each check-in counts as a check and each missed run as a failed one, in the last 24 hours and 7 days.

## Already on OpenTelemetry

An app whose server already exports OpenTelemetry metrics needs no OpenLens SDK for its route stats: point an OTLP/HTTP exporter at OpenLens with one header, the project key. OpenLens reads the `http.server.request.duration` histogram (method, route template, status code) and stores each data point as the Node SDK's route stats, so the routes table, the release report and the alert rules work the same. Data points of health-check routes (see **Health checks are not route stats** above) are accepted and not stored. Resource `service.version` is the release and `deployment.environment.name` the environment. Metrics only: no spans, no traces.

With an OpenTelemetry Collector (protobuf and gzip, its defaults):

```yaml
exporters:
  otlp_http/openlens:          # `otlphttp` in older Collectors
    endpoint: https://lens.example.com   # /v1/metrics is appended
    headers:
      x-openlens-key: pk_your_project_key
service:
  pipelines:
    metrics:
      receivers: [otlp]
      exporters: [otlp_http/openlens]
```

With the Node SDK's `@opentelemetry/exporter-metrics-otlp-http` (JSON), through the standard variables:

```sh
OTEL_EXPORTER_OTLP_METRICS_ENDPOINT=https://lens.example.com/v1/metrics
OTEL_EXPORTER_OTLP_METRICS_HEADERS=x-openlens-key=pk_your_project_key
OTEL_RESOURCE_ATTRIBUTES=service.version=$GIT_SHA,deployment.environment.name=production
OTEL_SEMCONV_STABILITY_OPT_IN=http   # HTTP instrumentations that still emit the old http.server.duration
```

- **Exemplars:** of a point's exemplars, OpenLens keeps the slowest and, for a 5xx point, the first, with their trace id. Of their filtered attributes it keeps only `session.id`; every other attribute is dropped, `user.id` and `enduser.id` included (an exemplar keeps the session, never the user). Put the OpenLens session id (the browser's `x-openlens-session` header) in `session.id` to link a request to its replay.
- **Labels** (D-355): the attribute `openlens.label` on a data point is the label of its requests, with the same rule as in the Node SDK (see **Labels** above): it names a kind of caller or of call, never a person, and anything else counts as `(other)`. It must be an attribute of the metric, not of the span. How to add one depends on the instrumentation, and some have no way to. In Go, `otelhttp` has one, for a handler that it wraps:

  ```go
  // "go.opentelemetry.io/contrib/instrumentation/net/http/otelhttp"
  // "go.opentelemetry.io/otel/attribute"
  labeler, _ := otelhttp.LabelerFromContext(r.Context())
  labeler.Add(attribute.String("openlens.label", "mcp:"+tool))
  ```

  Each different label is one more data point per route and status code in every export, and one more time series wherever else you send this metric: a dozen is fine, a label per customer is not.
- **Both temporalities:** cumulative (every SDK's default) and delta. For cumulative points OpenLens stores the difference with the last point it saw; an app restart (a new start time) starts over, and a retried export adds nothing.
- **Any bucket bounds:** OpenTelemetry's defaults are read as they are; other bounds are folded into them by upper bound, so p95 is never under-reported. Units `s` and `ms` both work.
- **Outgoing calls:** `http.client.request.duration` is read too, as outgoing dependencies per host (#608); its data points need a host in `server.address`.
- **Everything else is dropped and counted:** other metrics come back in the response's `partialSuccess.rejectedDataPoints`. A data point of `http.server.request.duration` needs `http.route`.
- **Limits:** 4 MB per request and 10,000 data points; the capture rate limits apply (one data point counts as one event). OTLP over gRPC is not served: let the Collector convert.

### Java (Spring Boot, Quarkus, Micronaut…)

There is no Java SDK. Route stats come from the OpenTelemetry Java agent, with no code change; events, flags and server errors go through the HTTP API in a few lines. A Java SDK waits for a real Java app to track (#905).

**Route stats with the OpenTelemetry Java agent.** Download the agent jar from the OpenTelemetry Java instrumentation releases and start the app with it:

```sh
curl -fsSLo opentelemetry-javaagent.jar \
  https://github.com/open-telemetry/opentelemetry-java-instrumentation/releases/latest/download/opentelemetry-javaagent.jar

OTEL_METRICS_EXPORTER=otlp \
OTEL_TRACES_EXPORTER=none \
OTEL_LOGS_EXPORTER=none \
OTEL_EXPORTER_OTLP_METRICS_ENDPOINT=https://lens.example.com/v1/metrics \
OTEL_EXPORTER_OTLP_METRICS_HEADERS=x-openlens-key=pk_your_project_key \
OTEL_EXPORTER_OTLP_METRICS_PROTOCOL=http/protobuf \
OTEL_RESOURCE_ATTRIBUTES=service.version=$GIT_SHA,deployment.environment.name=production \
OTEL_INSTRUMENTATION_RUNTIME_TELEMETRY_ENABLED=false \
java -javaagent:./opentelemetry-javaagent.jar -jar app.jar
```

In a container, put `-javaagent:/path/to/opentelemetry-javaagent.jar` in `JAVA_TOOL_OPTIONS` and set the same variables.

- **Endpoint:** give the full URL, `/v1/metrics` included: with `http/protobuf`, this variable is used as is. OTLP over gRPC is not served, so set the protocol explicitly.
- **Key:** the project's public key (`pk_…`) in the `x-openlens-key` header; `Authorization: Bearer pk_…` works too.
- **Metrics only:** traces and logs are turned off. OpenLens reads `http.server.request.duration` (route stats) and `http.client.request.duration` (outgoing calls per host). Every other metric is dropped, counted in `partialSuccess.rejectedDataPoints`, and still counts against the capture rate limits, one event per data point. `OTEL_INSTRUMENTATION_RUNTIME_TELEMETRY_ENABLED=false` turns off the agent's JVM runtime metrics. Other instrumentations that emit metrics are turned off the same way (`OTEL_INSTRUMENTATION_<NAME>_ENABLED=false`), or send the agent to a Collector that keeps only the two metrics OpenLens reads.
- **Release and environment:** `service.version` is the release (keep the same name as the browser SDK's) and `deployment.environment.name` the environment.
- **Routes:** a data point needs `http.route`, the route template (`/entries/{id}`). The agent sets it when the framework exposes the template; a point without it is rejected. Check that your routes show on *Quality › Routes* after the first export.
- **Delay:** the Java exporter sends every 60 seconds by default (`OTEL_METRIC_EXPORT_INTERVAL`, in milliseconds), so routes show up about a minute late. Its default temporality, cumulative, is read as is.
- **Metric name:** HTTP instrumentations built before the stable conventions emit the old `http.server.duration` in milliseconds, which OpenLens does not read. If no route shows up and `rejectedDataPoints` grows, check with your agent version, or set `OTEL_SEMCONV_STABILITY_OPT_IN=http`.
- **Session link:** the agent does not put the OpenLens session in `session.id` on exemplars, so a slow route does not open its replay. That is optional; the server errors below do carry the session.
- **Trace filter:** the agent does not send one, so whether the server saw a failed browser request reads "unknown" (#959). An app that wants it sends `$trace_filter` itself, computed as in [Trace filter algorithm](#trace-filter-algorithm-ol-bloom-1) (`Integer.toUnsignedLong` and `>>>` for the unsigned 32-bit steps; `java.util.Base64`).

**Events, identify and flags over the HTTP API** (Java ≥ 11, `java.net.http`, and any JSON library; Jackson is shown):

```java
import com.fasterxml.jackson.databind.ObjectMapper;
import java.net.URI;
import java.net.URLEncoder;
import java.net.http.HttpClient;
import java.net.http.HttpRequest;
import java.net.http.HttpResponse;
import java.nio.charset.StandardCharsets;
import java.time.Duration;
import java.time.Instant;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

public final class OpenLensClient {
    private static final ObjectMapper JSON = new ObjectMapper();
    private final HttpClient http = HttpClient.newBuilder().connectTimeout(Duration.ofSeconds(5)).build();
    private final String host = System.getenv("OPENLENS_HOST"); // https://lens.example.com
    private final String key = System.getenv("OPENLENS_KEY");   // pk_…
    private final String release = System.getenv("GIT_SHA");

    /** Sends one event in the background. Never throws. */
    public void capture(String distinctId, String event, Map<String, Object> properties, String sessionId) {
        try {
            Map<String, Object> props = new HashMap<>(properties);
            props.put("$lib", "java");
            props.put("$environment", "production");
            if (release != null) props.put("$release", release);
            Map<String, Object> e = new HashMap<>();
            e.put("event", event);
            e.put("distinct_id", distinctId);
            e.put("timestamp", Instant.now().toString());
            e.put("properties", props);
            if (sessionId != null) e.put("session_id", sessionId);
            byte[] body = JSON.writeValueAsBytes(Map.of("sent_at", Instant.now().toString(), "batch", List.of(e)));
            HttpRequest req = HttpRequest.newBuilder(URI.create(host + "/capture"))
                    .timeout(Duration.ofSeconds(5))
                    .header("content-type", "application/json")
                    .header("x-openlens-key", key)
                    .POST(HttpRequest.BodyPublishers.ofByteArray(body))
                    .build();
            http.sendAsync(req, HttpResponse.BodyHandlers.discarding());
        } catch (Exception ignored) {
            // analytics never breaks the app
        }
    }

    /** The user's role and account: what OpenLens slices every KPI by. */
    public void identify(String distinctId, String role, String account) {
        Map<String, Object> p = new HashMap<>();
        if (role != null) p.put("$role", role);
        if (account != null) p.put("$account", account);
        capture(distinctId, "$identify", p, null);
    }

    /** Is a flag on for this user? False on any error. */
    public boolean isEnabled(String flag, String distinctId, String role) {
        try {
            String q = "key=" + enc(key) + "&distinct_id=" + enc(distinctId) + (role == null ? "" : "&role=" + enc(role));
            HttpRequest req = HttpRequest.newBuilder(URI.create(host + "/flags?" + q)).timeout(Duration.ofSeconds(5)).GET().build();
            HttpResponse<String> r = http.send(req, HttpResponse.BodyHandlers.ofString());
            if (r.statusCode() != 200) return false;
            for (var f : JSON.readTree(r.body()).path("flags")) {
                if (flag.equals(f.asText())) return true;
            }
            return false;
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
            return false;
        } catch (Exception e) {
            return false;
        }
    }

    private static String enc(String s) {
        return URLEncoder.encode(s, StandardCharsets.UTF_8);
    }
}
```

`GET /flags` answers `{"flags": [...]}`, the names of the flags that are on for that user, or `503` without `flags` when the server cannot read them now (an app that keeps the last answer keeps it then). It also takes `account`, `plan` and `p.<name>` (a property for the flag's rules, never stored). Use the same `distinct_id` as the browser SDK's `identify()`. This client sends one request per event: an app that sends many queues them and posts one `batch` every few seconds, as the server SDKs do (every 5 s). A job check-in is one call, `POST /check-in/<slug>` with the key in `X-OpenLens-Key` (see [Job check-ins](#job-check-ins)).

**Server errors with Spring MVC:** one `@ControllerAdvice` sends the same `$error` of kind *server* as the other SDKs, with the route template, the trace id and the session:

```java
import jakarta.servlet.http.HttpServletRequest;
import java.io.PrintWriter;
import java.io.StringWriter;
import java.util.HashMap;
import java.util.Map;
import java.util.Objects;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import org.springframework.http.ProblemDetail;
import org.springframework.http.ResponseEntity;
import org.springframework.web.ErrorResponse;
import org.springframework.web.bind.annotation.ControllerAdvice;
import org.springframework.web.bind.annotation.ExceptionHandler;
import org.springframework.web.servlet.HandlerMapping;

@ControllerAdvice
class OpenLensErrors {
    private static final String APP_PACKAGE = "com.example."; // your own code, for $source
    private static final Pattern TRACEPARENT = Pattern.compile("^([0-9a-f]{2})-([0-9a-f]{32})-([0-9a-f]{16})-[0-9a-f]{2}$");
    private static final Pattern SESSION = Pattern.compile("^[A-Za-z0-9_-]{1,100}$");
    private final OpenLensClient ol;

    OpenLensErrors(OpenLensClient ol) { this.ol = ol; } // OpenLensClient registered as a bean

    @ExceptionHandler(Exception.class)
    ResponseEntity<ProblemDetail> onError(Exception e, HttpServletRequest req) {
        if (e instanceof ErrorResponse r) { // a 404, a bad request…: Spring's own answer, not reported
            return ResponseEntity.status(r.getStatusCode()).body(r.getBody());
        }
        try {
            report(e, req);
        } catch (RuntimeException ignored) {
            // reporting never changes the answer
        }
        return ResponseEntity.internalServerError().body(ProblemDetail.forStatus(500));
    }

    private void report(Exception e, HttpServletRequest req) {
        Map<String, Object> p = new HashMap<>();
        p.put("$kind", "server");
        p.put("$message", cut(e.getClass().getSimpleName() + ": " + Objects.toString(e.getMessage(), ""), 500));
        p.put("exception.type", cut(e.getClass().getName(), 200));
        StringWriter stack = new StringWriter();
        e.printStackTrace(new PrintWriter(stack));
        p.put("$stack", cut(stack.toString(), 4000));
        for (StackTraceElement f : e.getStackTrace()) {
            if (f.getClassName().startsWith(APP_PACKAGE) && f.getFileName() != null) {
                p.put("$source", f.getFileName() + ":" + f.getLineNumber() + ":0");
                break;
            }
        }
        // The route template (/entries/{id}), never the raw URL: a URL can carry ids and tokens.
        Object route = req.getAttribute(HandlerMapping.BEST_MATCHING_PATTERN_ATTRIBUTE);
        if (route != null) p.put("http.route", cut(route.toString(), 300));
        p.put("http.request.method", req.getMethod());
        Matcher t = TRACEPARENT.matcher(Objects.toString(req.getHeader("traceparent"), ""));
        if (t.matches() && !t.group(1).equals("ff") && !t.group(2).matches("0+") && !t.group(3).matches("0+")) {
            p.put("trace_id", t.group(2));
        }
        String sid = req.getHeader("x-openlens-session");
        ol.capture("$server", "$error", p, sid != null && SESSION.matcher(sid).matches() ? sid : null);
    }

    private static String cut(String s, int max) {
        return s.length() <= max ? s : s.substring(0, max);
    }
}
```

- **Fields:** the same as the other server SDKs (see [Server errors in Python, Go, Ruby and PHP](#server-errors-in-python-go-ruby-and-php)): `$kind: "server"`, `$message`, `$stack`, `$source` (the first frame of your own code, as `File.java:line:0`; the error's group is its message @ this file), `exception.type`, `http.route`, `http.request.method`, `trace_id`, and the event's `session_id`. Send the user's id instead of `$server` when you have it, never for somebody measured anonymously (their requests say `x-openlens-session: $anonymous`).
- **What it does not do:** the SDKs send one message at most 5 times a minute; this snippet sends every error, and each counts against the capture rate limits. Exceptions outside a request (a scheduled task, a thread) are not seen: report them from your scheduler's error handler or `Thread.setDefaultUncaughtExceptionHandler` with the same payload.
- **Other frameworks:** build the same payload in the framework's own error hook (a JAX-RS `ExceptionMapper` in Quarkus, an `ExceptionHandler` in Micronaut), with the route template it gives.
