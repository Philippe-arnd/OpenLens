# UI v4: gaps with the code, and the decisions taken

Compared with `release/0.21-next` on 2026-12-30, by reading the code and the markup of the mockups. Nothing was run. A line here may be out of date once its ticket is merged.

## Lots 0 and 1: base and Home

### Gaps

##### Shell and shared parts

- **Menu order.** The mockup has Home, Next actions (with a count), Ask, Releases, Live, Quality, Behaviour, People, Product, then Project settings and Administration at the bottom. The code says "Focus board", has no Next actions entry (it is a tab of Product), and hides Administration in the account menu.
- **Tabs of Product.** Mockup: Features, Goals, Flags, Surveys, Feedback, Handbook, Digest. Code: Feature map, Handbook, Goals, Flags, Surveys, Feedback, Next actions, Tickets, Digest.
- **The sidebar links Projects and Portfolio** are not in the mockup. They move into the project switch and the palette.
- **The page footer** ("map, measure, focus, act, compare") is not in the mockup. It is removed.
- **Page header.** The mockup has one title, one muted line of facts, an ⓘ with the long explanation, and at most three buttons on the right. Many pages print the long explanation on the page.
- **Filters.** The mockup shows two buttons: environment and period. The code has environment, role, release and team, and offers the period on the board only (`with_period`). The other pages read a fixed 30 days (`f.clause(30)`), some 7 or 90, and do not always say so.
- **Default period.** 7 days in the code (`board_window::DAYS`, D-161), 28 in the mockup.
- **The period today is rolling** (now minus 7 × 24 h). The mockup compares whole days and counts today apart.
- **Colours.** The code uses good, bad, warn, info and four decorative tile colours (violet, mint, sky, sun, coral). The mockup gives each colour one meaning. A magenta for "lost" does not exist in the code.
- **Goal colour.** `goals::status` says Reached, Missed, Open or NotMeasured. Nothing says "too close to call". No function compares a goal with the 95% range.
- **Missing shared parts:** measure tile with a small curve and a state icon, big chart with a goal line and release lines, feature line, ring, trend arrow, range line, day squares, list line that opens in place, setting row, segmented choice, ⓘ on hover. `components::sparkline`, `charts::chart`, `page_parts::summary_card`, `glossary::info`, `uptime_views::bars` and `input[role=switch]` exist and are the starting points.
- **Missing icons:** see UI4-0.1.
- **Palette.** The mockup splits "Go to" and "Do", with a hint on each line, the projects and the latest release. The code has places, project actions and admin actions, but no projects.
- **Contrast.** The orange of the mockup (`#c46200`) reaches 4.1:1 on a white card and 3.6:1 on its own 12% tint. That is enough for an icon or a line (3:1), not for normal text (4.5:1).
- **CSS budget.** `app.css` is about 25.3 kB of the 28 kB allowed (gzip). UI v4 has to remove old rules as it adds new ones.

##### Home

- **What the mockup has and the code lacks:** churn per day and churn 28 days before; Performance (share of visits with good vitals) in any form; the count of today, apart; new, back and left for the period, adding up to the change; the place where the people who left were last seen, against those who stayed; the change in use and in completion of each feature with its range; the first release of an error; one chart that changes with the tile.
- **What the code has and the mockup dropped.** Nothing may disappear without a word. UI4-1.9 owns this table.

| Block of the board today | Where it goes |
|---|---|
| App status, open incidents (`now.rs`) | Live, Uptime. An open incident keeps one line at the top of Home, only while it is open |
| Latest release (`now.rs`) | Releases; its line on the chart of Home |
| Key actions, server 5xx line (`now.rs`, `tiles.rs`) | Quality, Routes |
| Setup chip, get-started line | Project settings, Install. The line stays on Home while a required step is missing |
| "Since your visit" (`since.rs`, `board_visit.rs`) | Not drawn in any mockup. Moves to Releases, Timeline |
| Active users tile | Tile "Active people" |
| Task completion tile, most done tasks | Product, Features ("Finished"), and the rings of Home |
| Active accounts tile | People, Audience |
| Churn rate tile | Tile "Churn" |
| Sessions with errors tile | Tile "Sessions with errors" |
| Largest paint p75 tile | Part of "Performance"; the p75 per page stays on Behaviour, Pages |
| How people feel tile | Product, Feedback |
| Revenue, Upgrades tiles; plans | People, Revenue |
| Trends card (4 series) | The big chart. The sessions series moves to Audience |
| Features table, unused features line | "What people use" and Product, Features |
| Frictions (`friction.rs`) | Behaviour, Pages ("Clicks without effect") and Quality, Replays |
| Findings (`findings.rs`) | Next actions; one line at the bottom of Home |
| Goals, tickets, flags in flight (`in_flight.rs`) | Goals, Next actions, Flags |
| Lifecycle, visitors (`lifecycle.rs`, `visitors.rs`) | People, Acquisition |
| Sessions by agents (`agent_visitors.rs`) | Not drawn in any mockup. Moves to People, Audience |
| Capture coverage line and its table (`seen.rs`) | The line in the ⓘ beside the dates; the table in Project settings, Install |
| "This week vs last" button | Product, Digest |
| "Break down" button (`/breakdown`) | The route stays; linked from Behaviour, Events and from the palette |
| Retention link | People, Retention |
| Stopped alert rules notice | Alert rules; it stays as a line on Home, because nobody sees it otherwise |
| Population note, lines for an unread, late or long part | Stay |

##### Where each number of Home comes from

| Number | Source | New computation? |
|---|---|---|
| Active people, per day, period before | `person_day` | No. The window changes |
| People so far today | events of the open day | No (allowed: the day is open) |
| Pages reported by a browser | capture coverage, existing reads | No |
| New, back, left | `person_day`, `persons.first_seen` | Yes, UI4-1.3 |
| Churn, its range | `person_day`, plus the `churn_event` scan | Exists for today only |
| Churn per day, churn before | `person_day` through `spans.rs` | Yes, once a day, UI4-1.2 |
| Last place of the people who left | `person_day.feature`, `last_interaction_ts` | Yes, UI4-1.2 |
| Sessions with errors | `session_day.errors` | No |
| Most frequent errors | scan of `$error` only, kept | Yes, small, UI4-1.5 |
| Performance, per day, before | no daily table today | Yes, new columns of `session_day`, UI4-1.1 |
| Feature users | `person_day` | No |
| Feature users before | `FeatureCurve.before`, five features only | Extended, UI4-1.4 |
| Finished | `success_day` (`completed_users`) | No |
| Finished before | `success_day` | Yes, UI4-1.4 |
| Goal of a tile | goals store | UI4-0.5 |
| Decisions waiting, last analysis | `actions.next`, `analysed.last_analysis` | No |

### Decisions taken

