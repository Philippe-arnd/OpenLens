//! The events page (#544, #1403): how many events the filters keep and when
//! they came, then the lines, each opening in place. The events the map
//! declares are folded under them.

use super::*;
use crate::draw::{n1, percent, ratio};
use crate::list_cells::{Column, Days, count_of, days_line, fold, names, said_cell, search_box};
use crate::measure::day_words;
use crate::page_head::{PageHead, days_read, page_head};
use crate::rows::{ListLine, filter_pill, list_line, show_more};
use crate::tables::{day_and_time, ev_pill, feature_cell, person_cell, who_words};
use openlens_engine::events_summary::{EventDay, EventsSummary};
use openlens_engine::tracking::Declared;
use openlens_engine::{EventQuery, LatestRelease};

/// How many events the filters keep, over which days.
#[derive(Debug, Clone)]
pub struct EventCount<'a> {
    /// The days read.
    read: Days,
    total: i64,
    /// Every day kept, 0 included.
    days: &'a [EventDay],
    release: Option<&'a LatestRelease>,
    /// The events since that release.
    since: Option<i64>,
    /// The releases could not be read.
    release_unread: bool,
}

impl<'a> From<&'a EventsSummary> for EventCount<'a> {
    fn from(s: &'a EventsSummary) -> Self {
        Self {
            read: Days::from(&s.period),
            total: s.total,
            days: &s.days,
            release: s.release.as_ref(),
            since: s.since_release,
            release_unread: s.release_unread,
        }
    }
}

/// The first card of the page.
#[derive(Debug, Clone)]
pub enum Curve<'a> {
    /// Still being counted: the lines are sent first.
    Counting,
    /// The numbers.
    Read(EventCount<'a>),
    /// They could not be read.
    Unread,
}

/// What the Events page shows.
#[derive(Debug, Clone)]
pub struct EventsView<'a> {
    /// The events of this page.
    pub rows: &'a [EventRow],
    /// The events the map declares (#1079).
    pub declared: &'a [Declared],
    /// The page's own filters.
    pub query: &'a EventQuery,
    /// The names of the people in the list.
    pub people: &'a crate::PeopleNames,
    /// The address of the next lines.
    pub next: Option<&'a str>,
    /// The first card.
    pub curve: Curve<'a>,
}

/// The page's own filters as `(name, value)` of the address, without `drop`
/// and never the cursor.
fn own<'a>(q: &'a EventQuery, drop: &str) -> Vec<(&'static str, &'a str)> {
    [
        ("family", &q.family),
        ("event", &q.event),
        ("person", &q.person),
        ("path", &q.path),
        ("browser", &q.browser),
        ("search", &q.search),
        ("sort", &q.sort),
    ]
    .into_iter()
    .filter(|(k, _)| *k != drop)
    .filter_map(|(k, v)| Some((k, v.as_deref()?)))
    .collect()
}

/// The page without its filter `drop`, every other one kept.
fn href(pid: &str, f: &Filters, q: &EventQuery, drop: &str) -> String {
    crate::explore::filtered_href(pid, "/events", f, &own(q, drop))
}

/// Each filter of the page in use: its name in the address, and in words.
fn in_use(q: &EventQuery) -> Vec<(&'static str, String)> {
    own(q, "")
        .into_iter()
        .map(|(k, v)| {
            let words = match k {
                "family" => family_label(v).to_owned(),
                "person" => format!("Person {v}"),
                "path" => format!("Page {v}"),
                "sort" if v == "event" => "By event name".to_owned(),
                "sort" => "By person".to_owned(),
                _ => v.to_owned(),
            };
            (k, words)
        })
        .collect()
}

/// What is counted, as a title.
fn counted(q: &EventQuery) -> Markup {
    html! {
        @match (&q.event, &q.family) {
            (Some(e), _) => code { (e) },
            (None, Some(fam)) => (family_label(fam)),
            (None, None) => "Every event",
        }
        @if let Some(v) = &q.person { " by " code { (v) } }
        @if let Some(v) = &q.path { " on " code { (v) } }
        @if let Some(v) = &q.browser { " in " (v) }
        @if let Some(v) = &q.search { " matching " code { (v) } }
    }
}

