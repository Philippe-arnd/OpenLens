//! The replay page's parts from the session digest (#1061, UI v3 D2):
//! the header (who, when, where it ran), the *What happened* panel (a
//! short story, the tally and the moments, each a link into the player)
//! and *Other sessions with the same error*. The words come from the
//! engine ([`openlens_engine::session_digest::story`]); labels, fields,
//! pages and messages stay escaped values. No recorded text is shown.

use openlens_engine::commands::replays::{SameError, SessionDigest};
use openlens_engine::session_digest::story::{self, Part, Tally};
use openlens_engine::session_digest::{Kind, Moment};

use super::*;

/// What the replay page shows beside the player.
#[derive(Debug, Clone, Copy)]
pub struct ReplayView<'a> {
    /// The project's recordings as listed (to name each session's person
    /// and its length).
    pub recordings: &'a [openlens_replay::Summary],
    /// The session's digest, or why it cannot be shown.
    pub digest: Result<&'a SessionDigest, &'a str>,
    /// The reader's time zone.
    pub tz: &'a str,
}

/// The Replays page for one person or everyone, with the order and the
/// limit of `view`.
pub(crate) fn list_href(pid: &str, who: Option<&str>, view: openlens_replay::View) -> String {
    let mut q: Vec<String> = Vec::new();
    if let Some(w) = who {
        q.push(format!("u={}", url_enc(w)));
    }
    if view.by_active {
        q.push("sort=active".to_owned());
    }
    let minutes = view.min_active_secs / 60;
    if minutes > 0 {
        q.push(format!("active={minutes}"));
    }
    let sep = if q.is_empty() { "" } else { "?" };
    format!("/p/{pid}/replays{sep}{}", q.join("&"))
}

/// A start time as the header says it: `today at 13:58`, `yesterday at
/// 09:10` or `26 Nov 2026 at 13:58`, in the reader's time zone.
pub(crate) fn when(started: chrono::DateTime<chrono::Utc>, tz: &str) -> String {
    let z: chrono_tz::Tz = tz.parse().unwrap_or(chrono_tz::UTC);
    let t = started.with_timezone(&z);
    let today = chrono::Utc::now().with_timezone(&z).date_naive();
    let day = t.date_naive();
    let hm = t.format("%H:%M");
    if day == today {
        format!("today at {hm}")
    } else if today.pred_opt() == Some(day) {
        format!("yesterday at {hm}")
    } else {
        format!("{} at {hm}", t.format("%-d %b %Y"))
    }
}

/// A length as `45 s`, `6 min` or `1 h 5 min`.
pub(crate) fn length(secs: i64) -> String {
    match secs.max(0) {
        s @ 0..=59 => format!("{s} s"),
        s @ 60..=3599 => format!("{} min", s / 60),
        s => format!("{} h {} min", s / 3600, (s % 3600) / 60),
    }
}

/// Parts as markup: our words as text, labels in bold, pages, requests
/// and messages as code.
fn parts(v: &[Part]) -> Markup {
    html! {
        @for p in v {
            @match p {
                Part::Text(s) => (s),
                Part::Strong(s) => b { (s) },
                Part::Code(s) => code { (s) },
            }
        }
    }
}

/// The tally as tags: errors in red, struggle in grey; in words when both
/// are none.
pub(crate) fn tally_tags(t: &Tally) -> Markup {
    html! {
        @if t.errors > 0 {
            span.tag.tone-bad { (t.errors) (if t.errors == 1 { " error" } else { " errors" }) }
        }
        @if t.frictions > 0 { span.tag.tone-muted { (struggles(t.frictions)) } }
        @if t.errors == 0 && t.frictions == 0 { span.muted { "No struggle" } }
    }
}

/// `n` struggles, in words.
fn struggles(n: usize) -> String {
    format!("{n} {}", if n == 1 { "struggle" } else { "struggles" })
}

