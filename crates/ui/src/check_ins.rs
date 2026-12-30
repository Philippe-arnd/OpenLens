//! The Jobs card of the Uptime page (#609, D-086): each cron or
//! background job that checks in, with its last check-in, its schedule
//! (declared or learned) and its state; when there is none yet, how to add
//! a check-in from a shell script or a server SDK. For admins, the switch
//! that counts jobs in availability and a button to remove a job.

use super::*;

/// One job as shown.
#[derive(Debug, Clone, Default)]
pub struct CheckInRow {
    /// Its slug.
    pub slug: String,
    /// `learning`, `ok`, `missed` or `failed`.
    pub state: &'static str,
    /// The last check-in, in the reader's zone.
    pub last: Option<String>,
    /// The last check-in said it succeeded.
    pub last_ok: Option<bool>,
    /// The last run's duration, ms.
    pub last_ms: Option<i64>,
    /// The gap expected between runs, in words.
    pub every: Option<String>,
    /// The gap was declared by the job, not learned.
    pub declared: bool,
    /// Its usual duration, ms.
    pub usual: Option<i64>,
    /// Check-ins still needed before the schedule is learned.
    pub to_learn: usize,
}

/// The card.
#[derive(Debug, Clone, Default)]
pub struct CheckInsView {
    /// Why the jobs could not be read: the card says it, and shows no
    /// switch, whose state is not known then.
    pub unread: Option<String>,
    /// The jobs, by slug.
    pub rows: Vec<CheckInRow>,
    /// The project counts its jobs in availability.
    pub in_availability: bool,
    /// Jobs a project may have.
    pub max: i64,
    /// The reader may change the switch and remove jobs.
    pub admin: bool,
    /// This server's address, for the `curl` line.
    pub base: String,
    /// `?confirm=remove&item=<slug>`: the dialog removing that job (#681).
    pub pending: Option<Pending>,
}

fn state_tag(state: &str) -> Markup {
    use crate::draw::Tone;
    match state {
        "missed" => crate::rows::state("Did not run", Tone::Worse),
        "failed" => crate::rows::state("Failed", Tone::Worse),
        "learning" => crate::rows::state("Learning", Tone::Quiet),
        _ => {
            html! { span.state-words.tone-quiet { (icon("circle-check")) "Last run OK" } }
        }
    }
}

/// The Jobs card.
pub fn check_ins_card(p: &ProjectInfo<'_>, v: &CheckInsView) -> Markup {
    let base = format!("/p/{}/uptime/jobs", p.id);
    let page = format!("/p/{}/uptime", p.id);
    let curl = format!(
        "curl -fsS -X POST {}/check-in/{}/nightly-export",
        v.base, p.key
    );
    let how = html! {
        p.small { "From a shell script or a crontab line, after the job:" }
        pre.snippet { code { (curl) } }
        p.small { "From a server SDK (Node shown; Python, Go, Ruby and PHP have the same call):" }
        pre.snippet { code { "ol.checkIn(\"nightly-export\", { status: \"ok\", ms: 1234 });" } }
        p.small.muted { "Add " code { "?status=error" } " when the run failed, " code { "&ms=" } " for its duration, and " code { "expectEvery" } " (seconds) to declare its schedule, which is then watched from the first run." }
    };
    html! {
        section.card.table-card.wide id="jobs" {
            h2 { "Jobs" (crate::glossary::bubble("jobs-i", "Jobs", html! { "A script that runs on its own says when it is done. One line at the end of the script is enough." })) }
            @if let Some(e) = &v.unread {
                p.alert role="alert" { "The jobs could not be read now: " (e) }
            } @else if v.rows.is_empty() {
                div.pad {
                    p.muted { "No job has checked in yet. A cron job, a queue worker or a nightly export that stops sends no request and raises no error, so nothing else here would notice. Make it check in at the end of each run: OpenLens alerts when a run says it failed, or when a job misses the schedule it declared (no check-in for one and a half times that gap). After four check-ins it also knows how often the job runs and how long it takes, and an alert rule can watch that." }
                    (how)
                }
            } @else {
                div.table-scroll { table {
                    thead { tr { th { "Job" } th { "State" } th { "Last check-in" } th { "Schedule" } th { "Usual time" } th { span.sr-only { "Actions" } } } }
                    tbody { @for r in &v.rows {
                        tr {
                            td { span.mono { (r.slug) } }
                            td { (state_tag(r.state)) }
                            td.small {
                                @if let Some(t) = &r.last { (t) } @else { "—" }
                                @if r.last_ok == Some(false) { " · error" }
                                @if let Some(m) = r.last_ms { " · " (m) " ms" }
                            }
                            td.small {
                                @if let Some(e) = &r.every {
                                    "every " (e) @if r.declared { " · declared" } @else { " · learned" }
                                } @else {
                                    "learning: " (r.to_learn) " more check-in" @if r.to_learn != 1 { "s" }
                                }
                            }
                            td.small { @if let Some(u) = r.usual { (u) " ms" } @else { "—" } }
                            td { @if v.admin {
                                a.btn.sm.ghost href={ (crate::detail::confirm_item_href(&page, Confirm::Remove, &r.slug)) "#jobs" } { "Remove…" }
                            } }
                        }
                    } }
                } }
                p.muted.small.pad {
                    @if v.in_availability { "Counted in availability: while a declared run is missed or a run failed, production counts as down. " }
                    @else { "Not counted in availability. " }
                    "At most " (v.max) " jobs; a removed job starts learning again at its next check-in."
                }
            }
            @if v.unread.is_none() && !v.rows.is_empty() {
                details.pad { summary.small { "Add a job" } (how) }
            }
            @if v.admin && v.unread.is_none() {
                form.inline.pad method="post" action={ (base) "/availability" } {
                    label.check {
                        input type="checkbox" name="on" checked[v.in_availability];
                        " Count declared runs that are missed, and failed runs, as down time in availability"
                    }
                    button.btn.sm type="submit" { "Save" }
                }
            }
        }
        @if v.admin {
            @for r in v.rows.iter().filter(|r| Pending::asks(v.pending.as_ref(), Confirm::Remove, &r.slug)) {
                (crate::detail::word_dialog(&format!("Remove the job {}?", r.slug),
                    html! { "Its history goes. If it checks in again, it starts learning its schedule from scratch." },
                    &format!("{base}/{}/remove", crate::url_enc(&r.slug)), Confirm::Remove, "Remove", &page))
            }
        }
    }
}
