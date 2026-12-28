//! The five tiles of a feature's health (#1062, D-169): who uses it,
//! the sessions with an error on its pages, how many recorded sessions
//! struggled, the speed of its pages and its feedback. Their tones follow
//! the feature's targets where it has them (#1078, D-173). A sixth, how
//! people feel on its pages, shows when they asked (#1120): it never
//! counts in the verdict (#1084, question 6).

use super::targets::Bar;
use super::{
    DAYS, FRICTION_DAYS, MIN_RATINGS, MIN_SESSIONS, Measures, PageHealth, Signal, Unread, Verdict,
    painful_group, pct, pct1,
};
use crate::frictions;
use crate::mood_score::{MoodScore, Move};

/// The five tiles, judged against `bar`.
pub(super) fn signals(
    m: &Measures,
    verdict: Verdict,
    slow_page: Option<&PageHealth>,
    bar: &Bar,
) -> Vec<Signal> {
    let u = &m.use_;
    let judged = !matches!(verdict, Verdict::NotEnoughData | Verdict::Unused);
    let tile = |label, value: String, change: String, detail: String, tone, counts| Signal {
        label,
        value,
        change,
        detail,
        tone,
        counts,
    };
    let unread = |label: &'static str| {
        tile(
            label,
            "—".to_owned(),
            "Unavailable".to_owned(),
            "Could not be read right now".to_owned(),
            "muted",
            false,
        )
    };

    // Used by: share of active users, and how it moved in points.
    let share = (u.active > 0).then_some(u.users as f64 / u.active as f64);
    let prev = (u.prev_active > 0).then_some(u.prev_users as f64 / u.prev_active as f64);
    let (change, tone) = match (share, prev) {
        (Some(s), Some(p)) => {
            let d = ((s - p) * 100.0).round();
            if d >= 1.0 {
                (format!("↑ {d:.0} pts"), "good")
            } else if d <= -1.0 {
                (
                    format!("↓ {:.0} pts", -d),
                    if d <= -5.0 && !m.retiring {
                        "warn"
                    } else {
                        "muted"
                    },
                )
            } else {
                ("= same".to_owned(), "muted")
            }
        }
        (Some(_), None) => ("new".to_owned(), "muted"),
        _ => (String::new(), "muted"),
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
            tone,
            true,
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
            false,
        ),
        Some(s) => {
            let change = e.prev_share().map_or_else(String::new, |p| {
                if (s - p).abs() < 0.005 {
                    "= same".to_owned()
                } else {
                    format!("{} from {}", if s > p { "↑" } else { "↓" }, pct1(p))
                }
            });
            let tone = if e.sessions < MIN_SESSIONS {
                "muted"
            } else if bar.errors_painful(s) {
                "bad"
            } else if e.with_errors == 0 {
                "good"
            } else {
                "muted"
            };
            tile(
                "Sessions with errors",
                pct1(s),
                change,
                format!(
                    "{} of {} sessions",
                    e.with_errors.min(e.sessions),
                    e.sessions
                ),
                tone,
                e.sessions >= MIN_SESSIONS,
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
            false,
        ),
        Some(s) if s.seen == 0 => tile(
            "Struggle",
            "—".to_owned(),
            "Not recorded".to_owned(),
            format!("No recorded session, last {FRICTION_DAYS} days"),
            "muted",
            false,
        ),
        Some(s) => {
            let (t, b) = (s.touched as f64, s.touched_before as f64);
            let trend = if s.touched == 0 {
                String::new()
            } else if s.touched_before == 0 {
                ", new".to_owned()
            } else if t / b >= 2.0 {
                format!(", ↑ {:.0}×", t / b)
            } else if t / b >= 1.2 {
                ", ↑".to_owned()
            } else if t / b <= 0.8 {
                ", ↓".to_owned()
            } else {
                ", = same".to_owned()
            };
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
            let tone = if painful_group(&s.groups).is_some() {
                "warn"
            } else if s.touched == 0 {
                "good"
            } else {
                "muted"
            };
            tile(
                "Struggle",
                s.touched.to_string(),
                format!(
                    "{}{trend}",
                    if s.touched == 1 {
                        "session"
                    } else {
                        "sessions"
                    }
                ),
                if kinds.is_empty() {
                    format!("of {} recorded sessions", s.seen)
                } else {
                    kinds.join(", ")
                },
                tone,
                true,
            )
        }
    };

    // Speed: main content shown, p75 over its pages; the slow page's cause.
    let speed = match m.speed {
        _ if lost(Unread::Speed) => unread("Speed"),
        Some((v, n)) if n >= crate::insights::MIN_GROUP => {
            let r = crate::vitals::rating("LCP", v);
            // Against its target (#1078): any page above it misses, and
            // without a page measured enough it is not checked.
            let checked = m
                .pages
                .iter()
                .any(|p| p.p75.is_some() && p.samples >= crate::insights::MIN_GROUP);
            let (word, tone) = match (bar.lcp_ms, r) {
                (Some(_), _) if slow_page.is_some() => ("Over target", "bad"),
                (Some(_), _) if checked => ("On target", "good"),
                (Some(_), _) => ("Not checked", "muted"),
                (None, "good") => ("Good", "good"),
                (None, "poor") => ("Poor", "bad"),
                _ => ("Needs work", "warn"),
            };
            let slow = slow_page.or_else(|| {
                m.pages
                    .iter()
                    .find(|p| p.rating == "needs-improvement" && p.cause.is_some())
            });
            let detail = slow
                .and_then(|p| p.cause.as_ref())
                .filter(|_| r != "good" || slow_page.is_some())
                .map_or_else(
                    || "Main content shown, p75".to_owned(),
                    |c| c.short.to_owned(),
                );
            tile(
                "Speed",
                crate::vitals::show("LCP", v),
                word.to_owned(),
                detail,
                tone,
                true,
            )
        }
        Some((_, n)) => tile(
            "Speed",
            "—".to_owned(),
            "Too few".to_owned(),
            format!("{n} measurements on its pages"),
            "muted",
            false,
        ),
        None => tile(
            "Speed",
            "—".to_owned(),
            "Not measured".to_owned(),
            "No page speed on its pages".to_owned(),
            "muted",
            false,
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
            false,
        ),
        Some(s) if s.total == 0 => tile(
            "Feedback",
            "—".to_owned(),
            "No answer yet".to_owned(),
            format!("Last {DAYS} days"),
            "muted",
            false,
        ),
        Some(s) => {
            let tone = match s.mean {
                Some(x) if s.rated >= MIN_RATINGS && bar.rating_painful(x) => "bad",
                Some(x) if s.rated >= MIN_RATINGS && x >= 4.0 => "good",
                _ => "muted",
            };
            tile(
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
                tone,
                s.rated >= MIN_RATINGS,
            )
        }
    };
    let mut out = vec![adoption, errors, struggle, speed, feedback];
    if let Some(s) = &m.mood {
        out.push(mood(s));
    }
    if let Some(x) = &m.ai {
        out.push(ai(x));
    }
    if !judged {
        for s in &mut out {
            s.counts = false;
        }
    }
    out
}

