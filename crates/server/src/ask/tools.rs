//! The tools of Ask: what each is for, as the model reads it, and running
//! one. Moved out of ask.rs as is (#1434).

use openlens_engine::commands::Error as CommandError;

use super::tsv::tsv;
use super::*;
use crate::llm::{Call, Tool};

pub(super) fn tools() -> Vec<Tool> {
    let obj = |props: Value, req: &[&str]| json!({ "type": "object", "properties": props, "required": req });
    vec![
        Tool {
            name: "kpi",
            description: "Headline KPIs for the last 30 days (users, sessions, bounce, errors) and per release, optionally for one canonical role.",
            schema: obj(json!({ "role": { "type": "string" } }), &[]),
        },
        Tool {
            name: "insights",
            description: "Comparisons between two groups (who stayed, funnel steps, roles, flags, releases), the least likely by chance first: both sizes, the difference, its 95% interval and its p-value. Among many comparisons some look unlikely by chance alone, and none is a cause.",
            schema: obj(json!({}), &[]),
        },
        Tool {
            name: "findings",
            description: "What the owner and their agent concluded about releases, tickets, features and the app, by the priority they gave, with why, the next step, who and when, and when the app was last analysed. OpenLens itself concludes nothing: without a finding, give the numbers and say that it was not analysed.",
            schema: obj(json!({}), &[]),
        },
        Tool {
            name: "feature_context",
            description: "One feature in depth: definition, health findings, users and success by role, top pages, adoption ladder.",
            schema: obj(json!({ "key": { "type": "string" } }), &["key"]),
        },
        Tool {
            name: "errors",
            description: "Top error groups of the last 30 days with users, sessions and releases.",
            schema: obj(json!({}), &[]),
        },
        Tool {
            name: "sql",
            description: "Read-only SQL (DataFusion) on table `events` (event, timestamp, path, feature, role, plan, release, environment, flags, date). Count people with count(DISTINCT user_key) and sessions with count(DISTINCT session_key), the only use of these keys. Aggregate: GROUP BY or count/sum/avg; groups of fewer than 5 people are left out, and over several days those measured with a daily id count as many as on an average day: a missing group may be small, not empty; ask about a shorter time or a wider group. Functions give numbers or times: GROUP BY a column to read its values. No subquery, no window function. Prune with date >= 'YYYY-MM-DD'. 20 rows shown.",
            schema: obj(json!({ "query": { "type": "string" } }), &["query"]),
        },
        Tool {
            name: "vitals",
            description: "Web Vitals (LCP, INP, CLS, FCP, TTFB), last 7 days: what each means for a visitor, p75, rating, thresholds, the pages with the most slow measurements, the elements most often behind them, p75 per device, the part that takes the most time with its share and sample, and what is known to help. State the numbers and their samples; the causes listed are possible, not measured.",
            schema: obj(json!({}), &[]),
        },
        Tool {
            name: "goals",
            description: "Goals and objectives with their status.",
            schema: obj(json!({}), &[]),
        },
        Tool {
            name: "propose_goal",
            description: "Propose a goal (the person confirms it): kpi key (error_rate, bounce_rate, avg_secs, task_completion, stickiness, dau, mau, success:<feature>), target in KPI units (a share as 0-1), deadline YYYY-MM-DD.",
            schema: obj(
                json!({ "kpi": { "type": "string" }, "target": { "type": "number" }, "deadline": { "type": "string" } }),
                &["kpi", "target", "deadline"],
            ),
        },
        Tool {
            name: "propose_flag",
            description: "Propose a change to an existing feature flag (the person confirms it): switch it on or off and/or set its rollout percentage.",
            schema: obj(
                json!({ "key": { "type": "string" }, "enabled": { "type": "boolean" }, "rollout": { "type": "integer", "minimum": 0, "maximum": 100 } }),
                &["key"],
            ),
        },
    ]
}

/// What a command's refusal or failure reads as in a tool result: a
/// refusal's own words, else `error: …`.
fn failed(e: &CommandError) -> String {
    match e {
        CommandError::Invalid(m) => m.clone(),
        e => format!("error: {e}"),
    }
}

