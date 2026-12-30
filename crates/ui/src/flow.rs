//! Feature flow, the way to a first success and the real journeys.

use openlens_engine::first_success::FirstSuccess;
use openlens_engine::flows::{EXIT, GOES_ON, OTHER, SUCCESS};
use openlens_engine::{Flow, FlowQuery};

use super::*;
use crate::bars::{Path, paths};
use crate::draw::n1;
use crate::rows::{Choice, segmented};

/// What Feature flow shows.
pub struct FlowView<'a> {
    /// The flow of the period.
    pub flow: &'a Flow,
    /// The first and the last day read (`YYYY-MM-DD`).
    pub days: (&'a str, &'a str),
    /// How people got to a first success.
    pub first: Option<&'a FirstSuccess>,
    /// Why there is no `first`.
    pub first_note: Option<&'a str>,
    /// The features of the map: keys and names.
    pub features: &'a [(String, String)],
    /// The view asked for.
    pub asked: &'a FlowQuery,
}

impl FlowView<'_> {
    /// The name of a step: a feature's, or what is folded.
    fn name(&self, key: &str) -> String {
        let named = self.features.iter().find(|(k, _)| k == key);
        named.map_or_else(|| key.to_owned(), |(_, n)| n.clone())
    }
}

/// The page's own query, kept when a filter changes.
#[must_use]
pub fn flow_own(asked: &FlowQuery) -> Vec<(&str, &str)> {
    (asked.from.as_deref().map(|k| ("from", k)))
        .into_iter()
        .chain(asked.to_success.then_some(("to", "success")))
        .collect()
}

/// The steps drawn, and what each is called.
const COLUMNS: [&str; 3] = ["First", "Then", "And then"];

/// A feature in a column of the drawing.
#[derive(Debug, PartialEq, Eq)]
struct Bar<'a> {
    key: &'a str,
    sessions: i64,
    /// Those that went on to another feature; the others stopped here.
    on: i64,
}

fn is_end(node: &str) -> bool {
    [SUCCESS, EXIT, GOES_ON].contains(&node)
}

/// The features of the first steps, without the ends of the sessions.
fn columns(flow: &Flow) -> Vec<Vec<Bar<'_>>> {
    let on = |step: usize, key: &str| {
        let next = flow.links.iter().filter(|l| l.step == step);
        next.filter(|l| l.from == key && !is_end(&l.to))
            .map(|l| l.sessions)
            .sum()
    };
    let steps = flow.steps.iter().take(COLUMNS.len()).enumerate();
    steps
        .map(|(i, nodes)| {
            let features = nodes.iter().filter(|(n, _)| !is_end(n));
            features
                .map(|(key, sessions)| Bar {
                    key,
                    sessions: *sessions,
                    on: on(i, key),
                })
                .collect::<Vec<_>>()
        })
        .filter(|c| !c.is_empty())
        .collect()
}

/// The feature most sessions start with, and the one most of them go on to.
type Lead<'a> = (&'a Bar<'a>, Option<(&'a str, i64)>);

fn lead<'a>(flow: &'a Flow, cols: &'a [Vec<Bar<'a>>]) -> Option<Lead<'a>> {
    let first = cols.first()?;
    let top = first.iter().find(|b| b.key != OTHER).or(first.first())?;
    let next = flow
        .links
        .iter()
        .filter(|l| l.step == 0 && l.from == top.key);
    let next = next
        .filter(|l| !is_end(&l.to) && l.to != OTHER)
        .max_by_key(|l| l.sessions);
    Some((top, next.map(|l| (l.to.as_str(), l.sessions))))
}

/// The width of the drawing, in its own units, and of a bar.
const WIDE: f64 = 1000.0;
const BAR: f64 = 12.0;
/// Where the bars start, the room they share, and the least between two of
/// them: a name fits there.
const TOP: f64 = 34.0;
const ROOM: f64 = 420.0;
const GAP: f64 = 22.0;

/// The left of a column.
fn left(col: usize) -> f64 {
    col as f64 * 420.0
}

/// A name that fits beside its bar: the last column has the least room.
fn fitting(name: &str, col: usize) -> String {
    let most = if col + 1 == COLUMNS.len() { 13 } else { 36 };
    if name.chars().count() > most {
        format!("{}…", name.chars().take(most - 1).collect::<String>())
    } else {
        name.to_owned()
    }
}

/// A band between two bars, `thick` high, from `(x, y)` to `(x, y)`.
fn band((x0, y0): (f64, f64), (x1, y1): (f64, f64), thick: f64) -> String {
    let mid = n1((x0 + x1) / 2.0);
    let (ax, bx) = (n1(x0), n1(x1));
    let (a, a2, b, b2) = (n1(y0), n1(y0 + thick), n1(y1), n1(y1 + thick));
    format!("M{ax} {a}C{mid} {a} {mid} {b} {bx} {b}L{bx} {b2}C{mid} {b2} {mid} {a2} {ax} {a2}Z")
}