/// What becomes of its AI answers (#1101): the share accepted as they were,
/// with its range. A number, never a judgement: no tone, and it never
/// counts.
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
        counts: false,
    }
}

/// How people feel on its pages (#1120): the net score with its range and
/// how it moved, or what it still needs. Its tone reads the range, never
/// the score alone: below zero or above it beyond chance. It never counts.
fn mood(s: &MoodScore) -> Signal {
    let show = crate::mood_score::show;
    let (value, change, detail, tone) = match s.net {
        Some(n) => {
            let change = match (s.moved, s.before) {
                (Some(Move::Better), Some(b)) => format!("↑ from {}", show(b.score)),
                (Some(Move::Worse), Some(b)) => format!("↓ from {}", show(b.score)),
                (Some(Move::Same), _) => "= same".to_owned(),
                _ => "net".to_owned(),
            };
            let tone = if n.high < 0.0 {
                "warn"
            } else if n.low > 0.0 {
                "good"
            } else {
                "muted"
            };
            (
                show(n.score),
                change,
                format!(
                    "Range {} to {}, {} answers",
                    show(n.low),
                    show(n.high),
                    s.answers
                ),
                tone,
            )
        }
        None if s.answers == 0 => (
            "—".to_owned(),
            "No answer".to_owned(),
            match s.shown {
                0 => format!("Last {DAYS} days"),
                1 => format!("Asked once, last {DAYS} days"),
                n => format!("Asked {n} times, last {DAYS} days"),
            },
            "muted",
        ),
        None => (
            "—".to_owned(),
            "Not enough answers".to_owned(),
            format!("{} of the {} needed, last {DAYS} days", s.answers, s.needed),
            "muted",
        ),
    };
    Signal {
        label: "How people feel",
        value,
        change,
        detail,
        tone,
        counts: false,
    }
}