- **[owner] The default period is the last 28 whole days, ending yesterday, in the reader's time zone (D-373, replaces D-161).** The mockup reads "1 to 28 December. 41 people so far today". Four full weeks compare the same weekdays, and closed days can be kept. This changes the default answer of `GET /api/projects/{id}/board`, and so of the MCP tools that read the board.
- **Fixed windows do not follow.** Alerts, goals (D-311), the digest (one week against the week before), Ask (30 days), shared boards that saved a window, tickets and the timeline keep theirs. The portfolio keeps 7 days (D-149). Retention and Acquisition keep 90 days, as their mockups say. A rule that watches must not change because a page did.
- **7 days stays one tap away** in the period menu, with "since a release" and a free range. A choice in the address keeps working.
- **[owner] Two blocks that no mockup draws stay reachable:** "Since your visit" moves to Timeline, "Sessions by agents" to Audience. Removing them would lose a feature nobody decided to drop.
- **Role, release and team filters stay**, behind a third quiet button "Filters" that shows how many are on. The mockup does not draw them, but links and saved addresses use them.
- **[owner] Performance is stored as nullable columns of `session_day` (D-374).** Home may not read raw events, and a new table would cost one more file per day. Values only (milliseconds and shift), no address, no text. The good limits are applied when reading, so a change of the public limits needs no new storage.
- **A visit is "good" when no measure it sent is over the good limit, and it sent at least one.** Safari does not send every measure; asking for all three would remove those visits without a word. The page says how many visits sent a measure.
- **Performance is not the p75 of the Pages page.** One counts visits, the other page loads. Both definitions say so.
- **Churn per day is computed once per closed day and kept, never when the page opens (D-375).** The canvas notes ask for it, and it follows D-328. No new table: the numbers of 56 days are kept with `q.kept()`, so an erasure forgets them.
- **The last place on Home is a feature of the map, or "Outside the features".** `person_day` holds the feature, not the path. Lot 3 should show the same rule on the Churn page, which reads events today.
- **The three errors read the `$error` events and nothing else.** An error text must leave with its events (D-026), so it cannot enter a daily table. A scan held to one event name is already allowed by the guard of `board_reads.rs`. The result is kept.
- **The colour of a tile compares the value on screen with the goal.** A count such as Active people is exact, so it is better or worse, never "too close". With several goals on one measure, the open goal with the nearest deadline is used. The Goals page reads some measures by week today (`goals.rs`): lot 2 has to show the same 28 days, or the two pages give two values for one measure.
- **`goal_standing` is a new field; the state of a goal (`Status`) does not change.** It is a comparison with a goal the owner wrote, not a threshold of ours (D-200, D-253).
- **[owner] New goal measures `churn`, `performance` and `active_people` are public names.** They belong to lot 2, with the Goals page. Until then the tiles without a goal stay blue. UI4-1.1 and UI4-1.2 give them their numbers.
- **[owner] The page is called Home; public names do not change.** The route `/p/{id}`, the API path and command `board`, the MCP tools and the keys in JSON stay. "Focus board" typed in the palette still finds Home.
- **Names on screen:** Churn (not "Churn rate"), Performance, Finished (not "Task completion"), Active people (not "Active users"). "Largest paint" stays only where that one measure is shown.
- **Tickets leaves the menu.** Its route stays, linked from Next actions. "Feature map" is called "Features".
- **The tiles work without a script:** they are radio buttons, all four panels are in the page, CSS shows the checked one. The address `?m=churn` opens a given one.
- **ⓘ opens on click, tap and Enter as a native popover, and on hover with a mouse.** One small script adds hover, because a CSS bubble cannot be closed with Escape (WCAG 1.4.13). Without the script, the click still works.
- **Orange text is darker than the mockup in light mode.** Text must reach 4.5:1. The mockup orange stays for icons, lines and fills.
- **Red has three uses, all in the Principles:** worse than the goal, an error happened, an action that cannot be undone. Each comes with an icon or a word, never the colour alone.
- **The logo stays the one of today.** The mockup only sketches it.
- **[owner] Home stops computing what it no longer shows, the API keeps it.** The blocks move from the first part of the board to `Detail` (D-263), read on demand. A caller of the API that asks for the whole board still gets every key.

## Lot 2: Next actions and Goals

### Gaps

In the mockup, not in the code:

- **Undo.** There is no way back from a decision. No command, no route. The `decisions` table is a journal where a line is never changed (D-235).
- **A question as a title.** Today the title is built by `headline()` ("Feature Reports: broken"). A proposal has no title, no amount of work, no expected value and no date. `Prediction` holds only direction, size and confidence.
- **Three facts with a change tag, and a curve.** `Finding.evidence` is a list of sentences. The numbers exist when a finding is recorded (`findings::Number`), but `noted::said` turns them into text.
- **Expected next to happened.** `tickets.measure` can compare before and after, but it reads raw events for up to 90 days on each side. Nothing is stored each day, so a history page cannot use it as it is.
- **"n of m were right".** `Calibration` has `judged` and `brier`, not the count of right ones.
- **Reasons in one tap.** The reason is free text only.
- **Range and colour on a goal.** `GoalRow` has a value and a status, no 95% range and no sample size.
- **Goal KPIs.** Churn exists (`ChurnLine`) but is not a KPI. The share of good visits (performance) does not exist anywhere. "Finished" for a feature **does** exist: it is `success:<feature>`.
- **Change a goal.** Only set and delete exist.
- **Past goals.** Only objectives are archived. A goal past its date stays in the list until a person deletes it.
- **Count in the menu.** The count needs the full board today. That is too slow for every page.
- **"The next analysis runs tomorrow at 09:00".** OpenLens does not know this: the agent runs on its own schedule (D-200). Not built.
- **"Watch 3" sessions.** No list of sessions is kept behind the number of a finding. Not built; see UI4-2.3.

In the code, not in the mockup, and where it goes:

- Free text for a dismissal: stays, as "Another reason" in the same panel.
- A person's own prediction in the Approve form (D-235): page of the recommendation.
- Brier score: API, CLI and MCP only.
- What the agent answered after "Ask for more", and the "waiting for an answer" state: open part of the card.
- Actions beyond the first five (`more`): one line under the cards.
- Tickets recorded without a decision: History, "Filed without a decision".
- GitHub repository and token form of the Tickets page: Project settings, Install.
- Standing orders and their runs: Alert rules, last section.
- Subtraction review: a "Remove X?" card comes from the agent. The list of what each feature costs belongs to Features (lot 3).
- Goals: trend chart, projection, "What moved it", guardrails, owner, deadline in releases, app outcomes, Remove: line of the goal, opened in place. "Not available as goals here" with the reason: under "All measures". Objectives and past objectives: below, as today.

### Decisions taken

