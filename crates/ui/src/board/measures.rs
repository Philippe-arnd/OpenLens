//! The first card of Home (#1314): four measures as tiles, and under them
//! the chart of the one chosen with what explains it. The tiles are radio
//! buttons and the page holds the four panels: the stylesheet shows the
//! panel of the one checked, without a script. Where it cannot, the four
//! show, one under the other.
//!
//! The colour of a measure is how it stands against its goal, as the engine
//! says it. Without a goal it has none.

use super::states::{self, State};
use crate::draw::Tone;
use crate::feature_line::{Breakdown, breakdown_row};
use crate::glossary::bubble;
use crate::measure::{Chart, Day, Figure, GoalLine, Release, Tile, TileAct, big_chart, tile};
use crate::*;
use openlens_engine::goals::{GoalStanding, Standing};
use openlens_engine::{BoardBlock, ErrorFact, vitals_guide};

/// A day of a measure, and the same day of the period before.
struct Point {
    day: String,
    value: Option<f64>,
    before: Option<f64>,
}

impl Point {
    /// Each day of `now`, beside that of `before` at the same place. Two
    /// periods of different lengths are not set side by side.
    fn pairs<T>(
        now: &[T],
        before: &[T],
        day: impl Fn(&T) -> String,
        value: impl Fn(&T) -> Option<f64>,
    ) -> Vec<Self> {
        let before = if before.len() == now.len() {
            before
        } else {
            &[]
        };
        now.iter()
            .enumerate()
            .map(|(i, d)| Self {
                day: day(d),
                value: value(d),
                before: before.get(i).and_then(&value),
            })
            .collect()
    }
}

/// One of the four measures.
struct Measure<'a> {
    /// Its value in `?m=`, and the end of its ids.
    key: &'static str,
    icon: &'static str,
    name: &'static str,
    state: State,
    goal: Option<&'a GoalStanding>,
    points: Vec<Point>,
    /// Its values are counts, not shares.
    count: bool,
    /// What it is, behind the ⓘ.
    about: String,
    /// What explains it, under the chart.
    more: Markup,
    /// Why there is no curve, when nothing else says it.
    no_curve: Option<&'static str>,
    /// Its page and the words of the link.
    link: (&'static str, &'static str),
}

fn share(v: f64) -> String {
    pct(v)
}

fn count(v: f64) -> String {
    compact(v.round() as i64)
}

impl Measure<'_> {
    fn standing(&self) -> Standing {
        self.goal.map_or(Standing::None, |g| g.standing)
    }

    fn show(&self) -> fn(f64) -> String {
        if self.count { count } else { share }
    }

    /// The goal's target: "8% or less".
    fn target(&self, g: &GoalStanding) -> String {
        let limit = if self.count {
            count(g.target)
        } else {
            crate::goals::kpi_limit(g.target, true)
        };
        let side = if g.higher_is_better { "more" } else { "less" };
        format!("{limit} or {side}")
    }

    /// The goal in words, and how the value stands against it.
    fn goal_words(&self) -> String {
        let Some(g) = self.goal else {
            return if shared() {
                "No goal set.".to_owned()
            } else {
                "No goal set. Set one to see this number in colour.".to_owned()
            };
        };
        let now = (self.show())(g.value);
        let between = g
            .range
            .map(|r| format!(", between {} and {}", pct(r.low), pct(r.high)))
            .unwrap_or_default();
        let stands = match g.standing {
            Standing::None => "",
            Standing::Close => " The goal is inside this range: too close to call.",
            Standing::Better => " Better than the goal.",
            Standing::Worse => " Worse than the goal.",
        };
        format!("Goal: {}. Now {now}{between}.{stands}", self.target(g))
    }

    fn tile(&self, open: bool) -> Markup {
        let days: Vec<Option<f64>> = self.points.iter().map(|p| p.value).collect();
        let says = self.state.says();
        let figure = match &self.state {
            State::Value { now, before } => Figure::Value {
                now: now.as_str(),
                before: before.as_deref(),
            },
            _ => Figure::Says(says.as_deref().unwrap_or_default()),
        };
        tile(&Tile {
            icon: self.icon,
            name: self.name,
            figure,
            standing: self.standing(),
            days: &days,
            act: TileAct::Pick {
                id: &format!("m-{}", self.key),
                group: "m",
                value: self.key,
                checked: open,
            },
        })
    }

    fn panel(&self, pid: &str, f: &Filters, b: &Board) -> Markup {
        let days: Vec<Day<'_>> = self
            .points
            .iter()
            .map(|p| Day {
                day: &p.day,
                value: p.value,
                before: p.before,
            })
            .collect();
        let before = if days.len() == 1 {
            "The day before".to_owned()
        } else {
            format!("{} days before", days.len())
        };
        let words = self.goal.map(|g| self.target(g));
        let releases: Vec<Release<'_>> = b
            .window
            .as_ref()
            .map_or(b.newest_releases.as_slice(), |w| {
                w.releases_in_window.as_slice()
            })
            .iter()
            .filter_map(|r| {
                Some(Release {
                    day: r.first_seen.get(..10)?,
                    name: &r.release,
                })
            })
            .collect();
        html! {
            section.mpanel id={ "p-" (self.key) } aria-labelledby={ "h-" (self.key) } {
                div.title-row {
                    h2 id={ "h-" (self.key) } { (self.name) ", per day" } // no_detail: the link beside it opens its page
                    (bubble(&format!("about-{}", self.key), self.name, html! { (self.about) " " (self.goal_words()) }))
                    @if !shared() {
                        a.small.mlink href=(detail_url(pid, self.link.0, f)) { (self.link.1) }
                    }
                }
                @if let Some(line) = self.state.line() { p.muted role="status" { (line) } }
                @if !days.is_empty() {
                    (big_chart(&Chart {
                        name: self.name,
                        days: &days,
                        before: &before,
                        show: &self.show(),
                        whole: self.count,
                        goal: self.goal.zip(words.as_deref()).map(|(g, words)| GoalLine { target: g.target, words }),
                        standing: self.standing(),
                        releases: &releases,
                    }))
                } @else if self.state.line().is_none() {
                    @if let Some(why) = self.no_curve { p.muted { (why) } }
                }
                (self.more)
            }
        }
    }
}

