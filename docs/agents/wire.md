# Connecting an app to OpenLens (agent guide)

You are the agent that maintains a web app. Your goal: your user's **first login shows a Home page that already holds data**, with no manual setup on their side.

**Start here.** Call the MCP tool `onboarding` (or `openlens-cli onboarding`, `GET /api/setup`). It says what is done, the `next` step (with its tool and its step in this guide), and the `suggestions` to propose once the app is wired. Follow `next` until it is null.

- **Ask your user one question before you write code:** measure everybody *anonymously by default*, and in detail only the people who choose it, or *in detail for everyone*?
  - **Anonymously:** no id, no role, no recording, and nothing kept in the browser. Active users, each feature's use and success, and errors still count everybody signed in: on a day as they are, over a week or a month as the average of the days. Retention, churn, accounts, person pages and splits by role or plan cover only the people who chose detail.
  - **In detail:** all of that for everyone, with their user id. What each choice stores: [privacy.md](../privacy.md#profiles).

  OpenLens does not choose for them. Without an answer, keep the SDK's default, in detail, and say so when you hand over. If they answer *anonymously*, follow the steps below with what [People measured anonymously](#people-measured-anonymously) changes.
- **Show your work.** Send your user to its `watch_url`, the project's *Setup progress* page: each step as you do it, and what waits for them (the app address, an alert channel). At each step, post one line there with `post_onboarding_note` (`POST /api/projects/{id}/setup/note`, JSON `text`, plain text of at most 200 characters, no personal data or secret): "adding identify() to src/auth.ts". `onboarding` with `project` returns what they see (`activity`).
- **Never turn on a suggestion with `needs_operator: true` alone.** For a status page (a project's or the instance's), an alert channel without its key or headers, and an announcement, prepare the change and file it with `request_approval` (`POST /api/projects/<id>/approvals` `{"command", "input", "why"}`). Then tell your user to approve it at its `approve_at`: an instance admin approves it there in one click, and it runs as them. Requests still waiting are in `onboarding`'s `waiting_on_human`.
- **The rest is your user's.** Host rules take one select on the same page. Alerts, email, backups, the AI key and a channel's key: propose, and wait for the answer.

**No OpenLens server yet?** Deploy one first with the [self-hosting guide](../deploy/README.md): [Docker](../deploy/docker.md), [binary + systemd](../deploy/systemd.md), [Kubernetes](../deploy/kubernetes.md) or another platform. No setting is required.

Two small reference apps wired this way live in `examples/`: `notes-ssr` (script tag) and `tasks-spa` (npm package).

**MCP over HTTP:** the server serves the tools at `POST <server>/mcp` with an API token (`olt_…`; the admin token is refused): `claude mcp add --transport http openlens <server>/mcp --header "Authorization: Bearer <token>"`, nothing to install. It reads no file: pass the map's text as `content` to `lint_feature_map` and `push_feature_map` (the lint then checks the map only). `/mcp?profile=ops|all` serves the other profiles. Your reverse proxy must pass `/mcp` with its `Authorization` header and bodies up to 4 MB.

**MCP over stdio:** `openlens-cli mcp --automation-read-root <app repo> --automation-write-root <scratch dir>` serves the same tools, and reads files only inside the read root. They include `guide`, `projects`, `init`, `lint_feature_map`, `push_feature_map`, `map_health`, `map_overview`, `feature_context`, `suggest_map_changes`, `suggested_features`, `set_feature`, `verify`, `insights`, `kpi_report`, `board`, `errors`, `sql`, `flags`, `set_flag`, `stale_flags`, `releases`, `release_report`, `findings`, `record_finding`, `rotate_deploy_hook`, `alert_rules`, `set_alert_rule` and `create_login_link` (`tools/list` gives them all). The **product** tools are the default (wiring, map, KPIs, releases, findings, alert rules). An operations agent adds `--profile ops` for uptime, alerts, availability, the status page, announcements, maintenance and job check-ins, or `--profile all` for every tool (D-115); a call to a tool of the other profile answers an error naming the profile.

`openlens-cli` reads `OPENLENS_SERVER` and `OPENLENS_TOKEN` (or `--server`/`--token`), prints JSON, and exits non-zero when something needs fixing. Use a scoped token, not the admin token: a `write` token for all projects is enough to wire an app, `init` included. The operator makes one on the dashboard (*Get started → Connect your coding agent*, or *Administration → API tokens*) or with `openlens-cli tokens create --scope write --label <agent>`; add `--project <id>` to limit it to one existing project (it then cannot run `init`, unless its owner is an App maintainer: their token creates a project, which then joins their projects and the token's). Only an admin or an App maintainer may own a `write` token; a viewer's tokens read only. `read` is enough to ask questions. A token is printed once, and `tokens revoke <id>` ends it. The admin token is the operator's, not yours: the few calls that still need it (login links, environment rules, deleting a project) are theirs to make or approve. The CLI is in the server image (`docker exec <container> openlens-cli …`), or `cargo install --git <repo> openlens-cli`.

API quick reference (send `Authorization: Bearer <token>` on every call; a `write` token is enough unless a row says otherwise). Every route also answers under the versioned prefix `/api/v1/...`, which is the contract; `/api/...` stays as an alias. The full list is the OpenAPI document at `/api/openapi.json`:

| Call | Purpose |
| --- | --- |
| `POST /api/projects` `{"name": "My app"}` | Create a project. Returns `key`, a ready-made `snippet` and this guide. |
| `GET /api/projects` | List projects and their keys. |
| `POST /api/projects/<id>/sql` `{"sql": "SELECT …"}` | Read-only SQL on table `events`. Check that events arrive. At most 10,000 rows: `truncated` is true when the query has more. A query of over 200 operators in a row, 100 tables or 100 `UNION`s is refused, and so is one that reads over 300 tables once each `WITH` part counts each time it is read, or has over 10 calls such as `CAST` or `EXTRACT` in one another: write `x IN ('a', 'b')`, not a long chain of `OR`. |
| `GET /api/projects/<id>/board` | The numbers of Home as JSON. |
| `POST /api/projects/<id>/approvals` `{"command", "input", "why"}` | File an approval request: one prepared command (`status_page.set`, `instance_status_page.set` with a token for every project, `alert_channels.add` without key or headers, `announcements.send`, `mood.set`, `orders.set`, `tickets.target`; nothing else), checked now and run when an instance admin approves it on *Setup progress*. `GET` lists the pending ones (admin token only; `onboarding`'s `waiting_on_human` shows them to a `write` token). |
| `POST /api/login-links` | Admin token. A one-time login link for the PM, valid 24 hours (an invite with `email`, and optionally `role` and `projects`: 7 days; `role` or `projects` without `email` is refused). Opening it shows a "Continue" button; only that POST uses the link, so link previews do not burn it. |

Errors are JSON: `{"code": "...", "message": "..."}`. Act on `code`, which is one of `invalid_request`, `unauthorized`, `forbidden`, `not_found`, `conflict`, `too_large`, `rate_limited`, `busy` (another long query kept the turn for the whole time limit: retry after `Retry-After`), `unavailable` and `internal`. Messages may change between releases. The old `error` field repeats the message for one more release.

1. **Project.** `openlens-cli init --name <app>` (MCP `init`, or `POST /api/projects`) creates the project and returns its capture key and snippet. `init` (CLI or MCP) also makes the project's deploy hook URL and lists, under `keep_it_running`, the steps of [Keep it running](#keep-it-running) below: the hook URL is shown only there, so store it as a secret at once. A project has no time zone: pages follow each reader's zone, the API counts days in UTC. Put the key and the server URL in the app's existing config mechanism (env file, settings module). Never hard-code the key anywhere else. If the app already ships the SDK (`openlens.init`, `script` tag, a `VITE_OPENLENS_KEY` or similar variable), this is a re-wire: create the project, replace the old key with the new one and redeploy.

   **Reinstalling?** Restore the backup of the old server ([Backups](../deploy/README.md#backups)) to keep the projects and their `pk_` keys: the apps then need nothing. On a fresh install without the backup, each app gets a new project and key; the key is set at build time, so change it in each app's config and rebuild and redeploy each app.
2. **SDK.** Pick one:
   - Server-rendered app: add `<script src="<url>/c.js" data-key="<key>" defer></script>` to the main layout.
   - SPA: `npm install @openlens-obs/web`, then call `openlens.init({ host, key })` at startup.

   The environment is detected automatically from the host. A staging or preview host whose name does not say so is stored as `unknown`: declare it with `openlens-cli env rule <host> staging` (MCP `manage_environments` with `host` and `env`), and `ignore` the developers' own hosts. Every call that changes these rules needs the admin token: with a `write` token the answer is 403, so give the operator the exact commands. A new rule also moves that host's events of the last 30 days to it (D-126; `--no-relabel`, MCP `no_relabel: true`, only saves the rule). The project's app address gets its `production` rule on its own. To move a host's events again later, count what would move with `env relabel <host> --dry-run` (MCP `manage_environments` with `relabel`, a dry run by default), then run it without `--dry-run` (MCP `dry_run: false`). If the app sends its own environment names, map them with `env alias <name> <environment>` (MCP `alias` and `to`). Only if the operator asks to refuse events from other sites, preview an allow-list with `env allow <host…>` (MCP `manage_environments` with `allow`), show them the hosts it would drop, and save it with `--confirm` (MCP `confirm: true`). If staging has its own address, check it with `env monitor staging <url>` (MCP `monitor` and `url`; `level: notify` only if the operator wants its alerts sent). A landing page on its own host (`www.example.com` next to `app.example.com`) gets a rule too, with the app's environment: the SDK then carries the anonymous visitor from one host to the other on a link click (`_ol=<id>` in that link only, removed from the address bar on arrival; never in cookieless mode or without consent), and a referrer from either host counts as `internal`, not `referral` (D-112). `GET /flags` lists those hosts as `sister_hosts`. Pass `release` from the build (git SHA or version). For a framework, follow its recipe in [Framework recipes](#framework-recipes) below: init runs **in the browser only**, once.
3. **Identify.** Where the logged-in user becomes known, call `openlens.identify(user.id, { role, account, plan, created_at })`: right after account creation (sign-up), not only at login, so the visit that led to the sign-up belongs to the new account. Find the real role field (for example `user.role`, `membership.kind`). If none exists, ask the operator; do not invent one. Pass the account's creation date as `created_at` (for example `user.created_at`, RFC 3339 or a `Date`) when the app has one: it is the person's signup, so a customer who logs in for the first time after the wiring is not counted as a new account (an internal tool passes the date the colleague joined it). [In the anonymous mode](#people-measured-anonymously), keep this call as it is: it then says only that somebody is signed in. Mark the team's own accounts (staff, testers, the founders) with `internal: true`, for example from the email domain or an `is_staff` flag: the board leaves them out by default, so their clicks don't weigh on a small app.
   - **Names.** The pages show each person by id. Only if the operator asks for names, and the server is of version 0.22 or later (an older one keeps the name in the event), also pass `display_name` (80 characters at most, never an email address): the pages show it beside the id to the project's members, and no command, query or share link does.
   - **Teams.** If accounts pay for seats, also pass `seats` (the number the account pays, for example `account.seat_count`). If people invite colleagues, call `openlens.track("invite_sent", { invite_id })` where an invitation is created and `openlens.track("invite_accepted", { invite_id })` where the invited person has joined, after `identify`, from the browser or a server SDK. `invite_id` is the id of the invitation's row, the same in both. Never send the secret of the invitation's link, nor the invitee's address or name: capture keeps `invite_id` only and drops every other property of these two events. Skip this for an app without teams.
3b. **Privacy.** Session replay is on and masks every input and every text, in attributes too; add `data-openlens-unmask` to the app's chrome (navigation, menus, buttons) so replays stay readable. Also add `data-openlens-mask` to elements that *display* personal or secret data (emails, addresses, balances, tokens); where such an element puts user data in its `title` or `aria-label` (`title={task.title}`), use `data-openlens-mask="all"`, since clicks send author labels under a bare mask (D-158). Give icon-only buttons an `aria-label`, so their clicks are named and browsing agents and screen readers can use them (`agent_visitors` lists those without). Add `data-openlens-block` to anything that must never be recorded (payment iframes, documents). If the operator wants no replay, use `replay: false`.
4. **Feature map.** Create `openlens.features.yaml` (format: `docs/schema/features.example.yaml`):
   - `roles`: list every raw role value found in the code and map it to a canonical role.
   - `plans` (only if the app sells plans and sends `plan` to `identify`; skip it for an internal tool): draft it from the code like `roles`. Find the plan field (for example `subscription.plan`, `org.tier`) and every raw value it takes, then list the canonical plans **from lowest to highest**, each with its raw values under `match`. Write `paid: false` on the free plan (or plans): `paid` defaults to true and nothing is guessed from a name. Upgrades, downgrades and the free → paid conversion appear only once this section exists (D-113).
   - `features`: list the main user-facing features from the routes and actions. Give each one its entry points and a **success event**: the moment the user got value, for example `entry_saved` or `invoice_sent`. Add `openlens.track("<success event>")` where that moment happens, if the app does not emit it already.
   - Add `data-feature="<key>"` to each feature's main controls.
   - Run `openlens-cli features lint --src .` (offline: validates the map and checks that each feature's `data-feature`, route and success event exist in the code), then `openlens-cli features push --project <id> -m "<why>"`. Commit the file: it is the source of truth. See [Cutting features well](#cutting-features-well) for how big a feature should be.
   - Once real usage arrives, `openlens-cli features lint --live --project <id>` measures the pushed map (see below); add `--min-coverage 80` or `--max-warnings 5`, with the limits you choose, to make CI fail when it degrades.
5. **Backfill.** Only when everyone is measured in detail, since it names people. So the first login shows history, not an empty week, export from the app's database to one JSONL file:
   - **one line per user:**
     `{"type":"person","id":"42","role":"owner","account":"acme","plan":"pro","created_at":"2026-03-02T10:00:00Z","last_seen_at":"2026-11-20T08:12:00Z"}`
   - **one line per past success**, i.e. a domain row that proves the user got value (an entry saved, an invoice sent):
     `{"event":"entry_saved","distinct_id":"42","timestamp":"2026-10-02T09:00:00Z"}`

   Use the same event names as the feature map's `success` fields. Then run `openlens-cli import --project <id> --file backfill.jsonl`. Re-running it is safe, also with a longer export of the same data: chunks that were already imported are skipped, and an event without a `uuid` gets one made from its content, so it is stored once. If you post to `/api/projects/<id>/import` yourself in several requests, two events that are the same in every field count once unless each has its `uuid`, or the later one says `"repeat": 1`. Lines about an erased person are refused, and so is an event whose `timestamp` is missing or is not RFC 3339 with its offset, or a user whose dates are not (a user may have none), and any line dated more than an hour in the future. It exits non-zero when every line was refused: read `rejected_sample` in its output. **History from another analytics tool:** export its raw events (one row per event, CSV or JSON lines) and map its columns: `openlens-cli import --project <id> --file export.csv --format csv --map event=<event column>,distinct_id=<user column>,timestamp=<time column>,url=<page URL column>,referrer=<referrer column>`. Other columns become properties; times may be ISO 8601 (read as UTC without an offset, and counted in the output) or Unix seconds or milliseconds; imported events are marked `$backfill`. Export only ids, roles, plans and timestamps: no names, emails or content. **From another OpenLens server:** the file of `openlens-cli export` is imported as it is.
5b. **Source maps (minified builds).** If the build emits `*.map` files, add `openlens-cli sourcemaps --release <same release as the SDK> <build dir>` to the deploy step, after the build. Errors then show the original file and line. The command exits non-zero when a file is not taken, and lists it under `failed`: an indexed map (with `sections`) is refused, since its positions are not read. Do not serve the maps publicly for this: the CLI uploads them with the admin token. Give each bundle a file name of its own, with a hash for example: OpenLens keeps one map per name, so two different ones with one name are not uploaded and are in `failed` too.
5c. **Deploy hook (optional).** Releases are already compared from the release the SDK sends (step 2); recording deploys adds each deploy's time, its commit range (release notes, lead time) and the finding on it written back to GitHub. Call the MCP tool `rotate_deploy_hook` (or `POST /api/projects/<id>/deploy-hook`) once: it returns a URL `…/hooks/deploy/<secret>`, shown only then. Store it as a secret of the platform or the CI, never in the repository, and paste it where the platform sends deploy notifications: Vercel (webhooks, `deployment.*` events), Netlify (deploy notifications → outgoing webhook, started, succeeded and failed), Render (webhooks, deploy events; add `?env=<name>`), Coolify (notifications → webhook), GitHub (a repository webhook with the *Deployment statuses* event), Flux (a `generic` Provider; an Alert's `eventMetadata` may add `environment` and `release`), Argo CD (a `webhook` service with the body `{"phase": "{{.app.status.operationState.phase}}", "revision": "{{.app.status.sync.revision}}", "at": "{{.app.status.operationState.finishedAt}}", "environment": "production"}`). Fly.io sends no deploy notification: after `fly deploy`, post `{"FLY_IMAGE_REF": "<image>", "commit": "<sha>"}`. Anything else: post `{"status": "started|succeeded|failed|rolled_back", "release": "…", "commit": "…", "environment": "…", "at": "<RFC 3339>"}` from the deploy step. The Releases page then shows each deploy's time, and failed deploys, before the first user arrives. A deploy is tied to a release by its name, or by its commit when the release name is that commit (as the Node SDK names it) or a prefix of it.
5d. **Record each release from the deploy step (optional, like 5c).** After the deploy succeeds, run `openlens-cli release <release> --commit <sha> [--sourcemaps <build dir>] [--env <environment>] [--wait]`, with the same release name the SDK sends. It records the release with its commit range: from `--from <sha>` when given, else from the commit of the environment's previous succeeded deploy (recorded this way or by the deploy hook), to `--commit`. It shows on the Releases page as a succeeded deploy, with its deploy time, before the first user arrives. Run it in the app's checkout with its full history: it reads when the range's first commit was made from git, which gives the release's lead time (a shallow clone leaves lead time unknown, and the output's `lead_time_note` says why). `--sourcemaps` uploads every `*.map` file under the directory for this release (this replaces step 5b). `--wait` then waits up to 30 minutes for the finding a person or an agent records on the release (`record_finding`), and exits non-zero when it says *regressed*, or when none came in time. Once the release is recorded, the output always names it, even when a later step fails. The token needs the `write` scope. In GitHub Actions, use the action instead (it downloads the CLI, checks its checksum and runs it; Linux runners):

   ```yaml
   - uses: actions/checkout@v4
     with:
       fetch-depth: 0               # the history, for the lead time
   # … build and deploy …
   - uses: Philippe-arnd/OpenLens/actions/openlens-release@<OpenLens version tag>
     with:
       server: ${{ vars.OPENLENS_SERVER }}
       token: ${{ secrets.OPENLENS_TOKEN }}
       project: <id>
       release: ${{ github.sha }}   # the release name the SDK sends
       sourcemaps: dist             # optional
       wait: false                  # true: fail the job on a regressed finding
   ```

   The action records `${{ github.sha }}` as the commit. Without CI, the MCP tool `record_release` (or `POST /api/projects/<id>/releases` with `{"release", "commit", "from", "environment", "first_commit_at"}`) records the same, without the source maps; `first_commit_at` is the author time (Unix seconds) of the oldest commit of the range, for the lead time.

   Recording a release is idempotent: the same commit recorded again in the same environment adds nothing. The answer then says `"duplicate": true` and gives the stored release (its time and range do not move; a range start or first commit time it lacked is filled in), and the CLI prints `duplicate, already recorded` on stderr. A deploy job that runs twice for one commit needs no check of its own before it records.

   After a rollback, record the release you went back to, with its commit: it answers `duplicate`, and the range of the next release then starts at that commit, not at the release that was taken back.

   The CLI also records which measures the release should be read on first: it matches the files of the range against the map's `paths`, and `release_report` gives them in `armed`, with their values from before the release. The output's `impact` says what was recorded, or why not; its `files_left_out` is how many changed files past the first 3,000 were not matched. When you record releases without the CLI, call `arm_release` with the same commit.
5e. **Impact on each pull request (optional).** Before a merge, `openlens-cli impact --base origin/main --markdown` says which features the change touches, who uses them, and which measures to read first once it ships. It only reads: give the job a `read` token of its own, never the deploy step's. OpenLens has no access to the repository, so the workflow posts the text with its own token:

   ```yaml
   on: pull_request
   permissions:
     contents: read
     pull-requests: write           # to post the comment
   jobs:
     impact:
       runs-on: ubuntu-latest
       steps:
         - uses: actions/checkout@v4
           with:
             fetch-depth: 0         # the history, to compare the branches
         - uses: Philippe-arnd/OpenLens/actions/openlens-release@<OpenLens version tag>
           id: openlens
           with:
             impact: true
             server: ${{ vars.OPENLENS_SERVER }}
             token: ${{ secrets.OPENLENS_READ_TOKEN }}
             project: <id>
         - if: steps.openlens.outputs.markdown != ''
           env:
             GH_TOKEN: ${{ github.token }}
             PR: ${{ github.event.pull_request.number }}
             FILE: ${{ steps.openlens.outputs.markdown }}
           run: gh pr comment "$PR" --body-file "$FILE" --edit-last --create-if-none
   ```

   The text holds usage numbers and revenue. On a public repository the comment and the job's summary are public: ask the operator before you add this job there. A pull request from a fork gets no secret, and the action then skips with a notice. A feature added by the pull request itself is not in the map OpenLens reads yet, so its files are listed as belonging to no feature.

   **Merged by a bot with `GITHUB_TOKEN`?** GitHub starts no `on: push` workflow for a push made with `GITHUB_TOKEN`, so behind an auto-merge workflow that uses it the action above never runs. Use the deploy hook (5c) instead, or start the release job with a `workflow_dispatch` call from the merge workflow.
5f. **Tests that follow real journeys (optional).** Once people use the app, `openlens-cli journeys --project <id>` (MCP `real_journeys`) gives the most frequent paths they took to each success event, page by page, with the names of their clicks. Keep the app's end-to-end tests on them, so a release that breaks a frequent journey fails before it ships:

   1. Save the answer in the app's repository, next to its end-to-end tests: `openlens-cli journeys --project <id> > e2e/journeys.json`. A read token is enough. It names no person and holds nothing people typed. It does hold usage counts: on a public repository, ask the operator first.
   2. Write one test per path, in the framework the app already uses. Open the first page as a signed-in test user, make the clicks of each `step` (`feature` is the element's `data-feature`, `label` its `aria-label` or `title`), check that each step's `page` is reached, and expect the success event to be sent at the end. Catch the event in the page or in the request to `/capture`: a test must send nothing to the production project.
   3. The clicks listed are the common ones, not all required: read the page's code to choose. Bring your own values for the fields and for each `:id`. Put the path's `id` in the test's name.
   4. Break the journey on purpose once (remove the button, for example) and check that the test fails.
   5. Run the tests in the app's CI, before the deploy. To refresh them, once a month or after a large change, run the command again and compare the `id`s: write a test for a new one, and remove the test of one that is gone. When only the counts changed, the tests stay as they are.

   Few pages named, or `unnamed_clicks` above 0? Declare the pages in the map's `routes` and give the elements a `data-feature`. [`examples/notes-ssr/e2e`](../../examples/notes-ssr/e2e) is a spec with its test, run by `node --test examples/notes-ssr/e2e/journeys.test.mjs`.
6. **Verify.** Load a page of the app and click through the main features, then run `openlens-cli verify --project <id>`. It must say `"ok": true`: events arrive, users are identified with a role (or signed in and [measured anonymously](#people-measured-anonymously)), a release is tagged, and the map is pushed. It also lists each feature's events, so a feature at 0 has not fired yet; `null` means that not every event could be matched to a feature, and `features_partial` is then true. Its check `visitor linked to the person` sends a test anonymous page view, then an `$identify` linking that id (a test person marked internal, in `development`, so it counts in no production number), and waits up to 45 s for the page view to belong to the person; its `detail` also says when the project has a single production host (no landing page to link). It does not change `ok`. `openlens-cli arrivals` (MCP `arrivals`) gives the same day by kind: pages, clicks, errors, server requests, releases and features used, each with the time of the last one.
7. **Keep it current.** Add the block printed by `openlens-cli rules` to the app's own `AGENTS.md` (or `CLAUDE.md`). In short:
   > Before you change a mapped feature, read `change_brief` with its key or the files you will touch. When you add, rename or remove a user-facing feature, update `openlens.features.yaml` (entry points, success event) in the same change and run `openlens-cli features lint`. Run `openlens-cli release` in the deploy step, read `release_report` after each deploy and record what it means with `record_finding`, and remove the flags `stale_flags` shows nobody needs.

   Then follow [Keep it running](#keep-it-running).
8. **Flags (when shipping a change).** Put risky or experimental changes behind `openlens.isEnabled("<key>")`. Create the flag with `openlens-cli flags set <key> --rollout 10 [--roles admin]`, and widen it once the board shows its cohort is fine: on an existing flag only the options you give change, and `--off` or `--on` switches it. `flags list` gives a `mark` with each flag: send it back with `--seen` (`seen` in the tools and the API), and nothing is saved when somebody changed the flag since you read it. Every event carries the user's active flags in `$flags`. To target by plan, country or any other property, add rules (all must match): `--rule 'plan in pro,team' --rule 'country not in FR'`. Values with a comma go in a JSON list after a colon: `--rule 'account in: ["Acme, Inc"]'`. The browser SDK sends `plan` and `identify(id, { properties: { seats: 12 } })` to `/flags`; server SDKs take the same `plan` and `properties`; `country` comes from the address when the app does not send it. A user who did not send a property a rule tests does not get the flag.
8b. **Ask (optional).** To learn *why*, add a micro-survey right after a success event: `set_survey { key, question, kind: rating|yes_no|choice|text, trigger: "<success event>", sample: 10 }`. Keep it to one short question about the moment that just happened. Results are on the Surveys page and in `surveys`. To ask only the people a behaviour singles out, add a `target` (D-186): `{ cohort: "abandoned", feature: "<key>" }` for those who left a task unfinished, or `{ cohort: "at_risk", idle_days: 14 }` for the users of the accounts that pass your own limits (`idle_days`, `min_drop` or both: ask the owner which), `churned` or `not_great`, with `trigger: "$pageview"`. A follow-up question is saved switched off: tell the operator to switch it on from the Surveys page.
8c. **Feedback (optional).** Where the app lets users say what they think (a feedback button, a "Was this helpful?" box), send it: `openlens.feedback(text, { feature: "<feature key>", rating: 1-5 })` from the browser. From the server or a support tool (a ticket, a chat), send a plain event: `POST /capture` with `{"key": "<project key>", "batch": [{"event": "$feedback", "distinct_id": "<user id>", "properties": {"text": "...", "feature": "<feature key>", "rating": 4}}]}` (server SDKs: `capture({ event: "$feedback", distinctId, properties: { text, feature, rating } })`). The text is cut at 1,000 characters, a rating outside 1 to 5 is dropped, and a feedback with neither text nor rating is refused. The feature's page shows its feedback; `feedback` (MCP) reads it. The text is kept 90 days; do not put personal details in it beyond what the user wrote.
8d. **Mood check (optional).** To hear how users feel, propose the mood check to your user: `request_approval { command: "mood.set", input: { "on": true }, why }`, never on your own, since it changes what the app's users see. Once a person approves it, the SDK asks *How's it going today?* with three answers, at most once every 30 days per browser, after a success event of the map or at a quiet moment. Nothing to wire in the app; read its state with `mood`. If the app sets a CSP, the prompt loads from the same server as `c.js`.
8e. **Searches and help (optional).** Where the app has a search, call `openlens.search(query, { results: <number of results> })` once the results are in, not at each key press; skip an empty search. Only a search that found nothing keeps its text, 90 days, for admins. Put `data-openlens-help` on what opens the app's help (a `?` button, a support widget), and list the addresses of the help pages in the map, as the links write them: `help: ["/help", "https://docs.example.com"]`. Read the result with `searches` and `frictions`.
8f. **AI features (optional).** Where the app shows an answer made by a model, send what the person did with it: `aiOutcome("<feature key>", "accepted", { promptVersion: "v3", model: "<model>", id: "<answer id>" })`, imported from `@openlens-obs/web`; from a script tag, `openlens.track("$ai_outcome", { feature, outcome, prompt_version, model, interaction })`; from a server, `aiOutcome` (Node, PHP), `ai_outcome` (Python, Ruby) or `AIOutcome` (Go), with the session id of the request context. Outcomes: `shown`, `accepted`, `edited`, `rejected`, `retried`, `abandoned`. Use one id per answer, a new one when it is asked again, and change the prompt version with each prompt change. Never send the prompt or the answer: any other field is dropped. Read the result with `ai_outcomes`.
8g. **Recurring revenue (optional).** Only for an app that sells subscriptions. In the handler of the billing webhooks, record what each subscription became, from the server only:
   ```js
   const ol = new OpenLens({ host, key, token: process.env.OPENLENS_BILLING_TOKEN, project: "<id>" });
   await ol.subscription({ account: org.id, subscription: sub.id, plan: "pro", amount: 49.9, currency: "EUR", interval: "month", status: "active", seats: 12, at: changedAt });
   ```
   - Ask the operator for an API token with the `write` scope limited to this project, kept as a server secret. The project key is public and is refused; never put the token in the browser.
   - `account` is the same id as in `identify`. `amount` is what one interval costs, seats included, in units of the currency: many billing services send cents, so divide by 100 (not for a currency without cents, such as JPY). For a weekly or two-year price, send the monthly equivalent.
   - `status` is `trialing`, `active`, `past_due`, `paused` or `canceled`; map the billing service's own states to these. `at` is when it changed, so past changes can be sent too, oldest first or not. Sending one twice adds nothing.
   - Send no card, address, name or email: any other field refuses the call. Without a server SDK: `POST /api/projects/<id>/subscriptions` with the same fields and `authorization: Bearer <token>`.
   - Check it with `recurring_revenue`.
8h. **Alert rules, with your user.** OpenLens holds no threshold of its own (D-200): it warns on the rules your user and you choose, and on facts (the app does not answer, a certificate expires, a job fails). The best moment to choose is now, while you are talking. This step does not block *App wired*.
   - **Read the drafts first:** `alert_rules { view: "drafts", tz: "<your user's zone>" }`. Each one says the numbers behind it and how many times it would have fired over the last 28 days. A new app has no history, so its drafts have no value.
   - **Ask your user, with a proposed answer for each question,** from the drafts or from what the app does:
     1. When is the app used, and when is silence normal (nights, weekends, holidays)?
     2. After how long is silence a problem?
     3. Which actions must never fail?
     4. Who should be told, where, and when may it wait?
   - **Never invent an answer.** Without one, the draft stays a draft (`fields: {"state": "draft"}`): it sends nothing, and you ask again later.
   - **Set each rule they confirm** with `set_alert_rule`, their answer as the `reason`. Try a value with `view: "replay"` before you set it. An alert needs a channel to reach someone: propose one if there is none.
   - **Read back in plain words what is now watched** (the `words` of each rule), and where to see it: the project's *Alert rules* page.
   - **They want no alert?** Record it: `set_alert_rule { action: "decline", reason: "<their words>" }`. The step is then done, and nobody asks again.
   - **Rules are not final.** Change one when the app's use changes or when it is too noisy, and always give your reason. The page shows your user who changed what and why, with an *Undo*.
9. **Hand over.** Tell the operator what was wired and anything you could not do; they follow it on the dashboard's *Get started* card. When the operator has no account yet and gave you the admin token, `openlens-cli login-link` returns a one-time link: send it to them with that note. Inviting people is an admin-token call, so ask the operator first; to invite people with limited access, use `openlens-cli login-link --email <email> --role viewer|maintainer|admin [--projects <id,id>]`. Viewers can look but not change anything; App maintainers wire their projects (app address, host rules, feature map, releases, flags, surveys) and hold their own `write` token, which may also create a project for them; admins also manage alerts, the status page and the team (`/users`).

## Querying with SQL

The `sql` tool (CLI `openlens-cli sql`, `POST /api/projects/<id>/sql`) runs one read-only SQL statement (DataFusion dialect) on the table **`events`**, one project only, with a row cap (10,000: the answer then says `truncated`, so count in the query, not the rows), a time limit and a memory cap. `events` merges each visitor's anonymous id into the user they logged in as and leaves out the server's own stats; `raw_events` is the stored rows as they are. An event can be read about 15 seconds after it was sent: when a test event is not there yet, wait and ask again before you look for a fault.

Columns of `events`:

- `uuid`, `event`, `distinct_id`, `session_id`, `timestamp` (UTC), `received_at`, `url`, `path`, `feature`, `role`, `account`, `plan`, `environment`, `release`, `flags` (JSON text), `properties` (JSON text), `date` (`YYYY-MM-DD`, the partition: filter on it first, it skips whole days).
- On page views only (NULL on every other event), the audience the SDK and the server record: `country` (two letters, from the address), `device` (`desktop`, `phone`, `tablet`), `browser`, `os`, `lang` (the browser's language), `screen_width` (pixels, integer), `channel` (`direct`, `search`, `social`, `referral`, `email`, `paid`, `ai` or `internal`, on the first view of a page load).
- Typed facts of other events: `vital_*` on `$vital`, `error_message`, `error_source`, `error_stack` on `$error`, `acq_utm_source`, `acq_utm_campaign`, `acq_ref_host` on page views, `click_rage` on `$click`.

Any other property: `json_get_str(properties, '<key>')` returns it as text (a number or a boolean as its JSON text), NULL when it is missing. The key is the property's exact name, `$` included.

```sql
-- Visitors by device and country, last 30 days
SELECT device, country, count(DISTINCT distinct_id) AS visitors
FROM events
WHERE event = '$pageview' AND environment = 'production' AND date >= '2026-11-11'
GROUP BY device, country ORDER BY visitors DESC;

SELECT os, count(*) AS views FROM events WHERE event = '$pageview' GROUP BY os;
SELECT browser, count(DISTINCT session_id) AS visits FROM events WHERE event = '$pageview' GROUP BY browser;
SELECT lang, count(DISTINCT distinct_id) AS visitors FROM events WHERE lang IS NOT NULL GROUP BY lang;
SELECT CASE WHEN screen_width < 768 THEN 'narrow' ELSE 'wide' END AS screen, count(*) FROM events WHERE screen_width IS NOT NULL GROUP BY 1;
SELECT channel, count(DISTINCT distinct_id) AS visitors FROM events WHERE channel IS NOT NULL GROUP BY channel;
SELECT json_get_str(properties, '$utm_medium') AS medium, count(*) FROM events WHERE event = '$pageview' GROUP BY 1;
```

## People measured anonymously

For an app that measures everybody anonymously, and in detail only the people who choose it. What changes in the steps above:

**Try it in a project of its own.** One person signed in and anonymous changes the weekly and monthly users of a project into averages of days, until no event of the last 16 weeks is of such a person (D-323).

1. **Start anonymous** (step 2): `init({ …, mode: "anonymous" })`, or `data-mode="anonymous"` on the script tag. Keep `identify` as in step 3, with the real id and role: the SDK then sends neither, only that somebody is signed in.
2. **Keep the choice with the account,** in the app's database: a field that is off by default and that only the person changes. The browser keeps nothing, so give the mode on every page: `mode: user?.sharesUsage ? "detailed" : "anonymous"`. If the app knows the user only later, call `openlens.setMode("detailed")` then.
3. **Add the setting** where people manage their account. There is [wording to reuse](../privacy.md#wording-for-your-app) for it and for the app's privacy page.
4. **They accept:** save the choice, then call `openlens.setMode("detailed")`. No reload. What they did before is never linked to them.
5. **They take it back,** in this order: save the choice, call `openlens.setMode("anonymous")`, then erase with the reason `withdraw`. In another order, what the browser sends in between stays. The other tabs of the browser follow; a page open on another device follows when it loads again.
6. **They delete their account:** call `openlens.reset()`, then erase with the reason `leave`. OpenLens then refuses this id for ever, so never use `leave` for a withdrawal.
7. **The app's server names nobody either.** Wherever it gives OpenLens a user id (the `user` option of a server SDK, `capture`, `captureException`, `identify`, feedback), give it only for people measured in detail. Send the others' success events from the browser.

**To erase,** the app's server needs its own token, which an admin makes: `openlens-cli tokens create --scope erase --project <id> --label <app>`. It can do nothing else. Keep it as a secret of the server. Erase from a job that is stored and can run again, not from the request, and before each try of a `withdraw` check that they did not accept again since:

```js
const ol = new OpenLens({ host, key, project: "<id>", eraseToken: process.env.OPENLENS_ERASE_TOKEN });
await ol.forget(user.id, "withdraw"); // or "leave". It throws unless OpenLens says that it is done
```

The other server SDKs have [the same call](../../sdk/SERVER.md#forget-a-person). Without an SDK: `DELETE /api/projects/<id>/people/<user id, URL-encoded>/forget?reason=withdraw`. A 200 with `{"done":true}` means done. After 429, 5xx or no answer, send the same call again later.

**Skip** the backfill (step 5), micro-surveys (8b) and the mood check (8d): these people are never asked anything. **Verify** (step 6) with an account that is not `internal`, since the team's own are not counted as signed in: it says `"ok": true` with nobody identified. Never turn the anonymous mode off to get an id, a role or a recording.

**Tell your user how to read the numbers** ([who counts](../kpis.md#people-measured-anonymously)). In an app that measured everyone in detail before, the weekly and monthly users fall once, when the first person signs in anonymously: they become the average of the days. An answer with a `population` says whom its numbers count.

## Landing page and app

A marketing site on one host (`www.example.com`) and the app on another (`app.example.com`) are one product: wire them as one project, so a visitor who reads the landing page and then signs up is one person, with the landing's channel.

- **The same project key** on both: the same snippet (or `init({ host, key })`) on the landing page and in the app. Not two projects.
- **Host rules listing both hosts**, with the same environment: `openlens-cli env rule www.example.com production` and `openlens-cli env rule app.example.com production` (MCP `manage_environments` with `host` and `env`). The SDK then carries the anonymous id from one host to the other on a link click, and a referrer from either host counts as `internal` (D-112). A `*.example.com` rule classifies hosts but does not link them: name each host.
- **`identify` right after account creation**, not only at login, with `created_at` (step 3). The visit that led to the sign-up is then given to the new account.
- `openlens-cli verify` checks the link (`visitor linked to the person`) and says when the project has only one production host.

An internal tool, or an app without a public landing page, has nothing to do here.

## Keep it running

Once the app is wired, every release is measured without anyone asking. `init` returns these steps under `keep_it_running`:

- **Deploy hook.** `init` makes the URL (`rotate_deploy_hook` makes a new one later, and the old one then stops working). Where it goes: step 5c.
- **Release step.** Add `openlens-cli release` (or the `openlens-release` GitHub Action) to the deploy step, after the build, with the release name the SDK sends.
- **Rules.** Add the block printed by `openlens-cli rules` to the app's `AGENTS.md`. It tells the app's agents to read `change_brief` before they change a mapped feature, to keep the feature map and its code paths (routes, `data-feature` controls, success events) current, to keep the release step, to analyse on a schedule and after each deploy, to record what they conclude as a finding, and to read `stale_flags` and remove the flags nobody needs.
- **Alert rules.** Keep them true to the app (step 8h): when its use changes, or a rule fires for nothing, change it with `set_alert_rule` and say why. Read its history first.
- **Status announcements.** Around a risky deploy, post what users should know and resolve it after: `openlens-cli announce post "Deploying v2.3" --level degraded`, then `openlens-cli announce close <id>` (MCP `announce`, `post_announcement_note`, `close_announcement` with `--profile ops`; a write token). The text is plain; markup is shown as text.
- **Check.** `openlens-cli verify --project <id>` (MCP `verify`) lists the release layers under `release_layers`, each `active` or not, with its `detail` and a `fix`:

| Layer | Active when |
| --- | --- |
| build fingerprint seen | an event of the last 7 days carries the browser SDK's `$build` fingerprint |
| deploy hook configured | the project has a deploy hook URL |
| releases recorded | a deploy was recorded in the last 90 days (by the hook or the release step) |
| releases analysed | a release of the last 90 days has a finding (`record_finding`) |

The release layers never make `verify` fail: `ok` stays about the wiring.

`verify` also returns `capture_coverage`: of the pages the server served in the last 7 days, the share a browser reported. It is unknown, with `why`, until a server SDK sends route stats, and it never changes `ok`. `busiest_route_without_session` is the route of the last day with the most requests and no session, with its share: when it is a monitoring probe, point it at a health route.

**Feature map from production.** `suggested_features` turns what production uses and no feature claims (map health's `coverage`, `drift` and `undeclared` findings, 30 days, production only) into proposed entries. Check each against the code, add its success event, then `set_feature { feature }` adds or replaces that entry (by key) and pushes the map as a new version. It returns the whole map as YAML: write it to `openlens.features.yaml` and commit it, since the file stays the source of truth and pushing an older file would undo the change. The stored map's comments are not kept.

**Flags to remove.** `stale_flags` reads the flags and the production page views of the last 90 days. It lists each settled flag, **off** or **on for everyone** (rollout 100, no roles, accounts, rules, users, variants or holdout), with `recent_views` (the page views of the last 14 days that carried it), `recent_share` (their share of `page_views`) and `earlier_views` (the 76 days before). You judge which can go (D-218). An off flag that no recent view carried is out of the code people run: delete it and the code behind `isEnabled`. An off flag never seen may wait for a change. A flag on for everyone is rarely at 100%, because the first visit of a user is sent before the SDK knows its flags: delete it and keep the code path users get now. Flags still rolling out or targeted are under `in_rollout`.

## Analyse and record

OpenLens measures and concludes nothing: you do, or your user does (D-200). **Nothing wakes you**: run on a schedule and after each release, at your own pace. Read [the analysis guide](https://github.com/Philippe-arnd/OpenLens/blob/main/docs/agents/analyze.md) once: it has the method, examples and the tool for each question. In short:

1. **Before:** read `findings`, `learnings`, `goals`, the features' `targets` and `alert_rules`. Ask your user what matters when nothing says it.
2. **While reading:** compare like with like (weekday, season, release). Look at the sample and the interval of each number. Count how many things you compared. Look for another explanation.
3. **Concluding:** say what you compared, the samples, and what else could explain it. `not_enough_evidence` is an answer. No threshold fits every app: use your user's goals and targets.
4. **After:** `record_finding`, and revise it with its `id` when the facts change.
5. **Rules:** add, loosen, pause or remove an alert rule with `set_alert_rule`, always with a reason.

## Cutting features well

A feature is **one job a user comes to do**, small enough that its success event means the job is done, big enough that a PM would put it on a roadmap.

- **Good:** `write-entry` (routes `/entries/new`, `/entries/:id/edit`, success `entry_saved`), `invite-teammate` (success `invite_sent`), `export-pdf` (success `pdf_downloaded`).
- **Too big:** `editor` covering writing, sharing and exporting: its success rate mixes three jobs and moves for no clear reason. Split it, one success event each.
- **Too small:** `click-bold-button`: a step, not a job. List it in the parent's `steps` instead.
- **Not a feature:** `/settings/*` as a catch-all, the home page, the login page. Leave plumbing pages out, or group them in one `account` feature without a success event.
- **Routes must not overlap**: `/docs/*` also matches `/docs/:id/edit`, and the first feature in the file wins. Make them disjoint, or put the narrower one first.

Optional fields:

| Field | Use it for |
| --- | --- |
| `area: Writing` | Group features (one level only). The map page and `map_overview` roll uses and users up by area. |
| `requires: [write-entry]` | Features a user normally uses first. The **adoption ladder** shows how many go from one to the next, and the health check flags a requirement most users skip. Unknown keys and loops are refused. |
| `renamed_from: [editor]` | Keep history across a rename: events still tagged with the old key count for the new one. A former key cannot still be a feature. |
| `server: ["POST /api/entries"]` | The feature's key actions on the server, `METHOD /route` as the server SDK reports it. A release's comparison lists them first. To be alerted, make a rule on it (`route_5xx`, `urgent: true` to pass quiet hours). Several features may claim the same route (a REST update route often serves several): `routes` gives `key_of` (the most used of them, by uses over 30 days) and `shared_with` (the others; absent when only one claims it), the route's checks and alerts name all of them, it counts once in the board's key actions, and `map_health` lists it as an `info` finding, `shared_route`. |
| `paths: ["src/export/**"]` | The feature's code, as globs from the repository root: `*` (inside one folder), `**` (any depth), `?` (one character), at most 20 per feature, 200 characters each, no leading `/` and no `..`. A release's changed files are matched against them to say which features it touched; files matching no feature point at gaps in the map. Keep them current when code moves. |
| `serves: [daily-reflection]` | The app outcomes the feature moves: keys of the map's `outcomes:` (below), each once. |
| `cadence: weekly` | How often the feature should serve its users (D-172): `daily`, `weekly`, `monthly` or `occasional`. A quiet spell is read against it: an `occasional` feature nobody used in 30 days is only information, a `monthly` one too after a month with use, and either is `dead` only when it should not be quiet. |
| `stage: beta` | Where the feature is in its life (D-172): `beta`, `live` (the default: leave it out) or `retiring`. A release's comparison says the stage beside the feature's success rate. A retiring feature's fall in use raises no `dead` finding and no "Not used" tag, and feature health says it is retiring beside its use. Errors on it still count. To retire a feature as a measured change (D-176), also hide it while the flag `retire-<key>` is on, roll the flag out to a share of users and record a ticket of kind `retire`: `subtraction_review` gives each candidate's steps. |
| `says: ["my calendar", agenda]` | The words users call the feature by (D-172), from feedback, support messages or the help pages: at most 10, each 1-40 characters on one line. Ask reads them to know what people mean. Never copy a person's name, e-mail address or any other personal data. |
| `targets: { completion: 0.8, lcp_p75_ms: 2500 }` | The bar the feature is held to (D-173), on measures OpenLens computes: `completion` (share of its sessions that reach its `success`, each counted 30 minutes after its last event there), `error_free_sessions` (share of its sessions without an error on its pages), `lcp_p75_ms` and `inp_p75_ms` (each page, p75, in ms) and `rating` (mean, 1 to 5). `feature_health` says whether each one is met or missed, with its sample; without a target nothing says how the feature should do. Do not guess them: `feature_health` returns `target_drafts` from the feature's last 30 days; propose those to a person and write the ones they accept. A missed target shows in the weekly digest; to be warned the day it happens, accept its draft in `alert_rules { view: drafts }` (D-205). `set_feature` replaces the whole entry, so send every field you keep. |
| `events: [{ name: entry_tagged, props: [tag_count] }]` | The feature's tracking plan (D-175): each custom event it sends with `openlens.track()`, by the name it is sent with, and the names of its properties; `required` lists those every one must carry. Declare them as you wire the code. `features lint` warns when no quoted name of one is in the code, and map health says when one stops arriving (`event_missing`), when some come without a required property (`prop_missing`), and which custom events no feature declares (`event_undeclared`, information). The feature's steps and success event count as declared: list its own success event here only to declare its properties. An event belongs to one feature. At most 30 per feature and 300 in the map, 20 properties per event (letters, digits, `_`, `.` or `-`, up to 64 characters) and 50 distinct required properties. Property names only: never a value. |

**App outcomes** (D-171). The map can also say what the app is *for*. At its top, `outcomes:` lists the few changes the app exists to make for its users (20 at most), each with a `key`, a `name` in the users' terms (*People reflect on their day, most days*) and a `measure`: a KPI OpenLens computes, written as a goal names it (`weekly_retention`, `task_completion`, `revenue`, `success:<feature>`, `feature_adoption:<feature>`…; `lint` lists them all when one is wrong). Then each feature lists in `serves` the outcomes it moves. Draft them from the code, the README, the product docs and the pricing page, never from guesses, and keep them current as features change. Plumbing features (settings, sign-in) may serve none: `lint` notes them as information only. With outcomes declared, next actions, ticket drafts, release reports, `feature_context`, `map_overview` and goals name the outcome behind what they show (`app_outcomes`), and at equal rank next actions puts a finding linked to an outcome first.

Older servers refuse maps with these fields (the format is strict): upgrade the server before pushing them.

**Map health.** After a week of real traffic, run `openlens-cli features lint --live` (MCP `map_health`). It gives the share of pages and clicks the pushed map covers and lists findings, the warnings first, then by impact, each with its numbers and a YAML change: pages and clicks no feature claims (with a suggested route and key), overlapping routes, `server:` routes several features share (information only), dead features, success events that never fire or that every user reaches (often fired on entry, not on value), `data-feature` values the map does not declare, `requires` some users did not follow, and, when features list their `events`, declared events that stopped arriving or come without a required property, and the most frequent custom events no feature declares (information only). Next to the findings, `candidates` gives the features that sessions split, use together or walk in another order, as numbers for you to weigh. A declared event that has not come since the current release says how many its own rate before promised, so you can tell a rare event from one that stopped. `suggest_map_changes` returns only the changes; nothing is applied until you edit the file and push it.

## Framework recipes

Three rules hold in every framework:
- **Init in the browser, once.** Importing `@openlens-obs/web` on the server is harmless (`init` does nothing without `window`), but call `init` from client-only code.
- **Release at build time.** Inject the commit or version into a public build variable: for example `GITHUB_SHA`, `VERCEL_GIT_COMMIT_SHA`, `CF_PAGES_COMMIT_SHA`, `SOURCE_COMMIT`, or `git rev-parse --short HEAD`. Use the same value for `openlens-cli sourcemaps --release`. Without one, the server still tells builds apart by their script and stylesheet names and calls each new one `YYYY-MM-DD.N`; the Node SDK reads the host's commit variable by itself.
- **Identify on every load where the user is known, and reset on logout.** `reset()` while nobody is identified does nothing, so it is safe to call whenever there is no session.

Route changes are picked up on their own (History API and `#/` routes), so no router hook is needed.

### Vite SPA (React, Vue, Svelte, Solid) and Angular

```ts
// src/main.ts, before mounting the app
import openlens from "@openlens-obs/web";
openlens.init({
  host: import.meta.env.VITE_OPENLENS_HOST,
  key: import.meta.env.VITE_OPENLENS_KEY,
  release: import.meta.env.VITE_RELEASE, // VITE_RELEASE=$(git rev-parse --short HEAD) vite build
});
```

Angular: do the same in `main.ts`, before `bootstrapApplication`, with the values in `environment.ts`.

### Next.js (App Router)

```tsx
// app/openlens.tsx
"use client";
import { useEffect } from "react";
import openlens from "@openlens-obs/web";

export function OpenLens({ user }: { user?: { id: string; role: string } }) {
  useEffect(() => {
    openlens.init({
      host: process.env.NEXT_PUBLIC_OPENLENS_HOST!,
      key: process.env.NEXT_PUBLIC_OPENLENS_KEY!,
      release: process.env.NEXT_PUBLIC_RELEASE,
    });
  }, []);
  useEffect(() => {
    if (user) openlens.identify(user.id, { role: user.role });
    else openlens.reset();
  }, [user?.id]);
  return null;
}
```

```tsx
// app/layout.tsx: render it once, with the session user from your auth library
<body>
  <OpenLens user={session?.user} />
  {children}
</body>
```

```js
// next.config.js: the release at build time
module.exports = { env: { NEXT_PUBLIC_RELEASE: process.env.VERCEL_GIT_COMMIT_SHA ?? process.env.SOURCE_COMMIT ?? "dev" } };
```

Pages Router: do the same in `pages/_app.tsx`. With the script tag, use `<Script src="…/c.js" data-key="pk_…" data-release={release} strategy="afterInteractive" />` from `next/script`.

### Nuxt 3

```ts
// plugins/openlens.client.ts (the .client suffix keeps it out of the server)
import openlens from "@openlens-obs/web";
export default defineNuxtPlugin(() => {
  const c = useRuntimeConfig().public;
  openlens.init({ host: c.openlensHost, key: c.openlensKey, release: c.release });
  return { provide: { openlens } };
});
```

```ts
// nuxt.config.ts: set at build or runtime with NUXT_PUBLIC_OPENLENS_HOST, NUXT_PUBLIC_OPENLENS_KEY, NUXT_PUBLIC_RELEASE
export default defineNuxtConfig({ runtimeConfig: { public: { openlensHost: "", openlensKey: "", release: "" } } });
```

Identify where the session is known, for example in a `watch` on the user in `app.vue`: `useNuxtApp().$openlens.identify(...)`.

### SvelteKit

```ts
// src/hooks.client.ts: runs once, in the browser
import openlens from "@openlens-obs/web";
import { PUBLIC_OPENLENS_HOST, PUBLIC_OPENLENS_KEY } from "$env/static/public";
import { version } from "$app/environment"; // kit.version.name, e.g. the git SHA
openlens.init({ host: PUBLIC_OPENLENS_HOST, key: PUBLIC_OPENLENS_KEY, release: version });
```

Set `kit.version.name` to the commit in `svelte.config.js` (`process.env.GITHUB_SHA ?? …`). Identify in the root `+layout.svelte`, from the user returned by the layout's `load`:

```svelte
<script>
  import openlens from "@openlens-obs/web";
  export let data;
  $: if (data.user) openlens.identify(data.user.id, { role: data.user.role }); else openlens.reset();
</script>
```

Use `$effect` with Svelte 5.

### Astro

Astro pages are server-rendered, so use the script tag in the base layout. `is:inline` keeps Astro from bundling it:

```astro
---
// src/layouts/Base.astro
const release = import.meta.env.PUBLIC_RELEASE;
---
<script is:inline src="https://lens.example.com/c.js" data-key="pk_…" data-release={release} defer></script>
```

View transitions (`<ClientRouter />`) navigate with the History API, so page views are counted. For logged-in pages, identify in an inline script after the tag, the same way as for server-rendered apps below (`define:vars={{ user }}` passes the user from the frontmatter).

### Remix and React Router 7

```tsx
// app/entry.client.tsx, before hydrateRoot
import openlens from "@openlens-obs/web";
openlens.init({
  host: import.meta.env.VITE_OPENLENS_HOST,
  key: import.meta.env.VITE_OPENLENS_KEY,
  release: import.meta.env.VITE_RELEASE,
});
```

Identify in `app/root.tsx`, from the root loader's user: `useEffect(() => { user ? openlens.identify(user.id, { role: user.role }) : openlens.reset(); }, [user?.id])`.

### Server-rendered apps (Rails, Django, Laravel, Phoenix, Go…)

Use the script tag in the main layout, with `data-release` from the deploy (an env var read by the template). Identify in the same layout when a user is logged in:

```html
<!-- after the c.js tag; deferred scripts run before DOMContentLoaded -->
<script>
  addEventListener("DOMContentLoaded", () =>
    window.openlens?.identify({{ user.id | json }}, { role: {{ user.role | json }} }));
</script>
```

Write the values as JSON with the template engine (`|tojson` in Jinja, `json_script` in Django, `to_json` in Rails, `@json` in Blade), never as raw strings. Call `openlens.reset()` the same way on the page shown after logout. For events that happen on the server (a payment confirmed, a job finished), use a server SDK (Node, Python, Go, Ruby, PHP), or a plain `POST /capture` ([sdk/SERVER.md](../../sdk/SERVER.md)).

## Strict Content Security Policy

If the app sends a `Content-Security-Policy` header (or a `<meta http-equiv>`), allow the OpenLens server, or the SDK is blocked silently: no events, and only a console warning in the browser.

| Directive | Why | Add |
| --- | --- | --- |
| `script-src` | `c.js` (script tag), and the recorder, survey widget and mood check that the SDK loads lazily from the same server (`/sdk/r/…`, `/sdk/s/…` and `/sdk/m/…` from `c.js`, `/r.js`, `/s.js` and `/m.js` from the npm package) | `https://lens.example.com` |
| `connect-src` | events (`/capture`), flags and surveys (`/flags`), replay chunks (`/r`), all sent with `fetch` or `sendBeacon` | `https://lens.example.com` |

Nothing else is needed:
- **No `unsafe-inline` or `unsafe-eval`.** The SDK injects no inline scripts and evaluates nothing.
- **No `img-src`, `worker-src` or `frame-src`.** It uses no images, workers or frames.
- **Survey styles.** The survey card styles itself with a constructable stylesheet inside a shadow root, which `style-src` does not block in current browsers.
- **npm package.** The SDK is bundled with your code, so `script-src` only needs the server for `/r.js` and `/s.js`. Without replay or surveys, `connect-src` alone is enough.

```http
Content-Security-Policy: default-src 'self'; script-src 'self' https://lens.example.com; connect-src 'self' https://lens.example.com
```

- **Nonces with `'strict-dynamic'`:** give the `c.js` tag the page's nonce. The scripts it loads are then trusted through `'strict-dynamic'`, and only `connect-src` needs the host.
- **Proxy through the app's own domain** (next section): `'self'` covers everything, so the CSP needs no change.
- **Check it:**
  1. Open a page with the browser console open: any `Refused to load` or `Refused to connect` line names the missing directive.
  2. Run `openlens-cli verify`.

How to set the header:
- **Next.js:** `headers()` in `next.config.js`.
- **SvelteKit:** `kit.csp` (add the host to `script-src` and `connect-src`).
- **Nuxt:** `nuxt-security`'s `contentSecurityPolicy`.
- **Rails:** `content_security_policy` with `policy.script_src :self, "https://lens.example.com"` and `policy.connect_src :self, "https://lens.example.com"`.
- **Django:** `django-csp`, with `script-src` and `connect-src` in `CONTENT_SECURITY_POLICY` (version 4) or `CSP_SCRIPT_SRC` and `CSP_CONNECT_SRC` (version 3).

## Ad blockers: proxy through the app's domain

Some content blockers drop requests to third-party analytics hosts. That undercounts users, and unevenly: blocker use differs by audience. To avoid it, serve OpenLens under a path of the app's own domain, then point the SDK at that path. CORS and CSP become same-origin as a bonus.

1. **Pick a neutral prefix**, for example `/_l`. Avoid words that block lists match, such as `analytics`, `track`, `collect` or `openlens`.
2. **Forward `/_l/*` to the OpenLens server with the prefix removed:** `/_l/capture` → `https://lens.example.com/capture`. The paths in use are `/c.js`, `/r.js`, `/s.js`, `/sdk/*`, `/capture`, `/flags` and `/r`. Requests are at most 1 MB.
3. **Point the SDK at the prefix:**
   - **script tag:** `<script src="/_l/c.js" data-key="pk_…" defer></script>`. The server is wherever `c.js` came from, prefix included, so no other attribute is needed.
   - **npm:** `openlens.init({ host: "/_l", key: "pk_…" })`. A relative host works, as does `https://app.example.com/_l`.
4. **Check it:** in the browser's network tab, events go to `/_l/capture` on the app's domain. Then run `openlens-cli verify`.

The dashboard and the API stay on the OpenLens domain; only the SDK's traffic goes through the proxy.

**Nginx**

```nginx
location /_l/ {
    proxy_pass https://lens.example.com/;   # the trailing slash strips /_l/
    proxy_set_header Host lens.example.com;
    proxy_ssl_server_name on;
    client_max_body_size 1m;
}
```

**Caddy**

```caddy
handle_path /_l/* {
    reverse_proxy https://lens.example.com {
        header_up Host {upstream_hostport}
    }
}
```

**Traefik** (file provider, or your platform's dynamic configuration)

```yaml
http:
  routers:
    app-lens:
      rule: Host(`app.example.com`) && PathPrefix(`/_l`)
      middlewares: [app-lens-strip]
      service: app-lens
  middlewares:
    app-lens-strip:
      stripPrefix:
        prefixes: [/_l]
  services:
    app-lens:
      loadBalancer:
        passHostHeader: false
        servers:
          - url: https://lens.example.com
```

**Next.js** (`next.config.js`)

```js
module.exports = {
  async rewrites() {
    return [{ source: "/_l/:path*", destination: "https://lens.example.com/:path*" }];
  },
};
```

**Vercel / Netlify** (static hosting)

```json
// vercel.json
{ "rewrites": [{ "source": "/_l/:path*", "destination": "https://lens.example.com/:path*" }] }
```

```text
# netlify: public/_redirects
/_l/*  https://lens.example.com/:splat  200
```

