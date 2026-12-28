//! Insight cards for the Focus board (docs/method.md, step 3).
//!
//! Each card is computed by one SQL pass over the (map-resolved) events,
//! carries the cohort sizes behind its numbers, a suggested next step, and
//! a score used to rank the board. Cards below the minimum cohort sizes are
//! not shown: no insight is better than a misleading one.
//!
//! A family that tests every feature, role or flag at once (stick drivers,
//! role blind spots, flag regressions, flag wins) shows a card only when
//! its p-value passes the family's Benjamini–Hochberg cutoff at a 5% false
//! discovery rate ([`crate::stats::fdr_cutoff`], D-109), on top of its
//! size and lift thresholds: the more candidates, the stricter the test.

use serde::Serialize;
use serde_json::{Map, Value};

use crate::{Filters, Result, TaskValue, USER, int, text};
use openlens_query::QueryEngine;

mod flags;
pub(crate) use self::flags::*;

/// Smallest group size an insight may rest on.
pub const MIN_GROUP: i64 = 8;

/// One insight card.
#[derive(Debug, Clone, Serialize)]
pub struct Insight {
    /// Kind: stick_driver, value_moment, churn_point, friction, role_blind_spot, release_regression, slow_pages, conversion_driver (#713), subtraction (#1082: the server's board page adds it), unhappy (#1085: `insights` and `next_actions` add it).
    pub kind: &'static str,
    /// Headline in plain language.
    pub title: String,
    /// The numbers behind it.
    pub evidence: String,
    /// What to do about it.
    pub next_step: String,
    /// Ranking score (higher first).
    pub score: f64,
    /// Feature, role or release the card is about.
    pub subject: String,
    /// The card's number for a tag on the board's Features table (#618):
    /// a stick driver's retention lift (none when nobody without the
    /// feature stays), a churn point's share of the churned users, a
    /// blind spot role's adoption, a friction card's finish rate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub figure: Option<f64>,
    /// The app outcomes behind the card's feature (#1077, D-171), named
    /// once the board is computed ([`crate::outcomes::tag`]); none when the
    /// map declares none or the card is about no feature.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub app_outcomes: Vec<crate::outcomes::Named>,
    /// Example sessions, at most three: their ids, for their replays and
    /// `session_digest`. An `unhappy` card's are recorded sessions whose
    /// latest answer was *Not great* (#1085, D-181); none for the other
    /// kinds.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sessions: Vec<String>,
}

/// Why the board has no (or few) insights yet.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Readiness {
    /// Users old enough to judge retention (first seen before the churn window).
    pub judged_users: i64,
    /// Needed for retention insights.
    pub needed: i64,
}

fn pct(r: f64) -> String {
    format!("{:.0}%", r * 100.0)
}

fn rows(
    r: std::result::Result<openlens_query::QueryResult, openlens_query::QueryError>,
) -> Result<Vec<Map<String, Value>>> {
    Ok(r?.rows)
}

/// Events of the last 90 days and the cohort judged for retention:
/// identified users first seen inside the window but before the churn
/// window, `retained` = seen within it. "First seen" is the first
/// `$identify` ever, so a returning user is not taken for a new one (their
/// "first week" would be wrong); without identify, users already active on
/// the window's first day are left out for the same reason.
pub(crate) fn cohort_base(src: &str, w: &str, churn: i64) -> String {
    format!(
        "WITH ev AS (SELECT distinct_id, timestamp, feature, event, path, release, session_id FROM {src} WHERE {w} AND {USER}), \
         users AS (SELECT ev.distinct_id, least(min(ev.timestamp), min(p.first_seen)) AS first_seen, max(ev.timestamp) AS last_seen \
                   FROM ev LEFT JOIN persons p ON ev.distinct_id = p.person GROUP BY ev.distinct_id), \
         cohort AS (SELECT distinct_id, first_seen, last_seen, \
                    CASE WHEN last_seen >= now() - INTERVAL '{churn} days' THEN 1 ELSE 0 END AS retained \
                    FROM users WHERE first_seen <= now() - INTERVAL '{churn} days' \
                    AND first_seen > now() - INTERVAL '89 days')"
    )
}

/// The tables the board's insight cards read (#452, D-059): the board's
/// people rows (`person_day` for the closed days, the events for the rest,
/// D-040) and its per-session-day rows (`session_day`, D-047), so no card
/// scans 90 days of events.
pub(crate) struct CardRows {
    /// People rows of the last 90 days.
    pub people90: String,
    /// People rows of the last 30 days.
    pub people30: String,
    /// People rows of the last 30 days, whatever the role filter.
    pub roles30: String,
    /// Per-session-day rows of the last 90 days, whatever the release filter.
    pub sessions90: String,
}

