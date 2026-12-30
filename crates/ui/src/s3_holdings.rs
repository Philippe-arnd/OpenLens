//! Settings › Storage: what is on S3 only (#1227): the days of events that
//! left the disk, with the way back (D-308), and the files that no project
//! here reads (D-307). The bucket is read when the reader asks for it: a
//! large one takes seconds.

use maud::{Markup, html};
use openlens_engine::commands::storage::{Holdings, Leftover};

use crate::detail::{Confirm, Pending, confirm_item_href, word_dialog};
use crate::icon;
use crate::tables::{Col, TableCard};

/// The page with the bucket read.
const READ: &str = "/settings/storage?look=s3";

/// What the page shows of [`Holdings`].
#[derive(Debug, Clone, Default)]
pub struct S3Holdings {
    /// The engine's `storage.get`, when it was asked for, or why it failed.
    pub read: Option<Result<Holdings, String>>,
    /// The action under way.
    pub running: Option<String>,
    /// Why the last action stopped before its end.
    pub error: Option<String>,
    /// `?confirm=delete&item=<project>`.
    pub pending: Option<Pending>,
}

/// The card, then the files that no project here reads once they were
/// looked for. `cold_days`: the days of events that are on S3 only.
pub(crate) fn card(s: &S3Holdings, cold_days: usize, cold_on: bool) -> Markup {
    html! {
        section.card.wide #on-s3 aria-labelledby="on-s3-h" {
            h2 #on-s3-h { (icon("layers")) "On S3 only" }
            @if let Some(what) = &s.running {
                p role="status" { span.tag.tone-info { "Under way" } " " (what) ". " a href="/settings/storage" { "See if it is over" } }
            }
            @if let Some(why) = &s.error {
                p.alert role="alert" { "The last action stopped before its end: " (why) "." }
            }
            @if cold_days > 0 {
                p {
                    (cold_days) " days of events are not on this server's disk. "
                    @if cold_on { "To bring them back, turn the cold tier off first." }
                    @else { "The cold tier is off, so they stay here once they are back. It takes twice their size on the disk while it runs." }
                }
                @if !cold_on && s.running.is_none() {
                    form.inline method="post" action="/settings/storage/bring-back" {
                        button.btn type="submit" { "Bring them back" }
                    }
                }
            }
            @match &s.read {
                None => {
                    p { "Before 0.19.1, deleting a project left its copy in the bucket. No project here reads those files. Their events go after 400 days, as everywhere; the rest stays until an admin deletes it." }
                    a.btn href={ (READ) "#on-s3" } { "Look for files that no project reads" }
                },
                Some(Err(why)) => p.alert role="alert" { "The bucket could not be read: " (why) "." },
                Some(Ok(h)) => {
                    @if h.leftovers.is_empty() { p { "Every file there is of a project of this server." } }
                },
            }
        }
        @if let Some(Ok(h)) = &s.read { @if !h.leftovers.is_empty() { (list(s, &h.leftovers)) } }
    }
}

fn list(s: &S3Holdings, all: &[Leftover]) -> Markup {
    html! {
        (TableCard {
            label: "Files on S3 that no project here reads",
            head: html! { h2 { (icon("layers")) "Files on S3 that no project here reads" } },
            cols: &[
                Col::Shown("Project id"), Col::Num("Days"), Col::Num("Files"),
                Col::Num("Size"), Col::Shown("From"), Col::Hidden("Delete"),
            ],
            body: html! { @for l in all {
                tr {
                    td { code { (l.project) } @if l.reused { br; span.small.muted { "older than the project that has this id now" } } }
                    td.num { (l.days) }
                    td.num { (l.objects) }
                    td.num { (crate::admin_storage::bytes(l.bytes)) }
                    td { @if let (Some(a), Some(b)) = (&l.first_day, &l.last_day) { (a) " to " (b) } @else { "—" } }
                    td { @if s.running.is_none() { a.btn.ghost href=(confirm_item_href(READ, Confirm::Delete, &l.project)) { "Delete…" } } }
                }
            } },
            foot: html! { p.small.muted { (WHOSE) } },
        }
        .render())
        @for l in all.iter().filter(|l| Pending::asks(s.pending.as_ref(), Confirm::Delete, &l.project)) {
            (word_dialog(&format!("Delete the {} files of {} on S3?", l.objects, l.project),
                html! { (WHOSE) " There is no undo." },
                &format!("/settings/storage/leftovers/{}", crate::url_enc(&l.project)),
                Confirm::Delete, "Delete them", READ))
        }
    }
}

/// What an admin has to know before they delete one.
const WHOSE: &str = "They are of a deleted project, of a server that was lost, or of another server that uses the same bucket and prefix. If this server replaces a lost one, restore its metadata first: these files may be all that is left of it.";

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn left(project: &str) -> Leftover {
        Leftover {
            project: project.into(),
            objects: 3,
            bytes: 2048,
            days: 1,
            first_day: Some("2026-03-01".into()),
            last_day: Some("2026-03-01".into()),
            ..Leftover::default()
        }
    }

    #[test]
    fn a_file_is_deleted_only_from_its_own_dialog() {
        let mut s = S3Holdings::default();
        let page = |s: &S3Holdings| card(s, 0, false).into_string();
        assert!(!page(&s).contains("<form"), "nothing to do yet");
        s.read = Some(Ok(Holdings {
            leftovers: vec![left("shop"), left("blog")],
            ..Holdings::default()
        }));
        let list = page(&s);
        assert!(!list.contains("<form"), "{list}");
        assert!(list.contains("confirm=delete&amp;item=shop"), "{list}");
        s.pending = Pending::parse(Some("delete"), Some("shop"));
        let asked = page(&s);
        assert!(asked.contains("action=\"/settings/storage/leftovers/shop\""));
        assert!(!asked.contains("action=\"/settings/storage/leftovers/blog\""));
        assert!(asked.contains("a server that was lost"));
    }

    #[test]
    fn days_come_back_only_once_the_tier_is_off() {
        let mut s = S3Holdings::default();
        let offered = |s: &S3Holdings, days, on| {
            let page = card(s, days, on).into_string();
            page.contains("action=\"/settings/storage/bring-back\"")
        };
        assert!(!offered(&s, 0, false));
        assert!(!offered(&s, 4, true));
        assert!(offered(&s, 4, false));
        s.running = Some("bringing 4 days back".into());
        assert!(!offered(&s, 4, false), "one at a time");
        // The page is the answer to the button: a reload would press it again.
        let page = card(&s, 4, false).into_string();
        assert!(page.contains("<a href=\"/settings/storage\">"), "{page}");
    }
}
