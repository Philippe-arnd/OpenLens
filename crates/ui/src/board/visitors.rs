//! The board's Visitors block (#709, D-111): the anonymous traffic of the
//! window, per entry page and per channel (top 10 each), with sessions,
//! bounce rate and signup rate. Shown only when the window has anonymous
//! sessions: a project where everyone logs in never sees it. A share link
//! shows the channels only: it names no page of the app (D-281). Plain
//! tables, no script.

use crate::*;
use openlens_engine::WithAside;
use openlens_engine::visitors::VisitorRow;

/// One table: the entry pages or the channels.
fn table(id: &str, title: &str, first: &str, rows: &[VisitorRow], signups: bool) -> Markup {
    html! {
        div.stack {
            h3 id=(id) { (title) }
            div.scroll {
                table aria-labelledby=(id) {
                    thead { tr {
                        th scope="col" { (first) }
                        (th_num("Visitors"))
                        (th_num("Bounce"))
                        @if signups { (th_num("Signup rate")) }
                    } }
                    tbody {
                        @for r in rows {
                            tr {
                                th scope="row" { span.mono { (r.value) } }
                                td.num title={ (compact(r.sessions)) " sessions" } { (compact(r.visitors)) }
                                td.num { (pct(r.bounce_rate())) }
                                @if signups { td.num title={ (compact(r.signed_up)) " signed up" } { (pct(r.signup_rate())) } }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The Visitors block, when the window has anonymous sessions.
pub(super) fn visitors(w: &WithAside) -> Markup {
    let b = &w.home;
    let Some(v) = w.aside.visitors.as_ref() else {
        return html! {};
    };
    let period = super::period(b, "in the last 30 days");
    let bounce = v.bounces as f64 / v.sessions.max(1) as f64;
    let signups = !super::few_people(b);
    let average = b.population.is_some();
    let channels = table(
        "visit-channels",
        "Channels",
        "Channel",
        &v.channels,
        signups,
    );
    html! {
        section.card.pad.stack aria-labelledby="visit-h" {
            div.section-head {
                h2 id="visit-h" { "Visitors" }
                span.small.muted {
                    (compact(v.sessions)) " anonymous sessions " (period) ", " (pct(bounce)) " bounced"
                }
            }
            @if shared() {
                (channels)
            } @else {
                div.split {
                    (table("visit-pages", "Entry pages", "Page", &v.pages, signups))
                    (channels)
                }
            }
            p.muted.small {
                "An anonymous session is one sent before login. "
                @if shared() { "Its channel is that of its first page view. " }
                @else { "Its entry page is its first page view, its channel that page's landing. " }
                @if average { "Visitors are those of an average day. " }
                @if signups {
                    "Signup rate: visitors linked by identify to an account created in the period ÷ visitors"
                    @if average { " of all its days, each counted once a day" }
                    ", a lower bound (a signup on another device leaves no link). "
                }
                "Top 10"
                @if !shared() { " each" }
                "."
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::full;
    use super::*;
    use openlens_engine::Aside;
    use openlens_engine::visitors::Visitors;

    fn with(visitors: Visitors) -> WithAside {
        let aside = Aside {
            visitors: Some(visitors),
            ..Aside::default()
        };
        WithAside::of(full(), aside)
    }

    /// D-281: what a stranger with the link reads is how many came and from
    /// where, never which pages the app has.
    #[test]
    fn a_share_link_keeps_the_channels_and_names_no_entry_page() {
        let row = |value: &str| VisitorRow {
            value: value.into(),
            sessions: 30,
            visitors: 20,
            bounces: 6,
            signed_up: 2,
            ..VisitorRow::default()
        };
        let b = with(Visitors {
            sessions: 30,
            bounces: 6,
            pages: vec![row("/internal/margins")],
            channels: vec![row("search")],
        });
        let html = visitors(&b).into_string();
        assert!(
            html.contains("Entry pages") && html.contains("/internal/margins"),
            "{html}"
        );
        let shared = render_shared(|| visitors(&b)).into_string();
        assert!(
            shared.contains("visit-channels") && shared.contains(">search<"),
            "{shared}"
        );
        for gone in ["/internal", "visit-pages", "ntry page"] {
            assert!(!shared.contains(gone), "{gone}: {shared}");
        }
    }

    /// With anonymous users, the block says that its visitors are those of an
    /// average day, and its signup rate is the one made from the days: 2 of
    /// 40, and not 2 of the 4 of a day.
    #[test]
    fn the_block_says_that_its_visitors_are_those_of_an_average_day() {
        let row = VisitorRow {
            value: "search".into(),
            sessions: 40,
            visitors: 4,
            signed_up: 2,
            signup_rate: Some(0.05),
            ..VisitorRow::default()
        };
        let mut b = with(Visitors {
            sessions: 40,
            channels: vec![row],
            ..Visitors::default()
        });
        let said = "Visitors are those of an average day.";
        assert!(!visitors(&b).into_string().contains(said));
        b.home.population = Some(openlens_engine::population::Population {
            people: Some(5),
            share_of_daily_users: None,
            note: String::new(),
        });
        let html = visitors(&b).into_string();
        assert!(html.contains(said), "{html}");
        assert!(html.contains("each counted once a day"), "{html}");
        assert!(html.contains(r#"title="2 signed up">5.0%<"#), "{html}");
    }
}
