# Tickets of UI v4

One ticket is one pull request against `release/0.21-next`. Tracking issue: #1294.
The common criteria of the [README](README.md#2-common-criteria) apply to every ticket with an interface: each ticket only adds what is specific.
The numbers quoted from the mockups are invented: never code them.

## Lots 0 and 1: base and Home

| Ticket | Issue | Depends on |
|---|---|---|
| UI4-0.1 · Colours with one meaning, and the missing icons | #1295 | none |
| UI4-0.2 · The default period is 28 whole days | #1296 | none |
| UI4-0.3 · One period for every page that has a filter bar | #1297 | UI4-0.2 |
| UI4-0.4 · Page header and filter bar | #1298 | UI4-0.1, UI4-0.3 |
| UI4-0.5 · How a value stands against its goal | #1299 | none |
| UI4-0.6 · Measure tile, small curve and big chart | #1300 | UI4-0.1, UI4-0.5 |
| UI4-0.7 · Feature line, ring, trend arrow and breakdown row | #1301 | UI4-0.1 |
| UI4-0.8 · Range line, day squares and small day bars | #1302 | UI4-0.1, UI4-0.5 |
| UI4-0.9 · Rows: a line that opens in place, a setting row, choices | #1303 | UI4-0.1 |
| UI4-0.10 · ⓘ bubble, dialog and sheet | #1304 | UI4-0.1 |
| UI4-0.11 · Menu: desktop, narrow rail and phone | #1305 | UI4-0.1 |
| UI4-0.12 · Search and do: the Ctrl K palette | #1306 | UI4-0.11 |
| UI4-0.13 · The names people read | #1307 | UI4-0.11 |
| UI4-0.14 · Other charts: above and below zero, steps, paths, limits | #1308 | UI4-0.1 |
| UI4-1.1 · Performance: the share of visits that do well, by day | #1309 | none |
| UI4-1.2 · Churn for each day, and where people were last seen | #1310 | UI4-0.2 |
| UI4-1.3 · New, back and left: what makes the number of people change | #1311 | UI4-0.2 |
| UI4-1.4 · Features: what changed, and is it clear | #1312 | UI4-0.2 |
| UI4-1.5 · The three most frequent errors of the period | #1313 | UI4-0.3 |
| UI4-1.6 · Home: four measures and one chart | #1314 | UI4-0.4, UI4-0.6, UI4-0.7, UI4-0.10, UI4-1.1, UI4-1.2, UI4-1.3, UI4-1.5 |
| UI4-1.7 · Home: what people use | #1315 | UI4-0.7, UI4-1.4, UI4-1.6 |
| UI4-1.8 · Home: first days, missing parts, no feature map, the agent line | #1316 | UI4-0.9, UI4-1.6, UI4-1.7 |
| UI4-1.9 · The blocks that leave Home get their place | #1317 | UI4-0.11, UI4-1.6 |
| UI4-1.10 · Home computes only what it shows | #1318 | UI4-1.6, UI4-1.7, UI4-1.8, UI4-1.9 |

### UI4-0.1 · Colours with one meaning, and the missing icons

Labels: `enhancement`, `accessibility`, `area:ui`
Depends on: none

Screens: Principles, all

**What changes**
Each colour gets one meaning on every page.

| Token to add | Meaning | Light | Dark |
|---|---|---|---|
| `--use` | how many use; no goal | `#5b4ef0` | `#8f84ff` |
| `--better`, also gained | better than the goal | `#14804a` | `#34c38f` |
| `--close` | too close to call | `#c46200` | `#f2a044` |
| `--close-text` | the same, for text | darker, 4.5:1 | `#f2a044` |
| `--worse` | worse than the goal, an error, no way back | `#cf2e48` | `#ff6f8b` |
| `--lost` | lost, used less | `#b8399f` | `#e27acb` |
| `--ring` | ring of people who finished | `#46444f` | `#cfcdd8` |

Each has a 12% tint for a selected tile. Icons are added for the menu, the states and the arrows.

**Already in the engine**
Nothing. In the interface: tokens at the top of `app.css` (`--accent`, `--good`, `--bad`, `--warn`, `--info`, `--fill-*`), `light-dark()`, `icons.rs` (56 icons, one sprite), and the contrast test `the_fills_stand_out_from_the_card` in `uptime_views.rs`.

**Missing**
- The tokens above. `--good`, `--warn` and `--bad` become aliases, so pages not yet redrawn keep working.
- Icons, copied unmodified from the Lucide version already named in `ATTRIBUTION.md`: `list-checks` (Next actions), `package` (Product), `circle-check` (better), `circle-alert` (worse), `circle-equal` or the nearest existing one (too close), `arrow-right`, `arrow-up-right`, `arrow-down-right`, `gauge` (Performance), `user-minus` (Churn), `minus`, `target`, `file`, `mouse-pointer`, `undo`, `arrow-down`, `user`, `pencil-line`. (`sparkles`, for Ask, is already there as `spark`.) The last eight serve lots 3 and 6: add them here so nobody else edits the sprite.
- The mockup draws "too close" by hand (a circle with two waves). Use a Lucide icon instead, to keep one source.
- The decorative tile colours stay until UI4-1.6 removes their last use.

**Files touched**
`crates/ui/assets/app.css` (tokens), `crates/ui/src/icons.rs`, `ATTRIBUTION.md`, a new `crates/ui/src/colour_tests.rs`.

**Acceptance**
- A test reads the tokens from `app.css` and checks, for light and dark, text tokens at 4.5:1 and the others at 3:1, on the card, on the page and on their own tint.
- A test checks that the better, close and worse states use three different icons.
- Every icon in the sprite is listed in `ATTRIBUTION.md` (extend the existing check if there is one).
- No page changes shape in this PR.

### UI4-0.2 · The default period is 28 whole days

Labels: `enhancement`, `area:engine`, `area:docs`, `needs-decision`
Depends on: none

Screens: HomeA3 (header), every page with "Last 28 days"

**What changes**
The board opens on the last 28 whole days, ending yesterday, against the 28 days before. Today is counted apart. A new decision, D-373, replaces D-161.

**Already in the engine**
`board_window.rs` (`DAYS`, `MAX_DAYS`, `window`, `resolve_with`, `BoardWindow { since, until, days, label, current, previous, … }`), `Window::{Fixed, Rolling, Range, Since}`, `BoardQuery`, `board_curves.rs` (whole days in the reader's zone, `MAX_DAYS` 31), `closed_days.rs` and `board_kept.rs` (a range before today is kept, D-064).

**Missing**
- The fixed window ends at the last midnight of the reader's zone and starts 28 days earlier. `until` is set. The label is "Last 28 days".
- A new field `today` on the board: people seen since midnight. It reads the open day only.
- On the first day of a project there is no whole day: the window is today, and the label says "Today so far".
- When data is younger than 28 days, the label is "Since <first day>" and `previous` is absent, not zero.
- The curves no longer end on a partial day.
- Every place that assumed 7 days: `board_backend.rs` (near line 232), `board.rs` (`p75_sql(&src, &w7)`, `sessions_7d`), `not_great.rs`, `board_jobs/http.rs` ("The last 7 days"), `features.rs` (`used_by`, "this week"), `components.rs` (two "Last 7 days"), `openapi.rs`, the prewarm in `boards.rs`, `web/board_view.rs`.
- `commands/portfolio.rs` keeps "last 7 days" for every number. Mood follows the window today, so it would become 28 days without a word: read it over 7 days, or label it.
- The confirmation above 30 days of events (D-061) must never appear on the default.
- Docs: the new decision and the index, notes on D-161 and the decisions that quote it, `docs/kpis.md`, `docs/feature-names.md`, `docs/agents/analyze.md`, `docs/gaps.md`, `docs/vision.md`. Descriptions of the MCP tools that say "7 days".

**Files touched**
Engine: `board_window.rs`, `board.rs`, `board_backend.rs`, `board_curves.rs`, `not_great.rs`, `commands/portfolio.rs`. Server: `board_query.rs`, `boards.rs`, `board_jobs/http.rs`, `openapi.rs`, `web/board_view.rs`. `agentkit/src/mcp*.rs` (descriptions). Ui: `components.rs`, `board/features.rs` (words only). Docs above.

**Acceptance**
- The current and the previous window have the same number of days, touch and do not overlap, in a zone with a clock change too.
- An event of today changes `today` and changes no number of the period.
- `?window=` values used today answer the same as before.
- The portfolio gives the same numbers before and after the change, mood included.
- Alerts, goals, digest, Ask and shared boards: their existing tests pass unchanged.
- `board_reads.rs` passes with no new allowed line.
- A second opening on the same day reads kept closed ranges (extend `board_cache.rs`).
- Measure the first opening with 28 days on the nightly bench data and write the time in the PR. If it is over 1 second, say which block is slow.
- Release note: the default answer of the API and MCP board changes, and how to ask for 7 days.

### UI4-0.3 · One period for every page that has a filter bar

Labels: `enhancement`, `area:engine`
Depends on: UI4-0.2

Screens: all with "Last 28 days"

**What changes**
An engine helper gives a page its period and the period before, from the same query fields as the board. Pages stop writing their own 30 days.

**Already in the engine**
`Filters::clause(days)`, `clause_at`, `clause_span`, `board_window::resolve_with`, `BoardQuery`.

**Missing**
- `Filters::period(now)` (name free): returns current and previous windows, the label, and the SQL clause of each. Default as UI4-0.2.
- One page moves in this PR as the example: Errors (`errors.rs`, near lines 242 and 359). Its command gains the same optional fields as the board in API, CLI and MCP. Called without them, it answers with the new default, and the description says so.
- The list of the others, moved by their own lot: `pages.rs`, `vitals.rs`, `routes` (lot 4); `people.rs`, revenue (lot 3 or 4); `forms.rs` (lot 4); `flows.rs`, `explore.rs`, heatmap (lots 4 and 6); `variants` (lot 3).
- Retention, Acquisition (90 days) and Releases never use it.

**Files touched**
`crates/engine/src/lib.rs` (or a new `period.rs`), `crates/engine/src/errors.rs`, `commands/` of errors, `openapi.rs`, one test file.

**Acceptance**
- For the same fields, the board and the errors page have the same first and last day.
- A period over 400 days or with its end before its start is refused with the message of the board.
- An error whose events are all outside the period is not in the list.

**Also needed by the other lots**
- One shared way to read "the period asked, at most N days". Today `Filters::clause(30)` ignores the chosen period (UI4-4.7, UI4-6.6, UI4-6.8).

### UI4-0.4 · Page header and filter bar

Labels: `enhancement`, `accessibility`, `area:ui`
Depends on: UI4-0.1, UI4-0.3

Screens: HomeA3 (header), all

**What changes**
Every page starts the same way: a title (24 px), one muted line with the facts, an ⓘ with the long explanation. On the right: the environment, the period, and "Filters". On a phone the buttons go under the title.

**Already in the engine**
Not an engine change. In the interface: `page_parts::page_header(title, line, actions)`, `components::context_bar`, `context_bar_kept`, `period_chip`, `period_fields`, `filter_sheet`, `waiting.rs` (`ShellFilters`, `waiting_shell`, D-371).

**Missing**
- `page_header` takes an optional ⓘ (from UI4-0.10; until then, use `glossary::help`).
- The bar has environment and period as buttons. Role, release and team go into one popover "Filters", with the number of active filters in its label. An active filter also shows as a removable word beside the bar, so nobody reads a filtered page as the whole.
- The period menu offers: last 28 days, last 7 days, since a release, two dates.
- A page says what it accepts: period (like the board), no period (Live), or a fixed text such as "Last 90 days" that is not a button.
- The line of facts uses the real window ("1 to 28 December" is the form, not the value).
- Slow pages keep their filters in the shell (D-371).

**Files touched**
`crates/ui/src/components.rs` (743 lines: move the bar to a new `filter_bar.rs`), `page_parts.rs`, `waiting.rs`, `app.css`, `assets/filters.js` if its selectors change.

**Acceptance**
- Applying one filter keeps the others and the parameters of the page (existing tests of `context_bar_kept` still pass).
- With two filters on, the label says two; without a script, Apply sends the form.
- A page with a fixed period shows text, not a button that does nothing.
- At 390 px the sheet opens from the bottom and its Apply button is reachable with the keyboard open.

**Also needed by the other lots**
- The head of a settings page: title, ⓘ, one fact, at most one main button, then tabs that scroll inside their own bar on a phone.
- A slot for the sentence above a list, and "N of M" with dates under the title.

### UI4-0.5 · How a value stands against its goal

Labels: `enhancement`, `area:engine`, `area:docs`
Depends on: none

Screens: HomeA3, HomeChurn, HomeErrors, Principles; used by lots 2 and 3

**What changes**
One engine function says how a value stands against the goal the owner set: no goal, better, too close to call, worse. Every page takes its colour from it.

**Already in the engine**
`goals.rs` (`Goal { target, up, deadline, … }`, `KPIS`, `status`), `ranges.rs` (`Range::of`, `Range::of_share`), `stats.rs` (`wilson`, `difference`), `ChurnLine.churn_rate_range`.

**Missing**
- `goals::standing(value, range, goal) -> Standing { None, Better, Close, Worse }`. Close when the 95% range contains the target. Without a range (an exact count) the value alone decides. Without a value: None.
- The goal of a measure: the open goal with the nearest deadline; else the last one that ended.
- `goal_standing`, `goal_target` and the range on the measures of the board, in JSON. `Status` does not change.
- The rule in `docs/kpis.md`: a comparison with a goal of the owner, not a judgement by OpenLens. Decision D-376, a few lines, refers to D-200 and D-253.

**Files touched**
`crates/engine/src/goals.rs` (check its length; else `goals/standing.rs`), `board.rs` (fields), `openapi.rs`, `docs/kpis.md`, decisions.

**Acceptance**
- For a goal "at most" and a goal "at least": moving the value across the target moves the standing from worse to better, and a range that contains the target always gives Close.
- The target equal to one end of the range is Close.
- A project without goals: every standing is None and the board makes no extra read.
- The words "good" and "bad" do not appear in the answer.

### UI4-0.6 · Measure tile, small curve and big chart

Labels: `enhancement`, `accessibility`, `area:ui`
Depends on: UI4-0.1, UI4-0.5

Screens: HomeA3 and its variants; charts of 47 mockups

**What changes**
Three parts, drawn as plain SVG by the server.
- **Tile:** icon, name, state icon, big number, "x before", small curve of the period. Its colour is its standing. The selected tile has a 12% tint and a 3 px bar on top.
- **Small curve:** 34 px high, current period only.
- **Big chart:** one point per day, the period before as a dashed line, the goal as a dashed line with its label, releases as vertical lines with their version, a dot on the last point, a box per day on hover and focus.

**Already in the engine**
`Curves`, `CurveDay`, `BoardWindow.releases_in_window`. In the interface: `components::sparkline`, `board/charts.rs` (`tile_curve`, `chart`, `release_days`, `window_releases`), `board/tiles.rs` (`kpi_tile`, `delta`).

**Missing**
- A module `crates/ui/src/measure.rs` with `tile`, `small_curve` and `big_chart`, independent of the board so lots 2, 3 and 4 can call them.
- A chart takes a list of days with optional values. A day without a value is a gap, not a zero.
- Two releases on near days: one label "2 releases", never two texts on top of each other.
- A text table of the chart (day, value, before) in a closed `<details>`, for screen readers and for people who want the numbers.
- The accessible name of a chart says the measure, the first value, the last value and the goal.

**Files touched**
New `crates/ui/src/measure.rs` and `measure_tests.rs`, `app.css`. `board/charts.rs` is not changed here (UI4-1.6 replaces it).

**Acceptance**
- The four standings give four colours and an icon with a text name; "no goal" has no icon.
- One day, no day, all values equal, a gap: a valid drawing each time, without `NaN` in the markup (test).
- The goal line is inside the drawing even when the goal is far from the values.
- The boxes per day open with the keyboard, or their content is in the table.
- Without a script: everything but the box is there.

### UI4-0.7 · Feature line, ring, trend arrow and breakdown row

Labels: `enhancement`, `accessibility`, `area:ui`
Depends on: UI4-0.1

Screens: HomeA3, HomePhone; Features, FeatureX (lots 3 and 4)

**What changes**
- **Feature line:** name, share of people, bar, ring with the share that finished, arrow. The bar is scaled so the longest one fills the width. The gained part is filled in green; the lost part is a dashed magenta outline. "+x pts" is written only when the change is clear.
- **Ring:** a share of 100%, with its number beside it.
- **Arrow:** up, down or flat, with its words: "+x pts, from a% to b%" or "No clear change, a% before".
- **Breakdown row:** name, thin bar, number, one muted line.

**Already in the engine**
`stats::difference` gives the 95% range of a change. In the interface: `charts.rs` (`barcell`, `bar_with`, `tenth`), `components::meter`.

**Missing**
- A module `crates/ui/src/feature_line.rs`. It receives the change and whether it is clear; it does not compute it (UI4-1.4 does).
- On a phone the line is a native `<details>`: the bar goes under the name, the sentence opens below.
- "No end step" when the feature has no success event, in place of the ring.
- The arrow shows direction only. It has no goal colour.

**Files touched**
New `crates/ui/src/feature_line.rs` and its tests, `app.css`.

**Acceptance**
- A change whose range contains zero draws no green, no magenta and no points, and its words say there is no clear change.
- The widths of two bars are in the same order as their shares.
- A feature with 0 people and one with 100% stay inside the row at 390 px, with a 40-character name.
- A screen reader gets one sentence per line, not five numbers without names.

### UI4-0.8 · Range line, day squares and small day bars

Labels: `enhancement`, `accessibility`, `area:ui`
Depends on: UI4-0.1, UI4-0.5

Screens: Goals, Goal (lot 2), Audience, Person (lot 3 and 4), Errors (lot 4)

**What changes**
- **Range line:** a track, the side of the goal lightly shaded, the 95% range as a thick pale line, a dot on the value, a vertical line on the goal.
- **Day squares:** one square per day, filled when the person came.
- **Day bars:** one thin bar per day, for a table row.

**Already in the engine**
`ranges::Range`, `goals::standing` (UI4-0.5). In the interface: `uptime_views.rs` (`bars`, `calendar`).

**Missing**
- A module `crates/ui/src/shapes.rs` with the three parts. `uptime_views::bars` stays as it is: its bars have states.
- The scale of the range line contains the value, the range and the goal, with a margin.
- Accessible name: "<measure>: <value> now, goal <target> or less. Too close to call."

**Files touched**
New `crates/ui/src/shapes.rs` and its tests, `app.css`.

**Acceptance**
- Dot, range and goal are inside the track for a goal far above and far below the value.
- A goal "at least" shades the other side than a goal "at most".
- 28 squares and 28 bars fit at 390 px.
- A day before the first data looks different from a day without a visit.

**Also needed by the other lots**
- The range line takes a mark for what was expected and a hollow dot for the value before (UI4-2.14), and works without a goal (UI4-3.13).

### UI4-0.9 · Rows: a line that opens in place, a setting row, choices

Labels: `enhancement`, `accessibility`, `area:ui`
Depends on: UI4-0.1

Screens: lists (lots 3 and 4), settings and administration (lot 5), Next actions (lot 2)

**What changes**
- **List line that opens in place:** the line is the summary; opened, it shows label and value rows, then the actions. The arrow turns.
- **Setting row:** label on the left (200 px), value and a muted second line, one quiet action on the right, a thin line between rows. On a phone the label goes above.
- **Pill filters, segmented choice, switch.**
- **Copy button** for a text to give to an agent.

**Already in the engine**
Nothing needed. In the interface: `page_parts::summary_card` and `Edit`, `input[role=switch]`, `more_menu`, `assets/copy.js`.

**Missing**
- A module `crates/ui/src/rows.rs`: `list_line`, `setting_row`, `pills`, `segmented`, `switch_row`, `copy_text`.
- `list_line` is a native `<details>`. A link inside the summary is not allowed: the link goes in the opened part.
- `pills` and `segmented` are links with `aria-current` when they change the address, and radio buttons inside a form. The switch keeps the word "On" or "Off".
- `copy_text` shows the text to select when the browser cannot copy.

**Files touched**
New `crates/ui/src/rows.rs` and its tests, `app.css`. Existing pages do not change here.

**Acceptance**
- Opening a line works with Enter and Space and without a script.
- A long value without spaces breaks inside the row at 390 px.
- axe finds no interactive element inside another.
- One existing settings page uses `setting_row` as the example (`project_settings.rs`, one card), with the same forms and the same tests.

**Also needed by the other lots**
- `list_line` has a second form: a link to a page.
- A search field in a GET form, pills with a count, pills with a remove button, and "Show more" as a link that keeps the filters.
- A state in words with an icon (Works, Failed, Up, Not checked), a card that is "being counted", a disabled switch with its reason, and the line of a danger zone.

### UI4-0.10 · ⓘ bubble, dialog and sheet

Labels: `enhancement`, `accessibility`, `area:ui`
Depends on: UI4-0.1

Screens: 111 mockups have an ⓘ; all dialogs

**What changes**
- **ⓘ:** a 28 px button (44 px on a phone). It opens on click, tap, Enter, and on hover with a mouse. The bubble is dark, 320 px at most.
- **Dialog:** a title, a close button, the fields, then Cancel and one main button. On a phone it is a sheet from the bottom.

**Already in the engine**
`Kpi` definitions. In the interface: `glossary.rs` (`info`, `help`, `vital_info`, `th_num`), `components.rs` (`ActionDialog`, `action_dialog`, `dialog_box`), `assets/dialog.js`, `.kpi-info`, `.kpi-def`, `.sheet`.

**Missing**
- One function for the bubble, used by `info`, `help` and `vital_info`, so the look changes everywhere at once.
- Hover: a script `info.js`, under 0.5 kB gzip. It opens the native popover after a short delay, keeps it open while the pointer is on it, and closes on Escape.
- The bubble stays inside the screen at 390 px.
- The close button in `dialog_box`.
- An action that cannot be undone has a red main button and says what is lost.

**Files touched**
`crates/ui/src/glossary.rs`, `components.rs` (dialogs), new `assets/info.js`, `lib.rs` (asset), `script_rule_tests.rs`, `app.css`. Do it after UI4-0.4 has moved the filter bar out of `components.rs`, or agree on who edits the file.

**Acceptance**
- Without a script, a click opens the bubble and Escape closes it.
- Two bubbles on one page have two ids (keep `column_tooltips_have_distinct_ids`).
- No text exists only on hover.
- A dialog gives the focus back to the button that opened it. A form refused by the server opens its dialog again with the values typed.

**Also needed by the other lots**
- `page_parts::more_menu` allows one ⋯ menu per page, because its anchor has a fixed name. It must allow one per line.
- The server can render a dialog open with its errors (`action_dialog` has `open`).

### UI4-0.11 · Menu: desktop, narrow rail and phone

Labels: `enhancement`, `accessibility`, `area:ui`
Depends on: UI4-0.1

Screens: HomeA3 (menu), Rail, NavPhone

**What changes**
The menu gets the order of the mockup: project switch, Search, Home, Next actions, Ask, Releases, Live, Quality, Behaviour, People, Product; at the bottom Project settings, Administration, the account and the fold button. Next actions shows how many decisions wait. The narrow rail shows a dot instead. The phone drawer has the same list.

**Already in the engine**
`actions.next` (`NextActions { actions, more, … }`). In the interface: `shell.rs` (`NAV`, `NavGroup`, `section_tabs`, `INSTANCE_TABS`, `user_menu`, `drawer`), the cookie of the rail, the `set_*_source` hooks that give request data to the shell.

**Missing**
- `NAV`: the new order and names. Product: Features, Goals, Flags, Surveys, Feedback, Handbook, Digest. Next actions is an entry. Tickets keeps its entry under Product until UI4-2.15 gives its page a new place: nothing else leads to the GitHub form before.
- Tabs of the other groups as they are in the mockups: check them against `NAV` and change the names only.
- The count: actions that wait for a decision. It must not run an analysis or slow the page: use the last known answer, through a source hook like the others, and show nothing when there is none.
- Administration only for people who may open it. My profile, Appearance and Log out stay in the account menu.
- Projects and Portfolio: links in the project switch.
- Names for the rail: `aria-label` on each icon, and a visible name on hover and focus.
- The footer line of `page()` is removed.

**Files touched**
`crates/ui/src/shell.rs` (702 lines; move the drawer to `nav_drawer.rs` if it grows), `shell_tests.rs`, `lib.rs` (hook), server `web.rs` or the module that sets the hooks, `app.css`, `scripts/e2e/screens.mjs`.

**Acceptance**
- Every page reachable from the menu before is reachable from the menu, a tab, the project switch or the palette. A test walks the list of routes.
- Each page lights one entry, and one tab when its group has tabs.
- With 0 decisions there is no badge. With some, the accessible name says how many wait.
- A member without rights sees no Administration.
- The count adds no read of events (test on a page that is not Next actions).
- Folding and opening work without a script and survive a reload.
- Phone: the drawer closes with its button, Escape and a tap outside; the focus returns to Menu; the list scrolls on a short screen.

### UI4-0.12 · Search and do: the Ctrl K palette

Labels: `enhancement`, `accessibility`, `area:ui`
Depends on: UI4-0.11

Screens: Palette

**What changes**
The palette has two groups, "Go to" and "Do". Each line has an icon, a name and a hint (its section or project). The first line is ready for Enter. It also finds the projects and the latest release.

**Already in the engine**
`Lookup` (command behind `/p/{id}/go`). In the interface: `goto.rs` (`places`, `goto_sections`, `PROJECT_ACTIONS`, `PROJECT_ADMIN_ACTIONS`, `ADMIN_ACTIONS`, `palette`), `palette.js`.

**Missing**
- The two groups, the hints, the projects the reader may open ("Switch project"), the latest release.
- Names in the list: "Set a goal", "Invite someone", "Add an alert channel", "Record a release". Only actions with an existing dialog, and only for people who may do them. If "Record a release" has no dialog, it opens the page that explains it.
- Other words for a page: "focus board" and "dashboard" find Home, "feature map" finds Features, "tickets" its page, "break down" its page.
- The empty answer: "Nothing matches. Try a page name, like "errors"."
- The help at the bottom: arrows to move, Enter to open.

**Files touched**
`crates/ui/src/goto.rs`, `assets/palette.js`, `crates/server/src/web/goto.rs` (an empty query redirects to Home today: it must show the full list instead), `app.css`.

**Acceptance**
- `every_palette_action_names_an_existing_dialog` still passes with the new list.
- A project the reader may not open is never in the page source.
- Without a script the Search link opens `/p/{id}/go`, which lists the same places, with an empty query too.
- The list follows the combobox pattern: arrows move, the active line is announced.
- `palette.js` stays under 4 kB gzip.

### UI4-0.13 · The names people read

Labels: `enhancement`, `documentation`, `area:ui`, `area:docs`
Depends on: UI4-0.11

Screens: all

**What changes**
"Focus board" is called "Home". "Churn rate" is "Churn". "Task completion" is "Finished". "Active users" is "Active people". The Home tile for speed is "Performance".

**Already in the engine**
The names are in: ui `board/tiles.rs`, `glossary.rs`, `people/churn.rs`, `digest_story.rs`, `team.rs`; engine `goals.rs`, `rules/words.rs`, `task_value.rs`, `feature_health/targets.rs`. "Focus board" is in about thirty files: engine (`lib.rs`, `commands/ask.rs`, `commands/actions/noted.rs`, `commands/tickets/compared.rs`), server (`ask.rs`, `setup.rs`, `openapi.rs`), ui (`team`, `setup_progress`, `maintainers`, `project_settings`, `get_started`, `releases`, `board_job`, `next_actions`, `cost`, `settings`, `people/retention`), `agentkit/src/mcp*.rs`, `README.md`, `ROADMAP.md`, `site/index.html`, `docs/`.

**Missing**
- The new words in these files. Public keys, routes, command and tool names do not change.
- A text already sent (a ticket or an issue that says "Focus board: …") is not rewritten. New ones say "Home".
- Past release notes and older design docs keep their words.
- Each definition in `docs/kpis.md` says the new name and the old one once.
- Tests: `shell_tests.rs`, `board/*_tests.rs`, `scripts/e2e/screens.mjs`, server tests that read the title.

**Files touched**
The list above. It touches many files for a few words: merge it alone, right after UI4-0.11.

**Acceptance**
- A test renders the main pages and finds "Focus board" and "Churn rate" in none of them.
- The OpenAPI diff has descriptions only.
- Rules and goals saved before the change keep working and show the new names.

### UI4-0.14 · Other charts: above and below zero, steps, paths, limits

Labels: `enhancement`, `accessibility`, `area:ui`
Depends on: UI4-0.1

Screens: Audience, Revenue, Churn, Flow, AlertRules, Heatmap

**What changes**
Shapes that several screens draw and that the measure chart does not cover, as plain SVG made by the server:
- bars that stack above and below zero, with a value;
- bars that go from a start to an end, step by step;
- a pair of values with a range ("left" against "stayed");
- a path: names with arrows, a number, a bar;
- a limit bar: a value and the mark of its limit.

**Already in the engine**
Nothing needed. In the interface: `board/charts.rs` (`barcell`, `bar_with`), `components::meter`.

**Missing**
A module `crates/ui/src/bars.rs` that receives numbers and draws them. It computes nothing.

**Files touched**
New `crates/ui/src/bars.rs` and its tests, `app.css`.

**Acceptance**
- No value, one value, all values equal, only negative values: a valid drawing each time, without `NaN`.
- The value and its limit are both inside the bar, also when the value is far past the limit.
- Each drawing has one sentence for a screen reader, and none says anything by colour alone.
- Nothing scrolls sideways at 390 px.

### UI4-1.1 · Performance: the share of visits that do well, by day

Labels: `enhancement`, `area:engine`, `needs-decision`
Depends on: none

Screens: HomeA3, HomeA3Perf

**What changes**
A new number: the share of visits where every page loads fast, answers fast and stays still, by the public Web Vitals limits. Per day, for the period and for the period before.

**Already in the engine**
`$vital` events with `vital_name`, `vital_value`; `vitals::waited()` (leaves out pages opened in the background); `VITALS_GUIDE` and `vitals::rating` (public limits); `session_day` in `storage/src/rollup.rs`, its SQL `session_day_sql` in `query/src/rollup.rs`; `WIDENED`, the list that makes old days be rolled up again when a column is added.

**Missing**
- Three nullable columns on `session_day`: the worst LCP, INP and CLS of the visit that day. Decision D-374.
- Old days are filled again while their events exist. Older days have no value: the curve has a gap, and "before" is absent if the period before is not covered.
- `performance` on the board: share, range, visits counted, visits before, value per day, and for each of the three vitals: share of good visits, visits counted, p75 of the worst value.
- A visit over midnight counts once in the period: take the worst of its days. In the daily curve it counts on each day.
- A visit that sent no vital is not counted. The answer gives how many visits sent one.
- `docs/kpis.md`: the definition and the difference with the p75 of the Pages page. The privacy doc: three more numbers per visit, no address.

**Files touched**
`crates/storage/src/rollup.rs`, `crates/query/src/rollup.rs`, `crates/server/src/rollup_pass.rs` only if needed, engine `vitals.rs` (or new `performance.rs`), `board.rs`, `board_curves.rs`, `openapi.rs`, docs.

**Acceptance**
- One slow page in a visit of several good pages makes the visit not good.
- A visit with one good vital and nothing else counts as good; a visit with none is not counted.
- The number is the same read from the daily table and computed from events, on the same day (relation test).
- A day rolled up before this version is read without an error, then filled by the pass.
- `board_reads.rs`: no new allowed line. A page in the background does not count.
- The size of `session_day` before and after, on the bench data, is written in the PR.

### UI4-1.2 · Churn for each day, and where people were last seen

Labels: `enhancement`, `area:engine`, `needs-decision`
Depends on: UI4-0.2

Screens: HomeA3, HomeChurn

**What changes**
The board gives churn for each day of the period and of the period before. It also says which features the people who left used last, next to those who stayed.

**Already in the engine**
`churn/line.rs` (`ChurnLine`: active at start, gone, rate, range, for today only), `churn.rs` (`churn_after_days`, the last place over 90 days, from events), `spans.rs` (days of each person as bits, D-328), `behind_pages` for background scans (D-310), `q.kept()`.

**Missing**
- One pass over `person_day` that gives the rate of 56 days. It runs once per closed day and at start, in the background. Decision D-375.
- The value of the tile is the one of the last closed day; "before" is the one of 28 days earlier.
- The last feature of each person: the row with the latest `last_interaction_ts` (or `last_ts` when it is empty). Without a feature: "Outside the features". For each place: people who left, their share, and the share among those who stayed. Three places, largest first.
- Not ready: the field says "being counted", which is not the same as "cannot be read".
- Too young: the date of the first possible number (first day plus twice `churn_after_days`), as the mockup of the first days shows.
- With a role or release filter: computed on demand from the daily table, with the same limits as other long numbers.
- An app with a `churn_event` counts the cancelled people on the day of the event, as `ChurnLine` does.
- A `churn_after_days` too long for the kept days: the rate of today only, no curve.

**Files touched**
`crates/engine/src/churn/line.rs`, new `churn/daily.rs`, `spans.rs` (one accessor), `board.rs`, `long.rs` and the server module that starts the background passes, `openapi.rs`, `docs/kpis.md`.

**Acceptance**
- The last point of the curve equals the rate of the tile and the one of the Churn page for the same day.
- Somebody who comes back is no longer counted as gone from that day on, and the older days do not change.
- The shares of places among those who left add up to 100% before the list is cut to three.
- Opening Home twice runs the pass zero times.
- After an erasure of a person, the kept numbers are computed again.
- Only people measured in detail are counted, and the answer says it when anonymous people exist.

**Also needed by the Churn page**
- The 95% range of each day, for 28 days and the 28 before. Home and Churn call the same function.
- `spans.rs` knows that someone cancelled, not when. The day of the cancellation is needed: a cancelled person counts as gone from that day, not before.
- With a churn delay over 56 days, the kept 169 days do not hold both periods: the period before is absent, and the answer says so.
- No second scan of the people.

### UI4-1.3 · New, back and left: what makes the number of people change

Labels: `enhancement`, `area:engine`
Depends on: UI4-0.2

Screens: HomeA3

**What changes**
Under Active people, three rows explain the change: new (first visit in the period), back (away for the whole period before), left (here before, not now).

**Already in the engine**
`use_shape::Growth { active, before, new, back, stayed, left, … }` in `use_shape.rs`, for a period that follows the rhythm of the app (7, 28 or 84 days) in UTC days.

**Missing**
- The same split for the window of the board, in the reader's zone, with the filters of the board. Share the code, do not copy it.
- Totals of its own (`from`, `to`), so the page never shows a sum that is wrong.
- Anonymous mode: only people measured in detail can be followed. The rows have their own totals and the note says who is counted; the tile keeps the average per day.

**Files touched**
`crates/engine/src/use_shape.rs`, `board.rs`, `openapi.rs`, `docs/kpis.md`.

**Acceptance**
- Always: before + new + back − left = now.
- Without anonymous people, `to` equals the number on the tile.
- With no period before, the field is absent.
- For 28 UTC days, the split equals the one of `use.shape`.

### UI4-1.4 · Features: what changed, and is it clear

Labels: `enhancement`, `area:engine`
Depends on: UI4-0.2

Screens: HomeA3, HomePhone; Features (lot 4)

**What changes**
For each feature: the share of people and the share that finished, now and in the period before, and whether each change is clear.

**Already in the engine**
`FeatureUse { users, completed_users, share, success_rate, … }` in `board.rs`, `FeatureCurve.before` (users before, five features), `success_day`, `person_day`, `stats::difference`.

**Missing**
- `users_before`, `share_before`, `completed_users_before`, `finished_before` for all features, from the daily tables.
- The change of each share in points with its 95% range, and `clear`: the range does not contain zero. This is a property of the data, not a threshold of ours.
- The feature that grew the most and the one that fell the most, among the clear changes only. None is a valid answer.
- A feature added to the map in the period, or renamed: no "before" and the reason, not a jump from 0%.
- Anonymous mode: shares of averages per day on both sides, and no range when people cannot be counted once: `clear` is then absent.

**Files touched**
`crates/engine/src/board.rs` (check its length; else `board_features.rs`), `openapi.rs`, `docs/kpis.md`.

**Acceptance**
- The same people in both periods: no change is clear.
- `clear` is true only when both ends of the range have the same sign.
- People who finished are never more than people who used the feature, in both periods.
- A feature without a success event has no finished value, not 0%.
- One read more on the daily table at most; no raw event.

### UI4-1.5 · The three most frequent errors of the period

Labels: `enhancement`, `area:engine`
Depends on: UI4-0.3

Screens: HomeErrors

**What changes**
Under Sessions with errors, three rows: where it happened, how many sessions, the message, and one fact: "New in <release>", "Since <release>" or "Last seen on <day>".

**Already in the engine**
`errors.rs` (`error_groups_of`, `ErrorGroup { sample, sessions, first_seen, last_seen, releases, places, … }`), the kept long numbers (`long.rs`).

**Missing**
- The first release where the error was seen, among the events still stored. If the error is older than the events, say "Since before <first day>" or give no release.
- Which fact to show: "Last seen" when the latest release of the environment has traffic and the error was not seen in it; "New in" when its first release is in the period; "Since" otherwise.
- The three groups with the most sessions, kept for one hour, read in the background. Held to `$error`, so the guard of Home stays as it is.
- The number of sessions with an error, from `session_day`, as the title of the list.
- No text of an error in a daily table (D-026).

**Files touched**
`crates/engine/src/errors.rs`, `board.rs` (field), `long.rs`, server `openapi.rs`.

**Acceptance**
- `board_reads.rs` passes with no new line.
- An error seen in every release has the oldest one as its first.
- An error absent from the latest release says when it was last seen; with no traffic yet on that release, it does not.
- Sessions of one group are never more than all sessions with an error.
- The scan failing hides the three rows only, with its note.

### UI4-1.6 · Home: four measures and one chart

Labels: `enhancement`, `accessibility`, `area:ui`
Depends on: UI4-0.4, UI4-0.6, UI4-0.7, UI4-0.10, UI4-1.1, UI4-1.2, UI4-1.3, UI4-1.5

Screens: HomeA3, HomeA3Perf, HomeChurn, HomeErrors, HomeDark, HomePhone, HomePhoneInfo

**What changes**
Home starts with one card. On top, four tiles: Active people, Churn, Sessions with errors, Performance. Below, the big chart of the chosen tile, and what explains it:
- Active people: new, back, left. Link to Audience, filtered.
- Churn: three last places, against those who stayed. Link to Churn.
- Sessions with errors: the three errors. Link to Errors.
- Performance: three rows, loading, reaction, stability. Each has the share of good visits, the p75 and the public limit. No link per row.

**Already in the engine**
The fields of UI4-0.5 and UI4-1.1 to UI4-1.5, `Curves.series`.

**Missing**
- A module `crates/ui/src/board/measures.rs` that builds the card with the parts of UI4-0.6 and UI4-0.7.
- The choice: four radio buttons with the tiles as labels, four panels in the page, `:has(:checked)` to show one. `?m=people|churn|errors|performance` sets the checked one; another value opens the first.
- The header: title "Home", the dates of the period, "<n> people so far today", and the capture coverage inside the ⓘ.
- The text of the goal: "Goal: <target> or less. Now <value>, between <a> and <b>. The goal is inside this range: too close to call." or "No goal set. Set one to see this number in colour." It is in the ⓘ of the open panel, not on hover only.
- Links of each panel keep the environment, the period and the filters.
- Remove `board/tiles.rs` outcomes, the Trends card of `charts.rs`, and their CSS. `kpi_tile`, `delta`, `relative`, `barcell`, `bar_with` and `tenth` are used by other pages: move them to `components` or keep them.
- The shared Home (`/s/{token}`): the same card, no links, and small numbers hidden as `few_people` does today.

**Files touched**
`crates/ui/src/board/mod.rs`, new `board/measures.rs`, `board/tiles.rs`, `board/charts.rs`, `outcomes_tests.rs`, `curves_tests.rs`, `app.css`, server `web/board_view.rs` (`m`), `share.rs` if the call changes.

**Acceptance**
- Without a script, each tile shows its panel; the arrow keys move between tiles; a screen reader hears name, value, before and standing.
- The dates in the header are those of the window in the reader's zone.
- The page source has the colour class that matches the standing given by the engine, for the four standings.
- Phone: tiles two by two, chart under them, ⓘ at 44 px, a long value does not push the page sideways.
- The share page has no link to a page that needs a sign-in.
- With a filter on a role, the four links carry it.
- The page weight before and after is in the PR: four panels must not double it.

### UI4-1.7 · Home: what people use

Labels: `enhancement`, `accessibility`, `area:ui`
Depends on: UI4-0.7, UI4-1.4, UI4-1.6

Screens: HomeA3, HomePhone

**What changes**
A second card lists the five most used features, with the share of people, the change, and the share that finished. One sentence says which grew and which fell the most. A link opens all the features.

**Already in the engine**
The fields of UI4-1.4.

**Missing**
- `board/features.rs` rewritten with the feature line of UI4-0.7.
- The sentence: names only clear changes. One of the two missing: name the other. Neither: "No clear change in this period."
- The full sentence of a line: "<feature>: <n> of <total> people. <x>% in the period before. <y>% of them finished what they started, <z>% before." and "The difference is too small to call." when it is. On desktop the row opens it on hover, focus and click; on a phone the line is a `<details>`.
- With anonymous people, "<n> of <total>" is an average per day and the words say so.
- The unused features line and the most done tasks leave for the Features page (UI4-1.9).

**Files touched**
`crates/ui/src/board/features.rs`, `features_tests.rs`, `app.css`.

**Acceptance**
- The order is by share, the largest first; ties keep a stable order.
- No percentage of change is on the page when `clear` is false or absent.
- Fewer than five features: no empty row. The link says the real number of features.
- A feature line links to the page of the feature, except on the shared Home.

### UI4-1.8 · Home: first days, missing parts, no feature map, the agent line

Labels: `enhancement`, `accessibility`, `area:ui`
Depends on: UI4-0.9, UI4-1.6, UI4-1.7

Screens: HomeFirstDays, HomeMissing, HomeA3 (last card)

**What changes**
- **First days:** the period button says "Since <first day>". There is no "before", no arrow, no goal colour without a goal. The churn tile says from which day it can be known. One line says from which day changes show.
- **A part that cannot be read:** its tile or list says "Could not be read" and why. The others stay.
- **No feature map:** the second card explains that the agent reads the features in the code and writes `openlens.features.yaml`, with a button that copies the prompt.
- **Last line:** how many decisions wait, when the last analysis ran and by whom, link to Next actions. With no analysis and no goal: say it, and link to Goals.

**Already in the engine**
`UnreadReason`, `BoardBlock`, `analysed.last_analysis`, `actions.next`. In the interface: `board::unread_note`, `behind_lines`, `long_line`, `few_people`, the prompts of `get_started.rs`.

**Missing**
- The state of each tile: value, being counted, too early (with its date), cannot be read (with its reason), nobody yet.
- The prompt: reuse the one of the setup page; do not write a second one.
- Lines that stay on Home from the old board, one line each and only when they apply: open incident, alert rules that stopped, required setup step missing, population note.
- "By your agent" only when the last analysis has an author; the name of a person is not shown on the shared Home.

**Files touched**
`crates/ui/src/board/mod.rs`, `measures.rs`, new `board/states.rs`, `unread_tests.rs`, `app.css`.

**Acceptance**
- For each block that can be missing, a test makes it unreadable: the page answers 200, the note is in its place, the three other tiles are there.
- A project of one day, of 10 days and of 40 days: no "before" for the first two, and no "0% before" ever.
- The dates "from <day>" come from the first event and `churn_after_days`, and move when that setting moves.
- An empty project still leads to the setup, as today.
- Without a script the prompt can be read and selected.

### UI4-1.9 · The blocks that leave Home get their place

Labels: `enhancement`, `area:ui`
Depends on: UI4-0.11, UI4-1.6

Screens: none of lot 1; Timeline, Audience, Acquisition, Features, Feedback, Revenue, Install

**What changes**
Each block in the table "Where it goes" (section Gaps) is on its new page before it leaves Home. Lots 3, 4 and 5 redraw these pages later: this ticket only moves the blocks as they are.

**Already in the engine**
All these numbers exist and have a renderer in `crates/ui/src/board/`. The API gives them through `board`.

**Missing**
- For each row of the table: check whether the page already shows the number. If yes, only remove it from Home. If no, call the existing renderer from that page.
- At least these have no other place today, or it must be checked: "since your visit" (Timeline, with its route `POST /p/{id}/board/seen`), sessions by agents (Audience), the table of capture coverage (Install), active accounts (Audience), unused features (Features).
- A table in the PR: block, old place, new place, link.

**Files touched**
`crates/ui/src/board/mod.rs` (calls removed), `since.rs`, `agent_visitors.rs`, `visitors.rs`, `lifecycle.rs`, `friction.rs`, `seen.rs`, `in_flight.rs`; the target pages of the ui and their server handlers; `moved_tests.rs`. Tell lots 3 to 5: they edit the same pages later, so this goes first.

**Acceptance**
- `moved_tests.rs` has one line per block: absent from Home, present on its page.
- A block on a new page keeps its own "cannot be read" note.
- "Since your visit" still moves its mark forward when it is read, and only then.
- No page gets a raw read on every opening that Home did on demand.

### UI4-1.10 · Home computes only what it shows

Labels: `enhancement`, `area:engine`
Depends on: UI4-1.6, UI4-1.7, UI4-1.8, UI4-1.9

Screens: HomeA3 (speed)

**What changes**
The first part of the board stops reading mood, plans, lifecycle, visitors, flag cohorts, sessions by agents, frictions and accounts. They are read when a page or a caller asks for them.

**Already in the engine**
`board_detail` and `BoardBlock::Detail` (read on demand, D-263), `board_reusing`, `PeriodBlocks` (kept closed ranges), the prewarm in `boards.rs`.

**Missing**
- The blocks above moved from the first part to the detail.
- Callers of the first part checked one by one: portfolio (needs value, mood, vitals), share links, Revenue, timeline, Ask, `kpi_report`, insights. Each asks for what it needs.
- The JSON of the whole board keeps every key.
- `ALLOWED` in `board_reads.rs` loses the lines that are no longer needed (`ALLOWED_ON_DEMAND` may gain them).

**Files touched**
`crates/engine/src/board.rs`, `commands/board.rs`, `board_backend.rs`, `commands/portfolio.rs`, server `boards.rs`, `share.rs`, `crates/engine/tests/it/board_reads.rs`.

**Acceptance**
- The keys of `GET /api/projects/{id}/board` are the same before and after (test on the set of keys).
- `ALLOWED` is shorter than before.
- The portfolio and the shared Home give the same numbers as before.
- Nightly bench: opening Home cold and warm, before and after, over several nights, not one run. Aim: 1 second or less warm on the reference data.

## Lot 2: Next actions and Goals

| Ticket | Issue | Depends on |
|---|---|---|
| UI4-2.1 · Undo a decision on a next action | #1319 | none |
| UI4-2.2 · A proposal says its title, its work and what it expects | #1320 | none |
| UI4-2.3 · Facts and curve of a card as numbers | #1321 | none |
| UI4-2.4 · A proposal can ask to remove a feature | #1322 | UI4-2.2 |
| UI4-2.5 · A cheap count of the decisions waiting | #1323 | none |
| UI4-2.6 · History of what was expected and what happened | #1324 | UI4-2.1, UI4-2.2 |
| UI4-2.7 · A person records their own prediction after approving | #1325 | none |
| UI4-2.8 · A goal has a range and one reading against its target | #1326 | none |
| UI4-2.9 · Goals on churn and on performance | #1327 | UI4-2.8, UI4-1.1 |
| UI4-2.10 · Change a goal, and keep past goals | #1328 | UI4-2.8 |
| UI4-2.11 · Next actions as cards | #1329 | UI4-2.2, UI4-2.3, UI4-0.6, UI4-0.9, UI4-0.10 |
| UI4-2.12 · Why you dismiss, and undo | #1330 | UI4-2.1, UI4-2.11 |
| UI4-2.13 · The page of one recommendation | #1331 | UI4-2.1, UI4-2.6, UI4-2.7, UI4-2.11 |
| UI4-2.14 · History tab of Next actions | #1332 | UI4-2.6, UI4-2.13, UI4-0.8, UI4-0.9 |
| UI4-2.15 · The Tickets page goes away | #1336 | UI4-2.14, UI4-0.11, UI4-5.13 |
| UI4-2.17 · Goals page | #1337 | UI4-2.8, UI4-2.10, UI4-0.8, UI4-0.9 |
| UI4-2.18 · Dialog to set or change a goal | #1338 | UI4-2.9, UI4-2.10, UI4-2.17 |
| UI4-2.19 · Objectives in the new look | #1339 | UI4-2.17 |
| UI4-2.20 · Decisions, names and screenshots for this lot | #1340 | UI4-2.1, UI4-2.2, UI4-2.3, UI4-2.4, UI4-2.5, UI4-2.6, UI4-2.7, UI4-2.8, UI4-2.9, UI4-2.10, UI4-2.11, UI4-2.12, UI4-2.13, UI4-2.14, UI4-2.15, UI4-2.17, UI4-2.18, UI4-2.19 |

### UI4-2.1 · Undo a decision on a next action

Labels: `enhancement`, `area:engine`, `needs-decision`
Depends on: none

Screens: NextActions, NextPhone, NextHistory

**What changes**
- A person can take back an approval or a dismissal. The action returns to its state before.

**Already in the engine**
- `actions.approve`, `actions.dismiss`; `change()` already has the record before and after; `Tracked` in the project setting `actions`; the `decisions` journal in `meta/src/product_memory.rs`; `learnings.list`.
- `Choice::parse` drops unknown words, so an older version reads a journal with `undone` safely.

**Missing**
- `Tracked.last`: a decision id, the choice, the day, and the values of `approved`, `dismissed` and `asked` before it. Not written in JSON when empty.
- Command `actions.undo` (`Access::Write`): project, action, decision id. It restores the three values, adds an `undone` line to the journal, writes the audit line `action.undo`.
- Refused with a clear message when: another decision was taken since; a ticket is recorded for the action (give the issue link); the dismissal has ended; there is nothing to undo.
- A decision taken before this version has no `last`: undo clears `approved` or `dismissed`.
- `learnings.list` leaves an undone decision out of `decided`, `tried` and `dismissed`.
- The person's prediction stored by that approval is deleted, the agent's stays. This needs a delete in `product_memory.rs`.
- The command is on the list of commands without an MCP tool in `mcp_parity.rs`, with D-114 as reason.

**Files touched**
- `engine/src/commands/actions/undo.rs` (new), `actions.rs`, `learnings.rs`, `meta/src/product_memory.rs`, `agentkit/src/mcp_parity.rs`

**Acceptance**
- `engine/tests/it/decisions_inbox.rs`: approve then undo, and dismiss then undo, give a record equal to the one before; the inbox order is the same.
- Dismiss, undo, approve: the journal has three lines, `learnings.list` shows only the approval.
- `engine/tests/it/learnings.rs`: an undone approval is not judged and not in the calibration; the agent can predict again only under today's rules.
- Two people: undoing a decision that someone replaced is refused and changes nothing.
- With a ticket recorded, undo of the approval is refused and names the issue.
- An action record written before this version still loads.
- The `seen` mark of an action is the same before the decision and after the undo.

### UI4-2.2 · A proposal says its title, its work and what it expects

Labels: `enhancement`, `area:engine`, `area:docs`, `needs-decision`
Depends on: none

Screens: NextActions, NextDetail, NextPhone, NextHistory

**What changes**
- The agent can give a short question as title, the amount of work, and the value it expects by a date.

**Already in the engine**
- `propose_action` (MCP), POST `/api/projects/{id}/next-actions/{action}/propose`, `Proposal{note, draft, reader, case}`, `Case{options, recommendation, touches, answers}`, `Prediction{direction, size, confidence}`.

**Missing**
- `Proposal.title` (one line, 80 characters or fewer) and `Proposal.work` (one line, 40 or fewer).
- `Proposal.expected{metric, value, by}`: metric is one the ticket can measure (`plan::share_of` or a KPI), `by` is a day after today. It is kept beside the `Prediction`, not inside: `Prediction` refuses unknown fields.
- All three optional and not written when empty, so marks of old proposals do not change.
- `seen::mark` covers the three fields when present.
- The tool description tells the agent to write a question a person can answer with yes, and no name of a person or account.

**Files touched**
- `engine/src/commands/actions/propose.rs`, `actions/seen.rs`, `agentkit/src/mcp_commands.rs`, `server/src/openapi.rs`, docs of the API and MCP

**Acceptance**
- A proposal without the new fields gives the same JSON and the same mark as before (test with a stored example).
- A changed title makes an old mark refuse the decision (D-325).
- Too long, unknown metric, or past date: `Error::Invalid` that names the field.
- MCP, CLI and API accept and return the same fields; parity test passes.

### UI4-2.3 · Facts and curve of a card as numbers

Labels: `enhancement`, `area:engine`
Depends on: none

Screens: NextActions, NextDetail, NextPhone

**What changes**
- A card can draw up to three facts (label, value, change tag) and one curve over 28 days.

**Already in the engine**
- `findings::Number{read, label, value, before, n, n_before, share, days, days_before}`; `ranges::change`; `FeatureCurve` in `board_curves.rs` (daily tables); series of a goal's KPI.

**Missing**
- `Finding.numbers`: the structured numbers behind `evidence`, for recorded findings and for a missed goal. `evidence` stays as it is.
- The tag: "New" without a value before; "No clear change" when the range of the change holds zero; else the change. No good or bad colour unless the KPI has a direction and a range.
- A read for one feature: 28 days and the 28 before, from the daily tables. For a missed goal, the KPI's daily series. For other kinds, no curve.
- `FeatureCurve` stops at 31 days a window: 28 fits, do not raise it.
- "Watch 3" is not built: no session list is kept behind a number. The card keeps the links of the finding.

**Files touched**
- `engine/src/commands/actions/{inbox,noted}.rs`, `engine/src/board_curves.rs`

**Acceptance**
- `engine/tests/it/next_actions.rs`: a feature finding gives its numbers with n and before; one with no numbers gives an empty list and its sentences.
- `engine/tests/it/board_reads.rs` style guard: the curve reads no raw event.
- An account finding still never names the account.
- A curve that cannot be read is an error for that part only.
- Days with no data are gaps, not zeros, when the day was not measured.

### UI4-2.4 · A proposal can ask to remove a feature

Labels: `enhancement`, `area:engine`, `area:docs`, `needs-decision`
Depends on: UI4-2.2

Screens: NextActions, NextHistory

**What changes**
- "Remove X?" is a normal card. Once approved, the ticket carries the steps of a removal and is counted as one.

**Already in the engine**
- `features.subtraction` (API `/subtraction`, MCP `subtraction_review`), `retire_flag` (`retire-<key>`), `plan()`, ticket kind `retire`, `learnings.retired`.

**Missing**
- Today the finding is of kind `feature`, so its draft measures `success:<key>` and has no removal steps. A `retire` ticket has another id than the action, so approval and ticket are not linked.
- `retire: true` in `propose_action`, only for a finding of kind `feature`. The draft then holds the removal plan, the flag `retire-<key>` and the right metric, and keeps the action's id.
- `tickets.record` on that action uses the stored draft. `learnings.retired` counts it as well as kind `retire`.
- `next_actions` gives, for that card, value and effort with their windows (30 and 60 days).

**Files touched**
- `engine/src/commands/actions/propose.rs`, `engine/src/subtraction.rs`, `commands/tickets/record.rs`, `learnings.rs`, `agentkit/src/mcp_commands.rs`

**Acceptance**
- Propose with `retire`, approve, record: one ticket, same id as the action, flag `retire-<key>`, listed in `learnings.retired`.
- `retire` on another kind of finding is refused with a clear message.
- A `retire` ticket recorded the old way still works and is still counted.

### UI4-2.5 · A cheap count of the decisions waiting

Labels: `enhancement`, `area:engine`
Depends on: none

Screens: all (menu), Home

**What changes**
- The number beside Next actions in the menu can be read on every page.

**Already in the engine**
- `actions.list` (runs `everything()`, `goals::evaluate` and the full board: too slow here); project settings `actions`, `tickets`, `goals_snapshot` (written by the hourly pass); recorded findings.

**Missing**
- A function that counts the actions to decide from meta only: findings, tracked actions, tickets, and the missed goals of `goals_snapshot`.
- It counts all that waits, not only the five shown.
- It uses the same rule as the inbox to say whether an action waits. Move the rule to one shared pure function.

**Files touched**
- `engine/src/commands/actions/{inbox,route}.rs`

**Acceptance**
- Test: for a project with each state, the count equals the number of actions to decide of `actions.list` right after an hourly pass.
- Test: the count runs no analytics query.
- If meta cannot be read, the menu shows no number, not 0.

### UI4-2.6 · History of what was expected and what happened

Labels: `enhancement`, `area:engine`, `needs-decision`
Depends on: UI4-2.1, UI4-2.2

Screens: NextHistory, NextHistoryPhone

**What changes**
- One command gives every decision with the value before, the value expected, the value now and its 95% range.

**Already in the engine**
- Journal `decisions`, `predictions`, `Ticket{baseline, baseline_n, target, issue, shipped_in, concluded, outcome}`, `tickets.measure` with `evidence.compare`, `plan::share_of`, `ranges::Range::of`, `learnings.list`.

**Missing**
- A daily job: for each shipped ticket whose metric is a share, count and total from the day after the release to yesterday, 90 days at most. It stores count, total, first and last day. It stops at 90 days or when the finding concludes.
- Read the daily tables where they hold the metric. Where they do not, read one closed day at a time and add it to the stored totals, never the whole window again.
- Totals of users over several days cannot be added. For those metrics, store what the closed-day tables of people allow, and in anonymous mode use the average per day, or say it is not measured.
- Command `actions.history` (`Access::Read`): state filter (`all`, `under_way`, `shipped`, `dismissed`), page, counts per state. Each row: action id, title, decision, day, release, metric, before, expected, now, low, high, share, issue, agent's conclusion, reason of the dismissal.
- Expected is `expected.value` of the proposal; else the baseline plus or minus the size of the prediction; else absent.
- Reading, computed in one function: "better" when the whole range is past the mark in the good direction, "below" when it is on the other side, "too close" when it holds the mark, none without an expected value, a range or a direction.
- Tickets without a decision: rows with `decision: none`.
- `Calibration.right` next to `judged`. `brier` stays.
- API `GET /api/projects/{id}/next-actions/history` and an MCP tool.

**Files touched**
- `engine/src/commands/actions/history.rs` (new), `commands/tickets/{measure,hourly}.rs`, `commands/learnings.rs`, `meta`, `server/src/api/` (new file), `agentkit`

**Acceptance**
- Test: for a seeded ticket, the stored totals equal `tickets.measure` over the same days.
- Test: running the job twice for one day changes nothing.
- Test: opening the history reads no raw event.
- Test: the three readings and the "none" case, each at the edge of the range.
- A metric without a range has a value and no reading. A dismissed action has no value.
- `right` is never above `judged`; an undone decision is not a judged one.
- With 5,000 journal lines the command answers one page, not all.

### UI4-2.7 · A person records their own prediction after approving

Labels: `enhancement`, `area:engine`
Depends on: none

Screens: page of the recommendation

**What changes**
- The prediction of a person leaves the Approve form and is made from the page of the recommendation.

**Already in the engine**
- `ApproveInput.prediction`, `predictions` with an author, `ui/src/product_memory.rs` (`expect_fields`), `ExpectForm`.

**Missing**
- Command `actions.predict` (`Access::Write`), for a person only. Same rules as today: one per author and attempt, never replaced, refused once the ticket is closed.
- `ApproveInput.prediction` stays accepted.
- Route POST `/p/{project}/actions/{action}/predict`. No API, no MCP: listed in `mcp_parity.rs` (an agent predicts through `propose_action` and `tickets.record`).

**Files touched**
- `engine/src/commands/actions/predict.rs` (new), `server/src/next_actions.rs`, `agentkit/src/mcp_parity.rs`

**Acceptance**
- Test: predict after an approval gives the same stored line as predict with the approval.
- Test: a second one, one by an agent, and one after the ticket is closed are refused with a reason.
- After an undo then a new approval, a person can predict again.

### UI4-2.8 · A goal has a range and one reading against its target

Labels: `enhancement`, `area:engine`
Depends on: none

Screens: Goals, GoalsPhone, GoalsSet, Home, detail of a feature

**What changes**
- Each goal gives its 95% range and one of: better than the goal, too close to call, worse than the goal, no range.

**Already in the engine**
- `GoalRow{current, status}`, `ranges::Range`, `ranges::of_share`, `commands/goals/now.rs` (KPI to block), `ChurnLine.churn_rate_range`.

**Missing**
- `GoalRow.low`, `high` and `n`, filled for each KPI that is a share with a known total. Absent for the others.
- One pure function `against(range, target, up)`. Home (lot 1), the feature page (lot 3) and UI4-2.6 use it too, none writes its own.
- For several goals on one KPI: a function that gives the one with the nearest date.
- `status` (D-216: reached, missed, open, not measured) does not change. The reading is a new field.
- The hourly snapshot stores the range, so a page can read it without the board.

**Files touched**
- `engine/src/goals.rs`, `commands/goals.rs`, `commands/goals/{now,hourly}.rs`, `ranges.rs`

**Acceptance**
- Test per share KPI: the range equals the one shown on the page that owns the number.
- Test: target on the edge of the range is "too close"; both directions covered.
- Test: a count, a p75 and an amount give no range and no reading.
- `engine/tests/it/goals_hourly.rs` passes: a KPI read alone has the same value and range as from the board.
- A snapshot stored by the version before still loads.

### UI4-2.9 · Goals on churn and on performance

Labels: `enhancement`, `area:engine`, `area:docs`, `needs-decision`
Depends on: UI4-2.8, UI4-1.1

Screens: Goals, GoalsSet, Home

**What changes**
- Three new KPIs: `churn` (lower is better), `performance` (higher is better) and `active_people` (higher is better). Goals shows them over the same 28 days as Home, so that one measure has one value.

**Already in the engine**
- `engine/src/churn/line.rs` (`ChurnLine`, kept 1 hour, `person_day` for closed days), `churn_after_days`, the `KPIS` list, `suggest()`.
- "Finished" per feature is already a goal: `success:<feature>`. Nothing to add for it here.

**Missing**
- `churn`: people active at the start of the window who did not come back. Only people measured in detail. In anonymous mode, or with too short a history, it is listed under "not available" with the reason.
- `performance`: visits with LCP, INP and CLS all good over visits measured. Uses lot 1's read; no second computation.
- `block_of` and `part_of` for both, best release for `suggest()`, and the wording of the target ("8% or less").
- Names in the API, MCP `set_goal`, CLI and docs.
- The two parts can be two PRs if lot 1's read is late: do `churn` first.

**Files touched**
- `engine/src/goals.rs`, `commands/goals/now.rs`, `engine/src/churn/line.rs`, docs of the KPIs

**Acceptance**
- Test: the goal's value equals the number on Retention (churn) and on Home and Performance (performance), same window.
- `goals_hourly.rs` covers both KPIs.
- Test: a project in anonymous mode refuses a `churn` goal with a clear message; an existing one reads "not measured", never 0.
- The suggested target is the best release or a step of 10%, whichever is closer, in the right direction for each.
- An old map or goal file loads unchanged.

### UI4-2.10 · Change a goal, and keep past goals

Labels: `enhancement`, `area:engine`, `area:docs`, `needs-decision`
Depends on: UI4-2.8

Screens: Goals, GoalsPhone, GoalsSet

**What changes**
- A goal's target, date, owner and guardrails can change without losing the goal. A goal past its date is kept with its last value.

**Already in the engine**
- `goals.set`, `goals.delete`, `Goal{id, kpi, target, up, deadline, owner, baseline, created, guardrails, releases}`, `Archived` for objectives, the hourly pass.

**Missing**
- `goals.change` (`Access::Write`): id and the fields to change. The KPI and the direction cannot change: that is another goal. Id, baseline and day of creation stay. Audit line with old and new values. PATCH `/api/projects/{id}/goals/{goal}`, MCP tool `change_goal`, CLI.
- `Goal.ended{day, value, low, high, reached}`: written once by the hourly pass on the first pass after the last day, from closed days. For a goal in releases, when the last release of the count is out.
- If the last value cannot be read, the pass tries again; the goal says "last value not read yet".
- Ended goals do not count toward the 50, are not evaluated again, and are listed apart in `goals.list`. Keep the last 100; the oldest leaves first.
- A missed goal stays a next action (`Missed`) until it is decided.
- Objectives keep reading an ended goal they refer to.

**Files touched**
- `engine/src/commands/goals.rs`, `goals/{change (new),store,hourly}.rs`, `server/src/api/`, `agentkit`, docs

**Acceptance**
- Test: change the target; the id, the objective that uses it and the guardrails still match; the next pass reads the new target.
- Test: the day after the date, the goal has `ended`; a later change in the data does not change it.
- Test: goals already past their date at the update are ended once, with the value of their last day if it can be read, else marked not read; no wrong value is stored.
- Test: a missed ended goal is still a next action, and leaves once decided.
- MCP parity passes; read tokens cannot change a goal.

### UI4-2.11 · Next actions as cards

Labels: `enhancement`, `accessibility`, `area:ui`
Depends on: UI4-2.2, UI4-2.3, UI4-0.6, UI4-0.9, UI4-0.10

Screens: NextActions, NextDetail, NextPhone, NextDetailPhone, NextSwipe

**What changes**
- One decision at a time: a question, one sentence, a curve, up to three facts, what the agent proposes, three buttons.

**Already in the engine**
- `actions.list` (five and `more`), `openlens_engine::analysed::last_line`, Approve, Dismiss and Ask forms, `seen`.

**Missing**
- Heading, ⓘ text, last analysis, tabs "To decide n" and "History".
- Up to five cards in the page. The first one shows; a card shows when its address (`#card-…`) is the target. Previous, next, segments and Later are links. Each card says "n of N"; the current segment has `aria-current`; each segment is named by its card title.
- Details in a native `details`: links, why, other options with cost, what it touches, guardrails, the ticket, "Ask your agent for more". A card that waits for the agent's answer says so.
- Dismiss, Later, Approve stay in view at the bottom, also when the card is open. Later saves nothing.
- `cards.js`: a swipe of more than 80 px follows the previous or next link. It never decides, leaves vertical scroll alone, and starts no animation with `prefers-reduced-motion`. Left and right arrow keys when the card has the focus.
- Without title, work or expected value, the card uses today's headline and note, and leaves out the empty lines.
- More than five: "n more: they show as you decide". Nothing left: "Nothing left to decide", the last analysis, a link to History. No agent yet: what to connect, as today.
- "Last analysis" and numbers from the engine only.

**Files touched**
- `ui/src/next_actions.rs` (311 lines; put the card in a new file), `server/src/next_actions.rs`, `cards.js`, styles

**Acceptance**
- `server/tests/it/decisions_inbox.rs`: every form of every card has the `seen` of its own card; a stale one saves nothing and returns to that card with the reason.
- Test: with 1, 5 and 7 actions, positions and links are right; the last card's Later goes to the first; with one card there is no previous, next or Later.
- Without JS: move through the cards, open the details, approve, dismiss, ask.
- Hidden cards cannot take the focus. After a move, the focus is on the card shown.
- A failed curve leaves the card and its buttons in place.
- `cards.js` under 4 kB gzipped, all scripts under 20 kB (`ui/src/script_rule_tests.rs`).
- A browser test swipes and checks that nothing was decided.
- At 390 px the bottom buttons never cover the last line of the card.
- Common criteria.

### UI4-2.12 · Why you dismiss, and undo

Labels: `enhancement`, `accessibility`, `area:ui`
Depends on: UI4-2.1, UI4-2.11

Screens: NextWhy, NextActions, NextPhone

**What changes**
- Dismiss asks why, with four answers in one tap. After a decision, a bar says what was done and offers Undo.

**Already in the engine**
- `actions.dismiss` with a required reason (500 characters), `DISMISS_DAYS`, `actions.undo` (UI4-2.1).

**Missing**
- A panel under Dismiss with four submit buttons: "Not now", "Too much work", "Already done", "I do not believe it"; a field "Another reason" with its button; Cancel. Native element, sheet on a phone.
- The words are constants in one place, also used by History.
- POST `/p/{project}/actions/{action}/undo` with the decision id, `ProjectWrite`, same CSRF guard as the other forms.
- After approve or dismiss, redirect to the page with the action and the decision in the query. The server reads the text of the bar from the stored decision, never from the query.
- The bar: "Approved" or "Dismissed for n days" (n from `DISMISS_DAYS`), the title, Undo. `role="status"`, stays until the next load.
- After Undo, the page opens on the card that came back and says "Taken back".

**Files touched**
- `ui/src/next_actions.rs`, `server/src/next_actions.rs`, route file, `server/tests/it/access/table.rs`

**Acceptance**
- Test: each of the four buttons stores its words as the reason; an empty free text is refused and nothing is lost.
- Test: a made-up query shows no bar and no text from the query.
- Test: undo of a decision someone replaced shows the reason of the refusal.
- Test: reload after undo does not undo twice.
- A read-only member sees no Dismiss, no Undo; the POST answers 403.
- Escape and Cancel close the panel and give the focus back to Dismiss.
- Common criteria.

### UI4-2.13 · The page of one recommendation

Labels: `enhancement`, `area:ui`
Depends on: UI4-2.1, UI4-2.6, UI4-2.7, UI4-2.11

Screens: page opened from NextHistory (not drawn)

**What changes**
- Each recommendation has an address: its content, its decision, its ticket, your own prediction.

**Already in the engine**
- `actions.list` with a state, `actions.history`, `tickets.record`, `actions.predict`, `actions.undo`.

**Missing**
- GET `/p/{project}/actions/{action}` (`ProjectRead`). It uses the open part of the card, not a copy.
- The decision with its day, the reason, Undo when it can still be undone, or why it cannot.
- "Your own prediction" (form of today), only while it is allowed.
- "Record the issue": address of the issue, and the day it was closed if it is. It calls `tickets.record`; it opens nothing in the tracker, and says so. Shown for an approved action without a ticket.
- `history` must stay a fixed path, never read as an action id. Ids are hashes, so they cannot clash; a test guards it.
- An unknown id gives a 404 page with a link to History. An action whose finding has gone shows what the journal kept.

**Files touched**
- `ui/src/next_action_page.rs`, `server/src/next_action_page.rs` (new), route file, access table

**Acceptance**
- `server/tests/it/links.rs` reaches the page from History.
- Test: record by hand, then the row is "Under way" with the link of the issue. A bad address is refused with the engine's message and the typed text stays.
- Test: another project's action id gives 404.
- An outside link is `https` only and has `rel="noopener noreferrer"`.
- Common criteria.

### UI4-2.14 · History tab of Next actions

Labels: `enhancement`, `accessibility`, `area:ui`
Depends on: UI4-2.6, UI4-2.13, UI4-0.8, UI4-0.9

Screens: NextHistory, NextHistoryPhone

**What changes**
- Every decision, with what was expected next to what happened. One sentence says how often the agent was right.

**Already in the engine**
- `actions.history` and `Calibration.right` (UI4-2.6).

**Missing**
- "Of n predictions checked, m were right", with an ⓘ on how it is counted and, there, the same count for people. Under one prediction checked, the sentence says none is checked yet.
- Filters as links with their count: All, Under way, Shipped, Dismissed. Rows by month, with "Today" first. "Show the older ones" is a link to the next page.
- A row: title (link to its page), decision with day and release, metric, range line with mark (expected), hollow dot (before) and dot (now), value, state.
- State words of decision 11. Green, orange and red only for the three readings; ink for the rest. The agent's conclusion follows, "Your agent: …".
- Rows without a range: before and now as text. Rows under way: "Ticket open" or the share of a flag. Dismissed: the reason, and Undo while it hides.
- "Filed without a decision" for tickets recorded by hand or by an agent.
- The range line has a text for screen readers with every value.
- The Brier score leaves the screen: remove `product_memory::calibration` from the UI.

**Files touched**
- `ui/src/next_history.rs`, `server/src/next_history.rs` (new), `ui/src/product_memory.rs`

**Acceptance**
- Test: each state gives its word; no "Worked" and no "Did not work" in the page.
- Test: a measure that cannot be read says so on its row; the other rows stay.
- Test: filters and pages keep each other in the address; counts match the rows.
- Test: a row not measured yet says when it was shipped and that the first closed day is still to come.
- On a phone each row is stacked and the scale keeps the full width.
- Common criteria.

### UI4-2.15 · The Tickets page goes away

Labels: `enhancement`, `area:ui`, `area:engine`, `area:docs`, `needs-decision`
Depends on: UI4-2.14, UI4-0.11, UI4-5.13

Screens: NextHistory, Project settings

**What changes**
- `/p/{project}/tickets` leads to History. The GitHub connection moves to Project settings, Install.

**Already in the engine**
- `tickets.list`, `record`, `measure`, `draft` and their API, CLI and MCP tools: none changes.
- POST `/p/{project}/tickets/target` (instance admin only) saves the repository and token.

**Missing**
- GET `/tickets` redirects to `/actions/history`. The POST keeps its address and rights, and returns to Install.
- The form becomes a setting row "GitHub": connected or not, the repository, Change, Disconnect. The token is never shown again.
- Every text and link that names the page. Texts: `engine/src/release_write.rs:721`, `engine/src/release_git.rs:530,639,654`, `engine/src/subtraction.rs:327`. Links: `engine/src/commands/actions.rs:491`, `actions/noted.rs:47`, `ui/src/board/findings.rs:50`, `ui/src/board/in_flight.rs:51,182,195,203,283`, `ui/src/next_actions.rs:220`, `ui/src/shell.rs:98`, `server/src/tickets.rs:209`.
- A link about one ticket goes to the page of its recommendation.
- `ui/src/settings.rs::tickets` and what only it used are removed.
- Anything the page showed and History does not (weekly series, control limits, "no longer followed"): on the page of the recommendation.

**Files touched**
- the files above, `ui/src/shell_tests.rs`, `scripts/e2e/screens.mjs`, `scripts/e2e/audit-shots.mjs`, `docs/feature-names.md`

**Acceptance**
- Test: the old address answers a redirect, for a read-only member too.
- `server/tests/it/links.rs` finds no link to `/tickets`; a search of the texts finds no "Tickets page".
- Test: a member who is not an instance admin sees whether GitHub is connected, and no form; the POST answers 403.
- API, CLI and MCP tests for tickets pass without a change.
- Common criteria.

### UI4-2.17 · Goals page

Labels: `enhancement`, `accessibility`, `area:ui`
Depends on: UI4-2.8, UI4-2.10, UI4-0.8, UI4-0.9

Screens: Goals, GoalsPhone

**What changes**
- One line per goal: value, range, target, state. Then the measures without a goal, with a suggested target.

**Already in the engine**
- `goals.list`, `suggest()`, projection, "What moved it", guardrails, app outcomes, the list of KPIs not available and why.

**Missing**
- Heading with the number of goals and the last date, both from the data.
- "Your goals": name, value, range line with the target, goal in words, reading, button "Change the goal on X". For `success:<feature>` the name is "X, finished".
- The line opens in place: trend chart with the target, projection, "What moved it", guardrails and their state, owner, deadline, app outcomes, Remove.
- "Without a goal": order of decision 24, "Suggested: …" with a Set a goal button, ⓘ on how the target is suggested. "All measures" opens the rest, and those not available with their reason.
- "Past goals n, m reached": value on the last day, target, date.
- No goal yet: the suggestions come first.
- Projection and chart are read when the page opens today; keep them out of the closed line if they cost a read (D-371: page first).

**Files touched**
- `ui/src/goals.rs` (523 lines and holds other pages: put the list in `ui/src/goals/list.rs`), `server/src/goals.rs`

**Acceptance**
- Test: a KPI without a range has no colour and says "no range for this measure".
- Test: each status of D-216 and each reading has its words; an unread goal says so on its line.
- Test: the anchors `#set-goal-h` (In flight) and `#set-objective` (palette) still lead to an open form.
- `server/tests/it/goal_guardrails.rs` passes on the opened line.
- Everything the page showed before is still reachable; list it in the PR.
- Common criteria.

### UI4-2.18 · Dialog to set or change a goal

Labels: `enhancement`, `accessibility`, `area:ui`
Depends on: UI4-2.9, UI4-2.10, UI4-2.17

Screens: GoalsSet

**What changes**
- One dialog: measure, target with − and +, date. It says at once where the value stands today against the target.

**Already in the engine**
- `goals.set`, `goals.change`, `suggest()`, `against()` (UI4-2.8), guardrails (3 at most), deadline as a day or a number of releases.

**Missing**
- Fields: Measure, "At least" or "At most" (from the KPI), target with its unit, By. Below: value now, best release with its value.
- More options: "Must not get worse meanwhile", owner, deadline in releases.
- `goal.js`: − and +, change of measure, live reading. It takes value, range, step and suggestion from `data-` attributes written by the server, and uses the same rule as `against()`.
- Without JS: a number field, a select, and the reading after saving. − and + are hidden.
- In change mode the measure is fixed; Remove stays on the line (typed word, as today).
- An error keeps the dialog open with what was typed.

**Files touched**
- `ui/src/goals/dialog.rs` (new), `goal.js`, `server/src/goals.rs`

**Acceptance**
- Test shared by Rust and the script: a small table of cases (range, target, direction, reading) that both must pass.
- Test: set and change without JS; the id does not change.
- Test: a KPI without a range shows value and target with no colour.
- `goal.js` under 4 kB gzipped, all scripts under 20 kB.
- Focus goes into the dialog, stays in, and returns to the button; the reading is announced politely, not at each key.
- Common criteria.

### UI4-2.19 · Objectives in the new look

Labels: `enhancement`, `area:ui`
Depends on: UI4-2.17

Screens: Goals (not drawn)

**What changes**
- Objectives and past objectives stay below the goals, with the same lines.

**Already in the engine**
- `goals.set_objective`, `goals.delete_objective`, `Archived`, `#set-objective`, 10 open objectives of 1 to 3 goals.

**Missing**
- One line per objective: its sentence, date, and each key result as a small goal line. "Set an objective" in a dialog. Past objectives closed by default, with their final values.
- An ended goal (UI4-2.10) inside an objective shows its last value and says it has ended.

**Files touched**
- `ui/src/goals.rs` (or `ui/src/goals/objectives.rs`), `server/src/goals.rs`

**Acceptance**
- Test: old archived objectives show the same labels and values as before.
- Test: set and delete work without JS; the timeline still opens them.
- If objectives cannot be read, the goals still show.
- Common criteria.

### UI4-2.20 · Decisions, names and screenshots for this lot

Labels: `documentation`, `area:docs`
Depends on: UI4-2.1, UI4-2.2, UI4-2.3, UI4-2.4, UI4-2.5, UI4-2.6, UI4-2.7, UI4-2.8, UI4-2.9, UI4-2.10, UI4-2.11, UI4-2.12, UI4-2.13, UI4-2.14, UI4-2.15, UI4-2.17, UI4-2.18, UI4-2.19

Screens: all

**What changes**
- The decisions above are written down, and the docs show the new pages.

**Already in the engine**
- Nothing to compute.

**Missing**
- One numbered decision for: undo and what it reverses (notes on D-114 and D-235); "n of m were right" on screen; the Tickets page removed (note on D-166); goals that end; orders in Alert rules (note on D-234). Take the next free numbers at merge time: other lots add some too.
- `docs/feature-names.md`: Next actions, its History, Tickets, Standing orders, Goals.
- User docs of next actions, goals, tickets and orders; the changelog.
- `scripts/e2e/screens.mjs` and `audit-shots.mjs`: cards, an open card, dismiss panel, undo bar, History, one recommendation, Goals, goal dialog, in both sizes and themes.

**Files touched**
- `docs/`, `scripts/e2e/`

**Acceptance**
- The guard on feature names and the link check of the docs pass.
- Each ticket's PR has already updated the API and MCP docs; this one adds none.
- No doc says "Tickets page" or "standing orders in Next actions".

## Lot 3, first half: people and money

| Ticket | Issue | Depends on |
|---|---|---|
| UI4-3.1 · Errors: a command that gives the page its lists | #1341 | none |
| UI4-3.2 · Errors: browsers, three sessions to watch and a text for the agent | #1342 | UI4-3.1 |
| UI4-3.3 · Errors page: the curve, what still happens, what was not seen since the release | #1343 | UI4-3.1, UI4-3.2, UI4-0.6, UI4-0.9 |
| UI4-3.4 · Errors page: failed requests and dependencies, folded at the end | #1344 | UI4-3.3 |
| UI4-3.5 · People: a list with the days each one was active | #1346 | UI4-3.6 |
| UI4-3.6 · Shape of use: twelve weeks, and a period the reader picks | #1345 | none |
| UI4-3.7 · Audience: who came, who left, how often | #1349 | UI4-3.5, UI4-3.6, UI4-3.8, UI4-3.9, UI4-0.8, UI4-0.9, UI4-0.14 |
| UI4-3.8 · All visitors: the map, devices and languages on their own page | #1347 | UI4-0.4 |
| UI4-3.9 · Accounts: one line per account, with its team | #1348 | UI4-0.9 |
| UI4-3.10 · Retention: three questions | #1350 | UI4-3.7, UI4-0.8 |
| UI4-3.12 · Churn: the comparisons once a day, with the closed days | #1351 | UI4-1.2 |
| UI4-3.13 · Churn page: the curve, when they leave, what differs | #1352 | UI4-1.2, UI4-3.12, UI4-0.6 |
| UI4-3.14 · Churn page: going quiet, the flag for them, and the rest | #1353 | UI4-3.13, UI4-3.5, UI4-0.8, UI4-0.10 |
| UI4-3.15 · Acquisition: the four steps, the first page and the names behind a channel | #1354 | none |
| UI4-3.16 · Acquisition page: from a visit to a habit, and where they come from | #1355 | UI4-3.15, UI4-0.7, UI4-0.9 |
| UI4-3.17 · Revenue: why an account moved, and whether the app has payments | #1356 | none |
| UI4-3.18 · Revenue page: the month, what moved it, the accounts that moved | #1357 | UI4-3.17, UI4-0.9, UI4-0.14 |
| UI4-3.19 · Lifecycle: every step, as a view of Acquisition | #1358 | UI4-3.16 |

### UI4-3.1 · Errors: a command that gives the page its lists

Labels: `enhancement`, `area:engine`
Depends on: none

Screens: Errors, ErrorsPhone

**What changes**
- A command `errors.list` with the filters, the origin, a period (7, 28 or 90 days, 28 by default) and a sort (`sessions` or `users`).
- It gives, beside the groups: sessions, sessions with an error, the same per day with the period before, the newest release with its first event and its sessions, and for each group whether it was seen since that release.
- `first_seen` looks back 90 days. A field says when the group was already there at the start of what was read.

**Already in the engine**
- `errors::error_groups_of` (20 groups, most users first, `Origin`), `failed_requests`.
- `board_curves::CurveDay` (`sessions`, `errored`, `error_rate`, `error_range`), from `session_day`. Its longest window is 31 days (`MAX_DAYS`).
- `verdict_read.rs`: first time of a group over 90 days, from `$error` events only.

**Missing**
- The command itself, the period, the sort by sessions, "since the newest release", the count of groups beyond 20.
- For 90 days, a point per week: `MAX_DAYS` stays.

**Files touched:** `engine/src/errors.rs`, new `engine/src/errors/list.rs`, new `engine/src/commands/errors.rs`, `commands/mod.rs`, `server/src/api.rs`, `server/src/openapi.rs`, `agentkit/src/mcp_parity.rs`.

**Acceptance**
- The present API answer keeps its fields and its order when no sort is given.
- Test: a group whose last event is before the newest release is not "seen since"; one event after it moves it back. With no release, the field is absent.
- Test: a group first seen 60 days ago, read over 28 days, gives its true first day; one present on the first day read says "before".
- Test: the daily shares read no raw event of a closed day (the `Reads` of the query engine, as in `board_reads.rs`).
- Anonymous mode: the users of a group stay an average of the days it came; the sessions are counted whole. `a_release_and_an_error_are_averaged_over_their_own_days` still passes.
- `mcp_parity` passes: the tool that reads errors runs the command.

### UI4-3.2 · Errors: browsers, three sessions to watch and a text for the agent

Labels: `enhancement`, `area:engine`
Depends on: UI4-3.1

Screens: Errors (open line)

**What changes** Each group gets its browsers with their sessions, at most three recorded sessions with the time of the error, the open next action about it, and a text to paste into a coding agent.

**Already in the engine** `last_session`, `linked` (browser sessions of a server error), `mark_replays`, `resolve_frames` (file and line from the source map), `commands::actions` (`Action`, with kind and subject).

**Missing**
- The browser: join the sessions of the group with their page views, which hold `$browser`. A session without one counts as "not known".
- Two more sessions than the last one.
- The link with an action: only when its subject is the fingerprint. No guess from the words.
- The text: message, resolved file and line, releases, places, counts, and the address of the page. No user id, no session id, no account.

**Files touched:** `engine/src/errors/list.rs`, new `engine/src/errors/context.rs`, `commands/errors.rs`.

**Acceptance**
- Test: two browsers in three sessions give two lines with the right counts.
- Test: only sessions with a recording are given; none gives an empty list, not a dead link.
- Test: the text holds no id of the planted person.
- The browser read is limited to the sessions of the 20 groups. If it fails, the groups still come, and the answer names what is missing.

### UI4-3.3 · Errors page: the curve, what still happens, what was not seen since the release

Labels: `enhancement`, `area:ui`
Depends on: UI4-3.1, UI4-3.2, UI4-0.6, UI4-0.9

Screens: Errors, ErrorsPhone

**What changes**
- Header: "x sessions of y met one".
- The curve *Sessions with errors, per day*, in the tone of its goal, with the period before and the releases.
- *Still happening*: message, place, sessions, a small bar per day, a word on when it began. The most sessions first.
- *Not seen since <release>*: same lines, last seen in place of the bars.
- A line opens in place: first seen, people, browsers, code, sessions to watch, "Copy for your agent", the action that waits.
- One other filter: origin (all, browser, server). Roles, releases, occurrences and last user go in the open line.

**Already in the engine** All of it after UI4-3.1 and UI4-3.2. The goal key is `error_rate`.

**Missing** The page. `manage.rs` is at 995 lines, so `errors` moves to a file of its own first (move and change in two commits).

**Files touched:** `ui/src/manage.rs`, new `ui/src/errors_page.rs`, `ui/src/lib.rs`, `server/src/web.rs` (handler moved to new `server/src/web/errors_page.rs`), `ui/assets/app.css`.

**Acceptance**
- Common criteria. On a phone a line shows the message, the place, the sessions and one word; no table.
- Without JavaScript: lines are `details`; the text for the agent can be selected; the copy button is absent.
- Red marks only a rate worse than its goal, and the error icon. Without a goal the curve is blue.
- No error: one sentence, and the curve stays. Origin "server" without a server SDK says how to get one, as today.
- The page is streamed, with its filters in the shell (D-371), and `period` is kept by every link.
- Curve and lists fail apart: a test for each.
- Test: the ids `last_user` and sessions are links only for a signed reader.

### UI4-3.4 · Errors page: failed requests and dependencies, folded at the end

Labels: `enhancement`, `area:ui`
Depends on: UI4-3.3

Screens: Errors (not drawn)

**What changes** One folded section *Requests that failed*: failed and interrupted requests, whether the server saw them, dependencies, and a link to Routes with the share of 5xx.

**Already in the engine** `FailedRequests`, `ReachSplit`, `dependencies.list`, `routes.list`.

**Missing** Nothing in the engine.

**Files touched:** `ui/src/errors_page.rs`, `ui/src/dependencies_table.rs`.

**Acceptance**
- Nothing of today's sections is lost: tests on `never reached the server`, the interrupted count and one dependency still pass, moved with the code.
- The summary gives the count, so nobody has to open it to know if there is something.
- A section that cannot be read is named in the page, not in the folded part only.
- On a phone the tables become stacked lines.

### UI4-3.5 · People: a list with the days each one was active

Labels: `enhancement`, `area:engine`, `needs-decision`
Depends on: UI4-3.6

Screens: Audience, AudiencePhone (the home's *New*, *Back* and *Left* open it)

**What changes** A command `people.list`: filters, period (`week`, `month`, `quarter`), state (`all`, `new`, `back`, `left`), search, page of 50. For each person: id, role, account, days active as a list of days, last day, state. With the four totals.

**Already in the engine**
- `spans::people`: one row per person with their days as bits, from `person_day`. It keeps counters only.
- `use_shape::count_changes`: the rule for new, back, stayed and left.
- `persons` (role, account, first seen) in `meta.db`.

**Missing**
- A read that gives rows. It asks for one page, sorted in SQL, and never holds everybody.
- The search: on the start of the id and of a named account. The value is bound, 200 characters at most.
- The floor of 3 users for the name of an account.

**Files touched:** new `engine/src/people_list.rs`, new `engine/src/commands/people.rs`, `commands/mod.rs`, new `server/src/people_api.rs`, `server/src/openapi.rs`, `server/src/population.rs` (`ANSWERS`), `agentkit` (tool and parity), `apps/openlens-cli/src`, `docs/privacy.md`, `docs/feature-names.md`, a decision.

**Acceptance**
- Test: the four totals equal those of `use.shape` for the same period and filters.
- Test (anonymous mode): a `cku_` id is never in the list nor in the totals, and the answer has `population`.
- Test: an account with 2 known users is not named, and a search for it gives nobody through the account.
- Test: an erased person is not in the next answer.
- Test: closed days come from `person_day`, no raw event.
- The team is left out unless asked. Order: last day first, then id, so that pages do not overlap.
- `access/table.rs` holds the new routes; a share link cannot reach them.

### UI4-3.6 · Shape of use: twelve weeks, and a period the reader picks

Labels: `enhancement`, `area:engine`
Depends on: none

Screens: Audience

**What changes** `use.shape` with `period=week` gives 12 changes in place of 8.

**Already in the engine** `use_shape::periods`, `days_read`, `spans::BACK` (169 days, more than the 92 needed). The input `period` exists.

**Missing** The number, and the texts that say 8.

**Files touched:** `engine/src/use_shape.rs`, `engine/tests/it/retention_page.rs` (`PERIODS`), `docs/kpis.md`.

**Acceptance**
- Test: `new + back − left` equals the change for each of the 12 weeks.
- `the_page_scans_the_people_once_and_the_features_once` still passes: no second scan.
- The digest and `kpi_report` (`Short`) do not change.

### UI4-3.7 · Audience: who came, who left, how often

Labels: `enhancement`, `area:ui`
Depends on: UI4-3.5, UI4-3.6, UI4-3.8, UI4-3.9, UI4-0.8, UI4-0.9, UI4-0.14

Screens: Audience, AudiencePhone

**What changes**
- Header: active people in the period and in the one before.
- *Who came and who left*: bars per week, stayed then new or back above the line, left under it.
- *How often they come*: people by number of active days, with *By role and feature* folded under it.
- *People*: search, All, New, Back, Left, and lines with the squares of the days. A line opens the person.
- Links at the end: *Accounts*, *All visitors*.

**Already in the engine** `Shape` (`growth`, `active_days`, `roles`, `features`, `sentences`), `people.list` after UI4-3.5.

**Missing** The page. Today's `usage::shape_card` moves here from Retention.

**Files touched:** new `ui/src/people/audience.rs`, `ui/src/people/mod.rs`, `ui/src/people/usage.rs`, new `server/src/explore/audience.rs`, `server/src/explore.rs`, `ui/src/people/tests.rs`.

**Acceptance**
- Common criteria. On a phone: 14 px squares at most, one line of 28; no sideways scroll at 390 px. For 12 weeks, one square is a week, and its text says so.
- Chips and search are links and a GET form. They keep the filters and the period. `?state=left` opens the list on Left, which is the address the home uses.
- *Left* lists people active in the period before, and says so.
- The sentence gives the number who left in the last week and in the week before. A test checks that it holds no other claim.
- The card says that whole days in UTC are counted, up to yesterday.
- Anonymous mode: the title says "people measured in detail" and the note is there. A test renders both modes.
- An app without sign-in: every visitor is a user (D-191), and the header says "visitors".
- The charts and the list fail apart. On a share link there is no list.

### UI4-3.8 · All visitors: the map, devices and languages on their own page

Labels: `enhancement`, `area:ui`
Depends on: UI4-0.4

Screens: none (today's Audience)

**What changes** Today's Audience content without the accounts moves to `/p/{project}/audience/visitors`, titled *All visitors*. It is part of the Audience tab. Same numbers, over 30 days.

**Already in the engine** `explore.audience`, unchanged.

**Missing** The route and its breadcrumb.

**Files touched:** new `ui/src/people/visitors.rs` (from `mod.rs`), `ui/src/shell.rs` (titles of the tab), new `server/src/explore/visitors.rs`, `server/src/web.rs` (route), `server/src/population.rs`, `scripts/e2e/screens.mjs`, `server/tests/it/access/table.rs`.

**Acceptance**
- The tests `the_audience_title_is_the_page_title_and_country_names_stay_in_the_map` and `the_audience_makes_its_shares_from_the_days` move with the code and pass.
- The credit to the country database and the map stays.
- Anonymous mode: averages per day, shares from the sums, note shown (`PAGES` matches the first word after the project, `audience`: check it with a test on the new address).
- On a phone the map keeps its table, open by a tap.
- Streamed, with the filters in the shell.

### UI4-3.9 · Accounts: one line per account, with its team

Labels: `enhancement`, `area:ui`
Depends on: UI4-0.9

Screens: none (the list model of the canvas names accounts)

**What changes** A page `/p/{project}/accounts`, in the Audience tab. A line reads: account, active of known users, change in points, last activity. It opens in place: users lost, back the next week, plan, revenue a month, how people feel, invitations, seats, days to 3 members. Above it, the growth of the accounts. The detail page of an account is out of scope.

**Already in the engine** `accounts.list` (sort, `idle_days`, `min_drop`, ranges), `teams` inside it, `Shape::accounts`.

**Missing** Nothing in the engine. The filters `idle_days` and `min_drop` have no form today.

**Files touched:** `ui/src/people/accounts.rs`, `ui/src/people/teams.rs`, `ui/src/shell.rs`, `ui/src/goto.rs`, `server/src/accounts.rs`, `server/src/population.rs` (`PAGES`), `scripts/e2e/screens.mjs`, `access/table.rs`.

**Acceptance**
- Accounts under 3 known users are never named: they are one line, "n small accounts together". A test renders 2 and 3 users.
- No word such as "at risk" (D-216). Every share has its range.
- The six sorts stay, as links. No limit is set by default.
- An app that sends no `account`: the link on Audience is absent, and the page says how to send one.
- An app without subscriptions, moods or invitations shows none of these labels.
- `?accounts_sort=` on Audience redirects here, so old links work.

### UI4-3.10 · Retention: three questions

Labels: `enhancement`, `area:ui`
Depends on: UI4-3.7, UI4-0.8

Screens: Retention, RetentionPhone

**What changes**
- *How long they stay*: the curve with its values at 7, 30, 60 and 90 days, and one sentence.
- *Do they come back?*: the table, with a sentence that compares two cohorts.
- *How often they use each feature*: the middle number of days between two uses on a range line, with a mark for what the map expects.

**Already in the engine** `churn::stay` (`survival` holds 7, 30, 60 and 90), `retention_cohorts`, `retention_trend`, `use.rhythm` (`median_days`, `low`, `high`, `declared`, `differs`).

**Missing** Nothing. The people behind a cell are `share × users`, rounded.

**Files touched:** `ui/src/people/retention.rs`, `ui/src/people/usage.rs`, `server/src/explore.rs` (`retention`: one read less), `ui/src/people/tests.rs`.

**Acceptance**
- Every cell keeps its number; the shade is a class `p0` to `p10`, as today.
- On a phone: weeks 1, 2, 4 and 6 by CSS, the others one tap away in a `details`. No sideways scroll.
- The last value of each row says that its week is still running.
- "No clear change" follows `retention_trend` and its ranges, not a limit in the page.
- A feature without a rhythm shows a dash and why (`Interval::why`). "Expected" shows "Not said" when the map declares nothing.
- The line on days not counted stays. The three cards fail apart, as `a_retention_block_that_cannot_be_read_leaves_the_others` checks.
- `the_page_scans_the_people_once_and_the_features_once` still passes. Nothing new is stored.
- Anonymous mode: only people measured in detail, with the note.

### UI4-3.12 · Churn: the comparisons once a day, with the closed days

Labels: `enhancement`, `area:engine`, `area:platform`, `needs-decision`
Depends on: UI4-1.2

Screens: Churn; also the chart of the home

**What changes**
- `explore.churn` is made of two parts. The light one (rate, days, weeks of leaving, quiet people) comes from `person_day` when asked. The heavy one (comparisons, friction, last places, early features, releases, roles, who came back) covers the closed days, is made after the day is closed, and is kept until the next one.
- The page never waits for the heavy part. Not ready: that card says that it is being counted, and since when.

**Already in the engine** `churn/people.rs` (`friction`, `last_seen`, `places`, `early`, `arrivals`, `back`), `Kept` (one computation at a time, emptied by an erasure), `QueryEngine::behind_pages`, the rollup pass (`server/src/rollup_pass.rs`).

**Missing**
- A keeping time that ends with the next closed day, and a decision that amends D-266.
- The computation in the background after the pass, for the default filters. Other filters start it when asked.
- One scan after the other, to lower the memory peak.

**Files touched:** `engine/src/churn/people.rs`, `engine/src/churn.rs`, `engine/src/commands/explore.rs`, new `server/src/churn_daily.rs`, `server/src/rollup_pass.rs`, a decision, `docs/benchmarks.md` after the nightly.

**Acceptance**
- The API, CLI and MCP keep the fields of `ChurnReport`, with a new `counted_to` date for the heavy part. They wait for it, as today: an agent asks once.
- Test: an event that arrives today does not run the heavy queries again; closing a day does.
- Test: an erasure empties the kept part at once, also one being computed.
- Test: a heavy part that fails leaves the light one, and is tried again later.
- Nothing is written to the disk. After a restart the page shows the light part.
- The nightly gives the time and the peak memory of the Churn page before and after. This is reported, not asserted in a test.

### UI4-3.13 · Churn page: the curve, when they leave, what differs

Labels: `enhancement`, `area:ui`
Depends on: UI4-1.2, UI4-3.12, UI4-0.6

Screens: Churn, ChurnPhone

**What changes**
- Header: "x of y people left", with the delay behind ⓘ and a link to where it is set.
- The curve in the tone of its goal, with its range behind ⓘ.
- *When they leave*: five bars, weeks 1 to 4, then 5 and more.
- *What differs from those who stayed*: four comparisons, then *All comparisons*.

**Already in the engine** `leave_week`, `comparisons` (at most 20, with `interval`), `compared`, `suggested`. A goal on churn is added by lot 2; without it the curve is blue.

**Missing** The page.

**Files touched:** `ui/src/people/churn.rs`, new `ui/src/people/churn_compare.rs`, new `server/src/explore/churn.rs`, `ui/src/people/tests.rs`.

**Acceptance**
- *When they leave* names its own total: people who arrived in the 90 days and left. A test uses two different totals and checks that they are not mixed.
- A comparison has a colour only when its interval leaves out zero. "Too close to call" is written, not only coloured.
- ⓘ says that these are differences, not causes, and how many were compared, since some look large by chance.
- *Watch one* stays on a last place, with the filters kept.
- The suggested delay stays as one line, only when it differs from the one in use.
- Streamed; the filter bar is in the shell. The card being counted reads well without JavaScript: reload shows it.
- Nobody left: no zero chart, one sentence. Less than a churn window of data: the page says when the number comes.

### UI4-3.14 · Churn page: going quiet, the flag for them, and the rest

Labels: `enhancement`, `area:ui`
Depends on: UI4-3.13, UI4-3.5, UI4-0.8, UI4-0.10

Screens: Churn, ChurnPhone

**What changes**
- *Going quiet*: a line per person with squares, active days now and before, days of silence. Five, then *All*.
- The filter opens a small form: days without activity, active days lost.
- *Make a flag for them* opens a dialog with the share held out. CSV and JSON go under ⋯.
- *More about who left*, folded: win-back flags, early features, release and role of arrival, who came back, median lifetime, exit survey.

**Already in the engine** `Quiet`, `QuietUser`, `quiet_matched`, `explore.make_audience`, `explore.flag_audiences`, `quiet_export`.

**Missing** The days of each person: from the read of UI4-3.5, for the people listed only.

**Files touched:** new `ui/src/people/quiet.rs`, `ui/src/people/churn.rs`, `server/src/explore/quiet.rs`, `server/src/explore/churn.rs`.

**Acceptance**
- No limit by default. The title then says "the longest silence first". A test checks that no number is set by the page.
- The flag and the exports appear for an admin once a limit is chosen, and cover the same people as the list. The export is still written in the audit log.
- The dialog works without JavaScript, opens with its error inside, and says that the flag starts off and that the list is frozen.
- The account beside a person follows the floor of 3 users.
- The list counts today's activity: a person back this morning is not in it.
- `an_exit_survey_that_cannot_be_read_does_not_look_missing` and `win_back_flags_that_cannot_be_read_are_said` still pass. The texts of the survey keep their present access.
- On a share link: no list, no flag, no export.

### UI4-3.15 · Acquisition: the four steps, the first page and the names behind a channel

Labels: `enhancement`, `area:engine`, `needs-decision`
Depends on: none

Screens: Acquisition

**What changes** The answer gets the steps for the whole project (visitors, accounts created, of them first success, of them came back), a grouping by first page, and the three most frequent hosts or campaigns of each channel.

**Already in the engine** `acquisition::acquisition` (`users`, `visitors`, `signed_up`, `reached`, `returned`, `judged`, `churned`; first or last touch), `never_linked`. The landing page view holds the path.

**Missing**
- *First success* and *came back* among the accounts created in the period: two sums on the same rows.
- Totals that include people without a known landing. Today the join leaves them out, so the rows can hold fewer accounts than were created.
- `by=page`, with paths grouped as on the Pages screen.
- The names, in one more grouping of the same rows.

**Files touched:** `engine/src/acquisition.rs`, `engine/src/commands/explore.rs`, `server/src/api/actions.rs`, `server/src/openapi.rs`, `docs/kpis.md`, a decision.

**Acceptance**
- Present fields and order do not change. An unknown `by` still gives channels.
- Test: a person who signed up before the period and came back in it is in no step after *Visitors*.
- Test: an account without a landing is in the totals, and a field says how many there are.
- Anonymous mode: visitors are an average per day, the share uses the sums, people signed in anonymously are in neither count (D-322). `the_visitors_of_a_channel_are_those_of_an_average_day` still passes.
- One host reached by one person can point to that person: a name shows from 3 people, the others are counted together.

### UI4-3.16 · Acquisition page: from a visit to a habit, and where they come from

Labels: `enhancement`, `area:ui`
Depends on: UI4-3.15, UI4-0.7, UI4-0.9

Screens: Acquisition, AcquisitionPhone

**What changes**
- Four steps, each with its share.
- One sentence with two channels and their counts.
- *Channel*, *Campaign*, *First page*, and a menu for the first or last visit.
- A line: name, people with a bar, first success as a ring, came back. It opens in place: visitors never linked, signup rate, left, names.

**Already in the engine** After UI4-3.15, all of it.

**Missing** The page. The mockup sends a line to Audience, which has no filter by channel: the line opens in place instead.

**Files touched:** new `ui/src/people/acquisition.rs` (from `mod.rs`), new `server/src/explore/acquisition.rs`, `server/src/explore.rs`, `ui/src/people/tests.rs`.

**Acceptance**
- The most people first. The ring has one colour, so it says no "good" or "bad".
- The sentence names the channel with the highest and the lowest share, with their counts, only when their 95% ranges do not overlap. Otherwise there is no sentence.
- `?by=source` and `?by=referrer` still answer; the chip in use then shows that name.
- "Visitors" is a lower bound: ⓘ says it. Cookieless mode says why there is no share.
- Steps are not drawn as a funnel in anonymous mode, since visitors and accounts are not the same people (D-341).
- Streamed, with the filters in the shell; today it is not.
- No landing yet: the present empty state.

### UI4-3.17 · Revenue: why an account moved, and whether the app has payments

Labels: `enhancement`, `area:engine`, `needs-decision`
Depends on: none

Screens: Revenue

**What changes**
- For each account whose amount changed in 30 days: the kind (new, back, more, less, left), the date, the plan, the seats before and after, and its active and known people.
- A date per project: its first payment seen, by subscription or by a success event with an amount.

**Already in the engine** `recurring::compute` (`AccountRevenue`: `now`, `before`, `users`, `plan`), `SubscriptionChange` (`at`, `seats`, `plan`, `status`), `recurring::seats`, `accounts.list` (`active`, `users`), `Behaviour`.

**Missing**
- The movement per account. The sort by size of the change, before the limit is applied: today the limit keeps the largest payers, and could drop the largest change.
- The active people of these accounts, in one bounded read.
- The date per project, set when a subscription is recorded or when the board's revenue finds a payment.

**Files touched:** `engine/src/recurring.rs`, new `engine/src/recurring/moved.rs`, `engine/src/recurring/tests.rs`, `commands/subscriptions.rs`, `meta/src/projects.rs` (one column), `server/src/boards.rs`, `docs/kpis.md`, a decision.

**Acceptance**
- Test: for each kind, one account, and the changes add up to `now − before` of the named accounts.
- Test: a change of seats and plan on the same day gives both facts, not one cause.
- An account under 3 known users is never named; those are one total ("small accounts"). An account that has left keeps the floor on its known users.
- Anonymous mode: the people of an account are those measured in detail, and the answer says so.
- An account whose people cannot be read gives its amounts, with "not known" for the people.
- The date survives an upgrade: a project with payments has it after its next board, without a visit to the page.

### UI4-3.18 · Revenue page: the month, what moved it, the accounts that moved

Labels: `enhancement`, `area:ui`
Depends on: UI4-3.17, UI4-0.9, UI4-0.14

Screens: Revenue, RevenuePhone

**What changes**
- Header: revenue a month, and from how many accounts.
- *Recurring revenue, a month*: 12 bars. *What moved it*: from the start of the month to its end.
- *Accounts that moved*: lines, the largest change first, with their active people.
- *What the accounts that pay more use*: counts.
- Folded: every month with the quick ratio, net and gross retention, and every account.
- One-off payments keep their cards below, and take the top without subscriptions.
- The Revenue tab shows once the project has a payment.

**Already in the engine** `InCurrency::months`, `Behaviour`, `Revenue`, and UI4-3.17.

**Missing** The page.

**Files touched:** `ui/src/people/recurring.rs`, new `ui/src/people/revenue.rs` (from `mod.rs`), new `server/src/explore/revenue.rs`, `ui/src/shell.rs`, `ui/src/people/tests.rs`, `server/tests/it/recurring.rs`.

**Acceptance**
- The month in progress says "so far", in the bar and in the sentence.
- The waterfall does not start at zero. The card says where the scale starts, in text.
- Green and red are not used for "came in" and "went out" unless a goal exists: signs and shapes tell them apart.
- Several currencies: one block each, never added up. The text about rates stays.
- Labels: More, Less, Left, New, Back. The API keeps `expansion`, `contraction`, `churned`, `resurrected`.
- A line opens *Accounts* on that account (UI4-3.9), not a page that does not exist.
- Without a payment: the tab is absent, the address answers with the present snippet, and *Go to…* finds it. A test covers both states.
- `revenue_says_when_its_amounts_were_counted` still passes. A report of subscriptions that cannot be read is said: today `subscriptions::of_project` hides the error.

### UI4-3.19 · Lifecycle: every step, as a view of Acquisition

Labels: `enhancement`, `area:ui`
Depends on: UI4-3.16

Screens: none (today a block of the board)

**What changes** The home of v4 has no Lifecycle block. *See every step* on Acquisition opens `/p/{project}/acquisition?view=lifecycle`: visitors, accounts created, invited, activated, paid, retained, with a split by channel, role, plan or release, and the existing users.

**Already in the engine** `explore.lifecycle` (`By`, stages, `visitor_rate`, existing users), which has no page of its own today.

**Missing** The view and its handler. The text of `board/lifecycle.rs` moves with it.

**Files touched:** `ui/src/board/lifecycle.rs` moved to `ui/src/people/lifecycle.rs`, `ui/src/board/mod.rs` (with lot 1), new `server/src/explore/lifecycle.rs`, `scripts/e2e/screens.mjs`, `ui/src/goto.rs`.

**Acceptance**
- The view is read only when it is asked for: opening Acquisition runs no lifecycle query.
- A stage without data is absent, as today: an internal tool shows neither visitors nor *Paid*.
- Anonymous mode: visitors are an average per day and are not joined to the accounts (D-341).
- The board loses the block in the lot 1 ticket that draws the home, after this one is merged, so nothing disappears in between.
- `docs/feature-names.md` says where Lifecycle is.

## Lot 3, second half: product and operations

| Ticket | Issue | Depends on |
|---|---|---|
| UI4-3.20 · Changes per feature over a chosen period, in one light read | #1359 | none |
| UI4-3.21 · The feature map gets its own page | #1360 | none |
| UI4-3.22 · Features: what each one costs and gives, then the list | #1361 | UI4-3.20, UI4-3.21, UI4-0.7, UI4-1.4 |
| UI4-3.23 · A feature's measures per day, with the period before | #1362 | none |
| UI4-3.24 · Performance of a feature and of its pages | #1363 | UI4-1.1 |
| UI4-3.25 · Feature page: "More about it" in place of the tabs | #1364 | none |
| UI4-3.26 · Feature page: four measures, frictions, pages, people | #1365 | UI4-3.23, UI4-3.24, UI4-3.25, UI4-0.6 |
| UI4-3.27 · Release comparison: direction, clear changes, use and errors per feature | #1366 | UI4-1.1 |
| UI4-3.28 · Better and worse counts for each release of the list | #1367 | UI4-3.27 |
| UI4-3.29 · Releases: what is better, what is worse, then every release | #1368 | UI4-3.27, UI4-3.28 |
| UI4-3.30 · The deploy hook moves to Project settings, Install | #1369 | UI4-5.13 |
| UI4-3.31 · Live: people per minute, people today, where the errors are | #1370 | none |
| UI4-3.32 · Live: one number, one curve, three checks | #1371 | UI4-3.31 |
| UI4-3.33 · Incidents say when the users were told | #1372 | none |
| UI4-3.34 · Uptime: is it up, and how much is left | #1373 | UI4-3.33 |
| UI4-3.35 · A rule says how close it is to its limit | #1374 | none |
| UI4-3.36 · Suggestions kept for the day, and the days of a replay | #1375 | none |
| UI4-3.37 · Alert rules: the state and the distance to the limit | #1377 | UI4-3.35, UI4-3.36 |
| UI4-3.38 · Add or edit a rule in a dialog, with what it would have done | #1378 | UI4-3.36, UI4-3.37 |
| UI4-3.39 · Standing orders move to Alert rules | #1379 | UI4-3.37 |
| UI4-3.40 · Timeline entries with a link, an end and the releases | #1380 | UI4-3.28 |
| UI4-3.41 · Timeline: the curve, then what changed | #1381 | UI4-3.40, UI4-0.6 |
| UI4-3.42 · Sessions with the same error: what they used, how they ended | #1382 | none |
| UI4-3.43 · Replay: facts in grey, the error in red | #1383 | UI4-3.42 |

### UI4-3.20 · Changes per feature over a chosen period, in one light read

Labels: `enhancement`, `area:engine`
Depends on: none

Screens: Features

**What changes.** `features.subtraction` takes `days` (1 to 90, 60 by default). A new function gives only the changes per feature, for the list.
**Already in the engine.** `subtraction::releases` and `effort_of` read metadata only. `effort_unknown` says why nothing is known.
**Missing.** The period as an input, and the read without map health, board and revenue.
**Files touched.** `engine/src/subtraction.rs`, `engine/src/commands/features.rs`, `server/src/api/actions.rs`, `server/src/openapi.rs`, `agentkit/src/mcp.rs`, CLI.
**Acceptance**
- Without `days`, the answer is what it was.
- A release outside the period is not counted; a failed deploy is not counted.
- The light read runs no query on events (a test asserts it, in the style of `board_reads.rs`).
- Each reason for an unknown effort is kept, per feature and for all.
- API, CLI and MCP take `days`; `mcp_parity.rs` passes.

### UI4-3.21 · The feature map gets its own page

Labels: `enhancement`, `area:ui`
Depends on: none

Screens: Features (the "Map" button)

**What changes.** Today's page moves as it is to `GET` and `POST /p/{project}/map`. No change of content. Move only.
**Already in the engine.** Everything.
**Missing.** The route, the redirects and the links.
**Files touched.** `ui/src/features.rs`, `ui/src/feature_page.rs`, `ui/src/board/features.rs` (`always_finding`), `server/src/features.rs`, `server/src/web.rs`, `docs/feature-names.md`.
**Acceptance**
- `/features?v=N` redirects to `/map?v=N`. `POST /features` still saves, for a page opened before the upgrade.
- The anchors `#finding-…` and `#area-…` are written with the new address everywhere (`finding_anchor`, `area_anchor`): a server cannot redirect an anchor.
- `map.yaml` and `map.json` keep their addresses.
- A feature with the key `map` still opens at `/features/map`.
- A viewer reads the page and sees no editor. `links.rs` finds no broken link.
- Until UI4-3.22 is merged, `/features` without `v` also redirects.
- Common criteria. Test: an old `/features?v=N` address and a feature named `map` both open the right page.

### UI4-3.22 · Features: what each one costs and gives, then the list

Labels: `enhancement`, `area:ui`, `accessibility`
Depends on: UI4-3.20, UI4-3.21, UI4-0.7, UI4-1.4

Screens: Features, FeaturesPhone

**What changes**
- Header: title, ⓘ, number of features, dates, environment, period, button *Map*.
- A chart: across, the share of active people; up, the files changed. One dot per feature, with its name.
- All features, most used first: use, change when clear, finished as a ring, files changed. A line opens the feature.
**Already in the engine.** `FeatureUse.share`, `success_rate`, `completed_users`; `Board::not_used`.
**Missing.** UI4-3.20, and the lot 1 values for all features, not the top five.
**Files touched.** New `ui/src/features_list.rs`, `server/src/features.rs`, `ui/assets/app.css`.
**Acceptance**
- No verdict, no quadrant, no line at a limit in the chart.
- Without known changes, the chart gives way to the reason of the engine and one link. The list stays, with "Not known" in that column.
- Solo audience (`users_share` none): no chart, counts in the list.
- Anonymous mode: shares come from the board's `share`, never from rounded counts. The population note is there.
- Features nobody used are at the end, with the words of `not_used`. "No end step" when the map has no success event.
- Order (*Most used first*, *Most changed first*) is a link that works without JavaScript.
- Dots: the same data is in the list, so the chart is one image with a text. Two dots on the same spot stay readable: labels do not overlap at 390 px and 1440 px with 40 features.
- Without a map: one empty state with the prompt for the agent. A map that cannot be read says so (`UNREAD`), as today.
- Phone: stacked lines, "N changes to its code" in words. Common criteria.
- Test: a feature with no path in the map says why its changes are not known.

### UI4-3.23 · A feature's measures per day, with the period before

Labels: `enhancement`, `area:engine`
Depends on: none

Screens: Feature

**What changes.** A command `features.trend` gives, for one feature and a period: users, share, finished (people) and sessions with errors. For each: value, value before, 95% range, goal, state against the goal, and one point per day for both periods.
**Already in the engine.** `person_day` and `session_day`, `ranges::Range`, `stats::difference`, goals on `success:<f>` and `feature_adoption:<f>`, map target `error_free_sessions`.
**Missing.** The daily points per feature. `FeatureCurve` has users only, for five features.
**Files touched.** New `engine/src/feature_trend.rs`, `engine/src/commands/features.rs`, `server/src/api/actions.rs`, `openapi.rs`, `agentkit/src/mcp.rs`, `server/src/population.rs`.
**Acceptance**
- Use and finished come from the daily tables for closed days. Errors do not: `session_day.errors` has no feature, and `session_feature_day` has no errors. They are read from the events in one bounded scan, as `features.health` does today. This page is not a home block (rule 18). No new column in the daily tables: it would rebuild every closed day.
- The state uses the range only: outside the goal is better or worse, inside is too close to call, no goal is none.
- Sessions with errors = 100% minus `error_free_sessions`, and its goal is turned the same way.
- Anonymous mode: a number over several days is the average per day; the share comes from the sums.
- A part that fails is listed in `unread`, alone.
- A feature renamed in the map keeps its past (`renamed_from`).
- Test: the period's share here equals the board's share for the same feature and period.

### UI4-3.24 · Performance of a feature and of its pages

Labels: `enhancement`, `area:engine`
Depends on: UI4-1.1

Screens: Feature

**What changes.** `features.trend` gains Performance: the share of visits with LCP, INP and CLS rated good. `features.health` gives the same share for each page, slowest first.
**Already in the engine.** `PageHealth` (p75, rating, `cause` with its `share` and `sentence`), the typed column `vital_rating`.
**Missing.** The share per feature and per page.
**Files touched.** `engine/src/feature_trend.rs`, `engine/src/feature_health/`, the lot 1 table.
**Acceptance**
- Same definition as on Home, from one function: a test compares the two on the same visits.
- A visit without a measure is not counted, and the sample is given.
- `PageHealth` keeps its fields; the new one is added.
- The part that weighs most is a number ("1.3 s of 2.9 s is the server"), never a cause or advice.
- Test: a page with no measured visit gives no share, never 0%.

### UI4-3.25 · Feature page: "More about it" in place of the tabs

Labels: `enhancement`, `area:ui`
Depends on: none

Screens: Feature

**What changes.** The tab strip goes. A list at the bottom links to each part: Errors, Sessions to watch, Flags, Releases, Map versions, Feature flow, and *How it is used*. The last one is a new `?tab=use` with what Overview held: entry, related features, funnel, paths, task time, searches, relations, shapes, AI outcomes.
**Already in the engine.** `feature_context_of` reads only the parts of a tab.
**Missing.** Nothing.
**Files touched.** `ui/src/feature_page.rs`, `server/src/features.rs`.
**Acceptance**
- Each former `?tab=` address answers with the same content and a link back.
- The overview reads none of the parts that moved. `tab_parts` and `server/tests/it/feature_tabs.rs` cover the new tab.
- Previous and next feature stay, on the same part.
- Filters are kept on every link. Common criteria.

### UI4-3.26 · Feature page: four measures, frictions, pages, people

Labels: `enhancement`, `area:ui`
Depends on: UI4-3.23, UI4-3.24, UI4-3.25, UI4-0.6

Screens: Feature, FeaturePhone

**What changes**
- Header: name, purpose from the map, owner, environment, period. No summary, no "targets missed" tag.
- Four tiles: Used by, Finished, Sessions with errors, Performance. A tile shows its chart.
- *Where people struggle*: sessions, what, page, change, up to three sessions to watch.
- *Performance of its pages*, slowest first. *Who uses it*, by role, with the rating and the latest text.
- One line: decisions that wait about this feature, linked to Next actions.
- A folded *Its targets*, with the targets of the map and the drafts.
**Already in the engine.** `FeatureHealth` (`frictions`, `roles`, `measures.feedback`, `targets`), `Group.interval`, `Group.examples` (3 at most).
**Missing.** UI4-3.23 and UI4-3.24.
**Files touched.** `ui/src/feature_page.rs`, `ui/src/feature_health.rs`, `ui/src/struggle.rs`, `server/src/features.rs`, `app.css`.
**Acceptance**
- The chart of a tile opens with a link (`?m=errors`), so it works without JavaScript.
- Frictions say "last 14 days". *New* when nothing was seen before, *No clear change* when the range holds zero.
- `struggle.rs` is also used by Pages: that page does not change here.
- A viewer sees the rating and the count, never the text. An account under 3 people is not named.
- Each of the four tiles and each section can fail alone and says so. Today's "health is not available" for the whole page goes.
- A feature without a purpose shows none, with no placeholder.
- Tests: a missed goal is red with its icon and words; a feature without a goal is blue.

### UI4-3.27 · Release comparison: direction, clear changes, use and errors per feature

Labels: `enhancement`, `area:engine`, `needs-decision`
Depends on: UI4-1.1

Screens: Releases

**What changes.** Each `Check` gains `higher_is_better` and `clear` (`better`, `worse`, or absent). The report gains `better`, `worse`, `unclear` and `without_range`. New checks: share of people who used each feature, sessions with errors per feature, Performance.
**Already in the engine.** `verdict::compare`, `Check.interval` (valid at every look, `anytime.rs`), `goals::kpi_info`.
**Missing.** The above, and a decision entry that amends D-210.
**Files touched.** `engine/src/verdict.rs`, `verdict/sides.rs`, `verdict_read.rs`, `server/src/openapi.rs`, `docs/decisions/`, `docs/kpis.md`.
**Acceptance**
- `clear` is set only when the interval leaves out zero. No size, sample or age is a condition.
- A check without an interval never has `clear`. Each measure is counted once: a goal or guardrail on a KPI already listed is not counted again.
- A new error group is listed, never counted as "worse".
- Use of a feature has a direction only as "used more" or "used less": the count follows the mockup (less use is worse), and the ⓘ says so.
- A feature that is retiring in the map has no direction for its use.
- Existing fields keep their names. Nothing says what the release is worth.
- Tests: an interval that holds zero is not counted, whatever the size of the change; a fall in errors is better, a fall in completion is worse.

### UI4-3.28 · Better and worse counts for each release of the list

Labels: `enhancement`, `area:engine`
Depends on: UI4-3.27

Screens: Releases, Timeline

**What changes.** `releases.list` gives `changes: {with, better, worse}` for the newest 10 releases of the environment, each against the one before it.
**Already in the engine.** `Against::Release`, and the store of long numbers (`long.rs`, D-266), which keeps a result for one hour at most.
**Missing.** The counts, and keeping them: a replaced release does not change any more, so one hour is too short for it.
**Files touched.** `engine/src/commands/releases.rs`, `engine/src/long.rs`, `server/src/boards.rs`, `openapi.rs`.
**Acceptance**
- A release that is over is compared once, then kept. It is dropped after an erasure, an import or a new map version.
- The page never waits for the counts: a line without them says "Not compared yet".
- 10 is a protection, and the answer says how many were left out. The others are compared when opened.
- No release before it: no counts, and the reason.
- The nightly benchmark gets the cost of one pass; the ticket reports the number.
- Test: the counts of the list equal those of the full report of the same two releases.

### UI4-3.29 · Releases: what is better, what is worse, then every release

Labels: `enhancement`, `area:ui`
Depends on: UI4-3.27, UI4-3.28

Screens: Releases, ReleasesPhone

**What changes**
- Top: the live release against the one before, with both date ranges. *Better* and *Worse*, each line with before, now and the change. Then "N other measures: no clear change", which opens the full list.
- *Compare two*: a dialog with two lists, sent with GET (`?release=&with=`).
- All releases: name, state in words, dates, counts. A line opens in place.
**Already in the engine.** `releases.report` with `with`; states in `releases::State`; timeline notes.
**Missing.** The page never asks for a chosen report.
**Files touched.** `ui/src/releases.rs`, `release_verdict.rs`, `release_impact.rs`, `release_notes.rs`, `release_runtime.rs`, `delivery.rs`, `server/src/releases.rs`, `app.css`.
**Acceptance**
- The opened line has all that the table had: share, users with their change, all visitors, staging time, deploy, runtime, routes, notes, *Read first*, board link.
- The finding, with author and date, is shown for the top release and in each opened line, else *Not analysed yet*. "N recommendations about it" links to Next actions.
- A note of the timeline that falls in one of the two periods is shown under the dates. The page never says by itself that a period is quieter.
- Nothing clear: "No clear change", never "all is well".
- *Superseded* is shown as *Replaced*; the API value stays.
- *Delivery* is folded at the end. `#release-<name>` still works, also from Tickets.
- `?release=` that is unknown is refused in words. A comparison that cannot be read leaves the list.
- Users keep the average per day in anonymous mode. Common criteria.
- Tests: `each_release_links_to_the_board_filtered_on_it` and the runtime tests are kept, moved to the opened line.

### UI4-3.30 · The deploy hook moves to Project settings, Install

Labels: `enhancement`, `area:ui`
Depends on: UI4-5.13

Screens: Releases

**What changes.** `hook_card` and its rotate dialog move to `/p/{project}/settings/install`. Releases keeps one link, "What makes a release".
**Already in the engine.** `deploys.rotate_hook`.
**Missing.** Nothing.
**Files touched.** `ui/src/releases.rs`, `server/src/releases.rs`, the Install page in `ui/src` and `server/src/settings.rs`, docs that name the page.
**Acceptance**
- `POST /p/{project}/releases/hook` still works and answers with the Install page and the new URL, shown once, never in a redirect.
- Rotating still asks to type the word. A viewer sees no button.
- With no release seen yet, the empty state of Releases links to the hook.
- UI4-5.13 says *New release* links to the hook on Releases. With this ticket the hook is on the Install page itself: that link is removed here.
- Common criteria. Test: after a rotation the old URL is refused and the new one is on the page, once.

### UI4-3.31 · Live: people per minute, people today, where the errors are

Labels: `enhancement`, `area:engine`
Depends on: none

Screens: Live

**What changes.** `explore.live` gains `minutes` (30 points: users and everyone), `today` (users and everyone), `error_sessions_30m`, and `errors_by_feature`.
**Already in the engine.** `explore::live` already reads the 30 minutes.
**Missing.** The four fields.
**Files touched.** `engine/src/explore.rs`, `server/src/explore.rs`, `openapi.rs`, `agentkit` if it lists fields.
**Acceptance**
- `minutes` has a zero for a minute without anybody; the current minute is marked as not over.
- `today` is computed at most once a minute per environment and filter set. Ten open pages cost one read.
- Errors with no feature are counted apart, so "all on X" is said only when it is true.
- Same filters as today (`env`, `role`, `release`, `internal`, `tz`). Existing fields stay.
- Anonymous mode: a day is one day, so no average (D-322, point 2); same rule for `today` as the board.
- Test in `engine/tests/it/explore.rs`: the sum over 30 minutes is not the people in 30 minutes, and both are right.

### UI4-3.32 · Live: one number, one curve, three checks

Labels: `enhancement`, `area:ui`
Depends on: UI4-3.31

Screens: Live, LivePhone

**What changes**
- *Now*: everyone in the last 5 minutes, then 30 minutes and today, and the curve per minute.
- *Is everything fine?*: the app answers (time, up since), sessions with an error, open alerts with a link to the rule.
- *What they use*: features, with the releases in the ⓘ. *Latest*: the events as sentences.
- *Roles and pages*, folded.
**Already in the engine.** `alerts.uptime` (`ms`, `status.since`, `status.open`), `Live.features`, `Live.releases`, `Live.events`.
**Missing.** The page does not read `alerts.uptime`.
**Files touched.** `ui/src/live.rs`, `server/src/explore.rs`, `app.css`.
**Acceptance**
- The three checks stay when nobody is there: "Nobody since 23:40".
- No address for the app: the first check says so and links to the settings. It never says "fine".
- A check that cannot be read says so; the other two stay.
- An alert of a rule links to `/rules#rule-<key>`, any other to Uptime.
- Refresh stays the `Refresh` header, 10 s, with the filters kept. The fold and its state are in the address, or the reload would close it.
- An error message or a page path is escaped. Pages opened by a viewer show what they show today.
- Common criteria. Tests: `a_quiet_live_page_shows_one_explained_empty_state` is adapted: the checks are now there too.

### UI4-3.33 · Incidents say when the users were told

Labels: `enhancement`, `area:engine`
Depends on: none

Screens: Uptime

**What changes.** `uptime.incidents` gives, per incident, `told`: the announcement's id and the minutes between the start and its publication.
**Already in the engine.** `AnnouncementFields.incident`, `Announcement.created_at`.
**Missing.** The link in the other direction.
**Files touched.** `engine/src/commands/uptime.rs`, `openapi.rs`, `agentkit`.
**Acceptance**
- Several announcements: the first counts. One made before the start gives 0.
- `told` is absent when none is linked. When announcements cannot be read, the answer says so: never "not told".
- Bounded: one read for the page of incidents, not one per incident.
- Test: the announcements cannot be read, and the answer says so.

### UI4-3.34 · Uptime: is it up, and how much is left

Labels: `enhancement`, `area:ui`, `accessibility`
Depends on: UI4-3.33

Screens: Uptime, UptimePhone

**What changes**
- Header: state and since when, the address, *Plan maintenance*.
- *How much it is up*: 24 hours, 7 days, 30 days; under them the time the goal allows, used and left. Without a goal, the second line offers to set one.
- *Day by day*: 90 days, an up day in grey. *Answer time*. *Jobs*. *When it was down*, with *Users told*.
- Folded *More*: 24-hour strip, 12 months, latest checks, burn rate, other environments, planned maintenance, announcements.
**Already in the engine.** All (`WindowFigure`, `Slo`, `views::*`, `uptime.days`).
**Missing.** Only UI4-3.33.
**Files touched.** Move `uptime` out of `ui/src/audience.rs` to a new `ui/src/uptime_page.rs` (own commit), then `slo.rs`, `uptime_views.rs`, `live_screens.rs`, `maintenance.rs`, `check_ins.rs`, `server/src/settings.rs`, `app.css`.
**Acceptance**
- A figure shows only once half of its period was checked; else "measuring, X of 7 days". Never a rounded 100% for less.
- The colour of the 30 days is against the owner's goal only. No goal: blue. Over the allowed time: red, with words.
- Down, partial, planned and not checked keep a shape of their own; not checked never looks like up. `the_fills_stand_out_from_the_card` covers the new grey, light and dark.
- The public status pages look as before (one test compares the class).
- The answer time keeps its four periods as links, with 95% as a second line that is not told by colour alone.
- The table lists all incidents as today. The part *When it was down* holds only times without an answer; the other alerts are one link away, in the same list. `?before=` and `?range=` survive the 60 s refresh.
- Without an address: the setup step alone. Targets that cannot be read keep their message and the way to repair.
- Common criteria. Viewers see no button.

### UI4-3.35 · A rule says how close it is to its limit

Labels: `enhancement`, `area:engine`
Depends on: none

Screens: AlertRules

**What changes.** `RuleView` gains `gauge`: value, limit, both in words, position of each from 0 to 1, and which side warns.
**Already in the engine.** `Check.value`, `Check.base`, `Rule.value`, `Measure::show`.
**Missing.** One scale for every measure and condition.
**Files touched.** New `engine/src/rules/gauge.rs`, `engine/src/commands/rules.rs`, `rules/pass.rs` (silence only), `openapi.rs`.
**Acceptance**
- *Above* and *below* use value and limit. *Rises* and *falls* use the change in percent against `base`.
- *Nothing*: the time since the last event against the window, within the rule's hours. If the check does not hold it, it is stored with the check.
- *New error*: people hit by the group most people met, against the limit; 0 when there is none.
- No gauge, with the reason, for a sample too small, nothing measured, outside the hours, paused, not read. A gauge is never drawn at 0 for "not known".
- The scale is a drawing rule, not a judgement: no "close" word, no colour before the limit.
- Tests: one per condition; the value is past the mark if and only if the outcome is *firing*.

### UI4-3.36 · Suggestions kept for the day, and the days of a replay

Labels: `enhancement`, `area:engine`, `area:platform`
Depends on: none

Screens: AlertRules, AlertRuleNew

**What changes**
- The drafts are computed in the background when the page asks and the last ones are over a day old. They are kept with their date.
- `rules.replay` and each draft gain `points`: the value of each day over the 28 days, and the limit.
**Already in the engine.** `rules.drafts`, `drafts::propose` (stops after 20 s), `Replay.times`, `Replay.firings`, `replay::History`.
**Missing.** Keeping them; the points.
**Files touched.** `engine/src/rules/replay.rs`, `rules/drafts.rs`, `engine/src/commands/rules.rs`, `server/src/alert_rules_page.rs`, `server/src/cache.rs`.
**Acceptance**
- One computation at a time per project, behind the pages. Closing the page does not lose it.
- Accepting or dismissing changes the list at once, without a new computation.
- A draft kept from yesterday says its date. `complete: false` is shown, not hidden.
- Points: 28 at most, the worst value of the day for the condition. A day not measured has none.
- Kept drafts hold no personal data and go with the project, an erasure and an import.
- The API still computes on request, unchanged.
- Test: the largest point is past the limit on each day where the replay says the rule fired, for *above*.

### UI4-3.37 · Alert rules: the state and the distance to the limit

Labels: `enhancement`, `area:ui`
Depends on: UI4-3.35, UI4-3.36

Screens: AlertRules, AlertRulesPhone

**What changes**
- Header: number of rules that watch, of open alerts, *Where alerts go*, *Add a rule*.
- *Your rules*: what, the limit in words, value now, bar with its mark, state, last alert. Firing first.
- *Suggested by your numbers*: how often each would have fired and when, *Dismiss*, *Accept*, *Adjust*.
- *Always on*: the five facts, each on or off as in the alert settings.
**Already in the engine.** `rules.list`, accepting a draft (`POST /rules/{key}/accept`, which uses `rules.set`), `rules.dismiss`, `RuleView.last_fired`, `Settings`.
**Missing.** The two tickets above.
**Files touched.** `ui/src/rules_page.rs`, `server/src/alert_rules_page.rs`, `app.css`. Leave a place for UI4-3.39.
**Acceptance**
- Colour only for an open alert. A rule under its limit is plain, whatever the distance.
- States in words: *Alert open*, *Quiet*, *Paused until …*, *Not measured*, *Not watching now*. "Quiet" is never used for a rule that was not read.
- Kept, folded at the end: removed rules with *Bring it back*, "this project wants no rule", dismissed drafts. Kept at the top: unreadable rules, alerts stopped by an upgrade (`#drafts` still works).
- A draft without a value offers *Choose its value*, not *Accept*.
- Suggestions not ready: "Being computed", with a link to reload. The rest of the page does not wait.
- The page has "production only" somewhere visible: a rule reads production.
- A viewer sees all and no button. Common criteria.
- Test: `the_page_changes_rules_with_the_same_commands_as_the_agent` still passes.

### UI4-3.38 · Add or edit a rule in a dialog, with what it would have done

Labels: `enhancement`, `area:ui`, `accessibility`
Depends on: UI4-3.36, UI4-3.37

Screens: AlertRuleNew, AlertRuleNewPhone

**What changes**
- `/rules/edit` shows the Alert rules page with the dialog open (a sheet on a phone).
- First: what, above or below, limit, over how long, when to watch. *Check it on the last 28 days* shows how many times, the dates and the curve with the limit.
- Under *More options*: short name, of what, rises, falls, nothing, compared with, smallest sample, wait, days, hours, zone, keep as a draft.
- Editing adds *Pause*, *Remove*, *History* and *Undo the last change*.
**Already in the engine.** `rules.set`, `rules.replay`, `rules.pause`, `rules.remove`, `rules.history`, `rules.restore`.
**Missing.** Nothing.
**Files touched.** `ui/src/rules_page.rs` (split the form to `ui/src/rule_dialog.rs`), `server/src/alert_rules_page.rs`.
**Acceptance**
- Every field of `Rule` can still be set. Editing a rule that uses a hidden option opens *More options*: no value is lost on save.
- The short name is made from the measure and its subject when empty. If it is taken, a number is added; an existing rule is never replaced.
- The unit of the limit is said for each measure. Without script, the label says "%, ms, days or a count".
- A refused form comes back open, with what was typed, the reason, and the focus on the first error.
- *Check it* is a GET, stores nothing and keeps every field. Not measured says why, not "0 times".
- Works without JavaScript from a link. Escape and a click outside close it. No new script, or under the D-164 budget.
- Tests: round trip of a rule with hours, days, sample and wait; a refused limit.

### UI4-3.39 · Standing orders move to Alert rules

Labels: `enhancement`, `area:ui`, `documentation`
Depends on: UI4-3.37

Screens: AlertRules

**What changes.** The section goes to the end of Alert rules, as "What OpenLens may do by itself". The form opens in a dialog, "Let OpenLens act on a rule".
**Already in the engine.** `orders.list`, `orders.set`, `orders.revoke`, `orders.undo`.
**Missing.** Nothing.
**Files touched.** `ui/src/orders.rs`, `ui/src/rules_page.rs`, `ui/src/next_actions.rs`, `server/src/orders.rs` (redirect), `server/src/next_actions.rs`, `server/src/alert_rules_page.rs`, `docs/feature-names.md`, the messages that name the old page.
**Acceptance**
- The three POST addresses do not change; they lead back to `/rules#orders`.
- `/actions#orders` still says where they are: one line on Next actions when the project has an order.
- Only an admin of every project, signed in, sees the buttons; a token is refused (`server/tests/it/orders.rs`).
- A rule used by an order says so when it is edited: a change stops the order.
- The warning about the public key stays in the dialog. Each run keeps its *Undo*.
- Orders that cannot be read say so; the rules stay.
- Common criteria. Test: each of the three forms leads back to Alert rules, and Next actions has no order form.

**Texts and links that name the old page**
- `engine/src/commands/orders/pass.rs` ("Undo it in Next actions:" and the address), `approvals/allowed.rs`.
- `engine/tests/it/orders.rs` expects the new address.
- Messages already sent point to `/actions#orders`: that id stays, with a link.

### UI4-3.40 · Timeline entries with a link, an end and the releases

Labels: `enhancement`, `area:engine`
Depends on: UI4-3.28

Screens: Timeline

**What changes.** Each entry gains `what` (`release`, `rollback`, `flag`, `survey`, `map`, `goal`, `alert`, `note`), `ends`, `open` and `link`. The API lists the releases too.
**Already in the engine.** `releases.list` (states, first seen, deploys), `Meta::incidents`, `project_audit_of`, `Meta::notes`.
**Missing.** `api_list` calls `collect` without releases. The page finds the type from the start of the text (`mark_type`).
**Files touched.** `server/src/timeline.rs`, `ui/src/components.rs` (`Mark`), `ui/src/live_screens.rs`, `openapi.rs`.
**Acceptance**
- `day`, `kind` and `text` stay as they are in the API; the new fields are added.
- The API answers with releases, or says that they could not be read.
- Several `goal.set` by one person on one day make one entry with a count.
- The rollback has the day the older release took over; if that day is not known, there is no entry.
- An environment probe and a down time link to Uptime, a rule to its rule, a flag to its page, a release to `#release-<name>`.
- Markers on the board's curves do not change.
- Tests: `the_timeline_counts_days_in_the_readers_zone` stays; one new test for releases in the API.

### UI4-3.41 · Timeline: the curve, then what changed

Labels: `enhancement`, `area:ui`
Depends on: UI4-3.40, UI4-0.6

Screens: Timeline, TimelinePhone

**What changes**
- Active people per day over the period, with the period before, and the markers.
- Under it, the list by month: day, icon, sentence, detail, type. Filters: Everything, Releases, Flags, Alerts, Notes and goals.
- *Add a note* in a dialog. *Show more* goes back in time.
**Already in the engine.** The page already asks for the board, which has `Curves.series`.
**Missing.** Nothing.
**Files touched.** Move `timeline` from `ui/src/goals.rs` to a new `ui/src/timeline_page.rs`, `ui/src/live_screens.rs`, `server/src/timeline.rs`, `ui/src/goto.rs`, `app.css`.
**Acceptance**
- Filters are links (`?show=alerts`); surveys and map changes are under Everything and Flags ("Flags and settings"), so no type is out of reach.
- An open alert is the only line in colour. A closed one is grey and says until when.
- A release says its better and worse counts when they are known, and nothing when not.
- The board fails: the curve and the releases say so, the rest of the list shows.
- 90 days of history stay reachable. Anonymous mode: a point is one day, so a plain count, with the note.
- Anyone signed in adds a note; its author or an admin deletes it, after typing the word. `/timeline#add-note` from the palette opens or reaches the dialog.
- Markers can be read without a pointer: they are the list below. Common criteria.
- Test: with an open alert and a closed one, only the open one has the alert colour; `?show=alerts` lists both and no release.

### UI4-3.42 · Sessions with the same error: what they used, how they ended

Labels: `enhancement`, `area:engine`
Depends on: none

Screens: Replay

**What changes.** `SameError` gains `features` (names, 3 at most) and `reached`: the success events of the map the session reached, and those it started without reaching.
**Already in the engine.** `replays.digest`, `same_error`, features and success events of the map.
**Missing.** The two facts.
**Files touched.** `engine/src/commands/replays.rs`, `openapi.rs`.
**Acceptance**
- One query for all the sessions listed, bounded as the list is.
- Facts only: "reached Checkout" or "did not finish Checkout". Nothing when the map has no success event. No "second try", which needs the order of attempts, unless it is counted from the events.
- When it cannot be read, the sessions are still listed.
- Test: a session that started the task and failed is not given as reached.

### UI4-3.43 · Replay: facts in grey, the error in red

Labels: `enhancement`, `area:ui`, `accessibility`
Depends on: UI4-3.42

Screens: Replay, ReplayPhone

**What changes**
- Moments and markers of struggle are grey, each with its icon and name. The error alone is red.
- The three words become *Struggle*. The green "No friction" goes.
- *Other sessions with the same error* as lines: who, when, length, used, in the end.
- Comments folded under the player, with their count. Size and "Only their recordings" under ⋯.
**Already in the engine.** Story, moments, markers, tally (#1061). The player already skips idle time.
**Missing.** UI4-3.42.
**Files touched.** `ui/src/replay_story.rs`, `ui/src/manage.rs` (`player`), `engine/src/session_digest/story.rs` (`mark`, words only), `app.css` (`.ol-mark`). `sdk/js/src/player.ts` only if a label must change.
**Acceptance**
- Each marker has a shape or an icon of its own, not only a grey: no two kinds look the same.
- Without JavaScript the story, the moments and the sessions are readable. The page says that the video needs a script (D-011).
- `?t=`, `?at=` and `#c<id>` still open at the right moment; a link to a comment opens the fold.
- No recorded text is shown. A digest that cannot be read leaves the player.
- `replay_story.rs` and `replay_csp.rs` pass; the replays list, which shares `tally_tags`, is checked.
- Phone: player first, then the story; markers have a 44 px target or the list does the same job.
- Common criteria. Test: a struggle moment has not the error class, an error has it.

## Lot 4: lists

| Ticket | Issue | Depends on |
|---|---|---|
| UI4-4.1 · Give each list page its own UI file | #1385 | none |
| UI4-4.2 · Say whether the time of a route really changed | #1386 | none |
| UI4-4.3 · Routes as a list | #1387 | UI4-4.2, UI4-0.4, UI4-0.9 |
| UI4-4.4 · A command that lists sessions with their moments | #1388 | none |
| UI4-4.5 · What a session used, and whether it finished | #1389 | UI4-4.4 |
| UI4-4.6 · Replays draw what happened | #1390 | UI4-4.1, UI4-4.4, UI4-4.5, UI4-0.4, UI4-0.9 |
| UI4-4.7 · Pages: total, search, fast visits, clicks without effect | #1391 | UI4-0.3, UI4-1.1 |
| UI4-4.8 · Pages as a list | #1392 | UI4-4.1, UI4-4.7, UI4-0.4, UI4-0.9 |
| UI4-4.9 · Fields of a form in their order | #1393 | UI4-0.3 |
| UI4-4.10 · Forms show where they lose | #1394 | UI4-4.1, UI4-4.9, UI4-0.4, UI4-0.9 |
| UI4-4.11 · Effect of every flag | #1395 | none |
| UI4-4.12 · Remember since when a flag reaches everyone | #1396 | none |
| UI4-4.13 · Flags with their effect | #1397 | UI4-4.1, UI4-4.11, UI4-4.12, UI4-0.4, UI4-0.9 |
| UI4-4.15 · A command that lists surveys, and their texts in Feedback | #1398 | UI4-0.3 |
| UI4-4.16 · Surveys as a list | #1399 | UI4-4.1, UI4-4.15, UI4-0.4, UI4-0.9 |
| UI4-4.17 · Feedback since a release, and every text of a group | #1400 | none |
| UI4-4.18 · Feedback: what comes back, then the latest | #1401 | UI4-4.15, UI4-4.17, UI4-0.4, UI4-0.9 |
| UI4-4.19 · Total and daily count of the filtered events | #1402 | UI4-0.3 |
| UI4-4.20 · Events: the curve, then the lines | #1403 | UI4-4.19, UI4-0.4, UI4-0.9 |
| UI4-4.21 · A person's days, errors and change per feature | #1404 | UI4-0.3 |
| UI4-4.22 · Person: facts, 28 squares, erasure one click away | #1405 | UI4-4.21, UI4-0.4, UI4-0.9 |

### UI4-4.1 · Give each list page its own UI file

Labels: `enhancement`, `area:ui`
Depends on: none

Screens: Replays, Pages, Forms, Flags, Surveys

**What changes**: a move only, no change of output. `flags`, `pages` and `replays` leave `manage.rs`. `surveys` leaves `team.rs` with `survey_edit`. `forms` leaves `goals.rs`. Tests move with their code.
**Already in the engine**: nothing to do.
**Missing**: the new files.
**Files touched**: `ui/src/manage.rs`, `team.rs`, `goals.rs`, `lib.rs`; new `ui/src/{flags_page,pages_page,replays_page,surveys_page,forms_page}.rs`.
**Acceptance**
- Common criteria.
- The public function names used by the server do not change. No existing test is edited, only moved.
- `manage.rs` and `team.rs` are both under 800 lines.

### UI4-4.2 · Say whether the time of a route really changed

Labels: `enhancement`, `area:engine`
Depends on: none

Screens: Routes

**What changes**: `routes.list` also gives the range of the p95 of each route, now and for the release before, and whether the change is clear.
**Already in the engine**: `Route`, `Change { p95_ms, previous_p95_ms, .. }`, `BOUNDS_MS`, `changes`, `difference` (error rate only, D-243).
**Missing**: the 95% range of a quantile read from buckets: the ranks of a binomial range, then the buckets that hold them. Clear means that the two ranges do not overlap. `days` accepts 28 already (1 to 90).
**Files touched**: `engine/src/routes.rs` (866 lines: put the new code in `engine/src/route_ranges.rs`), `engine/src/commands/routes.rs`, `server/src/openapi.rs`.
**Acceptance**
- Common criteria.
- Unit tests: few requests give a wide range and no clear change; a move of two buckets over many requests is clear; the last open bucket gives "over", never a made-up bound.
- The doc comment says that requests of one person are not independent, so the range is a little too narrow.
- New fields are added. No present field changes.

### UI4-4.3 · Routes as a list

Labels: `enhancement`, `area:ui`
Depends on: UI4-4.2, UI4-0.4, UI4-0.9

Screens: Routes

**What changes**: slowest first, 28 days. A line gives method and path, feature and requests, "95% under" with a bar, change, failed. It opens in place on what the mockup dropped (see Gaps). Search by path, feature or method. The other order is "Most failures first".
**Already in the engine**: every field.
**Missing**: the sentence. It names the slowest route and the next one, with their two bounds. Two routes in the same bucket: no sentence.
**Files touched**: `ui/src/routes_page.rs`, `server/src/routes_api.rs`, `server/tests/it/routes.rs`.
**Acceptance**
- Common criteria.
- "No clear change" unless the engine says clear. Green only for faster, red only for slower.
- A key action keeps its mark, although it is no longer first.
- The empty state keeps the help to install the Node SDK.
- The Errors page still shows its short list (`manage::server_routes`).

### UI4-4.4 · A command that lists sessions with their moments

Labels: `enhancement`, `area:engine`
Depends on: none

Screens: Replays

**What changes**: new command `replays.list`, in the API, the CLI and MCP. For each recording: person, start, length, browser, `moments` (time, kind, error or struggle), `read: false` when not derived yet. Filters: with a problem, with an error, all; days; search by person or page; cursor. It gives the count of each filter and how many recordings are not read yet.
**Already in the engine**: `frictions.derived.json` (`Derived::spots`, at most 500), `replays::tallies`, `openlens_replay::list_view`, the board job that derives (`derive_board`).
**Missing**: the command; the counts over the whole period; a background pass that derives every kept recording, up to 30 days old, newest first and in small batches.
**Files touched**: `engine/src/commands/replays.rs`, `engine/src/commands/frictions.rs` or `engine/src/frictions/`, `engine/src/commands/mod.rs`, `server/src/replay.rs`, `server/src/boards.rs`, `server/src/openapi.rs`, `agentkit/src/mcp_commands.rs`, `mcp_parity.rs`, the CLI.
**Acceptance**
- Common criteria.
- **Cost:** a listing never opens the chunks of a recording. A test puts unreadable chunks beside a valid derived file, and the list still answers.
- The cost of the counts at 1,000 recordings is measured and written in the PR. If it is too slow, the counts come from a small index per day, not from a lower limit.
- Idle time is not a moment (#1009).
- The background pass yields to boards, and a recording that fails is not tried again at each pass.
- Erasing a person or a recording also removes its derived file.
- `GET /api/projects/{id}/replays` keeps its fields, `sort` and `active`.

### UI4-4.5 · What a session used, and whether it finished

Labels: `enhancement`, `area:engine`
Depends on: UI4-4.4

Screens: Replays

**What changes**: each line of `replays.list` also has the features used, and for the features with a success event: finished, finished after an error, or not finished.
**Already in the engine**: `session_feature_day`, the success events of the feature map, `session_digest::around::context` for one session.
**Missing**: one read for the 50 sessions of a page, limited to their ids and days.
**Files touched**: new `engine/src/commands/replays_context.rs`, `engine/src/commands/replays.rs`.
**Acceptance**
- Common criteria.
- One query per page of the list, not one per line. A test counts the reads.
- A session without a feature that has a success event says nothing about its end. It never says "Did not finish".
- When this read fails, the list still answers and says which part is missing (D-269).
- The environment filter is applied here too, because a recording does not hold its environment.

### UI4-4.6 · Replays draw what happened

Labels: `enhancement`, `accessibility`, `area:ui`
Depends on: UI4-4.1, UI4-4.4, UI4-4.5, UI4-0.4, UI4-0.9

Screens: Replays

**What changes**: columns Who, What happened, Used, In the end. The line is a server-drawn SVG: its length follows the length of the session against the longest one shown, with a dot at each moment. Errors are red and larger, struggle is grey. Opens on "Something went wrong". Three pills with counts, one search field, "Show more".
**Already in the engine**: after the two tickets above, all of it.
**Missing**: the drawing; the note about recordings not read yet.
**Files touched**: `ui/src/replays_page.rs`, `ui/src/replay_story.rs` (`list_href`), `server/src/web/replays.rs`, new `server/tests/it/replays_list.rs`. Comments and size: `ui/src/` replay page, if they are not there yet.
**Acceptance**
- Common criteria. No script for the drawing.
- The SVG has a text such as "5 min 58 s, 5 moments, 1 error". Shape or size tells an error from struggle, not only colour.
- At most 40 dots per line. Moments that touch are drawn as one, and the text keeps the true count.
- Not read yet: a plain line with "Not read yet", tested apart from a session with no moment.
- `?sort=`, `?active=`, `?u=` and `?t=` still work.
- The comments and the size are on the replay page before they leave the list.
- The recording rate and its reason (D-035) are behind the ⓘ.

### UI4-4.7 · Pages: total, search, fast visits, clicks without effect

Labels: `enhancement`, `area:engine`
Depends on: UI4-0.3, UI4-1.1

Screens: Pages

**What changes**: `pages.list` takes `days`, a search, an order and a limit. It gives the total number of pages, the feature of each page, the share of fast visits, and the recorded sessions with a click without effect out of all recorded sessions of the page.
**Already in the engine**: `pages.rs::pages` (`PageStats`), `population::visitors_over`, `over_good_sql`, `DeadClick` in `frictions.list`.
**Missing**: per visit, whether loading, response and layout shift were all good, then the share per page. It must be the definition used by the Performance page of lot 1: one function for both.
**Files touched**: `engine/src/pages.rs`, `engine/src/commands/pages.rs`, new `engine/src/page_speed.rs`, `server/src/openapi.rs`.
**Acceptance**
- Common criteria.
- A page without web vitals gives no share, not 0%. A visit that lacks one of the three measures follows a written rule, with a test.
- Clicks without effect always come with the number of recorded sessions. No recording gives nothing, not 0.
- Without parameters the API answers as today: 30 days, 15 pages.
- Anonymous mode: people are the average of the days, with the present wording.

### UI4-4.8 · Pages as a list

Labels: `enhancement`, `area:ui`
Depends on: UI4-4.1, UI4-4.7, UI4-0.4, UI4-0.9

Screens: Pages

**What changes**: a line gives page, feature and "71% reach the end", people with a bar, clicks without effect, fast visits. Most people first. It opens in place on the details, with a link to the heatmap. Web Vitals move to the Performance detail; struggle, searches and help become folded cards under the list.
**Already in the engine**: `heatmap_href` in the UI, `struggle::section`, `searches::section`, `vitals::web_vitals`.
**Missing**: the sentence, about the two pages with the largest share of recorded sessions with a click without effect.
**Files touched**: `ui/src/pages_page.rs`, `server/src/web.rs` (`pages_page`), new `server/tests/it/pages_list.rs`.
**Acceptance**
- Common criteria.
- Decision taken: the line opens in place and has a "Heatmap" link, although the mockup goes straight to the heatmap, because the dropped measures need a place.
- Web Vitals leave this page only when the Performance page of lot 1 shows their causes. Until then they stay as a folded card.
- "People" follows the note of the population. Clicks without effect never say "people".

### UI4-4.9 · Fields of a form in their order

Labels: `enhancement`, `area:engine`
Depends on: UI4-0.3

Screens: Forms

**What changes**: `explore.forms` takes `days`, and each field has its position: the median rank at which fills first reach it.
**Already in the engine**: `FormStats`, `FieldStats { sessions, last_before_leaving, revisited, median_ms }`.
**Missing**: the rank, and a stable order for equal ranks (by name).
**Files touched**: `engine/src/forms.rs`, the `Forms` command, `server/src/openapi.rs`.
**Acceptance**
- Common criteria.
- Test: a form filled in order, then once backwards, keeps the order of the majority.
- The order of the fields in the API does not change. `position` is a new field.

### UI4-4.10 · Forms show where they lose

Labels: `enhancement`, `area:ui`
Depends on: UI4-4.1, UI4-4.9, UI4-0.4, UI4-0.9

Screens: Forms

**What changes**: one card per form, path behind the ⓘ. Fields in form order: name and time, reached with a bar, gave up here, came back. The last row is "Sent". Only the field that loses most is coloured. Button "Watch one that gave up".
**Already in the engine**: `abandoned_session`, `partial`.
**Missing**: the sentence "240 started, 190 sent. Postcode loses the most: 22 of the 50 that gave up."
**Files touched**: `ui/src/forms_page.rs`, `server/src/explore.rs` (`forms`), new `server/tests/it/forms_page.rs`.
**Acceptance**
- Common criteria.
- A test checks that the page does not count people.
- Two fields that lose the same: both coloured, and the sentence names both. No loss: no colour.
- The button shows only when the recording still exists (`keep_recorded`).
- The `partial` note and the median time to fill stay visible.

### UI4-4.11 · Effect of every flag

Labels: `enhancement`, `area:engine`
Depends on: none

Screens: Flags

**What changes**: new command `flags.effects`: for every flag of the project, the difference in finished tasks with and without it, its 95% range, and why there is none.
**Already in the engine**: `flag_cohorts`, `cohort_of`, `FlagCohort::value_interval`, `errors_interval`; `variants::variant_readout` for flags with variants.
**Missing**: more than five flags. `cohort_of` runs two queries per flag, so the sessions must be read once and grouped by flag. Also: whether the split is random, which is false as soon as roles, accounts or rules choose the people.
**Files touched**: `engine/src/insights/flags.rs`, `engine/src/commands/flags.rs`, `engine/src/commands/mod.rs`, `server/src/flags.rs` (API), `server/src/openapi.rs`, `agentkit/src/mcp_parity.rs`.
**Acceptance**
- Common criteria.
- Same result as `flag_cohorts` for the same flag and days, in a test.
- The number of queries does not grow with the number of flags, in a test.
- The board does not call it: `board_reads.rs` stays as it is.
- Flags with variants give the number of variants, not one single effect.
- Anonymous mode: sessions are compared, not people (D-195), and the answer says so.

### UI4-4.12 · Remember since when a flag reaches everyone

Labels: `enhancement`, `area:engine`, `needs-decision`
Depends on: none

Screens: Flags

**What changes**: a flag keeps three dates: first switched on, last change of state, and since when it reaches everyone (on, 100%, no targeting). `flags.list` returns them.
**Already in the engine**: `commands/flags.rs::save`, the audit entry `flag.save`, `updated_at`. MCP `stale_flags` lists settled flags, but not since when.
**Missing**: three nullable columns and their migration; writing them in the same transaction as the flag. The audit entry also says what changed (state and percentage).
**Files touched**: `meta/` (migration, flag store), `engine/src/commands/flags.rs`, `server/src/openapi.rs`, `server/tests/it/flag_marks.rs`.
**Acceptance**
- Common criteria.
- After the update, old flags have no date. The page never guesses one from `updated_at`.
- Test: 50% to 100% sets the date; back to 50% clears it; a new description leaves it alone.
- UI, API, MCP and a confirmed Ask proposal all go through the same function.
- Older binaries can still open the database, or the release notes say that they cannot.

### UI4-4.13 · Flags with their effect

Labels: `enhancement`, `area:ui`
Depends on: UI4-4.1, UI4-4.11, UI4-4.12, UI4-0.4, UI4-0.9

Screens: Flags

**What changes**: a line gives key and description, people who get it with a bar, effect, On/Off switch. It opens the flag's page, where the rollout is edited. Primary button "New flag".
**Already in the engine**: the `POST /p/{id}/flags/{key}` form with its `seen` mark (D-351), the `/flags-edit` page.
**Missing**: the effect column, read apart so that the list does not wait for it; the sentence with the date from UI4-4.12.
**Files touched**: `ui/src/flags_page.rs`, `ui/src/manage.rs` (`flag_edit`), `server/src/flags.rs`, new `server/tests/it/flags_list.rs`.
**Acceptance**
- Common criteria.
- Effect words: "+8 points finished" in green or "−8 points" in red only when the range leaves out zero; "Too close to call"; "Nobody without it yet"; "Never on" only when stored.
- A flag that targets people says "Not a random split" beside its effect.
- The switch works without JavaScript, has a name with the flag's key, and a stale `seen` mark is still refused.
- The page of the flag shows roles, accounts, rules and rollout before they leave the list.
- Effect not read: the list and the switches still work.

### UI4-4.15 · A command that lists surveys, and their texts in Feedback

Labels: `enhancement`, `area:engine`
Depends on: UI4-0.3

Screens: Surveys, Feedback

**What changes**: `surveys.list` gives each survey with its results over `days`, the count of each mark or choice, the number of free answers, and the feature of its event. `feedback.list` also reads the free answers of surveys, with source `survey` and the survey's key.
**Already in the engine**: `survey_results`, `cohorts::sizes`, `feedback.list`, the success events of the map.
**Missing**: the command (today only the server route joins these); the survey source in `engine/src/feedback.rs`.
**Files touched**: new `engine/src/commands/surveys.rs`, `engine/src/commands/mod.rs`, `engine/src/pages.rs`, `engine/src/feedback.rs`, `server/src/surveys.rs`, `server/src/openapi.rs`, `agentkit/src/mcp.rs`, `mcp_parity.rs`.
**Acceptance**
- Common criteria.
- Failed read of the answers: `results_unread` as today, never an empty list. An error on the surveys themselves is also said (listed in #1277).
- Ratings, yes or no, choices and free texts each have a test.
- Survey texts do not change `mean_rating` or `by_rating` of Feedback.
- The MCP `surveys` tool keeps its name and its fields.

- The texts follow the rules of the feedback texts (D-116): who reads them, and for how long.

### UI4-4.16 · Surveys as a list

Labels: `enhancement`, `area:ui`
Depends on: UI4-4.1, UI4-4.15, UI4-0.4, UI4-0.9

Screens: Surveys

**What changes**: a line gives the question, "After Checkout, 1 person in 10", the result, the answers and the switch. A rating shows its mean and five bars. Choices show the first one with its share. Free texts show "17 texts, read them in Feedback". Primary button "New question".
**Already in the engine**: all of it after UI4-4.15.
**Missing**: the opened line: by role, dismissed, target size, sampling, Edit.
**Files touched**: `ui/src/surveys_page.rs`, `server/src/surveys.rs`, new `server/tests/it/surveys_list.rs`.
**Acceptance**
- Common criteria.
- The five bars have the numbers in text. The mean has its number of answers beside it.
- The sentence names the lowest mean only when at least two surveys have a mean. It gives the marks and no verdict.
- An event that belongs to no feature shows its own name.
- A viewer sees no switch. Turning on a follow-up question stays for admins (D-186).
- A viewer sees "17 texts, only admins read them", without a link.

### UI4-4.17 · Feedback since a release, and every text of a group

Labels: `enhancement`, `area:engine`
Depends on: none

Screens: Feedback

**What changes**: `feedback.list` says, for each theme and feature, how many texts came since the latest release of the period. It accepts `theme` and `feature`, with a cursor.
**Already in the engine**: `FeedbackReport`, `ThemeView { id, count, examples, halves, behaviour }`, a `feature` option in the command, release states.
**Missing**: the count since a release; the filter by theme; pages of texts (today at most 200).
**Files touched**: `engine/src/feedback.rs`, `engine/src/feedback_themes.rs`, `engine/src/commands/feedback.rs`, `server/src/openapi.rs`.
**Acceptance**
- Common criteria.
- No release in the period: the field is absent, not 0.
- A viewer gets the counts and no text, also with `theme` or a cursor.
- Production only when the release is a production one. The environment filter is respected.
- Themes not read: `themes_unread` stays and the groups by feature still answer.

### UI4-4.18 · Feedback: what comes back, then the latest

Labels: `enhancement`, `area:ui`
Depends on: UI4-4.15, UI4-4.17, UI4-0.4, UI4-0.9

Screens: Feedback, FeedbackPlain

**What changes**: with themes, a card "What comes back": theme, feature, count with a bar, "13 of them since v2.4". The first one is open, with three texts, "Read all 14" and "Copy for your agent". Without themes, a card "By feature" with the same line, and a short card that offers to set up a model. Then "Latest".
**Already in the engine**: everything after the two tickets.
**Missing**: the page for one theme or feature (`?theme=`, `?feature=`), and the viewer's version.
**Files touched**: `ui/src/feedback_page.rs`, `server/src/feedback.rs`, new `server/tests/it/feedback_list.rs`.
**Acceptance**
- Common criteria. The copy button uses `copy.js`: no new script. Without JavaScript the block can be selected.
- **Admins only:** a viewer gets the counts by feature and "Only admins read what users wrote". A test checks that neither the texts nor the names of the themes are in the HTML.
- Themes off, no model, and themes that could not be read are three different messages.
- The ⓘ says that a model made the groups and can be wrong, and that texts leave after 90 days.
- Every group and text comes from users: escaped, and marked as data in the copied block.
- Ratings, the switch of the themes and "What was sent last" are still reachable.

### UI4-4.19 · Total and daily count of the filtered events

Labels: `enhancement`, `area:engine`
Depends on: UI4-0.3

Screens: Events

**What changes**: new command `events.summary`: for the same filters as the list, the total, one count per day, and the count since the latest release of the period. The list also gives the browser, and accepts a browser filter and one search text.
**Already in the engine**: `EventQuery`, `events_in`, `event_list`, release states.
**Missing**: the command. The search finds an exact event name or person id, or a page that contains the text.
**Files touched**: `engine/src/events.rs`, new `engine/src/events_summary.rs`, `engine/src/commands/explore.rs` (901 lines: keep the addition small), `server/src/openapi.rs`, `agentkit/src/mcp_parity.rs`.
**Acceptance**
- Common criteria.
- It reads raw events. That is allowed, because it is not the home page, and `board_reads.rs` does not change.
- The total equals the number of lines when every page of the list is read, in a test, for each filter.
- Days without an event are 0. A day outside the retention is absent.
- `event`, `person` and `path` still work in the API and in the address.

### UI4-4.20 · Events: the curve, then the lines

Labels: `enhancement`, `area:ui`
Depends on: UI4-4.19, UI4-0.4, UI4-0.9

Screens: Events

**What changes**: first card: what is filtered, "128 times, 119 since v2.4", bars per day with a mark at the release, and a link to the download. Second card: one search field, each filter as a pill that can be removed, "+ Filter", then When, Event, Person, Page, Browser. A line opens on role, feature, release and replay. Declared events are a folded card below.
**Already in the engine**: all of it after UI4-4.19.
**Missing**: the page.
**Files touched**: `ui/src/events.rs`, `ui/src/tables.rs` (`event_table`), `server/src/web/events_page.rs`, new `server/tests/it/events_curve.rs`.
**Acceptance**
- Common criteria.
- The curve is read apart. When it runs out of time the lines still show, and the card says that it could not be read (D-371, D-269).
- Removing a pill is a link that keeps the other filters. "+ Filter" is a form that works without JavaScript.
- Each bar has its day and number in text. The release mark has its name.
- The download link shows to the same people as today's Export link.
- `event_table` is also used elsewhere: those pages do not change.

### UI4-4.21 · A person's days, errors and change per feature

Labels: `enhancement`, `area:engine`
Depends on: UI4-0.3

Screens: Person

**What changes**: `explore.person` also gives, over `days`: one entry per day (active or not), sessions, sessions with errors and the features where they happened, and for each feature the uses now and in the same number of days before.
**Already in the engine**: `Story`, `LatestSession`, `PersonDays`, `person_day`, `session_day`, `session_feature_day`.
**Missing**: these fields, and for each feature the last release before which it was used and after which it was not.
**Files touched**: `engine/src/person_days.rs`, new `engine/src/person_period.rs`, `engine/src/person_story.rs` (743 lines), `server/src/openapi.rs`.
**Acceptance**
- Common criteria.
- Closed days come from the daily tables, today from the events. The days follow the project's time zone, as in Audience.
- The days are those of the merged person, with the visits before sign-in.
- Decision taken: no "clear change" for one person: uses now and before, as two numbers, because one person's counts have no fair range. "Not since v2.4" only when it was used before that release and never after.
- The present `Story` keeps its 90 days and its fields.
- A person measured anonymously: one day at most, and the answer says why.

### UI4-4.22 · Person: facts, 28 squares, erasure one click away

Labels: `enhancement`, `accessibility`, `area:ui`
Depends on: UI4-4.21, UI4-0.4, UI4-0.9

Screens: Person

**What changes**: title with the id, role, account and first day. For admins, two visible buttons: "Take out the data" and "Forget this person…". Card "In short": days active, sessions, sessions with errors, where they came from, 28 squares. Card "What this person uses". Card "Latest session" with its moments and "Watch this session". The rest is folded under "More about this person".
**Already in the engine**: `export.json`, `POST /p/{project}/people/{who}/forget`, `?confirm=forget` with the typed form, `person_story.rs::latest_card`.
**Missing**: the layout and the squares.
**Files touched**: `ui/src/explore.rs` (`person`), `ui/src/person_story.rs`, `server/src/explore.rs` (945 lines: do not add to it, only pass the new data), new `server/tests/it/person_page.rs`.
**Acceptance**
- Common criteria.
- **Erasure:** from the page, one click opens the confirmation. The id is typed, then sent. It works without JavaScript and at 390 px, where both buttons are visible without opening a menu.
- A viewer sees neither button, and the server still refuses the two addresses.
- The danger card at the bottom goes away, so the action exists once.
- No headline such as "Left" at the top. The fact and its reason stay in the fold.
- Squares have a text per day, and a summary such as "19 of 28 days". Not only colour.
- No name and no initials: a test uses an id that looks like an email address and shows it as the app sent it, to those who can see it today.
- Mood answers stay for admins only.

## Lot 5: settings and administration

| Ticket | Issue | Depends on |
|---|---|---|
| UI4-5.1 · Settings: one file per page, moved as is | #1333 | none |
| UI4-5.2 · Engine: what arrives, by kind, with its last time | #1334 | none |
| UI4-5.3 · Engine: change the churn window without rewriting the map | #1406 | none |
| UI4-5.4 · Alerts: the emails sent are logged like the other channels | #1407 | none |
| UI4-5.5 · Share links: a note, and the link shown on the page | #1408 | UI4-5.1 |
| UI4-5.6 · Engine: environments over 28 days, with first event and state | #1411 | none |
| UI4-5.7 · Erase what a project collected and keep the project | #1412 | none |
| UI4-5.8 · Engine: how long before the disk is full | #1413 | none |
| UI4-5.9 · Audit log: say what changed, search it, export it | #1414 | UI4-5.1 |
| UI4-5.10 · The update check says when it ran and whether it worked | #1415 | none |
| UI4-5.11 · Fix: an App maintainer sees the forms they may use | #1416 | UI4-5.1 |
| UI4-5.12 · Project settings: General | #1417 | UI4-5.1, UI4-5.3, UI4-0.9, UI4-0.4, UI4-0.10 |
| UI4-5.13 · Project settings: Install | #1335 | UI4-5.1, UI4-5.2, UI4-0.9, UI4-0.4 |
| UI4-5.14 · Alert channels: the list, and Administration › Alerts | #1418 | UI4-5.1, UI4-5.9, UI4-0.9, UI4-0.4, UI4-0.10 |
| UI4-5.15 · Project settings: Alerts | #1420 | UI4-5.4, UI4-5.14, UI4-0.9 |
| UI4-5.16 · Project settings: Sharing | #1421 | UI4-5.1, UI4-5.5, UI4-0.9, UI4-0.10 |
| UI4-5.17 · Project settings: Environments | #1422 | UI4-5.6, UI4-5.11, UI4-0.9, UI4-0.10 |
| UI4-5.18 · Project settings: Data | #1423 | UI4-5.1, UI4-5.7, UI4-0.9 |
| UI4-5.19 · Administration: Team and its invite dialog | #1424 | UI4-5.1, UI4-5.9, UI4-0.9, UI4-0.4, UI4-0.10 |
| UI4-5.20 · Administration: API tokens | #1425 | UI4-5.1, UI4-0.9, UI4-0.4, UI4-0.10 |
| UI4-5.21 · Administration: AI | #1426 | UI4-5.1, UI4-5.9, UI4-0.9, UI4-0.4 |
| UI4-5.22 · Administration: Status page | #1428 | UI4-5.1, UI4-0.9, UI4-0.4 |
| UI4-5.23 · Administration: Storage | #1429 | UI4-5.1, UI4-5.8, UI4-5.9, UI4-0.9, UI4-0.4 |
| UI4-5.24 · Administration: Audit log in sentences | #1430 | UI4-5.9, UI4-0.4 |
| UI4-5.25 · Administration: About | #1431 | UI4-5.1, UI4-5.10, UI4-0.9, UI4-0.4 |
| UI4-5.26 · Settings: documentation, pictures and one pass on every page | #1432 | UI4-5.12, UI4-5.25, UI4-5.13, UI4-5.14, UI4-5.15, UI4-5.16, UI4-5.17, UI4-5.18, UI4-5.19, UI4-5.20, UI4-5.21, UI4-5.22, UI4-5.23, UI4-5.24 |

### UI4-5.1 · Settings: one file per page, moved as is

Labels: `area:ui`, `area:platform`
Depends on: none

Screens: none

**What changes:** a move only, no change of behaviour (rule 7).
- `ui/src/project_settings.rs` → a folder with one file per tab.
- `ui/src/settings.rs` → `admin_storage.rs`, `admin_tokens.rs`, `admin_ai.rs`; `tickets` keeps its own file.
- `users`, `user_edit` and `about` leave `ui/src/team.rs`; `audit` leaves `ui/src/goals.rs`.
- `server/src/settings.rs` → one file per tab under `settings/`, where `environments_form.rs` and `setup_page.rs` already are. `page_at` reads only what the open tab needs.

**Already in the engine:** nothing to change.
**Missing:** nothing.
**Files touched:** the files above, `ui/src/lib.rs`, `server/src/web.rs`.
**Acceptance**
- The HTML of every page is the same before and after. The existing tests pass without a change to their assertions.
- No file over 1,000 lines. Two tickets below never edit the same tab file.

### UI4-5.2 · Engine: what arrives, by kind, with its last time

Labels: `enhancement`, `area:engine`
Depends on: none

Screens: SettingsInstall

**What changes:** for the last 24 hours and every environment, the count and the last time of: pages opened, clicks, errors in the browser, server requests, releases, and features seen out of those in the map. Logins, events with a role and anonymous events stay.
**Already in the engine:** `reads::day_counts`; the feature map resolver (`crates/featuremap`); `commands/setup.rs` for the checklist.
**Missing:** the counts by kind, the last times, and an error instead of zeros. Server requests come from `$request_stats` windows: add up what they count, not the number of windows. A command `setup.arrivals` (read access), with its API route and MCP tool.
**Files touched:** `engine/src/reads.rs`, `engine/src/commands/setup.rs` or a new file beside it, `server/src/api.rs`, `server/src/openapi/*`, `agentkit/src/mcp_*`, `mcp_parity.rs`.
**Acceptance**
- One query, limited to the last 24 hours. Never called from Home.
- A failed query is an error, never zeros.
- Server requests are the requests counted, checked with a window that holds several.
- In anonymous mode, a missing login is not a gap (D-332), as today.
- Tests: `engine/tests/it` for the counts; `server/tests/it/unread.rs` for the failure.

### UI4-5.3 · Engine: change the churn window without rewriting the map

Labels: `enhancement`, `area:engine`
Depends on: none

Screens: Settings

**What changes:** a command `features.set_churn_window` that saves a new version of the map with `churn_after_days` changed and everything else kept, comments included.
**Already in the engine:** `FeatureMap::churn_days`, `save_feature_map_by`, the checks of `featuremap::parse`.
**Missing:** the change of one line in the text; the command, its route, its MCP tool and its CLI command.
**Files touched:** `featuremap/src/lib.rs` or a new file, `engine/src/commands/features.rs`, `server/src/features.rs`, `agentkit`, `apps/openlens-cli`.
**Acceptance**
- A map with comments keeps them. A map without the key gets it. A map that cannot be parsed is refused.
- The new version is refused if someone saved another one since the page was read.
- Same limits as the map's own checks. Audited as `feature_map.save` with the old and new value.
- No map: refused, and the answer says to push one first.
- Access is the same as saving the map (App maintainer or admin).

### UI4-5.4 · Alerts: the emails sent are logged like the other channels

Labels: `enhancement`, `area:engine`
Depends on: none

Screens: SettingsAlerts

**What changes:** each alert email leaves a line: when, the rule, delivered or why not. The alert settings answer gives the last one.
**Already in the engine:** `AlertDelivery`, `record_alert_delivery`, `alert_channels::record`, and the 20 last attempts per channel. `server/src/alerts.rs` `deliver` already knows the result and only logs it.
**Missing:** a place for email in that log, per project; the field in `alerts.settings`.
**Files touched:** `meta/src/alert_channels.rs`, `engine/src/commands/alerts.rs`, `server/src/alerts.rs`, openapi.
**Acceptance**
- No address in the log or in the error text.
- The log goes with the project when it is deleted.
- With no SMTP the answer says *not set up*, not *failed*.
- Test: a refused email is the last delivery, and the next good one replaces it as the state.

### UI4-5.5 · Share links: a note, and the link shown on the page

Labels: `enhancement`, `area:engine`, `area:ui`
Depends on: UI4-5.1

Screens: SettingsSharing

**What changes:** `share_links` gets a `note` column (empty for the links that exist). `POST …/settings/share` accepts it. After a creation the Sharing tab is rendered with the link once and *Copy*, in place of today's separate page.
**Already in the engine:** `NewShareLink`, `create_share_link`, `assets/copy.js`, the refused form that comes back open (`tab_failed`).
**Missing:** the column and its migration, the note's check (80 characters, one line).
**Files touched:** `meta/src/lib.rs` (schema), `meta/src/collab.rs`, `server/src/share.rs`, the Sharing tab file.
**Acceptance**
- The page that holds the link is sent with `Cache-Control: no-store`. A reload does not show it again and does not make a second one.
- The note never shows on the shared page.
- A database from 0.20 opens and its links still work.

### UI4-5.6 · Engine: environments over 28 days, with first event and state

Labels: `enhancement`, `area:engine`
Depends on: none

Screens: SettingsEnv

**What changes:** `environments` returns, per host, the first event in the window, and per checked environment its state now. The window becomes 28 days.
**Already in the engine:** `environments::environments` (one query), `WINDOW_DAYS`, `Monitor`, the state of a component in `commands/status_page.rs` (`last_check`).
**Missing:** `MIN(timestamp)` in the same query; the state, taken from the status page's function so that both pages agree; *not checked* when there is no monitor or no recent check.
**Files touched:** `engine/src/environments/{mod,list}.rs`, `engine/src/commands/status_page.rs`, openapi.
**Acceptance**
- Still one query on events. New fields only are added to the API.
- "Since" never claims more than the window: a host seen on its first day reads "for 28 days or more".
- `seed_rules` uses the same constant: its test covers 28 days.
- A check that is too old reads *not checked*, never *up*.

### UI4-5.7 · Erase what a project collected and keep the project

Labels: `enhancement`, `area:engine`, `needs-decision`
Depends on: none

Screens: SettingsData

**What changes:** a command `projects.erase_data` (admin), with `DELETE /api/projects/{project}/data` and a CLI command that asks for the project's name.
- Goes: events (also those waiting to be written and those set aside), daily tables, recordings and their comments, people and their history, subscriptions, uptime checks and incidents, forgotten-person lists **excepted**, Ask conversations, what is held in memory, the S3 copy and the days that are on S3 only.
- Stays: name, key, settings, map, flags, surveys, rules, goals, findings, tickets, team access, share links, audit log, source maps.

**Already in the engine:** `server/src/purge.rs` (`purge_project`, `project_dirs`, `leave_copy`, `purge_copies`), `privacy::MAINTENANCE`, `privacy::erased`, `Meta::delete_project` for the list of tables.
**Missing:** the split of that list into "collected" and "set up"; an S3 deletion for a project that still exists (today `purge_copies` works from the mark of a deleted one); the command, routes and decision entry.
**Files touched:** `meta/src/projects.rs`, `server/src/purge.rs`, `server/src/api.rs`, `engine/src/commands/`, `docs/decisions/`, `docs/privacy.md`, CLI, openapi, `mcp_parity.rs` (listed as "API and CLI only", with the reason).
**Acceptance**
- The people forgotten before stay forgotten: what they send later is still dropped.
- An event sent during the erasure is either gone or received after it. An event sent after it counts.
- It can be run again after a failure, and the answer says what is left to do.
- Every table with a `project` column is in one of the two lists: a test fails when a new table is in neither.
- `docs/privacy.md` says that backups made before still hold the data.
- Audited as `project.erase_data`.

### UI4-5.8 · Engine: how long before the disk is full

Labels: `enhancement`, `area:engine`
Depends on: none

Screens: Admin

**What changes:** `capacity.get` gets `room`: bytes used, budget, bytes a day, days measured, days left, and a reason when it cannot say.
**Already in the engine:** `Capacity { used_bytes, budget_bytes, history }`; `SelfUsageDay.data_bytes`, one value a day for 90 days.
**Missing:** a pure function in `engine/src/capacity/` that takes the history and the budget (decision 18).
**Files touched:** `engine/src/capacity.rs`, new `engine/src/capacity/room.rs`, openapi, `docs/kpis.md` or the deploy guide for the definition.
**Acceptance**
- The median of the daily changes: one large backup or one upgrade copy does not change the answer by itself. A test proves it.
- A missing day is not read as zero growth: the change is divided by the days between two measures.
- Fewer than 2 measured days, no budget or an unreadable disk: no number, and the reason.
- Not growing: no date. Already over the budget: 0 days left.
- No new setting, no threshold, no alert.

### UI4-5.9 · Audit log: say what changed, search it, export it

Labels: `enhancement`, `area:engine`
Depends on: UI4-5.1

Screens: AdminAudit

**What changes**
- The writers store the new value in `detail` when it is not a secret: quiet hours, wait, each alert switch, the goal, the plan of the backups, the role and projects of an invitation, the channel's label. A test of a channel is logged as `alert_channels.test`.
- A command `audit.list` (admin of every project): text, project, actor, and `before` (an id) for the next page. It answers the code, the detail as stored and the actor split in name, kind (person, token, server) and owner.
- `GET /audit.csv` with the same filters: time in UTC, actor, project, **code**, detail.

**Already in the engine:** table `audit(id, at, actor, project, action, detail)`, `Meta::audit`, `audit_log`, `privacy::actor`; the CSV cell writer shared by the two exports of today.
**Missing:** the command, the filters in SQL, the page by id, the details.
**Files touched:** `meta/src/collab.rs`, new `engine/src/commands/audit.rs`, `server/src/privacy.rs`, and the one line that calls `audit(…)` in each handler (`settings`, `goals`, `alert_channels`, `storage`, `users`, `ask/settings`, `api/actions`). Merge it before the interface tickets that touch the same handlers.
**Acceptance**
- `GET /api/audit` keeps its fields and their names.
- No secret and no app user's id in a detail: a test saves an AI key, an S3 secret and a channel address, then reads the log.
- A person is found by name or email, a token by its label. The search text is a value, never SQL.
- A CSV cell that starts with `=`, `+`, `-` or `@` is written as text, like the other exports.
- A log that cannot be read is an error (`unread.rs` has the test today).
- No way to change or delete a row is added.

### UI4-5.10 · The update check says when it ran and whether it worked

Labels: `enhancement`, `area:platform`
Depends on: none

Screens: AdminAbout

**What changes:** the check keeps the time of its last good answer, and whether the last try failed.
**Already in the engine:** `server/src/update.rs` `update_check`, `ui::set_update_available`.
**Missing:** the difference between "nothing newer" and "no answer"; the state for `OPENLENS_UPDATE_CHECK=off`.
**Files touched:** `server/src/update.rs`, `ui/src/lib.rs`.
**Acceptance**
- Four states: up to date and when; a newer version; could not check, with the last good time; checks turned off.
- A failed check never hides an update that is already known. Test for this (it does today: `None` replaces it).
- Nothing new is sent to GitHub.

### UI4-5.11 · Fix: an App maintainer sees the forms they may use

Labels: `area:ui`
Depends on: UI4-5.1

Screens: SettingsEnv

**What changes:** the Environments tab shows its forms to those who may post them. Today the page passes `viewer.admin` and the route takes `ProjectWire`.
**Already in the engine:** `Viewer::can_wire`.
**Missing:** a second flag in `SettingsView`.
**Files touched:** `server/src/settings/`, the Environments tab file.
**Acceptance**
- A maintainer sees the forms on Environments only. A viewer sees none. Alerts, Sharing, Install and Data do not change.
- Test in `server/tests/it/access.rs`: for each tab and each role, a form is on the page if and only if its route accepts that role. This test guards every ticket below.

### UI4-5.12 · Project settings: General

Labels: `enhancement`, `area:ui`
Depends on: UI4-5.1, UI4-5.3, UI4-0.9, UI4-0.4, UI4-0.10

Screens: Settings, SettingsPhone

**What changes**
- Card *Project*: Name, App address, Icon. Each line has its own *Edit* and form.
- Card *What counts as*: Left, New release, Features.
- The page's ⓘ says that the settings are for this project only, that an agent can change them too, and that changes are in the audit log.

**Already in the engine:** `settings::save` (name and address together), `icon::forget` and `fetch_if_missing`, `detected_url`, setup steps.
**Missing:** `save` must accept one field and leave the other; a route for *Fetch again*.
**Files touched:** the General tab file, `server/src/settings/` (general), `ui/src/project_settings_tests.rs`.
**Acceptance**
- `?edit=address` opens that line and no other. Saving only the name does not touch the address, even when it changed since the page was opened.
- A wrong address comes back with a 400, the line open, the error tied to its field, what was typed still there. Same for a wrong name.
- Without an address, the line shows the detected one and says it was detected.
- *Left* says that it is used by Churn and Retention, with the default when the map gives no value. In anonymous mode it keeps the sentence that only people measured in detail count.
- The setup checklist stays above the cards while a required step is left. Its chip stays in the page head after.
- A viewer sees values and no *Edit*.

### UI4-5.13 · Project settings: Install

Labels: `enhancement`, `area:ui`
Depends on: UI4-5.1, UI4-5.2, UI4-0.9, UI4-0.4

Screens: SettingsInstall, SettingsInstallPhone

**What changes:** *What arrives* comes first, with *Check again* (a link to the same page). Then *Connect an app* with four choices: Your agent, Script tag, npm, Server. Then the danger zone with *Change the key…*.
**Already in the engine:** the snippets in `install`, the prompt of `connect_app.rs`, `copy.js`, `rotate` with its typed word, `Confirm::Rotate`.
**Missing:** the choices without a script: links `?via=agent|script|npm|server`, agent by default.
**Files touched:** the Install tab file, `ui/assets/app.css`.
**Acceptance**
- "Everything arrives" shows only when each expected kind has arrived. Otherwise the sentence names what is missing and each line says what to do. It never says it when the read failed.
- An app with no server SDK is not told that something is broken: the line reads *Not connected*.
- The agent prompt keeps pointing to `/agents.md`. The mockup writes `/llms.txt`, which the code does not serve.
- The whole key is in the copied text. Without a script, one click still selects the block.
- Long snippets wrap or scroll inside their own block at 390 px.
- *Change the key…* still asks to type `rotate`. The wire names (`project.rotate_key`, route) do not change.
- The anonymous-mode lines of D-332 are still there.

### UI4-5.14 · Alert channels: the list, and Administration › Alerts

Labels: `enhancement`, `area:ui`
Depends on: UI4-5.1, UI4-5.9, UI4-0.9, UI4-0.4, UI4-0.10

Screens: AdminAlerts, AdminAlertsPhone

**What changes:** one list used here and in UI4-5.15: where, what goes there, last message, state. A line opens in place on its test, its form, its delivery log and *Remove…*. A sentence above the list names each channel that refused its last message, and why. *Channels of one project* is a second list, each with a link to its project.
**Already in the engine:** `alert_channels.list` (masked target, `log`, `failed_in_a_row`, `delivery.routing`), add, update, remove, test.
**Missing:** words for the routing ("Only when the app is down") in place of codes; words for a refusal: 404 and 410 "the address no longer exists", 401 and 403 "the key was refused", 5xx "the service did not work", no answer "no answer". Any other code is shown as it is.
**Files touched:** `ui/src/alert_channels.rs`, `ui/src/alert_routing.rs`, `server/src/alert_channels.rs`.
**Acceptance**
- The state comes from the last message, after its retries. A channel with no message reads *Not used yet*.
- The address, key and header values never appear, also in the sentence and the log.
- The edit form comes back open in its line with its errors, like the add dialog does today (`a_refused_channel_comes_back_in_its_open_dialog`). Secrets are typed again.
- Routing that no short sentence covers shows all its parts. Nothing is hidden.
- *Remove…* keeps its typed confirmation.
- Project ids are shown as project names.

### UI4-5.15 · Project settings: Alerts

Labels: `enhancement`, `area:ui`
Depends on: UI4-5.4, UI4-5.14, UI4-0.9

Screens: SettingsAlerts, SettingsAlertsPhone

**What changes:** *Where alerts go* (email first, then the channels), *Always on* (three switches), *When to stay quiet* (quiet hours, and the number of own rules with a link to `/p/{project}/rules`).
**Already in the engine:** `alerts.set`, `alerts.test`, `alert_channels.inherit`; `merged` in `server/src/api/actions.rs` changes only the fields sent.
**Missing:** move `merged` into the engine as part of `alerts.set`, so a switch sends one field, in one transaction (`edit_project_setting`).
**Files touched:** the Alerts tab file, `server/src/settings/` (alerts), `engine/src/commands/alerts.rs`, `server/src/api/actions.rs`.
**Acceptance**
- Turning one switch does not change another one changed by someone else in the meantime. Test.
- *The app is down* opens on the wait and the health path, with the path that was found. Without an app address its switch says that an address is needed.
- *The uptime goal is missed* says when there is no availability goal yet, with a link to Uptime.
- The email line opens on its switch and on who receives it. Only admins see the addresses. No SMTP: it reads *Not set up*.
- Which channels are used (own and shared, or own only) is a line of the first card.
- Quiet hours: both hours or none, in UTC, with the reader's own time beside it. An error reopens the line.
- *Send a test* comes back to this tab. It names each channel that failed. With no channel it says so.
- The notice on stopped alerts stays (`rules_page::stopped_notice`).

### UI4-5.16 · Project settings: Sharing

Labels: `enhancement`, `area:ui`
Depends on: UI4-5.1, UI4-5.5, UI4-0.9, UI4-0.10

Screens: SettingsSharing, SettingsSharingPhone

**What changes:** *Links to read only* with the number of open links, then *Status page of this app* as lines and switches.
**Already in the engine:** `share_links`, `revoke_share_link`; `status_page.set` changes only the fields given.
**Missing:** nothing in the engine.
**Files touched:** the Sharing tab file, `ui/src/status_page.rs` (`status_page_card`), `server/src/status_page.rs` (`page_save`).
**Acceptance**
- Expired links are not counted as open. They are listed apart as *Ended*, with their removal.
- A line says what the link shows, its release, its note, its end, where it may be embedded and who made it.
- *Stop sharing* asks to type the word, as today.
- The switch of the status page needs an address first: without one, the switch opens the address form. It never publishes a page by itself.
- *What it shows* keeps the public name and the response time of each environment. A refused address reopens its line.
- *Link to your app* says that it makes the address public.
- *Open the page* shows only while the page is on.
- A viewer sees the status page's state, and that admins make links.

### UI4-5.17 · Project settings: Environments

Labels: `enhancement`, `area:ui`
Depends on: UI4-5.6, UI4-5.11, UI4-0.9, UI4-0.10

Screens: SettingsEnv, SettingsEnvPhone

**What changes**
- *Which one is it?* comes first when an address is not sorted: one button for production, one for staging, *Other* (opens the picker), *Ignore it*.
- *Your environments*: name, addresses, events in 28 days with a bar, state, alerts.
- *Rules*: host rules and names sent by the app in one list, *Add a rule*.

**Already in the engine:** `EnvironmentForm` actions `rule`, `alias`, `hide`, `show`, `monitor`, `unmonitor`, `relabel`, `allow`; `env_select`.
**Missing:** nothing in the engine.
**Files touched:** `ui/src/environments.rs`, `server/src/settings/environments_form.rs`.
**Acceptance**
- One click sorts an address and moves the events it already sent, like the ticked box of today. The answer says how many moved.
- *Ignore it* drops the events to come. It asks first, and says that what was received stays.
- The words "count nowhere" are used only for events stored as `unknown`.
- What the mockup does not show stays on the page: re-label past events and allowed hosts are two lines under *Rules* that open in place with their preview; hide, show and stop checking are in the ⋯ menu of an environment.
- An environment with several addresses lists them. More than 10 addresses to sort: the rest is counted and reachable.
- *Checked every minute* and *Alerts* read "All of them" for production or at the notify level, "None sent" at the log level, "None" without a check.
- The bar is an SVG. The number is beside it.

### UI4-5.18 · Project settings: Data

Labels: `enhancement`, `area:ui`
Depends on: UI4-5.1, UI4-5.7, UI4-0.9

Screens: SettingsData, SettingsDataPhone

**What changes:** *Look closer* (count by anything, SQL), *Take your data out*, *One person*, and the danger zone with two actions.
**Already in the engine:** `/breakdown`, `/sql`, `/export`, `/people/{who}/export.json`, `/people/{who}?confirm=forget`, `purge_project`.
**Missing:** `Confirm::EraseData`; a small `GET` route that takes the id typed and sends to the export or to the confirmation.
**Files touched:** the Data tab file, `ui/src/detail.rs`, `server/src/settings/` (data).
**Acceptance**
- Nothing is erased by a `GET`. *Erase…* only opens the existing confirmation on the person's page.
- An unknown id says that nobody has it. An empty id is refused in place.
- An id with `/`, `?`, spaces or accents works.
- *Erase the data…* and *Delete the project…* each say what goes and what stays, and ask to type the project's name. The two dialogs cannot be mistaken: different titles and different buttons.
- The day of the export is a UTC day, and the page says it.
- A maintainer and a viewer see one sentence and no form.

### UI4-5.19 · Administration: Team and its invite dialog

Labels: `enhancement`, `area:ui`, `accessibility`
Depends on: UI4-5.1, UI4-5.9, UI4-0.9, UI4-0.4, UI4-0.10

Screens: Team, TeamPhone, TeamInvite, TeamInvitePhone

**What changes:** person, role, projects, last sign-in, and a ⋯ menu per line. The invite form opens in a dialog, a sheet on a phone, with the role as three choices explained and the projects as boxes.
**Already in the engine:** `users::invite`, `update`, `action` (`link`, `reset-password`, `revoke`, `disable`, `enable`, `unlink`, `delete`); `action_dialog` rendered open after an error.
**Missing:** nothing in the engine.
**Files touched:** the Team file, `server/src/users.rs`, `ui/assets/app.css`.
**Acceptance**
- The menu holds, when each applies: edit, new sign-in link, reset the password, disable or enable, **unlink single sign-on**, revoke the invitation, remove. Remove is last, in red, with the email typed.
- Unlinking says that it ends their sessions and that the next single sign-on with this email links the account it comes from.
- `/users/{id}` stays: links and refused edits land there. It shows the same choices.
- A refused invitation comes back with a 400, the dialog open, the error on its field, every choice kept. Test today: `a_failed_invite_ties_the_error_to_the_email_field`.
- *Viewer* is the default. For a maintainer with no project ticked, the form says that they see only the apps they create. For others, none ticked means all.
- The sentence on roles does not say that maintainers set alerts (decision 11).
- The one-time link is shown once with *Copy*, how long it works, and that OpenLens does not send it.
- Disabled people and ended invitations read as such. The head counts people and invitations.
- The last admin cannot be removed or lowered: the refusal is shown on the page.
- Search stays when there is a search text or more people than one screen.

### UI4-5.20 · Administration: API tokens

Labels: `enhancement`, `area:ui`
Depends on: UI4-5.1, UI4-0.9, UI4-0.4, UI4-0.10

Screens: AdminTokens, AdminTokensPhone

**What changes:** one line per token: name, owner, what it may do in words, projects, last use. A sentence names the tokens nobody uses.
**Already in the engine:** `tokens.list` (`unused` after `UNUSED_DAYS`, `reads_only`, `last_client`, `without_owner`), create, assign, revoke.
**Missing:** nothing in the engine.
**Files touched:** the tokens file, `server/src/tokens.rs`.
**Acceptance**
- The sentence states a fact ("has not been used since…"). "Consider revoking" goes (D-200). Three names at most, then the number of others.
- A token never used says so, with the day it was made.
- The words cover the four scopes: reads; reads and writes; everything, as an admin; only erases people.
- Still there: a token without an owner and its assignment, the filter by owner when there are several, *reads only because its owner is a viewer*, the last client, the warning about the admin token used by an agent.
- *Sign out everywhere…* is in the danger zone at the bottom.
- A refused creation comes back with its dialog open and what was typed.
- A new token is shown once with *Copy*, on a page sent with `no-store`.
- Revoking keeps its typed word.

### UI4-5.21 · Administration: AI

Labels: `enhancement`, `area:ui`
Depends on: UI4-5.1, UI4-5.9, UI4-0.9, UI4-0.4

Screens: AdminAI, AdminAIPhone

**What changes:** *Model* (server, model, key, test), *What it is used for* (Ask, themes), *What it may read* (totals, personal detail).
**Already in the engine:** `ai_save` (save, test, forget), presets, `key_for`; the switches per project `POST /p/{project}/feedback/themes` and `/p/{project}/ask/privacy`.
**Missing:** the page reads the two switches of every project, and says so when one cannot be read. A `back` field so that both posts return here.
**Files touched:** the AI file, `server/src/ask/settings.rs`, `server/src/feedback_themes.rs`.
**Acceptance**
- *Server* and *Model* are two lines, but changing the server still never sends the stored key to another address (`a_key_is_used_only_at_the_address_it_was_given_for`).
- *Server* opens on the provider, protocol and address, with *Off*. *Model* opens on the model and the fast model. *Key* offers *Replace* and *Remove the key*.
- The result of the test is beside its button, with its time. It is the result of this click: it is not kept as a state.
- Set by the environment: the lines say so and have no button.
- The lines on themes and on personal detail follow decision 14. Personal detail says what is sent to the model when it is on.
- *Totals and definitions* has no switch: it reads *Always*.
- The page keeps the daily tokens of a project and the 30 days of conversations.

### UI4-5.22 · Administration: Status page

Labels: `enhancement`, `area:ui`
Depends on: UI4-5.1, UI4-0.9, UI4-0.4

Screens: AdminStatus, AdminStatusPhone

**What changes:** *Page* (switch, title, *Open the page*), *What it shows* (one switch per project).
**Already in the engine:** `instance_status_page.set` changes only the fields given, but replaces the whole list of projects.
**Missing:** the change of one project in the list without losing one added in the meantime: an optional `show: {project, on}` in `SetInput`, applied in one transaction.
**Files touched:** `ui/src/instance_status.rs`, `server/src/instance_status_page.rs`, `engine/src/commands/instance_status_page.rs`.
**Acceptance**
- Two switches used at the same moment both hold. Test on the command.
- A project whose own page is off has no switch here: it links to its Sharing tab.
- Each project line opens on its public name, its link to the app and its place.
- Turning a project on says which environments become public.
- The limit on the number of projects is shown when it is reached.
- Same words as on the Sharing tab.

### UI4-5.23 · Administration: Storage

Labels: `enhancement`, `area:ui`
Depends on: UI4-5.1, UI4-5.8, UI4-5.9, UI4-0.9, UI4-0.4

Screens: Admin, AdminPhone

**What changes:** *Backups*, *Space*, *A copy on S3*. *Back up now* is the main button. The head says how much is on this server.
**Already in the engine:** `backups::Plan`, history of 30 runs, `s3`, `cold`, `storage.get`, `storage.bring_back`, `storage.delete_leftovers`, `capacity.get`.
**Missing:** `Confirm::Cold`; a save of the plan that accepts one line at a time.
**Files touched:** the storage file, `ui/src/capacity.rs`, `ui/src/s3_holdings.rs`, `ui/src/detail.rs`, `server/src/storage.rs`.
**Acceptance**
- *Space* is one sentence with a bar in SVG, from `room`. When it cannot say, it gives the reason and no number. No colour of its own (D-253).
- Hours of the plan are in UTC, and the page says it. *When* covers off, every day and every week.
- Nothing of today is lost:

| Today | Where it goes |
|---|---|
| Folder, also to S3 | the form of *Keep* |
| Runs, download the latest, how to restore | *See all*, which opens in place |
| Recordings a day, retention, route stats, budget and its source | a line *What is kept* in *Space* that opens |
| Bucket, region, address, prefix, keys, remove | the form of *Copy* |
| Last copy, last error, test of the connection | the *Copy* line and its form |
| What is on S3 only, bring back, leftovers | a line *What is on S3*, shown when a bucket is set |

- A failed backup is said first, with its reason. A backup under way disables the button and says so.
- *Move old days to S3* needs a copy that works. Turning it on opens a confirmation that says "S3 becomes the only copy" and asks to type a word. While days are on S3 only, their number stays on the page (#417). Why nothing moves is still shown.
- Set by the environment: said on the line, no button.
- No full path of the server on the page (`shown_path`).

### UI4-5.24 · Administration: Audit log in sentences

Labels: `enhancement`, `area:ui`
Depends on: UI4-5.9, UI4-0.4

Screens: AdminAudit, AdminAuditPhone

**What changes:** entries by day: time, who, a sentence, the project. A search, a filter by project, a filter by person, *Show more*, *Export*.
**Already in the engine:** `audit.list` and `/audit.csv` from UI4-5.9; `tables::day_rows` for the days.
**Missing:** one table from code to sentence, in `ui/src/audit_words.rs`.
**Files touched:** the audit file, new `ui/src/audit_words.rs`, `server/src/privacy.rs` (`audit_page`).
**Acceptance**
- Every code the server writes has a sentence. Codes built at run time count too (`user.{action}`: link, revoke, disable, enable, unlink). A test compares the table with the codes in the source and fails for a new one.
- A code from an older or newer version shows as it is, never an empty line.
- An old row without a detail reads "Changed the alert settings", never a value it does not know.
- An agent shows under the name of its token, with its owner on the second line. The admin token and the server have their own words.
- The code is not on the page. It is in the export.
- Filters are a `GET` form with a button, kept by *Show more* and by *Export*.
- Text from a detail is always escaped: a flag named with HTML shows as text.
- An empty log, no result and a log that cannot be read are three different messages.
- On a phone: time and person on one line, the sentence under it.

### UI4-5.25 · Administration: About

Labels: `enhancement`, `area:ui`
Depends on: UI4-5.1, UI4-5.10, UI4-0.9, UI4-0.4

Screens: AdminAbout, AdminAboutPhone

**What changes:** *This server*: version with its state and *Notes*, address, running since. *Read more*: guide for agents, what each number means, privacy, source code, security policy.
**Already in the engine:** `CARGO_PKG_VERSION`, `update_notice`, `public_url`, `self_usage::started_at`, `/agents.md`, `docs/kpis.md`, `docs/privacy.md`.
**Missing:** nothing.
**Files touched:** the About file, `server/src/web/appearance.rs`.
**Acceptance**
- The four states of UI4-5.10 each have their words. A security update is said louder than another one.
- *Notes* opens the notes of the version that runs, or of the newer one when there is one.
- Links to the documentation go to the version that runs, not to `main`.
- Links that leave the server say so.
- "One program, one folder of data" does not print the folder's path.

### UI4-5.26 · Settings: documentation, pictures and one pass on every page

Labels: `documentation`, `accessibility`, `area:docs`
Depends on: UI4-5.12, UI4-5.25, UI4-5.13, UI4-5.14, UI4-5.15, UI4-5.16, UI4-5.17, UI4-5.18, UI4-5.19, UI4-5.20, UI4-5.21, UI4-5.22, UI4-5.23, UI4-5.24

Screens: all of the lot

**What changes:** the guides, the pictures and the browser lists follow the new pages.
**Already in the engine:** `scripts/e2e/screens.mjs` (axe), `audit-shots.mjs`, `readme-shots.mjs`.
**Missing:** the open states: a line in edit, a refused form, each dialog, each ⋯ menu.
**Files touched:** `scripts/e2e/*`, `docs/`, `CHANGELOG.md`.
**Acceptance**
- Each page of the lot is checked in light and dark, at 390 px and on a desktop, closed and with one form open. 0 violations.
- One run without JavaScript: edit a name, turn a switch, refuse an invitation, cancel an erasure.
- `readme-shots.mjs` no longer relies on `main .form-card`, which these pages lose.
- The guides use the new words of the buttons. The table of roles in the docs matches the test of UI4-5.11.
- The [owner] decisions of this lot that were accepted have their entry in `docs/decisions/`.

## Lot 6: Ask, Heatmap, Feature flow, Handbook, Digest

| Ticket | Issue | Depends on |
|---|---|---|
| UI4-6.1 · Move the heatmap, the digest page and Feature flow to their own files | #1433 | none |
| UI4-6.2 · Ask: the facts behind an answer, written by the server | #1434 | none |
| UI4-6.3 · Ask: three lookups, a daily curve, the clicks of a page, the feedback counts | #1435 | UI4-6.2 |
| UI4-6.4 · Ask: the page, its proposals and the earlier questions | #1436 | UI4-6.1, UI4-0.4, UI4-0.10 |
| UI4-6.5 · Ask: the answer card, with its curve and its sources | #1437 | UI4-6.3, UI4-6.4, UI4-0.6 |
| UI4-6.6 · Heatmap: people per element, clicks without effect, and how far by tenth | #1438 | UI4-0.3 |
| UI4-6.7 · Heatmap: three views on a sketch of the page | #1439 | UI4-6.1, UI4-6.6, UI4-0.9, UI4-0.14, UI4-0.14 |
| UI4-6.8 · Feature flow: whole paths, and the way to a first success | #1440 | UI4-0.3 |
| UI4-6.9 · Feature flow: a lighter drawing, a list on a phone | #1441 | UI4-6.1, UI4-6.8, UI4-0.14 |
| UI4-6.10 · Handbook: the pages, goals and waiting decisions of each feature | #1442 | UI4-1.4 |
| UI4-6.11 · Handbook: one line per feature that opens in place | #1443 | UI4-6.10, UI4-0.7, UI4-0.9, UI4-0.14 |
| UI4-6.12 · Digest: a calendar week, four measures with their range | #1444 | UI4-1.1, UI4-2.9 |
| UI4-6.13 · Digest: the page, and what a share link shows | #1445 | UI4-6.1, UI4-6.12 |
| UI4-6.14 · Digest: each person chooses to receive it | #1446 | UI4-6.13, UI4-0.9 |
| UI4-6.15 · Digest: the email looks like the page | #1447 | UI4-6.13, UI4-6.14 |

### UI4-6.1 · Move the heatmap, the digest page and Feature flow to their own files

Labels: `enhancement`, `area:ui`
Depends on: none

Screens: none (nothing changes on screen)

**What changes:** `heatmap` and `heatmap_overlay` leave `team.rs` for `ui/heatmap.rs`. `digest` and its helpers leave it for `ui/digest_page.rs`. `flows`, `paths_to_success` and `journey_list` leave `audience.rs` for `ui/flow.rs`. `digest_page` leaves `web.rs` for `server/web/digest.rs`. `flows`, `flows_input` and `api_flows` leave `server/explore.rs` for `server/explore/flows.rs`.
**Already in the engine:** nothing to touch.
**Missing:** nothing.
**Files touched:** `crates/ui/src/{team,audience,lib,heatmap,digest_page,flow}.rs`, `crates/server/src/{web,explore}.rs`, `crates/server/src/web/digest.rs`, `crates/server/src/explore/flows.rs`.
**Why:** `team.rs` (906 lines), `web.rs` (964) and `explore.rs` (945) are close to the 1,000-line limit, and five agents would edit the same files. Moving and changing go in separate PRs (AGENTS rule 7).
**Acceptance:**
- No text, class, route or public name changes. The existing tests pass without an edit, except for import paths.
- Every file is under 1,000 lines.

### UI4-6.2 · Ask: the facts behind an answer, written by the server

Labels: `enhancement`, `area:engine`
Depends on: none

Screens: Ask, AskPhone

**What changes:** each tool gives, beside its text for the model, a few facts: an id, the value as shown, a short sentence, the source's name, the period, a link to the page with the same filters. The model ends its answer with the ids it used and with one line on what the numbers do not prove. The server checks both and stores them in the turn.
**Already in the engine:** `run_tool` returns `(text, evidence)`; `ask.board`, `ask.feature`, `ask.errors`, `ask.vitals`, `ask.goals`; `shares::words`; `AskTurn` with `#[serde(default)]` fields; `forget_people` deletes the conversations that name an erased person.
**Missing:** the facts (new module `ask/facts.rs`), the two end lines in `RULES`, their parsing, the fields `facts` and `limit` in `AskTurn`.
**Files touched:** `crates/server/src/ask.rs` (961 lines: move `tools()` and `run_tool` to `ask/tools.rs` in a first commit), `crates/server/src/ask/{facts,tools}.rs`, `crates/ui/src/ask.rs` (type only), `crates/server/tests/it/ask.rs`, `docs/privacy.md`.
**Acceptance:**
- A cited id that no tool gave in this question is dropped. The value and the sentence shown are those of the server, whatever the model wrote. Test with a fake model that cites a real and an invented id.
- 5 facts at most per answer, each bounded in length. A text from the app stays data: escaped on the page, inside the `<data>` block for the model.
- An SQL result gives a fact without a value: the query stays readable as today. The limit of 5 people is unchanged (D-292, D-369).
- An answer without a limit line gets the fixed sentence. Test both.
- A conversation stored by 0.20 is still read. Test with a stored turn without the new fields.
- An erasure deletes a conversation whose fact names the person (extend the existing check to the new fields).
- With anonymous users, a fact about people over several days says "a day" (D-322).

### UI4-6.3 · Ask: three lookups, a daily curve, the clicks of a page, the feedback counts

Labels: `enhancement`, `area:engine`
Depends on: UI4-6.2

Screens: Ask, AskPhone

**What changes:** three read tools.
- `trend`: one measure or one feature, per day, over the period and the one before, with the releases.
- `page`: the most clicked elements of a page and its frictions.
- `feedback`: counts per feature and per rating, with the theme names and counts when themes are on.

**Already in the engine:** the board's daily curve and its release markers (`board_curves.rs`); `pages.click_map`; `frictions.list`; `feedback.list` called with `Caller::default()`, which gives counts and no text; `feedback_themes.rs`.
**Missing:** commands `ask.trend`, `ask.page`, `ask.feedback`; the points kept in the turn (`chart`), aggregates only; the default of 28 days in `commands/ask.rs` (`filters` says 30).
**Files touched:** `crates/engine/src/commands/ask.rs`, new `crates/engine/src/commands/ask/lookups.rs`, `crates/server/src/ask/{tools,facts}.rs`, `crates/agentkit/src/mcp_parity.rs`, `docs/privacy.md`.
**Acceptance:**
- `trend` reads the closed days from the daily tables. A test names its queries, as `crates/engine/tests/it/board_reads.rs` does.
- `trend` and the feature's own page give the same number for the same day. Test on one data set.
- No text of a feedback, no user id and no session id is in the body sent to the model. A test looks for a planted text and a planted id in the request.
- A lookup that fails gives "could not be read" to the model, and no fact.
- 4 rounds and 8 calls at most, as now. Follow-up questions are only about what the tools can read: the rules given to the model say so.
- One chart per answer, two series of the same length at most.

### UI4-6.4 · Ask: the page, its proposals and the earlier questions

Labels: `enhancement`, `accessibility`, `area:ui`
Depends on: UI4-6.1, UI4-0.4, UI4-0.10

Screens: Ask, AskPhone

**What changes:**
- Header: "Ask", ⓘ, one line: "Answers come with their numbers. Nothing changes without you."
- The last question with its answer, then the proposals, the follow-up questions as buttons, and the field at the bottom.
- The earlier questions in one closed `details`, newest first.
- A proposal in words, with *No thanks* and a button that names the action (*Set the goal*, *Change the flag*).
- Without a model: one line, with a link to `/settings/ai` for an admin, and "ask an admin" for the others.

**Already in the engine:** `goals.set`, `flags.update` with `seen`, `AskTurn::take_proposal`, `apply`, the audit line `ask.apply`, `came_from` (the page the question is about).
**Missing:** `POST /p/{id}/ask/decline`; the proposal in words (measure name, unit, date, and for a flag the value now and the value proposed).
**Files touched:** `crates/ui/src/{ask,live_screens}.rs`, `crates/server/src/ask.rs` (new `ask/proposals.rs` for `apply`, `confirm`, `decline`), `crates/server/src/web.rs` (one route), `crates/server/tests/it/{ask,access/table}.rs`, `crates/ui/assets/app.css`, `scripts/e2e/screens.mjs` (add `/ask`).
**Acceptance:**
- **Only a person applies a change.** An answer that proposes one leaves the goals and the flags as they were. A viewer sees "An admin can apply it" and no button; their POST is refused. Tests in `it/ask.rs`.
- A flag changed since the proposal: refused with the words of D-351, the flag stays as it is, and the page offers to ask again. The existing test `a_proposal_on_a_flag_that_changed_since_is_refused` stays.
- When a goal on the same measure exists, the proposal names it: `goals.set` adds a goal and replaces none.
- *No thanks* removes one proposal, and leaves the others of the same question. Its token no longer works. A token of somebody else is refused. Tests.
- "Nothing changes until you click. The proposal ends in 30 minutes" stays on the card.
- Off: no field, no form, one line. The test `ask_off_is_one_empty_state_with_set_up_for_admins_only` follows the new text and keeps its checks.
- *Investigate deeply*, *Export*, *What is sent* (admins), *Forget this conversation* and the person-level permission (admins) can all be reached on a phone.
- The ⓘ text is right with the permission on and off. It never says that a replay can be read. Tokens used today and the 30 days of storage are in it.
- The page says that an answer can take up to two minutes. There is no script on it, beyond those of every page.
- At 390 px the field does not hide the last line of the answer, and keeps 16 px text.
- Common criteria.

### UI4-6.5 · Ask: the answer card, with its curve and its sources

Labels: `enhancement`, `accessibility`, `area:ui`
Depends on: UI4-6.3, UI4-6.4, UI4-0.6

Screens: Ask, AskPhone

**What changes:** the answer first; under it the curve when there is one, then "Where it comes from" with one line per fact (value, sentence, source and period), then the box with what the numbers do not prove.
**Already in the engine:** `facts`, `chart` and `limit` of UI4-6.2 and 6.3.
**Missing:** the drawing; the facts, the limit and the days of the curve in `export.md`.
**Files touched:** `crates/ui/src/ask.rs`, `crates/server/src/ask.rs` (`export`), `crates/ui/assets/app.css`.
**Acceptance:**
- Each fact with a link opens its page with the same environment and period.
- A fact from SQL shows its query in a closed `details`.
- The curve has a text alternative with its first and last value, and each day can be read without a script. Colour is blue: no goal, no verdict.
- An older turn without facts shows its list of evidence as today. Test.
- A sentence that holds HTML from the app is escaped. Test.
- With anonymous users, the note on the population is on the page.
- Common criteria.

### UI4-6.6 · Heatmap: people per element, clicks without effect, and how far by tenth

Labels: `enhancement`, `area:engine`
Depends on: UI4-0.3

Screens: Heatmap, HeatmapPhone

**What changes:** `pages.click_map` answers what the three views need.
- Per element: people, clicks, rage clicks, tag, and the middle position of its clicks.
- The people who viewed the page in the period.
- Clicks without effect: per element, people and sessions, with up to 3 example sessions, the days covered and the recordings read.
- The share of visits that reached each tenth of the page.

**Already in the engine:** `click_map`, `page_elements`, `Hotspot`, `pages` (visitors, scroll), the daily table `scroll_q` (10% steps, D-028), `frictions.list` with `path`, `kind=dead_click` and `environment`; `Group` with `users`, `sessions` and examples; `VIEWPORT_NOTE`.
**Missing:** people per element (`on_day` for the anonymous mode); the position and the tag; `dead` and `scroll` in `PageMap`; the period instead of `clause(30)`; the refusal over 30 days.
**Files touched:** `crates/engine/src/pages.rs`, new `crates/engine/src/pages/elements.rs`, `crates/engine/src/commands/pages.rs`, `crates/server/src/api/actions.rs` (`pages_list`, `pages_map`), `crates/server/src/openapi.rs`, `crates/agentkit/src/mcp_commands.rs`, `docs/kpis.md`, `docs/feature-names.md`.
**Acceptance:**
- One person who clicks the same element 10 times is one person and 10 clicks. Test.
- A dead click is joined to its element by its label. One that matches no clicked element is listed without a position, never dropped. Test.
- With no recording, `dead` says that nothing was recorded. It does not say 0. Test.
- When the frictions cannot be read, the clicks and the scroll still answer, and the part says so.
- Fields are only added: `cells`, `clicks`, `rage`, `median_scroll` keep their meaning.
- With anonymous users, people are those of an average day and the note is there. Extend `it/anonymous_mode.rs`.
- The shares by tenth never rise from one tenth to the next. Test.

### UI4-6.7 · Heatmap: three views on a sketch of the page

Labels: `enhancement`, `accessibility`, `area:ui`
Depends on: UI4-6.1, UI4-6.6, UI4-0.9, UI4-0.14, UI4-0.14

Screens: Heatmap, HeatmapPhone

**What changes:** a page picker and three views, one at a time: *Clicks*, *Without effect*, *How far*. On the left, the sketch in SVG. On the right, a title, one factual sentence, and the list of elements with a number and a bar. Two buttons: *Watch N sessions* and *See it on the real page*. On a phone, the sketch, then the list.
**Already in the engine:** UI4-6.6; the filters kept by `context_bar_kept`; `heatmap_overlay` and `recorded_page::visit`; `click_svg` and `heat-empty`.
**Missing:** the sketch, the view "Without effect", the page sent in two times (`streamed::page`, D-371), the player link for the example sessions.
**Files touched:** `crates/ui/src/heatmap.rs`, `crates/ui/src/manage.rs` (`click_svg`), `crates/server/src/web/heatmap.rs`, `crates/ui/src/behaviour_tests.rs`, `crates/server/tests/it/{pages,unread}.rs`, `crates/ui/assets/app.css`, `scripts/e2e/screens.mjs` (add `/heatmap`).
**Acceptance:**
- The views are links: `mode=clicks` (default), `mode=rage` (*Without effect*), `mode=scroll`. An address saved before still opens. Page, environment, role, release and period stay when the view or a filter changes. Keep the tests `a_heatmap_keeps_the_filters_and_names_its_environment` and `the_heatmap_is_a_behaviour_tab_current_on_its_page_and_has_an_empty_state`.
- Clicks without effect are dark, never red. Test: no error class in this view.
- "Without effect" always writes its days and its number of recordings, also when it differs from the period of the page. Without a recording it says how to get one.
- The page never says that the sketch is the real page. The ⓘ says that a box is where people clicked.
- *See it on the real page* appears only with a recorded visit. It opens the overlay with the same filters, and the overlay page keeps its own CSP. Without one, the sentence of today stays.
- *Watch N sessions* uses the example sessions, and is absent without any.
- A path typed by hand still works (`/heatmap?path=`), with the list of the most viewed pages as suggestions.
- The sketch has a text alternative that names its first elements. The list holds the same information.
- At 390 px, the sketch fits the width; its labels stay readable, or are left to the list.
- When the pages cannot be read, the page is an error and not the empty state (`a_heatmap_whose_pages_cannot_be_read_is_an_error` stays).
- Common criteria.

### UI4-6.8 · Feature flow: whole paths, and the way to a first success

Labels: `enhancement`, `area:engine`
Depends on: UI4-0.3

Screens: Flow, FlowPhone

**What changes:** `explore.flows` gives two more parts.
- `paths`: the most taken starts of sessions, 2 or 3 features long, with their sessions.
- `first_success`: over 90 days, the people who finished a feature for the first time, the features they went through the day before, and their most taken paths.

**Already in the engine:** `flows::fold` holds every session's path in memory; `journeys` has the rule of the day before the first success and keeps its result for an hour; the daily tables `session_feature_day` and `success_day`; the floor of 3 people (`accounts::MIN_USERS`).
**Missing:** the count of the starts; one path per person across success events; the count per feature; the period instead of `clause(30)`; a mark on a session cut at 5 steps, which reads *exit* today.
**Files touched:** `crates/engine/src/flows.rs`, new `crates/engine/src/first_success.rs`, `crates/engine/src/commands/explore.rs`, `crates/server/src/explore/flows.rs`, `crates/server/src/openapi.rs`, `crates/agentkit/src/mcp_commands.rs`, `docs/kpis.md`.
**Acceptance:**
- The sessions of a path "A, B, C" are never more than those of "A, B". Test.
- A session of 7 features does not count as stopped at the 5th. Test that fails on the code of today.
- A person with two first successes counts once in `reached`. Test.
- A feature or a path under 3 people is left out, and the answer says that some are.
- The closed days come from the daily tables. A test names the queries.
- `first_success` that cannot be read leaves the flow in the answer, and says so.
- With anonymous users, the unit is a person's day, with the note (D-322).
- `steps`, `links`, `sessions`, `succeeded` and `partial` keep their meaning.

### UI4-6.9 · Feature flow: a lighter drawing, a list on a phone

Labels: `enhancement`, `accessibility`, `area:ui`
Depends on: UI4-6.1, UI4-6.8, UI4-0.14

Screens: Flow, FlowPhone

**What changes:** three columns (*First*, *Then*, *And then*). A bar is blue where sessions go on and grey where they stop. Only the widest path is darker. No *exit* and no *success* box. One factual sentence above. Under 760 px, the list of paths takes the place of the drawing. Below, the card "The way to a first success".
**Already in the engine:** `Flow.links` for the drawing, UI4-6.8 for the rest.
**Missing:** the drawing in three columns, the list, the second card on every view.
**Files touched:** `crates/ui/src/flow.rs`, `crates/server/src/explore/flows.rs`, `crates/ui/src/behaviour_tests.rs`, `crates/ui/assets/app.css` (`.sankey*`). `journey_list` is also used by the feature page: do not change its output.
**Acceptance:**
- In each bar, blue + grey = the sessions of the node. In the third column, a session that has a 4th step is blue. Test.
- The drawing and the list are both in the HTML, and the stylesheet hides one from everybody, screen readers included: no reader hears the same numbers twice. No script.
- At 390 px there is no sideways scroll: `.sankey-scroll` and its 640 px minimum go.
- The table of the 5 steps stays, closed, with the ends of the sessions.
- *After the feature* and `?from=`, `?to=success` keep working, and stay when a filter changes (`feature_flow_keeps_its_view_when_a_filter_changes` stays).
- The note on a partial read stays on the page, not in the ⓘ.
- The second card says "90 days" beside its title, since the filter above does not change it. No path: the sentence of today.
- The shell keeps the filters while the page loads (D-371).
- Common criteria.

### UI4-6.10 · Handbook: the pages, goals and waiting decisions of each feature

Labels: `enhancement`, `area:engine`
Depends on: UI4-1.4

Screens: Handbook, HandbookPhone

**What changes:** each `Entry` gets its routes, its goals, the number of recommendations that wait on it, and the share of active people who use it and who finish it. `Handbook` gets the features without an owner.
**Already in the engine:** `build`, `Entry`, `HealthBrief`, `entry.routes` and `targets` of the map; the goals and the actions of the project; `FeatureUse.completed_users` (`lib.rs`), used by the board.
**Missing:** the fields `routes`, `goals`, `waiting`, `use`, `without_owner`, in the JSON and in the Markdown.
**Files touched:** `crates/engine/src/handbook.rs` (620 lines; new `handbook/facts.rs`), `crates/engine/src/handbook/tests.rs`, `crates/engine/src/commands/features.rs`, `crates/server/src/{handbook,openapi}.rs`, `crates/agentkit/src/mcp_commands.rs`, `docs/feature-names.md`.
**Acceptance:**
- Used by and finished equal those of Home for the same environment and period. A test calls both.
- A feature without a success event has no "finished" (not 0%).
- An owner written in the map that matches nobody is not "without an owner": the two are told apart. Test.
- Goals or actions that cannot be read: the field says so, the rest answers.
- The page and the Markdown come from the same `Handbook` (D-174). Test that each new field is in both.
- `handbook_that_fits` still keeps the features when the answer is too long for a tool.

### UI4-6.11 · Handbook: one line per feature that opens in place

Labels: `enhancement`, `accessibility`, `area:ui`
Depends on: UI4-6.10, UI4-0.7, UI4-0.9, UI4-0.14

Screens: Handbook, HandbookPhone

**What changes:** a card per area. A line has the name, the purpose, used by, finished and the owner. It opens on: the names users give it, pages, goals, releases, what waits, owner, then the other facts of today, and a button to the feature's page. The subtitle counts the features and names those without an owner. Header: *Copy for your agent*, *Print*, and *Markdown* under ⋯.
**Already in the engine:** UI4-6.10; `copy_button.rs` and `copy.js`; `handbook.md`.
**Missing:** the print style; the *Print* button in `copy.js`.
**Files touched:** `crates/ui/src/{handbook,copy_button}.rs`, `crates/ui/assets/{copy.js,app.css}`, `crates/server/tests/it/handbook.rs`.
**Acceptance:**
- A line opens without a script (`details`). `#f-<key>` stays the address of a feature. Every feature is closed at first.
- Nothing of today is lost: a test checks that health, finding, outcomes, stage, expected use, success event, targets, tickets, and why an owner is not routed are in the page.
- While the numbers are read in the background, the lines are there and say "Being read". A feature that could not be read says so.
- Up to 3 features without an owner are named, then counted. None: the subtitle has no such sentence.
- An email address is never shown (existing rule of `handbook::display`).
- *Copy for your agent* copies exactly the text of `handbook.md`, the population note included. The block is in the page and can be selected without a script.
- *Print* is `hidden` until the script shows it. Printed: every line open, no menu, no button, black on white, no feature cut between two pages when it fits on one.
- `copy.js` stays under 4 kB gzipped and all scripts under 20 kB (`the_scripts_stay_within_their_gzip_budget`).
- At 390 px a line is: name and purpose, then the two numbers; the owner is in the opened part.
- Without a map: the empty state of today.
- Common criteria.

### UI4-6.12 · Digest: a calendar week, four measures with their range

Labels: `enhancement`, `area:engine`, `needs-decision`
Depends on: UI4-1.1, UI4-2.9

Screens: Digest, DigestPhone

**What changes:** the digest covers one week, Monday to Sunday in UTC, against the week before. It gives the measures followed on Home (active people, sessions with errors, performance) and those with a goal, each with its value, the one before and the 95% range of its change. It adds the flags changed in the week (from the audit log) with their rollout now, the alerts still open, and a story of three sentences at most.
**Already in the engine:** `digest()`, `Digest`, `digest_week::add_week`, `ranges::change`, `mark_map_changes`, `release_lines`, `DecisionsWeek`, `commands::alerts::status_kept`, `PeopleDelta` for the anonymous mode.
**Missing:** a `week` input (its Monday); `measures`; `rollouts`; `alerts_open`; `so_far`; the short story; a new decision that amends the periods in `docs/kpis.md`. The findings, frictions, feedback and Web Vitals of a past week need their own bounds: today each reads "the last 7 days".
**Files touched:** `crates/engine/src/{digest,digest_week}.rs` (864 and 888 lines: new modules `digest/measures.rs`, `digest/story.rs`), `crates/server/src/{digest,openapi}.rs`, `crates/agentkit/src/mcp.rs`, `docs/{kpis,feature-names}.md`, `docs/decisions/`.
**Acceptance:**
- `?week=` takes a Monday, 12 weeks back at most. Another day, a week to come or an older one is refused with the reason.
- Without `week`: the last full week. For an app whose first event is in the current week: that week, with `so_far`. `weekly_digest_compares_this_week_with_last` keeps passing.
- A closed week gives the same measures on Monday and on Wednesday. Test.
- A share whose range holds zero is "no clear change". No threshold of ours (D-253). Test with a small and a large sample.
- A flag line never says a value before: none is stored. A flag changed from Ask counts too: its audit line is `ask.apply`, not `flag.save`. When the audit log cannot be read, the line is unread, not empty.
- What exists only now (decisions waiting, rollouts, state of the goals and of the alerts) is left out of a past week, and the answer says that it is not kept.
- The story never holds an adjective about the week. When a part could not be read, its sentence is missing and the part is named as unread.
- The fields of today stay in the JSON and the Markdown.
- With anonymous users, people are those of an average day, in the story too, with the note.
- The email of a Monday covers the week that ended the day before. Test in `it/digest_mail.rs`.

### UI4-6.13 · Digest: the page, and what a share link shows

Labels: `enhancement`, `accessibility`, `area:ui`
Depends on: UI4-6.1, UI4-6.12

Screens: Digest, DigestPhone

**What changes:** a week picker; the story; then four cards: *The numbers*, *To decide*, *What changed*, *What people said*. Every other part of today is in a closed "More of this week". The last analysis is said at the end of *To decide*.
**Already in the engine:** UI4-6.12; `digest_story.rs` (`findings`, `parts`); `Digest::for_share`; `render_shared`; `feedback.list`, which gives the texts only to a caller with `detail`.
**Missing:** the picker (a GET form or links), the cards, up to 2 quotes for an admin, the new fields in `for_share`.
**Files touched:** `crates/ui/src/{digest_page,digest_story}.rs`, `crates/server/src/web/digest.rs`, `crates/server/src/share.rs`, `crates/engine/src/digest_week.rs` (`for_share`), `crates/server/tests/it/{privacy,mood}.rs`, `crates/ui/assets/app.css`, `docs/privacy.md`.
**Acceptance:**
- **Share link:** no decision, no quote, no feedback, no account name, no page of the app (D-281), no title of a ticket (D-333), no alert and no flag name. No picker, no form, no script, no link to the project: its CSP forbids them. A test plants one of each and looks for it in the page.
- A share link shows the last full week, whatever is added to its address.
- **Quotes:** an admin sees 2 at most, with the feature's name. A viewer sees the counts and no text. Neither the API, nor the Markdown, nor the `Digest` type can hold one. Tests for the viewer and the API.
- *To decide* shows 2 decisions and a button with the total. None: "Nothing waits for you", with the last analysis, so that it never reads as "all is well" (D-212).
- A change is coloured only when it is clear; the number of people has a grey arrow. A word or an icon repeats the colour.
- A map pushed inside the two weeks keeps its note on the measures it touches (#1001).
- Each part that could not be read says so, alone (D-269).
- "More of this week" holds visitors, sessions, completed tasks, findings, missed targets, frictions, Web Vitals, accounts, mood, who came and who left, and goals. A test checks that each is in the page.
- At 390 px the value before goes under the value.
- Common criteria.

### UI4-6.14 · Digest: each person chooses to receive it

Labels: `enhancement`, `area:engine`, `area:ui`, `needs-decision`
Depends on: UI4-6.13, UI4-0.9

Screens: Digest, DigestPhone

**What changes:** a switch "Email me every Monday" on the Digest page, for the signed-in person and this project.
**Already in the engine:** the users and the projects they may open; `mail_settings`, `recipients`, `send_week` with its retries and its `got` list; `owners::receives`; `Host::digest_to`.
**Missing:** commands `digest.subscribe` and `digest.unsubscribe`, for the caller only; the list stored per project; `POST /p/{id}/digest/email`; the same through the API, the CLI and MCP for a token that belongs to a person (rule 10); one email per set of projects in `send_week`; a new decision.
**Files touched:** new `crates/engine/src/commands/digest.rs`, `crates/server/src/{digest,web,openapi}.rs`, `crates/server/src/web/digest.rs`, `crates/ui/src/digest_page.rs`, `crates/agentkit/src/{mcp_commands,mcp_parity}.rs`, `apps/openlens-cli/src/`, `crates/server/tests/it/{digest_mail,access/table}.rs`, `docs/{privacy,deploy/README}.md`, `docs/decisions/`.
**Acceptance:**
- A person can subscribe only themselves. A viewer can, for a project they may open. The admin token, which is nobody, is refused with the reason.
- The right to open the project is checked when the email is sent. Somebody disabled, removed, or taken off the project gets nothing. Tests for each.
- A person gets one email, with a section per project they chose. Somebody who is also in `OPENLENS_DIGEST_TO` gets one email, not two. Test.
- For an address of `OPENLENS_DIGEST_TO`, the switch is replaced by "Sent to you by the server's settings".
- Without `OPENLENS_SMTP_URL`, there is no switch. An admin reads what to set, the others read nothing. With SMTP and no `OPENLENS_DIGEST_TO`, the email still goes to those who asked for it, from `OPENLENS_DIGEST_FROM`; without a sender, the page says what is missing.
- A failure for one person is tried again for that person only (existing rule). Test.
- The preference goes with the user and with the project when they are deleted. An audit line says who changed what, without the address.
- *Your features* (D-206) still opens the copy of an owner. The handbook's `owner_news` counts the people who subscribed. Test.
- The switch is a button in a form, with its state in words. It works without a script.

### UI4-6.15 · Digest: the email looks like the page

Labels: `enhancement`, `area:ui`
Depends on: UI4-6.13, UI4-6.14

Screens: Digest, DigestPhone (the email itself is not drawn: same content, one column)

**What changes:** the Monday email gets an HTML part, beside the plain text: story, numbers, to decide, what changed, what people said (counts), with links to each page.
**Already in the engine:** `letter`, `copies`, `digests_markdown`, `send_mail`; `lettre` with the `builder` feature, which can hold a text and an HTML part.
**Missing:** the template; `send_mail` with an optional HTML part; the subject with the week.
**Files touched:** new `crates/ui/src/digest_email.rs`, `crates/server/src/digest.rs`, `crates/engine/src/owners.rs`, `crates/server/tests/it/digest_mail.rs`, `docs/deploy/README.md`.
**Limits of an email:** many readers drop `<style>`, SVG, CSS variables, grid and flex. So: one table of 600 px at most, inline styles, plain colours, no SVG, no image, no script, no form. Inline styles are allowed in this file only.
**Acceptance:**
- `multipart/alternative`: the text part first, the whole Markdown of today, then the HTML. A sign-in or alert email stays plain text. Test on the received message.
- No address outside the public URL of the server: no remote image, no tracking pixel, no font. Test: every `href` starts with it.
- Texts of the app (features, releases, decisions) are escaped and are never a link. Test with `<b>` and an address in a name.
- No quote, no email address of a team member, no author of a finding. It says how many texts there are, with a link that asks to sign in.
- Colour is never alone: "+", "−" or "No clear change" is written. Text is readable on a light and on a dark background, also when the reader's mail program changes the colours.
- Readable at 390 px without a zoom: one column, links with 44 px of height.
- Several projects: one section each, in the order of the portfolio, and a project that could not be computed is named.
- Without `OPENLENS_PUBLIC_URL`, the links use the same fallback as today.
- The last line says why the person gets it, and links to the page where they turn it off.
- The CSP and the "no inline style" checks of the pages are unchanged: a test makes sure that the template is not used by a page.
