# @openlens-obs/web

The browser SDK of [OpenLens](https://github.com/Philippe-arnd/OpenLens): self-hosted product analytics by role, feature and release. **About 11 kB gzipped**, no runtime dependencies, no cookies.

It is the one non-Rust part of OpenLens (`docs/decisions/`, D-003). It has to run inside your own pages.

## Install

**Script tag** (server-rendered apps). The server is wherever the script came from, path prefix included, so the key is the only attribute you need, also behind a proxy on your own domain:

```html
<script src="https://lens.example.com/c.js" data-key="pk_..." data-release="v1.4.2" defer></script>
```

**npm** (SPAs and frameworks):

```sh
npm install @openlens-obs/web
```

```js
import openlens from "@openlens-obs/web";
openlens.init({ host: "https://lens.example.com", key: "pk_...", release: import.meta.env.VITE_RELEASE });
```

Then, once the user is known (and on every page load where they are logged in):

```js
openlens.identify(user.id, { role: user.role, account: user.orgId, plan: user.plan });
```

On logout, call `openlens.reset()`.

Framework recipes (Next.js, Nuxt, SvelteKit, Astro, Remix), strict CSP and ad-blocker proxies are covered in the [wiring guide](https://github.com/Philippe-arnd/OpenLens/blob/main/docs/agents/wire.md). Importing the package on the server is safe: `init` does nothing without `window`.

## What it captures on its own

- **Page views**, including SPA route changes (History API and `#/` hash routes) and back/forward-cache restores. Prerendered pages count only once they are shown.
- **Clicks** on interactive elements, including inside web components (open shadow roots). `$feature` comes from the nearest `data-feature` attribute, inside or around the component, and 3 quick clicks set a `$rage` flag.
- **Form submits**, also inside web components, with the form's name and never its text. Input values are never captured, nor is the text of an element that holds a text area, a list or an editable part, or is inside one.
- **Sessions:** a new one after 30 minutes of inactivity, a UTC day change, a `reset()`, or an `identify` that names another user than the one before. Tabs of the same app share the visitor and the session. An error or a failed request never extends one: after 30 minutes without a click, a touch, a key, the mouse wheel or an event of the app, what the page does on its own is sent without a session.
- **Errors** (`$error`): uncaught errors and unhandled rejections, one per session and fingerprint (message and first stack frame). The same error again in the session is only counted: the count goes out with the next batch, or on page hide, as one more `$error` with `$repeat: true` and `$repeats` (#703).
- **Web Vitals** (`$vital`): LCP, INP, CLS, FCP and TTFB, each rated good, needs-improvement or poor. They belong to the page that was loaded, also when the visitor leaves from another one. Each also says where it comes from, without any text: the element (a short CSS selector, `$el`), LCP's element type, resource path and four parts (`$el_type`, `$res`, `$ttfb`, `$load_delay`, `$load_time`, `$render_delay`), INP's interaction type and three parts (`$input`, `$input_delay`, `$processing`, `$presentation`), and the device class (`$device`). Elements under `data-openlens-ignore` are not named; under `data-openlens-mask`, only their tag names are sent.
- **Failed requests** (`$request_failed`): fetch/XHR 5xx and network errors, sent as path and status only, one per session, method, path and status, then a count as for errors.
- **Scroll depth** (`$scroll`: of the window or, in an app with a fixed layout, of the part that scrolls under the middle of the window; 100 when nothing scrolls) and **form fields** (`$field`, a field left: its name, time spent and whether it changed, never the value).
- **A daily budget** (#702, D-107): above about 2,000 active users a day, only a sample of sessions sends `$vital`, `$scroll` and `$field` and the position of clicks (`$x`, `$y`, `$vw`). The server gives the share with the flags (`sample_rate`), the SDK draws once per session (all tabs agree), and each sampled event carries the share as `$sample`, so counts can be scaled back up. Page views, clicks, submits, features, identify, surveys, errors, failed requests and custom events are never sampled.
- **Environment** (`$environment`), detected from the hostname:
  - localhost → `development`;
  - `staging.` → `staging`;
  - preview hosts → `preview`;
  - anything else → `unknown`: the server's host rules then decide (Settings → Environments), and an unclassified host is never counted as production.
- **Release** (`$release`), from `init`, `data-release`, `<meta name="openlens-release">` or `<meta name="release">`.
- **Build** (`$build`): a short hash of the page's own script and stylesheet URLs. With no release given, the server names each new build `YYYY-MM-DD.N`.

**Delivery:** events are batched every 5 s and on page hide. A failed send (offline, 5xx, 429) is retried with the same event ids. Crawlers and monitoring robots are not captured.

## API

| Call | What it does |
| --- | --- |
| `init(config)` | Start. Config: `host`, `key`, `release?`, `environment?`, `autocapture?`, `consent?` (`"granted"`, `"pending"` or `"denied"`), `replay?`, `mode?` (`"detailed"`, the default, or `"anonymous"`: see [the two modes](#anonymous-or-detailed)), `cookieless?` |
| `identify(id, { role, account, plan, seats, internal })` | Name the user and the dimensions the board slices by. Links the anonymous visit before login. `internal: true` marks the team's own accounts, which the board leaves out by default. `seats` is the number of seats the account pays, when it pays per seat. Safe to call on every page load: `$identify` is sent when it links an anonymous visit, when the id or a trait changed, and otherwise at most once a day. |
| `track(event, props?)` | A custom event, such as a feature's success moment. A property JSON cannot write (a BigInt, an object that holds itself) is left out. |
| `feature(key, props?)` | Mark the use of a feature without a DOM element |
| `feedback(text, { feature?, rating? })` | What the user says: a free text (1,000 characters kept), optionally about a feature key and with a rating from 1 to 5. Shown on the feature's page; the text is removed after 90 days. |
| `search(query, { results })` | A search in your app and how many results it gave. The text is sent only when it found nothing, and removed after 90 days. Call it once per search, not at each key press. |
| `import { aiOutcome }`: `aiOutcome(feature, outcome, { promptVersion?, model?, id? })` | What a person did with an answer of an AI feature: `shown`, `accepted`, `edited`, `rejected`, `retried` or `abandoned`. Labels only, never the prompt or the answer. From a script tag, `openlens.track("$ai_outcome", { feature, outcome, prompt_version, model, interaction })`. |
| `isEnabled(flagKey)` | Feature flag. Synchronous: the last answer is cached, and false before the first one. |
| `reset()` | Forget the user (logout): the next events are those of a new visitor, in a new session. An `identify` with another user's id does the same first. |
| `setConsent(granted)` | The visitor's answer, at any time, also before `init`. `true` starts the capture and sends what was held; `false` stops it and removes what the SDK kept in the browser. Before an answer, use `consent: "pending"`, not `setConsent(false)`. |
| `setMode(mode)` | Measure the person `"anonymous"`ly or in detail (`"detailed"`) from now on, without a reload. Before `init` too: it wins over the `mode` given there. |
| `flush()` | Send queued events now |

Flags are fetched at init, after an `identify` that sends `$identify` and after `reset()`, and only once consent is granted. The active flags travel with every event as `$flags`.

A browser that keeps no id (`cookieless`, or the anonymous mode) gets its flags by its daily visitor id: the answer is the same until midnight UTC, for one address and one browser, before and after the sign-in. The next day it may be another one. A server without a proxy in front does not see the address, and gives everybody the same answer.

## Anonymous or detailed

An app can measure everybody anonymously, and in detail only the people who choose it.

```js
openlens.init({ host, key, mode: user?.detailed ? "detailed" : "anonymous" });
if (user) openlens.identify(user.id, { role: user.role }); // in both modes
// In the settings of the account, when the person changes their choice:
openlens.setMode("detailed"); // or "anonymous"
```

With the script tag, add `data-mode="anonymous"`.

| | `"anonymous"` | `"detailed"` (the default) |
| --- | --- | --- |
| Kept in the browser | nothing | what [Privacy](#privacy) says |
| Who | a visitor id that the server makes and changes every day, and whether somebody is signed in | the user, with what `identify` is given |
| Session replay | none | as set |
| Surveys, mood check | none: the browser could not know that they were answered | as set |

- **Update your OpenLens server first**, to 0.20 or later. An older one takes all the people signed in anonymously for one person.
- **`identify` can stay on every page.** In the anonymous mode it sends no id and no trait, only that somebody is signed in. With `internal: true` it does not even say that, so your team is not counted among the users.
- **Call `identify` as early as you can.** The events that wait to be sent, the first page view among them, then say that somebody is signed in too.
- **An anonymous person counts as a user, for a day.** What needs to know them the next day (retention, churn, roles, accounts) counts the people measured in detail only, and OpenLens says so beside the numbers.
- **Give the right mode to `init` on every page where you know it.** The mode is not kept in the browser: the choice belongs to the account, in your app. When it is known later, call `setMode` then: the page still counts once if its events did not leave yet. The pages seen before it stay those of an anonymous visitor.
- **To detailed:** recording and identification begin with the change. What the person did before is never linked to them.
- **To anonymous:** the recording stops, what was not sent is dropped, and everything the SDK kept in the browser is removed, also what an older version kept.
- **The other open tabs follow**, if they gave a mode too. When a page starts in the anonymous mode, they first send what they did in detail. One that still waits for consent drops it. One that never gave a mode stops when the browser is emptied, as after `setConsent(false)`.
- **Your server must follow the choice too:** give the server SDKs no user id for a person in the anonymous mode ([how](https://github.com/Philippe-arnd/OpenLens/blob/main/sdk/SERVER.md#people-measured-anonymously)). As a safety net, the SDK's requests to your own origin say `x-openlens-session: $anonymous`, and an error of such a request is then sent without its user. A page load carries no header.
- Do Not Track, Global Privacy Control and `setConsent` win over the mode.

## Privacy

- Do Not Track and Global Privacy Control are respected: nothing is sent, even after `setConsent(true)`.
- Page URLs are sent without their query string and fragment, except `utm_*`, `ref` and `gclid`.
- A click on a link says where it leads (`$href`) without query string and fragment, and only for a page: the target of a `mailto:` or `tel:` link is not sent. The first page view says which site the visitor comes from, never the page.
- `consent: "pending"` holds events in the page until `setConsent(true)` is called: nothing is written to the browser, and the server is asked for nothing, not even the flags.
- `setConsent(false)` removes what the SDK kept in the browser: the ids, the traits, the flags, the surveys answered and the unsent requests. The other open tabs stop too. A yes in the same page puts everything back; on a later page, it is a new visitor.
- A link from one of the project's hosts to another (landing page to app, both in the host rules) carries the anonymous id as `_ol=<id>`, added at the click only, for an anonymous visitor with consent; the other host adopts it when it has no history of that visitor and removes it from the address bar. No cookie; never in cookieless or anonymous mode.
- `data-openlens-ignore`: nothing in that subtree is captured.
- **Session replay** is on by default. Once the page is idle and consent is granted, the recorder (`/r.js`, rrweb under MIT) loads from your OpenLens server.
- Not every session is recorded: the server sets a rate for about 300 recordings a day. A session left out keeps its last minute or two in memory and sends it only after an error or a rage click, then records the rest of the session.
- Every input value and every text is masked in replays, in the attributes too (`title`, `alt`, `placeholder`, `aria-label`…); `data-openlens-unmask` shows the text of a subtree (menus, labels). The addresses of links, forms and embedded documents are never recorded, and the page's own address loses its query string and its fragment, except a hash route.
- What a replay records as it is, because the page cannot be drawn or its elements named without it: `id`, `class`, `name`, `type`, `role`, `style`, stylesheets, sizes, the addresses of images and media, and the shapes and colours of SVG drawings. Any other attribute (`data-*`, `onclick`, `hx-*`, those of a custom element) is masked unless it holds one short word (`data-state="open"`: at most 40 characters without a space, and 6 digits). If your app puts personal data there, use `data-openlens-block` on that part. An address in a replay, those written in a style included, keeps its host and its path, and after `#` only one short word (the name of an icon) or the time of a video.
- `data-openlens-mask` masks text, both in replays and in the `$text`/`$href` of clicks. Outside `data-feature`, a click text with an `@` or more than 6 digits in a row is not sent.
- An automated browser (`navigator.webdriver`) sends `$agent` with its events: in production, its sessions are counted apart from people (#1094). A click on a control with no accessible name sends `$unnamed`, a short CSS selector without any text.
- Clicks carry the element's author label as `$label`: its `aria-label` or `title`, or those of its nearest labelled ancestor within 3 levels, cut to 60 characters, never with an `@` or more than 6 digits in a row. It is sent even under a bare `data-openlens-mask`, since the app's authors write it. If your app puts user data in `title` or `aria-label`, use `data-openlens-mask="all"` (masks as before and drops `$label` too) or `data-openlens-ignore` on that part.
- `data-openlens-block` subtrees are not recorded at all.
- `data-openlens-help` on what opens your help (a `?` button, a support widget): its clicks count as help asked for.
- **The mood check** (#1083), only when the project has it on (a person approves it in OpenLens): one question, *How's it going today?*, with three answers, at most once every 30 days in a browser (the time it was last asked is kept in `localStorage`), after a success event or at a quiet moment. It loads `/m.js` from your OpenLens server only then; never in cookieless or anonymous mode, without consent, or after `identify` with `internal: true`. Its answer is a `$mood` event; the optional text after *Not great* is kept 90 days.
- To turn replay off, pass `replay: false` or add `data-replay="off"` to the script tag.

## Develop

```sh
npm ci && npm run build && npm run check   # check = typecheck + size budget
```

`dist/` is committed so that the Rust server can embed `openlens.min.js` without Node. CI fails if `dist/` is stale. Releases are published by `.github/workflows/npm.yml` on `v*` tags.

## License

AGPL-3.0-only, like the rest of OpenLens.