/// A title over rows, and one muted sentence; nothing without a row.
fn rows(title: &str, rows: &[Markup], note: Option<&str>) -> Markup {
    html! {
        @if !rows.is_empty() {
            div.mrows {
                h3 { (title) }
                @for r in rows { (r) }
                @if let Some(n) = note { p.muted.small { (n) } }
            }
        }
    }
}

/// One of the rows: `share` of the bar, its number and a muted line.
fn row(name: &str, share: f64, number: &str, note: &str, tone: Tone) -> Markup {
    breakdown_row(&Breakdown {
        name,
        fill: share,
        number,
        note,
        tone,
        href: None,
    })
}

/// "1 person", "41 people".
pub(super) fn people(n: i64) -> String {
    if n == 1 {
        "1 person".to_owned()
    } else {
        format!("{} people", compact(n))
    }
}

/// Why no curve is drawn, when it is not that it could not be read.
fn no_curve(b: &Board) -> &'static str {
    let long = b
        .window
        .as_ref()
        .is_some_and(|w| w.days > openlens_engine::board_curves::MAX_DAYS);
    if long {
        "Days are drawn for a period of up to 31 days. Pick a shorter one to see them."
    } else {
        "No day to draw yet."
    }
}

/// Who is new, back or gone.
fn movement(b: &Board) -> Markup {
    if super::few_people(b) {
        return html! {};
    }
    let Some(m) = &b.movement else {
        return states::unread(b, BoardBlock::Movement);
    };
    let p = &m.people;
    let days = b.window.as_ref().map_or(0, |w| w.days);
    let these = if days > 1 {
        format!("these {days} days")
    } else {
        "this period".to_owned()
    };
    let away = if days > 1 {
        format!("Away for {days} days or more")
    } else {
        "Not here in the period before".to_owned()
    };
    let most = p.active.max(p.before) as f64;
    let part = |n: i64| n as f64 / most;
    let title = format!("From {} to {}", compact(p.before), people(p.active));
    let all = [
        row(
            "New",
            part(p.new),
            &format!("+{}", compact(p.new)),
            &format!("First visit in {these}"),
            Tone::Better,
        ),
        row(
            "Back",
            part(p.back),
            &format!("+{}", compact(p.back)),
            &away,
            Tone::Better,
        ),
        row(
            "Left",
            part(p.left),
            &format!("−{}", compact(p.left)),
            &format!("Here before, not in {these}"),
            Tone::Lost,
        ),
    ];
    rows(&title, &all, m.note)
}

