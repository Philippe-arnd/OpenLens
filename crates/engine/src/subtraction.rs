//! The subtraction review (#1082, D-176, D-212): what each feature costs
//! against what it gives. OpenLens sets both sides next to each other; the
//! owner or their agent say which feature to retire or simplify.
//!
//! - **Effort:** the releases of the environment deployed in the last
//!   [`EFFORT_DAYS`] days, or the days asked for, whose changed files were matched to features
//!   (D-093, D-095): per feature, the releases that changed its code and
//!   the files they changed. A file changed by several pull requests of
//!   one release counts once. Unknown, and why, without a GitHub link, a
//!   release or a match, and for a feature without `paths`.
//! - **Value:** map health's numbers (the last 30 days, and the 30
//!   before): uses, users and success; the share of the active users, the
//!   accounts that used it, the revenue its success event carried, and how
//!   many of those who used it in their first week stayed, against the
//!   others.
//! - **What was concluded:** the open finding on the feature (#1144), in
//!   its author's words. Its stage, its cadence and its age in the map are
//!   beside it: a beta or a new feature has not had its chance.
//!
//! Retiring is a measured change: `stage: retiring` in the map, and the
//! flag `retire-<key>` (on: hidden) rolled out to a share of users. A
//! ticket naming the flag is read on the flag's sessions against the
//! others ([`crate::commands::tickets::Measure`]), with the retiring
//! feature left out of task completion on both sides. No commit author is read or shown.

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Utc};
use openlens_featuremap::{Feature, FeatureMap};
use serde::Serialize;

use crate::analysed::Noted;
use crate::candidates::Candidate;
use crate::commands::Host;
use crate::deploys::Status;
use crate::maphealth::{FeatureHealth, MapHealth};
use crate::{Filters, Result, int, text};

/// Days of releases read for the effort when none are asked for: the two
/// 30-day periods map health reads.
pub const EFFORT_DAYS: i64 = 60;
/// The most days of releases read for the effort.
pub const MAX_EFFORT_DAYS: i64 = 90;
/// Days the value is read over (map health's own).
pub const VALUE_DAYS: i64 = 30;
/// The prefix of the flag that hides a feature being retired.
pub const RETIRE_PREFIX: &str = "retire-";

/// The flag that hides feature `key` while it is retired.
#[must_use]
pub fn retire_flag(key: &str) -> String {
    format!("{RETIRE_PREFIX}{key}")
}

/// The feature a retirement flag hides, when `flag` is one.
#[must_use]
pub fn retired_by(flag: &str) -> Option<&str> {
    flag.strip_prefix(RETIRE_PREFIX).filter(|k| !k.is_empty())
}

/// What a feature cost over the window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct Effort {
    /// Releases that changed its code.
    pub releases: i64,
    /// Changed files that match its `paths`, summed over those releases.
    pub files: i64,
}

/// The releases of the window, as matched to features.
#[derive(Debug, Clone, Default)]
pub struct Releases {
    /// A GitHub repository is linked: the changed files are read there.
    pub linked: bool,
    /// Releases of the environment deployed in the window.
    pub deployed: i64,
    /// The releases matched to features with code paths: each one's
    /// features (keys of the map matched with) and their changed files.
    pub matched: Vec<Vec<(String, i64)>>,
    /// Why the newest release not matched is not, when none is.
    pub unmatched: Option<String>,
    /// The releases, or what one of them changed, could not be read.
    pub unread: bool,
}

/// How to retire a feature as a measured change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RetirePlan {
    /// The flag that hides it, on for a share of users first.
    pub flag: String,
    /// The steps, in order.
    pub steps: Vec<String>,
}

