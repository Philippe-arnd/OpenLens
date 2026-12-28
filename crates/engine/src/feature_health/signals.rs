//! The tiles of a feature's health (#1062, D-215): who uses it, the
//! sessions with an error on its pages, how many recorded sessions
//! struggled, the speed of its pages, its feedback and, when they asked,
//! how people feel on its pages (#1120). A tile is coloured only by a
//! target of the map, met or missed (#1078), or by the public Web Vitals
//! ratings: OpenLens does not judge the other numbers.

use super::targets::{self, TargetCheck};
use super::{DAYS, FRICTION_DAYS, Measures, Signal, Unread, pct, pct1};
use crate::frictions;
use crate::mood_score::MoodScore;

/// The tone of the target on `measure` among `checks`: met, missed, or
/// none of them.
fn against(checks: &[TargetCheck], measure: &str) -> Option<&'static str> {
    let c = checks.iter().find(|c| c.measure == measure)?;
    Some(match c.state {
        targets::MET => "good",
        targets::MISSED => "bad",
        _ => "muted",
    })
}

/// The tiles of `m`, with how it does against its targets.
pub(super) fn signals(m: &Measures, checks: &[TargetCheck]) -> Vec<Signal> {
    let u = &m.use_;
    let tile = |label, value: String, change: String, detail: String, tone| Signal {
        label,
        value,
        change,
        detail,
        tone,
    };
    let unread = |label: &'static str| {
        tile(
            label,
            "—".to_owned(),
            "Unavailable".to_owned(),
            "Could not be read right now".to_owned(),
            "muted",
        )
    };

    // Used by: share of active users, and how it moved in points.
    let share = (u.active > 0).then_some(u.users as f64 / u.active as f64);
    let prev = (u.prev_active > 0).then_some(u.prev_users as f64 / u.prev_active as f64);
    let change = match (share, prev) {
        (Some(s), Some(p)) => {
            let d = ((s - p) * 100.0).round();
            if d >= 1.0 {
                format!("↑ {d:.0} pts")
            } else if d <= -1.0 {
                format!("↓ {:.0} pts", -d)
            } else {
                "= same".to_owned()
            }
        }
        (Some(_), None) => "new".to_owned(),
        _ => String::new(),
    };
    let lost = |x: Unread| m.unread.contains(&x);
    let adoption = if lost(Unread::Adoption) {
        unread("Used by")
    } else {
        tile(
            "Used by",
            share.map_or_else(|| "—".to_owned(), pct),
            change,
            format!("{} of {} active users", u.users, u.active),
            "muted",
        )
    };

    // Sessions with errors on its pages.
    let e = &m.errors;
    let errors = match e.share() {
        _ if lost(Unread::Errors) => unread("Sessions with errors"),
        None => tile(
            "Sessions with errors",
            "—".to_owned(),
            "No session".to_owned(),
            format!("Last {DAYS} days"),
            "muted",
        ),
        Some(s) => {
            let change = e.prev_share().map_or_else(String::new, |p| {
                if (s - p).abs() < 0.005 {
                    "= same".to_owned()
                } else {
                    format!("{} from {}", if s > p { "↑" } else { "↓" }, pct1(p))
                }
            });
            tile(
                "Sessions with errors",
                pct1(s),
                change,
                format!(
                    "{} of {} sessions",
                    e.with_errors.min(e.sessions),
                    e.sessions
                ),
                against(checks, "error_free_sessions").unwrap_or("muted"),
            )
        }
    };

    // Struggle: recorded sessions with a friction.
    let struggle = match &m.struggle {
        None => tile(
            "Struggle",
            "—".to_owned(),
            "Unavailable".to_owned(),
            "Recordings could not be read".to_owned(),
            "muted",
        ),
        Some(s) if s.seen == 0 => tile(
            "Struggle",
            "—".to_owned(),
            "Not recorded".to_owned(),
            format!("No recorded session, last {FRICTION_DAYS} days"),
            "muted",
        ),
        Some(s) => {
            let kinds: Vec<String> = s
                .kinds
                .iter()
                .take(2)
                .enumerate()
                .map(|(i, (k, _))| {
                    let w = frictions::word(*k);
                    if i == 0 {
                        w.to_owned()
                    } else {
                        w.to_lowercase()
                    }
                })
                .collect();
            tile(
                "Struggle",
                s.touched.to_string(),
                format!(
                    "{}, {} before",
                    if s.touched == 1 {
                        "session"
                    } else {
                        "sessions"
                    },
                    s.touched_before
                ),
                if kinds.is_empty() {
                    format!("Of {} recorded sessions", s.seen)
                } else {
                    format!("Of {} recorded: {}", s.seen, kinds.join(", "))
                },
                "muted",
            )
        }
    };

    // Speed: main content shown, p75 over its pages, with the cause of the
    // slow page: the one over its target, else the first with a cause.
    let speed = match m.speed {
        _ if lost(Unread::Speed) => unread("Speed"),
        Some((v, n)) => {
            let target = checks.iter().find(|c| c.measure == "lcp_p75_ms");
            let (word, tone) = match (target.map(|c| c.state), crate::vitals::rating("LCP", v)) {
                (Some(targets::MISSED), _) => ("Over target", "bad"),
                (Some(targets::MET), _) => ("On target", "good"),
                (Some(_), _) => ("Not checked", "muted"),
                (None, "good") => ("Good", "good"),
                (None, "poor") => ("Poor", "bad"),
                _ => ("Needs work", "warn"),
            };
            let over = target
                .filter(|c| c.state == targets::MISSED)
                .and_then(|c| c.page.as_deref());
            let cause = m
                .pages
                .iter()
                .find(|p| over.is_none_or(|x| x == p.path) && p.cause.is_some())
                .and_then(|p| p.cause.as_ref());
            tile(
                "Speed",
                crate::vitals::show("LCP", v),
                word.to_owned(),
                format!(
                    "{}, {n} measured",
                    cause.map_or("Main content shown, p75", |c| c.short)
                ),
                tone,
            )
        }
        None => tile(
            "Speed",
            "—".to_owned(),
            "Not measured".to_owned(),
            "No page speed on its pages".to_owned(),
            "muted",
        ),
    };

    // Feedback: mean rating and answers; the latest words for admins.
    let feedback = match &m.said {
        None => tile(
            "Feedback",
            "—".to_owned(),
            "Unavailable".to_owned(),
            String::new(),
            "muted",
        ),
        Some(s) if s.total == 0 => tile(
            "Feedback",
            "—".to_owned(),
            "No answer yet".to_owned(),
            format!("Last {DAYS} days"),
            "muted",
        ),
        Some(s) => tile(
            "Feedback",
            s.mean
                .map_or_else(|| "—".to_owned(), |x| format!("{x:.1} / 5")),
            format!(
                "{} {}",
                s.total,
                if s.total == 1 { "answer" } else { "answers" }
            ),
            s.latest
                .as_deref()
                .map_or_else(|| format!("Last {DAYS} days"), |t| format!("“{t}”")),
            against(checks, "rating").unwrap_or("muted"),
        ),
    };
    let mut out = vec![adoption, errors, struggle, speed, feedback];
    if let Some(s) = &m.mood {
        out.push(mood(s));
    }
    if let Some(x) = &m.ai {
        out.push(ai(x));
    }
    out
}

