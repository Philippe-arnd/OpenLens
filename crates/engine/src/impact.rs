//! The impact of a change before its merge (#1089, D-247): the features
//! its files touch, how many people, accounts and how much revenue go
//! through them, and the guardrails: the measures to read first once the
//! release is out, with their values before it. Never a verdict (D-200):
//! each number comes with its sample and, for a share, its 95% interval.
//!
//! Files resolve to features through the map's `paths` (D-092), as the
//! change brief's do ([`crate::brief`]). The app's CI reads the impact
//! with a read token and posts its Markdown itself. The deploy step
//! records it against the commit it ships ([`Armed`]), and the release of
//! that commit lists the guardrails first.
//!
//! Counts only: no person or account is named, and revenue shows from
//! [`MIN_PAYERS`] paying people, since a pull request can be public.

use std::collections::{BTreeMap, HashMap};

use openlens_featuremap::{Feature, FeatureMap, features_of_file, touched_features};
use openlens_meta::Meta;
use openlens_query::QueryEngine;
use serde::{Deserialize, Serialize};

use crate::feature_health::{FeatureHealth, targets};
use crate::handbook::one_line;
use crate::population::{people_over, per_day};
use crate::{Filters, Result, USER, int, text};

/// Days read. The app's own rhythm (#1098) replaces it once it exists.
pub const DAYS: i64 = 30;
/// Features given with their guardrails, most users first.
pub const MAX_WATCHED: usize = 5;
/// Features listed with their counts; the rest are counted.
pub const MAX_FEATURES: usize = 20;
/// Files named that no feature claims; the rest are counted.
pub const MAX_UNMATCHED: usize = 20;
/// Files looked at to name those.
const MAX_NAMED: usize = 200;
/// People who paid under which no revenue is given.
pub const MIN_PAYERS: i64 = 3;
/// The longest path or name printed, in characters.
const MAX_TEXT: usize = 120;

/// What the diff says about the features.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// It touches at least one feature.
    Touched,
    /// It touches none: no changed file is in a feature's `paths`.
    NoFeature,
    /// No feature of the map declares `paths`: nothing can be matched.
    NoPaths,
    /// The project has no feature map.
    NoMap,
}

/// A measure to read first once the release is out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Guardrail {
    /// The feature's key.
    pub feature: String,
    /// `completion`, `error_free_sessions`, `lcp_p75_ms`, `inp_p75_ms` or
    /// `rating`, as in the map's `targets`.
    pub measure: String,
    /// In words.
    pub label: String,
    /// Its value before the release (a share as 0 to 1); none when
    /// nothing was measured.
    pub baseline: Option<f64>,
    /// The sessions, measurements or ratings behind it.
    pub sample: i64,
    /// The 95% interval of a share.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval: Option<(f64, f64)>,
    /// The bar the map sets under `targets`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<f64>,
}

impl Guardrail {
    /// In one line: `82% of 140 sessions (95% interval 75% to 87%), target 80%`.
    #[must_use]
    pub fn value(&self) -> String {
        let show = |v: f64| targets::show(&self.measure, v);
        let mut s = match (self.baseline, self.interval) {
            (Some(v), Some((lo, hi))) => format!(
                "{} of {} {} (95% interval {} to {})",
                self.target
                    .map_or_else(|| show(v), |t| targets::show_beside(&self.measure, v, t)),
                self.sample,
                self.unit(),
                show(lo),
                show(hi)
            ),
            (Some(v), None) => format!("{} over {} {}", show(v), self.sample, self.unit()),
            (None, _) => "not measured yet".to_owned(),
        };
        if let Some(t) = self.target {
            s.push_str(&format!(
                ", target {}",
                targets::show_target(&self.measure, t)
            ));
        }
        s
    }

    fn unit(&self) -> &'static str {
        match self.measure.as_str() {
            "completion" | "error_free_sessions" => "sessions",
            "rating" => "ratings",
            _ => "measurements",
        }
    }
}

/// One feature the change touches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Touched {
    /// Its key.
    pub key: String,
    /// Its name.
    pub name: String,
    /// Changed files in its `paths`.
    pub files: usize,
    /// People who used it over [`DAYS`] days.
    pub users: i64,
    /// Accounts that used it.
    pub accounts: i64,
}