/// [`cohort_base`] on the board's people rows (#452, D-059): `ev` has one
/// row per person, feature and UTC day (with `events`, `first_ts` and
/// `last_ts`), and a person's first and last seen are those of its rows.
pub(crate) fn rolled_cohort_base(people: &str, churn: i64) -> String {
    format!(
        "WITH ev AS (SELECT distinct_id, feature, events, first_ts, last_ts FROM {people} WHERE {USER}), \
         users AS (SELECT ev.distinct_id, least(min(ev.first_ts), min(p.first_seen)) AS first_seen, max(ev.last_ts) AS last_seen \
                   FROM ev LEFT JOIN persons p ON ev.distinct_id = p.person GROUP BY ev.distinct_id), \
         cohort AS (SELECT distinct_id, first_seen, last_seen, \
                    CASE WHEN last_seen >= now() - INTERVAL '{churn} days' THEN 1 ELSE 0 END AS retained \
                    FROM users WHERE first_seen <= now() - INTERVAL '{churn} days' \
                    AND first_seen > now() - INTERVAL '89 days')"
    )
}

/// Compute the board's insight cards from its rollup-backed rows (#452,
/// D-059). Places are features: a person's first week counts the uses of
/// the days whose first use of the feature falls within 7 days of their
/// first visit, and a churned user's last place is the feature of their
/// last event.
pub(crate) async fn compute(
    q: &QueryEngine,
    project: &str,
    tables: &CardRows,
    f: &Filters,
    churn: i64,
    successes: &[(String, String)],
) -> Result<(Vec<Insight>, Readiness)> {
    let q = &q.with_params(&f.params()?);
    let base = rolled_cohort_base(&tables.people90, churn);
    let totals_sql = format!("{base} SELECT count(*) AS n, sum(retained) AS kept FROM cohort");
    let early_sql = format!(
        "{base}, early AS (SELECT e.distinct_id, e.feature, sum(e.events) AS uses FROM ev e JOIN cohort c ON e.distinct_id = c.distinct_id \
           WHERE e.feature IS NOT NULL AND e.first_ts <= c.first_seen + INTERVAL '7 days' GROUP BY e.distinct_id, e.feature) \
         SELECT early.feature AS feature, least(early.uses, 10) AS bucket, count(*) AS users, sum(c.retained) AS kept \
         FROM early JOIN cohort c ON early.distinct_id = c.distinct_id GROUP BY early.feature, least(early.uses, 10)"
    );
    let churn_sql = format!(
        "{base}, churned AS (SELECT distinct_id, last_seen FROM cohort WHERE retained = 0) \
         SELECT e.feature AS place, count(DISTINCT e.distinct_id) AS users \
         FROM ev e JOIN churned ch ON e.distinct_id = ch.distinct_id AND e.last_ts = ch.last_seen \
         WHERE e.feature IS NOT NULL GROUP BY e.feature ORDER BY users DESC LIMIT 5"
    );
    let reach_sql = format!(
        "{base} SELECT r.place, r.users, t.everyone FROM \
         (SELECT feature AS place, count(DISTINCT distinct_id) AS users FROM ev WHERE feature IS NOT NULL GROUP BY feature) r \
         CROSS JOIN (SELECT count(DISTINCT distinct_id) AS everyone FROM ev) t"
    );
    let roles_sql = format!(
        "SELECT role, feature, count(DISTINCT distinct_id) AS users FROM {} \
         WHERE {USER} AND role IS NOT NULL AND feature IS NOT NULL GROUP BY role, feature",
        tables.roles30
    );
    let role_totals_sql = format!(
        "SELECT role, count(DISTINCT distinct_id) AS users FROM {} \
         WHERE {USER} AND role IS NOT NULL GROUP BY role",
        tables.roles30
    );
    let release_sql = format!(
        "SELECT release, count(DISTINCT session_id) AS sessions, \
         count(DISTINCT CASE WHEN errors > 0 THEN session_id END) AS bad, min(first_ts) AS first \
         FROM {} WHERE release IS NOT NULL GROUP BY release ORDER BY first DESC LIMIT 2",
        tables.sessions90
    );
    // A feature's success: one of the map's success events resolving to it,
    // as the board counts tasks (D-038, D-054).
    let friction_sql = (!successes.is_empty()).then(|| {
        format!(
            "SELECT feature, count(DISTINCT distinct_id) AS started, \
             count(DISTINCT CASE WHEN successes > 0 THEN distinct_id END) AS succeeded \
             FROM {} WHERE {USER} AND feature IS NOT NULL GROUP BY feature",
            tables.people30
        )
    });

    let friction_fut = async {
        match &friction_sql {
            Some(s) => Some(q.sql(project, s).await),
            None => None,
        }
    };
    let (totals, early, churned, reach, roles, role_totals, releases, friction) = futures::join!(
        q.sql(project, &totals_sql),
        q.sql(project, &early_sql),
        q.sql(project, &churn_sql),
        q.sql(project, &reach_sql),
        q.sql(project, &roles_sql),
        q.sql(project, &role_totals_sql),
        q.sql(project, &release_sql),
        friction_fut,
    );

    let mut cards = Vec::new();
    let t = rows(totals)?;
    let n_all = t.first().map_or(0, |r| int(r, "n"));
    let kept_all = t.first().map_or(0, |r| int(r, "kept"));
    let readiness = Readiness {
        judged_users: n_all,
        needed: 2 * MIN_GROUP,
    };

    // Stick drivers and the value moment. Every feature with both groups
    // large enough is tested; the drivers are those of the features
    // passing the family's false discovery cutoff (D-109).
    if n_all >= 2 * MIN_GROUP {
        let mut tested: Vec<f64> = Vec::new();
        let mut found: Vec<(f64, Vec<Insight>)> = Vec::new();
        let early = rows(early)?;
        let mut features: Vec<String> = early.iter().filter_map(|r| text(r, "feature")).collect();
        features.sort();
        features.dedup();
        for feat in features {
            let at_least = |k: i64| -> (i64, i64) {
                early
                    .iter()
                    .filter(|r| {
                        text(r, "feature").as_deref() == Some(feat.as_str())
                            && int(r, "bucket") >= k
                    })
                    .fold((0, 0), |(u, kept), r| {
                        (u + int(r, "users"), kept + int(r, "kept"))
                    })
            };
            let (with, kept_with) = at_least(1);
            let (without, kept_without) = (n_all - with, kept_all - kept_with);
            if with < MIN_GROUP || without < MIN_GROUP {
                continue;
            }
            let (ra, rb) = (
                kept_with as f64 / with as f64,
                kept_without as f64 / without as f64,
            );
            let Some(p) = crate::stats::two_proportions_from(MIN_GROUP, ra, with, rb, without)
            else {
                continue;
            };
            tested.push(p);
            if ra > rb + 0.1 {
                let mut these = Vec::new();
                let lift = if rb > 0.0 {
                    format!("{:.1}×", ra / rb)
                } else {
                    "far".into()
                };
                these.push(Insight {
                    kind: "stick_driver",
                    title: format!("Users who use {feat} in their first week stay {lift} more"),
                    evidence: format!(
                        "{} stay with it ({with} users) vs {} without ({without} users)",
                        pct(ra),
                        pct(rb)
                    ),
                    next_step: format!(
                        "Bring new users to {feat} during onboarding, and make it easy to find."
                    ),
                    score: (ra - rb) * (with.min(without) as f64).sqrt() * 2.0,
                    subject: feat.clone(),
                    figure: (rb > 0.0).then_some(ra / rb),
                    app_outcomes: Vec::new(),
                    sessions: Vec::new(),
                });
                // Value moment: the repetition threshold with the best gap.
                let mut best: Option<(i64, f64, f64, i64)> = None;
                for k in [2, 3, 5] {
                    let (wk, kk) = at_least(k);
                    let (ok, okk) = (n_all - wk, kept_all - kk);
                    if wk < MIN_GROUP || ok < MIN_GROUP {
                        continue;
                    }
                    let (a, b) = (kk as f64 / wk as f64, okk as f64 / ok as f64);
                    if best.is_none_or(|(_, ba, bb, _)| a - b > ba - bb) {
                        best = Some((k, a, b, wk));
                    }
                }
                if let Some((k, a, b, wk)) = best
                    && a - b > ra - rb
                {
                    these.push(Insight {
                        kind: "value_moment",
                        title: format!("Value moment: {feat} {k}+ times in week 1"),
                        evidence: format!(
                            "{} of those {wk} users stay, vs {} of everyone else",
                            pct(a),
                            pct(b)
                        ),
                        next_step: format!(
                            "Design the first week so new users reach {feat} {k} times."
                        ),
                        score: (a - b) * (wk as f64).sqrt() * 2.2,
                        subject: feat.clone(),
                        figure: None,
                        app_outcomes: Vec::new(),
                        sessions: Vec::new(),
                    });
                }
                found.push((p, these));
            }
        }
        let cut = crate::stats::fdr_cutoff(&tested, crate::stats::FDR);
        for (p, these) in found {
            if crate::stats::discovered(cut, p) {
                cards.extend(these);
            }
        }
    }

    // Churn points: where churned users were last seen, against how many users visit it at all.
    let churned = rows(churned)?;
    let reach = rows(reach)?;
    let n_churned = n_all - kept_all;
    let n_users: i64 = reach.first().map_or(0, |r| int(r, "everyone")).max(1);
    if n_churned >= MIN_GROUP
        && let Some(top) = churned.first()
    {
        let place = text(top, "place").unwrap_or_default();
        let share = int(top, "users") as f64 / n_churned as f64;
        let visits = reach
            .iter()
            .find(|r| text(r, "place").as_deref() == Some(place.as_str()))
            .map_or(0, |r| int(r, "users"));
        let base_share = visits as f64 / n_users as f64;
        if share >= 0.25 && share > base_share * 1.2 && int(top, "users") >= MIN_GROUP {
            cards.push(Insight {
                kind: "churn_point",
                title: format!("{} of churned users were last seen in {place}", pct(share)),
                evidence: format!(
                    "{} of {n_churned} churned users; only {} of all users ever go there",
                    int(top, "users"),
                    pct(base_share)
                ),
                next_step: format!(
                    "Look at what happens in {place}: errors, confusing steps, or a pricing wall."
                ),
                score: share * (n_churned as f64).sqrt() * 1.8,
                subject: place,
                figure: Some(share),
                app_outcomes: Vec::new(),
                sessions: Vec::new(),
            });
        }
    }

    // Role blind spots: a feature most roles adopt, one role never touches.
    let roles = rows(roles)?;
    let role_users: Vec<(String, i64)> = rows(role_totals)?
        .iter()
        .filter_map(|r| Some((text(r, "role")?, int(r, "users"))))
        .collect();
    let total_role_users: i64 = role_users.iter().map(|(_, n)| n).sum();
    let mut feats: Vec<String> = roles.iter().filter_map(|r| text(r, "feature")).collect();
    feats.sort();
    feats.dedup();
    // Every role and feature pair is tested; the blind spots are those
    // passing the family's false discovery cutoff (D-109).
    let mut tested: Vec<f64> = Vec::new();
    let mut found: Vec<(f64, Insight)> = Vec::new();
    for feat in &feats {
        let used = |role: &str| {
            roles
                .iter()
                .find(|r| {
                    text(r, "role").as_deref() == Some(role)
                        && text(r, "feature").as_deref() == Some(feat.as_str())
                })
                .map_or(0, |r| int(r, "users"))
        };
        let overall: i64 = role_users.iter().map(|(r, _)| used(r)).sum();
        for (role, n) in &role_users {
            if *n < MIN_GROUP || role.starts_with("unmatched:") {
                continue;
            }
            let others = total_role_users - n;
            let others_used = overall - used(role);
            if others < MIN_GROUP {
                continue;
            }
            let (mine, theirs) = (
                used(role) as f64 / *n as f64,
                others_used as f64 / others as f64,
            );
            let Some(p) = crate::stats::two_proportions_from(MIN_GROUP, mine, *n, theirs, others)
            else {
                continue;
            };
            tested.push(p);
            if theirs >= 0.3 && mine <= theirs * 0.2 {
                found.push((p, Insight {
                    kind: "role_blind_spot",
                    title: format!("{role}s almost never use {feat}"),
                    evidence: format!("{} of {n} {role}s vs {} of other users", pct(mine), pct(theirs)),
                    next_step: format!("Do {role}s need {feat}? If yes, surface it in their screens; if no, hide it for them."),
                    score: (theirs - mine) * (*n as f64).sqrt() * 1.2,
                    subject: format!("{role}:{feat}"),
                    figure: Some(mine),
                    app_outcomes: Vec::new(),
                    sessions: Vec::new(),
                }));
            }
        }
    }
    let cut = crate::stats::fdr_cutoff(&tested, crate::stats::FDR);
    cards.extend(
        found
            .into_iter()
            .filter(|(p, _)| crate::stats::discovered(cut, *p))
            .map(|(_, card)| card),
    );

    // Release regression.
    let rel = rows(releases)?;
    if let [new, old] = rel.as_slice() {
        let rate = |r: &Map<String, Value>| int(r, "bad") as f64 / int(r, "sessions").max(1) as f64;
        let (rn, ro) = (rate(new), rate(old));
        // The release comparison's error rule, shared with the verdict
        // (#522, D-067).
        if crate::verdict::errors_regressed(
            int(new, "sessions"),
            int(new, "bad"),
            int(old, "sessions"),
            int(old, "bad"),
        ) {
            let name = text(new, "release").unwrap_or_default();
            cards.push(Insight {
                kind: "release_regression",
                title: format!(
                    "Release {name}: sessions with errors went from {} to {}",
                    pct(ro),
                    pct(rn)
                ),
                evidence: format!(
                    "{} sessions on {name}, {} on {}",
                    int(new, "sessions"),
                    int(old, "sessions"),
                    text(old, "release").unwrap_or_default()
                ),
                next_step: format!(
                    "Check the errors introduced by {name} (Events page, filter by release)."
                ),
                score: (rn - ro) * (int(new, "sessions") as f64).sqrt() * 2.5,
                subject: name,
                figure: None,
                app_outcomes: Vec::new(),
                sessions: Vec::new(),
            });
        }
    }

    // Friction: started a feature, rarely reached its success event.
    if let Some(fr) = friction {
        for r in fr?.rows {
            let (feat, started, done) = (
                text(&r, "feature").unwrap_or_default(),
                int(&r, "started"),
                int(&r, "succeeded"),
            );
            if !successes.iter().any(|(k, _)| *k == feat) || started < MIN_GROUP {
                continue;
            }
            let rate = done as f64 / started as f64;
            if rate < 0.5 {
                cards.push(Insight {
                    kind: "friction",
                    title: format!("Only {} of users who start {feat} finish it", pct(rate)),
                    evidence: format!(
                        "{done} of {started} users reached its success event in 30 days"
                    ),
                    next_step: format!(
                        "Walk through {feat} as a new user: find the step where people give up."
                    ),
                    score: (1.0 - rate) * (started as f64).sqrt(),
                    subject: feat,
                    figure: Some(rate),
                    app_outcomes: Vec::new(),
                    sessions: Vec::new(),
                });
            }
        }
    }

    cards.sort_by(|a, b| b.score.total_cmp(&a.score));
    Ok((cards, readiness))
}