/// The drawing: a bar per feature, blue where sessions go on and grey where
/// they stop, and a band per move, the widest one darker.
fn drawing(v: &FlowView<'_>, cols: &[Vec<Bar<'_>>], said: &str) -> Markup {
    // One scale for the columns, so that a band keeps its height.
    let scale = |c: &Vec<Bar<'_>>| {
        let all: i64 = c.iter().map(|b| b.sessions).sum();
        (ROOM - GAP * (c.len() - 1) as f64) / all.max(1) as f64
    };
    let k = cols.iter().map(scale).fold(f64::INFINITY, f64::min);
    // The top of each bar.
    let tops: Vec<Vec<f64>> = cols
        .iter()
        .map(|c| {
            let mut y = TOP;
            c.iter()
                .map(|b| {
                    let top = y;
                    y += b.sessions as f64 * k + GAP;
                    top
                })
                .collect()
        })
        .collect();
    let foot = |(c, t): (&Vec<Bar<'_>>, &Vec<f64>)| {
        let last = c.last().zip(t.last());
        last.map_or(TOP, |(b, y)| y + b.sessions as f64 * k)
    };
    let height = cols.iter().zip(&tops).map(foot).fold(TOP, f64::max) + 12.0;
    // The moves, from the top of both sides down, so that few of them cross.
    let place = |col: usize, key: &str| cols.get(col)?.iter().position(|b| b.key == key);
    let mut moves: Vec<(usize, usize, usize, i64)> = v
        .flow
        .links
        .iter()
        .filter_map(|l| {
            let (a, b) = (place(l.step, &l.from)?, place(l.step + 1, &l.to)?);
            Some((l.step, a, b, l.sessions))
        })
        .collect();
    moves.sort_unstable();
    let widest = moves.iter().map(|m| m.3).max().unwrap_or_default();
    let mut dark = true;
    let mut out = tops.clone();
    let mut into = tops.clone();
    let bands: Vec<(String, bool, String)> = moves
        .iter()
        .map(|&(col, a, b, n)| {
            let thick = n as f64 * k;
            let from = (left(col) + BAR, out[col][a]);
            let to = (left(col + 1), into[col + 1][b]);
            out[col][a] += thick;
            into[col + 1][b] += thick;
            let strong = n == widest && std::mem::take(&mut dark);
            let (a, b) = (v.name(cols[col][a].key), v.name(cols[col + 1][b].key));
            let title = format!("{a}, then {b}: {}", sessions(n));
            (band(from, to, thick), strong, title)
        })
        .collect();
    html! {
        svg.flow viewBox={ "0 0 " (WIDE) " " (n1(height)) } role="img" aria-label=(said) {
            @for (i, _) in cols.iter().enumerate() { text.step x=(left(i)) y="14" { (COLUMNS[i]) } }
            @for (d, strong, title) in &bands {
                path class=(if *strong { "move most" } else { "move" }) d=(d) { title { (title) } }
            }
            @for (i, (col, tops)) in cols.iter().zip(&tops).enumerate() {
                @for (b, y) in col.iter().zip(tops) {
                    @let high = b.sessions as f64 * k;
                    @let name = v.name(b.key);
                    g {
                        title { (name) ": " (sessions(b.sessions)) ", " (compact(b.on)) " go on, " (compact(b.sessions - b.on)) " stop here" }
                        rect.stops x=(left(i)) y=(n1(*y)) width=(BAR) height=(n1(high.max(2.0))) rx="2" {}
                        rect.goes x=(left(i)) y=(n1(*y)) width=(BAR) height=(n1(b.on as f64 * k)) rx="2" {}
                        text x=(left(i) + BAR + 8.0) y=(n1(y + high / 2.0 + 5.0)) { tspan.name { (fitting(&name, i)) } " " tspan { (compact(b.sessions)) } }
                    }
                }
            }
        }
    }
}

/// `n` sessions, in words.
fn sessions(n: i64) -> String {
    format!("{} session{}", compact(n), if n == 1 { "" } else { "s" })
}

