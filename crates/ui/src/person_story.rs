//! The top of a person's page (#1063, UI v3 D5): the headline when
//! they left, plan, first touch and stage, three tiles, their latest
//! session with its frictions, and the features they use. The engine
//! decides (`explore.person`'s story); this only words and lays it out.

use openlens_engine::person_story::{Friction, LatestSession, Standing, Story};
use openlens_engine::session_digest::Kind;

use super::*;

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
fn channel(c: &str) -> &str {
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
        _ => (html! { "Friction on " code { (page) } }, false),
    }
}

/// The latest session: when, how long, its first page, its frictions and
/// its end, then the player.
fn latest_card(pid: &str, l: &LatestSession, tz: &str) -> Markup {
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
        div.card.person-session {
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
                    None => { li { span.dot {} span.muted { "Its recording could not be read: frictions unknown." } } }
                }
                li { span.dot {} span { "Left the site" } span.muted.num { (clock(&l.ended, tz)) } }
            }
            a.btn href={ "/p/" (pid) "/replays/" (url_enc(&l.session)) } { (icon("play")) "Watch this session" }
        }
    }
}

/// The story's part of the person page, in the mockup's order.
pub(crate) fn story_parts(
    pid: &str,
    who: &str,
    story: Option<&Story>,
    plans: &[(String, String)],
    plan_now: Option<&str>,
    recordings: usize,
    tz: &str,
) -> Markup {
    let Some(s) = story else {
        return html! { p.empty-line { "Their story could not be read: try again in a moment." } };
    };
    let left = s.standing == Some(Standing::Churned);
    // Counted only when the recording was read: unknown is not none.
    let frictions = s
        .latest
        .as_ref()
        .filter(|l| l.frictions.is_some())
        .map(|l| l.friction_count);
    html! {
        @if left {
            div.person-risk.tone-bad role="note" {
                (icon("alert"))
                div { strong { "Left" } p { @for (i, w) in s.why.iter().enumerate() { @if i > 0 { " " } (w) } } }
            }
        }
        p.person-meta {
            span { (plan_line(plans, plan_now, tz)) }
            span { "Came from: " @match &s.first_touch {
                Some(t) => { (channel(&t.channel)) @if let Some(h) = t.host.as_ref().or(t.source.as_ref()) { " (" (h) ")" } },
                None => { "not known" },
            } }
            span { "Stage: " (s.stage_label) }
            // How active they are, in days: read, never judged (#1147).
            @if s.recent_days > 0 || s.before_days > 0 {
                span { "Active on " (s.recent_days) " of the last " (s.churn_days) " days, " (s.before_days) " of the " (s.churn_days) " before" }
            }
            @if let Some(a) = &s.account { span { "Account: " (a.account) ", " (a.active) " of " (a.users) " users active" } }
        }
        div.person-tiles {
            div.card { span.muted { "Sessions" } b.num { (s.sessions) } }
            div.card { span.muted { "Errors seen" } b.num.is-bad[s.errors > 0] { (s.errors) } }
            div.card { span.muted { "Last seen" } b { (s.last_seen.as_deref().map_or_else(|| "—".to_owned(), |t| ago(t, chrono::Utc::now()))) } }
        }
        section.person-section aria-labelledby="p-latest" {
            div.person-head {
                h2 #p-latest { "Latest session" @if let Some(n) = frictions { " · " (n) @if n == 1 { " friction" } @else { " frictions" } } }
                @if recordings > 0 { a href={ "/p/" (pid) "/replays?u=" (url_enc(who)) } aria-label={ "All " (recordings) (if recordings == 1 { " recording" } else { " recordings" }) } { "All " (recordings) } }
            }
            @match &s.latest {
                Some(l) => (latest_card(pid, l, tz)),
                None => p.empty-line { "No recorded session in the last 14 days. Frictions come from recordings, kept 30 days." },
            }
        }
        section.person-section aria-labelledby="p-features" {
            h2 #p-features { "Features they use" }
            @if s.features.is_empty() {
                p.empty-line { "No feature used in the last 90 days, or no feature map yet." }
            } @else {
                ul.person-chips { @for f in &s.features { li { (f.name) " · " (f.uses) "×" } } }
            }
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
        story_parts("p1", "ana", s, &plans, None, 24, "UTC").into_string()
    }

    /// The mockup's sections, in its order: the headline that says why,
    /// plan, first touch and stage, the tiles, the latest session with its
    /// frictions and the player, then the features they use.
    #[test]
    fn a_person_who_left_reads_why_then_their_latest_session() {
        let s = story(Standing::Churned, 2);
        let html = render(Some(&s));
        let order = [
            "Left",
            "Nothing for 20 days, past the 14-day churn window.",
            "Plan: Team (was Free until 2 Dec",
            "Came from: Search (www.google.com)",
            "Stage: active, not yet paying",
            "Active on 2 of the last 14 days, 10 of the 14 before",
            "Account: Acme, 2 of 5 users active",
            "Errors seen",
            "Latest session · 2 frictions",
            "Opened <code>/products</code>",
            "Error on <code>/checkout</code>",
            "Left the site",
            "href=\"/p/p1/replays/s1\"",
            "Features they use",
            "Search · 31×",
        ];
        let at: Vec<usize> = order
            .iter()
            .map(|t| {
                assert!(html.contains(t), "{t} in {html}");
                html.find(t).unwrap()
            })
            .collect();
        assert!(at.windows(2).all(|w| w[0] < w[1]), "{html}");
        assert!(html.contains("class=\"person-risk tone-bad\""));
        assert!(!html.contains("style="));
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

    /// A steady person gets no headline; a long session lists a few
    /// frictions and sends to the replay for the rest; missing data says
    /// so instead of showing nothing.
    #[test]
    fn steady_people_have_no_headline_and_missing_data_says_so() {
        let mut s = story(Standing::Active, SHOWN + 3);
        let html = render(Some(&s));
        assert!(!html.contains("person-risk"));
        assert!(html.contains("3 more in the replay"));
        // A recording that could not be read: unknown, not "0 frictions".
        s.latest = s.latest.map(|l| LatestSession {
            frictions: None,
            friction_count: 0,
            ..l
        });
        let html = render(Some(&s));
        assert!(html.contains("frictions unknown") && !html.contains("0 frictions"));
        s.latest = None;
        s.features.clear();
        s.first_touch = None;
        let html = render(Some(&s));
        assert!(html.contains("No recorded session in the last 14 days"));
        assert!(html.contains("Came from: not known"));
        assert!(html.contains("No feature used"));
        assert!(render(None).contains("could not be read"));
    }
}
