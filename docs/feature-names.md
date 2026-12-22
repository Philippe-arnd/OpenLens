# Feature names

Plain words first. Generic category terms (funnel, retention, heatmap, feature flag, session replay) are fine. Only the ideas that are specific to the OpenLens method get a name, and those names are our own.

| Name | What it is |
| --- | --- |
| Focus board | Home screen: KPI strip plus ranked insight cards on where the value is and what to work on |
| Feature map | `openlens.features.yaml`, the declared features and roles of an app |
| Value moment | The early behaviour that best predicts a user staying |
| Stick drivers | Features ranked by how much they lift retention |
| Visitors | The board's block for anonymous traffic, shown only when there is some: entry pages and channels with bounce and signup rate |
| All visitors | Everyone who came, logged in or not, shown beside the users in the digest and the portfolio (#950, D-150) |
| Lifecycle | `lifecycle` and the board: visitor → account created → activated → paid → retained, only the stages the data shows, with the visitor → account rate as a lower bound, and the existing users (signed up before the window, active in it) next to the signup cohort |
| Churn points | Last features and steps seen before users go inactive |
| Role gap | A raw role value that the feature map does not match yet |
| Conversion drivers | Features used in free users' first week that lift the share who move to a paid plan within 30 days (#713) |
| Plan gap | A raw plan value that the feature map's `plans:` does not match yet (#712) |
| Used with | On a feature page: the features used in the same sessions, which comes first, and whether the first leads to value in the second |
| Automatic release | A release named `YYYY-MM-DD.N` by the server when a new build fingerprint arrives with no release |
| Time in staging | On the Releases page: from a build's first event in staging to its first in production |
| Release verdict | On the Releases page: healthy, regressed or inconclusive, a release (or its batch) against the 7 days before it (D-162) |
| Release batch | Releases too short to judge alone, joined with the next ones until together they are due, judged as one; a regression names its candidate releases (#1031, D-162) |
| Low confidence verdict | A release verdict on too few sessions to test (#952, D-151): *regressed (low confidence)* or *no regression seen (low confidence)*, from new error groups, Web Vital ratings and sessions with a completed task |
| Solo audience | A project with 2 identified users at most over 30 days (#1002, D-160): every verdict, insight and map read says so first, judges releases on one person's sessions (*solo confidence*) and shows per-person numbers as *not enough people to tell* |
| Server routes | Quality › Routes (#622) and `routes`: requests, 5xx share and response times per server route template, from the server SDK, with a ten-day p95 line and the move since the release before; the Errors page keeps one line and a link |
| Dependencies | Errors › Dependencies (#630) and `dependencies`: the external hosts the backend calls (host only), with calls, failed share and p95 and the move since the release before; in the verdict's Backend group, shown and never judged |
| Runtime health | In `runtime` and `release_report`: process restarts per day, memory (RSS) and event-loop delay per release, from the Node SDK |
| Key action | A server route a feature of the map declares under `server:`; its regression is named in the verdict and its alert is urgent |
| Deploy hook | The project's secret URL that platforms post their deploy notifications to |
| Release notes | On the Releases page and in `release_report`: a release's merged pull requests, read from GitHub and grouped Added, Fixed, Changed |
| Features touched | In a release's notes and `release_report`: the features whose code paths the release's changed files are in; a feature page lists the releases that changed it |
| Verdict write-back | A production release's healthy or regressed verdict written to GitHub: a commit status, a note in the GitHub release, a comment on each pull request and an issue when regressed |
| Delivery | On the Releases page: deploy frequency, lead time, change failure rate and time to restore per environment |
| Map drift | Routes new in the latest release that no feature of the map claims |
| Route slowing down | A next action (#771): a production route slower over weeks, compared week to week across releases, with what was ruled out |
| Data stores | On Quality › Routes and in `routes` (#772): per route and per kind (`postgresql`, `http`), calls per request, share of the time in calls and share waiting for a connection |
| Counted with | On a feature's releases: the map version in force when the release came out |
| Production right now | The status strip at the top of the board: the app, the latest release's verdict, open incidents and the setup left, each in a word |
| Outcomes | On the board, under *Is the product getting better?*: one tile per question (active users, task completion, churn, sessions with errors, page speed, and revenue when there is some), each with what it compares with and, when it has a daily series, its curve over the window and the days before (#1059) |
| Trends | The board card that draws one outcome per whole day (from midnight, today so far), the last days solid against the days before dashed, with the releases marked, a day's values on hover and the same numbers as a table (#1059) |
| What people use most | The board's five most used features: share of the active users, curve, change against the days before and the one signal worth knowing (#1059) |
| Most done tasks | Beside *What people use most*: the features with a success event, by successes reached, with how often their users succeed (#1059) |
| Portfolio | `/portfolio` (linked in the sidebar for a person who can open two projects or more) and `portfolio`: one row per project with its Outcomes, latest release verdict, goals at risk, open incidents and top insight, the ones needing attention first; the weekly digest across projects follows its order |
| Period picker | On the board: the form that picks the last 7 days (the default, D-161), a past release or a date range for the period blocks |
| Release markers | On the board's daily active users chart: a dashed line on the day each release of the period went out, its tooltip naming them, and the count under the title ("3 releases in this period", D-161) |
| Board job | A long period of the board computed in the background after *Run it*: its own page, progress and Cancel, kept an hour for whoever started it |
| Features (board) | One row per feature: adoption, users, completion, uses per user, a mini bar per role and its signals; the unused features too (#618) |
| Signals | On a feature's row: short tags taken from the board's insights (stick driver, churn exit, a role at 0%, finish rate) and "not used" |
| Do they come back? | Weekly retention cohorts |
| Came back | Resurrected users: active again after a gap longer than the churn window |
| Why and what to do | Under a Web Vital that is not good: its worst pages, the likely cause and what to fix first |
| Planned maintenance | A window declared ahead when components are expected down: shown as *under maintenance*, its incidents not announced, its time not counted in availability |
| Announcement | On Uptime (and the status page): what the team says about the app's state, with a level, components and a start and end |
| Incident update | A dated update of an announcement that follows an incident: investigating, identified, monitoring or resolved |
| Pinned notice | The one information announcement shown at the top of the page while it is active |
| Go to… | The sidebar field that opens a section, a feature or a person by typing its name |
| Search (Ctrl K) | The palette over Go to…: every page and a few actions (Invite someone, Set an objective…) by name, from the keyboard or the phone's Search button |
| Availability | On Uptime: time up over time measured per window (24 hours to 365 days, this and last month), time with no check shown as not measured and planned maintenance left out |
| Availability target | One per environment over a rolling 30 days; with it, the error budget (downtime it allows), what is spent and left, and the burn rate |
| Status page | The public, read-only page of a project at `/status/<slug>`: its state, components, 90 daily bars, announcements and planned maintenance |
| Component | A line of the status page: production or a monitored environment, under a public name |
| Instance status page | The public, read-only page of the whole instance at `/status`: one section per project an instance admin selects (among those whose own status page is on), the worst state overall, and their announcements merged and labelled |
| Next actions | The Next actions page (Product › Next actions), `next_actions` and `openlens-cli next-actions`: the findings of the board, the errors, the goals at risk and the feature map's errors in one ranked list, each new, proposed (by an agent), approved, shipped or learned |
| Alert channels | Settings → Alerts and a project's Alerts tab: the webhooks and ntfy topics alerts go to, set once for the instance (inherited by every project) or per project (added to the instance's, or replacing them), each with a masked target, a test and a delivery log |
| Alert routing | *Advanced: which alerts go here*, in a channel's form: the rules, environments, projects (instance channels), minimum severity, resolutions and quiet hours a channel takes; a channel that failed 5 messages in a row is flagged *Alerts failing* |
| Job check-ins | On Uptime: cron and background jobs that report each run; OpenLens learns how often they run and alerts when one is missed, fails or gets slower |
| What users say | On a feature's page and in `feedback`: the `$feedback` users send (a text, the feature it is about, a rating 1 to 5), counted per rating, the texts for admins; "N feedback this week" on the feature's insight cards |
| Accounts | On People › Audience and in `accounts`, when the app sends `account`: each account's known and active users, weekly return, churned users, plan and state (healthy, at risk, inactive), at risk first; accounts under 3 users counted together as small accounts. For an internal tool, an account reads as a team |
| Viewport class | In `pages` and `GET /api/projects/{id}/pages`: a click's device class from the viewport width it was made at, `mobile` (below 768 px), `tablet` (768 to 1023 px) or `desktop` (1024 px and wider), fixed (#961) |
| The week in short | The weekly digest's opening sentences (page, email, `GET /api/projects/{id}/digest`): users, releases, where people struggled (frictions), Web Vitals that got worse against the week before, accounts at risk (never one with fewer than 3 users) and feedback counts (#1064) |
| Session digest | `session_digest`, `replays.digest`: one recorded session as a short timeline of moments (#961, D-154) |
| Dead click | In the session digest: a click on something clickable after which nothing changes within 1 s (no DOM change, new page, scroll, field change, focus move or failed request), read from the recording |
| U-turn | In the session digest: back to the page before within 10 s of leaving it |
| What happened | The replay page's panel (#1061): the session digest as a short story, its frictions and errors, and its moments as links into the player; dead clicks, U-turns and corrected fields are also marked on the player's timeline, and every replay row counts its frictions (dead clicks, rage clicks, U-turns, corrected fields) once derived |
| Frictions | `frictions`, `frictions.list`: the session digest's friction moments (dead clicks, rage clicks, U-turns, corrected fields, idle, errors, failed requests) grouped by page and element across recorded sessions, with a stated sample (#961, D-155); in `insights` as `friction` cards, subject `<page>:<element>` |
| Where people struggle | On the Pages page and a feature's Overview: the friction groups of `frictions.list` over the last 14 days, each with what happened, its page, the recorded sessions touched, its trend and the latest example to watch (#1062); the top groups also rank among the Focus board's *What to focus on* cards (#1060) |
| Since your visit | The Focus board's line above *Production right now* (#1060, D-168): what changed since the viewer's previous visit of the board (new things to look at, releases and whether the newest is worse, goals reached), per dashboard user, project and environment; dismissable |
| Accounts at risk | The Focus board's tile under *Is the product getting better?* when the app sends accounts (#1060, D-117): the accounts at risk of those with 3 users or more, the first two named, smaller accounts never named; in place of the churn rate |
| Feature health | On a feature's page and in `feature_health`, `features.health`: one verdict in words (*Healthy*, *Used but painful*, *Unused*, *Broken*, *Not enough data*) from its adoption, the errors on its pages, where people struggle on it, the speed of its pages (a slow one explained by its cause) and its feedback, with fixed rules (#1062, D-169), or the feature's own targets where the map sets them (#1078, D-173) |
| Sister hosts | The project's other hosts in the same environment (a landing page and its app, from the host rules), between which a link carries the anonymous visitor |
| App maintainer | The team role between viewer and admin (#844, D-134): wires their projects (app address, host rules, feature map, releases, flags, surveys) with their own write token, which may also create a project for them |
| Connect an app | Step 3 of *Get started* (`/setup/app`, #841): the app's name and its addresses with their environment, then the prompt naming the new project and *I sent it to my agent* |
| Create a team member | The second choice of *Who wires your apps?* on *Get started* (`/setup/maintainers`, #857, next to *Wire an app*): invite the people who own the apps' code as App maintainers |
| Projects shared with you | On the *Get started* of an App maintainer or a viewer (`/setup`, #860): the projects an admin gave them, with their role, each one's setup state and its Focus board once it has data |
| Create your sign-in | An invited person's first sign-in (`/welcome/account`, #860): their login link opens it while they have no password and no OIDC identity; they set their password (or use the company account), then continue on their *Get started* |
| Get started | The instance's first setup (`/`, `/setup`, then a compact line atop Projects and the Focus board for admins): your admin account, your coding agent connected, a first app sending events, one app wired (roles, feature map, a release), each ticked by what the server sees. `/setup/agent` makes the agent's token and shows what to paste |
| Setup progress | One project's setup for a person who does not read code (`/p/{id}/setup`, #799): the checklist of `setup.status` in order, who does each step (the coding agent or the person), the app address and the hosts without a rule; it refreshes itself while the agent works. Five required steps in the order they happen (app address, feature map, first event, users with their role, *Release tagged*; #857, #864), an alert channel and *Deploys recorded* among the optional ones. Beside them (under them on a phone), *Now* (what the agent is doing, what waits for you, or done) and *What your agent did*, the dated timeline (#805). Once the five are done: *Go to the Focus board*. |
| Agent status line | The one line the coding agent posts on *Setup progress* to say what it is doing (`post_onboarding_note`, #805, D-131), shown as its own words; the last 20 per project, for 7 days |
| Token owner | On Settings → API tokens and in `tokens`: the team member an API token belongs to (#807, D-127); the token reaches no further than they do, and stops when they are disabled or removed |
| Approval requests | At the top of *Setup progress* and as "N waiting for you" on Get started: a change the coding agent prepared that makes something public or sends data outside (a status page, an alert channel without its key, sending announcements), described in one sentence by OpenLens, with the agent's reason quoted below; an instance admin approves or declines it in one click (#804, D-130) |
| Administration | The admins' area (account menu → *Administration*, `/settings`): Team, API tokens, AI, Alerts, Status page, Storage, Audit log and About, one tab each (#883; formerly *Instance settings*) |
| Interrupted by the visitor | A failed browser request whose page was hidden during it, or that was aborted (#971): counted apart from the failed requests on the Errors page, in the `errors` tool and in churn's friction, never as an error |
| Slow first byte (per page) | In the Pages table's Web Vitals column and under TTFB's *Why and what to do* (#971): where a page's slow first bytes went (visitor's network, connection setup, redirects, proxy or app) |
| Server reach | On the Errors page, in `errors` (`failed_requests.reach`, `failed_requests.recent`) and per route in `routes` (`browser_failed`): whether the server ever saw a failed browser request, from the server SDK's trace filters (#959, D-157): *received* (probably), *never reached the server* (the network or the device, never an error of the app) or *unknown*, never guessed |
| Trace filter | `$trace_filter`: the Bloom filter of the trace ids one server process received in a 10-minute window, sent by the Node SDK with its route stats (#959, D-157) |
| Author label | `$label` of a click (#988, D-158): the `aria-label` or `title` the app's authors gave the element or a near ancestor, sent even under a bare `data-openlens-mask`, never under `data-openlens-mask="all"` |
| Fallback click | A click on an element with no `data-feature` whose feature comes only from its page's route (#988, D-158): named by its element, with `feature_from: "page"`, and listed by map health's `fallback` finding |
| Person story | The top of a person's page and `story` in `user_timeline` (#1063): *At risk of leaving* (or *Left*) with why in a few sentences, by the churn section's rules; plan history, *Came from* (first touch) and *Stage* (lifecycle); *Sessions*, *Errors seen*, *Last seen*; *Latest session* with its frictions (last 14 days); *Features they use* |
| App outcomes | The feature map's `outcomes:` (#1077, D-171): what the app is for, in its users' terms, each with the KPI that measures it; features name the ones they move in `serves`, and cards, next actions, tickets, release reports and goals name the outcome behind what they show. Not the board's *Outcomes* section |
| Expected use | A feature's `cadence` in the map (#1080, D-172): daily, weekly, monthly or occasional, how often it should serve its users. A quiet spell is read against it: an occasional feature, or a monthly one after a month with use, is `quiet`, not `dead` |
| Stage | A feature's `stage` in the map (#1080, D-172): beta, live (the default) or retiring. A beta's drop alone gives a low-confidence release verdict; a retiring feature's success is shown, not judged, and its fall in use raises nothing |
| Users call it | A feature's `says` in the map (#1080, D-172): up to 10 words or short phrases its users call it by, read by Ask and shown on the feature's page; never a name or other personal data |
| Its targets | A feature's `targets` in the map, on its page and in `feature_health` (#1078, D-173): the bar it is held to, each target met, missed or not checked, with the drafts its last 30 days support. Labels: *Task completion*, *Sessions without an error*, *Main content shown, p75*, *Response to a click, p75*, *Mean rating* |
| Handbook | The Handbook page (Product › Handbook), `features.handbook`, `handbook` in MCP and the CLI, `/p/{id}/handbook.md` (#1081, D-174): the product handbook, every feature of the map by area with its purpose, owner, outcomes, stage, expected use, the users' words, targets, health as its page judges it, the latest releases that touched its code and the tickets that name it. The Markdown opens with *Product handbook*. An owner is *routed* when it names one team member (their email, or a display name only they hold), else *not routed*, with why |
| Declared events | A feature's `events` in the map, the card on the Events page and `map_health.declared_events` (#1079, D-175): the map as the tracking plan, each custom event a feature sends with its property names, the *required* ones marked, its events in 30 days and when the last came (*None in 30 days*). Map health's findings: *event_missing* (a declared event stopped arriving, or never came), *prop_missing* (a required property absent or null on more than one event in ten), *event_undeclared* (a custom event no feature declares) |
