//! A measure of UI v4 (#1300): its tile, its small curve and its big chart,
//! as plain SVG made by the server. Any page may use them: they know no
//! board and read nothing.
//!
//! The colour is how the measure stands against its goal, as the engine
//! says it ([`Standing`]); an icon and words repeat it. A day without a
//! value is a gap, never a zero. Lengths are SVG attributes in percent, so
//! a chart keeps its text at one size on a phone.

use maud::{Markup, html};
use openlens_engine::goals::Standing;

use crate::draw::{Tone, n1, percent, ratio};
use crate::icon;

/// What a tile says in the place of its number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Figure<'a> {
    /// The value now and the one before, as written.
    Value {
        /// "6.4%".
        now: &'a str,
        /// "7.1%"; none when the period before is not known.
        before: Option<&'a str>,
    },
    /// No value, and why, in a few words: "Being counted".
    Says(&'a str),
}

/// What a tile does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TileAct<'a> {
    /// It shows its chart: a radio button of the group `group`, so the
    /// arrow keys move between tiles and no script is needed. The page shows
    /// the panel of the one that is `:checked`.
    Pick {
        /// The radio button's id.
        id: &'a str,
        /// The name the tiles of one card share.
        group: &'a str,
        /// The value of this one.
        value: &'a str,
        /// The one shown first.
        checked: bool,
    },
    /// It leads to a page.
    Link(&'a str),
    /// A link too, whose chart is the one shown.
    Shown(&'a str),
    /// Nothing.
    Still,
}

/// A measure as a tile.
#[derive(Debug, Clone, Copy)]
pub struct Tile<'a> {
    /// Its icon ([`crate::icon`] name).
    pub icon: &'a str,
    /// Its name.
    pub name: &'a str,
    /// Its number.
    pub figure: Figure<'a>,
    /// Against its goal.
    pub standing: Standing,
    /// Its value on each day of the period.
    pub days: &'a [Option<f64>],
    /// What it does.
    pub act: TileAct<'a>,
}

/// The tile of a measure: icon, name, state, number, the number before, and
/// the small curve of the period.
#[must_use]
pub fn tile(t: &Tile<'_>) -> Markup {
    let tone = Tone::from(t.standing);
    let class = format!("mtile {}", tone.class());
    let inside = html! {
        span.mt-head {
            span.mt-chip { (icon(t.icon)) }
            span.mt-name { (t.name) }
            span.sr-only { ": " }
            @if t.standing != Standing::None {
                span.mt-state { (icon(tone.icon())) span.sr-only { (t.standing.label()) ", " } }
            }
        }
        span.mt-fig {
            @match t.figure {
                Figure::Value { now, before } => {
                    strong.num { (now) }
                    @if let Some(b) = before { " " span.muted.small { (b) " before" } }
                }
                Figure::Says(words) => span.muted { (words) },
            }
        }
        (small_curve(t.days))
    };
    html! {
        @match t.act {
            TileAct::Pick { id, group, value, checked } => label class=(class) for=(id) {
                input.sr-only type="radio" id=(id) name=(group) value=(value) checked[checked];
                (inside)
            },
            TileAct::Link(href) => a class=(class) href=(href) { (inside) },
            TileAct::Shown(href) => a class=(class) href=(href) aria-current="true" { (inside) },
            TileAct::Still => div class=(class) { (inside) },
        }
    }
}

/// A value that can be drawn; the bound keeps the arithmetic finite.
fn drawn(v: Option<f64>) -> Option<f64> {
    v.filter(|v| v.is_finite() && v.abs() < 1e15)
}

/// The runs of days with a value: a day without one breaks the line.
fn runs(points: &[Option<f64>]) -> Vec<Vec<(usize, f64)>> {
    let mut out: Vec<Vec<(usize, f64)>> = Vec::new();
    let mut open = false;
    for (i, p) in points.iter().enumerate() {
        let Some(v) = drawn(*p) else {
            open = false;
            continue;
        };
        match out.last_mut().filter(|_| open) {
            Some(run) => run.push((i, v)),
            None => out.push(vec![(i, v)]),
        }
        open = true;
    }
    out
}

/// The points of a line, one unit of width per day. A day alone is written
/// twice: a line without a length draws the round end of its stroke, a dot.
fn line(run: &[(usize, f64)], y: impl Fn(f64) -> f64) -> String {
    let mut at: Vec<String> = run
        .iter()
        .map(|(i, v)| format!("{},{}", n1(*i as f64 + 0.5), n1(y(*v))))
        .collect();
    if at.len() == 1 {
        at.extend(at.clone());
    }
    at.join(" ")
}

