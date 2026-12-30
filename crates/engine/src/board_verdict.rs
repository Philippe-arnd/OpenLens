//! The newest release on the board (#614, #1145): the status strip's
//! *Latest release* cell reads it. It is compared as the Releases page
//! compares it ([`crate::verdict`]), by the server next to the board and
//! cached with it: numbers, and no verdict.

use serde::Serialize;

use crate::verdict::{Check, Report};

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
        "kpi" | "mood" | "vital" | "performance" => Some("Browser"),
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
        _ if c.share => crate::shares::words(v),
        _ => format!("{v:.1}"),
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audience::Audience;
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
        let v1 = side("v1", 150, 500, 10);
        let r = compare(Audience::Normal, "production", &v2, Some(&v1), 30, &[]);
        let all = layers(&r);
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
