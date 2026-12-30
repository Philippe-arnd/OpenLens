//! People › Audience (#1349): who came and who left, how often they come,
//! and the people themselves. The numbers come from `use.shape` and
//! `people.list`.

use openlens_engine::people_list::{Keep, LAST_PAGE, Listed, PeopleList, SEARCHED, State};
use openlens_engine::use_shape::{Growth, Shape};

use super::moves::{self, moves};
use super::usage;
use crate::draw::Tone;
use crate::rows::{Choice, Search, line_title, link_line, pills, search, segmented, show_more};
use crate::shapes::{DayMark, day_squares};
use crate::*;

/// Whom the page counts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Counted {
    /// The people who are logged in.
    #[default]
    People,
    /// Of them, those who share detailed usage: the others have a new id
    /// every day, so nobody can say that they came back (D-322).
    InDetail,
    /// Every visitor: the app never said who is logged in (D-191).
    Visitors,
}

impl Counted {
    /// What they are called after a number.
    fn name(self) -> &'static str {
        match self {
            Self::People => "people",
            Self::InDetail => "people measured in detail",
            Self::Visitors => "visitors",
        }
    }

    /// The same, for one or more.
    fn active(self, n: i64) -> String {
        let one = match self {
            Self::People => "person",
            Self::InDetail => "person measured in detail",
            Self::Visitors => "visitor",
        };
        format!("active {}", if n == 1 { one } else { self.name() })
    }

    /// The title of the list.
    fn title(self) -> &'static str {
        match self {
            Self::People => "People",
            Self::InDetail => "People measured in detail",
            Self::Visitors => "Visitors",
        }
    }
}

/// The periods of the page: the name in the address, and on the page. Each
/// is counted by the one scan that the page shares.
const PERIODS: [(&str, &str); 3] = [
    ("week", "7 days"),
    ("month", "28 days"),
    ("quarter", "12 weeks"),
];

/// The states of the list, in the order of its pills.
const STATES: [(Keep, &str, &str); 4] = [
    (Keep::All, "all", "All"),
    (Keep::New, "new", "New"),
    (Keep::Back, "back", "Back"),
    (Keep::Left, "left", "Left"),
];

/// People shown before the others of the first page are folded.
const FIRST: usize = 10;

/// What the reader asked for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AudienceAsk {
    /// `week`, `month` or `quarter`.
    pub period: String,
    /// Which people.
    pub state: Keep,
    /// What was searched; may be empty.
    pub search: String,
    /// The page of the list, from 1.
    pub page: usize,
}

impl AudienceAsk {
    /// The page's own query, without what is as usual.
    fn pairs(&self) -> Vec<(&'static str, String)> {
        let mut out = Vec::new();
        if self.period != "month" {
            out.push(("period", self.period.clone()));
        }
        if let Some((_, name, _)) = STATES.iter().find(|s| s.0 == self.state)
            && self.state != Keep::All
        {
            out.push(("state", (*name).to_owned()));
        }
        if !self.search.is_empty() {
            out.push(("search", self.search.clone()));
        }
        if self.page > 1 {
            out.push(("page", self.page.to_string()));
        }
        out
    }

    /// The page as asked here, filters kept.
    fn href(&self, pid: &str, f: &Filters) -> String {
        let pairs = self.pairs();
        crate::explore::filtered_href(pid, "/audience", f, &borrowed(&pairs))
    }
}

fn borrowed<'a>(pairs: &'a [(&'static str, String)]) -> Vec<(&'static str, &'a str)> {
    pairs.iter().map(|(k, v)| (*k, v.as_str())).collect()
}

/// What the Audience page shows. A part that is `None` could not be read:
/// the page says so and shows the others.
#[derive(Debug, Clone, Copy)]
pub struct AudienceView<'a> {
    /// What the reader asked for.
    pub ask: &'a AudienceAsk,
    /// Whom the page counts.
    pub counted: Counted,
    /// The use week by week.
    pub weeks: Option<&'a Shape>,
    /// The use in the period.
    pub shape: Option<&'a Shape>,
    /// `people.list`.
    pub list: Option<&'a PeopleList>,
    /// The names of the people listed.
    pub people: &'a crate::PeopleNames,
    /// Why the list was refused, in words.
    pub refused: Option<&'a str>,
    /// The app sends `account`.
    pub accounts: Option<bool>,
    /// The board of Home, for the sessions of each day and those of agents.
    pub home: &'a FromHome<openlens_engine::WithAside>,
}

