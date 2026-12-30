# OpenLens UI v4: four measures, one list, and what to decide

UI v4 ships with OpenLens 0.21. It keeps the look of [v3](../ui-v3/README.md) and changes what a page says: Home shows four measures against their goals, the agent's advice sits one line away, and every list reads the same way.

- **Mockups:** the canvas "OpenLens UI v4", https://claude.ai/artifact/5CQMTnqP26oeCAzJvMrX4Y (private to the owner). Every number, name and date in it is invented.
- **Tickets:** [TICKETS.md](TICKETS.md). Tracking issue: #1294. Base branch: `release/0.21-next`.
- **Gaps with the code, and every decision taken:** [GAPS.md](GAPS.md).

## 1. Principles

When two of them pull apart, the one higher up wins.

1. **A number earns its place by the decision it changes.** If nobody would act differently, it moves to a detail page or goes.
2. **OpenLens measures, the agent analyses.** A screen states facts. Reasons, verdicts and advice belong to the agent, one line away.
3. **Colour answers one question: how is it against the goal?** An icon repeats it. Without a goal, a measure stays blue.
4. **Say so when it is too close to call.** A result counts once its 95% range leaves out the goal, or leaves out zero for a change. No threshold of our own.
5. **Read a line from left to right:** name, number, shape, change. When nothing clearly changed, nothing is added.
6. **One shape for one idea.** Two measures on one line never share a shape.
7. **Detail comes on demand.** An explanation goes behind an ⓘ. On the screen stay a state, a date, and what someone must know before an action.
8. **Use the words people already know:** Churn, Performance, Finished.
9. **Fast is part of the design.** Charts draw closed days, computed once and kept. Only "so far today" is live. No script is needed to read them.

| Colour | Light | Dark | Means |
|---|---|---|---|
| Blue | `#5b4ef0` | `#8f84ff` | no goal, and how many use a feature |
| Green | `#14804a` | `#34c38f` | better than the goal; in the feature list, gained |
| Orange | `#c46200` | `#f2a044` | too close to call |
| Red | `#cf2e48` | `#ff6f8b` | worse than the goal; an error that happened; an action that cannot be undone |
| Magenta | `#b8399f` | `#e27acb` | lost, or used less |
| Dark grey | `#46444f` | `#cfcdd8` | the ring: how many finish |

Text in one of these colours uses its `-text` token (`--better-text`): in light mode it is a little darker, to stay at 4.5:1 on its own tint.

## 2. Common criteria

1. Desktop at 1,280 px and phone at 390 px. No sideways scroll of the page at 390 px. Targets of 44 px on a phone. Text fields at 16 px on a phone.
2. Light, dark and "follow the system". Text at 4.5:1, icons, lines and fills at 3:1. No information by colour alone.
3. Works without JavaScript: read, move, filter, send every form. A script only improves.
4. CSP unchanged: no inline script, no `style` attribute, no inline handler. Sizes that come from data are SVG attributes or existing classes.
5. axe: 0 violations, light and dark, desktop and phone. Keyboard reaches everything, focus is visible, Escape closes what opened.
6. A script is under 4 kB gzip, all scripts under 20 kB (D-164), listed in `SCRIPTS` (`script_rule_tests.rs`). The stylesheet stays under the 34 kB of `css_budget_tests` (D-377): remove the rules that the change replaces.
7. No number, name or date from a mockup in the code. No threshold of ours, no verdict on screen (D-200, D-253).
8. A part that cannot be read says so in its place, and the rest of the page stays (D-269).
9. Every number of people keeps the population note and wording (D-322, D-323): an average per day over several days when some people are anonymous; churn, back and left count only people measured in detail.
10. Home reads daily tables only. `ALLOWED` in `crates/engine/tests/it/board_reads.rs` never gains a line.
11. Motion only inside the reduced-motion rule (`motion_tests.rs`). Files stay under 1,000 lines.
12. Every action is an engine command, so it is in the API, the CLI and MCP.
13. Tests guard behaviour (rules 25 to 27): they assert relations, not numbers; a bug fix adds its test.

## 3. Screens, routes and files

### Lots 0 and 1: base and Home

