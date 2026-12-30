//! The Timeline page (#1381): the active people per day, and under them
//! everything that happened, by month. The list never waits for the curve to
//! be readable: each says on its own when it is not.

use super::*;
use crate::measure::{Chart, Day, Release, big_chart};
use crate::rows::{Choice, link_line, pills, show_more};
use chrono::{Datelike, Duration, NaiveDate};
use openlens_engine::board_visit::SinceVisit;
use openlens_engine::goals::Standing;
use openlens_engine::{BoardBlock, Curves};

/// What the list is asked to show (`?show=`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TimelineShow {
    /// Everything.
    #[default]
    All,
    /// The releases and the rollbacks.
    Releases,
    /// What somebody changed in OpenLens: flags, surveys, the feature map.
    Settings,
    /// The alerts.
    Alerts,
    /// The notes and the goals.
    Notes,
}

impl TimelineShow {
    const EACH: [Self; 5] = [
        Self::All,
        Self::Releases,
        Self::Settings,
        Self::Alerts,
        Self::Notes,
    ];

    /// The one `asked` names; everything for another word.
    #[must_use]
    pub fn parse(asked: Option<&str>) -> Self {
        let asked = asked.map(str::trim);
        let mut all = Self::EACH.into_iter();
        all.find(|s| s.word().is_some() && s.word() == asked)
            .unwrap_or_default()
    }

    /// Its word in the address; none for everything.
    fn word(self) -> Option<&'static str> {
        match self {
            Self::All => None,
            Self::Releases => Some("releases"),
            Self::Settings => Some("flags"),
            Self::Alerts => Some("alerts"),
            Self::Notes => Some("notes"),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::All => "Everything",
            Self::Releases => "Releases",
            Self::Settings => "Flags and settings",
            Self::Alerts => "Alerts",
            Self::Notes => "Notes and goals",
        }
    }

    fn has(self, what: What) -> bool {
        match self {
            Self::All => true,
            Self::Releases => matches!(what, What::Release | What::Rollback),
            Self::Settings => matches!(what, What::Flag | What::Survey | What::Map),
            Self::Alerts => what == What::Alert,
            Self::Notes => matches!(what, What::Note | What::Goal),
        }
    }
}

/// How far back the list goes, in days: that of the curve first, then twice
/// as many, then all the timeline keeps.
const STEPS: [i64; 3] = [28, 56, 90];

/// The step `asked` names (`?days=`); the first one for another number.
#[must_use]
pub fn timeline_days(asked: Option<&str>) -> i64 {
    let asked = asked.and_then(|d| d.trim().parse().ok());
    asked.filter(|d| STEPS.contains(d)).unwrap_or(STEPS[0])
}

/// What the Timeline page shows.
pub struct TimelineView<'a> {
    /// Everything of the last 90 days.
    pub marks: &'a [Mark],
    /// The releases are missing from `marks`: they could not be read.
    pub releases_unread: bool,
    /// The board of Home, which has the people of each day.
    pub home: &'a crate::FromHome<Board>,
    /// What changed since the reader last came, with their time zone (#1060).
    pub since: Option<(&'a SinceVisit, &'a str)>,
    /// What the list is asked to show.
    pub show: TimelineShow,
    /// Over how many days ([`timeline_days`]).
    pub days: i64,
    /// The reader's id.
    pub me: &'a str,
    /// The reader is an admin.
    pub admin: bool,
    /// Today in the reader's zone (`YYYY-MM-DD`).
    pub today: &'a str,
    /// `?confirm=delete&item=<note id>`: the dialog deleting that note, shown
    /// to whoever may delete it (#681).
    pub pending: Option<&'a Pending>,
}

impl TimelineView<'_> {
    /// The first day of a list over `days` days.
    fn from(&self, days: i64) -> String {
        let today = self.today.parse::<NaiveDate>().ok();
        today
            .and_then(|d| d.checked_sub_signed(Duration::days(days - 1)))
            .map_or_else(String::new, |d| d.format("%Y-%m-%d").to_string())
    }

    /// Is `m` in a list over `days` days? An alert that is not over is in
    /// every one, and the last step has all there is.
    fn within(&self, m: &Mark, days: i64) -> bool {
        m.open || days == STEPS[2] || m.day >= self.from(days)
    }

    fn may_delete(&self, m: &Mark) -> bool {
        m.id.is_some()
            && m.author_id
                .as_deref()
                .is_some_and(|a| self.admin || a == self.me)
    }
}