fn active(b: &Board) -> Measure<'_> {
    let (now, before) = match &b.window {
        Some(w) => (
            w.current.users,
            w.previous
                .as_ref()
                .filter(|p| p.sessions.count > 0)
                .map(|p| compact(p.users)),
        ),
        None => (b.users.mau, None),
    };
    let points = b.curves.as_ref().map_or_else(Vec::new, |c| {
        Point::pairs(
            c.current(),
            c.previous(),
            |d| d.day.clone(),
            |d| Some(d.users as f64),
        )
    });
    // With anonymous users a period has no total of people (D-322).
    let about = if b.population.is_some() {
        "Different people who used the app, each day. The number of the tile is an average day."
    } else {
        "Different people who used the app, each day. The tile counts each of them once."
    };
    Measure {
        key: "people",
        icon: "people",
        name: "Active people",
        state: State::Value {
            now: compact(now),
            before,
        },
        goal: b.against_goal("active_people"),
        points,
        count: true,
        about: about.to_owned(),
        more: html! { (states::unread(b, BoardBlock::Curves)) (movement(b)) },
        no_curve: (!b.is_unread(BoardBlock::Curves)).then(|| no_curve(b)),
        link: ("/audience", "Audience"),
    }
}

/// Where the people who left were last seen, against those who stayed.
fn last_places(c: &openlens_engine::ChurnLine) -> Markup {
    let Some(d) = &c.daily else {
        return html! {};
    };
    let left = d.days.last().map_or(0, |d| d.churned);
    let all: Vec<Markup> = d
        .places
        .iter()
        .map(|p| {
            let stayed = p
                .share_stayed
                .map(|s| format!(". Of those who stayed, {}", pct(s)))
                .unwrap_or_default();
            let note = format!("{}{stayed}", people(p.people));
            row(&p.name, p.share, &pct(p.share), &note, Tone::Lost)
        })
        .collect();
    let title = if left == 1 {
        "Where the 1 person who left was last seen".to_owned()
    } else {
        format!("Where the {} who left were last seen", people(left))
    };
    let note = "Only people measured in detail can be followed. These numbers count them alone.";
    rows(&title, &all, d.in_detail_only.then_some(note))
}

fn churn(b: &Board) -> Measure<'_> {
    let line = b.churn.as_ref();
    let daily = line.and_then(|c| c.daily.as_ref());
    let window = line.map_or(14, |c| c.window);
    let points = daily.map_or_else(Vec::new, |d| {
        Point::pairs(&d.days, &d.before, |d| d.day.clone(), |d| d.churn_rate)
    });
    Measure {
        key: "churn",
        icon: "user-minus",
        name: "Churn",
        state: states::churn(b),
        goal: b.against_goal("churn"),
        points,
        count: false,
        about: format!(
            "Of the people active at the start, the share gone for {window} days or more. The number is that of the last day that is over, and the curve always shows the last 28."
        ),
        more: line.map(last_places).unwrap_or_default(),
        no_curve: None,
        link: ("/churn", "Churn"),
    }
}

/// What is known of an error, in words.
fn fact(f: &ErrorFact) -> String {
    match f {
        ErrorFact::LastSeen { day, .. } => format!("Last seen on {}", states::day(day)),
        ErrorFact::SinceBefore { day } => format!("Since before {}", states::day(day)),
        ErrorFact::NewIn { .. } | ErrorFact::Since { .. } => f.words(),
    }
}

/// The three most frequent errors. A shared page has none: their text and
/// their place are the app's.
fn top_errors(b: &Board) -> Markup {
    if shared() {
        return html! {};
    }
    let Some(t) = &b.top_errors else {
        return states::unread(b, BoardBlock::TopErrors);
    };
    let all: Vec<Markup> = t
        .groups
        .iter()
        .map(|e| {
            let note = e.fact.as_ref().map_or_else(
                || e.message.clone(),
                |f| format!("{}. {}", e.message.trim_end_matches('.'), fact(f)),
            );
            // The name people gave the feature, not its key.
            let named = b.features.iter().find(|u| u.key == e.place);
            row(
                named.and_then(|u| u.name.as_deref()).unwrap_or(&e.place),
                e.sessions as f64 / t.sessions.max(1) as f64,
                &compact(e.sessions),
                &note,
                Tone::Use,
            )
        })
        .collect();
    let title = if t.sessions == 1 {
        "Most frequent, in the 1 session with an error".to_owned()
    } else {
        format!(
            "Most frequent, of the {} sessions with an error",
            compact(t.sessions)
        )
    };
    rows(&title, &all, None)
}