| Screen | Route | Files today |
|---|---|---|
| Principles | none (rules for all pages) | `crates/ui/assets/css/` (put together by `crates/ui/src/css.rs`), `crates/ui/src/icons.rs`, `docs/design/` |
| HomeA3 (shell: menu, header) | every page | `crates/ui/src/shell.rs` (`NAV`, `section_tabs`, `Crumbs`, `user_menu`, `drawer`, `page`), `components.rs` (`context_bar_kept`), `page_parts.rs` (`page_header`) |
| Rail | every page, `/nav/collapsed`, `/nav/expanded` | `shell.rs`, `app.css`; cookie, works without a script (#897) |
| Palette | `#palette` in every page; full page `/p/{id}/go` | `crates/ui/src/goto.rs` (`places`, `palette`, `goto_results`), `crates/ui/assets/palette.js`, `crates/server/src/web/goto.rs`, engine command `Lookup` |
| NavPhone | every page | `shell.rs` (`drawer`, popover `#nav-drawer`) |
| HomeA3, HomeA3Perf, HomeChurn, HomeErrors, HomeDark | `/p/{id}` | ui `board/` (`mod.rs`, `tiles.rs`, `charts.rs`, `features.rs`, `now.rs`, `since.rs`, `seen.rs`, `findings.rs`, `friction.rs`, `in_flight.rs`, `lifecycle.rs`, `visitors.rs`, `agent_visitors.rs`); server `web/board_view.rs`, `board_query.rs`, `boards.rs`, `closed_days.rs`; engine `board.rs`, `board_window.rs`, `board_curves.rs`, `board_backend.rs`, `board_kept.rs`, `long.rs`, `commands/board.rs`, `churn/line.rs`, `use_shape.rs` |
| HomeFirstDays | `/p/{id}` with less than two periods of data | same, plus `board::few_people` |
| HomeMissing | `/p/{id}` with a part that cannot be read, or without a feature map | same, `board::unread_note`, `BoardBlock`, `UnreadReason` |
| HomePhone, HomePhoneInfo | `/p/{id}` at 390 px | same; `components.rs` (`filter_sheet`) |
| Shared Home (no mockup) | `/s/{token}` | server `share.rs`, ui `render_shared` |

### Lot 2: Next actions and Goals

| Screen | Route | Files (ui / server / engine) |
|---|---|---|
| NextActions, NextPhone | GET `/p/{project}/actions` (exists) | `ui/src/next_actions.rs` / `server/src/next_actions.rs` / `engine/src/commands/actions.rs`, `actions/inbox.rs` |
| NextDetail, NextDetailPhone | same page, card opened in place | same, plus `actions/propose.rs` |
| NextSwipe | same page, new script `cards.js` | `ui/src/next_actions.rs`, script folder of `ui` |
| NextWhy | same page, panel of the Dismiss button; POST `/p/{project}/actions/{action}/dismiss` (exists) | same |
| Undo bar | POST `/p/{project}/actions/{action}/undo` (**new**) | `server/src/next_actions.rs`, `engine/src/commands/actions/undo.rs` (new) |
| NextHistory, NextHistoryPhone | GET `/p/{project}/actions/history` (**new**) | new `ui/src/next_history.rs`, `server/src/next_history.rs`, `engine/src/commands/actions/history.rs` |
| Page of one recommendation (not drawn, asked by note na4) | GET `/p/{project}/actions/{action}` (**new**) | new `ui/src/next_action_page.rs`, `server/src/next_action_page.rs` |
| Goals, GoalsPhone | GET `/p/{project}/goals` (exists) | `ui/src/goals.rs` / `server/src/goals.rs` / `engine/src/goals.rs`, `commands/goals.rs` |
| GoalsSet | dialog on the Goals page; POST `/p/{project}/goals` (exists) | same, new script `goal.js` |
| Standing orders | move to GET `/p/{project}/rules` | `ui/src/orders.rs`, `ui/src/rules_page.rs` / `server/src/orders.rs`, `alert_rules_page.rs` / `engine/src/commands/orders.rs` |
| Tickets (page that goes away) | GET `/p/{project}/tickets` becomes a redirect | `ui/src/settings.rs` (`tickets`), `server/src/tickets.rs` |

### Lot 3, first half: people and money

| Screen (desktop, phone) | Route today | Interface | Server | Engine |
|---|---|---|---|---|
| Errors, ErrorsPhone | `/p/{project}/errors` | `crates/ui/src/manage.rs` (`errors`, `failed_requests`, `reach_split`, `server_routes`), `dependencies_table.rs` | `crates/server/src/web.rs` (`errors_page`, `errors_content`), `api.rs` (`errors`) | `crates/engine/src/errors.rs` (`error_groups_of`, `failed_requests`) |
| Churn, ChurnPhone | `/p/{project}/churn`, `/churn/audience`, `/churn/{file}` | `crates/ui/src/people/churn.rs` | `crates/server/src/explore.rs` (`churn`), `explore/quiet.rs` | `churn.rs`, `churn/people.rs`, `churn/line.rs`, command `explore.churn` |
| Audience, AudiencePhone | `/p/{project}/audience` | `people/mod.rs` (`audience`), `people/accounts.rs`, `people/teams.rs` | `explore.rs` (`audience`), `accounts.rs` | `people.rs` (`audience`), `accounts.rs`, `teams.rs`, `use_shape.rs`, commands `explore.audience`, `accounts.list`, `use.shape` |
| Retention, RetentionPhone | `/p/{project}/retention` | `people/retention.rs`, `people/usage.rs` | `explore.rs` (`retention`) | `spans.rs`, `weeks.rs`, `churn/stay.rs`, `rhythm.rs`, `use_shape.rs` |
| Acquisition, AcquisitionPhone | `/p/{project}/acquisition?by=&touch=` | `people/mod.rs` (`acquisition`) | `explore.rs` (`acquisition`) | `acquisition.rs`, command `explore.acquisition`; `lifecycle.rs`, command `explore.lifecycle` |
| Revenue, RevenuePhone | `/p/{project}/revenue` | `people/mod.rs` (`revenue`), `people/recurring.rs` | `explore.rs` (`revenue`), `boards.rs` (`with_revenue`), `subscriptions.rs` | `revenue.rs`, `recurring.rs`, command `subscriptions.report` |

##### What each page reads, and how slow it is

Times come from `docs/benchmarks.md`. "Not measured apart" means that the file gives no time for the page alone.

| Page | Reads | Time known | In v4 |
|---|---|---|---|
| Errors | Events of 30 days: `$error` three times, `$request_failed`, routes, dependencies. Streamed | 6.5 s at most at 4 M events | Curve from `session_day`; the groups stay on `$error` events; streamed |
| Churn | Events of 90 days, several scans in one report. **Not streamed** | 7.5 and 10.5 s at 4 M. The peak memory of the run was 1,052 MB, over the promise, and the file names this page | Curve, weeks and quiet people from `person_day`; the comparisons once a day |
| Audience | `$pageview` events of 30 days, seven queries; accounts from events of 60 days. Streamed | 6.5 s at most at 4 M | Charts and list from `person_day`; the rest on two pages of its own |
| Retention | Two scans of `person_day`, shared for a minute (D-328). Streamed | 1.3 s at 17 M and 5.2 s at 68 M (0.20) | Unchanged |
| Acquisition | Events of 90 days, one query. Not streamed | 6.5 s at most at 4 M | Same read, streamed |
| Revenue | Kept with the board (D-266), and `meta.db` | 6.5 s at most at 4 M | Unchanged, plus the active people of the accounts |

### Lot 3, second half: product and operations

| Screen | Route | UI | Server | Engine |
|---|---|---|---|---|
| Features, FeaturesPhone | `GET /p/{project}/features` | `crates/ui/src/features.rs` (`feature_map`) | `features.rs` (`page`, `edit`) | `maphealth.rs`, `subtraction.rs`, `board.rs` (`FeatureUse`), `board_curves.rs` |
| Map (behind a button, not drawn) | new: `/p/{project}/map` | same | same | same |
| Feature, FeaturePhone | `GET /p/{project}/features/{file}` (`?tab=`) | `feature_page.rs`, `feature_health.rs`, `struggle.rs` | `features.rs` (`feature_or_download`) | `feature_health/`, `feature_paths.rs`, `commands/features.rs` (`features.health`) |
| Releases, ReleasesPhone | `GET /p/{project}/releases` | `releases.rs`, `release_verdict.rs`, `release_impact.rs`, `release_notes.rs`, `release_runtime.rs`, `delivery.rs` | `releases.rs` | `commands/releases.rs` (`releases.list`, `releases.report`), `verdict.rs`, `verdict_read.rs`, `releases.rs` |
| Live, LivePhone | `GET /p/{project}/live` | `live.rs` | `explore.rs` (`live`) | `explore.rs` (`live`, struct `Live`), command `explore.live` |
| Uptime, UptimePhone | `GET /p/{project}/uptime` | `audience.rs` (`uptime`), `uptime_views.rs`, `slo.rs`, `live_screens.rs`, `maintenance.rs`, `announcements.rs`, `check_ins.rs` | `settings.rs` (`uptime`), `slo.rs`, `announcements.rs`, `maintenance.rs`, `check_ins.rs` | `commands/uptime.rs`, `commands/alerts.rs` (`alerts.uptime`), `slo.rs`, `slo/views.rs` |
| AlertRules, AlertRulesPhone | `GET /p/{project}/rules` | `rules_page.rs`, `orders.rs` | `alert_rules_page.rs`, `orders.rs` | `commands/rules.rs`, `rules/`, `commands/orders.rs` |
| AlertRuleNew, AlertRuleNewPhone | `GET /p/{project}/rules/edit` | `rules_page.rs` (`rule_form`) | `alert_rules_page.rs` (`edit`, `save`) | `rules.replay`, `rules/replay.rs` |
| Timeline, TimelinePhone | `GET /p/{project}/timeline` | `goals.rs` (`timeline`), `live_screens.rs` (`timeline_table`) | `timeline.rs` (`collect`) | none: the list is built in the server |
| Replay, ReplayPhone | `GET /p/{project}/replays/{session}` | `replay_story.rs`, `manage.rs` (`player`) | `web/replays.rs` | `commands/replays.rs` (`replays.digest`), `session_digest/` |

UI paths are under `crates/ui/src/`, server under `crates/server/src/`, engine under `crates/engine/src/`.

### Lot 4: lists

Paths are under `crates/`. Every route starts with `/p/{project}`.

| Screen | Route | UI | Server | Engine |
|---|---|---|---|---|
| Routes | `/routes` | `ui/src/routes_page.rs::routes_page` | `server/src/routes_api.rs::page` | `engine/src/commands/routes.rs::List` (`routes.list`), `engine/src/routes.rs` |
| Replays | `/replays` | `ui/src/manage.rs::replays`, `ui/src/replay_story.rs` | `server/src/web/replays.rs::replays_page`; API `server/src/replay.rs::list` | no list command. `engine/src/commands/replays.rs` (`tallies`, `replays.digest`), `engine/src/commands/frictions.rs`, `replay/` (`list_view`) |
| Pages | `/pages` | `ui/src/manage.rs::pages` | `server/src/web.rs::pages_page` | `engine/src/commands/pages.rs` (`pages.list`), `engine/src/pages.rs::pages` |
| Forms | `/forms` | `ui/src/goals.rs::forms` | `server/src/explore.rs::forms` | `engine/src/forms.rs` (`explore.forms`) |
| Flags | `/flags` | `ui/src/manage.rs::flags` | `server/src/flags.rs::page`, `page_update` | `engine/src/commands/flags.rs` (`flags.list`, `flags.update`), `engine/src/insights/flags.rs::flag_cohorts` |
| Surveys | `/surveys` | `ui/src/team.rs::surveys` | `server/src/surveys.rs::page`, `page_update` | no list command. `engine/src/pages.rs::survey_results` |
| Feedback, FeedbackPlain | `/feedback` | `ui/src/feedback_page.rs` | `server/src/feedback.rs::page` | `engine/src/commands/feedback.rs` (`feedback.list`), `engine/src/feedback.rs`, `engine/src/feedback_themes.rs` |
| Events | `/events` | `ui/src/events.rs::events`, `declared_card`; `ui/src/tables.rs::event_table` | `server/src/web/events_page.rs::events` | `engine/src/events.rs::event_list`, `tracking::declared_events` |
| Person | `/people/{who}` | `ui/src/explore.rs::person`, `ui/src/person_story.rs` | `server/src/explore.rs::person` | `explore.person`, `engine/src/person_story.rs`, `engine/src/person_days.rs` |

### Lot 5: settings and administration

Each screen has a `…Phone` version with the same content.

| Screen | Route | UI | Server | Engine, meta |
|---|---|---|---|---|
| Settings (General) | `GET/POST /p/{project}/settings` | `ui/src/project_settings.rs` `general` | `server/src/settings.rs` `page`, `save`; `icon.rs` | none: `save` writes the store directly |
| SettingsInstall | `/p/{project}/settings/install`, `POST …/settings/rotate-key` | `project_settings.rs` `install` | `settings.rs` `tab_page`, `rotate` | `reads.rs` `day_counts` |
| SettingsAlerts | `/p/{project}/settings/alerts`, `…/alerts/test`, `…/alerts/channels…` | `project_settings.rs` `alerts`; `alert_channels.rs`; `alert_routing.rs` | `settings.rs` `alerts`, `alerts_test`; `alert_channels.rs`; `alerts.rs`; `alert_send.rs` | `commands/alerts.rs`, `commands/alert_channels.rs` |
| SettingsSharing | `/p/{project}/settings/sharing`, `…/settings/share`, `…/share/{lid}/revoke`, `…/settings/status-page` | `project_settings.rs` `sharing`; `status_page.rs` `status_page_card` | `share.rs`; `status_page.rs` | `commands/status_page.rs`; `meta/src/collab.rs` |
| SettingsEnv | `GET/POST /p/{project}/settings/environments` | `environments.rs` | `settings/environments_form.rs`; `environments.rs`; `allowlist.rs` | `environments/{list,relabel,allow}.rs` |
| SettingsData | `/p/{project}/settings/data`, `/p/{project}/export`, `/p/{project}/settings/delete` | `project_settings.rs` `data` | `settings.rs` `export`, `delete`; `privacy.rs`; `purge.rs` | `meta/src/projects.rs` `delete_project` |
| Team, TeamInvite | `GET/POST /users`, `/users/{id}`, `/users/{id}/{action}` | `team.rs` `users`, `user_edit` | `users.rs` | `meta/src/users.rs` |
| AdminTokens | `/settings/tokens`, `…/{id}/revoke`, `…/{id}/owner`, `/settings/sessions/revoke` | `settings.rs` `tokens` | `tokens.rs` | `commands/tokens.rs` |
| AdminAI | `GET/POST /settings/ai` | `settings.rs` `ai_settings` | `ask/settings.rs`; `feedback_themes.rs` | `feedback_themes.rs`; `commands/ask.rs` `person_level` |
| AdminAlerts | `/settings/alerts`, `/settings/alerts/channels…` | `alert_channels.rs` `alert_channels_page` | `alert_channels.rs` | `commands/alert_channels.rs` |
| AdminStatus | `GET/POST /settings/status-page` | `instance_status.rs` `instance_status_settings` | `instance_status_page.rs` | `commands/instance_status_page.rs` |
| Admin (Storage) | `/settings/storage`, `…/s3`, `…/cold`, `…/backups`, `…/backups/run`, `…/backups/latest.tar.gz`, `…/leftovers/{project}`, `…/bring-back` | `settings.rs` `storage`; `capacity.rs`; `s3_holdings.rs` | `storage.rs`; `backups.rs`; `s3_asked.rs`; `cold.rs` | `capacity.rs`; `commands/{capacity,storage}.rs`; `meta/src/self_usage.rs` |
| AdminAudit | `GET /audit`, `GET /api/audit` | `goals.rs` `audit` | `privacy.rs` `audit`, `actor`, `audit_page`, `api_audit` | `meta/src/collab.rs` `audit`, `audit_log` |
| AdminAbout | `/settings/about` | `team.rs` `about` | `web/appearance.rs`; `update.rs` | none |

Paths in the table start at `crates/ui/src`, `crates/server/src`, `crates/engine/src` and `crates/meta/src`.
The tabs and their order already match the mockups (`shell.rs`: `NAV` and `INSTANCE_TABS`).

##### Who may see what today

| Page | Read | Change |
|---|---|---|
| Project settings, all tabs | anyone who may open the project (`access::Signed`); Data shows a sentence to non-admins | admin of the project (`access::ProjectWrite`), except Environments: admin or App maintainer (`access::ProjectWire`) |
| Export, SQL, a person's export and erasure | admin of the project | admin of the project |
| Administration, all tabs | admin of **every** project (`access::Admin`) | the same |

### Lot 6: Ask, Heatmap, Feature flow, Handbook, Digest

| Screen | Route | UI | Server | Engine |
|---|---|---|---|---|
| Ask, AskPhone | `/p/{id}/ask` (GET, POST), `/ask/confirm`, `/ask/clear`, `/ask/privacy`, `/ask/sent`, `/ask/export.md` | `ask.rs`, `live_screens.rs` (`ask_off`) | `ask.rs`, `ask/{findings,fit,goals,kpi,map_brief,screen,settings,tsv,usage}.rs`, `llm.rs` | `commands/ask.rs` (`ask.*`), `commands/flags.rs`, `commands/goals.rs` |
| Heatmap, HeatmapPhone | `/p/{id}/heatmap`, `/heatmap.json`, `/heatmap/overlay` | `team.rs` (`heatmap`, `heatmap_overlay`), `manage.rs` (`heatmap_href`) | `web/heatmap.rs` | `pages.rs`, `commands/pages.rs` (`pages.list`, `pages.click_map`), `recorded_page.rs`, `commands/frictions.rs` |
| Flow, FlowPhone | `/p/{id}/flows` | `audience.rs` (`flows`, `paths_to_success`, `journey_list`) | `explore.rs` (`flows`, `api_flows`) | `flows.rs`, `commands/explore.rs` (`explore.flows`), `board_detail.rs` (`paths_to_success`), `insights.rs` (`journeys`) |
| Handbook, HandbookPhone | `/p/{id}/handbook`, `/handbook.md` | `handbook.rs` | `handbook.rs` | `handbook.rs`, `commands/features.rs` (`features.handbook`) |
| Digest, DigestPhone | `/p/{id}/digest`, `/s/{token}` when shared, the Monday email | `team.rs` (`digest`), `digest_story.rs` | `digest.rs`, `web.rs` (`digest_page`), `share.rs` | `digest.rs`, `digest_week.rs`, `owners.rs` |

What 0.21 already changed: the heatmap and its overlay have the filters of the page they are opened from (`context_bar_kept`, `heatmap_overlay_href`); a question can propose several changes (`AskTurn::more_pending`); a flag proposal carries the `mark` it was made on (D-351); the limit of 5 people counts daily ids by the day (D-369); Feature flow has its filter bar in the shell (D-371).

## 4. Decisions for the owner to confirm

They were taken so that the work could start. Each one changes stored data, a public name, a privacy rule, or what a page offers. The entries in `docs/decisions/` come with the tickets.

- *Lots 0 and 1.* **[owner] The default period is the last 28 whole days, ending yesterday, in the reader's time zone (D-373, replaces D-161).** The mockup reads "1 to 28 December. 41 people so far today". Four full weeks compare the same weekdays, and closed days can be kept. This changes the default answer of `GET /api/projects/{id}/board`, and so of the MCP tools that read the board.
- *Lots 0 and 1.* **[owner] Two blocks that no mockup draws stay reachable:** "Since your visit" moves to Timeline, "Sessions by agents" to Audience. Removing them would lose a feature nobody decided to drop.
- *Lots 0 and 1.* **[owner] Performance is stored as nullable columns of `session_day` (D-374).** Home may not read raw events, and a new table would cost one more file per day. Values only (milliseconds and shift), no address, no text. The good limits are applied when reading, so a change of the public limits needs no new storage.
- *Lots 0 and 1.* **[owner] New goal measures `churn`, `performance` and `active_people` are public names.** They belong to lot 2, with the Goals page. Until then the tiles without a goal stay blue. UI4-1.1 and UI4-1.2 give them their numbers.
- *Lots 0 and 1.* **[owner] The page is called Home; public names do not change.** The route `/p/{id}`, the API path and command `board`, the MCP tools and the keys in JSON stay. "Focus board" typed in the palette still finds Home.
- *Lots 0 and 1.* **[owner] Home stops computing what it no longer shows, the API keeps it.** The blocks move from the first part of the board to `Detail` (D-263), read on demand. A caller of the API that asks for the whole board still gets every key.
- *Lot 2.* Decision taken: undo is a new command `actions.undo`, for people on the dashboard only, because `approve` and `dismiss` have no API route and no MCP tool on purpose (D-114). An agent must not undo a person's decision. **[owner]** (new command)
- *Lot 2.* Decision taken: undo puts the action back exactly as it was before, and the journal gets one more line `undone`; the old line stays. This keeps D-235 ("a line is never changed"). `learnings.list` no longer counts the undone decision as tried or dismissed. **[owner]** (data)
- *Lot 2.* Decision taken: the agent's prediction stays after an undo, because it came with the proposal. A person's own prediction stored by the same approval is removed, because that approval no longer exists. This is a small exception to D-235. **[owner]** (data)
- *Lot 2.* Decision taken: a proposal gets optional `title`, `work`, and an expected `metric`, `value` and `by`. Without them the card shows what it shows today. **[owner]** (API and MCP fields)
- *Lot 2.* Decision taken: "n of m were right" replaces the Brier score on screen. It counts the agent's judged predictions whose recorded conclusion matches the direction. `brier` stays in the API and MCP, and `right` is added. **[owner]** (API field)
- *Lot 2.* Decision taken: the "now" value of History is computed once a day and stored, never when the page opens. **[owner]** (new stored data, numbers only, no person)
- *Lot 2.* Decision taken: the Tickets page goes away and its address redirects to History. The commands, API, CLI and MCP tools stay. **[owner]** (removes a page)
- *Lot 2.* Decision taken: a proposal can say `retire: true`, so that approving "Remove X?" leads to a real `retire` ticket. Today that link is lost. **[owner]** (API and MCP field)
- *Lot 2.* Decision taken: the new KPIs are named `churn` and `performance`. Both are absent, with the reason, when they cannot be measured. **[owner]** (public names)
- *Lot 2.* Decision taken: changing a goal is a new command `goals.change` that keeps the id, because objectives and guardrails refer to it. **[owner]** (API and MCP)
- *Lot 2.* Decision taken: a goal past its date keeps the value of its last day and moves to "Past goals". It no longer counts toward the 50 goals. A missed one stays a next action until a person decides. **[owner]** (data)
- *Lot 3, first half.* **[owner] The account of a person is written only when it has 3 known users or more** (`accounts::MIN_USERS`). The line says "small account" otherwise, and a search for that account finds nothing by its account. Today no list of people shows an account. An account of one person is that person.
- *Lot 3, first half.* **[owner] A new command `people.list`, with its API route, CLI command and MCP tool.** The mockup needs a list with a search. It gives ids, so it follows the rules of `explore.churn`: reader access, never on a share link, only people measured in detail (`is_followed`).
- *Lot 3, first half.* **[owner] The comparisons of Churn are counted once a day, with the closed days, and kept in memory until the next day is closed.** D-266 keeps a result one hour at most, so this needs a decision that amends it. Nothing goes to the disk: the store is emptied by an erasure (`Kept::forget`). After a restart they are counted again in the background.
- *Lot 3, first half.* **[owner] Acquisition gets a new grouping `page` and new fields in its answer.** Both are additions. `source` and `referrer` keep their address, without a tab.
- *Lot 3, first half.* **[owner] The Revenue tab leaves the menu until the app has sent a payment.** The page keeps its address, and *Go to…* still finds it, since it explains how to send one. This stores one date per project.
- *Lot 3, second half.* **[owner] A release says "better" and "worse", only where the 95% range of the change leaves out zero.** It amends D-210 with the rule D-253 already gives the board. The direction comes from `kpi_info`, a definition (D-212). No word on the release as a whole, no order by importance. The finding stays the only conclusion.
- *Lot 3, second half.* **[owner] The page Features is no longer the map.** The map moves to `/p/{project}/map`, open to the same people as today; only admins edit. Old addresses with `?v=` and `?done=` redirect. `/features/map` is not used, because a feature may have the key `map`.
- *Lot 3, second half.* **[owner] The deploy hook moves to Project settings, Install.** Delivery, notes and *Read first* stay on Releases, folded.
- *Lot 3, second half.* **[owner] Standing orders move from Next actions to Alert rules.** Same rights: an admin of every project, signed in (D-234). The API address does not change.
- *Lot 3, second half.* **[owner] New public names in the API and MCP, added only:** the command `features.trend`; `days` on `features.subtraction`; `higher_is_better`, `clear` and the counts on a release report; `changes` on `releases.list`; `minutes`, `today`, `error_sessions_30m`, `errors_by_feature` on Live; `told` on an incident; `gauge` on a rule; `points` on a replay; `what`, `ends`, `open`, `link` on the timeline; `features`, `reached` on a similar session. No existing name or meaning changes.
- *Lot 4.* **[owner] Survey texts appear in `feedback.list` with a new source, `survey`.** Because the mockup gives texts one place. API and MCP readers see a new value.
- *Lot 4.* **[owner] New commands `replays.list`, `surveys.list`, `flags.effects`, `events.summary`.** Because of rule 10. The present API addresses keep their answers.
- *Lot 4.* **[owner] The date of a flag's last change of state is stored.** Because nothing keeps it today. The dates start with the version that ships it: for older flags the page says nothing.
- *Lot 4.* **[owner] "Rage clicks" leaves the main line of Pages** and stays in the opened line. Because the mockup replaces it with clicks without effect.
- *Lot 4.* **[owner] The rollout is no longer edited in the flags list**, only on the flag's page. The On/Off switch stays.
- *Lot 4.* **[owner] The order and least active time filters leave the Replays page.** `?sort=` and `?active=` keep working, and also stay in the API.
- *Lot 5.* **[owner] No time zone line.** General does not show it. Quiet hours stay in UTC, and the page adds the same hours in the reader's zone. Because: D-137 removed the project's zone; the mockup is older.
- *Lot 5.* **[owner] No icon upload.** The line says where the icon comes from. *Change* becomes *Fetch again*. Because: an upload is a new input to protect, for little value.
- *Lot 5.* **[owner] *Left* is edited from General.** It saves a new version of the feature map with one value changed. The form says that the file in the repository must say the same, or the next push puts the old value back. Because: it is the drawn control and the map stays the only place of the value.
- *Lot 5.* **[owner] No *Copy the link* on an existing link.** The link is shown once, on the Sharing tab itself, with a *Copy* button. Because: keeping it readable would let a copy of the database open every shared page.
- *Lot 5.* **[owner] A link gets an optional note** ("For the board"), 80 characters at most. New column in `share_links`.
- *Lot 5.* **[owner] *Erase the collected data* is built** as a command with a typed confirmation. It exists for admins and through the API and CLI, not through MCP. Because: like deleting a project, no agent should decide it.
- *Lot 5.* **[owner] Roles do not change.** The sentence about maintainers loses "set alerts". Because: opening alert settings to a role is a change of rights, not of design (D-134).
- *Lot 5.* **[owner] AI: themes and personal detail stay choices per project.** The AI page shows "On in 2 of 3 projects" and one switch per project when the line is opened. *Ask* has no switch: it says on or off, and the *Server* line turns it off. Because: D-184 and D-021 make them a choice per project, and a server-wide switch would be a new setting (rule 17).
- *Lot 5.* **[owner] The pace of the disk** is the median of the daily changes over the last 28 measured days. At a pace of zero or less the page says that it is not growing. Over 5 years it says "more than 5 years". It is a measure: no colour, no alert (D-253).
- *Lot 5.* **[owner] The audit log stores more.** From this version on, `detail` holds the new value when it is not a secret, and a test sent to a channel is logged. Old rows keep a general sentence. The API keeps every field it has.
- *Lot 6.* **[owner]** Ask gets the feedback **counts** per feature, and the names of the themes when an admin has turned themes on. Never a text. Because D-116 keeps the texts from the model, and a theme name is already checked to hold no copied sentence (D-184).
- *Lot 6.* **[owner]** The second view is "Without effect" and counts dead clicks, read from recordings. Rage clicks become a second fact on the line of an element ("5 pressed it again and again") and stay in the API. Because the label must say what is measured. `?mode=rage` keeps working and opens this view.
- *Lot 6.* **[owner]** "The way to a first success" covers 90 days, whatever the filter, one path per person: their first success of any feature. The paths per success event (`journeys`) stay on the feature page and in the API. A path or a feature under 3 people is not shown, as today.
- *Lot 6.* **[owner]** A digest covers a week from Monday to Sunday, in UTC, against the week before. The default is the last full week. This changes the numbers of `GET /api/projects/{id}/digest`, of MCP `digest` and of the email. Because the mockup names a week, the email goes out on Monday, and a closed week never changes again.
- *Lot 6.* **[owner]** Each person can receive the email of a project they can open. `OPENLENS_DIGEST_TO` keeps working. Because the switch is in the mockup, and the choice is the person's own: D-206 refused to let the map choose, not a person.
- *Lot 6.* **[owner]** Quotes are on the page only, for admins only, never in the `Digest` data, the email, the API, MCP or a share link. Everybody else sees the count and a link. Because D-116 allows admins to read texts, and an email leaves OpenLens. `docs/privacy.md` must say it.

Numbers reserved in `docs/decisions/`, so that parallel branches do not collide: D-373 to D-379 for lots 0 and 1, D-380 to D-389 for lot 2, D-390 to D-409 for lot 3, D-410 to D-419 for lot 4, D-420 to D-429 for lot 5, D-430 to D-439 for lot 6.

## 5. Not drawn, so not in UI v4

The detail of a flag, of a survey, of a route and of an account; sign-in; the profile; the list of projects; the first installation. They keep their v3 look and take the new colours and components.
