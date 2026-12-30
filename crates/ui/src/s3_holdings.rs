//! Settings › Storage: what is on S3 only (#1227): the days of events that
//! left the disk, with the way back (D-308), and the files that no project
//! here reads (D-307). The bucket is read when the reader asks for it: a
//! large one takes seconds.

use maud::{Markup, html};
use openlens_engine::commands::storage::{Holdings, Leftover};

use crate::detail::{Confirm, Pending, confirm_item_href, word_dialog};
use crate::setting_line::{closed, opened};

const PAGE: &str = "/settings/storage";
/// The page with the bucket read, its line open.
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

/// The line *What is on S3*, open on the days to bring back and the files
/// that no project here reads. `cold_days`: the days of events that are on
/// S3 only.
pub(crate) fn line(s: &S3Holdings, cold_days: usize, cold_on: bool, open: bool) -> Markup {
    if open {
        return opened("on-s3", "What is on S3", content(s, cold_days, cold_on));
    }
    let value = html! {
        @if cold_days == 0 { "No day of events is only there" }
        @else if cold_days == 1 { "1 day of events is only there" }
        @else { (cold_days) " days of events are only there" }
        @if let Some(what) = &s.running { br; "Under way: " (what) }
        @if let Some(why) = &s.error { br; "The last action stopped before its end: " (why) }
    };
    closed(PAGE, "on-s3", "What is on S3", value, "See")
}

fn content(s: &S3Holdings, cold_days: usize, cold_on: bool) -> Markup {
    html! {
        @if let Some(what) = &s.running {
            p role="status" { "Under way: " (what) ". " a href="/settings/storage" { "See if it is over" } }
        }
        @if let Some(why) = &s.error {
            p.alert role="alert" { "The last action stopped before its end: " (why) "." }
        }
        @if cold_days > 0 {
            p {
                (cold_days) @if cold_days == 1 { " day" } @else { " days" } " of events only on S3. "
                @if cold_on { "To bring them back, first turn off “Move old days to S3”." }
                @else { "Once they are back they stay here. It takes twice their size on the disk while it runs." }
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
                a.btn href={ (READ) "#line-on-s3" } { "Look for files that no project reads" }
            },
            Some(Err(why)) => p.alert role="alert" { "The bucket could not be read: " (why) "." },
            Some(Ok(h)) => {
                @if h.leftovers.is_empty() { p { "Every file there is of a project of this server." } }
                @else { (list(s, &h.leftovers)) }
            },
        }
        p { a href=(PAGE) { "Close" } }
    }
}

fn list(s: &S3Holdings, all: &[Leftover]) -> Markup {
    html! {
        h3 { "Files that no project here reads" }
        div.table-scroll { table {
            thead { tr { th { "Project id" } th.num { "Days" } th.num { "Files" } th.num { "Size" } th { "From" } th { span.sr-only { "Delete" } } } }
            tbody { @for l in all {
                tr {
                    td { code { (l.project) } @if l.reused { br; span.small.muted { "older than the project that has this id now" } } }
                    td.num { (l.days) }
                    td.num { (l.objects) }
                    td.num { (crate::admin_storage::bytes(l.bytes)) }
                    td { @if let (Some(a), Some(b)) = (&l.first_day, &l.last_day) { (a) " to " (b) } @else { "—" } }
                    td { @if s.running.is_none() { a.btn.ghost href=(confirm_item_href(READ, Confirm::Delete, &l.project)) { "Delete…" } } }
                }
            } }
        } }
        p.small.muted { (WHOSE) }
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
        let page = |s: &S3Holdings| line(s, 0, false, true).into_string();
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
            let page = line(s, days, on, true).into_string();
            page.contains("action=\"/settings/storage/bring-back\"")
        };
        assert!(!offered(&s, 0, false));
        assert!(!offered(&s, 4, true));
        assert!(offered(&s, 4, false));
        s.running = Some("bringing 4 days back".into());
        assert!(!offered(&s, 4, false), "one at a time");
        // The page is the answer to the button: a reload would press it again.
        let page = line(&s, 4, false, true).into_string();
        assert!(page.contains("<a href=\"/settings/storage\">"), "{page}");
        // Closed, it still says what is under way.
        let page = line(&s, 4, false, false).into_string();
        assert!(page.contains("bringing 4 days back") && page.contains("edit=on-s3"));
    }
}