1. Decision taken: undo is a new command `actions.undo`, for people on the dashboard only, because `approve` and `dismiss` have no API route and no MCP tool on purpose (D-114). An agent must not undo a person's decision. **[owner]** (new command)
2. Decision taken: undo puts the action back exactly as it was before, and the journal gets one more line `undone`; the old line stays. This keeps D-235 ("a line is never changed"). `learnings.list` no longer counts the undone decision as tried or dismissed. **[owner]** (data)
3. Decision taken: the agent's prediction stays after an undo, because it came with the proposal. A person's own prediction stored by the same approval is removed, because that approval no longer exists. This is a small exception to D-235. **[owner]** (data)
4. Decision taken: an approval cannot be undone once a ticket is recorded. OpenLens opens no issue (D-166), so it cannot close one. The page says so and links the issue.
5. Decision taken: no time limit on undo. A dismissal can be undone as long as it hides the action, an approval until a ticket is recorded. The bar on the page stays until the next page load; it does not use `toast.js`, which hides after 5 seconds.
6. Decision taken: the four answers are four submit buttons that send their words as `reason`. The engine keeps free text, so the API of the journal does not change and old reasons stay readable.
7. Decision taken: each card form keeps its own `seen` mark (D-325), including each answer of the Dismiss panel. If the proposal changed meanwhile, nothing is saved and the person comes back to that same card.
8. Decision taken: the five cards are all in the page and links move between them (`#card-…`), because this works without JS and without a reload. Swipe never decides.
9. Decision taken: "The next analysis runs…" is dropped; the last analysis is shown instead.
10. Decision taken: a proposal gets optional `title`, `work`, and an expected `metric`, `value` and `by`. Without them the card shows what it shows today. **[owner]** (API and MCP fields)
11. Decision taken: state words in History are facts: "Better than expected", "Too close to call", "Below what was expected", "Under way", "Dismissed". "Worked" and "Did not work" are verdicts, which D-200 and D-253 do not allow. The agent's conclusion is shown next to it, named as the agent's.
12. Decision taken: "n of m were right" replaces the Brier score on screen. It counts the agent's judged predictions whose recorded conclusion matches the direction. `brier` stays in the API and MCP, and `right` is added. **[owner]** (API field)
13. Decision taken: the "now" value of History is computed once a day and stored, never when the page opens. **[owner]** (new stored data, numbers only, no person)
14. Decision taken: the Tickets page goes away and its address redirects to History. The commands, API, CLI and MCP tools stay. **[owner]** (removes a page)
15. Decision taken: a person can record an issue by hand on the page of a recommendation, with the existing `tickets.record`. D-166 already plans this.
16. Decision taken: a proposal can say `retire: true`, so that approving "Remove X?" leads to a real `retire` ticket. Today that link is lost. **[owner]** (API and MCP field)
17. Decision taken: the subtraction review keeps its own windows (effort over 60 days, value over 30) and says them. The 28-day default is for pages with a period.
18. Decision taken: the new KPIs are named `churn` and `performance`. Both are absent, with the reason, when they cannot be measured. **[owner]** (public names)
19. Decision taken: no new KPI for "finished". The page says "X, finished" for `success:<feature>`. The engine label "Success rate of X" does not change, because `label_is_share` and `of_people` match labels stored in archived objectives.
20. Decision taken: changing a goal is a new command `goals.change` that keeps the id, because objectives and guardrails refer to it. **[owner]** (API and MCP)
21. Decision taken: a goal past its date keeps the value of its last day and moves to "Past goals". It no longer counts toward the 50 goals. A missed one stays a next action until a person decides. **[owner]** (data)
22. Decision taken: a KPI without a range (daily users, p75, revenue…) is shown in neutral ink with words, no colour (D-253).
23. Decision taken: with several goals on one KPI, the one with the nearest date gives the colour, on Goals and on Home.
24. Decision taken: "Without a goal" shows the four measures of Home first, then the most used features. The rest is behind "All measures".

## Lot 3, first half: people and money

### Gaps

**All six pages**
- A person has no name in OpenLens: `openlens_meta::Person` holds an id, a role, an account, a plan and dates. The mockups show first and last names. The app must show the id that the app sends (`tables::user_cell`).
- The mockups draw a period button on five pages. Today these pages have a fixed window (`with_period: false`): 30 days for Errors, Audience and one-off revenue, 90 for Churn, Retention and Acquisition.
- The mockups say nothing about anonymous mode. The server adds the note to these pages (`crates/server/src/population.rs`, `PAGES`; Errors, Churn, Audience, Retention, Acquisition and Revenue are all in it). New pages must be added to that list.
- Three files are close to the limit of 1,000 lines: `ui/src/manage.rs` (995), `server/src/web.rs` (964), `server/src/explore.rs` (945). New code goes in new files.

**Errors**
- Drawn, absent: the curve of sessions with errors with its goal, the sentence "x sessions of y", the lists *Still happening* and *Gone*, first seen beside the release, browsers, three sessions to watch, "Copy for your agent", the link to a recommendation.
- `first_seen` is the first time **in the 30 days read**, not ever. The mockup shows dates months old.
- `$error` holds no browser: `$browser` is added to `$pageview` only (`server/src/audience.rs`, `enrich`).
- There is no engine command for errors: the page and the API call `error_groups_of` directly, against rule 10.
- "Not seen for 7 days or more" is a limit of ours (D-200, D-253).
- In the code, not drawn: the origin tabs (all, browser, server), roles, releases, the count of occurrences, the last user, the browser sessions of a server error, failed requests and whether the server saw them, the line on server routes, the dependencies.

**Churn**
- Drawn, absent: churn per day with the period before. The board has only one value (`ChurnLine`, with `churn_rate_range`).
- The mockup uses one total, 18, for the rate and for *When they leave*. In the code these are two groups: the rate counts the last churn window; `leave_week` counts only people who **arrived** in the 90 days (D-275).
- The mockup opens on "Quiet 7 days or more". D-217 refuses a default limit.
- In the code, not drawn: the suggested churn window, net change, median lifetime, churned per week, friction table, *Watch one* per last place, exports, control group, win-back flags with results, features tried early, by release, by role, who came back, exit survey.

**Audience**
- Drawn, absent: the list of people, its search and its four filters. No command lists people: not found in `crates/engine/src/commands`.
- `use.shape` gives 8 periods of a week; the mockup draws 12.
- "The last week is Christmas" cannot be written by the server: OpenLens knows no holiday, and this is a cause.
- In the code, not drawn: map, devices, browsers, systems, languages, screens, accounts, teams.

**Retention**
- All the numbers exist. The cards must be drawn again, and *The shape of use* leaves for Audience.
- The note says that the cohorts take 7.9 s and must be made once a day. That time is the one of 0.19.1. With D-328 it is 1.3 s.
- In the code, not drawn: "used by", the word for the rhythm, the reason why it is not known, days not counted.

**Acquisition**
- Drawn, absent: the four steps for the same accounts, grouping by first page, the names under each channel.
- *Reached* and *came back* count all known users of the 90 days, not only the accounts created in them. The mockup divides them by the accounts created.
- In the code, not drawn: Source and Referrer tabs, visitors never linked, signup rate, churned. The AI and internal channels are not drawn either.

**Revenue**
- Drawn, absent: why an account moved (seats, plan, date), sorted by change, with its active people. `AccountRevenue` has the amounts only. `SubscriptionChange` has the seats, plan and dates; `accounts.list` has the active people.
- In the code, not drawn: quick ratio, net and gross retention, paying accounts per month, small accounts together, one-off payments.
- The tab is always in the menu; the note wants it only when the app sends payments.

**What People holds that no mockup shows, and where it goes**

| Today | In v4 | Ticket |
|---|---|---|
| Accounts table (`people/accounts.rs`) | Page *Accounts*, linked from Audience | UI4-3.9 |
| Teams that grow (`people/teams.rs`) | Same page, in the line of each account | UI4-3.9 |
| Growth of the accounts (`Shape::accounts`) | Same page | UI4-3.9 |
| Map, devices, browsers, systems, languages, screens | Page *All visitors*, linked from Audience | UI4-3.8 |
| Shape of use, by role and feature | Audience, folded under *How often they come* | UI4-3.7 |
| Rhythm (`usage::rhythm_card`) | Stays on Retention | UI4-3.10 |
| Recurring: ratios and full table | Revenue, folded under the charts; API and CLI unchanged | UI4-3.18 |
| Lifecycle (`board/lifecycle.rs`, on the board) | A view of Acquisition | UI4-3.19 |
| Churn: releases, roles, early features, came back, exit survey, win-back flags | Churn, folded under *More about who left* | UI4-3.14 |

### Decisions taken