/// Everyone behind the features touched, each counted once.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Reach {
    /// People who used at least one of them.
    pub users: i64,
    /// People who used the app.
    pub active: i64,
    /// Some users are measured anonymously: `users` and `active` are of an
    /// average day (D-322).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub daily_average: bool,
    /// Accounts that used at least one of them.
    pub accounts: i64,
    /// Revenue of their success events, `(currency, total)`, from
    /// [`MIN_PAYERS`] people who paid in that currency.
    pub revenue: Vec<(String, f64)>,
}

/// The impact of a change.
#[derive(Debug, Clone, Serialize)]
pub struct Impact {
    /// The project.
    pub project: String,
    /// The environment read.
    pub environment: String,
    /// Days read.
    pub days: i64,
    /// What the diff says about the features.
    pub state: State,
    /// The same in one sentence.
    pub summary: String,
    /// The measures to read first once it ships, with their values now.
    pub guardrails: Vec<Guardrail>,
    /// The features touched, most users first, [`MAX_FEATURES`] at most.
    pub features: Vec<Touched>,
    /// Features touched beyond those listed.
    pub features_more: usize,
    /// Everyone behind them, each counted once.
    pub reach: Reach,
    /// Changed files matched against the map.
    pub files: usize,
    /// Of those, files in no feature's `paths`.
    pub unmatched: usize,
    /// The first of them.
    pub unmatched_files: Vec<String>,
    /// Changed files not matched: past the bounds of one call.
    pub skipped: usize,
    /// What to know before reading it, in sentences.
    pub notes: Vec<String>,
    /// All of it as Markdown, for the pull request.
    pub markdown: String,
}

/// The files of a change matched to the map (pure).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Matched {
    /// (feature key, files), in the map's order.
    pub features: Vec<(String, usize)>,
    /// Files matched.
    pub files: usize,
    /// Files in no feature.
    pub unmatched: usize,
    /// The first of them.
    pub unmatched_files: Vec<String>,
    /// Files not matched.
    pub skipped: usize,
    /// Features that declare `paths`.
    pub with_paths: usize,
}

/// Match `files` to the features of `map` (pure).
#[must_use]
pub fn matched(map: &FeatureMap, files: &[String]) -> Matched {
    let t = touched_features(map, files);
    let unmatched_files = if t.unmatched == 0 || t.features_with_paths == 0 {
        Vec::new()
    } else {
        files
            .iter()
            .take(MAX_NAMED)
            .filter(|f| features_of_file(map, f).is_empty())
            .take(MAX_UNMATCHED)
            .map(|f| one_line(f, MAX_TEXT))
            .collect()
    };
    Matched {
        files: files.len().saturating_sub(t.skipped),
        unmatched: t.unmatched,
        unmatched_files,
        skipped: t.skipped,
        with_paths: t.features_with_paths,
        features: t.features.into_iter().map(|f| (f.key, f.files)).collect(),
    }
}

impl Matched {
    /// What it says about the features.
    #[must_use]
    pub fn state(&self) -> State {
        if self.with_paths == 0 {
            State::NoPaths
        } else if self.features.is_empty() {
            State::NoFeature
        } else {
            State::Touched
        }
    }
}

/// `k` of `n` as a guardrail.
fn share(f: &Feature, measure: &str, k: i64, n: i64, target: Option<f64>) -> Guardrail {
    let k = k.clamp(0, n.max(0));
    Guardrail {
        feature: f.key.clone(),
        measure: measure.to_owned(),
        label: targets::label(measure).to_owned(),
        baseline: (n > 0).then_some(k as f64 / n.max(1) as f64),
        sample: n.max(0),
        interval: crate::stats::wilson(k, n),
        target,
    }
}

/// The guardrails of `f`, from its health (pure): its task completion
/// when it has a success event, its sessions without an error, then every
/// other target the map sets on it.
#[must_use]
pub fn guardrails(f: &Feature, h: &FeatureHealth) -> Vec<Guardrail> {
    let bar = |m: &str| h.targets.iter().find(|t| t.measure == m).map(|t| t.target);
    let mut out = Vec::new();
    if let Some(c) = &h.measures.completion {
        out.push(share(
            f,
            "completion",
            c.completed,
            c.sessions,
            bar("completion"),
        ));
    }
    let e = &h.measures.errors;
    out.push(share(
        f,
        "error_free_sessions",
        e.sessions - e.with_errors,
        e.sessions,
        bar("error_free_sessions"),
    ));
    for t in &h.targets {
        if matches!(t.measure, "completion" | "error_free_sessions") {
            continue;
        }
        out.push(Guardrail {
            feature: f.key.clone(),
            measure: t.measure.to_owned(),
            label: t.label.to_owned(),
            baseline: t.value,
            sample: t.sample,
            interval: None,
            target: Some(t.target),
        });
    }
    out
}

