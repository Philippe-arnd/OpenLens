//! The deploy hook on the *Install* tab (#504, D-053, #1369): what makes a
//! release, and the project's secret URL, made or rotated here. A URL just
//! made is shown once.

use super::*;
use crate::draw::Tone;
use crate::rows::{SettingRow, copy_text, setting_row, state};

/// The deploy hook, as the *Install* tab shows it.
#[derive(Debug, Clone, Copy, Default)]
pub struct DeployHook<'a> {
    /// When its URL was made, if it has one.
    pub since: Option<&'a str>,
    /// Whether there is one could not be read.
    pub unread: bool,
    /// The URL just made, on this one page only.
    pub made: Option<&'a str>,
}

const LABEL: &str = "Deploy hook";

/// Its place on the page, its `?edit=`, and the item of
/// `?confirm=rotate&item=`: the capture key, on the same page, has none.
const ITEM: &str = "deploy-hook";

/// What the plain form looks like.
const PLAIN: &str =
    r#"{"status": "succeeded", "release": "v1.4", "commit": "…", "environment": "production"}"#;

/// The project has a URL.
fn exists(v: &SettingsView<'_>) -> bool {
    v.hook.since.is_some() || v.hook.made.is_some()
}

fn post(p: &ProjectInfo<'_>) -> String {
    format!("/p/{}/releases/hook", url_enc(p.id))
}

/// Its line in the list of what arrives. It opens in place (`?edit=`) to make
/// the URL, and on the page that shows a URL just made.
pub(super) fn line(p: &ProjectInfo<'_>, v: &SettingsView<'_>, page: &str) -> Markup {
    let h = v.hook;
    if let Some(url) = h.made {
        return open(html! {
            p { strong { "Copy it now: it is not shown again." } }
            (copy_text("deploy-hook-url", "The URL of the deploy hook", url))
            (how())
            div.line-foot { a.btn.ghost href=(page) { "Done" } }
        });
    }
    let can = v.wire && !h.unread;
    if can && h.since.is_none() && v.edit == Some(ITEM) {
        return open(html! {
            (how())
            form method="post" action=(post(p)) {
                div.line-foot {
                    button.btn.primary type="submit" { "Make the URL" }
                    a.btn.ghost href=(page) { "Cancel" }
                }
            }
        });
    }
    let (value, note) = match h.since {
        _ if h.unread => (
            html! { span role="status" { "The deploy hook could not be read now." } },
            "Reload the page in a moment.",
        ),
        Some(since) => (
            html! { "Set up on " (since) },
            "Its URL is kept secret: rotate it to see a new one.",
        ),
        None => (
            state("Not set up", Tone::Quiet),
            "It adds your deploys with their time, and the failed ones.",
        ),
    };
    let action = html! {
        @if can && exists(v) {
            // Rotating is confirmed in the same dialog as every destructive
            // action (#681).
            a.btn.ghost.sm href=(crate::detail::confirm_item_href(page, Confirm::Rotate, ITEM)) { "Rotate the URL…" }
        } @else if can {
            a.btn.ghost.sm href={ (page) "?edit=" (ITEM) "#" (ITEM) } { "Set up" span.sr-only { ": " (LABEL) } }
        }
    };
    let row = SettingRow {
        label: LABEL,
        value,
        note,
        action,
    };
    setting_row(Some(ITEM), &row)
}

fn open(content: Markup) -> Markup {
    html! {
        div.srow.srow-open id="deploy-hook" { dt { (LABEL) } dd { (content) } }
    }
}

/// What it is for, and where its URL goes.
fn how() -> Markup {
    html! {
        p.small { "A release is the version your app sends: pass one to the SDK, or let the browser SDK name each build. OpenLens then compares each release with the one before." }
        p.muted.small { "The deploy hook adds your deploys, with their time, before the first user arrives, and the failed ones too. It is one URL to paste in the platform's deploy notifications: Coolify, Vercel, Netlify, Render, GitHub Deployments, Argo CD, Flux, or any step that posts "
            code { (PLAIN) }
            ". Add " code { "?env=staging" } " when the platform does not say the environment. See "
            a href="/agents.md" { "the wiring guide" } "." }
    }
}

/// The dialog that rotates the URL, when it is asked for.
pub(super) fn dialog(p: &ProjectInfo<'_>, v: &SettingsView<'_>, page: &str) -> Markup {
    let asked = Pending::asks(v.pending.as_ref(), Confirm::Rotate, ITEM);
    html! {
        @if v.wire && exists(v) && asked {
            (crate::detail::word_dialog("Rotate the deploy hook URL?",
                html! { "The old URL stops working at once: every platform that posts to it must get the new one." },
                &post(p), Confirm::Rotate, "Rotate the URL", page))
        }
    }
}
