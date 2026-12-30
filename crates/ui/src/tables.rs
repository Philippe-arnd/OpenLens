//! The v2 data table (#544): one card with a sticky header, day group rows
//! in the reader's time zone, event pills coloured by family, monospace
//! paths, links on users and features, and a pager. Events, Live, Person,
//! Errors and the Audit log all render through it.

use super::*;

/// A column header: shown, numeric (right-aligned), or read by screen readers
/// only (an icon or actions column).
#[derive(Clone, Copy)]
pub(crate) enum Col<'a> {
    Shown(&'a str),
    Num(&'a str),
    Hidden(&'a str),
}

/// A table card: `section.card.table-card` holding an optional head (a
/// title and a link), the table and an optional footer (the pager).
pub(crate) struct TableCard<'a> {
    /// The section's accessible name.
    pub label: &'a str,
    /// What sits above the table (a title, a link); empty for none.
    pub head: Markup,
    pub cols: &'a [Col<'a>],
    /// The `tbody` rows.
    pub body: Markup,
    /// What sits under the table (the pager); empty for none.
    pub foot: Markup,
}

impl TableCard<'_> {
    pub(crate) fn render(&self) -> Markup {
        html! {
            section.card.table-card aria-label=(self.label) {
                @if !self.head.0.is_empty() { div.table-head { (self.head) } }
                // `stacked`: its rows stack on a phone (#1028 B3).
                div.scroll { table.stacked {
                    thead { tr { @for c in self.cols {
                        @match c {
                            Col::Shown(l) => th scope="col" { (l) },
                            Col::Num(l) => (th_num(l)),
                            Col::Hidden(l) => th scope="col" { span.sr-only { (l) } },
                        }
                    } } }
                    tbody { (label_cells(&self.body.0, self.cols)) }
                } }
                (self.foot)
            }
        }
    }
}

/// Whether `tag` opens element `name` (`<name` then a space or `>`).
fn opens(tag: &str, name: &str) -> bool {
    tag.strip_prefix('<')
        .and_then(|t| t.strip_prefix(name))
        .is_some_and(|t| t.starts_with([' ', '>']))
}