/// Slow pages, from the vitals already on the board. The next step is the
/// vital's first action (#408), after its dominant cause when known.
pub(crate) fn slow_pages(vitals: &[crate::Vital], why: &[crate::VitalReport]) -> Option<Insight> {
    let v = vitals
        .iter()
        .find(|v| v.rating == "poor" && v.samples >= MIN_GROUP)?;
    let report = why.iter().find(|r| r.name == v.name);
    let first = report
        .and_then(crate::VitalReport::first_action)
        .or_else(|| {
            crate::vitals_guide(&v.name)
                .and_then(|g| g.causes.first())
                .and_then(|c| c.actions.first().copied())
        })
        .unwrap_or("Trim images, scripts and blocking requests.");
    // The guilty element and its page when the SDK named one (#467), else
    // the worst page.
    let worst = match report.and_then(|r| r.elements.first()) {
        Some(c) => format!(" Start with {} on {}.", c.element, c.path),
        None => report
            .and_then(|r| r.worst_pages.first())
            .map_or_else(String::new, |p| format!(" Start with {}.", p.path)),
    };
    // A slow first byte spent on the connection or the visitor's network is
    // not the app's code (#958): said so, and ranked lower.
    let ttfb = report.and_then(|r| r.ttfb.as_ref());
    let where_ = ttfb.map_or_else(String::new, |t| format!(". {}", t.sentence()));
    let not_app = ttfb.is_some_and(|t| t.not_the_app);
    Some(Insight {
        kind: "slow_pages",
        title: format!(
            "Pages feel slow: {} p75 is {}",
            v.name,
            crate::vitals::show(&v.name, v.p75)
        ),
        evidence: format!(
            "{} measurements in the last 7 days, rated poor{where_}",
            v.samples
        ),
        next_step: format!("{first}{worst}"),
        score: (v.samples as f64).sqrt() * if not_app { 0.2 } else { 0.5 },
        subject: v.name.clone(),
        figure: None,
        app_outcomes: Vec::new(),
        sessions: Vec::new(),
    })
}

