# The OpenLens method

OpenLens is a **method for product managers to see everything that happens in a web app and know what to change next**. In most small apps, the product manager is a founder or a lead developer. The software is how the method is carried out. Agents do all the setup, so the PM's first contact is a dashboard that already holds data. Where the method goes next is set by the North Star (D-170), at the end of this page.

## It is DMAIC

The loop below is [DMAIC](https://en.wikipedia.org/wiki/DMAIC), the Six Sigma method for improving a process with data, applied to a web app. Software teams, and now their coding agents, are good at *Improve*. OpenLens exists for the two phases that are usually missing, **Measure** and **Control**, so that a self-improving app knows where it stands and whether a change held.

| DMAIC | Step here | Carried by |
| --- | --- | --- |
| **Define** | 1. Map | the app's agents write it, in `openlens.features.yaml`; OpenLens keeps it |
| **Measure** | 2. Measure | OpenLens: the SDK, the backfill, release and environment on every event |
| **Analyze** | 3. Focus | the agent and the owner, on OpenLens's numbers, differences and sample sizes |
| **Improve** | 4. Act | the app's agents, from a finding to a ticket to a release |
| **Control** | 5. Compare | OpenLens measures before and after, and runs the owner's rules, goals and targets; the agent or the owner judges |

**OpenLens measures, the agent judges** ([D-200](decisions/D-200.md)). OpenLens says what happened, by how much, and how sure that number is. Whether it is good, bad or worth an alert depends on the app, so the owner and their agent decide. This is being built: until the issues listed in D-200 ship, some verdicts, cards and alerts still come from fixed limits, as the pages of this documentation describe.

Control is meant in the Six Sigma sense. A change is read against the normal variation of its metric, so noise is not mistaken for an effect, and a gain that does not hold is seen on the next cycle ([D-108](decisions/D-108.md)).

## The loop

```
   ┌──────────► 1. MAP ──────────► 2. MEASURE ──────────┐
   │      features, success,     one dependency,        │
   │      roles (agent-kept)     backfill, releases     ▼
5. COMPARE                                         3. FOCUS
   release vs release,                         the numbers, then
   env vs env                                  the findings
   ▲                                                    │
   └──────────── 4. ACT ◄───────────────────────────────┘
          change shipped as a release
          (optionally behind a flag)
```

1. **Map.** The app declares what matters in `openlens.features.yaml`, which its agents keep current:
   - its **features**, where each one starts, and its **success event** (the moment the user got value)
   - its **roles**, and how the raw role values map to them

   No map, no insight. Every metric is "per feature" and "per role".
2. **Measure.** One dependency (a script tag or the npm package) captures usage, sessions, errors, Web Vitals, the **environment** and the **release**. History is **backfilled** from the app's own database, so the first day already has months of signal.
3. **Focus.** The home screen gives the numbers and their change. The agent reads them, with every comparison behind them:
   - what makes users stick (features and the *value moment*)
   - where they churn
   - which journeys lead to value
   - which roles use what

   It records what it concludes as **findings**, each with its reason, its priority and a next step. The board shows them in the agent's words, with their date. OpenLens concludes nothing itself (D-200).
4. **Act.** The PM picks a finding. An agent turns it into a change (fix the drop-off step, guide new users to the value moment, surface an unused sticky feature) and ships it as a new release, optionally behind a flag for one role.
5. **Compare.** The board reads the last 7 days against the 7 before, with each release marked on the day it went out (D-161): with a deploy on every merge, a release can last minutes, so time is the axis and releases are change markers on it. A release report compares a release with the 7 days before it, with other days or with another release, on the same KPIs, each with its interval and samples (D-210). What the release did is a finding the owner or their agent records. The period picker reads one release alone. An environment is compared with another the same way. The board says whether the change moved the number. Then the loop starts again.

## Day zero: no human setup

| Step | Who | What happens |
| --- | --- | --- |
| Deploy | Agent (or one command: `docker run`, `helm install`, a panel template) | OpenLens starts with **no required environment variables**. Keys and the admin token generate themselves. |
| Connect | Agent | `openlens-cli init` in the app repo creates the project and writes the capture key into the app's existing config. It adds the SDK, the `identify()` call with the role, and draft `features` and `roles` read from the code. |
| Backfill | Agent | `openlens-cli import` loads users (role, signup, last seen) and past successes (rows in domain tables) from the app's database or an export. |
| Verify | Agent | `openlens-cli verify` sends test events and checks that the round trip, the roles and the feature entry points all work. `openlens-cli features lint` checks the map against the code. |
| Hand over | Agent → PM | `openlens-cli login-link` creates a one-time link, and the agent sends it to the PM. |
| First login | PM | The Focus board, already populated. |

From then on, the app's agents keep the feature map in sync (a rule in the app's own `AGENTS.md`/`CLAUDE.md`). Every deploy tags events with its release.

## What the PM sees, and nothing more

- **A KPI strip**, by role, per environment, over the last 7 days against the 7 before, with the releases of the period marked (or one release, picked):
  - *Users:* DAU/MAU, churn, average session duration, tasks per user
  - *Performance:* error rate, Web Vitals, failed requests
  - *Features:* most and least used, longest tasks
- **Findings**, by the priority their author gave, with when the app was last analysed.
- **Drill-down** from every number to the people, sessions and events behind it.

Everything deeper is for agents: MCP tools, read-only SQL and full exports. The PM asks their agent; the agent asks OpenLens.

Definitions are in [kpis.md](kpis.md). The feature map format is in [schema/features.example.yaml](schema/features.example.yaml).

## Where the method goes next

The North Star, *see everything, know what's next, keep it yours* (D-170), adds to each step. All of this is planned and none of it is available yet; the plan is in [vision.md](vision.md).

| Step | What it gains | Milestone |
| --- | --- | --- |
| 1. Map | What the app is for (outcomes), each feature's quality bar, events, rhythm and stage, and the words users call it by. Agents keep it current. | M12 |
| 2. Measure | How people feel, in one tap; what OpenLens cannot see; the outcomes of AI features, recurring revenue, teams that grow and searches with no result. | M13, M15, M16 |
| 3. Focus | What unhappy sessions have in common; feedback themes; a range on every rate. | M13, M15 |
| 4. Act | A brief before the agent codes, the impact before it merges, the evidence budget and a decisions inbox. | M14, M15 |
| 5. Compare | Verdicts as soon as the evidence is clear, with windows that follow the app's rhythm; control charts for small apps; standing orders; a product memory. | M14, M15 |
