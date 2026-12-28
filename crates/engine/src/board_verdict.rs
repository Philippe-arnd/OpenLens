//! The newest release on the board (#614, #1145): the status strip's
//! *Latest release* cell reads it. It is compared as the Releases page
//! compares it ([`crate::verdict`]), by the server next to the board and
//! cached with it: numbers, and no verdict.
//!
//! When the owner or their agent concluded that it *regressed* (#1144),
//! that finding leads *What to focus on* (#615): [`lead`] gives it with
//! its author and date, the measures grouped by layer beside it, and its
//! release regression card is not repeated in the ranked list
//! ([`crate::Board::ranked_insights`]).

use serde::Serialize;

use crate::verdict::{Check, Report};
use crate::{Board, Insight};

/// The newest release of the board's environment, compared.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum LatestRelease {
    /// No release with traffic in the environment over the releases'
    /// window.
    NoRelease,
    /// The newest release compared with the days before it. Its name in
    /// the API stays `judged` for one minor release (`docs/stability.md`).
    #[serde(rename = "judged")]
    Compared(Box<Report>),
    /// It could not be compared now: why.
    Unavailable {
        /// What failed.
        reason: String,
    },
}

impl LatestRelease {
    /// The report, when the release was compared.
    #[must_use]
    pub fn report(&self) -> Option<&Report> {
        match self {
            Self::Compared(r) => Some(r),
            _ => None,
        }
    }
}

/// A layer of the measures (#615): Browser, Backend (#623), Features.
#[derive(Debug, Clone, Serialize)]
pub struct Layer {
    /// As shown.
    pub name: &'static str,
    /// Its measures.
    pub rows: Vec<Row>,
    /// Measures of the layer left out (the report has them all).
    pub more: usize,
}

/// One measure of a layer, ready to show.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Row {
    /// What it measures.
    pub label: String,
    /// Before, as shown; none for a new error, or with nothing before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// On this release, as shown.
    pub to: String,
    /// The 95% interval of the difference, for a share: `+0.4 to +3.9
    /// points`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interval: Option<String>,
    /// The samples, before and now: `320 → 280`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sample: Option<String>,
    /// A key action's route (#623): tagged as such.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub key: bool,
}

impl Row {
    /// The check `c` as a row named `label`.
    pub(crate) fn of(label: String, c: &Check) -> Self {
        Self {
            label,
            from: c.previous.map(|p| shown(c, p)),
            to: shown(c, c.current),
            interval: c.interval.map(points),
            sample: c.n.map(|n| match c.n_previous {
                Some(b) => format!("{b} → {n}"),
                None => n.to_string(),
            }),
            key: false,
        }
    }
}

/// An interval between two shares, in points.
pub(crate) fn points((lo, hi): (f64, f64)) -> String {
    format!("{:+.1} to {:+.1} points", lo * 100.0, hi * 100.0)
}

/// The lead card of a release its finding says regressed (#615, #1145):
/// the author's words, with the measures beside them.
#[derive(Debug, Clone, Serialize)]
pub struct Lead {
    /// The release.
    pub release: String,
    /// What it is compared with.
    pub previous: Option<String>,
    /// Sessions on each (this release, before).
    pub sessions: (i64, Option<i64>),
    /// What the finding concludes.
    pub headline: String,
    /// The author's reason, who wrote it and when.
    pub evidence: String,
    /// What the author says to do first, or where the measures are.
    pub next_step: String,
    /// The measures by layer, the layers with none left out.
    pub layers: Vec<Layer>,
    /// The KPI a ticket follows: none, a finding names no metric.
    pub metric: Option<String>,
}

/// Rows a layer shows at most.
const MAX_ROWS: usize = 10;

/// A server error group (the backend layer, #623), not a browser one.
pub(crate) fn server_error(r: &Report, c: &Check) -> bool {
    c.kind == "errors"
        && r.current
            .new_errors
            .iter()
            .any(|e| e.fingerprint == c.key && e.server)
}

/// The layer a check shows in; none for the backend (its own group,
/// [`crate::verdict_backend::backend_layer`]) and what the report alone
/// shows (goals and guardrails).
fn layer(r: &Report, c: &Check) -> Option<&'static str> {
    match c.kind {
        "kpi" | "mood" | "vital" => Some("Browser"),
        "errors" if !server_error(r, c) => Some("Browser"),
        "feature" => Some("Features"),
        _ => None,
    }
}

/// A check's value as shown.
fn shown(c: &Check, v: f64) -> String {
    match c.kind {
        "vital" => crate::vitals::show(&c.key, v),
        "errors" => format!("{v:.0} users"),
        "route" if !c.share => format!("{v:.0} ms"),
        _ if c.share => format!("{:.1}%", v * 100.0),
        _ => format!("{v:.1}"),
    }
}

/// The lead of a release whose finding concludes that it regressed; none
/// without that finding, whatever the numbers.
#[must_use]
pub fn lead(r: &Report) -> Option<Lead> {
    let f = r
        .finding
        .as_ref()
        .filter(|f| f.latest.said.conclusion == "regressed")?;
    Some(Lead {
        release: r.release.clone(),
        previous: r.previous_release.clone(),
        sessions: (r.current.sessions, r.previous.as_ref().map(|p| p.sessions)),
        headline: f.headline(),
        evidence: format!("{} ({})", f.latest.said.reason, f.byline()),
        next_step: f
            .latest
            .said
            .next_step
            .clone()
            .unwrap_or_else(|| format!("Open the measures of {} and decide.", r.release)),
        layers: layers(r),
        metric: None,
    })
}

