//! `openlens-cli evidence` (#1095, #1096, #1100): what the data allow to say,
//! through the REST API, as the MCP `evidence_*` tools read it. It prints
//! numbers and never a verdict.

use clap::Subcommand;
use openlens_agentkit::query_value;

use crate::{Client, out};

#[derive(Subcommand, Debug)]
pub(crate) enum EvidenceCmd {
    /// A share before and after a change, with the range of the true
    /// difference: it holds however often you look.
    Compare(CompareArgs),
    /// A control chart (#1096): a measure per period, the limits of its
    /// normal variation, and what the rules cost in false alarms.
    Chart(ChartArgs),
    /// What a recorded ticket's metric did (#1146), over the days you
    /// choose: before and after its release, on its flag, period by period.
    Ticket(TicketArgs),
    /// What the traffic can teach about a change before it ships (#1100):
    /// for each way to measure it, the smallest change it shows and the
    /// days it needs.
    Budget(BudgetArgs),
}

/// The arguments of `openlens-cli evidence compare`.
#[derive(clap::Args, Debug)]
pub(crate) struct CompareArgs {
    /// Project id.
    #[arg(long, default_value = "default")]
    project: String,
    /// errors, task_completion, not_great, lcp, inp or cls.
    #[arg(long)]
    measure: String,
    /// A feature's key: only what happens on it.
    #[arg(long)]
    feature: Option<String>,
    /// A release, against the days before it.
    #[arg(long, conflicts_with = "flag")]
    release: Option<String>,
    /// A flag: the sessions with it on against the others, since --from.
    #[arg(long, requires = "from")]
    flag: Option<String>,
    /// First day of the later side (YYYY-MM-DD). Keep it the same at
    /// every look.
    #[arg(long, required_unless_present = "release")]
    from: Option<String>,
    /// Its last day (default: today).
    #[arg(long)]
    to: Option<String>,
    /// First day compared with (default: 28 days before --base-to).
    #[arg(long)]
    base_from: Option<String>,
    /// Last day compared with (default: the day before the change).
    #[arg(long)]
    base_to: Option<String>,
    /// The size of change that matters to you: 0.05 is 5 points.
    #[arg(long)]
    effect: Option<f64>,
    /// The rate of false alarms you accept (default: 0.05).
    #[arg(long)]
    false_alarm: Option<f64>,
    /// The environment (production when absent).
    #[arg(long)]
    env: Option<String>,
}

/// The arguments of `openlens-cli evidence chart`.
#[derive(clap::Args, Debug)]
pub(crate) struct ChartArgs {
    /// Project id.
    #[arg(long, default_value = "default")]
    project: String,
    /// errors, task_completion, not_great, lcp, inp, cls or active_users.
    #[arg(long)]
    measure: String,
    /// A feature's key: only what happens on it.
    #[arg(long)]
    feature: Option<String>,
    /// Days in a period, 1 to 28 (default: what fits the app's rhythm).
    #[arg(long)]
    period_days: Option<i64>,
    /// First day watched (YYYY-MM-DD); the baseline comes before it.
    #[arg(long)]
    from: Option<String>,
    /// Last day read (default: yesterday).
    #[arg(long)]
    to: Option<String>,
    /// Periods in the baseline (default: 12).
    #[arg(long)]
    baseline: Option<i64>,
    /// Distance of the limits, in standard deviations (default: 3).
    #[arg(long)]
    sigmas: Option<f64>,
    /// Points in a row on one side of the centre (default: 8; 0: none).
    #[arg(long)]
    run: Option<i64>,
    /// Points in a row rising or falling (default: 0, none).
    #[arg(long)]
    trend: Option<i64>,
    /// The environment (production when absent).
    #[arg(long)]
    env: Option<String>,
}

/// The arguments of `openlens-cli evidence ticket`.
#[derive(clap::Args, Debug)]
pub(crate) struct TicketArgs {
    /// Project id.
    #[arg(long, default_value = "default")]
    project: String,
    /// The ticket's `fp`, as the tickets list gives it.
    ticket: String,
    /// First day after the change (YYYY-MM-DD; default: its release's).
    #[arg(long)]
    from: Option<String>,
    /// Last day read (default: today).
    #[arg(long)]
    to: Option<String>,
    /// First day compared with (default: 28 days before --base-to).
    #[arg(long)]
    base_from: Option<String>,
    /// Last day compared with (default: the day before --from).
    #[arg(long)]
    base_to: Option<String>,
    /// Days in a period of the chart, 1 for a daily series (default: 7).
    #[arg(long)]
    period_days: Option<i64>,
    /// The size of change that matters to you: 0.05 is 5 points.
    #[arg(long)]
    effect: Option<f64>,
    /// The rate of false alarms you accept (default: 0.05).
    #[arg(long)]
    false_alarm: Option<f64>,
}

