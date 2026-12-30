//! What a person's page says of their story (#1063, #1405): their latest
//! session with its moments, and the facts that are not of the last days.
//! The engine decides (`explore.person`'s story); this only words it.

use openlens_engine::person_story::{Friction, LatestSession, Standing, Story};
use openlens_engine::session_digest::Kind;

use super::*;
use crate::list_cells::count_of;

/// The most frictions listed in the latest session; the rest are in its
/// replay.
const SHOWN: usize = 6;

/// `ts` (UTC) as a short day in `tz`: `3 Nov`, with the year when it is
/// not this one.
pub(crate) fn short_day(ts: &str, tz: &str) -> String {
    let local = local_time(ts, tz, false);
    let now = local_time(
        &chrono::Utc::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        tz,
        false,
    );
    match chrono::NaiveDateTime::parse_from_str(&local, "%Y-%m-%d %H:%M") {
        Ok(d) if local.get(..4) == now.get(..4) => d.format("%-d %b").to_string(),
        Ok(d) => d.format("%-d %b %Y").to_string(),
        Err(_) => local,
    }
}

/// `ts` (UTC) as `HH:MM` in `tz`.
fn clock(ts: &str, tz: &str) -> String {
    let local = local_time(ts, tz, false);
    local.get(11..16).unwrap_or(&local).to_owned()
}

/// A UTC timestamp as the engine writes it: `2026-12-22T10:00:00.5+00:00`
/// (DataFusion's VARCHAR of a UTC timestamp), with `Z`, or naive.
fn parse_utc(ts: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    let t = ts.trim().replacen(' ', "T", 1);
    if let Ok(d) = chrono::DateTime::parse_from_rfc3339(&t) {
        return Some(d.with_timezone(&chrono::Utc));
    }
    let t = t.trim_end_matches('Z');
    chrono::NaiveDateTime::parse_from_str(t, "%Y-%m-%dT%H:%M:%S%.f")
        .ok()
        .map(|n| n.and_utc())
}

/// How long before `now` `ts` (UTC) was: `now`, `12 min`, `2 h`, `3 d`.
fn ago(ts: &str, now: chrono::DateTime<chrono::Utc>) -> String {
    let Some(t) = parse_utc(ts) else {
        return "—".to_owned();
    };
    let mins = (now - t).num_minutes().max(0);
    match mins {
        0 => "now".to_owned(),
        1..=59 => format!("{mins} min"),
        60..=1439 => format!("{} h", mins / 60),
        _ => format!("{} d", mins / 1440),
    }
}

/// A first-touch channel in words.
pub(crate) fn channel(c: &str) -> &str {
    match c {
        "search" => "Search",
        "social" => "Social",
        "referral" => "A link on another site",
        "email" => "Email",
        "paid" => "Paid ads",
        "ai" => "An AI assistant",
        "internal" => "Their own site",
        "direct" => "Direct",
        other => other,
    }
}

/// "Plan: Team (was Free until 2 Dec)" from the plan history (oldest
/// first), else the plan last sent.
fn plan_line(plans: &[(String, String)], now: Option<&str>, tz: &str) -> String {
    match plans {
        [.., (was, _), (cur, since)] => {
            format!("Plan: {cur} (was {was} until {})", short_day(since, tz))
        }
        [(cur, _)] => format!("Plan: {cur}"),
        [] => now.map_or_else(|| "Plan: none sent".to_owned(), |p| format!("Plan: {p}")),
    }
}

/// One friction of the latest session, in words, and whether it is a
/// failure (an error or a failed request) rather than a struggle.
fn friction_words(f: &Friction) -> (Markup, bool) {
    let page = f.page.as_deref().unwrap_or("a page");
    let what = f
        .element
        .as_deref()
        .or(f.feature.as_deref())
        .unwrap_or("an element");
    match f.kind {
        Kind::DeadClick => (
            html! { "Dead click on " (what) " on " code { (page) } },
            false,
        ),
        Kind::Rage => (
            html! { "Rage clicks on " (what) " on " code { (page) } },
            false,
        ),
        Kind::UTurn => (html! { "Turned back from " code { (page) } }, false),
        Kind::Correction => (html! { "Corrected " (what) " on " code { (page) } }, false),
        Kind::Idle => (html! { "Paused before acting on " code { (page) } }, false),
        Kind::Error => (html! { "Error on " code { (page) } }, true),
        Kind::FailedRequest => (html! { "Request failed on " code { (page) } }, true),
        Kind::SearchNoResult => (html! { "Search with no result on " code { (page) } }, false),
        Kind::Help => (html! { "Asked for help on " code { (page) } }, false),
        _ => (html! { "Struggle on " code { (page) } }, false),
    }
}

