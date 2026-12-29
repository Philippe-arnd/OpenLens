// The name of an Express request's route (S31, S32): its template, never its URL.
// Express gives a request the template of the route that matched
// (`req.route.path`), but of the routers in front of it only the text of the
// URL (`req.baseUrl`), and it takes that back when an error leaves a router.
// So `followRouters` names each router as the request enters it.

/** What is known of a request's routers: beside it, since the app owns `req`. */
const FOLLOWED = new WeakMap();

/** A segment that is an id and not a word: a number, a UUID or a hash, a
 * token. For what no parameter names: a router mounted with a RegExp. */
export const ID = /^(?:\d+|(?=.*\d)(?:[0-9a-f-]{16,}|[A-Za-z0-9]{20,}|(?=.*[A-Z])[\w-]{16,}))$/;

/**
 * Follow the routers `req` goes through (Express 4 and 5). Express sets
 * `req.params`, then `req.baseUrl`, when a request enters a router, and
 * `req.route` when a route matches: each router is named with its own
 * parameters, and the route keeps the routers it was found in.
 */
export function followRouters(req) {
  const own = (key) => Object.getOwnPropertyDescriptor(req, key);
  // Followed already, by this copy of the SDK or by something else.
  if (FOLLOWED.has(req) || own("baseUrl")?.get || own("route")?.get) return;
  let { baseUrl, route } = req;
  const at = { mounts: [{ url: "", name: "" }], prefix: "", path: undefined };
  enter(at, baseUrl, req.params);
  matched(at, req);
  // An object made from `req` keeps its own value, as with a plain property.
  const watch = (key, get, set) => ({
    configurable: true,
    enumerable: true,
    get,
    set(value) {
      if (this === req) set(value);
      else Object.defineProperty(this, key, { value, configurable: true, enumerable: true, writable: true });
    },
  });
  Object.defineProperties(req, {
    baseUrl: watch("baseUrl", () => baseUrl, (v) => {
      baseUrl = v;
      quietly(() => enter(at, v, req.params));
    }),
    route: watch("route", () => route, (v) => {
      route = v;
      quietly(() => matched(at, req));
    }),
  });
  FOLLOWED.set(req, at);
}

/** Runs inside Express's own routing, where an error would be the app's: the
 * name of a route is not worth that. */
function quietly(step) {
  try {
    step();
  } catch {
    // the request keeps the name it had
  }
}

/** A route matched, in the routers entered so far. */
function matched(at, req) {
  at.prefix = at.mounts[at.mounts.length - 1].name;
  at.path = req.url;
}

/** `req.baseUrl` is now `value`: a router more, or back to one in front. */
function enter(at, value, params) {
  const url = typeof value === "string" ? value : "";
  while (at.mounts.length > 1 && !url.startsWith(at.mounts[at.mounts.length - 1].url)) at.mounts.pop();
  const last = at.mounts[at.mounts.length - 1];
  if (url === last.url) return;
  let name = "/*";
  quietly(() => {
    name = mountName(url.slice(last.url.length), params, last.params);
  });
  at.mounts.push({ url, params, name: last.name + name });
}

/** A parameter as the URL has it; undefined for what `app.param` put in its
 * place, such as the row it names. Only read: nothing of the app's runs. */
function textOf(value) {
  if (typeof value === "string" || typeof value === "number") return String(value);
  return Array.isArray(value) && value.every((v) => typeof v === "string") ? value.join("/") : undefined;
}

/**
 * A router's part of the URL as its template: the value of each parameter
 * becomes its name, `:orgId` (`*` when it has none). `outer`: the parameters
 * of the router in front, which `mergeParams` gives again. `/*` when a
 * parameter is not in the URL, since `app.param` changed it: what it was
 * stays in the text, and that may be an id.
 */
function mountName(url, params, outer) {
  let text = url;
  try {
    text = decodeURIComponent(url);
  } catch {
    // not encoded as expected: compared as it is
  }
  // Strings are still the URL's text, objects are names.
  let parts = [text];
  // From the end: the parameters of a path come after its fixed part.
  for (const [key, value] of Object.entries(params || {}).reverse()) {
    if (value === undefined || value === "") continue; // an optional part, absent
    const name = /^\d+$/.test(key) ? "*" : Array.isArray(value) ? `*${key}` : `:${key}`;
    const inherited = Boolean(outer) && outer[key] === value;
    // Express gives texts: a number is the app's, maybe not what the URL has.
    const found = replaceLast(parts, textOf(value), { name }, inherited || typeof value === "number");
    if (found === parts && !inherited) return "/*";
    parts = found;
  }
  const named = (part) => part.split("/").map((s) => (ID.test(s) ? ":id" : s)).join("/");
  return parts.map((p) => (typeof p === "string" ? named(p) : p.name)).join("");
}

/** `parts` with the last `value` replaced by `name`: a whole segment first,
 * else (unless `wholeOnly`) a part of one, as in `/v:version`. */