1. **People are shown by their id.** OpenLens receives no name, and asking for one would add personal data.
2. **[owner] The account of a person is written only when it has 3 known users or more** (`accounts::MIN_USERS`). The line says "small account" otherwise, and a search for that account finds nothing by its account. Today no list of people shows an account. An account of one person is that person.
3. **[owner] A new command `people.list`, with its API route, CLI command and MCP tool.** The mockup needs a list with a search. It gives ids, so it follows the rules of `explore.churn`: reader access, never on a share link, only people measured in detail (`is_followed`).
4. **On Audience, the title and the charts count the people measured in detail.** New, back, stayed, left and the squares need the same id on two days (D-322, point 5). In anonymous mode the title says "people measured in detail", with the existing note. All visitors, as an average per day, are on their own page.
5. **Periods.** Errors: 28 days, with 7 and 90. Audience: 7 days, 28 days, 12 weeks, the three periods that one scan already counts (`Cadence`). Churn: 28 days for the curve; the delay stays that of the feature map. Retention and Acquisition: 90 days, written as a text, as drawn. Revenue: the last 12 months, as `recurring::MONTHS`, in place of a calendar year. A period that the page cannot change is a text, not a button that does nothing.
6. **Errors are split by a fact, not by 7 days.** *Not seen since v2.4* holds the errors whose last time is before the first event of the newest release. The card says when that release came out and how many sessions it has had, so a release of one hour does not look like a repair. Without a release there is one list.
7. **First seen reads 90 days of `$error` events, and says "before <date>" beyond.** The release comparison already does it (`verdict_read.rs`). A tenth daily table would store more for a page that is opened seldom.
8. **Going quiet has no limit of ours.** Without a limit in the address, the list shows the longest silences first, as today. The filter offers a free number; the flag and the exports still need one (D-217).
9. **[owner] The comparisons of Churn are counted once a day, with the closed days, and kept in memory until the next day is closed.** D-266 keeps a result one hour at most, so this needs a decision that amends it. Nothing goes to the disk: the store is emptied by an erasure (`Kept::forget`). After a restart they are counted again in the background.
10. **Retention stays as D-328 left it.** The slow time in the note was measured before it.
11. **No sentence gives a cause.** "Christmas" goes. The sentence gives the two numbers.
12. **Channels keep their meaning, with plain words:** Search engines, Direct, Ads (`paid`), Other sites (`referral`), Email, Social, AI assistants (`ai`), Your own sites (`internal`). "Partners" and "Newsletter" would claim more than `audience::channel` knows. API values do not change.
13. **[owner] Acquisition gets a new grouping `page` and new fields in its answer.** Both are additions. `source` and `referrer` keep their address, without a tab.
14. **[owner] The Revenue tab leaves the menu until the app has sent a payment.** The page keeps its address, and *Go to…* still finds it, since it explains how to send one. This stores one date per project.
15. **Failed requests and dependencies stay on Errors, folded at the end.** They are about errors, and another lot draws Routes. The line on server routes becomes a link in the same section.
16. **`use.shape` gives 12 periods for a week** in place of 8. This is an addition, and the scan already reads the days.

## Lot 3, second half: product and operations

### Gaps

**Features**
- The page today is the map: YAML, lint, health, roles by features, history. The mockup shows use against changes, then all features.
- The subtraction review exists (`features.subtraction`, `GET /api/projects/{project}/subtraction`, MCP `subtraction_review`, CLI). It has no page.
- It counts changes over `EFFORT_DAYS` = 60 days. The mockup says 28. `subtraction::read` also runs map health, the whole board and revenue: too heavy for a list.
- `board_curves::FEATURES` = 5: only five features have a curve. No change has a 95% range, and `completed_users` has no value for the period before.
- Dropped from this page: app outcomes, roles by features, map health, areas, adoption ladder, relations, shapes, lint, roles and plans with no match, YAML, JSON, editor, history. All go to the Map page.

**Feature**
- The verdict is already gone from the engine (D-200). What remains is the summary sentence and the "targets missed" tag. The mockup shows the purpose instead.
- `features.health` gives one value over 30 days, and one for the 30 days before. There is no value per day, and no choice of period.
- "Performance" (share of visits rated good) does not exist per feature or per page. Today: LCP and INP at p75.
- The map has targets for completion, sessions without error, LCP, INP and rating. It has none for use or for Performance.
- Completion counts sessions. "Finished" in the mockup counts people. They are two measures.
- "Where people struggle" says 28 days. Frictions read 14 days at most (`frictions::MAX_DAYS`), and recordings are kept 30 days, so "28 days against the 28 before" cannot be read.
- Dropped: the tabs (Errors, Replays, Flags, Releases, History, link to Flow), and on Overview the entry, related features, funnel, paths, task time, searches, relations, AI outcomes. They move to a "More about it" list.

**Releases**
- `releases.report` has every measure with its interval, and `with` compares two releases. The page has no way to choose them.
- The page compares with the 7 days before. The mockup compares with the release before.
- `Check` has no direction, and the comparison has no use per feature, no errors per feature and no Performance.
- Nothing counts "better" and "worse" for older releases.
- D-210 says a release is compared, never judged. D-253, later, allows the words when the 95% range leaves out zero, but for the board.
- Dropped: environment, share, users, visitors, first and last seen, staging time, runtime, routes, *Read first*, notes, delivery, deploy hook, how releases are compared.

**Live**
- Missing: people per minute, people today, which feature the errors are on. Uptime and open alerts exist but are on other pages.
- Dropped: roles, pages, the three tiles.

**Uptime**
- All figures exist. "Users told, after 6 min" is not on an incident, though an announcement stores its `incident`.
- An up day is green today, grey in the mockup.
- Dropped: 24-hour strip, 12-month calendar, latest checks, burn rate, periods of the answer time, other environments.

**Alert rules**
- `RuleView.check` has the last value, and `rule.value` the limit. Nothing gives a common scale. `new_error` is replayed as counts and `nothing` has no limit in its unit.
- How often a draft would have fired exists (`Draft.replay`). But drafts are computed on request (`?drafts=1`) and may take 20 s (`drafts::MAX_TIME`).
- The rule form is a page with 14 fields. `rules.replay` is there ("Try it on the last weeks"), without the values, so no curve can be drawn.
- Standing orders are on Next actions, and their redirect goes to `/actions#orders`.
- Dropped: history and Undo, removed rules, unreadable rules, alerts stopped by an upgrade, "this project wants no rule", keep as a draft.

**Timeline**
- No curve on the page, no filter, no link on a line, no end of an alert.
- `GET /api/projects/{project}/timeline` passes no release (`collect(…, &[], …)`), so agents see a timeline without releases.
- The audit entry of a flag holds its key only. "Reaches everyone" cannot be said for the past.