/// The page's address with what the list shows.
fn address(pid: &str, show: TimelineShow, days: i64) -> String {
    let asked = [
        show.word().map(|w| format!("show={w}")),
        (days != STEPS[0]).then(|| format!("days={days}")),
    ];
    let asked: Vec<String> = asked.into_iter().flatten().collect();
    let sep = if asked.is_empty() { "" } else { "?" };
    format!("/p/{}/timeline{sep}{}", url_enc(pid), asked.join("&"))
}

/// The active people of each day.
fn people(v: &TimelineView<'_>) -> Markup {
    let unread = |b: &Board| {
        let mut all = b.unread.iter();
        all.find(|u| u.block == BoardBlock::Curves)
            .map(|u| u.reason)
    };
    html! {
        section.card.tl-people aria-labelledby="tl-people-h" {
            div.title-row { h2 #tl-people-h { "Active people, per day" } }
            (v.home.show("Active people", unread, |b| match &b.curves {
                Some(c) => curve(v, c),
                None => html! { p.muted { "No day counted yet." } },
            }))
        }
    }
}

/// The curve, with the days before it and the releases on their day.
fn curve(v: &TimelineView<'_>, c: &Curves) -> Markup {
    let days: Vec<Day<'_>> = c
        .current()
        .iter()
        .enumerate()
        .map(|(i, d)| Day {
            day: &d.day,
            value: Some(d.users as f64),
            before: c.previous().get(i).map(|b| b.users as f64),
        })
        .collect();
    let releases: Vec<Release<'_>> = v
        .marks
        .iter()
        .filter_map(|m| {
            Some(Release {
                day: &m.day,
                name: m.release.as_deref()?,
            })
        })
        .collect();
    let nobody = c.series.iter().all(|d| d.users == 0);
    html! {
        @if nobody {
            p.muted { "Nobody was active in these days." }
        } @else {
            (big_chart(&Chart {
                name: "Active people",
                days: &days,
                before: &format!("{} days before", days.len()),
                show: &|n: f64| compact(n.round() as i64),
                whole: true,
                goal: None,
                standing: Standing::None,
                releases: &releases,
            }))
            @if days.last().is_some_and(|d| d.day == v.today) {
                p.muted.small { "The last day is today, so far." }
            }
        }
    }
}

/// An entry's type and its icon.
fn kind(what: What) -> (&'static str, &'static str) {
    match what {
        What::Release => ("Release", "release"),
        What::Rollback => ("Release", "undo"),
        What::Map => ("Feature map", "layers"),
        What::Flag => ("Flag", "flag"),
        What::Survey => ("Survey", "idea"),
        What::Goal => ("Goal", "target"),
        What::Alert => ("Alert", "alert"),
        What::Note => ("Note", "edit"),
    }
}

/// How many measures of a release are clearly better, and clearly worse.
fn changes((better, worse): (usize, usize)) -> String {
    let measures = |n: usize| if n == 1 { "measure" } else { "measures" };
    match (better, worse) {
        (0, 0) => "No measure clearly better or worse".to_owned(),
        (b, 0) => format!("{b} {} better", measures(b)),
        (0, w) => format!("{w} {} worse", measures(w)),
        (b, w) => format!("{b} {} better, {w} worse", measures(b)),
    }
}

/// A day in words, with its year when it is not that of `today`.
fn in_words(day: &str, today: &str, format: &str) -> String {
    let Ok(d) = day.parse::<NaiveDate>() else {
        return day.to_owned();
    };
    let same = today
        .parse::<NaiveDate>()
        .is_ok_and(|t| t.year() == d.year());
    let words = d.format(format).to_string();
    if same {
        words
    } else {
        format!("{words} {}", d.year())
    }
}

/// The second line of an entry, when there is something to say.
fn detail(v: &TimelineView<'_>, m: &Mark, here: &str) -> Option<Markup> {
    Some(match (m.what, &m.ends) {
        (What::Alert, _) if m.open => html! { "Still open" },
        (What::Alert, Some(end)) if *end == m.day => html! { "Over the same day" },
        (What::Alert, Some(end)) => {
            html! { "Until " time datetime=(end) { (in_words(end, v.today, "%-d %B")) } }
        }
        (What::Release, _) => html! { (changes(m.better_worse?)) },
        _ => {
            let by = m.by.as_ref()?;
            html! {
                "By " (by)
                @if let Some(id) = m.id.filter(|_| v.may_delete(m)) {
                    " " a.tl-delete href=(crate::detail::confirm_item_href(here, Confirm::Delete, &id.to_string())) aria-label="Delete this note" { "Delete…" }
                }
            }
        }
    })
}

fn entry(v: &TimelineView<'_>, m: &Mark, here: &str) -> Markup {
    let (word, glyph) = kind(m.what);
    let day = m.day.parse::<NaiveDate>();
    let day = day.map_or_else(|_| m.day.clone(), |d| d.day().to_string());
    let cells = html! {
        span class={ "tl-line" @if m.open { " open" } } {
            time.tl-day datetime=(m.day) { (day) }
            (icon(glyph))
            span.ll-title {
                strong { (m.text) }
                @if let Some(more) = detail(v, m, here) { span.small.tl-more { (more) } }
            }
            span.small.muted.tl-type { (word) }
        }
    };
    html! {
        @match &m.link {
            Some(to) => (link_line(to, cells)),
            None => div.lline { (cells) },
        }
    }
}

/// The list, by month, the latest day first.
fn list(pid: &str, v: &TimelineView<'_>) -> Markup {
    let here = address(pid, v.show, v.days);
    let asked: Vec<&Mark> = v.marks.iter().filter(|m| v.show.has(m.what)).collect();
    let mut shown: Vec<&Mark> = asked
        .iter()
        .copied()
        .filter(|m| v.within(m, v.days))
        .collect();
    // Stable: the order of a day's entries is kept.
    shown.sort_by(|a, b| b.day.cmp(&a.day));
    // The next step that shows one more, so that no click shows nothing.
    let more = STEPS.into_iter().find(|days| {
        *days > v.days && asked.iter().filter(|m| v.within(m, *days)).count() > shown.len()
    });
    let month = |m: &Mark| in_words(&m.day, v.today, "%B");
    let hrefs = TimelineShow::EACH.map(|s| (s, address(pid, s, v.days)));
    let filters = hrefs.each_ref().map(|(s, href)| Choice {
        label: s.label(),
        count: None,
        href,
        on: *s == v.show,
    });
    html! {
        section.card.tl-list #changes aria-labelledby="tl-list-h" {
            h2 #tl-list-h { "What changed" }
            (pills("Show", &filters))
            @if v.releases_unread {
                p.alert role="alert" { "The releases could not be read now: they are not in this list." }
            }
            @for group in shown.chunk_by(|a, b| month(a) == month(b)) {
                div.tl-month {
                    @if let Some(first) = group.first() { h3 { (month(first)) } }
                    @for m in group { (entry(v, m, &here)) }
                }
            }
            @if shown.is_empty() {
                p.muted { "Nothing here in the last " (v.days) " days." }
            }
            @if let Some(days) = more {
                (show_more(&format!("{}#changes", address(pid, v.show, days)), "Show more"))
            } @else if !shown.is_empty() {
                p.muted.small { "That is all of the last " (STEPS[2]) " days." }
            }
        }
    }
}

