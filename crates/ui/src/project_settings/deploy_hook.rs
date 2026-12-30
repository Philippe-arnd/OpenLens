//! The deploy hook on the *Install* tab (#504, D-053, #1369): what makes a
//! release, and the project's secret URL, made or rotated here. A URL just
//! made is shown once.

use super::*;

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

/// The item of `?confirm=rotate&item=`: the capture key, on the same page,
/// has none.
const ITEM: &str = "deploy-hook";

/// What the plain form looks like.
const PLAIN: &str =
    r#"{"status": "succeeded", "release": "v1.4", "commit": "…", "environment": "production"}"#;

/// The card, and the dialog that rotates the URL when it is asked for.
pub(super) fn deploy_hook(p: &ProjectInfo<'_>, v: &SettingsView<'_>, base: &str) -> Markup {
    let h = v.hook;
    let made = h.since.is_some() || h.made.is_some();
    let page = format!("{base}/install");
    let post = format!("/p/{}/releases/hook", url_enc(p.id));
    let asked = Pending::asks(v.pending.as_ref(), Confirm::Rotate, ITEM);
    html! {
        section.card.wide id="deploy-hook" {
            h2 { "Releases and deploy hook" }
            p.small { "A release is the version your app sends: pass one to the SDK, or let the browser SDK name each build. OpenLens then compares each release with the one before." }
            // The how-to is for making it; once it runs, one line is enough.
            @if !made || h.made.is_some() {
                p.muted.small { "The deploy hook adds your deploys, with their time, before the first user arrives, and the failed ones too. It is one URL to paste in the platform's deploy notifications: Coolify, Vercel, Netlify, Render, GitHub Deployments, Argo CD, Flux, or any step that posts "
                    code { (PLAIN) }
                    ". Add " code { "?env=staging" } " when the platform does not say the environment. See "
                    a href="/agents.md" { "the wiring guide" } "." }
            }
            @if let Some(url) = h.made {
                p { strong { "Copy it now: it is not shown again." } }
                pre.snippet { code { (url) } }
            } @else if h.unread {
                p.small role="status" { "The deploy hook could not be read now. Reload the page in a moment." }
            } @else if let Some(since) = h.since {
                p.small { "Set up on " (since) ". The URL is kept secret: rotate it to see a new one." }
            } @else {
                p.small.muted { "No deploy hook yet." }
            }
            @if v.wire && !h.unread {
                @if made {
                    // Rotating is confirmed in the same dialog as every
                    // destructive action (#681).
                    a.btn.ghost href=(crate::detail::confirm_item_href(&page, Confirm::Rotate, ITEM)) { "Rotate the URL…" }
                } @else {
                    form.inline method="post" action=(post) {
                        button.ghost type="submit" { "Make the URL" }
                    }
                }
            }
        }
        @if v.wire && made && asked {
            (crate::detail::word_dialog("Rotate the deploy hook URL?",
                html! { "The old URL stops working at once: every platform that posts to it must get the new one." },
                &post, Confirm::Rotate, "Rotate the URL", &page))
        }
    }
}