fn errors(b: &Board) -> Measure<'_> {
    let before = b
        .window
        .as_ref()
        .and_then(|w| w.previous.as_ref())
        .filter(|p| p.sessions.count > 0)
        .map(|p| pct(p.sessions.error_rate));
    let state = if b.sessions.count > 0 {
        State::Value {
            now: pct(b.sessions.error_rate),
            before,
        }
    } else {
        State::Nobody("No session yet")
    };
    let points = b.curves.as_ref().map_or_else(Vec::new, |c| {
        Point::pairs(
            c.current(),
            c.previous(),
            |d| d.day.clone(),
            openlens_engine::CurveDay::error_rate,
        )
    });
    Measure {
        key: "errors",
        icon: "alert",
        name: "Sessions with errors",
        state,
        goal: b.against_goal("error_rate"),
        points,
        count: false,
        about: "Share of sessions that met at least one error.".to_owned(),
        more: html! { (states::unread(b, BoardBlock::Curves)) (top_errors(b)) },
        no_curve: (!b.is_unread(BoardBlock::Curves)).then(|| no_curve(b)),
        link: ("/errors", "Errors"),
    }
}

/// Loading, reaction and stability, each on its own.
fn vitals(p: &openlens_engine::performance::Performance) -> Markup {
    let all: Vec<Markup> = p
        .vitals
        .iter()
        .filter_map(|v| {
            let name = match v.name {
                "LCP" => "Loading",
                "INP" => "Reaction",
                _ => "Stability",
            };
            let good = openlens_engine::vitals::show(v.name, vitals_guide(v.name)?.good);
            let share = v.visits.share?;
            let p75 = v
                .p75
                .map(|p| {
                    let p = openlens_engine::vitals::show(v.name, p);
                    format!("{p} or less for 3 visits in 4. ")
                })
                .unwrap_or_default();
            let note = format!("{p75}Good: {good} or less.");
            Some(row(name, share, &pct(share), &note, Tone::Use))
        })
        .collect();
    let of = if p.now.visits == 1 {
        "Of the 1 visit that sent a measure.".to_owned()
    } else {
        format!(
            "Of the {} visits that sent a measure.",
            compact(p.now.visits)
        )
    };
    rows("Visits that do well on each", &all, Some(&of))
}

fn performance(b: &Board) -> Measure<'_> {
    let read = b.performance.as_ref();
    let value = read.and_then(|p| {
        let before = p.before.as_ref().and_then(|v| v.share).map(pct);
        Some((pct(p.now.share?), before))
    });
    let points = read.map_or_else(Vec::new, |p| {
        // The days of the curves: the period, after as many before it.
        let days = b
            .curves
            .as_ref()
            .map_or(p.daily.len(), |c| c.days)
            .min(p.daily.len());
        let (before, now) = p.daily.split_at(p.daily.len() - days);
        Point::pairs(now, before, |d| d.day.clone(), |d| d.visits.share)
    });
    Measure {
        key: "performance",
        icon: "gauge",
        name: "Performance",
        state: states::of(b, BoardBlock::Performance, value, "No visit measured yet"),
        goal: b.against_goal("performance"),
        points,
        count: false,
        about: "Share of visits where every page loads fast (main content), reacts fast (a click) and stays still (no layout shift), by the public Web Vitals limits. It counts visits: the Pages screen counts page loads.".to_owned(),
        more: read.map(vitals).unwrap_or_default(),
        no_curve: Some(no_curve(b)),
        link: ("/pages", "Pages"),
    }
}

/// The card: the tiles, then a panel each. `open` is the measure asked for
/// in the address; without one of the four, the first.
pub(super) fn measures(pid: &str, f: &Filters, b: &Board, open: Option<&str>) -> Markup {
    let mut all = vec![active(b)];
    // On a share link, a rate made from one or two people tells about them.
    if !super::few_people(b) {
        all.push(churn(b));
    }
    all.push(errors(b));
    all.push(performance(b));
    let open = open
        .filter(|o| all.iter().any(|m| m.key == *o))
        .unwrap_or("people");
    html! {
        div.card.measures {
            div.mtiles role="radiogroup" aria-label="The measure to show" {
                @for m in &all { (m.tile(m.key == open)) }
            }
            @for m in &all { (m.panel(pid, f, b)) }
        }
    }
}