/// The Timeline page.
#[must_use]
pub fn timeline(p: &ProjectInfo<'_>, v: &TimelineView<'_>) -> Markup {
    let post = address(p.id, TimelineShow::All, STEPS[0]);
    let here = address(p.id, v.show, v.days);
    let deleting = v.marks.iter().find_map(|m| {
        let id = m.id.filter(|_| v.may_delete(m))?;
        Pending::asks(v.pending, Confirm::Delete, &id.to_string()).then_some((m, id))
    });
    let add = crate::components::action_dialog(
        &crate::components::ActionDialog {
            id: "add-note",
            icon: "plus",
            label: "Add a note",
            action: &post,
            submit: "Add the note",
            note: html! { "Anyone signed in can add one, and everyone who sees this project can read it." },
            open: false,
        },
        html! {
            div.form-grid {
                label.field { "Day" input type="date" name="day" value=(v.today) required; }
                label.field.wide { "Note" input type="text" name="body" required maxlength="500" placeholder="Pricing page redesign shipped"; small { "Up to 500 characters." } }
            }
        },
    );
    layout(
        "Timeline",
        Some(p),
        html! {
            (crate::page_head::page_head(&crate::page_head::PageHead {
                title: "Timeline",
                about: Some(html! { "Everything that can explain a change in your numbers, in one list. OpenLens writes the releases, the flags, the settings, the alerts and the goals. You add the rest." }),
                line: html! { (crate::page_head::days_read(&v.from(v.days), v.today)) },
                actions: add,
            }))
            @if let Some((s, tz)) = v.since {
                (crate::board::since::strip(p.id, &Filters { tz: tz.to_owned(), ..Filters::default() }, s))
            }
            (people(v))
            (list(p.id, v))
            @if let Some((m, id)) = deleting {
                (crate::detail::word_dialog("Delete this note?", html! { "“" (m.text) "” leaves the timeline." },
                    &format!("/p/{}/timeline/{id}/delete", url_enc(p.id)), Confirm::Delete, "Delete", &here))
            }
        },
    )
}

#[cfg(test)]
#[path = "timeline_page_tests.rs"]
mod tests;
