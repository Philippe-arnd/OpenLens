//! The lifecycle (#708, D-111): visitor → account created → activated →
//! paid → retained / churned, with fixed definitions (docs/kpis.md).
//!
//! A stage shows only when its data exists: visitors when the window has
//! anonymous traffic, invited when a new account accepted an invitation
//! (`invite_accepted`, #1103), activated when the map declares success events,
//! paid when someone pays (their plan resolves to a paid plan of the
//! map's `plans:`, #714; without `plans:`, a success event carries
//! revenue), retention when the window ends now or yesterday. An internal tool,
//! where everyone is identified, sees account → activated → retained
//! with no setting (D-014).
//!
//! Every number is aggregated in SQL (the engine returns at most 10 000
//! rows): the people rows of the board (`person_day` for the closed days,
//! D-038, D-040) give each person's last event and success events; the
//! `persons` table their signup (`signed_up`, else the first `$identify`,
//! #707); `raw_events`, cut to the ids of `person_aliases`, the accounts
//! whose anonymous visits were linked; each person's last plan in the
//! window (or, without `plans:`, the success events), the payers.

use chrono::{DateTime, Utc};
use openlens_event::invite::ACCEPTED;
use openlens_featuremap::FeatureMap;
use openlens_query::{Daily, QueryEngine};
use serde::Serialize;

use crate::board_people::People;
use crate::keylist::among;
use crate::population::FOLLOWED;
use crate::{Filters, NOT_SERVER, Result, Span, USER, before, int, lookups, source, text};

/// What the lifecycle is split by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    /// One line for everyone.
    None,
    /// Each person's first landing channel in the window.
    Channel,
    /// Each person's first role in the window (the map's canonical role).
    Role,
    /// Each person's plan at their last event of the window, as for who
    /// pays.
    Plan,
    /// The release of each person's first event in the window.
    Release,
}

impl By {
    /// `channel`, `role`, `plan` or `release`; anything else is no split.
    #[must_use]
    pub fn parse(by: Option<&str>) -> Self {
        match by {
            Some("channel") => Self::Channel,
            Some("role") => Self::Role,
            Some("plan") => Self::Plan,
            Some("release") => Self::Release,
            _ => Self::None,
        }
    }

    /// Its name, none for no split.
    #[must_use]
    pub fn name(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Channel => Some("channel"),
            Self::Role => Some("role"),
            Self::Plan => Some("plan"),
            Self::Release => Some("release"),
        }
    }
}

/// One stage of the lifecycle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Stage {
    /// `visitor`, `account`, `invited`, `activated`, `paid` or `retained`.
    pub key: &'static str,
    /// People at this stage. Of the visitors, with anonymous users, those of
    /// an average day (D-341).
    pub people: i64,
}

/// The visitor → account rate (D-111).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct VisitorRate {
    /// False in cookieless mode: anonymous ids change every day and are
    /// never linked to an account (rule 11).
    pub available: bool,
    /// Why it is not available.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// Anonymous visitors of the window never linked to a user, each id once:
    /// what the rates are made from. In cookieless mode with anonymous users,
    /// where there is no rate, those of an average day.
    pub visitors: i64,
    /// Accounts created in the window with a linked anonymous visit in it.
    pub linked_accounts: i64,
    /// Every account created in the window.
    pub accounts: i64,
    /// Lower bound: `linked_accounts / (visitors + linked_accounts)`.
    pub rate: f64,
    /// Upper bound: `accounts / (visitors + accounts)`.
    pub upper: f64,
}

/// Retention of the accounts created in the window (D-111).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Retention {
    /// Accounts created before the churn window started: old enough to judge.
    pub judged: i64,
    /// Of them, active in the last 7 days.
    pub retained: i64,
    /// Of them, inactive for longer than the churn window.
    pub churned: i64,
}

/// The people who signed up before the window and were active in it
/// (#1006, D-159): the existing base, outside the signup cohort.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Existing {
    /// Signed up before the window, with an event in it.
    pub active: i64,
    /// Of them, active in the last 7 days.
    pub retained_7d: i64,
    /// Of them, inactive for longer than the churn window (their last
    /// event in the window is older than it).
    pub churned: i64,
}

/// The lifecycle of one group (or everyone).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LifecycleLine {
    /// The group (channel, role, plan or release; empty without a split).
    pub value: String,
    /// The stages with data, in order.
    pub stages: Vec<Stage>,
    /// When the window has anonymous traffic.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visitor_rate: Option<VisitorRate>,
    /// When the window ends now, or as today starts (D-373).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retention: Option<Retention>,
    /// The existing base (#1006, D-159), when there is a retention.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub existing: Option<Existing>,
}

