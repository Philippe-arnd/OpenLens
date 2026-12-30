//! The first page of a feature in UI v4 (#1365): its four numbers with the
//! chart of one of them, where people struggle, the performance of its
//! pages, who uses it, the decisions that wait, and its targets, folded.
//!
//! No word on the feature is ours: a number stands against the goal of the
//! owner, and a change is written when its 95% range leaves out zero. Each
//! part that could not be read says so in its own place.

use maud::{Markup, html};
use openlens_engine::feature_health::{
    DAYS, FRICTION_DAYS, FeatureHealth, MAX_GROUPS, PageHealth, Unread,
};
use openlens_engine::feature_trend::{Against, Measure, Part, Trend};
use openlens_engine::frictions::{BEFORE_FIRST_PAGE, Group};
use openlens_engine::goals::Standing;
use openlens_engine::ranges::Range;
use openlens_engine::shares;

use crate::draw::Tone;
use crate::feature_line::{Breakdown, Change, breakdown_row, change_words, trend_arrow};
use crate::filter_bar::kept_href;
use crate::glossary::bubble;
use crate::measure::{Chart, Day, Figure, GoalLine, Tile, TileAct, big_chart, tile};
use crate::{Board, FeaturePage, compact, icon, pct, url_enc};

const UNREAD: &str = "Could not be read";

/// One of the four numbers of a feature.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FeatureMeasure {
    /// The share of the active people who used it.
    #[default]
    Used,
    /// The share of them who finished.
    Finished,
    /// The share of its sessions with an error on it.
    Errors,
    /// The share of the visits that did well on its pages.
    Performance,
}

impl FeatureMeasure {
    const ALL: [Self; 4] = [Self::Used, Self::Finished, Self::Errors, Self::Performance];

    /// The one asked with `?m=`; the first for another word.
    #[must_use]
    pub fn parse(asked: Option<&str>) -> Self {
        Self::ALL
            .into_iter()
            .find(|m| asked == Some(m.word()))
            .unwrap_or_default()
    }

    fn word(self) -> &'static str {
        match self {
            Self::Used => "used",
            Self::Finished => "finished",
            Self::Errors => "errors",
            Self::Performance => "performance",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Used => "Used by",
            Self::Finished => "Finished",
            Self::Errors => "Sessions with errors",
            Self::Performance => "Performance",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Used => "users",
            Self::Finished => "task",
            Self::Errors => "alert",
            Self::Performance => "gauge",
        }
    }

    /// The page's own query that keeps this one shown.
    pub(crate) fn query(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Used => &[],
            Self::Finished => &[("m", "finished")],
            Self::Errors => &[("m", "errors")],
            Self::Performance => &[("m", "performance")],
        }
    }

    /// Its number: the value, the value before, its goal.
    fn of(self, t: &Trend) -> Option<&Measure> {
        match self {
            Self::Used => t.share.as_ref(),
            Self::Finished => t.finished.as_ref(),
            Self::Errors => t.error_sessions.as_ref(),
            Self::Performance => t.performance.as_ref(),
        }
    }

    /// What its curve is made of: people for the first, else its share.
    fn drawn(self, t: &Trend) -> Option<&Measure> {
        match self {
            Self::Used => t.users.as_ref(),
            m => m.of(t),
        }
    }

    /// Why there is no number.
    fn missing(self, t: Option<&Trend>) -> &'static str {
        let Some(t) = t else { return UNREAD };
        if self.of(t).is_none() {
            let unread = match self {
                Self::Used => Part::Users,
                // A share of its users: unknown without them.
                Self::Finished if t.unread.contains(&Part::Users) => Part::Users,
                Self::Finished => Part::Finished,
                Self::Errors => Part::ErrorSessions,
                Self::Performance => Part::Performance,
            };
            return if t.unread.contains(&unread) {
                UNREAD
            } else {
                "No end step"
            };
        }
        match self {
            Self::Used => "Nobody came",
            Self::Finished => "Nobody used it",
            Self::Errors => "No session",
            Self::Performance => "Not measured",
        }
    }
}

/// What the first page of a feature shows.
pub struct FeatureOverview<'a> {
    /// What the filter bar offers.
    pub bar: &'a Board,
    /// The number whose chart is open.
    pub shown: FeatureMeasure,
    /// The four numbers, day by day; none when they could not be read.
    pub trend: Option<&'a Trend>,
    /// The data go back far enough for the days before to be compared.
    pub compared: bool,
    /// The most days the numbers are counted over, when the period asked
    /// for was longer and was cut to them.
    pub at_most: Option<i64>,
    /// Its health; none when it could not be read.
    pub health: Option<&'a FeatureHealth>,
    /// The decisions that wait about it; none when they could not be read.
    pub waiting: Option<usize>,
}