/// The columns a phone keeps when a table becomes stacked rows (#1028 B3,
/// the mockup's rule): the name (the first), one number (the first
/// numeric column) and the unlabelled icon and action columns. A table
/// without a number keeps them all.
fn kept_on_phone(cols: &[Col<'_>]) -> Vec<bool> {
    let first_num = cols.iter().position(|c| matches!(c, Col::Num(_)));
    cols.iter()
        .enumerate()
        .map(|(i, c)| {
            first_num.is_none() || i == 0 || Some(i) == first_num || matches!(c, Col::Hidden(_))
        })
        .collect()
}

/// The rows of `body` with each cell's column name as its `data-label`
/// (the stacked rows a phone shows, #1028 B3), and `data-more` on the
/// cells a phone leaves out ([`kept_on_phone`]); a cell with a form, a
/// button or a link is always kept, so nothing can only be done on a wide
/// screen.
/// Day group rows (one cell spanning the row) are left alone. Done on the
/// rendered rows, so every table card gets it without each page repeating
/// the labels. Escaped text never holds a `<`, so every `<td`/`<th` found
/// is a cell.
fn label_cells(body: &str, cols: &[Col<'_>]) -> Markup {
    let keep = kept_on_phone(cols);
    let mut out = String::with_capacity(body.len() + body.len() / 4);
    let mut last = 0;
    let mut col = 0usize;
    let mut i = 0;
    while let Some(off) = body.get(i..).and_then(|r| r.find('<')) {
        let at = i + off;
        i = at + 1;
        let Some(tag) = body.get(at..).and_then(|r| r.get(..=r.find('>')?)) else {
            break;
        };
        if opens(tag, "tr") {
            col = 0;
            continue;
        }
        if !(opens(tag, "td") || opens(tag, "th")) {
            continue;
        }
        let here = col;
        col = col.saturating_add(
            tag.split(" colspan=\"")
                .nth(1)
                .and_then(|v| v.split('"').next())
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(1),
        );
        if here.saturating_add(1) != col {
            continue;
        }
        let name = match cols.get(here) {
            Some(Col::Shown(l) | Col::Num(l)) => Some(*l),
            _ => None,
        };
        let inner = body.get(at + tag.len()..).unwrap_or("");
        let close = ["</td>", "</th>"]
            .iter()
            .filter_map(|c| inner.find(c))
            .min()
            .unwrap_or(inner.len());
        let inner = inner.get(..close).unwrap_or("");
        let more = !keep.get(here).copied().unwrap_or(true)
            && !["<form", "<button", "<a "]
                .iter()
                .any(|t| inner.contains(t));
        if name.is_none() && !more {
            continue;
        }
        let end = at + tag.len() - 1;
        out.push_str(body.get(last..end).unwrap_or(""));
        if let Some(l) = name {
            out.push_str(" data-label=\"");
            out.push_str(&html! { (l) }.into_string());
            out.push('"');
        }
        if more {
            out.push_str(" data-more");
        }
        last = end;
    }
    out.push_str(body.get(last..).unwrap_or(""));
    PreEscaped(out)
}

/// The pill classes of an event family: a colour for each family the page
/// filters on, and a neutral pill for the events of no family.
pub(crate) fn ev_class(fam: &str) -> &'static str {
    match fam {
        "page" => "ev ev-view",
        "click" => "ev ev-click",
        "error" => "ev ev-error",
        "vital" => "ev ev-vital",
        "identify" => "ev ev-identify",
        "custom" => "ev ev-custom",
        "form" => "ev ev-form",
        "survey" => "ev ev-survey",
        "feature" => "ev ev-feature",
        _ => "ev ev-other",
    }
}

/// An event name as a pill: its family's icon and colour, the family
/// named for screen readers and on hover.
pub(crate) fn ev_pill(event: &str) -> Markup {
    let fam = openlens_engine::family(event);
    let label = family_label(fam);
    html! {
        span class=(ev_class(fam)) title=(label) {
            (icon(family_icon(fam))) span.sr-only { (label) ": " } (event)
        }
    }
}

/// A UTC timestamp as its day (`YYYY-MM-DD`) and time of day in the
/// reader's zone (through [`local_time`]).
pub(crate) fn day_and_time(ts: &str, tz: &str) -> (String, String) {
    let l = local_time(ts, tz, true);
    let day = l.get(..10).unwrap_or(&l).to_owned();
    let time = l.get(11..).unwrap_or_default().to_owned();
    (day, time)
}

/// A day as the group rows print it ("26 Nov 2026").
pub(crate) fn day_label(day: &str) -> String {
    chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d")
        .map_or_else(|_| day.to_owned(), |d| d.format("%-d %b %Y").to_string())
}

/// Rows with a `tr.group` row before each new local day, in the order
/// given (newest first gives the newest day first). `row` gets the time
/// of day to print.
pub(crate) fn day_rows<'a, T: 'a>(
    rows: impl IntoIterator<Item = &'a T>,
    ts: impl Fn(&T) -> &str,
    tz: &str,
    cols: usize,
    row: impl Fn(&T, &str) -> Markup,
) -> Markup {
    let mut out = String::new();
    let mut last: Option<String> = None;
    for r in rows {
        let (day, time) = day_and_time(ts(r), tz);
        if last.as_deref() != Some(day.as_str()) {
            out.push_str(
                &html! { tr.group { td colspan=(cols) { time datetime=(day) { (day_label(&day)) } } } }
                    .into_string(),
            );
            last = Some(day);
        }
        out.push_str(&row(r, &time).into_string());
    }
    PreEscaped(out)
}

/// The names that the app gives to people, by id (D-451); an id without one
/// says who it is.
pub type PeopleNames = std::collections::HashMap<String, String>;

/// What a page calls the person `who`: their name with the id beside it, else
/// the id. A browser can send any name for any id, so a name never hides one.
pub(crate) fn who_words(names: &PeopleNames, who: &str) -> Markup {
    html! {
        @match names.get(who) {
            Some(name) => { bdi { (name) } " " (who_id(who)) },
            None => (who),
        }
    }
}

/// The id of a person beside their name, on one line however long it is.
fn who_id(who: &str) -> Markup {
    html! { bdi.who-id.muted.small title=(who) { (who) } }
}

/// The first cell of the line of a person: what they are called, and under it
/// their id when they have a name, then `note` (may be empty).
pub(crate) fn person_title(names: &PeopleNames, who: &str, note: &str) -> Markup {
    let Some(name) = names.get(who) else {
        return crate::rows::line_title(who, note);
    };
    html! {
        span.ll-title {
            strong { bdi { (name) } } " "
            span.muted.small { (who_id(who)) @if !note.is_empty() { " · " (note) } }
        }
    }
}

/// [`user_cell`] with the name of the person when there is one.
pub(crate) fn person_cell(pid: &str, who: &str, names: &PeopleNames) -> Markup {
    if !names.contains_key(who) {
        return user_cell(pid, who);
    }
    html! { a href={ "/p/" (pid) "/people/" (url_enc(who)) } { (who_words(names, who)) } }
}

/// A user id linking to their profile.
pub(crate) fn user_cell(pid: &str, who: &str) -> Markup {
    html! { a.mono href={ "/p/" (pid) "/people/" (url_enc(who)) } title="Profile" { (who) } }
}

/// A feature key linking to its page, or a dash.
pub(crate) fn feature_cell(pid: &str, key: Option<&str>) -> Markup {
    html! {
        @match key {
            Some(k) => a href={ "/p/" (pid) "/features/" (url_enc(k)) } { (k) },
            None => span.muted { "—" },
        }
    }
}

/// A page path in monospace, or a dash.
pub(crate) fn path_cell(path: Option<&str>) -> Markup {
    html! { td.path { (path.unwrap_or("—")) } }
}

/// The footer of a paged table: what is shown, then the page links.
pub(crate) fn pager(summary: &str, links: &[(&str, &str)]) -> Markup {
    html! {
        div.pager {
            span { (summary) }
            @if !links.is_empty() {
                div.actions { @for (href, label) in links { a.btn.sm href=(*href) { (label) } } }
            }
        }
    }
}

/// The drawing of an empty state: a flat, dashed trace ending in a dot.
pub(crate) fn empty_art() -> Markup {
    html! {
        svg.art viewBox="0 0 96 72" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" aria-hidden="true" focusable="false" {
            path d="M4 44h18l6-14 8 28 8-40 7 26h41" stroke-dasharray="3 4" opacity=".5" {}
            circle cx="88" cy="44" r="4" fill="currentColor" stroke="none" opacity=".35" {}
        }
    }
}

