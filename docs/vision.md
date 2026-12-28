# Vision: see everything, know what's next, keep it yours

> **See everything. Know what's next. Keep it yours.**
>
> *The product manager's best assistant, for the 99% of web apps, on your own server.*
>
> OpenLens sees everything that happens in your app: every visit, click, task, error, slow page and release, and how people feel about it. It tells you what to do next, briefs your coding agents, and tells you as soon as a change helped or hurt. It is built for the apps most people actually run: a few thousand users or fewer, a small team, coding agents, and no analyst. One binary on your own server, set up by your agents, with nothing to configure.

This page sets out the North Star ([D-170](decisions/D-170.md), 2026-12-22) and the plan that follows from it.

**It was written as a plan.** The first version of M12 to M16 ships in v0.19.0, and OpenLens gives no verdict of its own (D-200): where this page says *verdict*, read the finding the owner or their agent records. What has shipped is listed in [ROADMAP.md](../ROADMAP.md), the [CHANGELOG](../CHANGELOG.md) and each issue. Names on this page are working names: each is settled in its issue, and recorded in [feature-names.md](feature-names.md) when it ships.

## Three promises

Everything OpenLens builds serves one of three promises. Each milestone and each issue names the promise it serves and the measure it moves. What serves none is not built.

| Promise | What it commits to | DMAIC | How we know we are moving |
| --- | --- | --- | --- |
| **See everything** | Nothing that happens in the app stays invisible: what people do, what breaks, what is slow, how they feel, what changed, and who did it, a person or an agent. What OpenLens cannot see, it says. | Define, Measure | **Coverage:** the share of real activity OpenLens captures, times the share the feature map names |
| **Know what's next** | The best assistant a product manager ever had. It explains, ranks, briefs the coding agents, reacts within the day and remembers what worked. A person decides in minutes. | Analyze, Improve, Control | **Time to answer:** the time from a signal to a decision, and the share of shipped changes that get a clear verdict (helped or hurt) |
| **Keep it yours** | One binary on your own server: private by default, with nothing to configure, honest with a few hundred users, and fast enough to react the same day. | all five | **Footprint and honesty:** under 1 GiB, no required setting, no personal data without a fixed retention, no verdict reversed later |