/// The height of the bars, and where they start and end.
const HEIGHT: f64 = 120.0;
const TOP: f64 = 22.0;
const BOTTOM: f64 = 98.0;

/// One bar per day, with a line where the latest release came. The same
/// numbers are in the table under it.
fn bars(s: &EventCount<'_>, tz: &str) -> Markup {
    let n = s.days.len().max(1) as f64;
    let most = s.days.iter().map(|d| d.count).max().unwrap_or(0) as f64;
    let mark = s.release.and_then(|r| {
        let (day, _) = day_and_time(&r.from, tz);
        let at = s.days.iter().position(|d| d.day == day)?;
        Some((at, r.release.as_str()))
    });
    let mut said = format!(
        "{} a day, {}",
        count_of(s.total, "event", "events"),
        days_read(&s.read.from, &s.read.to)
    );
    if let Some((at, name)) = mark {
        let day = s.days.get(at).map_or("", |d| d.day.as_str());
        said.push_str(&format!(". {name} came on {}", days_read(day, day)));
    }
    let every = s.days.len().div_ceil(4).max(1);
    html! {
        svg.colbars width="100%" height=(HEIGHT) role="img" aria-label=(said) {
            line.zero x1="0" x2="100%" y1=(n1(BOTTOM)) y2=(n1(BOTTOM)) {}
            @for (i, d) in s.days.iter().enumerate() {
                @if d.count > 0 {
                    // The smallest day is still a mark.
                    @let h = ((BOTTOM - TOP) * ratio(d.count as f64, most)).max(2.0);
                    rect.tone-use x=(percent((i as f64 + 0.15) / n)) width=(percent(0.7 / n)) y=(n1(BOTTOM - h)) height=(n1(h)) rx="2" {
                        title { (days_read(&d.day, &d.day)) ": " (compact(d.count)) }
                    }
                }
            }
            @if let Some((at, name)) = mark {
                @let x = percent(at as f64 / n);
                @let left = at as f64 / n < 0.5;
                line.join x1=(x) x2=(x) y1="4" y2=(n1(BOTTOM)) {}
                text x=(x) y="13" dx=(if left { "6" } else { "-6" }) text-anchor=(if left { "start" } else { "end" }) { (name) }
            }
            @for (i, d) in s.days.iter().enumerate().step_by(every) {
                text.ax x=(percent((i as f64 + 0.5) / n)) y=(HEIGHT - 6.0) text-anchor="middle" { (day_words(&d.day, "%-d %b")) }
            }
        }
        details.as-table {
            summary.small.muted { "Show as a table" }
            ul {
                @for (i, d) in s.days.iter().enumerate() {
                    li {
                        strong { (days_read(&d.day, &d.day)) } ": " (compact(d.count))
                        @if let Some((_, name)) = mark.filter(|(at, _)| *at == i) { ", " (name) " came" }
                    }
                }
            }
        }
    }
}

/// The first card: what is counted, how many, and the days.
fn curve_card(pid: &str, v: &EventsView<'_>, tz: &str) -> Markup {
    html! {
        section.card.ev-count aria-label="How many" {
            div.title-row {
                h2 { (counted(v.query)) }
                a.btn.ghost href={ "/p/" (pid) "/settings/data" } { (icon("download")) "Download" }
            }
            @match &v.curve {
                Curve::Counting => p.muted role="status" { "Counting them…" },
                Curve::Unread => p.muted { "Their count could not be read now. The events below are complete." },
                Curve::Read(s) if s.total == 0 => p.muted { "None in these days." },
                Curve::Read(s) => {
                    p {
                        strong.num { (count_of(s.total, "time", "times")) }
                        @match (s.release, s.since) {
                            (Some(r), Some(n)) if n == s.total => { ", all since " (r.release) },
                            (Some(r), Some(n)) => { ", " (compact(n)) " since " (r.release) },
                            _ => {},
                        }
                        "."
                        @if s.release_unread { span.muted { " The releases could not be read now." } }
                    }
                    (bars(s, tz))
                }
            }
        }
    }
}