/// The latest session: when, how long, its first page, its frictions and
/// its end, then the player.
pub(crate) fn latest_card(pid: &str, l: &LatestSession, tz: &str) -> Markup {
    let (start, end) = (
        local_time(&l.started, tz, false),
        local_time(&l.ended, tz, false),
    );
    let today = local_time(
        &chrono::Utc::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        tz,
        false,
    );
    let day = if start.get(..10) == today.get(..10) {
        "Today".to_owned()
    } else {
        short_day(&l.started, tz)
    };
    let mins = (l.secs + 30) / 60;
    html! {
        div.person-session {
            div.person-when {
                span { (day) ", " (start.get(11..16).unwrap_or("")) " to " (end.get(11..16).unwrap_or("")) }
                span.muted { @if mins > 0 { (mins) " min" } @else { (l.secs) " s" } }
            }
            ol.person-moments {
                @if let Some(p) = &l.first_page {
                    li { span.dot {} span { "Opened " code { (p) } } span.muted.num { (clock(&l.started, tz)) } }
                }
                @match &l.frictions {
                    Some(list) => {
                        @for f in list.iter().take(SHOWN) {
                            @let (words, bad) = friction_words(f);
                            li.is-bad[bad].is-warn[!bad] {
                                span.dot {} span { (words) } span.muted.num { (clock(&f.at, tz)) }
                            }
                        }
                        @if l.friction_count > SHOWN {
                            li { span.dot {} span.muted { (l.friction_count - SHOWN) " more in the replay" } }
                        }
                    },
                    None => { li { span.dot {} span.muted { "Its recording could not be read: struggles unknown." } } }
                }
                li { span.dot {} span { "Left the site" } span.muted.num { (clock(&l.ended, tz)) } }
            }
            a.btn href={ "/p/" (pid) "/replays/" (url_enc(&l.session)) } { (icon("play")) "Watch this session" }
        }
    }
}