/// Run one tool: (result text, evidence). Each tool is an engine command
/// (`ask.*`, `flags.list`, #508); this writes its output for the model.
pub(super) async fn run_tool(
    state: &AppState,
    p: &openlens_meta::Project,
    user: &str,
    admin: bool,
    c: &Call,
) -> (String, Option<(String, String)>) {
    // Ask counts days in UTC (D-137), whoever asks.
    let caller = Caller::default();
    let arg = |k: &str| c.args.get(k).and_then(Value::as_str).map(str::to_owned);
    let project = ask_cmd::ProjectInput {
        project: p.id.clone(),
    };
    let base = format!("/p/{}", p.id);
    match c.name.as_str() {
        "kpi" => {
            let input = ask_cmd::BoardInput {
                project: p.id.clone(),
                role: arg("role"),
            };
            match ask_cmd::Board::run(state, &caller, input).await {
                Ok(b) => (kpi::table(&b), Some(("Focus board".into(), base))),
                Err(e) => (failed(&e), None),
            }
        }
        "insights" => {
            let input = ask_cmd::BoardInput {
                project: p.id.clone(),
                role: None,
            };
            match ask_cmd::Board::run(state, &caller, input).await {
                Ok(b) => {
                    let mut t = String::from(
                        "kind\tabout\tmeasure\tgroup\tvalue\tn\tagainst\tvalue\tn\tdifference\t95% interval\tp",
                    );
                    for c in b.comparisons().iter().take(MAX_ROWS) {
                        t.push_str(&format!(
                            "\n{}\t{}\t{} ({})\t{}\t{:.3}\t{}\t{}\t{:.3}\t{}\t{}\t{}\t{}",
                            c.kind,
                            c.subject,
                            c.measure,
                            c.unit,
                            c.a.who,
                            c.a.value,
                            c.a.n,
                            c.b.who,
                            c.b.value,
                            c.b.n,
                            c.difference
                                .map_or_else(|| "not computed".to_owned(), |d| format!("{d:+.3}")),
                            c.interval.map_or_else(
                                || "not computed".to_owned(),
                                |(lo, hi)| format!("{lo:+.3} to {hi:+.3}")
                            ),
                            c.p.map_or_else(|| "not computed".to_owned(), |p| format!("{p:.3}"))
                        ));
                    }
                    (t, Some(("Comparisons".into(), base)))
                }
                Err(e) => (failed(&e), None),
            }
        }
        "findings" => {
            let env = openlens_engine::releases::PRODUCTION;
            let (meta, id) = (state.meta.clone(), p.id.clone());
            let read = tokio::task::spawn_blocking(move || {
                openlens_engine::analysed::read(&meta, &id, env)
            })
            .await;
            let Ok(a) = read else {
                return ("the findings could not be read".into(), None);
            };
            (
                findings::text(&a, chrono::Utc::now()),
                Some(("Findings".into(), base)),
            )
        }
        "feature_context" => {
            let Some(k) = arg("key") else {
                return ("no feature map, or no key".into(), None);
            };
            let input = ask_cmd::FeatureInput {
                project: p.id.clone(),
                key: k.clone(),
            };
            match ask_cmd::Feature::run(state, &caller, input).await {
                Ok(Some(ctx)) => {
                    let key = ctx.definition.as_ref().map_or(k.clone(), |d| d.key.clone());
                    (
                        fit::feature(&ctx),
                        Some((
                            format!("Feature {k}"),
                            format!("{base}/features/{}", openlens_ui::url_enc(&key)),
                        )),
                    )
                }
                Ok(None) => (format!("no feature `{k}`"), None),
                Err(e) => (failed(&e), None),
            }
        }
        "errors" => match ask_cmd::Errors::run(state, &caller, project).await {
            Ok(g) => {
                let mut t = String::from("error\tcount\tusers\tsessions\tlast_seen\ttop_release");
                for e in g.iter().take(MAX_ROWS) {
                    t.push_str(&format!(
                        "\n{}\t{}\t{}\t{}\t{}\t{}",
                        e.sample
                            .chars()
                            .take(100)
                            .collect::<String>()
                            .replace(['\t', '\n'], " "),
                        e.count,
                        e.users,
                        e.sessions,
                        e.last_seen,
                        e.releases.first().map_or("", |r| r.0.as_str())
                    ));
                }
                (t, Some(("Errors".into(), format!("{base}/errors"))))
            }
            Err(e) => (failed(&e), None),
        },
        "sql" => {
            let Some(q) = arg("query") else {
                return ("a query is required".into(), None);
            };
            let input = ask_cmd::SqlInput {
                project: p.id.clone(),
                query: q.clone(),
            };
            match Box::pin(ask_cmd::Sql::run(state, &caller, input)).await {
                Ok(found) => (tsv(&found), Some(("SQL".into(), q))),
                Err(e) => (failed(&e), None),
            }
        }
        "vitals" => match ask_cmd::Vitals::run(state, &caller, project).await {
            Ok(v) => (fit::vitals(&v), Some(("Web Vitals".into(), base))),
            Err(e) => (failed(&e), None),
        },
        "goals" => match goals::table(state, &p.id).await {
            Ok(t) => (t, Some(("Goals".into(), format!("{base}/goals")))),
            Err(e) => (failed(&e), None),
        },
        "propose_goal" | "propose_flag" => {
            if !admin {
                return ("refused: only admins can change goals and flags; tell the person to ask an admin".into(), None);
            }
            let (desc, action) = if c.name == "propose_goal" {
                let (Some(kpi), Some(target), Some(deadline)) = (
                    arg("kpi"),
                    c.args.get("target").and_then(Value::as_f64),
                    arg("deadline"),
                ) else {
                    return ("kpi, target and deadline are required".into(), None);
                };
                (
                    format!("New goal: {kpi} → {target} by {deadline}"),
                    json!({ "kind": "goal", "kpi": kpi, "target": target, "deadline": deadline }),
                )
            } else {
                let Some(key) = arg("key") else {
                    return ("key is required".into(), None);
                };
                let input = flags_cmd::ListInput {
                    project: p.id.clone(),
                };
                let flags = match flags_cmd::List::run(state, &caller, input).await {
                    Ok(f) => f,
                    Err(e) => return (failed(&e), None),
                };
                let Some(listed) = flags.iter().find(|x| x.flag.key == key) else {
                    return (format!("no flag `{key}`"), None);
                };
                let old = &listed.flag;
                let enabled = c.args.get("enabled").and_then(Value::as_bool);
                let rollout = c.args.get("rollout").and_then(Value::as_u64);
                let rollout = rollout.map(|r| u8::try_from(r.min(100)).unwrap_or(100));
                if enabled.is_none() && rollout.is_none() {
                    return ("give enabled, rollout or both".into(), None);
                }
                let on = |x: bool| if x { "on" } else { "off" };
                (
                    format!(
                        "Flag {key}: {} → {}, rollout {}% → {}%",
                        on(old.enabled),
                        on(enabled.unwrap_or(old.enabled)),
                        old.rollout,
                        rollout.unwrap_or(old.rollout)
                    ),
                    // Only what is proposed, and the flag it was made on
                    // (D-351).
                    json!({ "kind": "flag", "key": key, "enabled": enabled,
                        "rollout": rollout, "seen": listed.mark }),
                )
            };
            let token = crate::short_hash(&format!(
                "{}{}{}",
                p.id,
                action,
                chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
            ));
            state.caches.ask_pending.insert(
                token.clone(),
                Pending {
                    project: p.id.clone(),
                    user: user.to_owned(),
                    action,
                    at: Instant::now(),
                },
            );
            (
                format!("proposed, waiting for the person to confirm: {desc}"),
                Some((format!("pending:{token}"), desc)),
            )
        }
        other => (format!("no tool `{other}`"), None),
    }
}
