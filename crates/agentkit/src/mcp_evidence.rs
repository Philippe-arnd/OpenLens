//! MCP tools over the `evidence.*` commands (#1095): what the data allow
//! to say, for an agent that concludes itself (D-200). Like every tool,
//! they call the REST API (D-020).

use openlens_mcp::{Effect, ToolSpec};
use serde_json::{Value, json};

use crate::mcp_schema::with;
use crate::{Api, query_value};

const MEASURES: [&str; 6] = [
    "errors",
    "task_completion",
    "not_great",
    "lcp",
    "inp",
    "cls",
];

/// The tools of this module.
pub(crate) fn specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: "evidence_compare",
            effect: Effect::ReadOnly,
            description: "Compare a share before and after a change, as often as you like: the range of the true difference holds at every look, so checking each hour does not raise the false alarm rate. Give `release` (its sessions against the days before it), `flag` with `from` (sessions with it on against the others), or `from` alone (a period against the days before; name `base_from` and `base_to` to choose them, for example to see whether a gain faded). It gives numbers, never a verdict: you conclude.",
            input_schema: json!({"type":"object","properties":with(json!({
            "measure":{"description":"What is counted: sessions with an error, tasks completed (needs a success event in the map), Not great answers, or measurements over the good limit of a Web Vital","type":"string","enum":MEASURES},
            "feature":{"description":"A feature's key: only what happens on it (default: the whole app)","type":"string"},
            "release":{"description":"A release name, as `releases` lists them, compared with the days before it","type":"string"},
            "flag":{"description":"A flag key: sessions with it on against the others, since `from`","type":"string"},
            "from":{"description":"First day of the later side, YYYY-MM-DD. Keep it the same at every look (default for a release: its first day)","type":"string"},
            "to":{"description":"Last day of the later side (default: today, 90 days at most)","type":"string"},
            "base_from":{"description":"First day compared with (default: 28 days before `base_to`)","type":"string"},
            "base_to":{"description":"Last day compared with (default: the day before the change)","type":"string"},
            "effect":{"description":"The size of change that matters to you, as a share: 0.05 is 5 points. Choose it before you look (default: 0.05)","type":"number","minimum":0.001,"maximum":1},
            "false_alarm":{"description":"The share of comparisons without any real difference you accept to see flagged (default: 0.05)","type":"number","minimum":0.001,"maximum":0.5},
            "env":{"type":"string"}
        })),"required":["measure"]}),
        },
        ToolSpec {
            name: "evidence_chart",
            effect: Effect::ReadOnly,
            description: "A control chart: a measure period by period, with the limits of its normal variation learnt from the periods before `from`. For a share the limits follow each period's size, so a quiet week is not mistaken for a change. Use it to tell noise from a change, and to catch a small lasting shift. You choose the period, the baseline and the rules; the answer lists the points outside, the runs and the trends, with the false alarms those rules cost. It gives facts, never a verdict.",
            input_schema: json!({"type":"object","properties":with(json!({
            "measure":{"description":"What is charted: sessions with an error, tasks completed (needs a success event in the map), Not great answers, measurements over the good limit of a Web Vital, or the users active in each period","type":"string","enum":["errors","task_completion","not_great","lcp","inp","cls","active_users"]},
            "feature":{"description":"A feature's key: only what happens on it (default: the whole app)","type":"string"},
            "period_days":{"description":"Days in a period, counted from a Monday (default: what fits the app's `rhythm`, 7 or 28). Days on their own differ by weekday: prefer weeks","type":"integer","minimum":1,"maximum":28},
            "from":{"description":"First day watched, YYYY-MM-DD, such as a release's; the baseline is the periods before it (default: the last 4 periods are watched)","type":"string"},
            "to":{"description":"Last day read (default: yesterday); only whole periods count","type":"string"},
            "baseline":{"description":"Periods in the baseline (default: 12, or fewer when the events do not go back that far)","type":"integer","minimum":4},
            "sigmas":{"description":"Distance of the limits from the centre, in standard deviations (default: 3)","type":"number","minimum":1,"maximum":6},
            "run":{"description":"Also look for this many points in a row on one side of the centre (default: 8; 0: do not)","type":"integer","minimum":0,"maximum":30},
            "trend":{"description":"Also look for this many points in a row that keep rising or falling, such as 6 (default: 0, do not)","type":"integer","minimum":0,"maximum":30},
            "env":{"type":"string"}
        })),"required":["measure"]}),
        },
        ToolSpec {
            name: "measure_ticket",
            effect: Effect::ReadOnly,
            description: "What a recorded ticket's metric did, whenever you want to know: 3 days or 3 months after its release. The days since the release against the days before, its flag's sessions against the others when it has one, and the metric per period. You choose the days. It gives numbers, never a verdict: when they are enough for you, conclude with `record_finding` (kind `ticket`), and revise it if the gain fades.",
            input_schema: json!({"type":"object","properties":with(json!({
            "ticket":{"description":"The ticket's `fp`, as `tickets` gives it","type":"string"},
            "from":{"description":"First day after the change, YYYY-MM-DD (default: the first day of the release that shipped it)","type":"string"},
            "to":{"description":"Last day read (default: today, 90 days at most)","type":"string"},
            "base_from":{"description":"First day compared with (default: 28 days before `base_to`)","type":"string"},
            "base_to":{"description":"Last day compared with (default: the day before `from`)","type":"string"},
            "period_days":{"description":"Days in a period of the chart; 1 for a daily series (default: 7)","type":"integer","minimum":1,"maximum":28},
            "effect":{"description":"The size of change that matters to you, as a share (default: 0.05)","type":"number","minimum":0.001,"maximum":1},
            "false_alarm":{"description":"The share of false alarms you accept (default: 0.05)","type":"number","minimum":0.001,"maximum":0.5}
        })),"required":["ticket"]}),
        },
        ToolSpec {
            name: "evidence_budget",
            effect: Effect::ReadOnly,
            description: "Before you ship a change: what this app's traffic can teach about it. Give the measure it should move, the feature it touches, the size of change you expect and the days you have. For each way to measure it (a flag, with or without people's earlier behaviour taken out, a release, the mood check's answers, reading sessions), the smallest change it would show in those days and the days it needs for yours. Some changes are not measurable by a test here: that is a valid answer.",
            input_schema: json!({"type":"object","properties":with(json!({
                "measure":{"description":"The measure the change should move: sessions with an error, tasks completed (needs a success event in the map), Not great answers, or measurements over the good limit of a Web Vital","type":"string","enum":MEASURES},
                "feature":{"description":"The feature the change touches, by its key (default: the whole app)","type":"string"},
                "effect":{"description":"The size of change you expect, as a share: 0.05 is 5 points (default: 0.05)","type":"number","minimum":0.001,"maximum":1},
                "days":{"description":"The days you have to conclude (default: 28)","type":"integer","minimum":1,"maximum":365},
                "false_alarm":{"description":"The share of comparisons without any real difference you accept to see flagged (default: 0.05)","type":"number","minimum":0.001,"maximum":0.5},
                "power":{"description":"The chance you want to see a real change of that size (default: 0.8)","type":"number","minimum":0.5,"maximum":0.99},
                "rollout":{"description":"The share of people who would get the flag (default: 0.5, the quickest)","type":"number","minimum":0.01,"maximum":0.99},
                "env":{"type":"string"}
            })),"required":["measure"]}),
        },
    ]
}