/// Who used the features `keys` over [`DAYS`] days: everyone once, and
/// `(users, accounts)` per feature.
///
/// # Errors
/// When the events cannot be read.
pub async fn reach(
    q: &QueryEngine,
    project: &str,
    map: &FeatureMap,
    f: &Filters,
    keys: &[String],
) -> Result<(Reach, HashMap<String, (i64, i64)>)> {
    if keys.is_empty() {
        return Ok((Reach::default(), HashMap::new()));
    }
    let bound = q.with_params(&f.params()?);
    let (src, w) = (crate::source(Some(map)), f.clause(DAYS)?);
    let span = crate::Span::days(DAYS);
    let touched = crate::keylist::among("feature", keys.iter().map(String::as_str))?;
    let all = format!(
        "SELECT {active} AS active, {users} AS users, \
         count(DISTINCT CASE WHEN {touched} THEN nullif(account, '') END) AS accounts \
         FROM {src} WHERE {w} AND {USER}",
        active = people_over("timestamp", span),
        users = per_day(
            &format!("count(DISTINCT CASE WHEN {touched} THEN on_day(distinct_id, timestamp) END)"),
            span
        ),
    );
    let each = format!(
        "SELECT feature, {users} AS users, \
         count(DISTINCT nullif(account, '')) AS accounts \
         FROM {src} WHERE {w} AND {USER} AND {touched} GROUP BY feature",
        users = people_over("timestamp", span),
    );
    // Only the success events of the features touched.
    let mut paid = map.clone();
    paid.features.retain(|x| keys.contains(&x.key));
    let (all, each, revenue) = futures::join!(
        bound.sql(project, &all),
        bound.sql(project, &each),
        crate::revenue(q, project, Some(&paid), f)
    );
    let (all, each) = (all?, each?);
    let row = all.rows.first().cloned().unwrap_or_default();
    let reach = Reach {
        users: int(&row, "users"),
        active: int(&row, "active"),
        accounts: int(&row, "accounts"),
        daily_average: q.daily(project).await?.on(),
        revenue: revenue?
            .map(|r| {
                r.totals
                    .into_iter()
                    .filter(|m| m.payers >= MIN_PAYERS)
                    .map(|m| (m.currency, m.total))
                    .collect()
            })
            .unwrap_or_default(),
    };
    let each = each
        .rows
        .iter()
        .filter_map(|r| Some((text(r, "feature")?, (int(r, "users"), int(r, "accounts")))))
        .collect();
    Ok((reach, each))
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The one sentence of an impact (pure).
#[must_use]
pub fn summary(state: State, features: usize, files: usize, reach: &Reach) -> String {
    match state {
        State::Touched => format!(
            "This change touches {}, used by {} of the {} people active {}.",
            plural(features, "feature", "features"),
            reach.users,
            reach.active,
            if reach.daily_average {
                format!("on an average day of the last {DAYS}")
            } else {
                format!("over {DAYS} days")
            }
        ),
        State::NoFeature => format!(
            "This change touches no feature: none of its {} is in a feature's `paths`.",
            plural(files, "file", "files")
        ),
        State::NoPaths => "The impact is not known: no feature of the map declares `paths`. Add each feature's code folders (`src/export/**`) to its `paths`.".to_owned(),
        State::NoMap => "The impact is not known: the project has no feature map. Push `openlens.features.yaml` first.".to_owned(),
    }
}

/// `s` as inline code: one line, cut short, no way out of the code span.
fn code(s: &str) -> String {
    let s: String = one_line(s, MAX_TEXT)
        .chars()
        .filter(|c| !c.is_control())
        .map(|c| if c == '`' { '\'' } else { c })
        .collect();
    format!("`{s}`")
}

/// The impact as Markdown, for the pull request (pure). Every name from
/// the map or the repository is in a code span.
#[must_use]
pub fn markdown(i: &Impact) -> String {
    let mut out = format!("### OpenLens: impact of this change\n\n{}\n", i.summary);
    if i.state == State::Touched {
        let r = &i.reach;
        out.push_str(&format!(
            "\nOver {} days in {}: {} people{}, {} accounts",
            i.days,
            code(&i.environment),
            r.users,
            if r.daily_average { " a day" } else { "" },
            r.accounts
        ));
        for (cur, total) in &r.revenue {
            out.push_str(&format!(", {total:.0} {} of revenue", code(cur)));
        }
        out.push_str(".\n\n**Features touched**\n\n");
        for f in &i.features {
            out.push_str(&format!(
                "- {}: {}, {} people, {} accounts\n",
                code(&f.key),
                plural(f.files, "file", "files"),
                f.users,
                f.accounts
            ));
        }
        if i.features_more > 0 {
            out.push_str(&format!("- and {} more\n", i.features_more));
        }
        out.push_str("\n**Read first after the release**\n\n");
        for g in &i.guardrails {
            out.push_str(&format!(
                "- {}, {}: {}\n",
                code(&g.feature),
                g.label,
                g.value()
            ));
        }
        if i.guardrails.is_empty() {
            out.push_str("- Nothing could be read for these features.\n");
        }
    }
    if !i.unmatched_files.is_empty() {
        out.push_str(&format!(
            "\n<details><summary>{} in no feature</summary>\n\n",
            plural(i.unmatched, "file", "files")
        ));
        for f in &i.unmatched_files {
            out.push_str(&format!("- {}\n", code(f)));
        }
        let more = i.unmatched.saturating_sub(i.unmatched_files.len());
        if more > 0 {
            out.push_str(&format!("- and {more} more\n"));
        }
        out.push_str("\n</details>\n");
    }
    if !i.notes.is_empty() {
        out.push('\n');
        for n in &i.notes {
            out.push_str(&format!("- {n}\n"));
        }
    }
    out
}

/// An impact recorded against a commit: what its release lists first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Armed {
    /// The commit.
    pub commit: String,
    /// When it was recorded (Unix seconds): the values are from before.
    pub at: i64,
    /// Days the values were read over.
    pub days: i64,
    /// What the diff said about the features.
    pub state: State,
    /// The measures to read first, with their values before the release.
    pub guardrails: Vec<Guardrail>,
    /// The features touched, `(key, files)`, [`MAX_FEATURES`] at most.
    pub features: Vec<(String, usize)>,
}