/// One feature's cost and value, side by side.
#[derive(Debug, Clone, Serialize)]
pub struct FeatureCost {
    /// Key.
    pub key: String,
    /// Name.
    pub name: String,
    /// Its stage in the map, when not live.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    /// How often its users are expected to use it, when the map says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cadence: Option<String>,
    /// Days since it appeared in the map; none when it was in the oldest
    /// version kept.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub added_days: Option<i64>,
    /// The open finding on it: what its author concluded (production).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finding: Option<Noted>,
    /// What it cost; none when it is not known.
    pub effort: Option<Effort>,
    /// Why its effort is not known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort_unknown: Option<String>,
    /// Events, last 30 days.
    pub uses: i64,
    /// Users, last 30 days.
    pub users: i64,
    /// Users who reached its success event, last 30 days.
    pub success_users: i64,
    /// Events, the 30 days before.
    pub prev_uses: i64,
    /// Share of the active users who used it (none without one, and with a
    /// solo audience).
    pub users_share: Option<f64>,
    /// Accounts that used it in 30 days (none when the app sends no
    /// account).
    pub accounts: Option<i64>,
    /// Revenue its success event carried in 30 days: (currency, total).
    pub revenue: Vec<(String, f64)>,
    /// Its success event may carry revenue, and it could not be read:
    /// `revenue` is then empty for that reason.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub revenue_unread: bool,
    /// The people who used it in their first week against the others: how
    /// many were still active in the churn window. A relation, not a cause;
    /// none when there is nobody to compare.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retention: Option<Candidate>,
}

impl FeatureCost {
    /// Why a ticket to retire it may be written: the finding on it, else
    /// its use and what changed it.
    #[must_use]
    pub fn why(&self) -> String {
        if let Some(n) = &self.finding {
            return n.line();
        }
        let who = match self.users {
            0 => "Nobody".to_owned(),
            1 => "1 person".to_owned(),
            n => format!("{n} people"),
        };
        let changed = self.effort.map_or_else(String::new, |e| {
            format!(
                "; {} {} changed {} of its files in {EFFORT_DAYS} days",
                e.releases,
                if e.releases == 1 {
                    "release"
                } else {
                    "releases"
                },
                e.files
            )
        });
        format!(
            "{who} used it in {VALUE_DAYS} days ({} events, {} the {VALUE_DAYS} days before){changed}.",
            self.uses, self.prev_uses
        )
    }

    /// Its numbers, one line each.
    #[must_use]
    pub fn evidence(&self) -> Vec<String> {
        let mut out = vec![format!(
            "{} events by {} users in {VALUE_DAYS} days ({} the {VALUE_DAYS} days before), {} reached its success",
            self.uses, self.users, self.prev_uses, self.success_users
        )];
        match (&self.effort, &self.effort_unknown) {
            (Some(e), _) => out.push(format!(
                "{} releases changed {} of its files in {EFFORT_DAYS} days",
                e.releases, e.files
            )),
            (None, Some(why)) => out.push(format!("Effort not known: {why}")),
            (None, None) => {}
        }
        if let Some(a) = self.accounts {
            out.push(format!("{a} accounts used it in {VALUE_DAYS} days"));
        }
        if self.revenue_unread {
            out.push("Revenue on its success event not known: it could not be read".to_owned());
        }
        for (currency, total) in &self.revenue {
            out.push(format!(
                "{total:.2} {currency} of revenue on its success event in {VALUE_DAYS} days"
            ));
        }
        if let Some(c) = &self.retention {
            out.push(format!(
                "Still active in the churn window: {} of the {} who used it in their first week, {} of the {} others",
                crate::shares::words(c.a.value),
                c.a.n,
                crate::shares::words(c.b.value),
                c.b.n
            ));
        }
        out
    }
}

/// The subtraction review of one environment.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Subtraction {
    /// The environment read.
    pub environment: String,
    /// Solo or normal (D-160): with a solo audience people are not compared.
    pub audience: crate::audience::Audience,
    /// What limits the review, in plain words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Days of releases the effort is read over.
    pub effort_days: i64,
    /// Days the value is read over.
    pub value_days: i64,
    /// Releases of the environment deployed in the window.
    pub releases: i64,
    /// Of them, matched to features with code paths.
    pub releases_matched: i64,
    /// Why no feature's effort is known, when none is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort_unknown: Option<String>,
    /// Distinct users in 30 days (D-150).
    pub active_users: i64,
    /// How to retire a feature as a measured change, `<key>` being its key:
    /// for when you decided to.
    pub retire_steps: Vec<String>,
    /// Every feature: those with an open finding first, by the priority
    /// its author gave, then the fewest users first, then the most changed
    /// files.
    pub features: Vec<FeatureCost>,
}