function replaceLast(parts, value, name, wholeOnly) {
  if (!value) return parts;
  for (const whole of wholeOnly ? [true] : [true, false]) {
    for (let i = parts.length - 1; i >= 0; i--) {
      const p = parts[i];
      if (typeof p !== "string") continue;
      for (let from = p.lastIndexOf(value); from >= 0; from = from > 0 ? p.lastIndexOf(value, from - 1) : -1) {
        const to = from + value.length;
        const ends = to === p.length ? i === parts.length - 1 : p[to] === "/";
        if (whole && !(p[from - 1] === "/" && ends)) continue;
        return [...parts.slice(0, i), p.slice(0, from), name, p.slice(to), ...parts.slice(i + 1)];
      }
    }
  }
  return parts;
}

// A readable template for a route declared with a RegExp (Express 5: the
// usual way to mount better-auth, Auth.js or a SPA fallback): a literal
// prefix and a wildcard tail (`^\/api\/auth\/.*`, `^\/api\/auth(\/.*)?$`,
// or `/.*/` for a catch-all) becomes `/api/auth/*`, a catch-all `/*`. Any
// other RegExp is `(regex)`: its source can embed ids, so it never becomes a key.
function regexRoute(re) {
  const src = String(re.source).replace(/^\^/, "").replace(/\$$/, "").replace(/\\\//g, "/");
  const m = /^((?:\/[\w.~-]+)*)(?:\/\.\*|\(\/\.\*\)\?|\/\(\.\*\)|\/?\.\*|\/?\(\.\*\))$/.exec(src);
  return m ? `${m[1]}/*` : "(regex)";
}

/** The template of a route's `path`: of a list, the path that `url` matched. */
function pathName(path, url) {
  if (typeof path === "string") return path;
  if (path instanceof RegExp) return regexRoute(path);
  if (!Array.isArray(path)) return undefined;
  const list = path.flat(Infinity).filter((p) => typeof p === "string" || p instanceof RegExp);
  const at = String(url || "").split("?")[0];
  // `search` leaves the app's RegExp as it was (`lastIndex`).
  return pathName(list.find((p) => (typeof p === "string" ? mayMatch(p, at) : at.search(p) >= 0)) ?? list[0]);
}

/** May `url` be the one that `path` matched? Compares the fixed segments, up
 * to the first optional or wildcard one: the route matched already, this only
 * tells the paths of one list apart. */
function mayMatch(path, url) {
  const segments = (s) => s.toLowerCase().split("/").filter(Boolean);
  const want = segments(path);
  const got = segments(url);
  for (let i = 0; i < want.length; i++) {
    if (/[*?+({]/.test(want[i])) return true;
    if (got[i] === undefined || (!want[i].includes(":") && want[i] !== got[i])) return false;
  }
  return want.length === got.length;
}

/** The route template of an Express request (`/api/entries/:id`), or
 * `(unmatched)`: never the raw URL, which would make one key per id. When
 * no template is found at all (static files, a middleware that answered),
 * `fallback(req)` may name it (`express({ route })`). */
export function routeOf(req, fallback, res) {
  const at = FOLLOWED.get(req);
  let name;
  quietly(() => {
    const path = pathName(req.route && req.route.path, at ? at.path : req.url);
    if (path !== undefined) name = `${at ? at.prefix : mountName(req.baseUrl || "", req.params)}${path}` || "/";
  });
  if (name !== undefined) return name;
  return (typeof fallback === "function" && safeCall(fallback, req)) || (servedStatic(req, res) ? "(static)" : "(unmatched)");
}

/** Did a middleware with no route serve this request as a file
 * (`express.static`): a GET or HEAD answered 2xx or 3xx with a
 * `Content-Type`, or 304 (#861)? A 404 of the final handler is not. */
function servedStatic(req, res) {
  const method = String(req.method || "").toUpperCase();
  if (method !== "GET" && method !== "HEAD") return false;
  const status = Number(res && res.statusCode) || 0;
  if (status === 304) return true;
  if (status < 200 || status >= 400) return false;
  return Boolean(contentType(res));
}

/** The `Content-Type` of a response, "" when it has none. */
export function contentType(res) {
  try {
    return String((typeof res.getHeader === "function" && res.getHeader("content-type")) || "");
  } catch {
    return "";
  }
}

/** Is this a promise, from a function of the app that is `async`? The SDK does
 * not wait for one, so its failure is caught here: Node ends a process whose
 * promise fails with nobody to hear it. */
export function unawaited(v) {
  if (typeof v?.then !== "function") return false;
  v.then(undefined, () => {});
  return true;
}

/** What the app's function says of a request, as a short text. A promise says
 * nothing: its value comes too late. */
export function safeCall(fn, ...request) {
  try {
    const v = fn(...request);
    return v === undefined || v === null || v === "" || unawaited(v) ? undefined : String(v).slice(0, 200);
  } catch {
    return undefined;
  }
}
