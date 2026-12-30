# Key KPIs

OpenLens computes these metrics with no setup. The definitions here are the contract: the UI, the MCP tools and the exports all use them, and a change to one is recorded in [decisions](decisions/README.md). No definition says whether a number is good: that is for you or your agent (D-200).

**Splits.** Every KPI splits by role, environment and release (D-012), account, plan, page and feature. Production is the default.

**Periods.** Home (`board` in the API and the agent tools) reads the last 28 whole days, the last one yesterday, against the 28 days before (D-373), and marks the releases of the period on the daily curve. Today is counted apart. The period starts with the data when these are younger, and there is no comparison until the 28 days before are there too. `window=7d` reads 7 whole days, `window=rolling` the last 7 × 24 hours. The period picker reads one release (from its first event to the next release that took over) or a date range instead (D-060). DAU, WAU, MAU and known users keep their own windows. Alerts, goals and Ask read fixed 7-, 14- and 30-day windows. The digest covers a calendar week, Monday to Sunday in UTC, against the 7 days before: the last full one, another by its Monday up to 12 weeks back, or the current one so far for an app whose first event is in it (D-435). On a large app, the numbers that take long to count (MAU, known users, visitors, revenue, active accounts, which releases went out) can be up to an hour older than the others, and the page then gives their time (D-266). A release never seen before shows the next time Home is computed.

## Roles: defined, matched, tracked

Roles are declared, not guessed.

- **Declared:** the feature map (`openlens.features.yaml`) lists the app's canonical roles under `roles:` (for example `admin`, `manager`, `member`, `guest`).
- **Matched:** each role lists the raw values the app sends in `identify(id, { role })`, exact or with a pattern: `["owner", "superadmin"] → admin`, `"team_*" → member`. The raw value is kept next to the resolved role.
- **Unmatched values** show as `unmatched:<value>`. The Feature map page lists the unmapped roles (`role_gaps` in `insights` too) until someone maps them.
- **Tracked over time:** each event keeps the role the user had *at the time*, and role changes are stored with their date. Reports say which rule they use: "role at event time" (the default) or "current role".
- **Several roles:** the primary role is the first match in the order of `roles:`. The others stay queryable.

## Plans: declared, matched, tracked (SaaS only)

Shown only when the app sends `plan` in `identify(id, { plan })` **and** the feature map declares `plans:` (D-113).

- **Declared:** `plans:` lists the plans **from lowest to highest** (for example `free`, `pro`, `team`). `paid` is true by default, so the free plan must say `paid: false`: nothing is guessed from a name.
- **Matched:** like roles, exact values or `*` patterns, without case; the first plan that matches wins. Raw values are kept.
- **Unmatched values** count as `unmatched:<value>`, in no upgrade or downgrade. Map health (`plan_gap`), the Feature map page and the board's `plans.gaps` list them.
- **Tracked over time:** each event keeps the plan the user had *at the time*, the only rule. Changes are stored with their date (`plan_history`), from capture and from the import.
- **Without `plans:`** the history is still kept on raw values, but upgrades, downgrades, paid and free are unknown and not shown.

| KPI | Definition |
| --- | --- |
| **Upgrades** | Moves to a higher plan in the map's order, or from a free plan to a paid one, read from successive `$identify` plans of each user (90 days read). Counted over the last 30 days against the 30 days before, and per release (the release the user was on when the new plan was sent; the 5 newest). A change within one plan (`pro` → `pro_yearly`) is not a move. |
| **Downgrades** | The reverse: a lower plan, or paid to free. |
| **Free → paid conversion** | Of the free users first seen 30 to 89 days ago whose first plan (within their first week) was free, the share who moved to a paid plan within 30 days of their first visit. `insights { kind: conversion }` compares it by the features used in the first week (docs/agents/analyze.md). |

## Ranges

Each headline rate has its **95% range** (D-240): `<rate>_range`, with `low` and `high` from 0 to 1, in `board`, `kpi_report`, `accounts` and `map_overview`. The dashboard shows it on hover, as a band on the curves, and in the table under them.

- **Which rates:** sessions with errors, bounce rate, the value number, stickiness, churn rate, the two cohorts of the retention line, each release's rates, an account's shares, and the map's coverage, success rates and ladder.
- **Which have none:** means and percentiles (tasks per session or per user-day, session time, Web Vitals), which are not a share of a count.
- **Method:** the Wilson score interval at every size. 2 out of 2 is 100%, with a range from 34% to 100%.
- **Limit:** it takes the counted things as independent. The sessions of one person are not quite, so a range on sessions is a little too narrow.
- **Rankings:** a list ordered by a rate, or by the fall of one, is ordered on the careful end of the range: accounts, and the key actions of the board. 2 out of 2 never comes before 80 out of 100. Lists ordered by a count (features, roles, pages) keep their order.

**Rounding:** a share is written with one decimal under 10% and above 99%, none in between, and reads `0%` or `100%` only when it is exactly that (else `<0.1%`, `>99.9%`). A target reads as it was set, a value just short of it gets the decimals that show it, availability has two or three decimals and reads `100.00%` only without any down time and `0.00%` only without any up time (D-372), and API fields are not rounded.

## What OpenLens sees

A blocked script leaves no trace, so a 20% hole can read as a 20% drop. **Capture coverage** (D-241) is the share of the pages the server served that a browser reported. It is `capture_coverage` in `board`, `kpi_report` and `verify`, and behind the ⓘ of Home's title, page by page in the settings (*Install*).

- **Served:** the requests of the server SDK's route stats for a GET route answered 2xx or 304. **Reported:** the first page view of each page load, on the same routes. A view made by in-app navigation asks the server for nothing and is left out. Both sides include the team and leave no person behind.
- **Which routes are pages:** those a page load matched, in the period or the one before. An API route is never read as an unseen page; `other_routes` counts the routes left out.
- **Per page, per day and overall,** over the board's window and the one before, with the 95% range, the change and its range. Loads are held page by page to what was served, so a cache in front of one page does not hide the hole of another.
- **Unknown without a server SDK,** and `why` says so.
- **Older SDKs** (`older_sdk`): the share of page views from a browser SDK older than the server.
- **Sampling** (`detailed`): the share of sessions that sent their vitals, scrolls and form fields (D-107).
- **Not told apart:** refused consent (nothing is sent after a refusal, not even a count), robots that run no script, and pages a cache answers. `left_out` says it in every answer.
- **Nothing is corrected:** the other numbers stay as received.

## Users