/// What the review reads beyond map health.
#[derive(Debug, Clone)]
pub struct Value {
    /// Distinct users in 30 days.
    pub active_users: i64,
    /// The share of them who used each feature, as on the board: with
    /// anonymous users, the numbers shown are too rounded to divide
    /// (D-322). Empty when the board could not be read.
    pub shares: HashMap<String, f64>,
    /// Accounts per feature in 30 days; empty when the app sends none.
    pub accounts: HashMap<String, i64>,
    /// (feature, currency, total) of the success events' revenue; none
    /// when it could not be read.
    pub revenue: Option<Vec<(String, String, f64)>>,
    /// The comparisons behind the board (kind `retention` is read); none
    /// when the board could not be read.
    pub compared: Option<Vec<Candidate>>,
    /// The open finding on each feature, or why they could not be read.
    pub findings: std::result::Result<BTreeMap<String, Noted>, String>,
    /// Days since each feature appeared in the map, when that is known.
    pub added_days: HashMap<String, i64>,
}

impl Default for Value {
    fn default() -> Self {
        Self {
            active_users: 0,
            shares: HashMap::new(),
            accounts: HashMap::new(),
            revenue: Some(Vec::new()),
            compared: None,
            findings: Ok(BTreeMap::new()),
            added_days: HashMap::new(),
        }
    }
}

impl Value {
    /// Those who used `key` in their first week against the others.
    fn retention(&self, key: &str) -> Option<Candidate> {
        let once = format!("used {key} in their first week");
        self.compared
            .iter()
            .flatten()
            .find(|c| c.kind == "retention" && c.subject == key && c.a.who == once)
            .cloned()
    }
}

/// The keys `f` had in the releases' maps: its own and its former ones.
fn keys_of(f: &Feature) -> Vec<&str> {
    std::iter::once(f.key.as_str())
        .chain(f.renamed_from.iter().map(String::as_str))
        .collect()
}

/// What `f` cost over the releases, or why it is not known: `unknown` for
/// every feature, or its own reason.
fn cost_of(f: &Feature, r: &Releases, unknown: Option<&str>) -> (Option<Effort>, Option<String>) {
    match (unknown, f.paths.is_empty()) {
        (Some(why), _) => (None, Some(why.to_owned())),
        (None, true) => (
            None,
            Some(
                "it declares no `paths`, so the files releases changed are not matched to it"
                    .to_owned(),
            ),
        ),
        (None, false) => (Some(effort_of(f, r)), None),
    }
}

/// The effort of `f` over the matched releases.
fn effort_of(f: &Feature, r: &Releases) -> Effort {
    let keys = keys_of(f);
    let mut e = Effort::default();
    for features in &r.matched {
        let files: i64 = features
            .iter()
            .filter(|(k, _)| keys.contains(&k.as_str()))
            .map(|(_, n)| *n)
            .sum();
        if features.iter().any(|(k, _)| keys.contains(&k.as_str())) {
            e.releases += 1;
            e.files += files;
        }
    }
    e
}

/// Why no feature's effort is known, when none is.
fn effort_unknown(r: &Releases, env: &str, days: i64) -> Option<String> {
    if r.unread {
        return Some("the releases could not be read now: try again in a moment".to_owned());
    }
    if !r.linked {
        return Some("no GitHub repository is linked, so the files each release changed are not read: an instance admin links the app's repository on the Install page of the project's settings".to_owned());
    }
    if r.deployed == 0 {
        return Some(format!(
            "no release of `{env}` was recorded in {days} days as deployed: record each deploy with `openlens-cli release` or the deploy hook"
        ));
    }
    if r.matched.is_empty() {
        return Some(format!(
            "none of the {} releases of the last {days} days is matched to features yet: {}",
            r.deployed,
            r.unmatched
                .as_deref()
                .unwrap_or("their changed files are read from GitHub and matched every hour")
        ));
    }
    None
}