const EVENT: Column<'static> = ("Event", true);
const PERSON: Column<'static> = ("Person", true);
const PAGE: Column<'static> = ("Page", true);
const BROWSER: Column<'static> = ("Browser", false);

/// Today in the time zone `tz`.
pub(crate) fn today_in(tz: &str) -> Option<chrono::NaiveDate> {
    let now = chrono::Utc::now().format("%Y-%m-%d %H:%M:%S").to_string();
    day_and_time(&now, tz).0.parse().ok()
}

/// When something came, as people say it: "Today, 14:01".
pub(crate) fn said(ts: &str, tz: &str, today: Option<chrono::NaiveDate>) -> String {
    let (day, time) = day_and_time(ts, tz);
    let minute = time.get(..5).unwrap_or(&time);
    format!("{}, {minute}", day_word(&day, today))
}

/// A day beside today: "Today", "Yesterday", "26 December".
fn day_word(day: &str, today: Option<chrono::NaiveDate>) -> String {
    match (day.parse::<chrono::NaiveDate>().ok(), today) {
        (Some(d), Some(t)) if d == t => "Today".into(),
        (Some(d), Some(t)) if d.succ_opt() == Some(t) => "Yesterday".into(),
        _ => days_read(day, day),
    }
}

/// One event. Its links are in what it opens on.
fn event_line(
    pid: &str,
    r: &EventRow,
    people: &crate::PeopleNames,
    tz: &str,
    today: Option<chrono::NaiveDate>,
) -> Markup {
    let (day, time) = day_and_time(&r.timestamp, tz);
    let when = said(&r.timestamp, tz, today);
    let none = || html! { span.muted { "Not sent" } };
    let text = |v: &Option<String>| html! { @match v { Some(v) => (v), None => (none()) } };
    let watch = html! {
        @if let Some(s) = &r.session_id {
            a.btn.sm href={ "/p/" (pid) "/replays/" (url_enc(s)) "?at=" (url_enc(&r.timestamp)) } { (icon("play")) "Watch this moment" }
        }
    };
    list_line(&ListLine {
        id: None,
        cells: html! {
            span.ll-title { time datetime=(day) { (when) } }
            (said_cell(EVENT, ev_pill(&r.event)))
            (said_cell(PERSON, html! { strong { (who_words(people, &r.distinct_id)) } }))
            (said_cell(PAGE, html! { @match &r.path { Some(p) => code { (p) }, None => span.muted { "None" } } }))
            (said_cell(BROWSER, html! { @match &r.browser { Some(b) => span.muted { (b) }, None => span.muted { "Not known" } } }))
        },
        facts: vec![
            ("Time", html! { span.num { (day) " " (time) } }),
            ("Person", person_cell(pid, &r.distinct_id, people)),
            ("Role", text(&r.role)),
            ("Feature", feature_cell(pid, r.feature.as_deref())),
            ("Release", text(&r.release)),
        ],
        actions: watch,
        open: false,
    })
}

/// "+ Filter": the filters of the page as fields, with or without a script.
fn add_filter(pid: &str, f: &Filters, q: &EventQuery) -> Markup {
    // A whole name finds nothing until its last letter: it waits for Enter.
    let field = |label: &str, name: &str, value: &Option<String>, whole: bool| {
        html! {
            label.field { (label) input type="text" name=(name) value=[value.as_deref()] placeholder="Any" maxlength="200" data-enter[whole]; }
        }
    };
    let search: Vec<(&str, &str)> = q
        .search
        .as_deref()
        .map(|s| ("search", s))
        .into_iter()
        .collect();
    html! {
        details.ev-add {
            summary.btn { (icon("plus")) "Filter" }
            form method="get" action={ "/p/" (pid) "/events" } aria-label="Filter the events" data-autosubmit {
                @for (k, v) in crate::explore::kept_pairs(f, &search) { input type="hidden" name=(k) value=(v); }
                label.field { "Family"
                    select name="family" {
                        option value="" { "All" }
                        @for (k, label, _) in openlens_engine::FAMILIES {
                            option value=(k) selected[q.family.as_deref() == Some(*k)] { (label) }
                        }
                    }
                }
                (field("Event", "event", &q.event, true))
                (field("Person", "person", &q.person, true))
                (field("Page", "path", &q.path, false))
                (field("Browser", "browser", &q.browser, true))
                label.field { "Order"
                    select name="sort" {
                        @for (value, label) in [("time", "Newest first"), ("event", "Event name"), ("person", "Person")] {
                            option value=(value) selected[q.sort.as_deref().unwrap_or("time") == value] { (label) }
                        }
                    }
                }
                button.btn.primary type="submit" { "Apply" }
            }
        }
    }
}

