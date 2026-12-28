# Known gaps

What is missing or behaves differently from what a user might expect. The UI and the CLI point here when they say "not available yet". Each gap with a plan has a backlog issue.

- **Freshness:** events show on the board within about 10 seconds. The server flushes its write-ahead log to Parquet every 10 s, or every 50,000 events, whichever comes first.
- **One node:** one process with a local disk (the WAL and SQLite have a single writer). On Kubernetes this means one replica with a persistent volume. S3 holds a copy of closed days, not shared storage; with the opt-in cold tier, it becomes the only copy of days older than 120 days (D-032).
- **npm:** `@openlens-obs/web` and `@openlens-obs/node` are published from v0.8.0 on (`.github/workflows/npm.yml`, #156). Use the script tag (`/c.js`) or a git dependency before that.
- **Web only:** no native mobile SDK. Server-side events go through the Node, Python, Go, Ruby or PHP client, or `POST /capture`.
- **Users are identified people.** DAU/WAU/MAU, retention and cohorts count users who called `identify`; visitors who never logged in are shown apart ("not logged in"). A project that never identifies anyone counts every visitor.
- **Session cut at UTC midnight:** the SDK starts a new session when the UTC day changes, a fixed rule (projects own no zone). KPI days and weeks follow the reader's browser zone, UTC in the API and for what has no reader (D-137).
- **Funnels** come from the feature map's declared steps. There is no funnel builder by design (D-014): agents run ad hoc funnels with `sql`.
- **Journeys** look at the day before a user's first success only, and are made of features: pages without a feature are not shown (D-059).
- **Insights need history and size:** cards wait for at least 8 users per compared group, and retention-based cards for users older than the churn window. Backfill (`openlens-cli import`) fills the history gap on day one.

## Planned

The vision ([vision.md](vision.md), D-170) plans to close these gaps. Each one has its milestone and its issues.

- **How people feel is not measured at scale** (M13, #1083–#1087). `$feedback` and the one-question survey exist. But nothing asks everyone in one tap, and the answers are not compared with the sessions they come from.
- **What OpenLens cannot see is not reported** (M15, #1099). Blockers, refused consent and old SDK versions are invisible, and no number shows its capture coverage.
- **Fixed windows** (M15, #1095, #1096, #1098). Whatever the app's rhythm:
  - the board reads 7 days (D-161);
  - control charts read 8 weeks, and tickets are checked after 14 days (D-108);
  - churn follows `churn_after_days`.

  Verdicts also wait for a fixed sample or a fixed date, not for clear evidence.
- **Rates come without their range** (M15, #1097), and a small group can top a ranking.
- **The feature map says what the app is, not what it is for** (M12, #1077–#1082). It has no outcomes, quality targets, declared events, cadence or stage.
- **Agents read OpenLens after a release** (M14, #1088–#1093). They do not read it before they code or merge, and they cannot react to a breach without a person.
- **Some browsing agents still count as people** (#1094, D-233). An agent that signs its requests, or whose browser says it is automated, is counted apart. One that does neither looks like an ordinary browser: it counts as the person it acts for, or as a visitor.
- **Not captured yet** (M16, #1101–#1105): the outcomes of AI features, recurring revenue, invitations and seats, searches with no result, and the shape of use.