/// What is known of a person beside their last days: that they left and
/// why, plan, stage, account, and their 90 days.
pub(crate) fn more_facts(
    story: Option<&Story>,
    plans: &[(String, String)],
    plan_now: Option<&str>,
    tz: &str,
) -> Markup {
    let Some(s) = story else {
        return html! { p.empty-line { "Their story could not be read: try again in a moment." } };
    };
    let left = s.standing == Some(Standing::Churned);
    let seen = s
        .last_seen
        .as_deref()
        .map(|t| match ago(t, chrono::Utc::now()).as_str() {
            "now" => "just now".to_owned(),
            "—" => "not known".to_owned(),
            time => format!("{time} ago"),
        });
    html! {
        @if left {
            p.person-left { strong { "Left." } @for w in &s.why { " " (w) } }
        }
        p.person-meta {
            span { (plan_line(plans, plan_now, tz)) }
            span { "Stage: " (s.stage_label) }
            // How active they are, in days: read, never judged (#1147).
            @if s.recent_days > 0 || s.before_days > 0 {
                span { "Active on " (s.recent_days) " of the last " (s.churn_days) " days, " (s.before_days) " of the " (s.churn_days) " before" }
            }
            @if let Some(a) = &s.account { span { "Account: " (a.account) ", " (a.active) " of " (a.users) " users active" } }
            span { "In 90 days: " (count_of(s.sessions, "session", "sessions")) ", " (count_of(s.errors, "error", "errors")) }
            @if let Some(t) = seen { span { "Last seen " (t) } }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use openlens_engine::person_story::{AccountNote, FeatureUse, FirstTouch, Stage};

    use super::*;

    fn friction(kind: Kind, page: &str) -> Friction {
        Friction {
            kind,
            at: "2026-12-20 14:02:00".into(),
            ms: 1,
            page: Some(page.into()),
            element: None,
            feature: None,
        }
    }

    fn story(standing: Standing, frictions: usize) -> Story {
        Story {
            standing: Some(standing),
            why: if standing == Standing::Churned {
                vec!["Nothing for 20 days, past the 14-day churn window.".into()]
            } else {
                Vec::new()
            },
            idle_days: Some(9),
            churn_days: 14,
            recent_days: 2,
            before_days: 10,
            stage: Stage::Activated,
            stage_label: "active, not yet paying".into(),
            first_touch: Some(FirstTouch {
                channel: "search".into(),
                host: Some("www.google.com".into()),
                source: None,
            }),
            account: Some(AccountNote {
                account: "Acme".into(),
                users: 5,
                active: 2,
                change: -0.4,
                idle_days: Some(1),
            }),
            sessions: 24,
            errors: 3,
            last_seen: Some("2026-12-20 14:04:00".into()),
            latest: Some(LatestSession {
                session: "s1".into(),
                started: "2026-12-20 13:58:00".into(),
                ended: "2026-12-20 14:04:00".into(),
                secs: 360,
                first_page: Some("/products".into()),
                frictions: Some(
                    (0..frictions)
                        .map(|i| {
                            friction(
                                if i == 0 { Kind::Error } else { Kind::DeadClick },
                                "/checkout",
                            )
                        })
                        .collect(),
                ),
                friction_count: frictions,
            }),
            features: vec![FeatureUse {
                key: "search".into(),
                name: "Search".into(),
                uses: 31,
            }],
        }
    }

    fn render(s: Option<&Story>) -> String {
        let plans = vec![
            ("Free".to_owned(), "2026-11-03 10:00:00".to_owned()),
            ("Team".to_owned(), "2026-12-02 10:00:00".to_owned()),
        ];
        more_facts(s, &plans, None, "UTC").into_string()
    }

    fn latest(s: &Story) -> String {
        latest_card("p1", s.latest.as_ref().unwrap(), "UTC").into_string()
    }

    fn in_order(html: &str, order: &[&str]) {
        let at: Vec<usize> = order
            .iter()
            .map(|t| {
                assert!(html.contains(t), "{t} in {html}");
                html.find(t).unwrap()
            })
            .collect();
        assert!(at.windows(2).all(|w| w[0] < w[1]), "{html}");
        assert!(!html.contains("style="));
    }

    /// What says that they left keeps its reason, then plan, stage, account
    /// and their 90 days.
    #[test]
    fn a_person_who_left_reads_why() {
        let html = render(Some(&story(Standing::Churned, 2)));
        in_order(
            &html,
            &[
                "Left.",
                "Nothing for 20 days, past the 14-day churn window.",
                "Plan: Team (was Free until 2 Dec",
                "Stage: active, not yet paying",
                "Active on 2 of the last 14 days, 10 of the 14 before",
                "Account: Acme, 2 of 5 users active",
                "In 90 days: 24 sessions, 3 errors",
                "Last seen ",
            ],
        );
        assert!(!render(Some(&story(Standing::Active, 0))).contains("Left"));
        assert!(render(None).contains("could not be read"));
    }

    #[test]
    fn the_latest_session_tells_its_moments_then_opens_the_player() {
        in_order(
            &latest(&story(Standing::Active, 2)),
            &[
                "6 min",
                "Opened <code>/products</code>",
                "Error on <code>/checkout</code>",
                "Dead click on an element on <code>/checkout</code>",
                "Left the site",
                "href=\"/p/p1/replays/s1\"",
                "Watch this session",
            ],
        );
    }

    /// Last seen reads the engine's own timestamp format (DataFusion
    /// writes a UTC timestamp as `…T10:00:00.5+00:00`), not just `Z`.
    #[test]
    fn last_seen_reads_the_engines_timestamps() {
        let now = parse_utc("2026-12-22T12:00:00Z").unwrap();
        assert_eq!(ago("2026-12-22T10:00:00.5+00:00", now), "1 h");
        assert_eq!(ago("2026-12-22 11:58:00", now), "2 min");
        assert_eq!(ago("2026-12-19T12:00:00Z", now), "3 d");
        assert_eq!(ago("not a time", now), "—");
    }

    /// A long session lists a few moments and sends to the replay for the
    /// rest; a recording that could not be read says so, not "none".
    #[test]
    fn a_long_session_and_an_unread_one_say_so() {
        let mut s = story(Standing::Active, SHOWN + 3);
        assert!(latest(&s).contains("3 more in the replay"));
        s.latest = s.latest.map(|l| LatestSession {
            frictions: None,
            friction_count: 0,
            ..l
        });
        assert!(latest(&s).contains("struggles unknown"));
    }
}