/// The second card: the search, the filters in use, and the events.
fn list_card(pid: &str, f: &Filters, v: &EventsView<'_>) -> Markup {
    let q = v.query;
    let later = q.before.is_some();
    let used = in_use(q);
    let today = today_in(&f.tz);
    html! {
        section.card.ev-list aria-label="The events" {
            h2 { @match q.sort.as_deref() { Some("event") => "By event name", Some("person") => "By person", _ => "The latest" } }
            div.list-head {
                (search_box(&format!("/p/{pid}/events"), "search", "Find an event, a person or a page", q.search.as_deref().unwrap_or_default(), f, &own(q, "search")))
                @if !used.is_empty() {
                    div.pills { @for (k, words) in &used { (filter_pill(words, &href(pid, f, q, k))) } }
                }
                (add_filter(pid, f, q))
            }
            @if v.rows.is_empty() {
                @let clear = href(pid, f, &EventQuery::default(), "");
                @let cta = (!used.is_empty() || later).then_some(("Clear the filters", clear.as_str()));
                (empty_state("events", "Nothing matches: widen the period or clear a filter.", cta))
            } @else {
                (names("When", &[EVENT, PERSON, PAGE, BROWSER]))
                @for r in v.rows { (event_line(pid, r, v.people, &f.tz, today)) }
                @if let Some(next) = v.next { (show_more(next, "Show more")) }
            }
            @if later { p.small { a href=(href(pid, f, q, "")) { "Back to the first ones" } } }
        }
    }
}

/// The events the app sends (#1403). While they are counted, the lines are
/// in the panel that the whole page takes the place of (D-073).
pub fn events(p: &ProjectInfo<'_>, b: &Board, f: &Filters, v: &EventsView<'_>) -> Markup {
    let counting = matches!(v.curve, Curve::Counting);
    let kept = own(v.query, "");
    let content = html! {
        (page_head(&PageHead {
            title: "Events",
            // Its id is also in the whole page.
            about: (!counting).then(|| html! {
                "Everything your app sends, one line each. The other pages are made from these. The search finds a part of the name of an event, of the id of a person or of a page's address."
            }),
            line: html! {
                @if let Curve::Read(s) = &v.curve {
                    (days_line(&s.read)) " "
                }
                "Times in " (f.tz) "."
            },
            actions: html! { a.btn href=(detail_url(p.id, "/breakdown?by=role", f)) { "Break down" } },
        }))
        (curve_card(p.id, v, &f.tz))
        (list_card(p.id, f, v))
        @if !v.declared.is_empty() {
            (fold("Declared events", &v.declared.len().to_string(), declared_table(p.id, v.declared, &f.tz), false))
        }
    };
    layout_in(
        "Events",
        Some(p),
        context_bar_kept(p.id, b, f, "/events", &kept, true),
        html! { @if counting { div.list-waiting { (content) } } @else { (content) } },
    )
}

