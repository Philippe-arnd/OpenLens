# Known gaps

What is missing or behaves differently from what a user might expect. The UI and the CLI point here when they say "not available yet". Each gap with a plan has a backlog issue.

- **Freshness:** events show on the board within about 10 seconds. The server flushes its write-ahead log to Parquet every 10 s, or every 50,000 events, whichever comes first. A board that takes more than 2.5 s to compute is computed less often, and gives the time of its numbers when they are over a minute old and newer events are not in them yet (D-264). The numbers that take long to count, such as the people of the last 30 days, can be up to an hour old on a large app (D-266).
- **One node:** one process with a local disk (the WAL and SQLite have a single writer). On Kubernetes this means one replica with a persistent volume. S3 holds a copy of closed days, not shared storage; with the opt-in cold tier, it becomes the only copy of days older than 120 days (D-032).
- **npm:** `@openlens-obs/web` and `@openlens-obs/node` are published from v0.8.0 on (`.github/workflows/npm.yml`, #156). Use the script tag (`/c.js`) or a git dependency before that.
- **Web only:** no native mobile SDK. Server-side events go through the Node, Python, Go, Ruby or PHP client, or `POST /capture`.
- **Users are identified people.** DAU/WAU/MAU, retention and cohorts count users who called `identify`; visitors who never logged in are shown apart ("not logged in"). A project that never identifies anyone counts every visitor.
- **Session cut at UTC midnight:** the SDK starts a new session when the UTC day changes, a fixed rule (projects own no zone). KPI days and weeks follow the reader's browser zone, UTC in the API and for what has no reader (D-137).
- **Funnels** come from the feature map's declared steps. There is no funnel builder by design (D-014): agents run ad hoc funnels with `sql`.
- **Journeys** look at the day before a user's first success only, and are made of features: pages without a feature are not shown (D-059).
- **Insights need history:** `insights` gives every comparison with its sizes and its interval, wide when the groups are small (D-218). Those on retention need users older than the churn window. Backfill (`openlens-cli import`) fills the history gap on day one.

## Partly closed

v0.19.0 closed most of the gaps the vision ([vision.md](vision.md), D-170) listed. What is left:

- **Fixed windows.** The app's rhythm is measured (#1098, D-226), and it changes no window by itself:
  - the pages read 28 whole days (D-373);
  - churn follows `churn_after_days`.
- **Some browsing agents still count as people** (#1094, D-233). An agent that signs its requests, or whose browser says it is automated, is counted apart. One that does neither looks like an ordinary browser: it counts as the person it acts for, or as a visitor.