/// A comparison's measures by layer: Browser, Backend (#623) and Features,
/// the layers with none left out.
#[must_use]
pub fn layers(r: &Report) -> Vec<Layer> {
    ["Browser", "Backend", "Features"]
        .into_iter()
        .filter_map(|name| {
            if name == "Backend" {
                return crate::verdict_backend::backend_layer(r);
            }
            // A changed feature without a rate has a note and no value.
            let checks: Vec<&Check> = r
                .checks
                .iter()
                .filter(|c| layer(r, c) == Some(name))
                .filter(|c| c.kind != "feature" || c.n.is_some())
                .collect();
            let rows: Vec<Row> = checks
                .iter()
                .take(MAX_ROWS)
                .map(|c| {
                    let label = r
                        .current
                        .new_errors
                        .iter()
                        .find(|e| c.kind == "errors" && e.fingerprint == c.key)
                        .map_or_else(
                            || c.label.clone(),
                            |e| {
                                let sample: String = e.sample.chars().take(60).collect();
                                format!("New error: {sample}")
                            },
                        );
                    Row::of(label, c)
                })
                .collect();
            (!rows.is_empty()).then(|| Layer {
                name,
                more: checks.len() - rows.len(),
                rows,
            })
        })
        .collect()
}

impl Board {
    /// The lead of a latest release found regressed (#615, #1145); none
    /// otherwise, and then the top insight leads.
    #[must_use]
    pub fn release_lead(&self) -> Option<Lead> {
        self.latest_release
            .as_ref()
            .and_then(LatestRelease::report)
            .and_then(lead)
    }

    /// The insights of the ranked list, with their index in
    /// [`Board::insights`]: every one, but the release regression card of
    /// a release whose finding leads (#615).
    #[must_use]
    pub fn ranked_insights(&self) -> Vec<(usize, &Insight)> {
        let leading = self.release_lead().map(|l| l.release);
        self.insights
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                !(c.kind == "release_regression" && leading.as_deref() == Some(c.subject.as_str()))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audience::Audience;
    use crate::findings::Finding;
    use crate::verdict::{NewError, Side, compare};

    fn side(release: &str, users: i64, sessions: i64, bad: i64) -> Side {
        Side {
            release: release.into(),
            users,
            sessions,
            bounced: sessions / 4,
            error_sessions: bad,
            ended_sessions: sessions,
            task_sessions: sessions / 2,
            tasks: sessions,
            avg_secs: 60.0,
            ..Side::default()
        }
    }

    fn card(kind: &'static str, subject: &str) -> Insight {
        Insight {
            kind,
            title: kind.into(),
            evidence: String::new(),
            next_step: String::new(),
            score: 1.0,
            subject: subject.into(),
            figure: None,
            app_outcomes: Vec::new(),
            sessions: Vec::new(),
        }
    }

    /// Release v2 compared with v1, `new` its numbers, with the finding on
    /// it.
    fn board(new: &Side, finding: Option<Finding>) -> Board {
        let before = side("v1", 150, 500, 10);
        let mut r = compare(Audience::Normal, "production", new, Some(&before), 30, &[]);
        r.set_finding(finding);
        Board {
            latest_release: Some(LatestRelease::Compared(Box::new(r))),
            insights: vec![
                card("release_regression", "v2"),
                card("churn_point", "billing"),
            ],
            ..Board::default()
        }
    }

    #[test]
    fn only_a_finding_leads_with_its_author_whatever_the_numbers() {
        // One session in five hits an error on v2, one in fifty on v1:
        // numbers, and nobody has concluded.
        let bad = side("v2", 120, 400, 80);
        let b = board(&bad, None);
        assert!(b.release_lead().is_none());
        assert_eq!(b.ranked_insights().len(), b.insights.len());
        // The agent concludes: its words lead, once, with who and when.
        let f = crate::findings::tests::on_release("v2", "regressed", Some("Fix the export."));
        let b = board(&bad, Some(f));
        let l = b.release_lead().unwrap();
        assert_eq!(l.headline, "Release v2: regressed");
        assert!(l.evidence.contains("by agent"), "{}", l.evidence);
        assert_eq!(l.next_step, "Fix the export.");
        let ranked: Vec<&str> = b.ranked_insights().iter().map(|(_, c)| c.kind).collect();
        assert_eq!(ranked, ["churn_point"]);
        assert_eq!(b.ranked_insights()[0].0, 1, "its index on the board");
        // Another conclusion, or nothing compared: nothing leads.
        let f = crate::findings::tests::on_release("v2", "healthy", None);
        let healthy = board(&bad, Some(f));
        assert!(healthy.release_lead().is_none());
        let none = Board {
            latest_release: Some(LatestRelease::NoRelease),
            ..healthy
        };
        assert!(none.release_lead().is_none());
    }

    #[test]
    fn the_layers_give_each_measure_with_its_interval_and_samples() {
        let mut v2 = side("v2", 120, 400, 80);
        let error = |fingerprint: &str, server: bool| NewError {
            fingerprint: fingerprint.into(),
            sample: format!("Error: {fingerprint}"),
            users: 4,
            count: 9,
            server,
        };
        v2.new_errors = vec![error("in the page", false), error("on the server", true)];
        let b = board(&v2, None);
        let r = b.latest_release.as_ref().and_then(LatestRelease::report);
        let all = layers(r.unwrap());
        let browser = all.iter().find(|x| x.name == "Browser").unwrap();
        let errors = &browser.rows[0];
        assert_eq!(errors.label, "Sessions with errors");
        assert_eq!(errors.sample.as_deref(), Some("500 → 400"));
        assert!(errors.interval.as_deref().unwrap().starts_with('+'));
        // A server error stays out of the browser.
        let new: Vec<&str> = browser
            .rows
            .iter()
            .map(|r| r.label.as_str())
            .filter(|l| l.starts_with("New error"))
            .collect();
        assert_eq!(new, ["New error: Error: in the page"]);
    }
}