/// The lifecycle report.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Lifecycle {
    /// Days the window covers.
    pub days: i64,
    /// The churn window (`churn_after_days`).
    pub churn_days: i64,
    /// Everyone.
    pub total: LifecycleLine,
    /// What the groups are split by.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<&'static str>,
    /// Per group, most accounts first (at most 50).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<LifecycleLine>,
    /// Why the signup cohort is empty, when it is: no signup in the
    /// window while existing users are active (#1006), or nothing at all.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl Lifecycle {
    /// Nothing to show: no account created, no visitor and no active
    /// existing user. The board hides its block only then (#1006); a
    /// [`note`](Self::note) alone does not hide it.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.total.stages.iter().all(|s| s.people == 0)
            && self.total.existing.as_ref().is_none_or(|e| e.active == 0)
    }
}

/// The raw counts of one group.
#[derive(Debug, Clone, Default)]
struct Counts {
    /// Never-linked visitors: each id once, or, with anonymous users, each
    /// person once a day.
    visitors: i64,
    /// The ids of these visitors, each one once.
    ids: i64,
    cookieless: i64,
    linked: i64,
    /// The days on which the `linked` accounts came logged out, one per
    /// account and day.
    linked_days: i64,
    accounts: i64,
    invited: i64,
    activated: i64,
    paid: i64,
    judged: i64,
    retained: i64,
    churned: i64,
    existing: i64,
    existing_retained: i64,
    existing_churned: i64,
}

impl Counts {
    fn add(&mut self, o: &Counts) {
        self.visitors += o.visitors;
        self.ids += o.ids;
        self.cookieless += o.cookieless;
        self.linked += o.linked;
        self.linked_days += o.linked_days;
        self.accounts += o.accounts;
        self.invited += o.invited;
        self.activated += o.activated;
        self.paid += o.paid;
        self.judged += o.judged;
        self.retained += o.retained;
        self.churned += o.churned;
        self.existing += o.existing;
        self.existing_retained += o.existing_retained;
        self.existing_churned += o.existing_churned;
    }
}

/// Which stages have data, decided once for every group.
#[derive(Debug, Clone, Copy)]
struct Present {
    visitors: bool,
    cookieless: bool,
    invited: bool,
    activated: bool,
    paid: bool,
    retention: bool,
    /// How the visitors are counted over the window.
    daily: Daily,
    span: Span,
}

fn ratio(n: i64, of: i64) -> f64 {
    if of > 0 { n as f64 / of as f64 } else { 0.0 }
}

/// Why the visitor → account rate is not available in cookieless mode.
const COOKIELESS: &str = "not available in cookieless mode: anonymous visitors get a new id every day and are never linked to the account they create";

fn line(value: String, c: &Counts, p: Present) -> LifecycleLine {
    let mut stages = Vec::new();
    // Visitors come before the first user, so the days are those of all.
    let visitors = |n: i64| p.span.mean(p.daily.of_all(), n);
    if p.visitors {
        // Counted like `visitors`: once, or once a day.
        let linked = if p.daily.on() {
            c.linked_days
        } else {
            c.linked
        };
        stages.push(Stage {
            key: "visitor",
            people: visitors(c.visitors + linked),
        });
    }
    stages.push(Stage {
        key: "account",
        people: c.accounts,
    });
    if p.invited {
        stages.push(Stage {
            key: "invited",
            people: c.invited,
        });
    }
    if p.activated {
        stages.push(Stage {
            key: "activated",
            people: c.activated,
        });
    }
    if p.paid {
        stages.push(Stage {
            key: "paid",
            people: c.paid,
        });
    }
    if p.retention {
        stages.push(Stage {
            key: "retained",
            people: c.retained,
        });
    }
    let visitor_rate = p.visitors.then(|| VisitorRate {
        available: !p.cookieless,
        why: p.cookieless.then(|| COOKIELESS.to_owned()),
        visitors: if p.cookieless {
            visitors(c.visitors)
        } else {
            c.ids
        },
        linked_accounts: c.linked,
        accounts: c.accounts,
        rate: if p.cookieless {
            0.0
        } else {
            ratio(c.linked, c.ids + c.linked)
        },
        upper: if p.cookieless {
            0.0
        } else {
            ratio(c.accounts, c.ids + c.accounts)
        },
    });
    let retention = p.retention.then_some(Retention {
        judged: c.judged,
        retained: c.retained,
        churned: c.churned,
    });
    // Like retention, relative to now: only for a window that ends now.
    let existing = p.retention.then_some(Existing {
        active: c.existing,
        retained_7d: c.existing_retained,
        churned: c.existing_churned,
    });
    LifecycleLine {
        value,
        stages,
        visitor_rate,
        retention,
        existing,
    }
}