**Replay**
- The canvas note says the session digest was never shown. That is out of date: 0.20 shows it (#1061), with the moments, the markers and the sessions with the same error. What remains is colour, words and two facts per session.
- Dropped: comments, and the tag "No friction".

### Decisions taken

- **[owner] A release says "better" and "worse", only where the 95% range of the change leaves out zero.** It amends D-210 with the rule D-253 already gives the board. The direction comes from `kpi_info`, a definition (D-212). No word on the release as a whole, no order by importance. The finding stays the only conclusion.
- **No "Too early to compare".** D-210 refused it: it needs a threshold. The line says "No clear change yet", or "No session yet".
- **The Releases page compares with the release before it**, as drawn, by passing `with`. The API default (7 days before) and the board do not change. Each page says what it compares with.
- **A measure without an interval (Web Vitals at p75, sessions per user, routes at p95) is never "better" or "worse".** It is listed when the line opens, and counted as "no range".
- **[owner] The page Features is no longer the map.** The map moves to `/p/{project}/map`, open to the same people as today; only admins edit. Old addresses with `?v=` and `?done=` redirect. `/features/map` is not used, because a feature may have the key `map`.
- **No feature is picked in a sentence by our own limit.** The sentence under the chart names the feature with the most changes and its use. The mockup's sentence compares two features that somebody chose.
- **Changes follow the period of the page.** The API keeps 60 days by default.
- **Feature page, Finished: people, as on Home.** Its colour comes from a goal on `success:<feature>`. A completion target of the map counts sessions, so it stays in the list of targets and in the ⓘ, and never colours this tile.
- **Feature page, Performance has no goal** until lot 1 or 2 adds that KPI. It is blue. LCP and INP targets stay in the list of targets.
- **Where people struggle stays at 14 days** and says so. An arrow shows only when `Group.interval` leaves out zero; it is always grey.
- **The tabs go, their addresses stay.** `?tab=errors` and the others still open, from the list "More about it". Nothing is lost and no link breaks.
- **[owner] The deploy hook moves to Project settings, Install.** Delivery, notes and *Read first* stay on Releases, folded.
- **Live counts everyone, visitors too, in the big number**, with "of whom N users" beside it, because "users" has a fixed meaning (D-150).
- **People today on Live is kept for one minute per environment.** The page reloads every 10 s and must not read the day each time.
- **"Users told" means a public announcement linked to the incident.** Without a status page that is on, the column is not shown.
- **Grey for an up day on the Uptime page only.** The public status pages keep their colours in this ticket; lot 5 owns them.
- **Suggestions are computed in the background, once a day, for a project whose page is opened.** A 20 s read cannot run at each opening, and a project nobody looks at costs nothing.
- **The dialog of a rule does not recompute while someone types.** A button "Check it on the last 28 days" does, without script.
- **The reason of a rule becomes optional in the form.** The API still requires it (D-200, point 4). The form sends "Added from the page" or "Changed from the page" when it is empty.
- **"Always on" says when a fact is switched off.** Some are settings (`Settings.down`, `cert`, `budget_spent`). Saying "always" would be false.
- **[owner] Standing orders move from Next actions to Alert rules.** Same rights: an admin of every project, signed in (D-234). The API address does not change.
- **[owner] New public names in the API and MCP, added only:** the command `features.trend`; `days` on `features.subtraction`; `higher_is_better`, `clear` and the counts on a release report; `changes` on `releases.list`; `minutes`, `today`, `error_sessions_30m`, `errors_by_feature` on Live; `told` on an incident; `gauge` on a rule; `points` on a replay; `what`, `ends`, `open`, `link` on the timeline; `features`, `reached` on a similar session. No existing name or meaning changes.
- **The timeline does not say "reaches everyone" for a flag.** It says "Flag X changed", with a link. Storing the rollout in the audit log is another change.
- **Replay: only an error is red.** "Friction", "Rage" and "U-turn" become one word, "Struggle". `GET …/digest` keeps its `kind` values.
- **Comments stay on Replay**, folded under the player with their count.

## Lot 4: lists

### Gaps

##### All screens

- **Period.** The mockups show "Last 28 days" everywhere. Pages, Forms and Surveys use a fixed `Filters::clause(30)`, Routes a fixed 10 days, Person a fixed 90 days. The period choice exists only on the board.
- **"N of M".** The sub-line needs a total. Pages and Events have none today.
- **Room for CSS.** `app.css` is 25,345 bytes gzipped and its limit is 28,672 (`BUDGET_GZ`, test `the_stylesheet_stays_within_its_gzip_budget`). About 3.3 kB are left for the whole of UI v4.
- **File size.** `ui/src/manage.rs` has 995 lines and holds Flags, Pages and Replays. `ui/src/team.rs` has 906. `server/tests/it/pages.rs` has 1,000: new tests go in new files.

##### Routes

- The mockup shows an exact time ("1,860 ms less") and says the change only when it is clear. The code keeps times in histogram buckets (`BOUNDS_MS`), so `p95_ms` is the upper bound of a bucket, and it has no range. Neither the exact number nor "clear" can be said today.
- The mockup sorts by slowest. The code puts the key actions first.
- Not drawn, and kept in the line that opens in place: median time, 10-day trend, first 5xx example, slowest example with its replay, data stores, labels, failures seen by the browser, features that share the route. The install help stays as the empty state.

##### Replays

- **The session line is new.** The moments exist: `frictions.derived.json`, beside each recording, holds `spots` with kind, time, page and feature. Drawing a line costs one small file read. The recording itself is not opened.
- **A recording may not be derived yet.** The file is written when something asks for the frictions, 30 minutes after the last chunk, for at most 300 recordings and 14 days in one pass. Recordings are kept 30 days. Without the file the line must say "Not read yet", never look like a session without a problem.
- The counts on the three filters need every recording of the period, not only the 200 of a listing (`LIST_LIMIT`).
- "Used" (features) and "In the end" (task finished or not) are not in the derived file. They need the events of the session.
- The list has no engine command. The API calls `openlens_replay::list_view` directly, and MCP and the CLI only have the digest of one session (rule 10).
- Not drawn: size and comments (they move into the replay page), order by active time and least active time (see decisions), the recording rate and its reason (moves behind the ⓘ).

##### Pages

- "Clicks without effect" replaces "Rage clicks". They are not the same measure. Rage clicks come from all events. Clicks without effect come from recordings only (D-154), so they count recorded sessions and not people. The two mockups disagree: people on desktop, clicks on phone.
- "Fast visits" per page: not found. `PageVital` gives a p75 for the worst pages over 7 days.
- `pages.list` returns 15 pages, with no total, no search, no order and no feature.
- Not drawn, and kept: Web Vitals and their causes go to the Performance detail page. Struggle, searches without a result and help stay on this page as folded cards under the list. Rage clicks, most clicked, half reached and views go in the opened line.

##### Forms

- `FormStats` counts **fills**, not people (D-279). The sentence of the mockup says "50 who gave up": the app must not say people.
- The rows of the mockup follow the order of the form. The code sorts by most abandoned and does not return the order.
- A form has no human name. The code has its name, id or path.
- Not drawn, and kept: the note about unread parts (`partial`) and the median time to fill.

##### Flags

- **The effect** exists for the five flags seen last (`flag_cohorts`, `FLAGS` = 5), and shows on other pages. The list does not have it.
- **"Has reached everyone since 8 December" cannot be said.** The `flags` table keeps only `updated_at`, and the audit entry `flag.save` keeps only the key. "Never on" is not known either.
- The people with and without a flag are not always a random split: a flag can target roles or accounts.
- Not drawn, and moved to the page of the flag: who gets it (roles, accounts, rules) and the rollout form.

##### Surveys

- The mean, the bars and the count of answers are **already on the list**. It is a new layout, not new data. By role, dismissed and target size move into the opened line.
- "17 texts, read them in Feedback" needs survey texts in Feedback. `feedback.list` does not read them.
- A survey listens to an event. "After Checkout" needs the feature of that event.

##### Feedback

- "Since v2.4: 13 of them" is not computed. "Read all 14" has no address, neither for a theme nor for a feature.
- A viewer sees counts only. The mockup draws the admin view only.
- Not drawn, and kept: ratings, themes switch and "What was sent last" in the "⋯" menu; behaviour of these people against the others in the opened line; the 90-day note behind the ⓘ.

##### Events

- The curve and the total of a filtered list: not found. `event_list` returns lines only.
- The mockup has one search field for event, person and page. The code has three fields. `EventRow` has no browser.
- Not drawn: declared events card (folded under the list), role, feature, release and replay link (in the opened line), family filter and order (choices of "+ Filter"). The download link goes to `/settings/data`.

##### Person

- The list of active days, the sessions with errors and their feature, and the change per feature: not found. `Story` gives counts over 90 days.
- **No name is stored.** `openlens_meta::Person` has the id sent by the app, role, account, plan and dates. The name and initials of the mockup do not exist.
- "Export their data" and "Forget this person…" are in the "⋯" menu, two clicks away. The erasure also has a card at the bottom.
- Not drawn, and kept under "More about this person": left or back and why, stage, plan history, roles over time, recordings, errors, mood answers (admins only), latest events.

### Decisions taken

- **[owner] Survey texts appear in `feedback.list` with a new source, `survey`.** Because the mockup gives texts one place. API and MCP readers see a new value.
- **[owner] New commands `replays.list`, `surveys.list`, `flags.effects`, `events.summary`.** Because of rule 10. The present API addresses keep their answers.
- **[owner] The date of a flag's last change of state is stored.** Because nothing keeps it today. The dates start with the version that ships it: for older flags the page says nothing.
- **[owner] "Rage clicks" leaves the main line of Pages** and stays in the opened line. Because the mockup replaces it with clicks without effect.
- **[owner] The rollout is no longer edited in the flags list**, only on the flag's page. The On/Off switch stays.
- **[owner] The order and least active time filters leave the Replays page.** `?sort=` and `?active=` keep working, and also stay in the API.
- Clicks without effect count recorded sessions, written "in 12 of 80 recorded sessions". Because no other source exists (D-154).
- Forms say "started", "sent" and "gave up", never "people". Because fills are counted (D-279).
- A route shows "under 500 ms", the bound of its bucket. A change shows only when the ranges of the two releases do not overlap. Because an exact difference would be invented precision.
- "Too early to compare" becomes "Nobody without it yet" or "Nobody with it yet" when one side is empty, else "Too close to call" when the range holds zero. Because a minimum number of sessions would be a threshold of ours (D-253).
- "For long" becomes the date, for every flag that reaches everyone. Because "long" is a threshold.
- "Almost always since v2.4" becomes "119 of 128 since v2.4". Same reason.
- The release in "since" is the latest one that went live inside the period. Without one, the phrase is absent.
- Person shows the id sent by the app, and no initials. Because no name is stored, and storing one would be new personal data.
- Forget this person is a visible button that opens the present confirmation, where the id is typed. One click away, not one click to erase. Because the erasure cannot be undone.
- "Copy for your agent" on a theme is for admins only. Because it copies what users wrote.
- "Set it up" links to the AI settings when the server has no model, and to the project's themes switch when it has one. A signed-in person turns it on (D-184).
- Replays open on "Something went wrong". When that list is empty, the page says so and links to "All".

## Lot 5: settings and administration

### Gaps

**Every page**
- Today *Edit* opens one dialog for a whole card. The mockup edits one line, in the line. The refused form must come back open in its line.
- A switch that acts at once does not exist: each is a checkbox saved with a form.
- `server/src/settings.rs` has 992 lines, `ui/src/team.rs` 906, `ui/src/settings.rs` 855. New code does not fit under 1,000 lines without a move first.
- S3, backup plan, cold tier, AI settings, project name and address, team and share links have no engine command (rule 10). This is older than UI v4. This lot adds none to that debt: each **new** action below is a command. Not fixed here.

**General**
- *Time zone*: a project has none (D-137, owner-decided; the API dropped it in 0.13.0). Quiet hours are UTC.
- *Icon, Change*: the icon is the app's favicon (`icon.rs`). There is no upload.
- *Left, Edit*: the value is `churn_after_days` in the feature map. Only the whole map can be edited.
- *New release, Edit*: nothing to set. The app sends its version, or the deploy hook says it (Releases page).
- Dropped by the mockup: the setup checklist and its chip.

**Install**
- *What arrives* shows six kinds with a count and the last time. The code has events, logins, events with a role, releases and map version, over 24 hours, with no time. `day_counts` answers zeros when its query fails, which looks like "nothing arrives" (D-269).
- Dropped: logins and roles, and the anonymous-mode wording of D-332.

**Alerts**
- Email is a setting, not a channel: its deliveries go to the log only, so its *Last message* and *State* are unknown.
- A test that fails opens a separate error page (`alerts_test`).
- Dropped: health path, wait before announcing, the choice between own and shared channels, delivery log, routing, the notice on stopped alerts, email on or off.
- The mockup says a job and a goal's protection always warn: true today.

**Sharing**
- *Copy the link*: only a hash of the link is stored (`share_links.hash`). The address cannot be shown again.
- *For the board*, *For the investors*: a link has no note.
- Dropped: release, sites allowed to embed, who made it, the page's address, public names, response times.
- An expired link stays in the list. It must not count as open.

**Environments**
- *28 days*: the code reads 30 (`WINDOW_DAYS`). *Since 26 December*: no first date is read. *Up*: not on this tab.
- An App maintainer may post this form but the page hides it: the page asks `viewer.admin`, the route asks `can_wire`.
- Dropped: re-label past events, allowed hosts, hidden environments, last seen, hosts per environment.

**Data**
- *Erase the collected data* and keep the project: not found in the code. Only `purge_project` exists.
- *Email or id*: OpenLens finds a person by the id the app sends. It stores no email of its own.
- *Take out* and *Erase* exist on the person's page only.

**Team**
- *Last seen*: only the last sign-in is stored. *Send the invite*: no email is sent, an admin copies a one-time link.
- *Maintainers also set alerts*: false. Alert settings and alert rules need an admin.
- Dropped: name, search, number of tokens, end of the invitation, disable, enable, unlink single sign-on (new in 0.21, `POST /users/{id}/unlink`).

**API tokens**
- Dropped: assign an owner to a token without one, filter by owner, *reads only*, last client, the warning about the admin token, *Sign out everywhere*.
- A refused creation shows its error at the top with the dialog closed and what was typed lost.

**AI**
- *Ask* has no switch of its own: it is off when no model is set. Themes (D-184) and personal detail (D-021) are choices **per project**, on the Feedback and Ask pages.
- Dropped: provider presets, fast model, daily tokens, *set by the environment*, remove the key.

**Alerts of the server**: a failing channel is only visible in its row. No sentence at the top.

**Status page of the server**: dropped: public name, link to the app, order.

**Storage**
- *Days before the disk is full*: not computed. The data exists: `capacity.get` gives the budget and `history` (`self_usage_days.data_bytes`, one row a day, 90 days).
- *Checked*: nothing reads a backup again after it is made.
- Dropped: folder, copy to S3, weekly plan, download the latest, history, how to restore, S3 connection test, last S3 copy, what is on S3 only, *bring back*, leftovers, recordings a day, retention, route stats, values set by the environment.
- *Move old days to S3* reads like a plain saving. S3 becomes the **only** copy (D-031, #417).

**Audit log**
- Codes and free text today. About 95 codes. Many details are empty: `alerts.update`, `goal.set`, `ai.settings`, `project.rotate_key`. The sentence "Set the quiet hours to 22:00 to 07:00" cannot be written from what is stored.
- Tests of a channel are not logged. No filter, no second page (500 rows; the API stops at 1,000). No export on the page.
- The actor is one text, such as `api token "Coding agent" (id) of <email>`.

**About**
- A check that failed looks like *Up to date*: `newer_release` answers `None` in both cases. The time of the check is not kept.
- Dropped: security update wording, link to the security policy.

### Decisions taken

1. **A line opens with a link, `?edit=<line>`**, like `?confirm=` today. The server renders the form in place of the value. A refused save answers 400 with the same line open, the error on its field and what was typed. Because: it works without JavaScript and needs no script.
2. **A switch is a form with one button**, `role="switch"`, `aria-checked`, and a hidden field that carries the value wanted, not "invert". Because: a double click or an old page then does no harm.
3. **[owner] No time zone line.** General does not show it. Quiet hours stay in UTC, and the page adds the same hours in the reader's zone. Because: D-137 removed the project's zone; the mockup is older.
4. **[owner] No icon upload.** The line says where the icon comes from. *Change* becomes *Fetch again*. Because: an upload is a new input to protect, for little value.
5. **[owner] *Left* is edited from General.** It saves a new version of the feature map with one value changed. The form says that the file in the repository must say the same, or the next push puts the old value back. Because: it is the drawn control and the map stays the only place of the value.
6. *New release* has no *Edit*: it links to the deploy hook on Releases. Because: there is nothing to set (D-014).
7. **[owner] No *Copy the link* on an existing link.** The link is shown once, on the Sharing tab itself, with a *Copy* button. Because: keeping it readable would let a copy of the database open every shared page.
8. **[owner] A link gets an optional note** ("For the board"), 80 characters at most. New column in `share_links`.
9. **[owner] *Erase the collected data* is built** as a command with a typed confirmation. It exists for admins and through the API and CLI, not through MCP. Because: like deleting a project, no agent should decide it.
10. *One person* takes the id the app sends, not an email. The field says so. Because: OpenLens keeps no email of an app's users.
11. **[owner] Roles do not change.** The sentence about maintainers loses "set alerts". Because: opening alert settings to a role is a change of rights, not of design (D-134).
12. *Last seen* reads *Last sign-in*. Because: recording when a colleague is active is new personal data.
13. The invitation button reads *Create the link*. The link is shown once with *Copy*. Because: OpenLens sends no invitation email (rule 11).
14. **[owner] AI: themes and personal detail stay choices per project.** The AI page shows "On in 2 of 3 projects" and one switch per project when the line is opened. *Ask* has no switch: it says on or off, and the *Server* line turns it off. Because: D-184 and D-021 make them a choice per project, and a server-wide switch would be a new setting (rule 17).
15. *Works* means "the last message was delivered". A channel that never sent reads *Not used yet*.
16. The last backup reads *Done*, not *Checked*. Because: nothing reads the copy again (rule 11). A real check would be its own ticket.
17. Turning on *Move old days to S3* asks for confirmation. Turning it off acts at once. Because: S3 becomes the only copy.
18. **[owner] The pace of the disk** is the median of the daily changes over the last 28 measured days. At a pace of zero or less the page says that it is not growing. Over 5 years it says "more than 5 years". It is a measure: no colour, no alert (D-253).
19. **[owner] The audit log stores more.** From this version on, `detail` holds the new value when it is not a secret, and a test sent to a channel is logged. Old rows keep a general sentence. The API keeps every field it has.
20. Audit times follow the reader's zone, like every other page (D-137). The export stays in UTC.
21. The server's Alerts page has no global *Send a test*. Each opened channel has its own. Because: the command tests one channel, and one button would write to every team at once.
22. The environments window becomes 28 days, like the rest of UI v4. `days` is already in the API answer.
23. Red on *Revoke*, *Remove*, *Stop sharing* and erasures only. Each keeps its typed confirmation (`detail.rs` `word_dialog`, `typed_form`).

## Lot 6: Ask, Heatmap, Feature flow, Handbook, Digest

### Gaps

##### Ask
- **Sources.** The mockup lists each number with a sentence, its page and its period. The code keeps `evidence: Vec<(label, link or query)>`: no number, inside a closed `details`.
- **Chart.** The mockup draws a daily curve with the period before and the releases. No tool gives a daily series, and nothing stores one.
- **Facts it cannot read today.** The sample answer uses clicks on one page and what people wrote. The tools are `kpi`, `insights`, `findings`, `feature_context`, `errors`, `sql`, `vitals`, `goals`, `propose_goal`, `propose_flag`. None reads the pages, the frictions or the feedback counts.
- **What cannot be proved** has its own box. The code only asks the model to say when a sample is small.
- **No thanks** does not exist: a proposal can only be applied, or expire after 30 minutes.
- **Proposals are written in keys** (`New goal: success:reports → 0.84 by 2027-03-31`), not in words.
- **Earlier questions**: a button on the phone, nothing on the desktop. The code shows all the turns of 30 days (30 at most) on one page.
- **The ⓘ text is wrong on one point.** It says that the model reads no replay "unless an admin allows it". No tool reads a replay, with or without that permission. The permission opens the events, with their user ids and properties, to SQL.
- **Dropped by the mockup**: *Investigate deeply*, the tokens used today, *Export*, *What is sent*, *Forget this conversation*, the person-level permission, the page the question is about. All stay (see the decisions).
- **No model:** the code shows a full card. The canvas note asks for one line that leads to Administration, AI.

##### Heatmap
- **People, not clicks.** The mockup counts people per element ("188 of 196"). `Hotspot` has `clicks` and `rage` only.
- **"Without effect" is not our rage click.** The code's second view is *Rage clicks*: 3 fast clicks on one element. A click after which nothing happens is a *dead click* (`docs/feature-names.md`). It is read from recordings only (`frictions.list`, at most 14 days and 300 recordings), without a position.
- **A sketch of the page.** The code draws dots on an empty frame. No page layout is stored: a click has `$x`, `$y`, `$vw`, its tag and its label, and no size.
- **How far, by element.** The code has a median and the shares that reach half and the end. The height of a page is not stored, so an element cannot be placed on a depth in percent.
- **Period.** Heatmap reads a fixed 30 days (`clause(30)`), with no period picker. Click labels and positions are deleted after 30 days (D-028).
- **Page picker** lists the 15 most viewed pages; the code also takes any path typed by hand. Kept.
- **"Watch 3 sessions"** has no direct source: the replay list has no filter by page. `frictions.list` gives 3 example sessions per group.
- The page is not sent in two times when it is slow; Feature flow is.

##### Feature flow
- Drawn in 3 columns; the code draws 5 steps, plus *exit* and *✓ success* nodes. The mockup has neither node.
- After the 5th step, the engine writes *exit* also for a session that goes on. A last column drawn from it would be wrong.
- The phone list has whole paths of 2 and 3 features. The engine gives links between two steps only: a link of step 2 does not say where the session came from.
- "The way to a first success" is one card for the whole app, over 90 days, with "70 of 93 go through Search". The code has 3 paths per success event over 30 days (`journeys`), only on `?to=success`, and no total per feature.
- **Dropped**: *After the feature*, the *Paths to success* tab, the table, the note on a partial read. All stay.
- Period: fixed 30 days, no picker.

##### Handbook
- The code shows everything of every feature, one under the other. The mockup shows one line per feature that opens in place.
- Not in the data: the pages of the feature (they are in the map, `entry.routes`), its goals, the recommendations waiting, the names of the features without an owner. `owners_not_routed` counts only the owners written in the map that match nobody.
- "Finished" in the mockup is people who finished ÷ people who used it. `HealthBrief.completion` counts **sessions**.
- "v2.4 (shorter delivery form)": not found. A release has no short description. It has merged pull requests and touched files.
- *Copy for your agent* and *Print* do not exist. There is no print style in `app.css`.
- **Dropped**: health sentence, finding, outcomes, stage, expected use, success event, tickets, owner routing, map version, when the health was read. All stay in the opened line or the ⓘ.

##### Digest
- **Week.** The mockup shows a calendar week and a picker. The code compares the last 7 × 24 hours with the 7 before, computed when the page opens. A past week cannot be asked for.
- **Email me every Monday** is a switch per person. The recipients are `OPENLENS_DIGEST_TO` only: nobody can subscribe.
- **The email** is plain text (`send_mail`, `ContentType::TEXT_PLAIN`), the Markdown as it is.
- **Four measures** (active people, sessions with errors, performance, one goal) with "No clear change". The code has users, visitors, sessions and error events, with no range.
- **Quotes of feedback** are drawn. `docs/privacy.md` says that a feedback text is never in the digest, and that only admins read one (D-116).
- "A quiet week, as every Christmas" is a verdict: not built (D-200, D-253).
- Rollout of a flag, open alerts: not in the digest. No history of a flag's rollout was found in the store: the flag holds its value now, and a change is at most a line of the audit log.
- **Dropped**: visitors, sessions, completed tasks, findings and last analysis, missed targets, frictions, Web Vitals, accounts, mood, who came and who left, goals. All stay, under "More of this week".
- **Shared digests:** the title of a ticket leaves them with D-333. It is not in this base: it is in PR #1279, open on `main`. It must reach the base before UI4-6.13.

##### Related work already done
#244 and D-020 (Ask), #38, #592, #548, #961 (heatmap), #224, #620 (flow), #1081 and D-174 (handbook), #28, #1064, #717, #1113 (digest), #1148 and D-212 (findings). No open issue covers this lot; #1294 tracks it.

### Decisions taken

**Ask**
- The model never writes a number of the list "Where it comes from". The server writes each fact from a tool's result; the model only names the facts it used. Because a wrong number beside a link looks proved.
- An answer always says what it does not prove. If the model gives no such line, the page shows: "These numbers show what happened together, not why." Because the mockup makes it a part of the answer, not an option.
- Ask still changes nothing (D-020). *No thanks* removes the proposal and says so in the conversation. No audit line, since nothing changed.
- The last question is shown, the earlier ones are in one native `details`, on desktop too. Because a phone button alone would hide them on a desktop.
- *Investigate deeply* goes in "More options" under the field. *Export*, *What is sent*, *Forget this conversation* and the person-level permission go under ⋯. Tokens go in the ⓘ. Nothing is removed.
- The ⓘ text follows the project's setting, and never says that a replay can be read.
- **[owner]** Ask gets the feedback **counts** per feature, and the names of the themes when an admin has turned themes on. Never a text. Because D-116 keeps the texts from the model, and a theme name is already checked to hold no copied sentence (D-184).

**Heatmap**
- **[owner]** The second view is "Without effect" and counts dead clicks, read from recordings. Rage clicks become a second fact on the line of an element ("5 pressed it again and again") and stay in the API. Because the label must say what is measured. `?mode=rage` keeps working and opens this view.
- This view has its own period and sample, always written: "14 days, N recorded sessions". Because recordings are the only source and `frictions.list` stops there.
- The sketch is made of what people clicked: a box per element, placed where its clicks are, named by its label. Nothing is invented between them. No text field looks like a real page unless its tag says it is one. Because no layout is stored, and storing one is new personal data for little.
- "How far" is given by tenth of the page, not by element. Because the height of the page is not recorded.
- 28 days by default, 30 at most. A longer range is refused with the reason (D-028).
- Click positions are sampled above about 2,000 active users a day: the existing sentence stays, in the ⓘ.

**Feature flow**
- 3 columns are drawn; the table keeps the 5 steps. A bar has a blue part (goes on) and a grey part (stops here). A session that succeeded and stopped is in the grey part: the second card is about success.
- The phone shows whole paths, counted by the engine.
- **[owner]** "The way to a first success" covers 90 days, whatever the filter, one path per person: their first success of any feature. The paths per success event (`journeys`) stay on the feature page and in the API. A path or a feature under 3 people is not shown, as today.
- *After the feature* becomes a select beside the filters. `?to=success` still answers, and marks the view in words; its tab goes, since the second card is always there.

**Handbook**
- "Used by" and "Finished" are the numbers of the Home feature list, from the same function. Because two pages must not give two numbers for one word. The completion in sessions stays in the JSON and in the Markdown.
- "Changed by" gives the release names, linked, without a description. Because there is none.
- *Print* is a button revealed by a script, with a print style. Without a script the browser's own print does the same.
- *Copy for your agent* copies the Markdown already in the page, in a closed block. No network call: the dashboard's CSP has no `connect-src`.

**Digest**
- A rollout is said from what the store knows: "on for N% now", for the flags changed in the week according to the audit log. The value before is not invented. A past week leaves it out.
- **[owner]** A digest covers a week from Monday to Sunday, in UTC, against the week before. The default is the last full week. This changes the numbers of `GET /api/projects/{id}/digest`, of MCP `digest` and of the email. Because the mockup names a week, the email goes out on Monday, and a closed week never changes again.
- An app whose first event is in the current week gets that week, marked "so far". Because an empty page on the first days says nothing.
- 12 weeks back at most. A protection: older days can be on S3 only.
- **[owner]** Each person can receive the email of a project they can open. `OPENLENS_DIGEST_TO` keeps working. Because the switch is in the mockup, and the choice is the person's own: D-206 refused to let the map choose, not a person.
- **[owner]** Quotes are on the page only, for admins only, never in the `Digest` data, the email, the API, MCP or a share link. Everybody else sees the count and a link. Because D-116 allows admins to read texts, and an email leaves OpenLens. `docs/privacy.md` must say it.
- The number of people has a grey arrow and no colour, although the mockup colours it: a count has no range (D-253). A share is coloured only when the 95% range of its change leaves out zero.
- The story has at most three sentences, all facts.
- The email has the same content as the page, without the quotes and without what needs a click to open. A plain-text part stays, with the whole Markdown of today.

## After 0.21: the finishing (#1519)

The owner compared 0.21 with the mockups and found it raw. What changed in 0.22, without a new layout:

- Curves are smooth. They pass through every value and never go above or below two neighbours, so a curve shows no value that was not counted.
- "Show as a table" is out of sight until it has the focus (D-440).
- *Today* is a line of the period menu, no longer a link in the sentence of each page.
- On Features, the list of all the features comes first and the cost after it.
- The events have their badge again: an icon and a colour per kind, with the name in words.
- A choice between two or three views has the soft look of the forms. The dark pill stays for the filters of a list.
- The heatmap goes as deep as 98 % of the clicks and says how many are below.