/// The page, under its breadcrumb.
pub(crate) fn overview(v: &FeaturePage<'_>, o: &FeatureOverview<'_>) -> Markup {
    let f = v.feature;
    html! {
        (crate::page_head::page_head(&crate::page_head::PageHead {
            title: &f.name,
            about: None,
            line: about(f),
            actions: html! {},
        }))
        (numbers(v, o))
        (struggle(v.p.id, o.health))
        div.fv-pair {
            (pages(o.health))
            (people(v.p.id, o.health))
        }
        (decisions(v.p.id, &f.name, o.waiting))
        @match o.health {
            Some(h) => { (crate::feature_health::targets(h)) }
            None => section.card { p.muted { "Its targets could not be read right now." } },
        }
    }
}

/// What it is for and who owns it, as the map says; nothing when it does
/// not.
fn about(f: &openlens_featuremap::Feature) -> Markup {
    let purpose = f.purpose.as_deref().map(|p| p.trim().trim_end_matches('.'));
    let purpose = purpose.filter(|p| !p.is_empty());
    html! {
        @if let Some(p) = purpose { (p) "." }
        @if let Some(o) = &f.owner {
            @if purpose.is_some() { " " }
            "Owner: " (o) "."
        }
    }
}

/// A value of `m`: beside a goal, it never reads as met when it is not.
fn written(m: &Measure, v: f64) -> String {
    m.against
        .as_ref()
        .map_or_else(|| pct(v), |a| shares::beside(v, a.target))
}

/// The value before, when there is one to compare with.
fn before(m: &Measure, compared: bool) -> Option<Change> {
    Some(Change {
        before: m.before.filter(|_| compared)?,
        clear: m.change.is_some_and(leaves_out_zero),
    })
}

fn leaves_out_zero(r: Range) -> bool {
    r.low > 0.0 || r.high < 0.0
}

/// The four numbers, and the chart of the one asked.
fn numbers(v: &FeaturePage<'_>, o: &FeatureOverview<'_>) -> Markup {
    let to = format!(
        "/p/{}/features/{}",
        url_enc(v.p.id),
        url_enc(&v.feature.key)
    );
    html! {
        section.card.fv-numbers aria-label="Its numbers" {
            div.fv-tiles {
                @for m in FeatureMeasure::ALL { (one(v, o, m, &to)) }
            }
            (chart(v, o))
        }
    }
}

fn one(v: &FeaturePage<'_>, o: &FeatureOverview<'_>, m: FeatureMeasure, to: &str) -> Markup {
    let measure = o.trend.and_then(|t| m.of(t));
    let now = measure.and_then(|x| Some(written(x, x.value?)));
    let was = measure
        .and_then(|x| before(x, o.compared))
        .map(|c| pct(c.before));
    let href = kept_href(to, v.filters, m.query());
    let days = o.trend.and_then(|t| m.drawn(t));
    tile(&Tile {
        icon: m.icon(),
        name: m.name(),
        figure: match &now {
            Some(now) => Figure::Value {
                now,
                before: was.as_deref(),
            },
            None => Figure::Says(m.missing(o.trend)),
        },
        standing: measure.map_or(Standing::None, |x| x.standing),
        days: days.map(|x| x.daily.as_slice()).unwrap_or_default(),
        act: if m == o.shown {
            TileAct::Shown(&href)
        } else {
            TileAct::Link(&href)
        },
    })
}

/// What a number counts, behind its ⓘ.
fn meaning(v: &FeaturePage<'_>, m: FeatureMeasure) -> Markup {
    let name = &v.feature.name;
    html! {
        @match m {
            FeatureMeasure::Used => {
                "The chart: the different people who used " (name) ", each day. The number: their share of the active people of the period."
            }
            FeatureMeasure::Finished => {
                "Of the people who used " (name) ", the share who reached its success event"
                @if let Some(s) = &v.feature.success { ", " code { (s) } }
                "."
            }
            FeatureMeasure::Errors => {
                "The share of the sessions on " (name) " that met at least one error there."
            }
            FeatureMeasure::Performance => {
                "The share of visits where its pages load fast (main content), react fast (a click) and stay still (no layout shift), by the public Web Vitals limits."
            }
        }
    }
}