/// The first card: a sentence, then the drawing or, on a phone, the starts
/// most taken. The stylesheet takes one of the two away from everybody.
fn from_one_to_next(v: &FlowView<'_>) -> Markup {
    let cols = columns(v.flow);
    let all = compact(v.flow.sessions);
    let Some((top, next)) = lead(v.flow, &cols) else {
        return html! {
            section.card.pad { p.muted { "No session used a feature in this period. Features come from the feature map and " code { "data-feature" } "." } }
        };
    };
    let name = v.name(top.key);
    let after = v.asked.from.is_some();
    let goes = match next {
        Some((to, n)) => format!("{} go on to {}.", compact(n), v.name(to)),
        None if top.on > 0 => format!("{} go on to another feature.", compact(top.on)),
        None => "None of them goes on to another feature.".to_owned(),
    };
    let said = if after {
        format!("Of {all} sessions from {name} on: {goes}")
    } else {
        format!(
            "Of {all} sessions, {} start with {name}: {goes}",
            compact(top.sessions)
        )
    };
    let said = format!("{said} The table below has every number.");
    let taken: Vec<(Vec<String>, i64)> = v
        .flow
        .paths
        .iter()
        .map(|s| (s.features.iter().map(|k| v.name(k)).collect(), s.sessions))
        .collect();
    html! {
        section.card.pad aria-labelledby="flow-h" {
            div.flow-top {
                div.title-row {
                    h2 id="flow-h" { "From one feature to the next" }
                    (crate::glossary::bubble("flow-next", "From one feature to the next", html! {
                        "Sessions, in the order people use the features. Using the same one twice in a row counts once. "
                        "Each step shows the 8 features with the most sessions; the rest is Other."
                    }))
                }
                p.flow-key.muted.small { span.goes { "Goes on" } " " span.stops { "Stops here" } }
            }
            p.flow-said {
                @if after { "From " strong { (name) } " on, " (sessions(top.sessions)) ". " }
                @else { strong { (name) } " starts " (compact(top.sessions)) " of the " (sessions(v.flow.sessions)) ". " }
                (goes)
            }
            div.flow-draw { (drawing(v, &cols, &said)) }
            div.flow-list {
                @if taken.is_empty() { p.muted { "No path of two features taken by 3 people or more." } }
                @else { (number_paths(&taken)) }
            }
            @if v.flow.partial { p.muted.small { "Measured on part of the sessions, each of them whole: there are more of them than one read returns. The shares hold better than the counts." } }
        }
    }
}

/// Paths by their names and a number, the most taken first.
fn number_paths(taken: &[(Vec<String>, i64)]) -> Markup {
    let texts: Vec<String> = taken.iter().map(|(_, n)| compact(*n)).collect();
    let all: Vec<Path<'_>> = taken
        .iter()
        .zip(&texts)
        .map(|((steps, n), text)| Path {
            steps: steps.iter().map(String::as_str).collect(),
            count: *n as f64,
            text,
        })
        .collect();
    paths(&all)
}

/// The second card: what people did before their first success. Its days are
/// its own: the period above does not change them.
fn way_to_success(v: &FlowView<'_>) -> Markup {
    let days = v
        .first
        .map_or(openlens_engine::first_success::DAYS, |f| f.days);
    let taken: Vec<(Vec<String>, i64)> = v.first.map_or_else(Vec::new, |f| {
        let ways = f.paths.iter();
        ways.map(|w| (w.features.iter().map(|k| v.name(k)).collect(), w.people))
            .collect()
    });
    html! {
        section.card.pad aria-labelledby="pts-h" {
            div.title-row {
                h2 id="pts-h" { "The way to a first success" }
                (crate::glossary::bubble("flow-first", "The way to a first success", html! {
                    "What people used in the day before they finished a feature for the first time. Always the last " (days) " days, whatever the period above. "
                    "Features and paths of fewer than 3 people are left out."
                }))
            }
            @if let Some(f) = v.first {
                @if let Some(top) = f.features.first() {
                    p.flow-said { strong { (compact(top.people)) " of " (compact(f.reached)) } " go through " (v.name(&top.feature)) ". " span.muted { "Over the last " (days) " days." } }
                }
                @if taken.is_empty() {
                    p.muted { "No path yet in the last " (days) " days. A path shows once 3 users took it to a first success; success events come from the feature map." }
                } @else { (number_paths(&taken)) }
            } @else {
                p.muted { (v.first_note.unwrap_or("The way to a first success could not be read.")) }
            }
        }
    }
}

/// The moves between the first 5 steps, with the ends of the sessions.
fn moves_table(v: &FlowView<'_>) -> Markup {
    let flow = v.flow;
    html! {
        details.card.disclose.flow-table {
            summary {
                h2 { "As a table" }
                span.muted.small { (flow.links.len()) " moves between steps" }
                (icon("chev"))
            }
            div.body { div.scroll { table {
                thead { tr { th.num scope="col" { "Step" } th scope="col" { "From" } th scope="col" { "To" } th.num scope="col" { "Sessions" } } }
                tbody { @for l in &flow.links {
                    tr {
                        td.num { (l.step + 1) }
                        td { (v.name(&l.from)) }
                        td {
                            @match l.to.as_str() {
                                EXIT => span.muted { "stops here" },
                                GOES_ON => span.muted { "goes on, past 5 features" },
                                SUCCESS => span.status.good { (SUCCESS) },
                                to => (v.name(to)),
                            }
                        }
                        td.num { (compact(l.sessions)) }
                    }
                } }
            } } }
        }
    }
}