/// What the lifecycle reads, shared with the board (which has built most
/// of it already).
pub(crate) struct Reads<'a> {
    /// The event source (the map's roles and features).
    pub src: &'a str,
    /// The board's people rows.
    pub people: &'a People<'a>,
    /// The test of a declared success event, as SQL on `event` (empty
    /// without any).
    pub success_list: &'a str,
    /// The churn window, in days.
    pub churn_days: i64,
    /// SQL over the raw `plan` column, 1 for a paid plan
    /// ([`FeatureMap::plan_paying_sql`]); none without a paid plan in the
    /// map's `plans:`, and payers are then read from revenue (#714).
    pub plan_paid: Option<String>,
}

/// The lifecycle over `span` at `now` (the board's own window).
pub(crate) async fn compute(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    span: Span,
    now: DateTime<Utc>,
    r: &Reads<'_>,
    by: By,
) -> Result<Lifecycle> {
    let rows = r.people.rows_in(f, span)?;
    let w = f.clause_span(span, now)?;
    let src = r.src;
    let start = before(now, span.start);
    let until = if span.end > 0 {
        format!(" AND s.signup < {}", before(now, span.end))
    } else {
        String::new()
    };
    // Retention is judged where the window ends: now, or, for whole days,
    // the start of today (D-373). A window in the past has none.
    let judged = span.end == 0 || matches!(f.window, crate::Window::Whole { .. });
    let churn_cut = before(now, span.end + r.churn_days * 86_400);
    let week = before(now, span.end + 7 * 86_400);
    // Each person's group: from the people rows, or from the events for
    // what they do not hold (the plan, the landing channel).
    let (in_rows, keyed, key) = match by {
        By::None => ("", String::new(), "''"),
        By::Role => (
            ", first_value(role ORDER BY first_ts) AS g",
            String::new(),
            "coalesce(x.g, '(none)')",
        ),
        By::Release => (
            ", first_value(release ORDER BY first_ts) AS g",
            String::new(),
            "coalesce(x.g, '(none)')",
        ),
        By::Plan => (
            "",
            format!(
                ", k AS (SELECT distinct_id, last_value(plan ORDER BY timestamp) AS g FROM {src} \
                 WHERE {w} AND plan IS NOT NULL GROUP BY distinct_id)"
            ),
            "coalesce(k.g, '(none)')",
        ),
        By::Channel => (
            "",
            format!(
                ", k AS (SELECT distinct_id, first_value(acq_channel ORDER BY timestamp) AS g FROM {src} \
                 WHERE {w} AND event = '$pageview' AND acq_channel IS NOT NULL GROUP BY distinct_id)"
            ),
            "coalesce(k.g, '(none)')",
        ),
    };
    let join_k = if keyed.is_empty() {
        ""
    } else {
        " LEFT JOIN k ON k.distinct_id = x.distinct_id"
    };
    // A payer: whose plan at their last event of the window resolves to
    // a paid plan of the map (#714); without `plans:`, who has revenue on
    // a success event in the window.
    let payers = if let Some(paid) = &r.plan_paid {
        format!(
            "SELECT distinct_id FROM (SELECT distinct_id, last_value(plan ORDER BY timestamp) AS plan \
             FROM {src} WHERE {w} AND plan IS NOT NULL GROUP BY distinct_id) cur WHERE ({paid}) = 1"
        )
    } else if r.success_list.is_empty() {
        "SELECT CAST(NULL AS VARCHAR) AS distinct_id WHERE false".to_owned()
    } else {
        format!(
            "SELECT DISTINCT distinct_id FROM {src} WHERE {w} AND {success} AND {amount} IS NOT NULL",
            success = r.success_list,
            amount = crate::revenue::AMOUNT,
        )
    };
    // The people who signed up in the window (`fresh`), and in the same read
    // the existing base (#1006, D-159): those who signed up before it and have
    // an event in it, with the cohort's 7-day and churn rules. The latter only
    // for a window that ends now, like retention.
    let whom = if judged {
        format!("s.signup IS NOT NULL{until}")
    } else {
        format!("s.signup >= {start}{until}")
    };
    let accounts_sql = format!(
        "WITH x AS (SELECT distinct_id, max(last_ts) AS last_ts, sum(successes) AS successes{in_rows} \
         FROM {rows} WHERE {FOLLOWED} GROUP BY distinct_id){keyed}, \
         s AS (SELECT person, COALESCE(signed_up, first_seen) AS signup FROM persons), \
         l AS (SELECT a.person, count(DISTINCT r.date) AS days \
               FROM (SELECT DISTINCT distinct_id, date FROM raw_events \
               WHERE {w} AND distinct_id IN (SELECT anon FROM person_aliases)) r \
               JOIN person_aliases a ON a.anon = r.distinct_id GROUP BY a.person), \
         pay AS ({payers}), \
         inv AS (SELECT DISTINCT distinct_id FROM {src} WHERE {w} AND event = '{ACCEPTED}') \
         SELECT {key} AS g, s.signup >= {start} AS fresh, count(*) AS accounts, \
         sum(CASE WHEN inv.distinct_id IS NOT NULL THEN 1 ELSE 0 END) AS invited, \
         sum(CASE WHEN x.successes > 0 THEN 1 ELSE 0 END) AS activated, \
         sum(CASE WHEN pay.distinct_id IS NOT NULL THEN 1 ELSE 0 END) AS paid, \
         sum(CASE WHEN l.person IS NOT NULL THEN 1 ELSE 0 END) AS linked, \
         sum(coalesce(l.days, 0)) AS linked_days, \
         sum(CASE WHEN s.signup < {churn_cut} THEN 1 ELSE 0 END) AS judged, \
         sum(CASE WHEN s.signup < {churn_cut} AND x.last_ts >= {week} THEN 1 ELSE 0 END) AS retained, \
         sum(CASE WHEN s.signup < {churn_cut} AND x.last_ts < {churn_cut} THEN 1 ELSE 0 END) AS churned, \
         sum(CASE WHEN x.last_ts >= {week} THEN 1 ELSE 0 END) AS week, \
         sum(CASE WHEN x.last_ts < {churn_cut} THEN 1 ELSE 0 END) AS gone \
         FROM x JOIN s ON s.person = x.distinct_id{join_k} \
         LEFT JOIN pay ON pay.distinct_id = x.distinct_id LEFT JOIN l ON l.person = x.distinct_id \
         LEFT JOIN inv ON inv.distinct_id = x.distinct_id \
         WHERE {whom} GROUP BY 1, 2"
    );
    // Visitors never linked to a user (the `events` view gives a linked
    // anonymous id its user); the server's daily cookieless ids start
    // with `ck_` (#273). With anonymous users, a visitor counts once a day,
    // and not on the day they signed in (D-341), as in the Visitors block.
    let daily = q.daily(project).await?;
    let (never, ids) = if daily.on() {
        (
            format!(
                "SELECT * FROM (SELECT max(distinct_id) AS distinct_id, \
                 max(CASE WHEN {USER} THEN 1 ELSE 0 END) AS signed_in{in_rows} \
                 FROM {rows} WHERE {NOT_SERVER} GROUP BY on_day(distinct_id, day)) AS d \
                 WHERE signed_in = 0"
            ),
            "count(DISTINCT x.distinct_id)",
        )
    } else {
        (
            format!(
                "SELECT distinct_id{in_rows} FROM {rows} WHERE NOT ({USER}) AND {NOT_SERVER} \
                 GROUP BY distinct_id"
            ),
            "count(*)",
        )
    };
    let visitors_sql = format!(
        "WITH x AS ({never}){keyed} \
         SELECT {key} AS g, count(*) AS visitors, {ids} AS ids, \
         sum(CASE WHEN starts_with(x.distinct_id, 'ck_') THEN 1 ELSE 0 END) AS cookieless \
         FROM x{join_k} GROUP BY 1"
    );
    let paid_sql = if r.success_list.is_empty() && r.plan_paid.is_none() {
        None
    } else {
        Some(format!("SELECT count(*) AS n FROM ({payers}) AS p"))
    };
    let paid_any = async {
        match &paid_sql {
            Some(sql) => Ok::<_, crate::EngineError>(
                q.sql(project, sql)
                    .await?
                    .rows
                    .first()
                    .map_or(0, |r| int(r, "n")),
            ),
            None => Ok(0),
        }
    };
    let (accounts, visitors) =
        futures::join!(q.sql(project, &accounts_sql), q.sql(project, &visitors_sql),);
    let mut groups: std::collections::BTreeMap<String, Counts> = Default::default();
    for row in &accounts?.rows {
        let c = groups
            .entry(text(row, "g").unwrap_or_default())
            .or_default();
        if row.get("fresh") != Some(&serde_json::Value::Bool(true)) {
            c.existing += int(row, "accounts");
            c.existing_retained += int(row, "week");
            c.existing_churned += int(row, "gone");
            continue;
        }
        c.accounts += int(row, "accounts");
        c.invited += int(row, "invited");
        c.activated += int(row, "activated");
        c.paid += int(row, "paid");
        c.linked += int(row, "linked");
        c.linked_days += int(row, "linked_days");
        c.judged += int(row, "judged");
        c.retained += int(row, "retained");
        c.churned += int(row, "churned");
    }
    for row in &visitors?.rows {
        let c = groups
            .entry(text(row, "g").unwrap_or_default())
            .or_default();
        c.visitors += int(row, "visitors");
        c.ids += int(row, "ids");
        c.cookieless += int(row, "cookieless");
    }
    let mut total = Counts::default();
    for c in groups.values() {
        total.add(c);
    }
    // One payer among the new accounts is enough to know.
    let paid = total.paid > 0 || paid_any.await? > 0;
    let present = Present {
        visitors: total.visitors + total.linked > 0,
        // Most never-linked visitors carry the server's daily ids.
        cookieless: total.cookieless * 2 > total.ids,
        invited: total.invited > 0,
        activated: !r.success_list.is_empty(),
        paid,
        retention: judged,
        daily,
        span,
    };
    // Say why the cohort is empty (#1006): the existing users are not in
    // it, and a funnel of zeros must not read as nobody.
    let note = if total.accounts == 0 && total.existing > 0 {
        let n = total.existing;
        Some(format!(
            "no signup in this window; {n} existing user{} active",
            if n == 1 { "" } else { "s" }
        ))
    } else if total.accounts == 0 && !present.visitors {
        Some("no account created and no anonymous visitor in this window".to_owned())
    } else {
        None
    };
    let mut lines: Vec<LifecycleLine> = if by == By::None {
        Vec::new()
    } else {
        groups
            .iter()
            .map(|(v, c)| line(v.clone(), c, present))
            .collect()
    };
    let size = |l: &LifecycleLine| {
        let stages = l.stages.iter().map(|s| s.people).max().unwrap_or(0);
        stages.max(l.existing.as_ref().map_or(0, |e| e.active))
    };
    lines.sort_by(|a, b| size(b).cmp(&size(a)).then(a.value.cmp(&b.value)));
    lines.truncate(50);
    Ok(Lifecycle {
        days: (span.start - span.end + 86_399) / 86_400,
        churn_days: r.churn_days,
        total: line(String::new(), &total, present),
        by: by.name(),
        groups: lines,
        note,
    })
}