impl Armed {
    /// What is kept of `i` for `commit` (pure).
    #[must_use]
    pub fn of(i: &Impact, commit: &str, at: i64) -> Self {
        Self {
            commit: commit.to_owned(),
            at,
            days: i.days,
            state: i.state,
            guardrails: i.guardrails.clone(),
            features: i
                .features
                .iter()
                .map(|f| (f.key.clone(), f.files))
                .collect(),
        }
    }
}

/// A release and the impact recorded for its commit.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ArmedRelease {
    /// The release.
    pub release: String,
    /// What it lists first.
    #[serde(flatten)]
    pub armed: Armed,
}

/// The armed impact of each release of `environment`, newest first. One
/// that cannot be read is left out.
#[must_use]
pub fn armed(meta: &Meta, project: &str, environment: &str) -> Vec<ArmedRelease> {
    let now = chrono::Utc::now().timestamp();
    meta.release_impacts(project, environment, now)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|r| {
            Some(ArmedRelease {
                armed: serde_json::from_str(&r.body).ok()?,
                release: r.release,
            })
        })
        .collect()
}

/// The features each armed release touched: what its comparison lists
/// first until the git host's own list of files is read (#576).
#[must_use]
pub fn armed_features(
    meta: &Meta,
    project: &str,
    environment: &str,
) -> BTreeMap<String, Vec<String>> {
    armed(meta, project, environment)
        .into_iter()
        .filter(|r| !r.armed.features.is_empty())
        .map(|r| {
            let keys = r.armed.features.into_iter().map(|(k, _)| k).collect();
            (r.release, keys)
        })
        .collect()
}

#[cfg(test)]
mod tests;