/// A frequent path into a success event.
#[derive(Debug, Clone, Serialize)]
pub struct Journey {
    /// The success event the path leads to.
    pub success: String,
    /// The feature this success belongs to; the features, comma-separated,
    /// when several share the success event.
    pub feature: String,
    /// Up to 3 features used before the first success, oldest first (D-059).
    pub path: Vec<String>,
    /// Users who took this path.
    pub users: i64,
    /// Share of the users who reached the success.
    pub share: f64,
}

/// Top 3 paths of users (#1170, D-195) into the first success of each success event (at most 4
/// events; features sharing an event share its paths):
/// the last three distinct features a user started in the day before
/// reaching it for the first time. `sf` is the first use of each feature in
/// each session over the last 30 days ([`crate::board_sessions::feature_rows`]):
/// `session_feature_day` for the closed days, the events for the rest
/// (#452, D-059). The first success comes from the success rows `firsts`
/// (`success_day` for the closed days, the events of the success event
/// for the rest, D-062).
///
/// The answer is kept for [`JOURNEYS_FOR`] per data root, project, filters
/// and success events (#730): four queries of about 2 s each at 4 M events,
/// for a 30-day aggregate that new data barely moves, were paid again on
/// every recompute of every board (after each flush). A new feature map
/// with other success events is another key.
pub(crate) async fn journeys(
    q: &QueryEngine,
    project: &str,
    firsts: &crate::board_success::SuccessRows<'_>,
    sf: &str,
    f: &Filters,
    successes: &[(String, String)],
) -> Result<Vec<Journey>> {
    // The first identified person changes who is a user (D-191): another key.
    let anyone = crate::any_person(q, project).await?;
    let key = format!(
        "{}\u{0}{project}\u{0}{anyone}\u{0}{f:?}\u{0}{successes:?}",
        q.root().display()
    );
    if let Some(kept) = journeys_kept(&key) {
        return Ok(kept);
    }
    let out = journeys_now(q, project, firsts, sf, f, successes).await?;
    keep_journeys(key, &out);
    Ok(out)
}