fn chart(v: &FeaturePage<'_>, o: &FeatureOverview<'_>) -> Markup {
    let m = o.shown;
    let shown = o.trend.and_then(|t| Some((t, m.of(t)?, m.drawn(t)?)));
    let about = html! {
        (meaning(v, m))
        @if let Some((t, x, _)) = shown { " Now: " (sentence(m, t, x, o.compared)) }
    };
    html! {
        div.fv-chart {
            @if o.trend.is_some_and(|t| t.unread.contains(&Part::Goals)) {
                p.muted.small { "The goals could not be read now." }
            }
            div.title-row {
                h2 { (m.name()) ", per day" }
                (bubble("number-about", m.name(), about))
            }
            @if let Some(days) = o.at_most {
                p.muted.small { "These numbers are counted over " (days) " days at most: the last ones of the period." }
            }
            @match shown {
                Some((t, x, line)) => (days(m, t, x, line, o.compared)),
                None if m.missing(o.trend) == UNREAD => {
                    p.muted { "This number could not be read right now. Reload the page in a moment." }
                }
                None => {
                    p.muted { "The feature map has no success event for it, so nobody can be said to have finished. Your agent can add " code { "success:" } " to it." }
                }
            }
        }
    }
}

/// Day by day, with the same number of days before.
fn days(m: FeatureMeasure, t: &Trend, x: &Measure, line: &Measure, compared: bool) -> Markup {
    let all: Vec<Day<'_>> = t
        .days
        .iter()
        .enumerate()
        .map(|(i, day)| Day {
            day,
            value: line.daily.get(i).copied().flatten(),
            before: line
                .daily_before
                .get(i)
                .copied()
                .flatten()
                .filter(|_| compared),
        })
        .collect();
    let people = m == FeatureMeasure::Used;
    let show = move |v: f64| {
        if people {
            compact(v.round() as i64)
        } else {
            pct(v)
        }
    };
    // The first chart counts people, and its goal is a share: the sentence
    // has it.
    let against = x.against.as_ref().filter(|_| !people);
    let words = against.map(goal_words).unwrap_or_default();
    let n = t.days_before.len();
    big_chart(&Chart {
        name: if people {
            "People who used it"
        } else {
            m.name()
        },
        days: &all,
        before: &format!("{n} day{} before", if n == 1 { "" } else { "s" }),
        show: &show,
        whole: people,
        goal: against.map(|a| GoalLine {
            target: a.target,
            words: &words,
        }),
        standing: x.standing,
        releases: &[],
    })
}

/// "85% or more".
fn goal_words(a: &Against) -> String {
    let way = if a.higher_is_better {
        "or more"
    } else {
        "or less"
    };
    format!("{} {way}", shares::limit(a.target))
}

/// "92%, between 87% and 95%. 176 of 191 people. +8 pts, from 84% to 92%.
/// Goal: 85% or more. Better than the goal."
fn sentence(m: FeatureMeasure, t: &Trend, x: &Measure, compared: bool) -> String {
    let Some(v) = x.value else {
        return format!("{}.", m.missing(Some(t)));
    };
    let mut out = vec![match x.range {
        Some(r) => format!(
            "{}, between {} and {}.",
            written(x, v),
            pct(r.low),
            pct(r.high)
        ),
        None => format!("{}.", written(x, v)),
    }];
    if let Some(of) = x.of {
        out.push(counted(m, t, (v * of as f64).round() as i64, of));
    }
    if compared {
        out.push(format!("{}.", change_words(v, before(x, compared))));
    }
    out.push(match &x.against {
        Some(a) => format!("Goal: {}.", goal_words(a)),
        None if t.unread.contains(&Part::Goals) => "The goals could not be read now.".to_owned(),
        None => "No goal set.".to_owned(),
    });
    out.push(
        match x.standing {
            Standing::None => "",
            Standing::Better => "Better than the goal.",
            Standing::Close => "The goal is inside this range: too close to call.",
            Standing::Worse => "Worse than the goal.",
        }
        .to_owned(),
    );
    out.retain(|s| !s.is_empty());
    out.join(" ")
}

/// What a share is made of. With anonymous users the same person counts
/// once a day, which is said instead of a number of people.
fn counted(m: FeatureMeasure, t: &Trend, k: i64, of: i64) -> String {
    let users = t.users.as_ref().and_then(|u| u.value).unwrap_or(0.0) as i64;
    let what = match m {
        FeatureMeasure::Used if k != users => return "Each person counts once a day.".to_owned(),
        FeatureMeasure::Finished if of != users => {
            return "Each person counts once a day.".to_owned();
        }
        FeatureMeasure::Used | FeatureMeasure::Finished => ("person", "people"),
        FeatureMeasure::Errors => ("session", "sessions"),
        FeatureMeasure::Performance => ("visit measured", "visits measured"),
    };
    let what = if of == 1 { what.0 } else { what.1 };
    format!("{} of {} {what}.", compact(k), compact(of))
}