/// The review (pure): `m` the map, `h` its health over 30 days, `r` the
/// releases of the last `days` days, `v` the value read beyond map health.
#[must_use]
pub fn review(
    m: &FeatureMap,
    h: &MapHealth,
    r: &Releases,
    v: &Value,
    env: &str,
    days: i64,
) -> Subtraction {
    let unknown = effort_unknown(r, env, days);
    let solo = h.audience.is_solo();
    let rows: HashMap<&str, &FeatureHealth> =
        h.features.iter().map(|x| (x.key.as_str(), x)).collect();
    let mut out: Vec<FeatureCost> = m
        .features
        .iter()
        .map(|f| {
            let row = rows.get(f.key.as_str()).copied();
            let (effort, effort_unknown) = cost_of(f, r, unknown.as_deref());
            let num = |g: fn(&FeatureHealth) -> i64| row.map_or(0, g);
            let users = num(|x| x.users);
            FeatureCost {
                key: f.key.clone(),
                name: f.name.clone(),
                stage: f.stage.clone(),
                cadence: f.cadence.clone(),
                added_days: v.added_days.get(&f.key).copied(),
                finding: v
                    .findings
                    .as_ref()
                    .ok()
                    .and_then(|n| n.get(&f.key))
                    .cloned(),
                effort,
                effort_unknown,
                uses: num(|x| x.uses),
                users,
                success_users: num(|x| x.success_users),
                prev_uses: num(|x| x.prev_uses),
                users_share: (!solo && v.active_users > 0).then(|| {
                    let share = v.shares.get(&f.key).copied();
                    share.unwrap_or(users as f64 / v.active_users as f64)
                }),
                accounts: if v.accounts.is_empty() {
                    None
                } else {
                    Some(v.accounts.get(&f.key).copied().unwrap_or(0))
                },
                revenue: v
                    .revenue
                    .iter()
                    .flatten()
                    .filter(|(k, _, total)| *k == f.key && *total > 0.0)
                    .map(|(_, c, total)| (c.clone(), *total))
                    .collect(),
                revenue_unread: v.revenue.is_none() && f.success.is_some(),
                retention: v.retention(&f.key).filter(|_| !solo),
            }
        })
        .collect();
    let place = |x: &FeatureCost| {
        let finding = match &x.finding {
            Some(n) => n.priority.map_or(3, |p| p as u8),
            None => 4,
        };
        (finding, x.users, -x.effort.unwrap_or_default().files)
    };
    out.sort_by_key(place);
    let mut notes: Vec<String> = Vec::new();
    if solo {
        notes.push("A solo audience: the numbers are one or two people's, so no share of the users and no comparison between them.".to_owned());
    }
    if v.compared.is_none() {
        notes.push(
            "The numbers of Home could not be read now: who stayed after using a feature is left out."
                .to_owned(),
        );
    }
    if v.revenue.is_none() {
        notes.push(
            "The revenue could not be read now: a feature without one here may still earn some."
                .to_owned(),
        );
    }
    if v.findings.is_err() {
        notes.push(format!("{}.", crate::analysed::UNREAD));
    }
    Subtraction {
        environment: env.to_owned(),
        audience: h.audience,
        note: (!notes.is_empty()).then(|| notes.join(" ")),
        effort_days: days,
        value_days: VALUE_DAYS,
        releases: r.deployed,
        releases_matched: r.matched.len() as i64,
        effort_unknown: unknown,
        active_users: v.active_users,
        retire_steps: steps("<key>"),
        features: out,
    }
}

/// How to retire the feature `key` as a measured change, for
/// `tickets.draft`; none when the key is too long for a flag key.
pub(crate) fn plan(key: &str) -> Option<RetirePlan> {
    let flag = retire_flag(key);
    crate::insights::valid_flag(&flag).then(|| RetirePlan {
        steps: steps(key),
        flag,
    })
}