/// How long computed journeys are reused.
pub(crate) const JOURNEYS_FOR: std::time::Duration = std::time::Duration::from_secs(3600);
/// Journeys kept at most (one per board key; the oldest goes first).
const JOURNEYS_KEPT: usize = 256;

type JourneyCache =
    std::sync::Mutex<std::collections::HashMap<String, (std::time::Instant, Vec<Journey>)>>;

fn journey_cache() -> &'static JourneyCache {
    static CACHE: std::sync::OnceLock<JourneyCache> = std::sync::OnceLock::new();
    CACHE.get_or_init(JourneyCache::default)
}

/// The journeys kept for `key`, when they are recent enough. A poisoned
/// lock reads as nothing kept: the journeys are computed again.
fn journeys_kept(key: &str) -> Option<Vec<Journey>> {
    let cache = journey_cache().lock().ok()?;
    let (at, j) = cache.get(key)?;
    (at.elapsed() < JOURNEYS_FOR).then(|| j.clone())
}

fn keep_journeys(key: String, j: &[Journey]) {
    let Ok(mut cache) = journey_cache().lock() else {
        return;
    };
    cache.retain(|_, (at, _)| at.elapsed() < JOURNEYS_FOR);
    if cache.len() >= JOURNEYS_KEPT
        && let Some(oldest) = cache
            .iter()
            .min_by_key(|(_, (at, _))| *at)
            .map(|(k, _)| k.clone())
    {
        cache.remove(&oldest);
    }
    cache.insert(key, (std::time::Instant::now(), j.to_vec()));
}