/// Which optional columns an event table shows.
#[derive(Clone, Copy)]
pub(crate) struct EventCols {
    pub user: bool,
    pub role: bool,
    /// Day group rows (off when the rows are not in time order).
    pub groups: bool,
}

/// Event rows as a table card: time, event pill, user, role, page,
/// feature, release and a replay link.
pub(crate) fn event_table(
    pid: &str,
    label: &str,
    head: Markup,
    rows: &[EventRow],
    tz: &str,
    c: EventCols,
    foot: Markup,
) -> Markup {
    let when = format!("Time ({})", tz_label(tz));
    let mut cols = vec![Col::Shown(&when), Col::Shown("Event")];
    if c.user {
        cols.push(Col::Shown("User"));
    }
    if c.role {
        cols.push(Col::Shown("Role"));
    }
    cols.extend([
        Col::Shown("Page"),
        Col::Shown("Feature"),
        Col::Shown("Release"),
        Col::Hidden("Replay"),
    ]);
    let row = |r: &EventRow, time: &str| {
        html! {
            tr {
                td.when.muted { (time) }
                td { (ev_pill(&r.event)) }
                @if c.user { td { (user_cell(pid, &r.distinct_id)) } }
                @if c.role { td.muted { (r.role.as_deref().unwrap_or("—")) } }
                (path_cell(r.path.as_deref()))
                td { (feature_cell(pid, r.feature.as_deref())) }
                td.muted { (r.release.as_deref().unwrap_or("—")) }
                td { @if let Some(s) = &r.session_id {
                    a.icon-link href={ "/p/" (pid) "/replays/" (url_enc(s)) "?at=" (url_enc(&r.timestamp)) } title="Replay this moment" aria-label="Replay this moment" { (icon("play")) }
                } }
            }
        }
    };
    let body = if c.groups {
        day_rows(rows, |r| r.timestamp.as_str(), tz, cols.len(), row)
    } else {
        html! { @for r in rows { (row(r, &local_time(&r.timestamp, tz, true))) } }
    };
    TableCard {
        label,
        head,
        cols: &cols,
        body,
        foot,
    }
    .render()
}

