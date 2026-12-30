//! The *Sharing* tab: share links.

use super::*;

/// *Sharing* (#229): the share links as a table, a new one made in a
/// dialog (v3 B6).
pub(super) fn sharing(v: &SettingsView<'_>, base: &str) -> Markup {
    let page = format!("{base}/sharing");
    let make = format!("{base}/share");
    // A refused link (v3 B6) comes back with its dialog open, the error
    // inside and what was typed.
    let er = &v.errors;
    let failed = !er.is_empty();
    let scope = er.value("share-scope", None).unwrap_or("board");
    html! {
        @if let Some(card) = &v.status_page { (card) }
        @if !v.admin { section.card { p.muted { "Admins make and revoke share links." } } }
        @if v.admin {
            @if let Some(url) = v.made {
                section.card #share-made {
                    h2.sky { (icon("route")) "Your link is ready" }
                    p { "Copy it now: it is shown only once. If you lose it, revoke it and make a new one." }
                    pre.snippet id="share-link" aria-label="The link to share" { code { (url) } }
                    (crate::copy_button::button("share-link")) (crate::copy_button::script())
                }
            }
            p.small #share { "A read-only link to the Focus board or the weekly digest, for people without an account: no SQL, people, replays or settings behind it. Filters are fixed when the link is made." }
            (crate::components::action_dialog(
                &crate::components::ActionDialog {
                    id: "share-new",
                    icon: "plus",
                    label: "Make a share link",
                    action: &make,
                    submit: "Make a link",
                    note: html! { "Anyone with the link reads what it shows, until it expires or is revoked." },
                    open: failed,
                },
                html! {
                    (er.summary())
                    input type="hidden" name="once" value=(v.once);
                    div.form-grid {
                        fieldset.field {
                            legend { "What" }
                            div.seg {
                                label { input type="radio" name="scope" value="board" checked[scope != "digest"]; "Focus board" }
                                label { input type="radio" name="scope" value="digest" checked[scope == "digest"]; "Weekly digest" }
                            }
                        }
                        label.field { "Release" input #share-release type="text" name="release" placeholder="all" maxlength="100" list="share-releases" value=[er.value("share-release", None)]; small { "Empty: every release." } }
                        label.field { "Expires after (days)" (er.message("share-days"))
                            input #share-days type="number" name="days" min="0" max="366" value=(er.value("share-days", None).unwrap_or("30"))
                                aria-invalid=[er.invalid("share-days")] aria-describedby=[er.described_by("share-days")];
                            small { "0: never." } }
                        label.field { "May be embedded on" (er.message("share-embed"))
                            input #share-embed type="text" name="embed" placeholder="https://intranet.example.com" maxlength="500" list="embed-on" value=[er.value("share-embed", None)]
                                aria-invalid=[er.invalid("share-embed")] aria-describedby=[er.described_by("share-embed")];
                            small { "Empty: it cannot be embedded in another site." } }
                        label.field { "Note" (er.message("share-note"))
                            input #share-note type="text" name="note" maxlength=(openlens_meta::SHARE_NOTE_MAX) placeholder="For the partners' screen" value=[er.value("share-note", None)]
                                aria-invalid=[er.invalid("share-note")] aria-describedby=[er.described_by("share-note")];
                            small { "What the link is for. Only your team sees it, never the people who open the link." } }
                    }
                    datalist id="share-releases" { @for r in v.releases { option value=(r) {} } }
                    datalist id="embed-on" { @if let Some(u) = v.app_url.or(v.detected_url) { option value=(u) {} } }
                },
            ))
            @if !v.shares.is_empty() {
                section.card.wide {
                    h2.sky { (icon("route")) "Links" }
                    div.table-scroll { table.plain {
                        thead { tr { th { "What" } th { "Note" } th { "Release" } th { "Embed" } th { "Expires" } th { "By" } th { span.sr-only { "Actions" } } } }
                        tbody { @for l in &v.shares {
                            tr {
                                td { (l.scope) } td.small { (l.note) } td.small { (l.release.as_deref().unwrap_or("all")) } td.small { (l.embed.as_deref().unwrap_or("no")) }
                                td.small { @match l.expires_at { Some(t) => (chrono::DateTime::from_timestamp(t, 0).map_or_else(String::new, |d| format!("{} ({})", crate::local_time(&d.to_rfc3339(), v.timezone, false), crate::tz_label(v.timezone)))), None => "never" } }
                                td.small { (l.created_by) }
                                td { a.btn.ghost href=(crate::detail::confirm_item_href(&page, Confirm::Revoke, &l.id)) { "Revoke…" } }
                            }
                        } }
                    } }
                }
            }
            // `?confirm=revoke&item=<id>`: the dialog revoking that link (#681).
            @for l in v.shares.iter().filter(|l| Pending::asks(v.pending.as_ref(), Confirm::Revoke, &l.id)) {
                (crate::detail::word_dialog(&format!("Revoke this {} link?", l.scope),
                    html! { "Whoever has it can no longer read what it shows. There is no undo: make a new link to share again." },
                    &format!("{base}/share/{}/revoke", crate::url_enc(&l.id)), Confirm::Revoke, "Revoke", &page))
            }
        }
    }
}