/// [`journeys`], computed.
async fn journeys_now(
    q: &QueryEngine,
    project: &str,
    firsts: &crate::board_success::SuccessRows<'_>,
    sf: &str,
    f: &Filters,
    successes: &[(String, String)],
) -> Result<Vec<Journey>> {
    let q = &q.with_params(&f.params()?);
    let mut out = Vec::new();
    // The paths depend on the success event alone, so features that share
    // one get a single set of rows, labelled with all of them (#555).
    let mut by_event: Vec<(String, String)> = Vec::new();
    for (feature, ev) in successes {
        match by_event.iter_mut().find(|(_, e)| e == ev) {
            Some((names, _)) => {
                names.push_str(", ");
                names.push_str(feature);
            }
            None => by_event.push((feature.clone(), ev.clone())),
        }
    }
    by_event.truncate(4);
    if by_event.is_empty() {
        return Ok(out);
    }
    // One query for every success event (#748), partitioned by event,
    // instead of one each: the feature rows are read once, and only for
    // the people who reached a success (`sf` reads `firsts`).
    let events = by_event
        .iter()
        .map(|(_, e)| openlens_sqlgen::quote(e))
        .collect::<Vec<_>>()
        .join(", ");
    let rows = firsts.rows_in(f, crate::Span::days(30), &events)?;
    let sql = format!(
        "WITH firsts AS (SELECT distinct_id, event, min(first_ts) AS t FROM {rows} WHERE {USER} GROUP BY distinct_id, event), \
         sf AS (SELECT session_id, distinct_id, feature, first_ts FROM {sf}), \
         before AS (SELECT f.event AS ev, sf.distinct_id, sf.first_ts AS timestamp, sf.feature AS place FROM sf \
                    JOIN firsts f ON sf.distinct_id = f.distinct_id \
                    WHERE sf.first_ts < f.t AND sf.first_ts >= f.t - INTERVAL '1 day'), \
         dedup AS (SELECT ev, distinct_id, timestamp, place, \
                   lag(place) OVER (PARTITION BY ev, distinct_id ORDER BY timestamp, place) AS prev FROM before), \
         ranked AS (SELECT ev, distinct_id, place, \
                    row_number() OVER (PARTITION BY ev, distinct_id ORDER BY timestamp DESC, place DESC) AS rn \
                    FROM dedup WHERE prev IS NULL OR prev <> place), \
         paths AS (SELECT p1.ev AS ev, p3.place AS a, p2.place AS b, p1.place AS c, count(*) AS users \
                   FROM ranked p1 \
                   LEFT JOIN ranked p2 ON p1.ev = p2.ev AND p1.distinct_id = p2.distinct_id AND p2.rn = 2 \
                   LEFT JOIN ranked p3 ON p1.ev = p3.ev AND p1.distinct_id = p3.distinct_id AND p3.rn = 3 \
                   WHERE p1.rn = 1 GROUP BY p1.ev, p3.place, p2.place, p1.place), \
         top AS (SELECT ev, a, b, c, users, \
                 row_number() OVER (PARTITION BY ev ORDER BY users DESC, c, b, a) AS k FROM paths), \
         reached AS (SELECT event AS ev, count(*) AS reached FROM firsts GROUP BY event) \
         SELECT t.ev AS ev, t.a AS a, t.b AS b, t.c AS c, t.users AS users, r.reached AS reached \
         FROM top t JOIN reached r ON t.ev = r.ev WHERE t.k <= 3 ORDER BY t.ev, t.k"
    );
    let res = q.sql(project, &sql).await?;
    for (feature, ev) in &by_event {
        for r in res
            .rows
            .iter()
            .filter(|r| text(r, "ev").as_deref() == Some(ev.as_str()))
        {
            let users = int(r, "users");
            let reached = int(r, "reached").max(1);
            if users < 3 {
                continue;
            }
            let path: Vec<String> = ["a", "b", "c"].iter().filter_map(|k| text(r, k)).collect();
            out.push(Journey {
                success: ev.clone(),
                feature: feature.clone(),
                path,
                users,
                share: users as f64 / reached as f64,
            });
        }
    }
    Ok(out)
}