/// The lowest and the highest of the values.
fn ends(values: impl Iterator<Item = f64>) -> Option<(f64, f64)> {
    values.fold(None, |e, v| {
        Some(e.map_or((v, v), |(lo, hi): (f64, f64)| (lo.min(v), hi.max(v))))
    })
}

/// The small curve of a period, 34 px high, on its own scale. It is
/// decoration: the number beside it says the value.
#[must_use]
pub fn small_curve(days: &[Option<f64>]) -> Markup {
    let ends = ends(days.iter().filter_map(|v| drawn(*v)));
    let y = |v: f64| match ends {
        Some((lo, hi)) if hi > lo => 30.0 - 26.0 * ratio(v - lo, hi - lo),
        _ => 17.0,
    };
    html! {
        svg.mcurve width="100%" height="34" viewBox={ "0 0 " (days.len().max(1)) " 34" } preserveAspectRatio="none" aria-hidden="true" focusable="false" {
            @for r in runs(days) { polyline points=(line(&r, y)) {} }
        }
    }
}

/// One day of [`big_chart`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Day<'a> {
    /// `YYYY-MM-DD`.
    pub day: &'a str,
    /// Its value; none for a day not measured.
    pub value: Option<f64>,
    /// The value of the same day of the period before.
    pub before: Option<f64>,
}

/// A release, drawn on the day it was first seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Release<'a> {
    /// `YYYY-MM-DD`.
    pub day: &'a str,
    /// "v2.4".
    pub name: &'a str,
}

/// The goal of a chart.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GoalLine<'a> {
    /// Its target, on the scale of the values.
    pub target: f64,
    /// The target in words: "8% or less".
    pub words: &'a str,
}

/// A measure day by day.
#[derive(Clone, Copy)]
pub struct Chart<'a> {
    /// The measure: "Active people".
    pub name: &'a str,
    /// One entry per day, in order.
    pub days: &'a [Day<'a>],
    /// What the dashed line is: "28 days before"; empty when there is none.
    pub before: &'a str,
    /// How a value is written; the axis uses it too.
    pub show: &'a dyn Fn(f64) -> String,
    /// The values are counts: the axis has whole numbers only.
    pub whole: bool,
    /// Its goal, when the owner set one.
    pub goal: Option<GoalLine<'a>>,
    /// Against that goal.
    pub standing: Standing,
    /// The releases of the period; those of other days are left out.
    pub releases: &'a [Release<'a>],
}

/// The drawing, in pixels: its height, the top and the foot of the values.
const HEIGHT: f64 = 190.0;
const TOP: f64 = 30.0;
const FLOOR: f64 = 166.0;

/// The axis: its lowest and highest values and the step between two lines.
/// It holds zero, every value and the goal, however far the goal is.
fn axis(c: &Chart<'_>) -> (f64, f64, f64) {
    let values = c
        .days
        .iter()
        .flat_map(|d| [d.value, d.before])
        .chain([c.goal.map(|g| g.target)])
        .filter_map(drawn)
        .chain([0.0]);
    let (lo, hi) = ends(values).unwrap_or((0.0, 0.0));
    let raw = if hi > lo { (hi - lo) / 4.0 } else { 0.25 };
    let size = 10f64.powf(raw.log10().floor());
    let mut step = [1.0, 2.0, 2.5, 5.0, 10.0]
        .into_iter()
        .map(|k| k * size)
        .find(|s| *s >= raw)
        .unwrap_or(raw);
    if c.whole {
        step = step.max(1.0).ceil();
    }
    let low = (lo / step).floor() * step;
    let high = ((hi / step).ceil() * step).max(low + step);
    (low, high, step)
}

/// The releases of the chart, those of near days together: two names never
/// lie on top of each other.
struct Group<'a> {
    /// The days with a release; the label is on the first.
    days: Vec<usize>,
    names: Vec<&'a str>,
}

fn groups<'a>(c: &Chart<'a>) -> Vec<Group<'a>> {
    // A label takes about a third of a phone.
    let near = c.days.len().div_ceil(3);
    let mut out: Vec<Group<'a>> = Vec::new();
    for (i, d) in c.days.iter().enumerate() {
        let names: Vec<&str> = releases_of(c, d.day).collect();
        if names.is_empty() {
            continue;
        }
        let last = out
            .last_mut()
            .filter(|g| g.days.first().is_some_and(|f| i - f < near));
        match last {
            Some(g) => {
                g.days.push(i);
                g.names.extend(names);
            }
            None => out.push(Group {
                days: vec![i],
                names,
            }),
        }
    }
    out
}