/// The steps to retire the feature `key` as a measured change.
fn steps(key: &str) -> Vec<String> {
    let flag = retire_flag(key);
    vec![
        format!("Set `stage: retiring` on `{key}` in the map, and push it."),
        format!("Create the flag `{flag}`, off, and hide the feature in the code when it is on."),
        format!("Turn `{flag}` on for a share of users (for example 20%), and record a ticket that names the flag (`ticket_draft` with kind `retire`)."),
        "Measure the ticket when you want (`measure_ticket`): task completion (without this feature) and sessions with errors, on the flag's cohorts. Retention and feedback are not measured: read what users say too.".to_owned(),
        format!("When the numbers are enough for you to say that nothing got worse, record it as a finding on the ticket, turn `{flag}` on for everyone, then remove the feature, its code and the flag."),
    ]
}

/// What the releases of a period changed in the code of one feature.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FeatureChanges {
    /// Key.
    pub key: String,
    /// Name.
    pub name: String,
    /// What it cost; none when it is not known.
    pub effort: Option<Effort>,
    /// Why its effort is not known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort_unknown: Option<String>,
}

/// What the releases of a period changed in the code of each feature: the
/// effort of the review ([`Subtraction`]) alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Changes {
    /// Days of releases read.
    pub days: i64,
    /// A GitHub repository is linked: without it no effort is known.
    pub linked: bool,
    /// Releases of the environment deployed in the period.
    pub releases: i64,
    /// Of them, matched to features with code paths.
    pub releases_matched: i64,
    /// Why no feature's effort is known, when none is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort_unknown: Option<String>,
    /// Every feature of the map, in its order.
    pub features: Vec<FeatureChanges>,
}

/// What the releases of `env` over the last `days` days changed per
/// feature of `m`. For a list: it reads the metadata only, and runs no
/// query, so neither map health nor the board nor the revenue.
#[must_use]
pub fn changes<H: Host>(host: &H, project: &str, env: &str, m: &FeatureMap, days: i64) -> Changes {
    changes_until(host, project, env, m, Utc::now(), days)
}

/// [`changes`] over the `days` days that end at `until`, for a page that
/// shows a period of the past.
#[must_use]
pub fn changes_until<H: Host>(
    host: &H,
    project: &str,
    env: &str,
    m: &FeatureMap,
    until: DateTime<Utc>,
    days: i64,
) -> Changes {
    let r = releases(host, project, env, until, days);
    let unknown = effort_unknown(&r, env, days);
    let features = m.features.iter().map(|f| {
        let (effort, effort_unknown) = cost_of(f, &r, unknown.as_deref());
        FeatureChanges {
            key: f.key.clone(),
            name: f.name.clone(),
            effort,
            effort_unknown,
        }
    });
    Changes {
        days,
        linked: r.linked,
        releases: r.deployed,
        releases_matched: r.matched.len() as i64,
        features: features.collect(),
        effort_unknown: unknown,
    }
}

/// Read the review of `env` for map `m` (version `version`): map health,
/// the releases of the last `days` days, accounts, revenue, the board's comparisons
/// and the findings. The board and the revenue are read as their pages
/// read them; when one cannot be read its part is left unknown.
///
/// # Errors
/// When map health or a query fails.
pub async fn read<H: Host>(
    host: &H,
    project: &str,
    env: &str,
    m: &FeatureMap,
    version: i64,
    days: i64,
) -> Result<Subtraction> {
    let f = Filters {
        environment: env.to_owned(),
        ..Filters::default()
    };
    let q = host.query();
    let now = Utc::now();
    let health = crate::map_health_in(q, project, m, Some(version), &f).await?;
    let (value, board, revenue) = futures::join!(
        value(host, project, m, &f),
        host.full_board(project, &f, Some((m, version))),
        crate::revenue::revenue(q, project, Some(m), &f)
    );
    let mut v = value?;
    if let Ok(b) = board {
        let shares = b.features.iter();
        v.shares = shares
            .filter_map(|x| Some((x.key.clone(), x.share?)))
            .collect();
        v.compared = Some(b.detail.compared.list);
    }
    v.findings = crate::analysed::on_features(host.meta(), project, now);
    v.revenue = revenue
        .ok()
        .map(|r| r.map(|r| r.by_feature).unwrap_or_default());
    v.added_days = added(&crate::inforce::history(host.meta(), project), m, now);
    let r = releases(host, project, env, now, days);
    Ok(review(m, &health, &r, &v, env, days))
}