/// Session KPIs of one side of a flag.
#[derive(Debug, Clone, Default, Serialize)]
pub struct CohortStats {
    /// Distinct users of these sessions (identified people, else every
    /// visitor, D-191); the sessions are everyone's.
    pub users: i64,
    /// Sessions.
    pub sessions: i64,
    /// Mean duration of non-bounce sessions, seconds.
    pub avg_secs: f64,
    /// Feature uses per session.
    pub tasks_per_session: f64,
    /// Share of sessions with an error.
    pub error_rate: f64,
    /// Standard deviation of feature uses per session.
    pub tasks_sd: f64,
    /// The value number (D-165): task completion, else the share of
    /// sessions with a completed task (any feature use).
    pub value: TaskValue,
}

/// Users with a flag on, against everyone else (last 30 days).
#[derive(Debug, Clone, Serialize)]
pub struct FlagCohort {
    /// Flag key.
    pub flag: String,
    /// Sessions where the flag was on.
    pub with: CohortStats,
    /// All other sessions.
    pub without: CohortStats,
    /// p-value of the difference in sessions with errors (`None`: too few sessions).
    pub p_errors: Option<f64>,
    /// p-value of the difference in tasks per session: shown, not judged
    /// (D-165).
    pub p_tasks: Option<f64>,
    /// p-value of the difference in the value number (two proportions,
    /// D-165).
    pub p_value: Option<f64>,
}

pub(crate) fn valid_flag(k: &str) -> bool {
    !k.is_empty()
        && k.len() <= 64
        && k.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// Cards for flags whose cohort clearly differs from everyone else. The
/// error p-values of the flags shown are one family and their task
/// p-values another, each held to its false discovery cutoff (D-109).
pub(crate) fn flag_cards(cohorts: &[FlagCohort]) -> Vec<Insight> {
    let mut cards = Vec::new();
    let judged: Vec<&FlagCohort> = cohorts
        .iter()
        .filter(|c| c.with.users >= MIN_GROUP && c.without.users >= MIN_GROUP)
        .collect();
    let cutoff = |pick: fn(&FlagCohort) -> Option<f64>| {
        let ps: Vec<f64> = judged.iter().filter_map(|c| pick(c)).collect();
        crate::stats::fdr_cutoff(&ps, crate::stats::FDR)
    };
    let (cut_errors, cut_value) = (cutoff(|c| c.p_errors), cutoff(|c| c.p_value));
    let sig =
        |cut: Option<f64>, p: Option<f64>| p.is_some_and(|p| crate::stats::discovered(cut, p));
    for c in judged {
        let (w, o) = (&c.with, &c.without);
        if w.error_rate > o.error_rate * 1.5
            && w.error_rate - o.error_rate > 0.03
            && sig(cut_errors, c.p_errors)
        {
            cards.push(Insight {
                kind: "flag_regression",
                title: format!(
                    "Flag {}: sessions with errors {} vs {} without it",
                    c.flag,
                    pct(w.error_rate),
                    pct(o.error_rate)
                ),
                evidence: format!(
                    "{} users / {} sessions with the flag, {} / {} without (p = {:.3})",
                    w.users,
                    w.sessions,
                    o.users,
                    o.sessions,
                    c.p_errors.unwrap_or(1.0)
                ),
                next_step: format!(
                    "Hold the {} rollout and check its errors (Events, filter $error).",
                    c.flag
                ),
                score: (w.error_rate - o.error_rate) * (w.sessions as f64).sqrt() * 2.5,
                subject: c.flag.clone(),
                figure: None,
                app_outcomes: Vec::new(),
                sessions: Vec::new(),
            });
        } else if let (Some(wr), Some(or)) = (w.value.rate, o.value.rate)
            && wr - or >= crate::verdict::MIN_MOVE
            && sig(cut_value, c.p_value)
        {
            // The value number (D-165): more started tasks completed, or
            // more sessions with a completed task without success events.
            let what = if w.value.completion {
                "task completion"
            } else {
                "sessions with a completed task"
            };
            cards.push(Insight {
                kind: "flag_win",
                title: format!(
                    "Flag {}: {what} {} vs {} without it",
                    c.flag,
                    pct(wr),
                    pct(or)
                ),
                evidence: format!(
                    "{} of {} vs {} of {} ({} vs {} users, p = {:.3})",
                    w.value.completed,
                    w.value.started,
                    o.value.completed,
                    o.value.started,
                    w.users,
                    o.users,
                    c.p_value.unwrap_or(1.0)
                ),
                next_step: format!("Widen the {} rollout and keep watching errors.", c.flag),
                score: (wr - or) * (w.users as f64).sqrt() * 2.5,
                subject: c.flag.clone(),
                figure: None,
                app_outcomes: Vec::new(),
                sessions: Vec::new(),
            });
        }
    }
    cards
}

/// One step of a funnel.
#[derive(Debug, Clone, Serialize)]
pub struct FunnelStep {
    /// Event name.
    pub event: String,
    /// Users who reached this step in order.
    pub users: i64,
    /// Share of the first step's users.
    pub conversion: f64,
    /// Median seconds from the previous step (0 for the first).
    pub median_secs: f64,
}

/// A feature's declared steps as a funnel (last 30 days, each step within
/// a day of the first, in order).
#[derive(Debug, Clone, Serialize)]
pub struct Funnel {
    /// Feature key.
    pub feature: String,
    /// The steps.
    pub steps: Vec<FunnelStep>,
}

/// Funnels of users (#1170, D-195) for up to 4 features that declare 2–8 steps (success appended
/// when it is not the last step already).
pub(crate) async fn funnels(
    q: &QueryEngine,
    project: &str,
    src: &str,
    f: &Filters,
    defs: &[(String, Vec<String>)],
) -> Result<Vec<Funnel>> {
    let q = &q.with_params(&f.params()?);
    let w = f.clause(30)?;
    let runs = defs.iter().take(4).filter(|(_, s)| (2..=8).contains(&s.len())).map(|(feature, steps)| {
        let lit = |e: &str| openlens_sqlgen::quote(e);
        // Each step carries the first step's time (t0) so every later step
        // must happen within a day of starting.
        // Only the steps' events are read (#502): no step looks at others.
        let names = steps.iter().map(|s| lit(s)).collect::<Vec<_>>().join(", ");
        let mut ctes = vec![format!(
            "ev AS (SELECT distinct_id, timestamp, event FROM {src} WHERE {w} AND {USER} AND event IN ({names})), \
             s0 AS (SELECT distinct_id, min(timestamp) AS t, min(timestamp) AS t0 FROM ev WHERE event = {} GROUP BY distinct_id)",
            lit(&steps[0])
        )];
        for (i, step) in steps.iter().enumerate().skip(1) {
            ctes.push(format!(
                "s{i} AS (SELECT e.distinct_id, min(e.timestamp) AS t, min(p.t0) AS t0 FROM ev e \
                 JOIN s{p} p ON e.distinct_id = p.distinct_id \
                 WHERE e.event = {} AND e.timestamp >= p.t AND e.timestamp <= p.t0 + INTERVAL '1 day' \
                 GROUP BY e.distinct_id)",
                lit(step),
                p = i - 1
            ));
        }
        let selects: Vec<String> = (0..steps.len())
            .map(|i| {
                if i == 0 {
                    "SELECT 0 AS step, count(*) AS users, CAST(0.0 AS DOUBLE) AS med FROM s0".to_owned()
                } else {
                    format!(
                        "SELECT {i} AS step, count(*) AS users, \
                         approx_median(date_part('epoch', s{i}.t) - date_part('epoch', s{p}.t)) AS med \
                         FROM s{i} JOIN s{p} ON s{i}.distinct_id = s{p}.distinct_id",
                        p = i - 1
                    )
                }
            })
            .collect();
        let sql = format!("WITH {} {} ORDER BY step", ctes.join(", "), selects.join(" UNION ALL "));
        async move { (feature.clone(), steps.clone(), q.sql(project, &sql).await) }
    });
    let mut out = Vec::new();
    for (feature, steps, res) in futures::future::join_all(runs).await {
        let rows = res?.rows;
        let first = rows.first().map_or(0, |r| int(r, "users")).max(1);
        let steps = steps
            .iter()
            .enumerate()
            .map(|(i, ev)| {
                let r = rows.iter().find(|r| int(r, "step") == i as i64);
                let users = r.map_or(0, |r| int(r, "users"));
                FunnelStep {
                    event: ev.clone(),
                    users,
                    conversion: users as f64 / first as f64,
                    median_secs: r
                        .and_then(|r| r.get("med"))
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0),
                }
            })
            .collect();
        out.push(Funnel { feature, steps });
    }
    Ok(out)
}