/// The icon of an event family (the pills and the Events filter).
pub(crate) fn family_icon(fam: &str) -> &'static str {
    match fam {
        "page" => "route",
        "click" => "bolt",
        "form" => "task",
        "feature" => "star",
        "identify" => "users",
        "error" => "alert",
        "vital" => "pulse",
        "survey" => "idea",
        "custom" => "spark",
        _ => "events",
    }
}

/// The readable name of an event family.
pub(crate) fn family_label(fam: &str) -> &'static str {
    openlens_engine::FAMILIES
        .iter()
        .find(|(k, _, _)| *k == fam)
        .map_or("Other", |(_, l, _)| l)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn ev(ts: &str, event: &str) -> EventRow {
        EventRow {
            timestamp: ts.into(),
            uuid: "e1".into(),
            event: event.into(),
            distinct_id: "u1".into(),
            role: None,
            path: Some("/home".into()),
            feature: Some("billing".into()),
            release: None,
            session_id: None,
            browser: None,
        }
    }

    #[test]
    fn a_table_over_two_days_has_one_group_row_per_day_newest_first() {
        let rows = [
            ev("2026-11-26 09:00:00", "$pageview"),
            ev("2026-11-26 08:00:00", "$click"),
            ev("2026-11-25 20:00:00", "$error"),
        ];
        let cols = EventCols {
            user: true,
            role: false,
            groups: true,
        };
        let html = event_table("d", "Events", html! {}, &rows, "UTC", cols, html! {}).into_string();
        assert_eq!(html.matches("class=\"group\"").count(), 2, "{html}");
        let (a, b) = (
            html.find("2026-11-26").unwrap(),
            html.find("2026-11-25").unwrap(),
        );
        assert!(a < b, "the newer day comes first, as the rows do");
        // The day is the reader's: 23:30 UTC on the 25th is the 26th in Paris.
        let late = [
            ev("2026-11-25 23:30:00", "$click"),
            ev("2026-11-25 22:30:00", "$click"),
        ];
        let utc = event_table("d", "E", html! {}, &late, "UTC", cols, html! {}).into_string();
        let paris =
            event_table("d", "E", html! {}, &late, "Europe/Paris", cols, html! {}).into_string();
        assert_eq!(utc.matches("class=\"group\"").count(), 1);
        assert_eq!(paris.matches("class=\"group\"").count(), 2);
        // Users and features link to their pages; paths are monospace.
        assert!(
            html.contains("href=\"/p/d/people/u1\"")
                && html.contains("href=\"/p/d/features/billing\"")
        );
        assert!(html.contains("class=\"path\""));
    }

    /// An id with a slash, `?` or `#` stays one segment of its link, so it
    /// opens its own page and not another address.
    #[test]
    fn an_id_with_a_slash_stays_in_its_segment() {
        let html = user_cell("d", "tenant/42?a#b").into_string();
        assert!(
            html.contains("href=\"/p/d/people/tenant%2F42%3Fa%23b\""),
            "{html}"
        );
        let html = feature_cell("d", Some("a/b")).into_string();
        assert!(html.contains("href=\"/p/d/features/a%2Fb\""), "{html}");
    }

    /// A session id or a time with a space, `&` or `#` stays one value in
    /// the replay link (#1040): unencoded, the link was cut or invalid.
    #[test]
    fn a_replay_link_encodes_its_session_and_time() {
        let mut r = ev("2026-11-26 09:00:00", "$click");
        r.session_id = Some("s 1&2#3".into());
        let cols = EventCols {
            user: true,
            role: false,
            groups: false,
        };
        let html = event_table("d", "E", html! {}, &[r], "UTC", cols, html! {}).into_string();
        assert!(
            html.contains("href=\"/p/d/replays/s%201%262%233?at=2026-11-26%2009%3A00%3A00\""),
            "{html}"
        );
    }

    #[test]
    fn an_event_pill_in_a_table_never_breaks_inside_a_word() {
        // `overflow-wrap: anywhere` shrinks a cell's min-content width to
        // one character, so on a phone the table squeezed the Event column
        // until each name broke letter by letter.
        assert!(crate::CSS.contains(".table-card td .ev { overflow-wrap: break-word; }"));
        // A path breaks anywhere by design, so its cell keeps a floor.
        assert!(crate::CSS.contains("td.path { min-width: 12ch; }"));
    }

    /// #1028 B3: on a phone a table card's rows stack, each cell named by
    /// its column; a row keeps its name, one number and
    /// the actions; a day group row is left whole.
    #[test]
    fn table_cells_carry_their_column_name_and_a_phone_keeps_three() {
        let cols = [
            Col::Shown("Release"),
            Col::Shown("Environment"),
            Col::Num("Share"),
            Col::Num("Users"),
            Col::Shown("Verdict"),
            Col::Hidden("Actions"),
        ];
        let html = TableCard {
            label: "Releases",
            head: html! {},
            cols: &cols,
            body: html! {
                tr.group { td colspan="6" { "26 Nov 2026" } }
                tr {
                    th scope="row" { "v2" }
                    td { "prod" }
                    td.num { "40%" }
                    td.num { "12" }
                    td { "Better" }
                    td { a href="/x" { "Open" } }
                }
                tr { th { "v1" } td { form { button { "Roll back" } } } td { "1" } td { a href="/y" { "2" } } td { "Same" } td {} }
            },
            foot: html! {},
        }
        .render()
        .into_string();
        assert!(html.contains(r#"<table class="stacked">"#), "{html}");
        assert!(html.contains(r#"<td colspan="6">26 Nov 2026"#), "{html}");
        assert!(
            html.contains(r#"<th scope="row" data-label="Release">v2"#),
            "{html}"
        );
        assert!(
            html.contains(r#"<td data-label="Environment" data-more>prod"#),
            "{html}"
        );
        assert!(
            html.contains(r#"<td class="num" data-label="Share">40%"#),
            "{html}"
        );
        assert!(
            html.contains(r#"<td class="num" data-label="Users" data-more>12"#),
            "{html}"
        );
        assert!(
            html.contains(r#"<td data-label="Verdict" data-more>Better"#),
            "{html}"
        );
        // The actions column has no visible name and is always kept.
        assert!(html.contains(r#"<td><a href="/x">"#), "{html}");
        // A cell holding a form or a link stays on a phone, whatever its column.
        assert!(
            html.contains(r#"<td data-label="Users"><a href="/y">"#),
            "{html}"
        );
        assert!(
            html.contains(r#"<td data-label="Environment"><form>"#),
            "{html}"
        );
        // A label is escaped like any attribute value.
        let odd = [Col::Shown("a\"b"), Col::Shown("c")];
        let body = label_cells(r#"<tr><td>1</td><td>2</td></tr>"#, &odd).into_string();
        assert!(body.contains(r#"data-label="a&quot;b""#), "{body}");
        // Without a number, a phone keeps every column.
        assert!(!body.contains("data-more"), "{body}");
    }

    #[test]
    fn every_event_family_maps_to_a_pill_class() {
        let coloured = [
            "page", "click", "error", "vital", "identify", "custom", "form", "survey", "feature",
        ];
        let mut seen = std::collections::BTreeSet::new();
        for (fam, _, names) in openlens_engine::FAMILIES {
            let class = ev_class(fam);
            assert!(class.starts_with("ev ev-"), "{fam}");
            seen.insert(class);
            for n in *names {
                assert!(ev_pill(n).into_string().contains(class), "{n}");
            }
        }
        // The coloured families each have their own pill; the rest share the neutral one.
        assert_eq!(seen.len(), coloured.len() + 1);
        assert_eq!(ev_class("not-a-family"), ev_class("other"));
        assert!(
            ev_pill("order_paid")
                .into_string()
                .contains(ev_class("custom"))
        );
    }
}
