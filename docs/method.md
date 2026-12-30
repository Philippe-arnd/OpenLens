# The OpenLens method

See what happens in a web app, decide what to change, and learn whether it worked. It is [DMAIC](https://en.wikipedia.org/wiki/DMAIC), the Six Sigma loop for improving with data, shared between three parties ([D-200](decisions/D-200.md)):

**OpenLens measures. The agent analyses and judges. The person decides.**

![The DMAIC loop, and who acts at each step. Define: the agent writes the feature map, the person sets the goals. Measure: OpenLens. Analyse: the agent records a finding with its reason. Improve: the person approves, the agent builds. Control: OpenLens measures again, the agent concludes. Then the loop starts again at Define.](img/dmaic.svg)

| Step | OpenLens | The agent | The person |
| --- | --- | --- | --- |
| **Define** | keeps the feature map and the goals | writes the map from the code | sets goals and targets |
| **Measure** | gives numbers, their range and sample, and what it cannot see | wires the app | |
| **Analyse** | gives every comparison made | compares, records a finding | reads it, or records one |
| **Improve** | drafts the ticket, shows what a change touches | proposes, predicts, then builds | approves, asks for more, or dismisses |
| **Control** | measures again, runs the rules, remembers | concludes on the change | agrees the rules |

OpenLens does not decide whether a number is good, bad or enough: no limit fits every app. [A few exceptions](vision.md#three-promises) are left.

## What starts the loop

**Nothing wakes the agent**: OpenLens starts no analysis. Run your agent on a schedule (its own scheduler, cron or CI) and after each release, from the deploy job. The [analysis guide](agents/analyze.md#rhythm) has the command.

The board says when the app was last analysed and by whom, or *Not analysed yet*.

## The five steps

The example is an invoicing app, with made-up numbers. Its limits are its owner's choice, not a rule.

### 1. Define: what is value here?

The **feature map** (`openlens.features.yaml`) lists the app's features, the **success event** of each (the moment the user got what they came for), the roles, and the outcomes the features serve. The agent drafts it from the code and updates it with the code. The owner sets a feature's `targets`, and the app's goals on the *Goals* page or through the agent (`set_goal`).

> The agent maps `send-invoice`, with the success event `invoice_sent`. The owner sets the target: 70% of the sessions that start an invoice send it.

### 2. Measure: what really happens?

One script or package captures use, errors and speed, each event with its role, release and environment. An import from the app's database adds the history. [Definitions](kpis.md) are fixed. Each headline rate has its 95% range, and `capture_coverage` says which share of the pages served a browser reported (unknown without a server SDK).

> `feature_health`: completion is 58%, range 55% to 61%, over 1,180 sessions. The target is missed. Browsers reported 94% of the pages, so the number can be read.

### 3. Analyse: why?

The agent reads what is known (`findings`, `learnings`, `goals`), compares (`insights`, `frictions`, `release_report`) and looks for another explanation. It then calls `record_finding` with a conclusion, a reason, a priority and a next step. OpenLens adds the numbers, the author and the date, and the board shows it in the agent's words. **Not enough evidence is a conclusion too.**

> In 72 of 300 recorded sessions, *Send* is clicked and nothing happens. In the three the agent reads, the client has no email address. No release touched the feature. Finding: *painful*, priority high, "Ask for the address in the form".

### 4. Improve: what do we change?

The finding enters **Next actions**, the inbox of decisions, shown five at a time. With `propose_action` the agent adds options with their cost, its advice, and a **prediction**. The person approves, asks for more evidence, or dismisses with a reason. They can undo an approval until its issue is recorded, and a dismissal while it lasts.

`evidence_budget` says beforehand whether the traffic can show the change. The agent reads `change_brief` before it codes, and `change_impact` before the merge: who the change touches, and what to read first afterwards. It files the ticket with its own tools and records the link (`record_ticket`). OpenLens files nothing.

> Two options: ask for the address in the form (half a day), or explain why *Send* does nothing (an hour). The agent advises the first and predicts 8 points more, 70% sure. The owner approves.

### 5. Control: did it work, and does it hold?

`release_report` compares the release with the days before it. `measure_ticket` measures the change again on request, after three days or three months. **A finding concludes**, and settles the prediction. If the gain fades, the agent revises it.

In between, OpenLens alerts on facts (the app is down, a job failed, a goal's guardrail is breached…) and on the **alert rules** agreed with the owner. An admin may also allow a **standing order**: when a rule fires, OpenLens switches off a flag, a survey or the mood check. The events of an app come in with its public key, so anyone who has it can send some that make the rule fire: allow only what may safely be switched off. `learnings` keeps what was tried, concluded and refused, for the next proposal.

> A month later: 67% of 1,240 sessions, against 58% of 1,180. The difference is 9 points, interval 3 to 15. Finding: *improved*. The owner agrees a rule: warn below 60%. The target is 70%, so the loop starts again.

## Day zero: no human setup

| Step | Who | What happens |
| --- | --- | --- |
| Deploy | Agent, or one command | No variable is required. Keys and the admin token generate themselves. |
| Connect | Agent | `openlens-cli init` creates the project. The agent adds the SDK and `identify()` with the role, and drafts the feature map. |
| Backfill | Agent | `openlens-cli import` loads users and past successes from the app's database or an export. |
| Verify | Agent | `openlens-cli verify` checks the round trip, the roles and each feature's events. `openlens-cli features lint` checks the map against the code. |
| Agree the alerts | Both | The agent proposes rules and sets those the person confirms. Optional. |
| First login | Person | The Focus board already holds data. |

`openlens-cli rules` prints the block to add to the app's `AGENTS.md`: keep the map current, record each release, analyse, conclude.

The person sees the Focus board, *Next actions*, and the people, sessions and events behind each number. The rest is for agents: MCP tools, read-only SQL and exports. You ask your agent, and it asks OpenLens.

The dashboard's footer calls the same five steps *map → measure → focus → act → compare*. The plan behind the method is in [vision.md](vision.md).