/// The Audience page.
pub fn audience(p: &ProjectInfo<'_>, b: &Board, f: &Filters, v: &AudienceView<'_>) -> Markup {
    let pairs = v.ask.pairs();
    let to = |period: &str| {
        let ask = AudienceAsk {
            period: period.to_owned(),
            page: 1,
            ..v.ask.clone()
        };
        ask.href(p.id, f)
    };
    let hrefs = PERIODS.map(|(period, _)| to(period));
    let periods: Vec<Choice<'_>> = PERIODS
        .iter()
        .zip(&hrefs)
        .map(|((name, label), href)| Choice {
            label,
            count: None,
            href,
            on: *name == v.ask.period,
        })
        .collect();
    let last = v.shape.and_then(Shape::latest);
    layout_in(
        "Audience",
        Some(p),
        crate::filter_bar::context_bar_kept(p.id, b, f, "/audience", &borrowed(&pairs), false),
        html! {
            (page_head(&PageHead {
                title: "Audience",
                about: Some(about(v.counted)),
                line: html! {
                    @if let Some(g) = last {
                        strong { (compact(g.active)) } " " (v.counted.active(g.active)) ", " (compact(g.before)) " before. "
                        (days_read(&g.from, &g.to)) ", against the period before."
                    }
                },
                actions: html! {},
            }))
            div.list-tools { (segmented("Period", &periods)) }
            div.fv-pair { (came_and_left(v)) (how_often(v)) }
            (people(p, f, v))
            p {
                a href=(detail_url(p.id, "/audience/visitors", f)) { "All visitors" } ": countries, devices and languages, logged in or not."
                @if v.accounts != Some(false) {
                    br; a href=(detail_url(p.id, "/accounts", f)) { "Accounts" }
                    @if v.accounts.is_some() { ": the companies or teams of your people." }
                    @else { ": whether your app sends them could not be read now." }
                }
            }
            div.board.people { (crate::board::moved::audience(v.home)) }
        },
    )
}

/// Whom the page counts, in a few sentences.
fn about(counted: Counted) -> Markup {
    html! {
        (match counted {
            Counted::People => "People who are logged in. Anonymous visitors are counted apart, under Acquisition.",
            Counted::InDetail => "People who are logged in and share detailed usage. The others have a new id every day, so nobody can say who came back or left.",
            Counted::Visitors => "Your app does not say who is logged in, so every visitor is counted here.",
        })
        " A person is active on a day with at least one page view, click or other action. Whole days in UTC, up to yesterday."
    }
}

/// A card whose numbers could not be read.
fn not_read(title: &str) -> Markup {
    html! { section.card { h2 { (title) } p.muted { "Could not be read now. Reload to try again." } } }
}

/// How many left in the last week, and in the one before: nothing else.
fn left_line(growth: &[Growth]) -> Markup {
    let mut last = growth.iter().rev();
    html! {
        @if let Some(g) = last.next() {
            p {
                strong { (compact(g.left)) " left" } " in the last week"
                @if let Some(before) = last.next() { ", " (compact(before.left)) " the week before" }
                "."
            }
        }
    }
}

/// Who came and who left, week by week.
fn came_and_left(v: &AudienceView<'_>) -> Markup {
    let title = "Who came and who left";
    let Some(s) = v.weeks else {
        return not_read(title);
    };
    let range = match (s.growth.first(), s.growth.last()) {
        (Some(a), Some(b)) => format!(", from {} to {}", compact(a.active), compact(b.active)),
        _ => String::new(),
    };
    let label = format!("{} active each week{range}", v.counted.title());
    html! {
        section.card aria-labelledby="aud-moves" {
            (super::titled("aud-moves", title, html! {
                (v.counted.title()) " active each week. Above the line, those who stayed, then those who are new or back. Under it, those who were here the week before and did not come. A week is seven whole days in UTC, the last one up to yesterday."
            }, moves::legend()))
            @if s.growth.is_empty() {
                p.muted { "Nobody was active yet in a whole day: today counts from tomorrow on." }
            } @else {
                (left_line(&s.growth))
                (moves(&label, &s.growth))
            }
            (usage::not_counted(s))
        }
    }
}

/// How many days of the period people came, with the roles and the features
/// folded under it.
fn how_often(v: &AudienceView<'_>) -> Markup {
    let title = "How often they come";
    let Some(s) = v.shape else {
        return not_read(title);
    };
    html! {
        section.card aria-labelledby="aud-often" {
            (super::titled("aud-often", title, html! {
                "Days active in the last " (s.period_days) ", for the " (compact(s.people)) " " (v.counted.active(s.people)) "."
            }, html! {}))
            @if s.people == 0 {
                p.muted { "Nobody was active in this period." }
            } @else {
                (usage::curve(s))
            }
        }
    }
}