/// Feature flow (#224, #1441): how sessions move between features, drawn in
/// SVG on the server, with the same as a table, and the way to a first
/// success.
pub fn flows(p: &ProjectInfo<'_>, b: &Board, f: &Filters, v: &FlowView<'_>) -> Markup {
    let (flow, asked) = (v.flow, v.asked);
    let (all, won) = (
        crate::explore::filtered_href(p.id, "/flows", f, &[]),
        crate::explore::filtered_href(p.id, "/flows", f, &[("to", "success")]),
    );
    let view = |label, href, on| Choice {
        label,
        count: None,
        href,
        on,
    };
    let views = [
        view(
            "Every session",
            &all,
            asked.from.is_none() && !asked.to_success,
        ),
        view("Sessions with a success", &won, asked.to_success),
    ];
    let head = PageHead {
        title: "Feature flow",
        about: Some(html! {
            "How people move between features inside one session. The period is 30 days at most: this page reads the events themselves."
        }),
        line: html! {
            (sessions(flow.sessions)) ", " (compact(flow.succeeded)) " with a success, "
            (days_read(v.days.0, v.days.1)) ", " strong { (f.environment) }
        },
        actions: html! {},
    };
    layout_in(
        "Feature flow",
        Some(p),
        context_bar_kept(p.id, b, f, "/flows", &flow_own(asked), true),
        html! {
            (page_head(&head))
            div.flow-ask {
                form.flow-from method="get" action={ "/p/" (p.id) "/flows" } aria-label="After a feature" data-autosubmit {
                    label.field { "After the feature"
                        select name="from" {
                            option value="" { "Any feature" }
                            @for (k, n) in v.features { option value=(k) selected[asked.from.as_deref() == Some(k.as_str())] { (n) } }
                        }
                    }
                    @for (k, val) in kept_filters(f, Ctx::Env, &[("env", &f.environment)]) {
                        input type="hidden" name=(k) value=(val);
                    }
                    button.btn type="submit" { "Show" }
                }
                (segmented("Which sessions", &views))
            }
            (from_one_to_next(v))
            (way_to_success(v))
            @if flow.sessions > 0 { (moves_table(v)) }
        },
    )
}

/// Paths into a first success, one line each: the features, the success
/// event, and how many users took the path. Shared by Feature flow and a
/// feature's page.
pub(crate) fn journey_list(
    journeys: &[openlens_engine::Journey],
    name: &dyn Fn(&str) -> String,
) -> Markup {
    html! {
        @if journeys.is_empty() {
            p.muted { "No path yet. A path shows once 3 users took it to a first success; success events come from the feature map." }
        } @else {
            ul.journeys {
                @for j in journeys {
                    li {
                        @for step in &j.path { span.tag { (name(step)) } span.arrow aria-hidden="true" { "→" } }
                        span.tag.tone-good { (icon("task")) (j.success) }
                        span.muted { (compact(j.users)) " users · " (pct(j.share)) " of those who got there" }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The two parts of a bar are its sessions, and a session that goes on
    /// past the third step is not one that stopped there.
    #[test]
    fn a_bar_is_the_sessions_that_go_on_and_those_that_stop() {
        let session = |path: &str, won: Option<usize>| {
            let path = path.chars().map(|c| c.to_string()).collect();
            (path, won)
        };
        let all = [
            session("abcd", None),
            session("abcdef", None),
            session("abc", Some(3)),
            session("ab", None),
            session("a", None),
            session("b", Some(1)),
        ];
        let flow = openlens_engine::flows::fold(&all, &FlowQuery::default());
        let cols = columns(&flow);
        let bar = |key, sessions, on| Bar { key, sessions, on };
        assert_eq!(
            cols,
            [
                vec![bar("a", 5, 4), bar("b", 1, 0)],
                vec![bar("b", 4, 3)],
                vec![bar("c", 3, 2)],
            ]
        );
        // What goes on in a column is what the next one holds.
        for pair in cols.windows(2) {
            let on: i64 = pair[0].iter().map(|b| b.on).sum();
            let next: i64 = pair[1].iter().map(|b| b.sessions).sum();
            assert_eq!(on, next);
        }
    }
}