/// A card for the biggest drop-off in a funnel with enough users.
pub(crate) fn funnel_cards(funnels: &[Funnel]) -> Vec<Insight> {
    let mut cards = Vec::new();
    for fun in funnels {
        let Some(first) = fun.steps.first() else {
            continue;
        };
        if first.users < MIN_GROUP {
            continue;
        }
        let worst = fun
            .steps
            .windows(2)
            .map(|w| {
                (
                    w[1].event.clone(),
                    w[0].event.clone(),
                    if w[0].users > 0 {
                        1.0 - w[1].users as f64 / w[0].users as f64
                    } else {
                        0.0
                    },
                    w[0].users,
                )
            })
            .max_by(|a, b| a.2.total_cmp(&b.2));
        if let Some((to, from, drop, base)) = worst
            && drop >= 0.4
        {
            cards.push(Insight {
                kind: "funnel_drop",
                title: format!("{}: {} of users stop between {from} and {to}", fun.feature, pct(drop)),
                evidence: format!("{base} reached {from}; {} of the {} who started finished", pct(fun.steps.last().map_or(0.0, |s| s.conversion)), first.users),
                next_step: format!("Look at the {from} → {to} step of {}: what is missing, slow or confusing there?", fun.feature),
                score: drop * (base as f64).sqrt() * 1.4,
                subject: format!("{}:{to}", fun.feature),
                figure: None,
                app_outcomes: Vec::new(),
                sessions: Vec::new(),
            });
        }
    }
    cards
}
