# Vision: see everything, know what's next, keep it yours

> **See everything. Know what's next. Keep it yours.**

OpenLens is for the apps most people run: a few thousand users or fewer, a small team, coding agents, and no analyst. This page says why it is built the way it is ([D-170](decisions/D-170.md), amended by [D-200](decisions/D-200.md)). How it is used is in [method.md](method.md).

**What is available:** the five parts below (M12 to M16) ship with v0.19, except what the page says is still open. The state of each milestone is in [ROADMAP.md](../ROADMAP.md), and what is missing in [gaps.md](gaps.md).

## Three promises

What serves none of these is not built.

| Promise | What it commits to | How we know we are moving |
| --- | --- | --- |
| **See everything** | What people do, what breaks, what is slow, how they feel, what changed, and whether a person or an agent did it. What OpenLens cannot see, it says. | **Coverage:** the share of real activity captured, times the share the feature map names |
| **Know what's next** | The agent has the numbers to explain, propose and conclude, and the memory of what was tried. A person decides in minutes. | **Time to answer:** from a signal to a decision, and the share of shipped changes with a clear conclusion |
| **Keep it yours** | One binary on your own server, private by default, with nothing to configure, and honest with a few hundred users. | **Footprint and honesty:** under 1 GiB, no required setting, no personal data without a fixed retention, no conclusion reversed later |

OpenLens sends nothing home. We read these measures on our own instances and publish them in the dogfooding report (#472).

Three rules come with the promises:

- **OpenLens measures, the agent judges** ([D-200](decisions/D-200.md)). *Still open:* a few words come from a fixed limit: flag and variant comparisons, feedback themes, and the map health score ([D-218](decisions/D-218.md)).
- **No arbitrary calendar windows.** A period should follow the app's rhythm and traffic. *Still open:* `rhythm` proposes the periods that fit, and changes none by itself. The board reads 7 days (D-161), churn follows `churn_after_days`, and some reads cover 30 days.
- **Product knowledge lives in the feature map.** Agents write it, and it never becomes settings (D-014).

## Who it is for: the 99%

- **Small numbers.** A weekly cohort is a few dozen people, so each person counts and each rate needs its range.
- **No analyst, often no product manager.** A founder or a lead developer decides, with minutes to spare. They need decisions, not dashboards.
- **Close to the users.** The team hears from them all the time. What is missing is the link between what users say and what they do.
- **Different rhythms.** Many tools serve once a week or once a month. Read day by day, they look dead.
- **Coding agents.** Building is nearly free. The risk is to build fast in the wrong direction. Evidence, judgement and memory become scarce.

## Bet 1: the feature map becomes the product's model ([M12](https://github.com/Philippe-arnd/OpenLens/milestone/18))

People do not keep a model of their product current by hand. An agent can, in each pull request. So the map says what the app is, and what it is for:

```yaml
outcomes:                            # what the app should change for its users
  - key: daily-reflection
    name: People reflect on their day, most days
    measure: success:write-entry     # a KPI OpenLens computes
features:
  - key: write-entry
    serves: [daily-reflection]       # the outcome this feature moves
    targets: { completion: 0.8, error_free_sessions: 0.99, lcp_p75_ms: 2500 }
    events: [{ name: entry_tagged, props: [tag_count] }]   # checked as they arrive
    cadence: weekly                  # how often it should serve
    stage: live                      # beta | live | retiring
    says: ["journal", "my day"]      # what users call it
```

- **Outcomes** (#1077): findings, tickets and goals name the outcome behind them.
- **Targets** (#1078): a feature is held to its own bar, not to ours.
- **Events** (#1079): the map is the tracking plan, and OpenLens checks what arrives.
- **Cadence, stage and words** (#1080): a quiet spell is read against what is expected.
- **Handbook** (#1081): it writes itself from the map, and owners read about their features first.
- **Subtraction review** (#1082): what each feature costs against what it gives. When building is nearly free, something must say what to remove.

## Bet 2: How's it going? Users' voice in one tap ([M13](https://github.com/Philippe-arnd/OpenLens/milestone/19))

Behaviour tells what people do, never how they feel. Few people fill in a form. Many answer one question with three answers.

- **The mood check** (#1083) asks after a success or at a quiet moment, never during a task. It is rare, closes in one tap, and never shows to the team or without consent. It is off until a person approves it, because it changes the app's own interface.
- **How people feel** (#1084): a net score with its range, per feature, account and release.
- **Why** (#1085): what unhappy sessions met, against the others.
- **Themes** (#1086): texts grouped by the model you configured. A local model keeps them on your network.
- **Asking the right people** (#1087): a follow-up question to a group chosen by behaviour. The agent also records what a person heard on a call or in support.

The optional text is kept 90 days and read by admins only, like `$feedback` (D-116).

## Bet 3: agents on both sides ([M14](https://github.com/Philippe-arnd/OpenLens/milestone/20))

The agents that build the app read OpenLens before they code and before they merge, not only after a release:

- **Change brief** (#1088): who uses the feature, what hurts, what was tried.
- **Impact before the merge** (#1089): who the change touches, and what to read first after it ships.
- **Decisions inbox** (#1091): options, evidence and advice for a person who has fifteen minutes a week.
- **Standing orders** (#1090): a reaction an admin allowed ahead of time, such as a flag turned off when a rule fires.
- **Product memory and predictions** (#1092): what was tried and refused, with why, and how often predictions come true.
- **Real journeys** (#1093): the paths people take, to turn into end-to-end tests.

Other agents use the app for someone. **Agent visitors** (#1094) counts them apart, says whether they succeed, and lists the controls they cannot name. That list helps accessibility too. *Still open:* an agent that neither signs its requests nor says it is automated counts as a person.

## Fast and honest with a few thousand users ([M15](https://github.com/Philippe-arnd/OpenLens/milestone/21))

- **Compare at any time** (#1095): the range of a difference holds however often it is read, so a clear regression shows early.
- **Control charts for small apps** (#1096): limits follow each period's size.
- **A range on every headline rate** (#1097): an account at 2 of 2 no longer leads a list.
- **The app's rhythm** (#1098): how often people come back, learned from the data.
- **What OpenLens sees** (#1099): the pages served against the pages a browser reported.
- **Evidence budget** (#1100): what the traffic can show about a change, and in how many days. *Not measurable by a test* is a valid answer.

## Everything that happens ([M16](https://github.com/Philippe-arnd/OpenLens/milestone/22))

Each view shows only when its data exists, so an internal tool never sees revenue.

- **AI features** (#1101): whether an answer was accepted, edited, rejected or asked again, per prompt version and model. Prompts and answers are never stored.
- **Recurring revenue** (#1102): new, expansion, contraction, churned and net retention, from the subscriptions the app's server records.
- **Teams that grow** (#1103): invitations and seats, never an invitee's address.
- **Searches with no result, and help asked for** (#1104).
- **The shape of use** (#1105): active days, and who is new, back, stayed or left.

## What we will not do

- **No survey or dashboard builder** (D-014).
- **No synthetic users as evidence.** They can suggest a hypothesis, never settle one.
- **No telemetry home.**
- **No goals on task time.**
- **No LLM tracing, and no stored prompts or answers.**
- **No data warehouse, CDP pipelines or clustering.** It stays one binary on one node.

The sources of these ideas are logged in [clean-room.md](clean-room.md) (2026-12-22). The words are our own.