/// Active users and accounts per feature over 30 days.
async fn value<H: Host>(host: &H, project: &str, m: &FeatureMap, f: &Filters) -> Result<Value> {
    let q = &host.query().with_params(&f.params()?);
    let w = f.clause(VALUE_DAYS)?;
    let src = crate::source(Some(m));
    // With anonymous users, of an average day, as the users of a feature.
    let users = crate::population::users_over("timestamp", crate::Span::days(VALUE_DAYS));
    let active = format!("SELECT {users} AS n FROM events WHERE {w}");
    let accounts = format!(
        "SELECT feature, count(DISTINCT account) AS n FROM {src} WHERE {w} \
         AND feature IS NOT NULL AND account IS NOT NULL GROUP BY feature"
    );
    let (a, b) = futures::join!(q.sql(project, &active), q.sql(project, &accounts));
    Ok(Value {
        active_users: a?.rows.first().map_or(0, |r| int(r, "n")),
        accounts: b?
            .rows
            .iter()
            .filter_map(|r| Some((text(r, "feature")?, int(r, "n"))))
            .collect(),
        ..Value::default()
    })
}

/// Days since each feature of `m` appeared in the map: known only when an
/// older stored version lacks it (under any of its keys).
#[must_use]
pub fn added(
    versions: &[crate::inforce::MapAt],
    m: &FeatureMap,
    now: DateTime<Utc>,
) -> HashMap<String, i64> {
    let mut sorted: Vec<&crate::inforce::MapAt> = versions.iter().collect();
    sorted.sort_by_key(|v| v.version);
    let mut out = HashMap::new();
    for f in &m.features {
        let keys = keys_of(f);
        // The first version with it, after one without it.
        let Some(i) = sorted.iter().position(|v| {
            v.map
                .features
                .iter()
                .any(|x| keys.contains(&x.key.as_str()))
        }) else {
            continue;
        };
        if i == 0 {
            continue;
        }
        let days = (now - sorted[i].saved).num_days();
        out.insert(f.key.clone(), days.max(0));
    }
    out
}

/// The releases of `env` deployed in the `days` days before `now`, as matched
/// to features (metadata only, no query). One whose deploy failed or has only
/// started is not out: the next one has its changes, and would count them
/// again.
fn releases<H: Host>(
    host: &H,
    project: &str,
    env: &str,
    now: DateTime<Utc>,
    days: i64,
) -> Releases {
    let meta = host.meta();
    let since = now.timestamp() - days * 86_400;
    let mut names: Vec<String> = Vec::new();
    let Ok(deploys) = meta.deploys(project, since) else {
        return Releases {
            unread: true,
            ..Releases::default()
        };
    };
    for d in deploys {
        if d.environment != env
            || d.at > now.timestamp()
            || Status::parse(&d.status) != Some(Status::Succeeded)
        {
            continue;
        }
        if let Some(r) = d.release.filter(|r| !names.contains(r)) {
            names.push(r);
        }
    }
    let mut out = Releases {
        linked: host.github(project).is_some(),
        deployed: names.len() as i64,
        ..Releases::default()
    };
    // Newest first, so the reason given is the latest release's.
    for name in names.iter().rev() {
        match meta.release_features(project, env, name) {
            Ok(Some(a)) if a.map_version.is_some() && a.features_with_paths > 0 => {
                out.matched.push(a.features);
            }
            Ok(Some(a)) if a.map_version.is_none() => {
                out.unmatched.get_or_insert_with(|| {
                    "no feature map was saved when they came out".to_owned()
                });
            }
            Ok(Some(_)) => {
                out.unmatched.get_or_insert_with(|| {
                    "the map in force for them declares no `paths`: have the app's agents add them".to_owned()
                });
            }
            Err(_) => out.unread = true,
            Ok(None) => {
                out.unmatched.get_or_insert_with(|| {
                    "their changed files are read from GitHub and matched every hour".to_owned()
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests;