fn releases_of<'a>(c: &Chart<'a>, day: &str) -> impl Iterator<Item = &'a str> {
    c.releases
        .iter()
        .filter(move |r| r.day == day)
        .map(|r| r.name)
}

/// The label of a group: a name, cut when it is long (the table has it
/// whole), or how many releases.
fn release_label(names: &[&str]) -> String {
    match names {
        [one] if one.chars().count() > 12 => {
            format!("{}…", one.chars().take(11).collect::<String>())
        }
        [one] => (*one).to_owned(),
        many => format!("{} releases", many.len()),
    }
}

/// A day in words: "28 Dec".
pub(crate) fn day_words(day: &str, format: &str) -> String {
    chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d")
        .map_or_else(|_| day.to_owned(), |d| d.format(format).to_string())
}

/// The sentence of a chart: the measure, its first and last values, the
/// goal, and how the period stands against it.
fn sentence(c: &Chart<'_>, line_name: &str) -> String {
    let measured = || {
        c.days
            .iter()
            .filter_map(|d| drawn(d.value).map(|v| (d.day, v)))
    };
    let said = |(day, v): (&str, f64)| format!("{} on {}", (c.show)(v), day_words(day, "%-d %B"));
    let mut out = match (measured().next(), measured().next_back()) {
        (Some(first), Some(last)) if first.0 != last.0 => {
            format!("{}: from {} to {}.", c.name, said(first), said(last))
        }
        (Some(only), _) => format!("{}: {}.", c.name, said(only)),
        _ => format!("{}: no day measured.", c.name),
    };
    if let Some(g) = c.goal {
        out.push_str(&format!(" {line_name}: {}.", g.words));
        if c.standing != Standing::None {
            out.push_str(&format!(" The period is {}.", c.standing.label()));
        }
    }
    out
}

/// The chart of a measure: one point per day, the period before as a dashed
/// line, the goal and the releases as lines with their label, a dot on the
/// last value, and a box per day on hover. A table under it, closed, holds
/// every number: nothing is on hover only.
#[must_use]
pub fn big_chart(c: &Chart<'_>) -> Markup {
    chart(c, "Goal")
}

/// The same drawing for an alert rule: its line is the limit of the rule,
/// not a goal.
#[must_use]
pub fn limit_chart(c: &Chart<'_>) -> Markup {
    chart(c, "Limit")
}

/// The drawing; `line_name` is what its horizontal line is.
fn chart(c: &Chart<'_>, line_name: &str) -> Markup {
    let value: Vec<Option<f64>> = c.days.iter().map(|d| d.value).collect();
    let before: Vec<Option<f64>> = c.days.iter().map(|d| d.before).collect();
    let (now, prev) = (runs(&value), runs(&before));
    if now.is_empty() && prev.is_empty() {
        return html! { p.muted { "No day measured yet." } };
    }
    let (low, high, step) = axis(c);
    let y = |v: f64| FLOOR - (FLOOR - TOP) * ratio(v - low, high - low);
    let lines = ((high - low) / step).round().min(12.0) as usize;
    let n = c.days.len();
    let x = |i: usize| (i as f64 + 0.5) / n as f64;
    let every = n.div_ceil(4);
    let last = now.last().and_then(|r| r.last()).copied();
    html! {
        div class={ "mchart " (Tone::from(c.standing).class()) } {
            @if !prev.is_empty() {
                p.mlegend { svg width="18" height="8" aria-hidden="true" focusable="false" { line.prev x1="0" x2="18" y1="4" y2="4" {} } (c.before) }
            }
            div.mplot {
                svg.maxis width="44" height=(HEIGHT) aria-hidden="true" focusable="false" {
                    @for k in 0..=lines {
                        @let v = low + step * k as f64;
                        text x="36" y=(n1(y(v) + 4.0)) text-anchor="end" { ((c.show)(v)) }
                    }
                }
                svg.mdays width="100%" height=(HEIGHT) role="img" aria-label=(sentence(c, line_name)) {
                    @for k in 0..=lines {
                        @let at = n1(y(low + step * k as f64));
                        line.grid x1="0" x2="100%" y1=(at) y2=(at) {}
                    }
                    @for g in groups(c) { (release_lines(&g, x)) }
                    svg width="100%" height=(HEIGHT) viewBox={ "0 0 " (n) " " (HEIGHT) } preserveAspectRatio="none" overflow="visible" {
                        @for r in now.iter().filter(|r| r.len() > 1) { polygon.area points=(area(r, y, y(0.0))) {} }
                        @for r in &prev { polyline.prev points=(line(r, y)) {} }
                        @for r in &now { polyline.now points=(line(r, y)) {} }
                    }
                    @if let Some((i, v)) = last { circle.now cx=(percent(x(i))) cy=(n1(y(v))) r="4.5" {} }
                    @if let Some((g, at)) = c.goal.and_then(|g| Some((g, y(drawn(Some(g.target))?)))) {
                        line.goal x1="0" x2="100%" y1=(n1(at)) y2=(n1(at)) {}
                        text.halo x="100%" y=(n1(at - 6.0)) text-anchor="end" { (line_name) ": " (g.words) }
                    }
                    @for (i, d) in c.days.iter().enumerate() {
                        @if i % every == 0 {
                            text x=(percent(x(i))) y="185" text-anchor="middle" { (day_words(d.day, "%-d %b")) }
                        }
                        (day_box(c, d, x(i), 1.0 / n as f64, y))
                    }
                }
            }
            (table(c))
        }
    }
}

