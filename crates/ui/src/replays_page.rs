//! The list of the recorded sessions. The player is in `manage.rs`.

use super::*;
use crate::tables::Col;

/// What each replay row shows besides its recording.
#[derive(Debug, Clone, Copy)]
pub struct ReplayRows<'a> {
    /// Comments per session.
    pub comments: &'a [(String, i64)],
    /// Frictions and errors per session, when derived already (#1061).
    pub tallies:
        &'a std::collections::BTreeMap<String, openlens_engine::session_digest::story::Tally>,
}

/// Recorded sessions, most recent or most active first, optionally only
/// those with more than some active time (#404).
pub fn replays(
    p: &ProjectInfo<'_>,
    list: &[openlens_replay::Summary],
    who: Option<&str>,
    view: openlens_replay::View,
    tz: &str,
    rows: ReplayRows<'_>,
    rate: &openlens_engine::ReplayRate,
) -> Markup {
    let ReplayRows { comments, tallies } = rows;
    let min_minutes = view.min_active_secs / 60;
    let cols = [
        Col::Shown("Started"),
        Col::Shown("User"),
        Col::Shown("Frictions"),
        Col::Num("Active time"),
        Col::Num("Size"),
        Col::Num("Comments"),
        Col::Hidden("Play"),
    ];
    // (UTC start as `local_time` reads it, the recording).
    let rows: Vec<(String, &openlens_replay::Summary)> = list
        .iter()
        .map(|r| (r.started.format("%Y-%m-%d %H:%M:%S").to_string(), r))
        .collect();
    let row = |(_, r): &(String, &openlens_replay::Summary), time: &str| {
        let secs = (r.updated - r.started).num_seconds().max(0) as f64;
        html! {
            tr {
                td.when.muted { (time) }
                td { a.mono href=(crate::replay_story::list_href(p.id, Some(&r.distinct_id), view)) title="Only this user's recordings" { (r.distinct_id) } }
                // Counted once derived (D-155); a row not derived yet is left blank.
                td.tallies { @if let Some(t) = tallies.get(&r.session_id) { (crate::replay_story::tally_tags(t)) } }
                td.num { @match r.active_secs {
                    Some(a) if (a as f64) + 60.0 < secs => { (duration(a as f64)) " active" br; span.muted.small { "open " (duration(secs)) } }
                    Some(a) => { (duration(a.max(1) as f64)) }
                    None => { (duration(secs)) }
                } }
                td.num.muted { (compact((r.bytes / 1024) as i64)) " kB" }
                td.num { @match comments.iter().find(|(s, _)| *s == r.session_id) {
                    Some((_, n)) => { (n) span.sr-only { " comments" } },
                    None => span.muted { "—" },
                } }
                td { a.btn.sm href={ "/p/" (p.id) "/replays/" (url_enc(&r.session_id)) } { (icon("play")) "Play" } }
            }
        }
    };
    // Day groups only when the rows are in time order.
    let body = if view.by_active {
        html! { @for x in &rows { (row(x, &local_time(&x.0, tz, false))) } }
    } else {
        crate::tables::day_rows(&rows, |x| x.0.as_str(), tz, cols.len(), row)
    };
    layout(
        "Replays",
        Some(p),
        html! {
            div.heading {
                div {
                    h1 { "Replays" }
                    p.muted {
                        "Recorded sessions, " (if view.by_active { "most active first" } else { "most recent first" }) ". Inputs are always masked."
                    }
                    p.muted { "Frictions are dead clicks, rage clicks, U-turns and corrected fields. A row shows them once its recording has been read for the board's insights or the frictions tool, and stays blank until then." }
                    p.muted { (rate_reason(rate)) }
                }
            }
            form.card.refine method="get" action={ "/p/" (p.id) "/replays" } aria-label="Sort and filter" data-autosubmit {
                @if let Some(w) = who { input type="hidden" name="u" value=(w); }
                label { "Sort"
                    select name="sort" {
                        option value="recent" selected[!view.by_active] { "Most recent first" }
                        option value="active" selected[view.by_active] { "Most active first" }
                    }
                }
                label { "More than (min active)"
                    input type="number" name="active" min="0" max="1440" step="1" value=[(min_minutes > 0).then_some(min_minutes)] placeholder="0";
                }
                button type="submit" { "Show" }
            }
            @if let Some(w) = who {
                p.active-filters { "Only " strong { (w) } a href=(crate::replay_story::list_href(p.id, None, view)) aria-label="Show everyone" { "Show everyone ×" } }
            }
            @if list.is_empty() {
                @if min_minutes > 0 {
                    @let text = format!("No recording has more than {min_minutes} min of active time: lower it to see shorter sessions.");
                    @let all = format!("/p/{}/replays", p.id);
                    (empty_state("play", &text, Some(("Show every recording", all.as_str()))))
                } @else {
                    @let install = format!("/p/{}/settings/install", p.id);
                    (empty_state("play", "No recordings yet: the SDK records sessions once a page has loaded, and they show up here within seconds.", Some(("Check the install", install.as_str()))))
                }
            } @else {
                (crate::tables::TableCard {
                    label: "Recorded sessions",
                    head: html! {},
                    cols: &cols,
                    body,
                    foot: crate::tables::pager(&format!("{} recording{} · times in {}", list.len(), if list.len() == 1 { "" } else { "s" }, tz_label(tz)), &[]),
                }
                .render())
            }
        },
    )
}

/// Why sessions are recorded at the current rate (#327, D-035).
fn rate_reason(r: &openlens_engine::ReplayRate) -> String {
    let budget = r.budget;
    let triggers = "plus every session with an error or a rage click";
    if r.rate < 1.0 {
        let share = pct(r.rate);
        format!(
            "{budget} recordings a day budget: {share} of yesterday's {} active people, {triggers}.",
            crate::compact(r.active_users)
        )
    } else if r.day.is_empty() {
        format!(
            "Every session is recorded until a day of activity is counted. Above {budget} active people a day, a share is recorded, {triggers}."
        )
    } else {
        format!(
            "Every session is recorded: yesterday's {} active people fit the {budget} recordings a day budget. Above it, a share is recorded, {triggers}.",
            crate::compact(r.active_users)
        )
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_rate_reason_names_the_budget_in_force() {
        let floor = openlens_engine::replay_rate::DAILY_BUDGET;
        let r = openlens_engine::ReplayRate {
            rate: 0.5,
            active_users: 10_000,
            day: "2026-11-26".into(),
            budget: floor * 3,
            sample_rate: 0.2,
        };
        let why = super::rate_reason(&r);
        assert!(why.contains(&r.budget.to_string()), "{why}");
        assert!(!why.contains(&format!("{floor} recordings")), "{why}");
    }
}