/// The page's header: the person and when, then how long, where it ran
/// and its release; their profile, and the rest under ⋯.
pub(crate) fn header(p: &ProjectInfo<'_>, who: &str, v: &ReplayView<'_>, session: &str) -> Markup {
    let rec = v.recordings.iter().find(|r| r.session_id == session);
    let secs = match (v.digest, rec) {
        (Ok(d), _) => Some(d.secs),
        (Err(_), Some(r)) => Some((r.updated - r.started).num_seconds()),
        _ => None,
    };
    let mut facts: Vec<String> = secs.map(length).into_iter().collect();
    if let Ok(d) = v.digest {
        let c = &d.context;
        match (&c.browser, &c.os) {
            (Some(b), Some(o)) => facts.push(format!("{b} on {o}")),
            (Some(x), None) | (None, Some(x)) => facts.push(x.clone()),
            _ => {}
        }
        facts.extend(c.device.clone());
        facts.extend(c.network.as_ref().map(|n| n.to_uppercase()));
        facts.extend(c.release.as_ref().map(|r| format!("release {r}")));
    }
    let profile = format!("/p/{}/people/{}", p.id, url_enc(who));
    let label = if who.chars().count() > 20 {
        "Profile".to_owned()
    } else {
        format!("{who}'s profile")
    };
    html! {
        div.page-head.replay-head {
            div {
                h1 { (who) @if let Some(r) = rec { ", " (when(r.started, v.tz)) } }
                @if !facts.is_empty() { p { (facts.join(" · ")) } }
            }
            div.actions {
                a.btn href=(profile) { (icon("user")) (label) }
                (crate::page_parts::more_menu("replay-more", "More actions", html! {
                    a href={ "/p/" (p.id) "/replays?u=" (url_enc(who)) } { (icon("play")) "Only their recordings" }
                    @if let Some(r) = rec { span.replay-size { "Size: " (compact((r.bytes / 1024) as i64)) " kB" } }
                }))
            }
        }
    }
}

/// The icon of a moment, one per kind, and whether it is an error that
/// happened: the only one in red.
fn look(m: &Moment) -> (&'static str, bool) {
    match m.kind {
        Kind::Page => ("file", false),
        Kind::UTurn => ("back", false),
        Kind::Click => ("mouse-pointer", false),
        Kind::DeadClick => ("ban", false),
        Kind::Rage => ("bolt", false),
        Kind::Input => ("edit", false),
        Kind::Correction => ("undo", false),
        Kind::Idle => ("clock", false),
        Kind::Error => ("circle-alert", true),
        Kind::FailedRequest if m.interrupted => ("gap", false),
        Kind::FailedRequest => ("alert", true),
        Kind::Scroll => ("arrow-down", false),
        Kind::End => ("logout", false),
        Kind::SearchNoResult => ("search", false),
        Kind::Help => ("info", false),
    }
}

/// The *What happened* panel: the story, the tally, the moments (links
/// to the player at their time, which the player turns into a jump) and
/// how they were found. When the digest cannot be read, it says so.
pub(crate) fn panel(base: &str, v: &ReplayView<'_>) -> Markup {
    html! {
        aside.card.story #ol-story aria-labelledby="story-h" {
            h2 #story-h { "What happened" }
            @match v.digest {
                Err(why) => p.muted { "Not available for this session: " (why) },
                Ok(d) => {
                    p.story-text { (parts(&d.story)) }
                    div.tag-list { (tally_tags(&d.tally)) }
                    ol.moments {
                        @for m in &d.moments {
                            @if let Some(line) = story::line(m) {
                                @let (ico, error) = look(m);
                                li {
                                    a.moment.err[error] href={ (base) "?t=" (m.ms) } data-t=(m.ms) {
                                        span.at { (m.at) }
                                        span.ico { (icon(ico)) }
                                        span.what { (parts(&line)) }
                                        @if let Some(w) = story::mark(m) { span.kind { (w) } }
                                    }
                                }
                            }
                        }
                    }
                    @if d.truncated > 0 {
                        p.muted.small { "The first " (d.moments.len()) " moments are listed; " (d.truncated) " more are left out." }
                    }
                    p.muted.small { "Click a moment to jump there. Built from the session's events; no recorded text is shown." }
                }
            }
        }
    }
}

/// The friction moments the player marks on its timeline: dead clicks,
/// U-turns and corrected fields of the whole session, not only the listed
/// moments (rage clicks and errors come with the session's events), as
/// JSON for `data-frictions`.
pub(crate) fn markers(v: &ReplayView<'_>) -> Option<String> {
    serde_json::to_string(&v.digest.ok()?.markers).ok()
}

/// *Other sessions with the same error*: shown when the session met an
/// error; each row names the person, when and how long, and its tally
/// when it was computed already.
pub(crate) fn same_error(p: &ProjectInfo<'_>, v: &ReplayView<'_>) -> Markup {
    let Ok(d) = v.digest else {
        return html! {};
    };
    // Matched on `$error` groups only: a failed request alone is no error
    // of a group.
    if d.counts.get(&Kind::Error).copied().unwrap_or(0) == 0 {
        return html! {};
    }
    let longest = d.same_error.iter().map(|s| s.secs).max().unwrap_or(0);
    html! {
        section.card.wide.same-error aria-labelledby="same-h" {
            h2 #same-h { "Other sessions with the same error" }
            @if d.same_error.is_empty() {
                p.muted { "No other recorded session met it in the last 14 days." }
            } @else {
                div.same-list { @for s in &d.same_error { (same_line(p, v, s, longest)) } }
            }
        }
    }
}