/// The outline of the area under a run.
fn area(run: &[(usize, f64)], y: impl Fn(f64) -> f64, floor: f64) -> String {
    let edge = |p: Option<&(usize, f64)>| {
        let i = p.map_or(0, |p| p.0);
        format!("{},{}", n1(i as f64 + 0.5), n1(floor))
    };
    format!(
        "{} {} {}",
        edge(run.first()),
        line(run, y),
        edge(run.last())
    )
}

/// The lines of a group of releases and its one label, kept inside the
/// drawing at both ends.
fn release_lines(g: &Group<'_>, x: impl Fn(usize) -> f64) -> Markup {
    let at = x(g.days.first().copied().unwrap_or(0));
    let anchor = if at < 0.12 {
        "start"
    } else if at > 0.88 {
        "end"
    } else {
        "middle"
    };
    html! {
        g.rel {
            title { (g.names.join(", ")) }
            @for i in &g.days { line x1=(percent(x(*i))) x2=(percent(x(*i))) y1="18" y2=(FLOOR) {} }
            text x=(percent(at)) y="12" text-anchor=(anchor) { (release_label(&g.names)) }
        }
    }
}

/// The box of a day, shown on hover: on its right, or on its left in the
/// second half.
fn day_box(c: &Chart<'_>, d: &Day<'_>, x: f64, width: f64, y: impl Fn(f64) -> f64) -> Markup {
    let said = |v: Option<f64>| drawn(v).map_or_else(|| "Not measured".to_owned(), c.show);
    let left = if x < 0.5 { 10.0 } else { -150.0 };
    html! {
        g.day {
            rect.hit x=(percent(x - width / 2.0)) y="0" width=(percent(width)) height=(FLOOR) {}
            line.h x1=(percent(x)) x2=(percent(x)) y1=(TOP) y2=(FLOOR) {}
            @if let Some(v) = drawn(d.value) { circle.h.now cx=(percent(x)) cy=(n1(y(v))) r="4.5" {} }
            svg.h x=(percent(x)) y=(TOP) width="1" height="1" overflow="visible" {
                rect.tip x=(left) y="0" width="140" height="63" rx="8" {}
                text.b x=(left + 10.0) y="19" { (day_words(d.day, "%a %-d %b")) }
                text x=(left + 10.0) y="36" { (said(d.value)) }
                @if d.before.is_some() { text x=(left + 10.0) y="53" { (said(d.before)) " before" } }
            }
        }
    }
}

/// Every number of the chart.
fn table(c: &Chart<'_>) -> Markup {
    let said = |v: Option<f64>| drawn(v).map_or_else(|| "—".to_owned(), c.show);
    // An app too young for a period before has no column for it.
    let before = c.days.iter().any(|d| drawn(d.before).is_some());
    html! {
        details.mtable {
            summary.small.muted { "Show as a table" }
            table {
                thead { tr { th scope="col" { "Day" } th.num scope="col" { (c.name) } @if before { th.num scope="col" { (c.before) } } } }
                tbody {
                    @for d in c.days {
                        tr {
                            th scope="row" {
                                (day_words(d.day, "%a %-d %b"))
                                @for name in releases_of(c, d.day) { " " span.muted.small { (name) } }
                            }
                            td.num { (said(d.value)) }
                            @if before { td.num { (said(d.before)) } }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "measure_tests.rs"]
mod tests;