/// The list: a search, the states, one line per person.
fn people(p: &ProjectInfo<'_>, f: &Filters, v: &AudienceView<'_>) -> Markup {
    // A person is for a reader of the project, never for the holder of a
    // share link.
    if shared() {
        return html! {};
    }
    let title = v.counted.title();
    // The same people without the search, from the first page.
    let everyone = AudienceAsk {
        search: String::new(),
        page: 1,
        ..v.ask.clone()
    };
    let Some(list) = v.list else {
        let Some(why) = v.refused else {
            return not_read(title);
        };
        return html! {
            section.card {
                h2 { (title) }
                p.alert role="alert" { (why) }
                p { a href=(everyone.href(p.id, f)) { "Show everyone" } }
            }
        };
    };
    let to = |state: Keep, page: usize| {
        let ask = AudienceAsk {
            state,
            page,
            ..v.ask.clone()
        };
        ask.href(p.id, f)
    };
    let t = &list.totals;
    let counts = [t.all, t.new, t.back, t.left].map(compact);
    let hrefs = STATES.map(|(state, _, _)| to(state, 1));
    let states: Vec<Choice<'_>> = STATES
        .iter()
        .zip(counts.iter().zip(&hrefs))
        .map(|((state, _, label), (count, href))| Choice {
            label,
            count: Some(count),
            href,
            on: *state == v.ask.state,
        })
        .collect();
    let own = everyone.pairs();
    let kept = crate::explore::kept_pairs(f, &borrowed(&own));
    let kept: Vec<(&str, &str)> = kept.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let by_week = list.period_days > 28;
    html! {
        section.card aria-labelledby="aud-people" {
            h2 id="aud-people" { (title) }
            div.list-tools {
                (search(&Search {
                    action: &format!("/p/{}/audience", p.id),
                    name: "search",
                    label: if v.accounts == Some(true) { "Find a person or an account" } else { "Find a person" },
                    value: &v.ask.search,
                    kept: &kept,
                }))
                (pills("Which people", &states))
            }
            @if v.ask.state == Keep::Left {
                p.muted.small { "Active in the " (list.period_days) " days before this period, and not in it: they have no active day here." }
            }
            @if list.search_cut {
                p.muted.small { "This account has more than " (compact(SEARCHED as i64)) " people: only the last ones seen were looked for." }
            }
            @if list.people.is_empty() {
                p.muted { (if v.ask.search.is_empty() { "Nobody here in this period." } else { "Nobody here has an id or an account that starts so." }) }
            } @else {
                div.err-heads aria-hidden="true" {
                    span { "Person" } span.ppl-role { "Role" }
                    span.ppl-days { (if by_week { "Weeks active, " } else { "Days active, " }) (days_read(&list.from, &list.to)) }
                    span.ppl-seen { "Last seen" } span.ppl-state {}
                }
                @let (first, rest) = list.people.split_at(if v.ask.page > 1 { list.people.len() } else { list.people.len().min(FIRST) });
                @for one in first { (line(p.id, list, one, v.people)) }
                @if !rest.is_empty() {
                    details.all-lines {
                        summary { "Show " (rest.len()) " more" }
                        @for one in rest { (line(p.id, list, one, v.people)) }
                    }
                }
            }
            @if v.ask.page > 1 { p { a href=(to(v.ask.state, 1)) { "Back to the first people" } } }
            @if list.more && v.ask.page < LAST_PAGE { (show_more(&to(v.ask.state, v.ask.page + 1), "Show the next people")) }
            @if list.more && v.ask.page >= LAST_PAGE { p.muted.small { "Search to find somebody further." } }
        }
    }
}

/// The squares of a person: one a day, or one a week for a long period.
fn squares(list: &PeopleList, one: &Listed) -> Markup {
    let n = list.period_days;
    let came = match list.from.parse() {
        Ok(from) => super::came_on(&one.days, from, n),
        Err(_) => Vec::new(),
    };
    let (each, what) = if n > 28 { (7, "week") } else { (1, "day") };
    let marks: Vec<DayMark> = came
        .chunks(each)
        .map(|c| {
            if c.contains(&true) {
                DayMark::Came
            } else {
                DayMark::Away
            }
        })
        .collect();
    let active = marks.iter().filter(|m| **m == DayMark::Came).count();
    let plural = if active == 1 { "" } else { "s" };
    let label = format!("{active} active {what}{plural} of {}", marks.len());
    day_squares(&label, &marks)
}

/// "Today", "Yesterday", "26 December": a day in UTC.
fn seen(day: &str) -> String {
    let today = chrono::Utc::now().date_naive();
    match day
        .parse::<chrono::NaiveDate>()
        .map(|d| (today - d).num_days())
    {
        Ok(0) => "Today".to_owned(),
        Ok(1) => "Yesterday".to_owned(),
        _ => days_read(day, day),
    }
}

/// One person: a link to their page.
fn line(pid: &str, list: &PeopleList, one: &Listed, names: &crate::PeopleNames) -> Markup {
    let account = match (&one.account, one.small_account) {
        (Some(a), _) => a.as_str(),
        (None, true) => "Small account",
        (None, false) => "",
    };
    let (state, tone) = match one.state {
        State::New => ("New", Tone::Better),
        State::Back => ("Back", Tone::Better),
        State::Left => ("Left", Tone::Lost),
        State::Stayed => ("", Tone::Quiet),
    };
    link_line(
        &format!("/p/{pid}/people/{}", url_enc(&one.id)),
        html! {
            (line_title(crate::tables::name_or_id(names, &one.id), account))
            span.ppl-role { (one.role.as_deref().unwrap_or("")) }
            span.ppl-days { (squares(list, one)) }
            span.ppl-seen { span.sr-only { "Last seen " } (seen(&one.last_day)) }
            span class={ "ppl-state " (tone.class()) } { strong { (state) } }
        },
    )
}

#[cfg(test)]
mod tests;