/// The lifecycle of `project` for the filters `f` (its window: the
/// release window or a range when asked, else the last 30 days), split
/// `by` a channel, role, plan or release.
///
/// # Errors
/// A failed query or an invalid filter.
pub async fn lifecycle(
    q: &QueryEngine,
    project: &str,
    map: Option<(&FeatureMap, i64)>,
    f: &Filters,
    by: By,
) -> Result<Lifecycle> {
    let q = &q.with_params(&f.params()?);
    let now = crate::period::clock();
    let win = crate::board_window::resolve(q, project, f, now).await?;
    let span = win.as_ref().map_or(Span::days(30), |w| w.current);
    let back = (span.start / 86_400 + 2).max(90);
    let m = map.map(|(m, _)| m);
    let src = source(m);
    let rolled = crate::board_people::rolled_days_back(
        q,
        project,
        "person_day",
        map.map(|(_, v)| v),
        now,
        back,
    )
    .await?;
    let successes: Vec<&str> = m
        .map(|m| {
            m.features
                .iter()
                .filter_map(|x| x.success.as_deref())
                .collect()
        })
        .unwrap_or_default();
    let (success_list, task) = if successes.is_empty() {
        (String::new(), "feature IS NOT NULL".to_owned())
    } else {
        let test = among("event", successes)?;
        (test.clone(), test)
    };
    let people = People {
        src: &src,
        role: m.map_or_else(|| "role".to_owned(), |m| lookups(m).0),
        task: &task,
        rolled,
        now,
    };
    let reads = Reads {
        src: &src,
        people: &people,
        success_list: &success_list,
        churn_days: m.map_or(14, |m| i64::from(m.churn_days())),
        plan_paid: m.and_then(FeatureMap::plan_paying_sql),
    };
    compute(q, project, f, span, now, &reads, by).await
}