/// What becomes of its AI answers (#1101): the share accepted as they were,
/// with its range. A number, never a judgement: no tone.
fn ai(x: &crate::ai_outcomes::AiFeature) -> Signal {
    let r = &x.rates;
    let pct = |v: Option<f64>| v.map_or_else(|| "—".to_owned(), |v| format!("{:.0}%", v * 100.0));
    Signal {
        label: "AI answers",
        value: pct(r.accepted.share),
        change: "accepted".to_owned(),
        detail: match (r.accepted.low, r.accepted.high) {
            (Some(low), Some(high)) => format!(
                "Range {} to {}, {} answers",
                pct(Some(low)),
                pct(Some(high)),
                r.answers
            ),
            _ => format!("{} shown, no outcome yet", r.only_shown),
        },
        tone: "muted",
    }
}

/// How people feel on its pages (#1120): the net score with its range and
/// how it moved, with the range of the difference.
fn mood(s: &MoodScore) -> Signal {
    let show = crate::mood_score::show;
    let (value, change, detail) = match s.net {
        Some(n) => (
            show(n.score),
            s.change.map_or_else(
                || "net".to_owned(),
                |d| format!("{} ({} to {})", show(d.score), show(d.low), show(d.high)),
            ),
            format!(
                "Range {} to {}, {} {}",
                show(n.low),
                show(n.high),
                s.answers,
                if s.answers == 1 { "answer" } else { "answers" }
            ),
        ),
        None => (
            "—".to_owned(),
            "No answer".to_owned(),
            match s.shown {
                0 => format!("Last {DAYS} days"),
                1 => format!("Asked once, last {DAYS} days"),
                n => format!("Asked {n} times, last {DAYS} days"),
            },
        ),
    };
    Signal {
        label: "How people feel",
        value,
        change,
        detail,
        tone: "muted",
    }
}