| KPI | Definition |
| --- | --- |
| **DAU / WAU / MAU** | Distinct identified users with at least one event on the day, in the last 7 days or in the last 30 days. Days are the reader's days: their browser's zone, else their *My profile* zone, else UTC (D-137). Robots are never counted: the SDK skips them in browsers, and capture files anything posted with a crawler, link previewer or monitor user agent (a word ending in `bot`, or one of a fixed list of well-known markers, D-150) under the `bot` environment. Sessions made by a browsing agent are counted apart too, under the `agent` environment (D-233). Anonymous visitors are counted separately ("not logged in"); a project that never calls `identify` counts every visitor. It does so until somebody outside the team is identified (D-191), so the test person of `openlens-cli verify` moves no number. Users identified with `internal: true` (the team) are left out of every number unless *Include the team* is ticked (`internal=1` in the API). Events sent before login belong to the user once `identify` links the anonymous id, so a visit that starts logged out is not counted twice. In an app that measures some people anonymously, WAU and MAU are the average of their days: see [below](#people-measured-anonymously). |
| **Signup** | When a person's account was created: the `created_at` the app sent with `identify` or `openlens-cli import` (RFC 3339; the earliest one wins; a date in the future or before 1990 is ignored), else their first `identify` ever. In an internal tool it is the day the colleague joined (D-111). |
| **Stickiness** | DAU / MAU, as a ratio. With people measured anonymously, of the detailed users alone. |
| **Revenue** | The sum of the `revenue` (else `value`) property of the success events declared in the feature map, last 30 days, per `currency`. Amounts on other events are ignored. Currencies are never summed unless the map sets `revenue: { currency: EUR, rates: { USD: 0.92 } }` (fixed rates, no live rates). Per active user: the total over identified users active in the window (#231). |
| **Known users** | Identified users seen in the last 90 days (the team excluded unless asked). The base of the active shares: DAU ÷ known users, and MAU ÷ known users (#217). |
| **All visitors** | Everyone who came, logged in or not: the identified users plus the anonymous visitors, robots, the `$server` pseudo user and (unless asked) the team left out. *Audience* and *Pages* count all visitors, since countries, devices and entry pages matter most for people not logged in; *Breakdown* and *Live* show users and all visitors side by side (D-193). In the API the field is `all_visitors`. The digest gives it next to *Active people* for the week, the portfolio next to *Reach* for the last 30 days (Reach covers 7 days there, D-149; anonymous visitors are counted over 30 days only). *Active people* in the digest, the portfolio's *Reach* and the users of a release are the identified people only, as on the board (D-150). |
| **Sessions by agents** | Production sessions of a browsing agent, in no other number (D-233). An agent is known by a signature the server verified (then it has a name, its host) or by a hint: a signature that could not be verified, or a browser that says it is automated. Their **task success** is the value number below, over these sessions only. An agent that gives neither still counts as a person. |
| **Churn** | A user is *churned* after `churn_after_days` without an event (14 by default; the one optional setting, in the feature map: `openlens-cli features churn-window <days>` or `set_churn_window` changes that line alone, D-420). **Churn** (called churn rate before 0.21) for a period is the number of users active at the start of the period who churned during it, divided by the number of users active at the start. **Resurrected** users (churned, then active again) are reported separately: identified people active in the last 30 days whose previous active day was more than `churn_after_days` earlier, or who had none in the 90 days read (more when `churn_after_days` is over 59) and were first seen before them. A user who sends the map's optional `churn_event` (an explicit cancel) is churned at once. **How long users stay** (the median lifetime, the survival curve, the week of life in which they leave) is measured from their first visit ever, over the users first seen in the last 90 days; the features tried early, the release of arrival and the roles are about the same users (D-275). The curve stops at `followed_days`, the longest time that one of them was followed: until now for someone who is still here, until they left for the others, 89 days at most. Nothing is said of a day after it: the page says *Not known yet*, and the share of a role after 30 days is null in the API. **Churn per day** (D-375) is the same rate as it was at the end of each of the last 28 UTC days that are over, and of the 28 before: someone who comes back is not gone from that day on, and the days before do not change; someone who cancels is gone from the day of the cancel. It needs twice `churn_after_days` of data. **Where people were last seen** is the feature of the last interaction of each person, for those who left and for those who stayed on the last of these days; the shares are of all of them, and three places are listed. **What differs from those who stayed**, the friction before leaving, the last places, the early features, the releases of arrival and who came back read every event of 90 days, so they cover the 90 UTC days that are over and are counted once a day (D-390); the other numbers of the churn report go up to now. |
| **Rhythm** | How often people come back: for each person active on 3 days or more in the last 90 days (UTC days with an interaction), the mean number of days between two active days; the app's is the median over them, with its 95% range (by ranks, from 6 people on). It reads *daily* under 2.6 days, *weekly* under 14.5, else *monthly*, and only when the whole range gives the same one; otherwise it is *not known*, and why. The same per feature, beside the `cadence` the map declares. It proposes windows (7, 28 or 84 days, churn after two of them) and changes no other KPI (D-226). A day rolled up with an older feature map, whose events are gone, counts for the app and not per feature (D-328). A day rolled up before OpenLens kept when people were active, whose events are gone, counts for neither, and `uncounted_days` names it. |
| **Active days** | How many people were active (an interaction) on 1, 2 … N days of the last period, for everyone, per role and feature (those with 3 people at least), or for one account (3 people at least). The period is 7, 28 or 84 whole UTC days ending yesterday, the one that fits the rhythm; 7 when it is not known (D-227). A day rolled up with an older feature map, whose events are gone, counts for everyone and per role, not per feature (D-328). |
| **Growth accounting** | Per period: **new** (no use known before), **back** (after a period or more without use), **stayed** (active in the period before too) and **left** (active in the period before, not in this one). Active − active before = new + back − left, always. Given for the last 12 weeks, 5 periods of 28 days or 2 of 84. **Quick ratio**: (new + back) ÷ left, none when nobody left. The same for accounts (D-227). On the board, `movement` is the same split over its period, in the reader's days and with its filters (#1311). It counts everyone with an event, as the active people of the board do. An app that identifies nobody has no first visit kept: someone whose last visit is over 90 days old is then new. |
| **Weekly retention** | Users grouped by the week of their first visit ever (Monday first, in the reader's zone), which is their first `identify` (not their first event in the window, so a returning user is not a new cohort). The cohort is everyone first seen that week who was active since, with the filters in use. Each cell is the share of the cohort active *k* weeks later. The last column of each row is the current week, still in progress. |
| **Session** | A run of a user's events with gaps of less than 30 minutes. A session also ends at midnight UTC (a fixed rule: projects own no zone), and it counts on the local day it starts in. Errors and failed requests do not extend it: in a tab nobody has used for 30 minutes, they are counted but belong to no session. |
| **Average session duration** | Mean and median of the time from the first to the last event of each session. A session with at most one *interaction* (a page view, click, submit, feature use, survey answer or custom event; `$scroll`, `$vital`, `$identify` and `$error` don't count) is a **bounce**; bounces are left out of the mean and counted on their own. |
| **Tasks performed** | The number of *completed tasks* (see Features): success events of the features in the map, or feature uses when there is no map. Given in total, per person and active day (a person active on 3 days counts 3, visitors included, as their tasks are), and per session. |
| **How people feel** | The mood check's answers (`$mood`, D-177) over the period: the board's window, else the last 7 days. The **net score** is the share of *Great* minus the share of *Not great*, from −100 to +100, always with its 95% range (the adjusted Wald interval with one pseudo-answer per level, never empty, even when every answer is the same). It is given from the first answer: with few answers the range is wide, and the count is beside it. The **answer rate** is the answers ÷ the prompts shown (`$mood_shown`), at most 1. The change against the period before is given in points with its own 95% range (D-215). Counts only: no answer's text (D-178). A release's report gives the share of *Not great* answers before and now, from 3 answers on a side (D-179, D-210). The same score per feature (the answers on its pages, the last 30 days against the 30 before, a signal of feature health), per account (from 3 different people who answered) and per project in the portfolio (D-180). |
| **Value** | The number that stands for value in a period or a release (D-165): **Finished** (see Features) when the map declares success events, else the **share of sessions with a completed task**. Both count a session 30 minutes after its last event (D-252), and are proportions, compared with the two-proportion test. |

### People measured anonymously

An app can measure everybody anonymously and in detail only the people who choose it (D-295). Someone signed in and anonymous has a new id every UTC day, so OpenLens knows how many came each day, not who came back. While there is one in the last 16 weeks, the numbers of people of this app are of three kinds (D-322):

| Kind | Who counts | Examples |
| --- | --- | --- |
| **Of a day** | everybody who signed in, anonymous or in detail | active users today, live, a day of a trend |
| **Over several days** | the same people, as the **average of the days** | WAU, MAU, reach, all visitors, the users of a feature, of a release or of an error, the digest |
| **Following people** | the people measured **in detail** only | known, new and returning users, stickiness, active days, retention, survival, churn, rhythm, growth accounting, lifecycle after the visitor, cohorts, the adoption ladder, accounts, payers, revenue per user |

- **How the average is made:** each person counts once a day, and the sum is divided by the days of the period, less those before the first user (for a number of all visitors, less those before the first events). It is a whole number, at least 1 when somebody came. An error or a release is divided by the days from its first to its last event. On the board and in the release report, a person counts for a release on the day their session started: when it ends after midnight UTC, the list of releases can show a slightly lower number. Shares, rates and changes against the period before are taken from the sums, before any rounding: 10 people a week then 11 are shown as 1 and 2 a day, and 10% more.
- **What says it:** `population`, in every answer with numbers of people: `people` (how many shared detailed usage in the last 30 days), `share_of_daily_users` (their share of the users of a day) and `note`, the words shown on the pages too. These people chose to be measured, so they do not stand for the others. Without anybody anonymous there is no `population`.
- **On a share link**, while fewer than 3 people share detailed usage, or when their number cannot be read, the numbers that come from them alone are left out, and the note says so. The team still sees them.
- **From when to when:** from the first event of somebody signed in and anonymous, robots left out, until the last 16 weeks hold none (D-323). OpenLens looks every hour, then each person counts once again over several days. After a trial, an admin does not have to wait: find the ids with `SELECT DISTINCT distinct_id FROM events WHERE distinct_id LIKE 'cku_%'`, and erase each one (`DELETE /api/projects/{project}/people/{id}/forget`).
- **Who is not a user:** a visitor who is not signed in, and an anonymous member of your team, whose browser does not say that they are signed in. Someone who signs in during the day counts once, as a user.
- **Days are UTC days**, for every reader. *Active users today* is the fuller of today and yesterday, and an alert rule on people over 24 hours counts the same way.
- **A funnel, a path to a success and an experiment** follow someone for one day.
- **Not known for anonymous people:** role, account, plan, recordings, and everything in the third row. People behind one address with the same browser count as one, so an office is counted low.
- **`evidence_compare`, `evidence_budget` and `measure_ticket`** take an anonymous person as another one each day: `people` is higher than the people behind it, and a range can be a little too narrow. Their `note` says so.
- **When the first one arrives**, visitors stop being users if nobody was ever identified, and WAU, MAU, reach and the users of a release fall once, since they become numbers of a day.

## Performance

| KPI | Definition |
| --- | --- |
| **Errors** | Uncaught JS errors and unhandled promise rejections. Reported as an error count, **error rate** (sessions with at least one error divided by all sessions), affected users, and the top error groups, over the period of the page: the last 28 whole days, or the one picked (D-373). Each is split by page, role and feature. The browser SDK sends one error per session and fingerprint and counts the repeats (D-107): the error count is the error events without `$repeat` plus the sum of `$repeats`; the error rate and affected users read sessions and people, so a repeat row (sent in the session of the first) changes neither. |
| **Most frequent errors** | On Home (`top_errors` in `board`, #1313): the three error groups with the most sessions in its period, beside all the sessions with an error. Each has one fact, from the last 90 days of events or the period when it is longer: *Last seen on* a day, when the newest release has traffic and the error was not seen in it; *New in* a release, when the oldest release with the error came out in the period; *Since* that release otherwise; *Since before* the first day read, when it was in the oldest release and the app has older events. Nothing is said when no release tells. The facts are those of the whole environment, whatever the role or release filter. On a large app they are read again every hour at most. |
| **Core Web Vitals** | **LCP**, **INP** and **CLS**, plus **TTFB** and **FCP**, measured in the browser from the W3C Performance APIs. Reported at p75 per page, device class and role, and graded good / needs improvement / poor using the public thresholds. FCP and LCP count only while the page is shown: a page loaded in a background tab sends neither, and a prerendered page counts from its activation. A page drawn without any shift reports a CLS of 0, and a visit where every interaction took under 40 ms reports its first one as INP; a browser that cannot measure one of them sends nothing for it (SDKs before 0.19.1 left out both cases, so their CLS and INP read worse than they were). The p75 leaves out FCP and LCP samples painted more than a minute late (an LCP render delay, or an FCP, over 60 s: older SDKs send them for such tabs, #956). |
| **Performance** | Of the visits that sent LCP, INP or CLS, the share where every measure was good by the public limits (LCP 2.5 s, INP 200 ms, CLS 0.1), with its 95% range and the number of visits (`performance` in `board`, D-374). One slow page is enough for a visit not to be good. A visit that sent no measure is not counted; one that sent a single good one is good, since browsers do not all send the three. A visit over midnight counts once in the period, and on each of its days in the daily values. Each vital is also given on its own, with the p75 of the **worst value of each visit**. This is not the p75 of the Pages page: that one counts page loads, this one counts visits. The period before is absent when one of its days has no value any more. **On a feature** (`features.health`), the same rule is applied to the measures sent on its pages over the last 30 days: per page, and over all of them, where a visit counts once. |
| **Failed requests** | `fetch`/XHR calls answering 5xx or failing on the network, as a rate per page and per feature. Only the URL path and status are captured, never bodies or query strings, with how the request failed (#958): time to failure, whether the page was hidden during it or it was aborted, and the network as the browser says it. A request the visitor or the OS interrupted (hidden or aborted) is **interrupted by the visitor**, never a failure (#971): no alert rule on `failed_requests` counts it, the Errors page and `errors` count it apart, churn's `comparisons` give it its own line, and a server error linked to a session only through such requests says so. |
| **Searches with no result** | `$search` events whose `$results` is 0, sent by the app (D-220), with how many people made them. A search without a number of results is counted as a search only. |
| **Help asked for** | Clicks on an element marked `data-openlens-help`, or on a link to an address the map lists under `help`. The second kind is counted over 30 days: a click then loses its link. |
| **AI answers accepted, edited, rejected, retried, abandoned** | Of the answers of an AI feature with an outcome (`$ai_outcome`, #1101, D-221), the share whose last outcome is that one, with its 95 % range. An answer is one `$interaction` id, or one event without an id; answers only shown are counted apart. **Success followed**: of those with a session, the share whose feature's success event came later in the same session. Two versions are compared by the difference of their shares and its 95 % range (Newcombe). |
| **Page load** | Navigation timing (time to load and time to interactive) at p50 and p75 per page. |

### Sampled events (D-107)

Above about 2,000 active users a day, the browser SDK sends `$vital`, `$scroll` and `$field`, and the position of clicks, from a sample of sessions only: `min(1, 2000 / yesterday's active users)`, the same daily count as replay sampling, drawn once per session. Each sampled event carries the share as `$sample`.

- **Unchanged:** every number that counts people or sessions (DAU, WAU, MAU, sessions, bounces, retention, error rate) does not depend on these events: `$scroll`, `$vital` and `$field` are not interactions, and every session keeps its page views, clicks and submits. A test guards this (`crates/engine/tests/it/sampled.rs`).
- **Scaled:** absolute counts of these events weigh each by `1 / $sample` (no `$sample` is 1): form starts, submits and per-field counts on the Forms page, and the sessions per scroll depth in the page rollups.
- **A form is counted per fill** (D-279): sending it ends a fill, and the next field entered starts another, in the same session or not. Abandonment is the share of the fills that were not sent.
- **Shares and percentiles** (Web Vitals p75, scroll depth reached, form abandonment) need no weight. The number of vital *measurements* shown next to a p75 is the measurements taken, not scaled: it is what the precision depends on.
- **Heatmaps:** clicks are all kept (rage clicks, hotspots, bounces), but their positions are a sample: the click map shows where people click, not how many times.
- **One page's map** (`pages.click_map`) covers the period of the board, 28 whole days by default and 30 days at most, because it reads each click. Per element: the people who clicked it, its clicks, its rage clicks, and the middle of its clicks. **How far** is the share of the visits whose scroll was measured that reached each tenth of the page. **Clicks without effect** are the dead clicks of the recorded sessions, over the last 14 days whatever the period of the page: the answer always gives these days and how many recordings were read. Without a recording it says so, and gives no zero (D-432).
- **Session duration** runs from the first to the last event; in a session left out of the sample, a trailing `$scroll` or `$vital` is missing, so durations of large apps can read slightly shorter.
- **Feature uses** with a map that resolves features from routes count every event on the route, these included (and so do completed tasks when the map declares no success event): above the budget they count fewer such events.

### Web Vitals explained

Generated from `crates/engine/src/vitals.rs`; a test fails when this section and the table differ. Home, Ask and the `vitals` MCP tool all read the same table.

| Vital | What the visitor feels | Good | Poor |
| --- | --- | --- | --- |
| **LCP** (Largest Contentful Paint) | How long until the main content (the largest image or block of text) is on screen: when the visitor feels the page has loaded. | ≤ 2.5 s | > 4.0 s |
| **INP** (Interaction to Next Paint) | How long the page takes to show a response after a click, tap or key press, for about the slowest interaction of the visit: lag. | ≤ 200 ms | > 500 ms |
| **CLS** (Cumulative Layout Shift) | How much the content jumps while the visitor reads, over the worst burst of shifts: the reason people click the wrong thing. | ≤ 0.10 | > 0.25 |
| **FCP** (First Contentful Paint) | How long until anything at all (text, an image, a background) appears: the time the visitor stares at a blank screen. | ≤ 1.8 s | > 3.0 s |
| **TTFB** (Time to First Byte) | How long until the server starts answering the page request: everything else on the page waits for it. | ≤ 800 ms | > 1.8 s |

A vital that is not good opens *Why and what to do* on the Pages page: for LCP, INP and CLS, the pages with the most measurements beyond the good limit in the last 7 days, with their p75 and their count, then the causes and actions below, those of the part that weighs most first. The rating is the published one whatever the sample: read the number of measurements next to it. For LCP without its parts, the first byte is compared with the rest on the pages where TTFB is measured too: when it is the larger, what leads TTFB's breakdown (the connection, redirects, the server side) comes first, else that the first byte is slow, with no cause named.

The SDK also says where each vital comes from (raw facts, no text): the element (a short CSS selector), LCP's resource path and four parts, INP's interaction type and three parts, the element that moved most for CLS, and the device class. When slow measurements of the worst pages carry the parts, the one that weighs most is given with its share and its count (`heaviest_part`), what is known to make it long comes first, and the elements most often behind them are listed:

- LCP waiting for the first byte: The server is slow to send the first byte of the page.
- LCP load delay (the element's resource starts downloading late): The main image is found late: added by a script, lazy-loaded, or queued behind other downloads.
- LCP load time (the element's resource downloads): The main image takes long to download.
- LCP render delay (loaded, not yet drawn): Styles and scripts keep the browser from drawing the page.
- INP input delay (the page is busy when the visitor acts): The page is busy running scripts when the visitor acts.
- INP processing (the event handlers run): The code that answers a click or key press does too much at once.
- INP presentation (drawing the next frame): Drawing the next frame takes long.

**LCP: possible causes and what to do**

1. The main image is found late: added by a script, lazy-loaded, or queued behind other downloads. Preload the main image (or put it in the HTML itself, not added by a script), do not lazy-load it, and give it fetchpriority="high".
2. The main image takes long to download. Make the main image lighter: a modern format, sized for the screen, served from a CDN with long caching.
3. Styles and scripts keep the browser from drawing the page. Inline the styles the first screen needs and defer the scripts it does not need. Render the first screen on the server instead of in the browser.
4. The server is slow to send the first byte of the page. Cache the page's HTML (or put a CDN in front of it), remove redirects, and speed up the server work behind the page.

**INP: possible causes and what to do**

1. The page is busy running scripts when the visitor acts. Split long scripts into small tasks that hand control back to the browser, and load third-party scripts later.
2. The code that answers a click or key press does too much at once. Make the visible change first and move the rest of the work after the next paint (or to a worker).
3. Drawing the next frame takes long. Keep the page's DOM small, do not read layout right after changing styles, and skip rendering off-screen content (content-visibility).

**CLS: possible causes and what to do**

1. Images, videos, ads or embeds arrive without space kept for them. Give every image, video and iframe a width and height (or a CSS aspect-ratio), and keep space for ads and embeds.
2. Content is inserted above what the visitor is reading (banners, late results). Keep the space before the content arrives, or insert it below the visible part or only after a visitor action.
3. Web fonts swap in and re-flow the text. Preload the main fonts and pick a fallback font of the same size (or font-display: optional).
4. Animations move elements by changing their position or size. Animate with transform and opacity only.

**FCP: possible causes and what to do**

1. Styles and scripts in the page head block the first paint. Inline the critical styles, defer or async the scripts, and drop the CSS the page does not use.
2. The first byte of the page arrives late. Speed up the server response first (see TTFB).
3. Text stays invisible until the web fonts load. Preload the main fonts and show a fallback font meanwhile (font-display: swap).

**TTFB: possible causes and what to do**

1. The server does slow work (database, rendering) before it answers. Cache the page's HTML or the slow queries behind it, and measure where the server time goes.
2. Visitors are far from the server. Serve the pages from a CDN or a region closer to the visitors.
3. Redirects run before the page. Link straight to the final address (no http to https or trailing-slash hops).
4. Setting up the connection (DNS, TCP, TLS) takes long: visitors arrive on a cold connection. Keep connections and TLS sessions alive longer, give DNS records a longer lifetime, and serve over HTTP/3 or from a CDN near the visitors. Not the app's code.
5. The visitors' own network is slow (a mobile or weak connection). Nothing in the app to fix: make the first screen lighter so it shows fast on slow networks.
6. The time goes in front of the app (proxy, load balancer), while the app's own routes answer fast. Check the proxy's buffering, its TLS termination and its connection to the app (a cold upstream connection or a sleeping container).

**Where a slow first byte went** (#958): the browser SDK breaks TTFB down into the wait before the request (redirects, service worker, cache), DNS, the connection (TLS included) and the server side (request sent to first byte: the proxy and the app), and sends the visitor's network type and round trip when the browser knows them. Each slow TTFB measurement counts under its largest part: the wait before the request (`redirects`), DNS and the connection (`connection`) or the server side (`server`). `vitals` and the Pages page show, per part, the share and the number of slow measurements it is the largest of, the median parts, the visitors' network types with the median round trip and, when the server side leads and the server SDK sends route stats, the p95 of the app's own GET routes. Nothing names the visitor's network, the proxy or the app (D-253): a server median of 1,400 ms next to routes that answer in 25 ms says that the time goes in front of the app, and the reader says so. Measurements from an older SDK, without the parts, are "unknown": no part is guessed.

**Per page** (#971): the same for each of the 10 pages with the most slow first bytes, in `vitals` (`ttfb.pages`), under *Why and what to do* and in the Pages table's Web Vitals column. A page whose server side leads is put next to the app's GET route that serves it: the route template matching its path (`/products/:id`, `/products/{id}`, a `*` catch-all last), the most specific first. When no route matches, it is put next to every GET route pooled, and the page says so. The parts are read from typed columns written at ingestion (D-153).

## Lifecycle

From a first visit to a customer who stays (D-111). Read over the board's window: the last 28 whole days (D-373), a date range or one release when asked, else the last 30 days. Each stage is shown only when its data exists, with no setting (D-014): an internal tool, where everyone logs in and nobody pays, sees *account created → activated → retained*.

| Stage | Definition |
| --- | --- |
| **Visitor** | Anonymous visitors seen in the window who were never linked to a user, plus the accounts created in the window whose linked anonymous ids were seen in it. Shown when the window has anonymous traffic. In an app that measures some users anonymously, those of an average day (D-341), as in the *Visitors* block. |
| **Account created** | People whose **signup** (see Users) falls in the window and who have an event in it under the filters. |
| **Invited** | Of the accounts created, those whose person sent `invite_accepted` in the window (D-250). Shown when there is at least one. |
| **Activated** | Of the accounts created, those who reached a success event of the feature map (the value moment). Shown when the map declares success events. |
| **Paid** | Of the accounts created, those who pay. When the map's `plans:` declares a paid plan, a person pays when their plan (the plan of their last event in the window) resolves to a paid plan (D-119); a value no plan matches is not paid. Without `plans:`, those with revenue (see Users) on a success event in the window, the fallback. Shown when at least one person of the window pays. |
| **Retained / churned** | Of the accounts created in the window before the churn window started (old enough to judge), those active in the last 7 days, and those inactive for longer than the churn window (`churn_after_days`). Shown for a window that ends now. |
| **Existing users** | People whose signup is **before** the window and who have an event in it under the filters (D-159): *active*, of them *retained* (active in the last 7 days, `retained_7d`) and *churned* (last event older than the churn window). They are in no stage above, which counts a signup cohort. Shown next to the stages, on Acquisition and in `lifecycle` (`existing`, per group with `by`), for a window that ends now. When no account was created in the window, `note` says why ("no signup in this window; N existing users active"), and Acquisition keeps its Lifecycle block while existing users are active. |
| **Visitor → account rate** | Accounts created in the window with at least one linked anonymous id seen in it ÷ (never-linked anonymous visitors of the window + those accounts). A **lower bound**: a signup on another device, after cleared storage or from an email link leaves no link. The upper bound, every account created ÷ (never-linked visitors + every account created), is given with it. In cookieless mode (most visitors carry the server's daily ids, which are never linked) the rate is *not available*. In an app that measures some users anonymously, it is still made from every visitor of the window, each id once, and not from those of an average day (D-341). |

`lifecycle` (MCP and `openlens-cli lifecycle`, `GET /api/projects/{id}/lifecycle`) returns the same numbers as the board for the same filters, optionally per first-touch channel, role, plan (that of the person's last event in the window) or release (`by`).

**Visitors** (`visitors` of the board, on Acquisition, shown only when the window has anonymous traffic, #709): per entry page (the first page view of each anonymous session) and per channel (that page view's landing channel), the top 10 by visitors, with sessions, bounce rate and **signup rate** = visitors linked to an account created in the window ÷ visitors (a lower bound). A session is anonymous when its first event was sent before login: it still counts after its id was linked, and when the visit ends in a signup (#1164). With people measured anonymously, the visitors are those of an average day, and the signup rate is made from the visitors of all the days, each counted once a day. A share link shows the channels only (D-281).

## Acquisition

Where people come from, over the last 90 days (D-037, D-111, D-392). `acquisition` groups them by the channel, source, campaign, site or page (`by`) of their first landing, or of the last one that was not direct (`touch`).

`steps` is the whole project, whatever the grouping:

| Step | Definition |
| --- | --- |
| **Visitors** | People seen in the period and never linked to a user. In an app that measures some users anonymously, those of an average day. |
| **Accounts created** | Users whose **signup** (see Users) falls in the period. `signup_rate` = accounts ÷ (visitors + accounts), a lower bound, made from the visitors before their average. |
| **First success** | Of these accounts, those who reached a success event of the feature map (any feature when the map declares none). |
| **Came back** | Of these accounts, those active on two days or more in the period. |

- Someone who signed up before the period and came back in it is in no step. The rows count them among their `users`.
- An account without a known landing (a mobile app, a page without the script) is in the steps and in no row: `accounts_without_landing` says how many there are.
- By page, the pages are the paths of the Pages screen, at most 200, those that brought the most people first kept (`more_pages`: there are others).
- `names`, by channel, are the campaigns people came from, or the sites when the landing has no campaign: 3 at most, each from 3 people on. `others` counts everybody else of the channel.
- Someone signed in anonymously is in no step and in no row.

## Features

A **feature** is declared in the feature map. A **task** is one use of a feature, from its entry (route, `data-feature` element, or an `openlens.feature()` call) to its `success` event. A task with no success within 30 minutes is *abandoned*.

| KPI | Definition |
| --- | --- |
| **Most / least used** | Ranked by tasks started and by distinct users. By users is the default. Features declared in the map but never used are listed as **unused**. |
| **Adoption** | Distinct users who used the feature, divided by the active users of the same period. Both are users (identified people, D-150), so it cannot pass 100%, and the board equals the `feature_adoption` goal (D-192). |
| **What changed in a feature** | On Home, against the period before (#1312): the share of the active users who used the feature, and the share of its users who reached its success event, each with the difference and its 95% range (Newcombe). `clear` says that the range leaves zero out: it describes the numbers, and is not a verdict. `feature_moves` names the features whose first share grew and fell the most among the clear changes, or none. The range takes the two periods as separate groups; many people are in both, so it is a little too wide. The people who finished are never more than those who used the feature, in either period. With anonymous users the shares are those of the days, and there is no range. A feature that the map did not hold under its key when the period started has no period before, with the reason. |
| **Users of a feature** | On its health and page, map health, the feature map page, per flag and per release: identified people, or every visitor until somebody outside the team is identified (D-191). Its errors and sessions are those of all traffic. A feature only visitors use is said to be so. |
| **Journeys**, **funnels**, **flag cohorts** | Journeys and funnels follow users (D-191); a person who logs in on the way counts from their first anonymous step. A flag cohort compares all sessions with and without the flag, and says how many users they hold. The arms of an **experiment** count all visitors, since an experiment can target people not logged in (D-195), and what each did from their first event with the variant (D-280). |
| **Starts of a session**, **the way to a first success** | In the feature flow (`flows`). A start is the first 2 or 3 features of a session, repeats merged, over the period of the board (30 days at most): a session of three features counts in the start of two as well. The way to a first success covers 90 days whatever the period: the users who finished a feature (its success event), each counted once, at the first time in these 90 days; the features they started in the day before; and the last 3 of them, in order, as one path per person. What fewer than 3 people did is left out, and the answer says so (D-433). |
| **Uses**, **completed tasks** | How many times the feature was used, or its success event reached, by everyone, visitors included: they count actions, not people (D-192). |
| **Task duration** | Time from entry to success. Median and p90 per feature, and per declared step when `steps:` exist. **Longest tasks** ranks features by median duration and points out the slowest step. |
| **Finished** (task completion before 0.21) | Completed tasks divided by started tasks. For the whole app (the *Value* KPI, D-165), a task is started by a session that uses a feature with a success event (once per session and feature) and completed when that session reaches the success event. A session counts 30 minutes after its last event on the feature, since one still open may complete its task yet (D-252). For abandoned tasks, the last step reached is recorded. |
| **Frequency** | Completed tasks per adopting user per week. |

## Accounts

Shown only when the app sends `account` (`identify(id, { account })`): People › Audience › Accounts, `GET /api/projects/{id}/accounts`, `openlens-cli accounts` and the MCP `accounts` tool (D-117). For an internal tool an account is usually a team or a department; the definitions are the same. Production by default; the team's own users (`internal: true`) are left out.

| KPI | Definition |
| --- | --- |
| **Known users** | People identified with the account (its last `account` sent), or people seen with it in the last 60 days when that is more. |
| **Active people** (active users before 0.21) | Known users with an interaction (a page view, click, form, feature use, survey answer or app event) in the last 30 days; **active share** = active ÷ known users. The **previous share** is the same over the 30 days before. |
| **Weekly retention** | Of the account's users active 8 to 14 days ago, the share active again in the last 7 days (none when nobody was). Rolling windows: no time zone. |
| **Churned users** | Users active in the 30 days before and not in the last 30; their share is over known users. |
| **Plan** | The plan most of the account's known users have now (ties: the first by name). |
| **Change** | The active share less the previous share, in points: a fall is negative. |
| **Last activity** | The day of the account's last interaction, within the 60 days read, and the whole days since. |
| **Small accounts** | Accounts with fewer than 3 known users are not listed by name: they are counted together (accounts, users, active users), for privacy and because a share of 1 or 2 people is noise. |
| **How people feel** | The mood check's answers of the last 30 days sent with the account: the people who answered, the answers and the net score with its range (D-178). Shown only when at least 3 different people in the account answered (D-180): under 3, no figure at all. |
| **Invitations** | `invite_sent` and `invite_accepted` of the last 30 days, counted once per `invite_id`, on the account they were sent from (D-250). **Accepted of those sent**: of the invitations sent in these 30 days with an `invite_id`, those accepted since; not available when none carried an id. The app's total counts small accounts too. |
| **Seats** | Used: the known users. Paid: the seats of the account's paying subscriptions (#1102), else the last `seats` the app sent with `identify` in the last 90 days. |
| **Reached a success event** | Known users who reached a success event of the feature map in the last 30 days, and their share of the known users. |
| **Days to 3 members** | From the signup of the account's first member to the signup of its third; none under 3 identified members. |

The last four show only when the app sends invitations or `seats` (section *Teams that grow*, `team` and `invitations` in `accounts`).

OpenLens does not say which account is at risk (D-216). The reader sorts by a column (users by default, active share, change, churned users, last activity or name) and filters by days without activity (`idle_days`) and points of active share lost (`min_drop`). Sorted by a rate, the list reads the careful end of its 95% range (see Ranges), so a small account does not lead on two or three people.

## Delivery

How a project ships, per environment, over a period (the last 90 days by default, 1 to 90 on request; D-068). Shown on the *Releases* page, and returned by `GET /api/projects/{id}/delivery` and the MCP `delivery` tool. A **change** is a succeeded or failed deploy from the deploy hook (D-053) when the environment has one in the period; otherwise a release that reached live (95 % of a day's visitors, D-049) or was rolled back, shipped on its first day with the majority of the visitors. A release already there on the first day read is not a change of the period, since nothing says when it shipped (D-275). A release's **share** counts every visitor, logged in or not, since they all run it; the team is left out, unless nobody else came to the environment (staging). Its **users** are the identified people, and are shown beside *All visitors* (D-194).

| KPI | Definition |
| --- | --- |
| **Deploy frequency** | Changes shipped per week: succeeded deploys, or releases that reached live or were rolled back. |
| **Lead time** | Median time from a release's first commit to live (its succeeded deploy, or its first day at 95 %). The first commit's time comes from the deploy step: `openlens-cli release --commit` (and the `openlens-release` action) reads the author time of the oldest commit of the release's range (`from..commit`) from the app's git history and records it with the release (#633). For a release recorded with its range but without that time (MCP `record_release`, a shallow checkout), the hourly GitHub read of the range (#574, when the project has a GitHub link) gives it instead. Releases recorded without it (no commit, a shallow checkout, the first release of an environment) leave lead time *unknown*, with why. |
| **Clearly better, clearly worse** | On a release compared with other days or another release (D-397): a measure is *clear* when the 95% interval of its difference leaves out zero, and it is better or worse by its definition (fewer errors are better, more people on a feature are better). Neither the size of the change nor the size of the sample is a condition: the interval already holds them. A percentile, a mean and a rate per day have no interval, and are counted apart. The use of a feature that is retiring has no better side. |
| **Change failure rate** | Failed changes ÷ changes. A change fails when its deploy fails, a later deploy reports a rollback (which restores the failed deploys right before it, and otherwise makes the last succeeded one a failure), an older release takes the users back (rolled back), or a finding (D-209) says its release regressed. Without findings the rate counts deploys and rollbacks only, and the card says how many failures come from findings (D-210). |
| **Time to restore** | Median time from a failed change to the rollback that put the previous release back, else to the next shipped change that did not fail. Failures with neither are counted as *not restored yet*. |

## Recurring revenue

Shown only when the app's server records its subscriptions (D-251): People › Revenue, `GET /api/projects/{id}/recurring-revenue`, `openlens-cli recurring-revenue` and the MCP `recurring_revenue` tool. Production by default. Currencies follow the map's fixed rates; those that do not convert stay apart.

| KPI | Definition |
| --- | --- |
| **Recurring revenue** | What the subscriptions that pay (`active` or `past_due`) bring in a month: the amount of one interval ÷ its months. Trials, pauses and canceled subscriptions count for nothing. |
| **Movements** | Per calendar month (UTC), per account, what it paid a month at the end of the month against the start. **New**: it never paid before. **Resurrected**: it had stopped. **Expansion** and **contraction**: it pays more, or less. **Churned**: it stopped. Start + new + resurrected + expansion − contraction − churned = end. An account that starts and stops inside one month is in none. |
| **Quick ratio** | (new + resurrected + expansion) ÷ (contraction + churned). None when nothing was lost. |
| **Net revenue retention** | (start + expansion − contraction − churned) ÷ start. None when nobody paid at the start. |
| **Gross revenue retention** | (start − contraction − churned) ÷ start. |
| **Per account** | What it pays a month now, 30 days ago and at each month's end. Named from 3 known users; the others are counted together. |
| **Accounts that moved** | The accounts whose amount a month is not the one of 30 days ago, the largest change first (D-393). **New**: it never paid before these 30 days. **Back**: it had stopped. **More** and **less**: it pays more, or less. **Left**: it pays nothing any more. With the date its amount last changed, its plan and paid seats now and 30 days ago, its known people and those active in the last 30 days. These are facts side by side, not a cause. An account that moved and came back to the same amount is not listed. Named from 3 known users, also when it left; the others are one total. |
| **First payment** | When the project's first payment was seen in production: a subscription that pays, or a success event with an amount. OpenLens keeps the date, so it lasts longer than the events. |
| **Features of accounts that pay more, and less** | Of the accounts that paid 90 days ago, those that pay more now and those that pay less: how many of each used each feature in those 90 days. Counts, no test. |

## Goals

A goal targets one of the KPIs below (#235, #272). Goals read the fixed windows, except churn, Performance and the active people, which are read as Home shows them (D-388). Their trend is a straight line through the KPI per release when releases give it, else per week (the last 12 weeks), projected to the deadline once there are 3 points. A goal shows its value, target, gap, days left and projection; its status is a fact: *reached*, *missed* (the deadline passed without reaching it), *open* or *not measured* (D-216). The business KPIs (D-119), churn and Performance are offered, in the Goals page, `set_goal` and `goals.set`, **only when their data exists** for the project; otherwise `goals` lists them under `not_available` with why, and setting one is refused with that reason. Higher is better for all of them but churn. `wanted` says the target in words: *8% or less*.

**Against the goal** (D-376): `standing` says how the value stands against the target that you set, and gives a measure its colour. It is not a judgement by OpenLens (D-200, D-253).

- **A share** has its 95% range. `better`: the whole range is on the side you want. `close`: the target is inside the range, its two ends included, so it is too close to call. `worse`: the whole range is on the other side.
- **A number of people** is exact: `better` at the target or past it, else `worse`.
- **`none`:** no value, or a value without a known range (an average, a p75, an amount, or a share whose total is not known).

`goals` gives it for each goal, with the `range` and what the share is out of (`n`). `board` gives it in `goal_standings` for its own measures, over the board's window and filters, so the value can differ from the one of the goal. With several goals on one KPI, the open one with the nearest deadline counts, else the last one that ended.

**Changing a goal** (D-380): `update_goal` changes its target, its deadline or number of releases, its owner and its guardrails. It stays the same goal: its objectives, its baseline and the day it was set do not move. Its KPI cannot change: that is another goal.

**When its time is over** (D-381): the day after the deadline, or once the last of its releases is out, the goal ends with the value of its last day. That value is written once and never changes. `goals` then lists the goal in `past_goals`. When the value of the last day could not be read, the goal ends as *not measured*, and never with the value of another day. Goals that ended do not count toward the 50 of a project, which keeps the last 100. A missed one stays a next action until a person dismisses it, or until its ticket is concluded.

| Goal KPI | Definition | Weekly trend |
| --- | --- | --- |
| Engagement and technical | Sessions with errors, bounce rate, average session, Finished (D-165; goals set on tasks per session before it keep it, new ones cannot), stickiness, DAU, MAU, LCP, INP and CLS at p75, and `success:<feature>` (the share of a feature's users who reach its success event, now and per week), as defined above. | Per release, else per week. |
| **Revenue** (`revenue`) | Revenue (see Users) of the last 30 days, in the map's display currency, or in the single currency events use. Refused when amounts come in several currencies that the map's `revenue:` rates do not convert into one, and when no success event carries an amount. | The revenue of the 30 days ending each week (16 weeks read, plus 30 days). |
| **Recurring revenue** (`recurring_revenue`, #1102) | What the subscriptions that pay bring in a month, as defined above, in one currency. Refused when several currencies brought something in the weeks shown and are not converted into one, and when the app's server recorded no subscription. | At the end of each week, from the first subscription. |
| **Free → paid conversion** (`paid_conversion`) | The free → paid conversion of the Plans section. Needs `plans:` with a free plan and a paid one, and a free user old enough to judge. | Per week of first visit: the share of that week's free users who converted. |
| **Visitor → account rate** (`signup_rate`) | The lifecycle's visitor → account rate over the last 30 days, its lower bound. Needs anonymous traffic, and is refused in cookieless mode. | None: a goal on it shows its gap and *no trend yet*. |
| **Week-1 retention** (`weekly_retention`) | The weekly retention cohorts, as on People › Retention: the share of a weekly cohort of new users active again the week after; the value is the newest cohort whose week 1 is over. Needs one such cohort. | Per cohort week. |
| **Adoption of a feature** (`feature_adoption:<feature>`) | Distinct identified users who used the feature (any event carrying it) in the last 30 days ÷ users active in the last 30 days. Any feature of the map; a key that is not in the map is refused. | Users of the feature in each week ÷ users active that week. |
| **Not great answers** (`not_great`, `not_great:<feature>`, #1124, D-187) | The share of *Not great* among the mood check's answers (`$mood`, D-177) of the last 7 days, whatever the board's period; per feature, among the answers on its pages. Counts only: no text is read (D-178). Lower is better. It needs 3 answers: with fewer in the last 7 days, the last week with 3 stands, and with none it has no value and is not offered. A ticket drafted from what unhappy sessions have in common measures it, per feature when there is one; it compares answers, not sessions (D-211). | Per week, from 3 answers. |
| **Churn** (`churn`, #1327, D-388) | The churn rate of People › Churn and of Home: of the people active at the start of the last churn window (`churn_after_days` of the map, 14 by default), the share who did not come back. Lower is better. Only people measured in detail count: with none, or while nobody was there before the window, it is not available and `goals` says which. | The rate at the end of each of the last 8 weeks. |
| **Performance** (`performance`, #1327, D-388) | The share of visits with every Web Vital good, as defined above, over the last 28 whole days, as on Home. Needs a visit that sent a measure. | Per release, over 16 weeks. |
| **Active people** (`active_people`, #1327, D-388) | The people active in the last 28 whole days, as on Home. With anonymous users, the average of the days. | The people of the four weeks ending each week that is over. |

## What the data allow to say
- **Comparison at any time** (`evidence_compare`, #1095, D-243): the difference between two shares, and the range that holds the true difference however often it is read. The shares are sessions with an error, tasks completed (one task per session and feature with a success event), *Not great* answers, and measurements of LCP, INP or CLS over the *good* limit. Units are counted on all traffic but the team and `$server`; a session counts on its first day, 30 minutes after its last event.
- **Control chart** (`evidence_chart`, #1096, D-244): the same shares per period on a p′ chart, or the users active in each period on an individuals chart. The limits come from the baseline alone. Only whole periods count, from a Monday.
- **Evidence budget** (`evidence_budget`, #1100, D-245): from the traffic of the last 28 whole days, the smallest change a test shows in a number of days, and the days it needs for a given change, with a chance of 80% unless asked otherwise.
- **Adjusted difference** (`adjusted` of a flag's comparison, #1100, D-245): the difference less the part each person's own 28 days before explain (CUPED).
- **Spread**: how many times more a share varies than independent sessions would, because the same people come back. 1 when they do not.

## Where they show up
- **Home** (Focus board before 0.21): the active people, the churn, the sessions with errors and the performance, day by day; what people use; how many decisions wait and the last analysis, or *Not analysed yet*. The rest of the board is on the page that owns it: the findings (Next actions, D-212), the most done tasks (Features), the frictions and Web Vitals at p75 (Pages), the lifecycle and the visitors (Acquisition), the sessions per day and by agents (Audience), *How people feel* (Feedback), the upgrades (Revenue, when the map has `plans:`).
- **Their own pages**, and the whole board that the API and MCP give (`board`, D-263): weekly retention (People › Retention), releases (Releases), journeys (Behaviour › Feature flow, *Paths to success*), flag cohorts (Flags), and the funnel, the journeys and the task duration of a feature (its page).
- **MCP:** `kpi_report { env, role, release, by: role | account | plan | page | feature }` gives the headline KPIs with a 30-day breakdown (users and all visitors per value), and `plans` when the map declares them (`plan_rule: "plan at event time"`). `insights` gives every comparison made (D-218), and `user_timeline` one person's story. The [analysis guide](agents/analyze.md#questions-and-tools) lists the tool for each question.
- **What unhappy sessions met** (`insights { kind: unhappy }`, D-181): in [the analysis guide](agents/analyze.md).
- **Export:** `openlens-cli export` writes the raw events as JSONL, day by day.