/// The events the map declares (#1079, D-175), each with its feature,
/// its properties, how many arrived in 30 days and when the last did.
fn declared_table(pid: &str, declared: &[Declared], tz: &str) -> Markup {
    html! {
        div.table-scroll {
            table.plain {
                thead { tr { th { "Event" } th { "Feature" } th { "Properties" } (th_num("Events (30 d)")) th { "Last seen" } } }
                tbody {
                    @for d in declared {
                        tr {
                            td { a href={ "/p/" (pid) "/events?event=" (url_enc(&d.name)) } { (ev_pill(&d.name)) } }
                            td { a href={ "/p/" (pid) "/features/" (url_enc(&d.feature)) } { (d.feature) } }
                            td {
                                @for (i, prop) in d.props.iter().enumerate() {
                                    @if i > 0 { ", " }
                                    code { (prop) }
                                    @if d.required.contains(prop) { span.muted { " (required)" } }
                                }
                            }
                            td.num { (compact(d.events)) }
                            td {
                                @match &d.last_seen {
                                    Some(t) => { (local_time(t, tz, false)) }
                                    None => { span.muted { "None in 30 days" } }
                                }
                            }
                        }
                    }
                }
            }
        }
        p.muted.small { "Declared under " code { "events:" } " in the feature map. Map health says when one stops arriving, arrives without a required property, or when the app sends an event no feature declares." }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    const P: ProjectInfo<'static> = ProjectInfo {
        id: "d",
        name: "D",
        key: "k",
    };

    fn row(ts: &str) -> EventRow {
        EventRow {
            timestamp: ts.into(),
            uuid: "e1".into(),
            event: "$error".into(),
            distinct_id: "u 1".into(),
            role: Some("editor".into()),
            path: Some("/billing".into()),
            feature: Some("billing".into()),
            release: None,
            session_id: Some("s1".into()),
            browser: Some("Safari".into()),
        }
    }

    fn filters() -> Filters {
        Filters {
            environment: "staging".into(),
            role: Some("admin".into()),
            internal: true,
            tz: "UTC".into(),
            ..Filters::default()
        }
    }

    fn query() -> EventQuery {
        EventQuery {
            family: Some("error".into()),
            event: Some("a&b c".into()),
            person: Some("u 1".into()),
            path: Some("/billing".into()),
            sort: Some("person".into()),
            limit: 100,
            ..EventQuery::default()
        }
    }

    fn page(q: &EventQuery, rows: &[EventRow], next: Option<&str>, curve: Curve<'_>) -> String {
        let view = EventsView {
            rows,
            declared: &[],
            query: q,
            people: &Default::default(),
            next,
            curve,
        };
        render(events(&P, &Board::default(), &filters(), &view))
    }

    /// The `name=value` pairs of the hidden fields of the form that follows
    /// `marker`.
    fn hidden_after(html: &str, marker: &str) -> Vec<(String, String)> {
        let start = html.find(marker).unwrap();
        let form = &html[start..start + html[start..].find("</form>").unwrap()];
        form.split("<input type=\"hidden\" name=\"")
            .skip(1)
            .map(|t| {
                let (k, rest) = t.split_once('"').unwrap();
                let v = rest.split("value=\"").nth(1).unwrap();
                (k.to_owned(), v[..v.find('"').unwrap()].to_owned())
            })
            .collect()
    }

    #[test]
    fn a_pill_removes_its_filter_and_keeps_the_others() {
        let html = page(&query(), &[], None, Curve::Unread);
        let pills: Vec<&str> = html.split("class=\"pill-off\"").skip(1).collect();
        assert_eq!(pills.len(), 5, "{html}");
        let person = pills.iter().find(|p| p.contains("Person u 1")).unwrap();
        let link = &person[..person.find('>').unwrap()];
        for kept in [
            "env=staging",
            "role=admin",
            "internal=1",
            "family=error",
            "event=a%26b%20c",
            "path=%2Fbilling",
            "sort=person",
        ] {
            assert!(link.contains(kept), "{kept} in {link}");
        }
        assert!(!link.contains("person=u"), "{link}");
    }

    /// The bar on top keeps the filters of the page, and its own fields keep
    /// those of the bar.
    #[test]
    fn the_forms_keep_what_they_do_not_change() {
        let html = page(&query(), &[], None, Curve::Unread);
        for form in ["id=\"ctx-env\"", "id=\"ctx-filters\"", "role=\"search\""] {
            let kept = hidden_after(&html, form);
            for (k, v) in [
                ("family", "error"),
                ("event", "a&amp;b c"),
                ("person", "u 1"),
                ("path", "/billing"),
                ("sort", "person"),
            ] {
                let there = kept.iter().any(|(a, b)| a == k && b == v);
                assert!(there, "{form} keeps {k}: {kept:?}");
            }
        }
        let mut q = query();
        q.search = Some("pay".into());
        let html = page(&q, &[], None, Curve::Unread);
        let kept = hidden_after(&html, "aria-label=\"Filter the events\"");
        for (k, v) in [
            ("env", "staging"),
            ("role", "admin"),
            ("internal", "1"),
            ("search", "pay"),
        ] {
            assert!(kept.iter().any(|(a, b)| a == k && b == v), "{k}: {kept:?}");
        }
        assert!(!kept.iter().any(|(k, _)| k == "person"));
    }

    #[test]
    fn a_line_opens_on_the_rest_and_a_later_page_leads_back() {
        let mut q = query();
        q.before = Some("2026-11-26 09:00:00".into());
        let rows = [row("2025-11-26 08:00:00")];
        let html = page(&q, &rows, Some("/p/d/events?next"), Curve::Unread);
        assert!(html.contains("26 November 2025, 08:00") && html.contains("Safari"));
        // The event has the icon and the colour of its family.
        assert!(html.contains("class=\"ev ev-error\"") && html.contains("Errors: "));
        for link in [
            "href=\"/p/d/people/u%201\"",
            "href=\"/p/d/features/billing\"",
            "/p/d/replays/s1?at=",
            "href=\"/p/d/events?next\"",
        ] {
            assert!(html.contains(link), "{link}");
        }
        // Nothing to press inside the line itself.
        let line = html.split("class=\"lline\"").nth(1).unwrap();
        let summary = &line[..line.find("</summary>").unwrap()];
        assert!(!summary.contains("<a ") && !summary.contains("<button"));
        let back = &html[..html.find("Back to the first ones").unwrap()];
        let back = &back[back.rfind("href=").unwrap()..];
        assert!(back.contains("person=u%201") && !back.contains("before="));
        assert!(!html.contains(" style="));
    }

    fn count<'a>(days: &'a [EventDay], release: Option<&'a LatestRelease>) -> Curve<'a> {
        Curve::Read(EventCount {
            read: Days {
                from: "2025-12-01".into(),
                to: "2025-12-03".into(),
                today: None,
            },
            total: 7,
            days,
            release,
            since: release.map(|_| 5),
            release_unread: false,
        })
    }

    #[test]
    fn each_day_and_the_release_are_in_words() {
        let at = "2025-12-03T09:00:00Z".parse().unwrap();
        let release = LatestRelease {
            release: "v2.4".into(),
            from: "2025-12-03T09:00:00".into(),
            at,
        };
        let days = [("2025-12-01", 2), ("2025-12-02", 0), ("2025-12-03", 5)];
        let days = days.map(|(day, count)| EventDay {
            day: day.into(),
            count,
        });
        let html = page(&query(), &[], None, count(&days, Some(&release)));
        assert!(html.contains("7 times</strong>, 5 since v2.4."), "{html}");
        for words in [
            "<strong>1 December 2025</strong>: 2",
            "<strong>2 December 2025</strong>: 0",
            "<strong>3 December 2025</strong>: 5, v2.4 came",
            "v2.4 came on 3 December 2025",
            "<title>3 December 2025: 5</title>",
        ] {
            assert!(html.contains(words), "{words}: {html}");
        }
        let html = page(&query(), &[], None, count(&days, None));
        assert!(html.contains("7 times</strong>."), "{html}");
    }

    #[test]
    fn the_lines_do_not_wait_for_their_count() {
        let rows = [row("2025-11-26 08:00:00")];
        let html = page(&query(), &rows, None, Curve::Counting);
        assert!(html.contains("class=\"list-waiting\"") && html.contains("Counting them"));
        assert!(html.contains("26 November 2025") && !html.contains("page-about"));
        let html = page(&query(), &rows, None, Curve::Unread);
        assert!(html.contains("could not be read now") && html.contains("26 November 2025"));
        assert!(!html.contains("class=\"list-waiting\""));
    }
}
