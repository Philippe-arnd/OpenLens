//! Feature flow, the paths to a first success and the real journeys.

use super::*;

/// Feature flow (#224): a Sankey of how sessions move between features,
/// drawn in SVG on the server, with a table view. `asked`: the view; `paths`:
/// the paths of its *Paths to success* view, `None` when they could not be
/// read.
pub fn flows(
    p: &ProjectInfo<'_>,
    b: &Board,
    f: &Filters,
    flow: &openlens_engine::Flow,
    features: &[(String, String)],
    asked: &openlens_engine::FlowQuery,
    paths: Option<&[openlens_engine::Journey]>,
) -> Markup {
    use openlens_engine::flows::{EXIT, SUCCESS};
    let (from, to_success) = (asked.from.as_deref(), asked.to_success);
    let label = |k: &str| -> String {
        features
            .iter()
            .find(|(key, _)| key == k)
            .map_or_else(|| k.to_owned(), |(_, n)| n.clone())
    };
    let cols = flow.steps.len().max(1);
    let (w, h, nw, gap) = (1000.0_f64, 440.0_f64, 12.0_f64, 10.0_f64);
    let total = flow
        .steps
        .iter()
        .map(|c| c.iter().map(|n| n.1).sum::<i64>())
        .max()
        .unwrap_or(1)
        .max(1) as f64;
    let scale = |col: &Vec<(String, i64)>| (h - gap * (col.len().saturating_sub(1)) as f64) / total;
    let k = flow.steps.iter().map(scale).fold(f64::INFINITY, f64::min);
    let x = |i: usize| {
        if cols == 1 {
            0.0
        } else {
            i as f64 * (w - nw - 150.0) / (cols - 1) as f64
        }
    };
    // Node boxes: (step, name) → (y, height).
    let mut boxes: std::collections::HashMap<(usize, String), (f64, f64)> =
        std::collections::HashMap::new();
    for (i, col) in flow.steps.iter().enumerate() {
        let mut y = 0.0;
        for (n, c) in col {
            let hh = (*c as f64 * k).max(2.0);
            boxes.insert((i, n.clone()), (y, hh));
            y += hh + gap;
        }
    }
    let mut out_off: std::collections::HashMap<(usize, String), f64> =
        std::collections::HashMap::new();
    let mut in_off: std::collections::HashMap<(usize, String), f64> =
        std::collections::HashMap::new();
    let mut ribbons: Vec<(String, String, String, i64, bool)> = Vec::new();
    for l in &flow.links {
        let (Some(a), Some(bx)) = (
            boxes.get(&(l.step, l.from.clone())),
            boxes.get(&(l.step + 1, l.to.clone())),
        ) else {
            continue;
        };
        let th = (l.sessions as f64 * k).max(1.0);
        let oa = out_off.entry((l.step, l.from.clone())).or_insert(0.0);
        let ob = in_off.entry((l.step + 1, l.to.clone())).or_insert(0.0);
        let (x0, x1) = (x(l.step) + nw, x(l.step + 1));
        let (y0, y1) = (a.0 + *oa, bx.0 + *ob);
        *oa += th;
        *ob += th;
        let xm = (x0 + x1) / 2.0;
        let d = format!(
            "M{x0:.1} {y0:.1}C{xm:.1} {y0:.1} {xm:.1} {y1:.1} {x1:.1} {y1:.1}L{x1:.1} {:.1}C{xm:.1} {:.1} {xm:.1} {:.1} {x0:.1} {:.1}Z",
            y1 + th,
            y1 + th,
            y0 + th,
            y0 + th
        );
        ribbons.push((d, l.from.clone(), l.to.clone(), l.sessions, l.to == EXIT));
    }
    let base = format!("/p/{}/flows", p.id);
    // The view asked for stays when a filter changes.
    let view: Vec<(&str, &str)> = from
        .map(|k| ("from", k))
        .into_iter()
        .chain(to_success.then_some(("to", "success")))
        .collect();
    layout_in(
        "Feature flow",
        Some(p),
        context_bar_kept(p.id, b, f, "/flows", &view, false),
        html! {
            div.heading { div {
                h1 { "Feature flow" }
                p.muted { "How sessions move between features, last 30 days, " strong { (f.environment) } ": "
                    (compact(flow.sessions)) " sessions, " (compact(flow.succeeded)) " reached a success event. Repeats are merged; 5 steps at most; the 8 widest per step, the rest is Other." }
                @if flow.partial { p.muted.small { "Measured on part of the sessions, each of them whole: there are more of them than one read returns. The shares hold better than the counts." } }
            } }
            nav.section-tabs aria-label="View" {
                a href=(detail_url(p.id, "/flows", f)) aria-current=[(from.is_none() && !to_success).then_some("page")] { "From the start" }
                a href=(detail_url(p.id, "/flows?to=success", f)) aria-current=[to_success.then_some("page")] { "Paths to success" }
            }
            form.filters method="get" action=(base) aria-label="After a feature" data-autosubmit {
                label { "After the feature "
                    select name="from" {
                        option value="" { "—" }
                        @for (k, n) in features { option value=(k) selected[from == Some(k.as_str())] { (n) } }
                    }
                }
                @for (k, val) in kept_filters(f, Ctx::Period, &[]) {
                    input type="hidden" name=(k) value=(val);
                }
                button type="submit" { "Show" }
            }
            section.card.wide {
                @if flow.sessions == 0 { p.muted { "No session used a feature in this window. Features come from the feature map and " code { "data-feature" } "." } }
                @else {
                    div.sankey-scroll {
                        svg.sankey viewBox={ "-2 -2 " (w + 4.0) " " (h + 4.0) } role="img" aria-label="Feature flow (the table below has the numbers)" {
                            @for (d, a, bn, n, drop) in &ribbons {
                                path class=(if *drop { "ribbon drop" } else { "ribbon" }) d=(d) { title { (label(a)) " → " (label(bn)) ": " (compact(*n)) " sessions" } }
                            }
                            @for (i, col) in flow.steps.iter().enumerate() {
                                @for (n, c) in col {
                                    @let (y, hh) = boxes.get(&(i, n.clone())).copied().unwrap_or((0.0, 0.0));
                                    @let step = format!("node s{}", i.min(4));
                                    @let cls = if n == SUCCESS { "node ok" } else if n == EXIT { "node exit" } else { step.as_str() };
                                    rect class=(cls) x=(format!("{:.1}", x(i))) y=(format!("{y:.1}")) width=(nw) height=(format!("{hh:.1}")) rx="2" { title { (label(n)) ": " (compact(*c)) } }
                                    @if hh >= 11.0 {
                                        text.slabel x=(format!("{:.1}", x(i) + nw + 5.0)) y=(format!("{:.1}", y + hh / 2.0 + 4.0)) { (label(n)) " · " (compact(*c)) }
                                    }
                                }
                            }
                        }
                    }
                    p.muted.small.flow-key {
                        span.key.step { "Feature (darker: later step)" } " "
                        span.key.ok { "Success event" } " "
                        span.key.exit { "Left the app" }
                    }
                }
            }
            @if to_success { (paths_to_success(paths, &label)) }
            @if flow.sessions > 0 {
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
                                td { (label(&l.from)) }
                                td { @if l.to == EXIT { span.status.bad { "exit" } } @else if l.to == SUCCESS { span.status.good { (label(&l.to)) } } @else { (label(&l.to)) } }
                                td.num { (compact(l.sessions)) }
                            }
                        } }
                    } } }
                }
            }
        },
    )
}

/// The paths to a first success (#620, the board's "Paths to value"
/// until then): the last features users started before reaching each
/// success event for the first time; none when they could not be read.
/// `name`: a feature's name from its key.
fn paths_to_success(
    journeys: Option<&[openlens_engine::Journey]>,
    name: &dyn Fn(&str) -> String,
) -> Markup {
    html! {
        section.card.pad.stack aria-labelledby="pts-h" {
            div.section-head { h2 id="pts-h" { "Paths to success" } }
            p.muted.small { "The last features each user started in the day before reaching a success event for the first time, last 30 days: the 3 most taken per success event." }
            @match journeys {
                Some(j) => (journey_list(j, name)),
                None => p.muted { "The paths are not available right now. Reload the page in a moment." },
            }
        }
    }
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
