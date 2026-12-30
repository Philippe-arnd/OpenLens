//! The *Install* tab: snippets, capture key, wiring check.

use super::*;

/// *Install*: one card per method, the wiring check, and the key.
pub(super) fn install(p: &ProjectInfo<'_>, v: &SettingsView<'_>, base: &str) -> Markup {
    let script = format!(
        r#"<script src="{}/c.js" data-key="{}" defer></script>"#,
        v.host, p.key
    );
    let npm = format!(
        "import {{ init }} from '@openlens-obs/web';\ninit({{ host: '{}', key: '{}' }});",
        v.host, p.key
    );
    let server = format!("OPENLENS_HOST={}\nOPENLENS_KEY={}", v.host, p.key);
    // Events arriving: the snippets are done with; the check leads and
    // the snippets fold under one line, for the next app.
    let checks = v.checks.unwrap_or_default();
    let receiving = v.checks.is_none() || checks.iter().any(|(_, n, _)| *n > 0);
    let snippets = html! {
        section.card.wide #install {
            h2.sky { (icon("code")) "Script tag" }
            p.small { "In every page's " code { "<head>" } ". Capture key " code.mono { (p.key) } " (public: it only sends events)." }
            pre.snippet { code { (script) } }
            p.muted.small { "One click selects the whole snippet. Agents: " a href={ (v.host) "/agents.md" } { "the wiring guide" } "." }
        }
        section.card.wide {
            h2.sky { (icon("code")) "npm" }
            pre.snippet { code { (npm) } }
        }
        section.card.wide {
            h2.sky { (icon("code")) "Server SDKs (Node, Python, Go, Ruby, PHP)" }
            pre.snippet { code { (server) } }
        }
    };
    let check = html! {
        section.card.wide {
            h2.mint { (icon("task")) "Wiring check" }
            p.muted.small { "Last 24 hours, all environments (what " code { "openlens-cli verify" } " checks)." }
            @if v.checks.is_none() {
                p.small role="status" { "What arrives could not be read now. Reload the page in a moment." }
            }
            ul.checks {
                @for (label, n, hint) in checks {
                    li.ok[*n > 0] {
                        (icon(if *n > 0 { "task" } else { "alert" }))
                        span { strong { (label) } " " (compact(*n)) }
                        @if *n == 0 { span.muted.small { " · " (hint) } }
                    }
                }
                li.ok[v.map_version.is_some()] {
                    (icon(if v.map_version.is_some() { "task" } else { "alert" }))
                    span { strong { "Feature map" } " " @match v.map_version { Some(n) => { "v" (n) }, None => "none" } }
                    @if v.map_version.is_none() { span.muted.small { " · push one with " code { "openlens-cli features push" } } }
                }
            }
        }
    };
    html! {
        @if receiving {
            (check)
            details.install-more {
                summary { "Install snippets · script tag, npm, server SDKs · capture key " code.mono { (p.key) } }
                (snippets)
            }
        } @else {
            (snippets)
            (check)
        }
        (deploy_hook(p, v, base))
        (crate::board::moved::install(p.id, v.home))
        @if v.admin {
            // Rotating is confirmed in the same dialog as every destructive
            // action (#681): `?confirm=rotate`, then `rotate` typed.
            @let page = format!("{base}/install");
            @let what = "The old key stops working at once: every app must get the new one. Events sent with the old key are refused from then on.";
            (crate::detail::danger_zone("key-h", "Danger zone", crate::detail::danger_item("Rotate the capture key",
                html! { "Now " code.mono { (p.key) } ". A new key replaces it everywhere at once; events sent with the old one are refused from then on." },
                html! { a.btn.danger-btn href=(crate::detail::confirm_href(&page, Confirm::Rotate)) { "Rotate the key…" } })))
            @if v.confirm == Some(Confirm::Rotate) && v.pending.is_none() {
                (crate::detail::word_dialog("Rotate the capture key?", html! { (what) },
                    &format!("{base}/rotate-key"), Confirm::Rotate, "Rotate the key", &page))
            }
        }
    }
}