/// Where people struggle on it, from its recorded sessions.
fn struggle(pid: &str, health: Option<&FeatureHealth>) -> Markup {
    // The groups and the sessions they come from, when they were read.
    let found = health.filter(|h| h.frictions_note.is_some()).map(|h| {
        (
            h.frictions.as_slice(),
            h.measures.struggle.map_or(0, |s| s.0),
        )
    });
    html! {
        section.card aria-labelledby="struggle-h" {
            div.section-head {
                div.title-row {
                    h2 #struggle-h { "Where people struggle" }
                    (bubble("struggle-about", "this list", html! {
                        "The sessions it touched, out of the recorded ones of the last " (FRICTION_DAYS) " days. The arrow is how their share of the sessions on that page moved against the " (FRICTION_DAYS) " days before: flat when nothing clearly changed, absent when nothing was recorded then."
                    }))
                }
                span.muted.small { "Last " (FRICTION_DAYS) " days" }
            }
            @match found {
                None => p.muted { "The recordings could not be read right now. Reload the page in a moment." },
                Some((_, 0)) => p.muted { "No recorded session used it in the last " (FRICTION_DAYS) " days." },
                Some(([], n)) => p.muted {
                    "Nothing found in the " (compact(n as i64)) " recorded session" @if n != 1 { "s" } " of the last " (FRICTION_DAYS) " days."
                },
                Some((groups, _)) => ul.fv-frictions role="list" {
                    @for g in groups.iter().take(MAX_GROUPS) { li { (friction(pid, g)) } }
                },
            }
        }
    }
}

fn friction(pid: &str, g: &Group) -> Markup {
    let n = g.examples.len();
    html! {
        span.fv-n { strong.num { (compact(g.sessions as i64)) } span.sr-only { @if g.sessions == 1 { " session: " } @else { " sessions: " } } }
        span.fv-change { (friction_change(g)) }
        span.fv-what {
            span { (crate::struggle::what(g)) }
            code { (g.page.as_deref().unwrap_or(BEFORE_FIRST_PAGE)) }
        }
        @if n > 0 {
            span.fv-watch {
                span aria-hidden="true" { (icon("play")) "Watch" }
                @for (i, e) in g.examples.iter().enumerate() {
                    a href=(crate::struggle::example_href(pid, e)) aria-label={ "Watch session " (i + 1) " of " (n) } { (i + 1) }
                }
            }
        }
    }
}

/// How the share of its page's sessions moved.
fn friction_change(g: &Group) -> Markup {
    let Some(was) = g.before.share else {
        return html! { span.sr-only { "No recording before. " } };
    };
    if g.before.sessions == 0 {
        return html! { span.fv-new { "New" } };
    }
    let clear = g
        .interval
        .is_some_and(|(low, high)| low > 0.0 || high < 0.0);
    let change = Some(Change { before: was, clear });
    html! { span title=(change_words(g.share, change)) { (trend_arrow(g.share, change)) } }
}

/// The performance of its pages, the slowest first.
fn pages(health: Option<&FeatureHealth>) -> Markup {
    let unread = |h: &FeatureHealth| {
        h.unread.contains(&Unread::Performance)
            || (h.pages.is_empty() && h.unread.contains(&Unread::Pages))
    };
    html! {
        section.card.fv-pages aria-labelledby="its-pages-h" {
            div.title-row {
                h2 #its-pages-h { "Performance of its pages" }
                (bubble("its-pages-about", "this list", html! {
                    "The share of the visits of the last " (DAYS) " days that load fast, react fast and stay still on each page. The page whose main content takes longest to show comes first. The line under a slow one says what weighs most in its slow loads."
                }))
            }
            @match health {
                Some(h) if !unread(h) => {
                    @if h.pages.is_empty() { p.muted { "No page seen in the last " (DAYS) " days." } }
                    @for p in &h.pages { (page(p)) }
                }
                _ => p.muted { "Its pages could not be read right now. Reload the page in a moment." },
            }
        }
    }
}

fn page(p: &PageHealth) -> Markup {
    let Some(share) = p.performance.as_ref().and_then(|v| v.share) else {
        return html! {
            div.bd-row { span.bd-top { span.bd-name { (p.path) } span.muted.small { "Not measured" } } }
        };
    };
    breakdown_row(&Breakdown {
        name: &p.path,
        fill: share,
        number: &pct(share),
        note: &heaviest(p).unwrap_or_default(),
        tone: Tone::Use,
        href: None,
    })
}

