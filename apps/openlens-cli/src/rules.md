## Product analytics (OpenLens)

### Keep the feature map current

- The app's features, success events and roles are declared in `openlens.features.yaml`.
- When you add, rename or remove a user-facing feature, update that file in the same change:
  its entry points (its `entry` routes and the `data-feature` attribute on its main control),
  its `paths` (globs of its code from the repository root, like `src/export/**`) and its
  `success` event. Add `data-feature="<key>"` to the feature's main control.
- When you move, add or delete code, keep the `paths` of the features it belongs to current:
  each release's changed files are matched against them to say which features it touched.
- When you add, rename or remove an `openlens.track()` call, update its feature's `events:` in the
  same change: the event's name as the code sends it, `props` (its property names) and `required`
  (those every one must carry). `openlens-cli features lint` warns when a declared event is not in
  the code, and map health says when one stops arriving. Property names only, never a value.
- When a person decides to retire a feature, retire it as a measured change rather than deleting it
  at once: set its `stage: retiring`, hide it while the flag `retire-<key>` is on, roll that flag out
  to a share of users, and record its ticket (`ticket_draft` with kind `retire`). Remove the feature,
  its code and the flag once a finding on that ticket says that nothing got worse. The MCP tool
  `subtraction_review` sets what each feature costs against what it gives; never remove a feature on
  it alone.
- Never turn on the mood check (the SDK asking users "How's it going today?") yourself: it changes
  what the app's users see. Propose it with `request_approval` (command `mood.set`), and a person
  approves it. `mood` says whether it is on.
- When you add or rename a user role, map its raw value under `roles:`.
- If the app sells plans and sends `plan` to `identify()`, keep `plans:` current like `roles:`:
  the canonical plans from lowest to highest, each with the raw values the code uses under `match`,
  and `paid: false` on the free plan (`paid` defaults to true). When you add or rename a plan, map it there.
- Run `openlens-cli features lint --src .` before committing, then `openlens-cli features push` on deploy.
- The MCP tool `suggested_features` lists pages and `data-feature` values used in production that
  no feature claims, each with a proposed entry; `set_feature` adds or updates one entry. Write the
  map it returns to `openlens.features.yaml` and commit it: the file stays the source of truth.

### Read the change brief first

- Before you change a mapped feature, call the MCP tool `change_brief` with its key or the files you
  will touch (or `openlens-cli brief <files>`): who uses it, where people struggle, what was already
  tried, and what the release will be compared on. When it lists a file under `unmatched`, add its
  folder to the `paths` of the feature it serves.

### Keep releases measured

- The deploy step runs `openlens-cli release` (or the `openlens-release` GitHub Action) after the
  build, with the same release name the SDK sends. Do not remove it.
- After each deploy, read `release_report` through the OpenLens MCP server. OpenLens gives numbers and
  no verdict: say what they mean with `record_finding` (`kind: release`; `not_enough_evidence` is an
  answer). When it regressed, fix the cause or roll back, and say so in the change that follows. Do
  not ship further features on top of a regressed release.
- Read the MCP tool `stale_flags`: it gives, per settled flag, the page views that still carry it.
  Remove those nobody needs any more: the flag in OpenLens
  (`openlens-cli flags delete <key>`) and its `isEnabled` branch in the code, keeping the path users
  now get (on for everyone) or dropping it (off).
- `openlens-cli verify` lists the release layers that are active; keep them all active.

### Analyse, then record what you conclude

- OpenLens measures and concludes nothing, and nothing wakes you: analyse on a schedule and after each
  release. The method: https://github.com/Philippe-arnd/OpenLens/blob/main/docs/agents/analyze.md
- Before: read the MCP tools `findings`, `goals` and `alert_rules`. Ask the owner what matters when
  nothing says it.
- While reading: compare like with like, look at the sample and the interval of each number, count how
  many things you compared, and look for another explanation. No threshold fits every app.
- Record each conclusion with `record_finding`: what you compared, the sample sizes, what else could
  explain it. `not_enough_evidence` is an answer. Revise it with its `id` when the facts change.

### Keep the alert rules true

- The rules that warn the team are read with the MCP tool `alert_rules` and changed with
  `set_alert_rule`. You may change them alone, always with the reason. Read `view: history` first:
  a value the owner chose is theirs, so ask before you move it.
- When a change adds an action that must never fail, or a rule fires for nothing, propose a rule or a
  new value from the app's own numbers (`view: drafts`, `view: replay`). Never invent one: without an
  answer from the owner, it stays a draft. A rule that fires without anyone acting is a rule to change.

### Privacy

- Never send names, emails or content to OpenLens: ids, roles, plans and event names only.