OpenLens sends nothing home. These measures are read on our own dogfooding instances and published in the dogfooding report (#472).

Three rules come with the promises:

- **OpenLens measures, the agent judges** ([D-200](decisions/D-200.md)). OpenLens carries Define and Measure, and runs the rules it is given. Analyze, and the judgement in Control, belong to the agent and the owner. The limits that judged in the code, and the issue that removed each one, are listed in the decision.
- **No arbitrary calendar windows.** Windows follow each app's rhythm and traffic, and a verdict comes as soon as the evidence is clear. The fixed windows in use today stay until M15 replaces each one with its own decision:
  - the board's 7 days (D-161);
  - `churn_after_days`;
  - the 30-day reads.
- **Product knowledge lives in the feature map.** Agents write it and keep it current; it never becomes settings (D-014).

## Who it is for: the 99%

Most web apps are not the ones analytics case studies are written about. They have a few thousand users or fewer: a niche SaaS, an internal tool, a side project that grew. That changes what a product tool must do.

- **Small numbers.** A weekly cohort is a few dozen people. A classic A/B test needs thousands of users to see a small change, so every person and every account counts, and every number needs its range.
- **No analyst, often no product manager.** The person who decides is a founder or a lead developer with minutes to spare, not hours. They need decisions, not dashboards.
- **Close to the users.** A small team hears from its users all the time. What is missing is the link between what users say and what they do.
- **Different rhythms.** Many B2B tools and internal tools serve once a week or once a month, and how often a product's job naturally comes back sets most of its retention. A calendar built for daily apps reads these apps as dead.
- **Coding agents.** Building is now nearly free. The risk moves from building slowly to building fast in the wrong direction. What becomes scarce is evidence, judgement and memory.

## Where we stand

This is where OpenLens stood when the plan was written, before v0.19.0: what it had and what was missing, promise by promise.

| Promise | Already there | Missing |
| --- | --- | --- |
| See everything | <ul><li>Use per feature and role, completed tasks</li><li>Errors with source maps, Web Vitals with their causes, failed requests</li><li>Server routes, runtime and dependencies, uptime and job check-ins</li><li>Releases, replays and frictions</li><li>`$feedback`, micro-surveys, revenue on success events, plans</li></ul> | <ul><li>How people feel, at scale and tied to their sessions</li><li>What OpenLens cannot capture</li><li>Agents visiting the app</li><li>The outcomes of AI features</li><li>Recurring revenue, invitations and seats</li><li>Searches with no result</li></ul> |
| Know what's next | <ul><li>Ranked cards with false discovery control, feature health (D-169)</li><li>Next actions, a drafted ticket the agent files, then its conclusion in the learning log (D-166, D-211)</li><li>Ask, the weekly digest, goals and alerts</li></ul> | <ul><li>The *why*: what each feature is for, and the bar it must meet</li><li>A brief for the agent before it codes, and the impact before it merges</li><li>Immediate, bounded reactions</li><li>A short decision ritual</li><li>A memory of what was tried, and calibrated predictions</li><li>Knowing what to remove</li></ul> |
| Keep it yours | <ul><li>One binary, no required setting, fixed retentions</li><li>A local model for Ask</li><li>The solo audience (D-160), low-confidence verdicts (D-151)</li></ul> | <ul><li>Verdicts as soon as the evidence is clear</li><li>Control charts made for small numbers, and a range on every rate</li><li>Windows set by the app's rhythm</li><li>Knowing what the traffic can teach</li></ul> |

Read through DMAIC, the loop keeps its shape, and each phase gains:

| Phase | Carried by | Today | Planned |
| --- | --- | --- | --- |
| **Define** | The app's agents, in the feature map | The feature map: features, success events, roles, plans, code paths | What the app is for (outcomes), the quality bar of each feature, its events, rhythm and stage, and what users call it (M12) |
| **Measure** | OpenLens | Behaviour, quality, speed, backend, releases, feedback | How people feel in one tap (M13); what OpenLens cannot see (M15); AI features, recurring revenue, teams and searches (M16) |
| **Analyze** | The agent and the owner, on OpenLens's numbers | Ranked cards, frictions, feature health, churn, accounts | What unhappy sessions have in common, feedback themes (M13); a range on every rate (M15) |
| **Improve** | The app's agents | Next actions, then a ticket the agent files, flags with a test | A brief before coding, the impact before merging, a decisions inbox (M14); the evidence budget (M15) |
| **Control** | OpenLens runs the rules; the agent and the owner judge | Release verdicts, control charts, goals, alerts, the learning log | Standing orders and product memory (M14); verdicts as soon as the evidence is clear, charts for small apps (M15) |

## Bet 1: the feature map becomes the product's model ([M12](https://github.com/Philippe-arnd/OpenLens/milestone/18))

No team of people keeps a complete model of its product current: every feature, what it is for, its routes, its code, its events, its quality bar, its owner. Tracking plans go stale as soon as people have to keep them by hand. An agent can keep the map current in every pull request. So the feature map becomes the product's model, and the shared language between the code, the users and the person who decides.

The map already holds:

- features, with their entry points, steps and success event;
- roles, plans and areas;
- `requires`, `server`, `paths` and `renamed_from`;
- `purpose` and `owner`, shown on a feature's page.

It gains the following (working names, each decided in its issue):

```yaml
outcomes:                            # what the app should change for its users
  - key: daily-reflection
    name: People reflect on their day, most days
    measure: success:write-entry     # a KPI OpenLens already computes
features:
  - key: write-entry
    serves: [daily-reflection]       # the outcome this feature moves
    targets: { completion: 0.8, error_free_sessions: 0.99, lcp_p75_ms: 2500 }
    events: [{ name: entry_tagged, props: [tag_count] }]   # wired by the agent, checked live
    cadence: weekly                  # how often it should serve
    stage: live                      # beta | live | retiring
    says: ["journal", "my day"]      # what users call it
```

And it is used everywhere:

- **Outcomes.** Every card, ticket and verdict names the outcome it serves.
- **Targets.** Feature health judges a feature against its own targets when it has them.
- **Events.** The map becomes the tracking plan: OpenLens checks what really arrives.
- **Words.** The words users use help Ask and the grouping of feedback.
- **Handbook.** A handbook writes itself, and owners hear about their features first.
- **Subtraction review.** It sets each feature's effort against its value, and retiring a feature becomes a measured change like any other. Agents make building nearly free, and this review is the counterweight.

Issues:

- the app's outcomes and the features that serve them (#1077);
- quality targets per feature (#1078);
- the map as the tracking plan (#1079);
- cadence, stage and the users' words (#1080);
- the product handbook (#1081);
- the subtraction review (#1082).

## Bet 2: How's it going? Users' voice in one tap ([M13](https://github.com/Philippe-arnd/OpenLens/milestone/19))

Behaviour tells what people do, never how they feel. Few people fill in a form, but many answer one question with three answers. OpenLens asks it, then does what only a tool that also sees the behaviour can do.

```
How's <app> working for you today?     [ Not great ]  [ Okay ]  [ Great ]   ✕
after "Not great":   What got in the way? (optional)  [__________]  [Send]
```

- **It never gets in the way.**
  - It never shows during a task: only after a success, or at a quiet moment.
  - It is rare (a fixed cap per person), never shown to the team, never without consent.
  - It closes in one tap.
- **It is off until the app's team turns it on,** because it changes the app's own interface: the agent proposes it, and a person approves.
- **Each answer is tied** to its session, release, feature, role and account.
- **The optional text is the only new personal data.** It is kept 90 days and read by admins only, like `$feedback` (D-116).

What OpenLens does with the answers:

- **How people feel:** a net score with its range, per release, feature, role and account. A release whose answers drop is flagged within hours, before usage moves.
- **Why they are unhappy:** a card compares the unhappy sessions with the others. Their frictions, errors, slow pages and features point at the cause, with replays to watch and session digests the agent can read.
- **Themes:** texts are grouped by feature, then by theme with the configured model. A local model keeps the texts on the server.
- **Asking the right people:**
  - a follow-up question goes to a cohort chosen by behaviour: those who drop off at a step, an account at risk, someone who just cancelled;
  - the agent records what a person heard on a call, by email or in support, next to the behaviour it explains.

Issues:

- the one-tap check (#1083);
- how people feel (#1084);
- what unhappy sessions have in common (#1085);
- feedback themes (#1086);
- asking the right people (#1087).

## Bet 3: agents on both sides ([M14](https://github.com/Philippe-arnd/OpenLens/milestone/20))

The coding agents that build the app should read OpenLens before they code and before they merge, not only after a release. A change then follows one path:

1. a brief before coding;
2. its impact before merging;
3. a verdict after the release;
4. what was learned, in the product memory.

Meanwhile, more and more people send agents to *use* web apps for them, and those agents are a new kind of visitor.

For the agents that build the app:

- **Change brief.** Before it touches a feature or a set of files, the agent reads:
  - who uses it, and its health and targets;
  - what hurts and what users say;
  - what was tried before;
  - what to watch after the release.
- **Impact before merge.** `openlens-cli impact` runs in the app's CI and reads the files of a pull request. It returns the features they touch and the people, accounts and revenue concerned. It also arms the guardrails that the release verdict will check first.
- **Standing orders.** A person authorises bounded reactions ahead of time, such as turning a flag off when its guardrail breaks or pausing a survey. OpenLens runs them the moment the condition holds, logs them in the audit log and announces them. This is DMAIC's reaction plan, carried out by OpenLens.
- **Decisions inbox.** The few decisions waiting, each with its options, evidence and a recommendation. A person approves, dismisses or asks for more, in fifteen minutes a week.
- **Product memory and predictions.**
  - OpenLens remembers what was tried, what it did, and what was dismissed and why. The agent reads this before it proposes anything.
  - Each change carries a prediction, which its verdict confirms or refutes. We learn whose judgement to trust, and where.
- **Real journeys as tests.** The paths people actually take to reach value are exported as a spec, which the agent turns into end-to-end tests.

For the agents that use the app:

- **Agent visitors.** OpenLens recognises signed agent requests and automation markers. It counts these sessions apart, so the human numbers stay clean, and measures whether the agents succeed. It also lists the controls an agent cannot name, a list that helps accessibility too.

Issues:

- change brief (#1088);
- impact before merge (#1089);
- standing orders (#1090);
- decisions inbox (#1091);
- product memory and predictions (#1092);
- real journeys as tests (#1093);
- agent visitors (#1094).

## Fast and honest with a few thousand users ([M15](https://github.com/Philippe-arnd/OpenLens/milestone/21))

An indicator that moves should get an answer the same day, but never a false one. Fixed windows and fixed sample sizes become fallbacks, and the data decides:

- **Verdicts as soon as the evidence is clear.** Sequential tests can be read at any time. A clear regression shows within the hour, and a gain as soon as it is clear. Watching continues after that: a gain that fades is reported when it fades, not on a calendar date.
- **Control charts for small apps.** Limits follow each period's size, and run rules catch a small, lasting shift early.
- **A range on every rate.** Small groups are pulled toward the mean before ranking, so an account at 2 of 2 no longer tops a list.
- **The app's rhythm.** OpenLens learns how often the app and each feature naturally serve, then uses that rhythm to define *active*, churn and every window.
- **What OpenLens cannot see.** Every number shows its capture coverage. OpenLens compares the pages the server served with the page views the browser saw, and accounts for consent, blockers, old SDKs and sampling.
- **Evidence budget.** For each change, OpenLens says what the app can learn with its traffic, and the fastest honest way to learn it. That can be:
  - a flag test with variance reduced from each person's past activity;
  - a release verdict;
  - the one-tap answers;
  - qualitative evidence.

Issues:

- sequential verdicts (#1095);
- control charts for small apps (#1096);
- a range on every rate (#1097);
- the app's rhythm (#1098);
- capture coverage (#1099);
- evidence budget (#1100).

## Everything that happens ([M16](https://github.com/Philippe-arnd/OpenLens/milestone/22))

These views are shown only when their data exists, so an internal tool never sees a revenue view.

- **AI features.** OpenLens records whether an answer was accepted, edited, rejected or generated again, and judges a prompt or model change like a release. It never stores prompts or answers.
- **Recurring revenue (SaaS).** From the billing events a server SDK sends: new, expansion, contraction, churned, and net revenue retention.
- **Teams that grow.** Invitations, seats and team activation, without ever storing an invitee's address.
- **Searches with no result, and help needed.** Both are counted as frictions.
- **The shape of use.** The active-days curve, and growth accounting: new, plus those who came back, minus those who left.

Issues:

- AI features' outcomes (#1101);
- recurring revenue (#1102);
- teams that grow (#1103);
- searches and help (#1104);
- the shape of use (#1105).

## What we will not do

- **No survey or dashboard builder** (D-014). OpenLens asks one question, and its questions come from behaviour.
- **No synthetic users as evidence.** They can suggest hypotheses, but never settle one.
- **No telemetry home.** The promises' measures come from our own instances.
- **No goals on task time.**
- **No LLM tracing, and no stored prompts or answers.** OpenLens measures what AI features change for users, not how the model works.
- **No data warehouse, CDP pipelines or clustering.** It stays one binary on one node.

## Sources

The ideas behind this page are logged source by source in [clean-room.md](clean-room.md) (2026-12-22). They cover:

- product discovery and outcomes;
- HEART, AARRR and Lean Analytics;
- retention, activation and the natural frequency of use;
- Jobs to be Done;
- experiments at low traffic, and statistics for small samples;
- decision quality and calibration;
- Six Sigma's Define, Measure and Control tools;
- work from 2025 and 2026 on AI interviews, synthetic users, agentic analytics, AI feature metrics and signed agents.

Only ideas were taken from them: the words on this page are our own.