/// The arguments of `openlens-cli evidence budget`.
#[derive(clap::Args, Debug)]
pub(crate) struct BudgetArgs {
    /// Project id.
    #[arg(long, default_value = "default")]
    project: String,
    /// errors, task_completion, not_great, lcp, inp or cls.
    #[arg(long)]
    measure: String,
    /// The feature the change touches.
    #[arg(long)]
    feature: Option<String>,
    /// The size of change you expect: 0.05 is 5 points (the default).
    #[arg(long)]
    effect: Option<f64>,
    /// The days you have (default: 28, 365 at most).
    #[arg(long)]
    days: Option<i64>,
    /// The rate of false alarms you accept (default: 0.05).
    #[arg(long)]
    false_alarm: Option<f64>,
    /// The chance to see a real change of that size (default: 0.8).
    #[arg(long)]
    power: Option<f64>,
    /// The share of people who would get the flag (default: 0.5).
    #[arg(long)]
    rollout: Option<f64>,
    /// The environment (production when absent).
    #[arg(long)]
    env: Option<String>,
}

/// `GET /api/projects/{project}/{read}`, printed.
fn get(
    c: &Client,
    project: &str,
    read: &str,
    query: &[(&str, Option<&str>)],
) -> Result<bool, String> {
    let q: Vec<String> = query
        .iter()
        .filter_map(|(k, v)| Some(format!("{k}={}", query_value(v.as_ref()?))))
        .collect();
    let path = format!(
        "/api/projects/{}/{read}?{}",
        query_value(project),
        q.join("&")
    );
    let (status, v) = c.call("GET", &path, None)?;
    out(&v);
    Ok(status == 200)
}

/// Run one read.
pub(crate) fn run(c: &Client, action: &EvidenceCmd) -> Result<bool, String> {
    let number = |v: Option<f64>| v.map(|v| v.to_string());
    match action {
        EvidenceCmd::Compare(a) => {
            let (effect, false_alarm) = (number(a.effect), number(a.false_alarm));
            let q = [
                ("measure", Some(a.measure.as_str())),
                ("feature", a.feature.as_deref()),
                ("release", a.release.as_deref()),
                ("flag", a.flag.as_deref()),
                ("from", a.from.as_deref()),
                ("to", a.to.as_deref()),
                ("base_from", a.base_from.as_deref()),
                ("base_to", a.base_to.as_deref()),
                ("effect", effect.as_deref()),
                ("false_alarm", false_alarm.as_deref()),
                ("env", a.env.as_deref()),
            ];
            get(c, &a.project, "evidence/compare", &q)
        }
        EvidenceCmd::Chart(a) => {
            let whole = |v: Option<i64>| v.map(|v| v.to_string());
            let (period, baseline) = (whole(a.period_days), whole(a.baseline));
            let (sigmas, row, trend) = (number(a.sigmas), whole(a.run), whole(a.trend));
            let q = [
                ("measure", Some(a.measure.as_str())),
                ("feature", a.feature.as_deref()),
                ("period_days", period.as_deref()),
                ("from", a.from.as_deref()),
                ("to", a.to.as_deref()),
                ("baseline", baseline.as_deref()),
                ("sigmas", sigmas.as_deref()),
                ("run", row.as_deref()),
                ("trend", trend.as_deref()),
                ("env", a.env.as_deref()),
            ];
            get(c, &a.project, "evidence/chart", &q)
        }
        EvidenceCmd::Ticket(a) => {
            let period = a.period_days.map(|d| d.to_string());
            let (effect, false_alarm) = (number(a.effect), number(a.false_alarm));
            let q = [
                ("from", a.from.as_deref()),
                ("to", a.to.as_deref()),
                ("base_from", a.base_from.as_deref()),
                ("base_to", a.base_to.as_deref()),
                ("period_days", period.as_deref()),
                ("effect", effect.as_deref()),
                ("false_alarm", false_alarm.as_deref()),
            ];
            let read = format!("tickets/{}/measure", query_value(&a.ticket));
            get(c, &a.project, &read, &q)
        }
        EvidenceCmd::Budget(a) => {
            let days = a.days.map(|d| d.to_string());
            let (effect, false_alarm) = (number(a.effect), number(a.false_alarm));
            let (power, rollout) = (number(a.power), number(a.rollout));
            let q = [
                ("measure", Some(a.measure.as_str())),
                ("feature", a.feature.as_deref()),
                ("effect", effect.as_deref()),
                ("days", days.as_deref()),
                ("false_alarm", false_alarm.as_deref()),
                ("power", power.as_deref()),
                ("rollout", rollout.as_deref()),
                ("env", a.env.as_deref()),
            ];
            get(c, &a.project, "evidence/budget", &q)
        }
    }
}