/// One of those sessions: who and when, how long, what they used and how it
/// ended for them.
fn same_line(p: &ProjectInfo<'_>, v: &ReplayView<'_>, s: &SameError, longest: i64) -> Markup {
    let rec = v.recordings.iter().find(|r| r.session_id == s.session);
    let who = rec.map_or("A visitor", |r| r.distinct_id.as_str());
    let at = rec.map_or_else(|| s.started.clone(), |r| when(r.started, v.tz));
    let share = crate::draw::ratio(s.secs as f64, longest as f64);
    crate::rows::link_line(
        &format!("/p/{}/replays/{}", p.id, url_enc(&s.session)),
        html! {
            (crate::rows::line_title(who, &at))
            span.same-long {
                (length(s.secs))
                @if let Some(t) = s.tally.filter(|t| t.frictions > 0) { span.muted.small { " · " (struggles(t.frictions)) } }
                (crate::draw::thin_bar(share, crate::draw::Tone::Quiet))
            }
            span.same-used { span.muted.small { "Used " }
                @if s.features.is_empty() { span.muted { "Not known" } } @else { (s.features.join(", ")) }
            }
            span.same-end { span.muted.small { "In the end " }
                @if s.reached.is_empty() { span.muted { "Not known" } }
                @for (i, t) in s.reached.iter().enumerate() {
                    @if i > 0 { ", " }
                    (if t.reached { "finished " } else { "did not finish " }) (t.feature)
                }
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_and_days_read_in_words() {
        assert!(length(45).ends_with(" s"));
        assert_eq!(length(6 * 60 + 10), "6 min");
        assert!(length(3_700).starts_with("1 h"));
        let now = chrono::Utc::now();
        assert!(when(now, "UTC").starts_with("today at"));
        let old = now - chrono::Duration::days(9);
        assert!(!when(old, "Europe/Paris").contains("day at"));
    }

    /// Picking a person, then everyone again, keeps what was chosen.
    #[test]
    fn the_links_of_the_list_keep_its_order_and_its_limit() {
        let rate = openlens_engine::ReplayRate {
            rate: 1.0,
            active_users: 1,
            day: String::new(),
            budget: 1,
            sample_rate: 1.0,
        };
        let now = chrono::Utc::now();
        let rec = openlens_replay::Summary {
            session_id: "s1".into(),
            distinct_id: "a b".into(),
            started: now,
            updated: now,
            chunks: 1,
            bytes: 1,
            active_secs: Some(600),
        };
        let page = |view| {
            let p = ProjectInfo {
                id: "d",
                name: "D",
                key: "k",
            };
            let rows = crate::ReplayRows {
                comments: &[],
                tallies: &Default::default(),
            };
            crate::replays(
                &p,
                std::slice::from_ref(&rec),
                Some("a b"),
                view,
                "UTC",
                rows,
                &rate,
            )
            .into_string()
        };
        let who = format!("u={}", url_enc("a b"));
        let long = page(openlens_replay::View {
            by_active: true,
            min_active_secs: 300,
        });
        for href in [
            format!("/p/d/replays?{who}&amp;sort=active&amp;active=5"),
            "/p/d/replays?sort=active&amp;active=5".to_owned(),
        ] {
            assert!(long.contains(&format!("href=\"{href}\"")), "{href}");
        }
        let plain = page(openlens_replay::View::default());
        assert!(plain.contains(&format!("href=\"/p/d/replays?{who}\"")));
    }

    fn moment(kind: Kind, ms: i64) -> Moment {
        Moment {
            at: format!("0:{:02}", ms / 1000),
            ms,
            kind,
            page: Some("/checkout".into()),
            from: None,
            label: None,
            feature: None,
            feature_from: None,
            field: None,
            count: None,
            secs: None,
            depth: None,
            method: None,
            request: None,
            status: None,
            interrupted: false,
            message: None,
            link: String::new(),
        }
    }

    fn digest() -> SessionDigest {
        let mut dead = moment(Kind::DeadClick, 12_000);
        dead.label = Some("<b>Continue</b>".into());
        let mut err = moment(Kind::Error, 15_000);
        err.message = Some("cart.items is undefined".into());
        let moments = vec![moment(Kind::Page, 0), dead, err, moment(Kind::End, 30_000)];
        SessionDigest {
            session: "s1".into(),
            started: "2026-12-22 13:58:00".into(),
            secs: 30,
            replay: "/p/x/replays/s1".into(),
            counts: [(Kind::Error, 1)].into_iter().collect(),
            tally: Tally {
                frictions: 1,
                errors: 1,
            },
            story: story::story(&moments),
            markers: story::markers(&moments),
            context: Default::default(),
            same_error: vec![openlens_engine::commands::replays::SameError {
                session: "s2".into(),
                started: "2026-12-22 11:15:00".into(),
                secs: 540,
                tally: None,
                features: vec!["Pay the cart".into(), "Search".into()],
                reached: vec![openlens_engine::session_digest::around::TaskEnd {
                    feature: "Pay the cart".into(),
                    reached: false,
                }],
                replay: "/p/x/replays/s2".into(),
            }],
            moments,
            truncated: 0,
            next_from: None,
            note: String::new(),
        }
    }

    /// Each moment jumps to its own time in the player, frictions are
    /// marked on the timeline, labels stay escaped values, and the session
    /// with the same error is listed.
    #[test]
    fn the_panel_links_every_moment_to_its_time() {
        let d = digest();
        let v = ReplayView {
            recordings: &[],
            digest: Ok(&d),
            tz: "UTC",
        };
        let html = panel("/p/x/replays/s1", &v).into_string();
        for m in &d.moments {
            assert!(
                html.contains(&format!("?t={}\" data-t=\"{}\"", m.ms, m.ms)),
                "{html}"
            );
        }
        assert!(
            !html.contains("<b>Continue</b>"),
            "a label is a value: {html}"
        );
        assert!(
            html.contains("1 struggle") && html.contains("1 error"),
            "{html}"
        );
        let marks = markers(&v).unwrap();
        assert!(
            marks.contains("dead_click") && !marks.contains("\"error\""),
            "{marks}"
        );
        let info = ProjectInfo {
            id: "x",
            name: "X",
            key: "k",
        };
        let same = same_error(&info, &v).into_string();
        assert!(
            same.contains("Other sessions with the same error") && same.contains("/replays/s2")
        );
        assert!(same.contains("Pay the cart, Search"), "{same}");
        assert!(same.contains("did not finish Pay the cart"), "{same}");
    }

    /// Struggle is grey with its own icon and its word; only an error that
    /// happened has the class of an error.
    #[test]
    fn a_struggle_has_not_the_class_of_an_error_and_an_error_has_it() {
        const KINDS: [Kind; 15] = [
            Kind::Page,
            Kind::UTurn,
            Kind::Click,
            Kind::DeadClick,
            Kind::Rage,
            Kind::Input,
            Kind::Correction,
            Kind::Idle,
            Kind::Error,
            Kind::FailedRequest,
            Kind::Scroll,
            Kind::End,
            Kind::SearchNoResult,
            Kind::Help,
            // Interrupted, below.
            Kind::FailedRequest,
        ];
        let mut icons = std::collections::BTreeSet::new();
        for (i, kind) in KINDS.into_iter().enumerate() {
            let mut m = moment(kind, 1_000);
            m.interrupted = i + 1 == KINDS.len();
            let (icon, _) = look(&m);
            assert!(icons.insert(icon), "{kind:?} looks like another kind");
            let mut d = digest();
            d.moments = vec![m.clone()];
            let v = ReplayView {
                recordings: &[],
                digest: Ok(&d),
                tz: "UTC",
            };
            let html = panel("/p/x/replays/s1", &v).into_string();
            let error = story::mark(&m) == Some("Error");
            assert_eq!(html.contains("class=\"moment err\""), error, "{kind:?}");
            assert_eq!(
                html.contains(">Struggle<"),
                story::is_friction(kind),
                "{kind:?}"
            );
        }
    }

    /// A failed request alone counts as an error but matches no error
    /// group: no same-error section.
    #[test]
    fn only_an_error_of_a_group_lists_the_same_error() {
        let mut d = digest();
        d.counts = [(Kind::FailedRequest, 1)].into_iter().collect();
        let v = ReplayView {
            recordings: &[],
            digest: Ok(&d),
            tz: "UTC",
        };
        let info = ProjectInfo {
            id: "x",
            name: "X",
            key: "k",
        };
        assert!(same_error(&info, &v).0.is_empty());
    }

    #[test]
    fn an_unreadable_digest_says_so_and_marks_nothing() {
        let v = ReplayView {
            recordings: &[],
            digest: Err("the recording cannot be read"),
            tz: "UTC",
        };
        let html = panel("/p/x/replays/s", &v).into_string();
        assert!(html.contains("What happened") && html.contains("cannot be read"));
        // No moment link: the player keeps its own event list.
        assert!(!html.contains("data-t="));
        assert!(markers(&v).is_none());
        assert!(
            same_error(
                &ProjectInfo {
                    id: "x",
                    name: "X",
                    key: "k"
                },
                &v
            )
            .0
            .is_empty()
        );
    }
}