/// `GET /api/projects/{project}/{read}` with the arguments `keys`, texts
/// and numbers alike.
fn get(c: &dyn Api, args: &Value, read: &str, keys: &[&str]) -> Result<Value, String> {
    let project = args
        .get("project")
        .and_then(Value::as_str)
        .unwrap_or("default");
    let q: Vec<String> = keys
        .iter()
        .filter_map(|k| {
            let v = match args.get(*k)? {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                _ => return None,
            };
            Some(format!("{k}={}", query_value(&v)))
        })
        .collect();
    let path = format!(
        "/api/projects/{}/{read}?{}",
        query_value(project),
        q.join("&")
    );
    let (status, v) = c.call("GET", &path, None)?;
    if (200..300).contains(&status) {
        Ok(v)
    } else {
        Err(crate::api_error(status, &v))
    }
}

/// Run the tool `name`, or `None` when it is not one of [`specs`].
pub(crate) fn call(c: &dyn Api, name: &str, args: &Value) -> Option<Result<Value, String>> {
    Some(match name {
        "evidence_compare" => get(
            c,
            args,
            "evidence/compare",
            &[
                "measure",
                "feature",
                "release",
                "flag",
                "from",
                "to",
                "base_from",
                "base_to",
                "effect",
                "false_alarm",
                "env",
            ],
        ),
        "evidence_chart" => get(
            c,
            args,
            "evidence/chart",
            &[
                "measure",
                "feature",
                "period_days",
                "from",
                "to",
                "baseline",
                "sigmas",
                "run",
                "trend",
                "env",
            ],
        ),
        "measure_ticket" => {
            let Some(ticket) = args.get("ticket").and_then(Value::as_str) else {
                return Some(Err("ticket is needed: the `fp` that `tickets` gives".into()));
            };
            get(
                c,
                args,
                &format!("tickets/{}/measure", query_value(ticket)),
                &[
                    "from",
                    "to",
                    "base_from",
                    "base_to",
                    "period_days",
                    "effect",
                    "false_alarm",
                ],
            )
        }
        "evidence_budget" => get(
            c,
            args,
            "evidence/budget",
            &[
                "measure",
                "feature",
                "effect",
                "days",
                "false_alarm",
                "power",
                "rollout",
                "env",
            ],
        ),
        _ => return None,
    })
}