/// "1.3 s of its 2.9 s loading is the server": the part that weighs most in
/// its slow loads, as a number.
fn heaviest(p: &PageHealth) -> Option<String> {
    let c = p.cause.as_ref()?;
    let what = match c.cause {
        "server" => "the server",
        "connection" => "the connection",
        "redirects" => "redirects",
        "first_byte" => "the wait for the first answer",
        "load" => "the wait before the main content is asked for",
        "heavy" => "the download of the main content",
        "render" => "the wait before the main content is drawn",
        _ => return None,
    };
    let secs = |ms: f64| openlens_engine::vitals::show("LCP", ms);
    Some(format!(
        "{} of its {} loading is {what}",
        secs(c.part_ms?),
        secs(c.load_ms?)
    ))
}

/// Who uses it, by role, and what they said of it.
fn people(pid: &str, health: Option<&FeatureHealth>) -> Markup {
    html! {
        section.card aria-labelledby="who-h" {
            div.title-row {
                h2 #who-h { "Who uses it" }
                (bubble("who-about", "this list", html! {
                    "The share of the active people of each role who used it, over the last " (DAYS) " days."
                }))
            }
            @match health {
                None => p.muted { "Its people could not be read right now. Reload the page in a moment." },
                Some(h) => {
                    @if h.unread.contains(&Unread::Roles) {
                        p.muted { "Its use per role could not be read right now." }
                    } @else if h.roles.is_empty() {
                        p.muted { "No role known among its people in the last " (DAYS) " days." }
                    }
                    @for r in &h.roles {
                        (breakdown_row(&Breakdown {
                            name: &r.role,
                            fill: r.share.unwrap_or(0.0),
                            number: &r.share.map_or_else(|| "—".to_owned(), pct),
                            note: "",
                            tone: Tone::Use,
                            href: None,
                        }))
                    }
                    @if let Some(m) = h.measures.mood.as_ref().filter(|m| m.answers > 0) {
                        p.fv-said {
                            span.muted { "How people feel on its pages: " }
                            (compact(m.great)) " great, " (compact(m.okay)) " okay, " (compact(m.not_great)) " not great"
                        }
                    }
                    (said(pid, h))
                }
            }
        }
    }
}

/// Their rating, and the latest text for who may read it.
fn said(pid: &str, h: &FeatureHealth) -> Markup {
    let Some(x) = &h.measures.feedback else {
        return html! { p.fv-said.muted { "What people said could not be read right now." } };
    };
    if x.total + x.texts == 0 {
        return html! { p.fv-said.muted { "No feedback in the last " (DAYS) " days." } };
    }
    html! {
        p.fv-said {
            @if let Some(mean) = x.mean {
                strong { (format!("{mean:.1}")) " of 5" }
                span.muted { " from " (compact(x.rated)) @if x.rated == 1 { " rating" } @else { " ratings" } ". " }
            } @else if x.total > 0 {
                span.muted { (compact(x.total)) @if x.total == 1 { " feedback" } @else { " feedbacks" } ", without a rating. " }
            }
            @if x.texts > 0 {
                span.muted { (compact(x.texts)) @if x.total > 0 { " other" } @if x.texts == 1 { " text. " } @else { " texts. " } }
            }
            @if let Some(text) = &x.latest {
                span.muted { "The latest: " } "“" (text) "” "
            } @else if !crate::shell::viewer_is_admin() {
                span.muted { "Only admins read what users wrote. " }
            }
            a href={ "/p/" (url_enc(pid)) "/feedback?feature=" (url_enc(&h.feature)) "&env=" (url_enc(&h.environment)) } { "All its feedback" }
        }
    }
}

/// The decisions that wait about it; nothing when none does.
fn decisions(pid: &str, name: &str, waiting: Option<usize>) -> Markup {
    html! {
        @if waiting != Some(0) {
            section.card.fv-decisions aria-label="Decisions" {
                @match waiting {
                    Some(1) => strong { "1 decision about " (name) " waits" },
                    Some(n) => strong { (n) " decisions about " (name) " wait" },
                    None => span.muted { "The decisions about it could not be read right now." },
                }
                a href={ "/p/" (url_enc(pid)) "/actions" } { "Next actions" }
            }
        }
    }
}

#[cfg(test)]
#[path = "feature_overview_tests.rs"]
mod tests;
