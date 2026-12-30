//! The *Sharing* tab: links to read only, and the public status page
//! (#1421).

use openlens_meta::ShareLink;

use super::*;
use crate::rows::line_title;
use crate::setting_line::card_head;

/// What a link shows.
fn shows(l: &ShareLink) -> &str {
    match l.scope.as_str() {
        "board" => "Home",
        "digest" => "Weekly digest",
        other => other,
    }
}

/// A time as the reader's clock says it, with the zone.
fn at(t: i64, tz: &str) -> String {
    chrono::DateTime::from_timestamp(t, 0).map_or_else(String::new, |d| {
        let said = crate::local_time(&d.to_rfc3339(), tz, false);
        format!("{said} ({})", crate::tz_label(tz))
    })
}

/// The links as lines; `ended` says that they serve nothing any more.
fn links(links: &[&ShareLink], v: &SettingsView<'_>, page: &str, ended: bool) -> Markup {
    // What it shows, who made it and what for, in one muted line.
    let about = |l: &ShareLink| {
        let release = match &l.release {
            Some(r) => format!("release {r}"),
            None => "every release".to_owned(),
        };
        let embed = match l.embed.as_deref() {
            Some(on) => format!("May be embedded on {on}. "),
            None => String::new(),
        };
        let what = format!("{}, {release}. {embed}", l.environment);
        if l.note.is_empty() {
            format!("{what}Made by {}.", l.created_by)
        } else {
            format!("{}. {what}Made by {}.", l.note, l.created_by)
        }
    };
    html! {
        div.lcols.tokens {
            @for l in links {
                div.lrow {
                    (line_title(shows(l), &about(l)))
                    span {
                        @match l.expires_at {
                            Some(t) if ended => { "Ended " (at(t, v.timezone)) }
                            Some(t) => { "Until " (at(t, v.timezone)) }
                            None => "No end date",
                        }
                    }
                    a.btn.ghost.sm href=(crate::detail::confirm_item_href(page, Confirm::Revoke, &l.id)) {
                        @if ended { "Remove…" } @else { "Stop sharing…" }
                    }
                }
            }
        }
    }
}

/// *Links to read only*.
fn read_only(v: &SettingsView<'_>, base: &str, page: &str) -> Markup {
    let make = format!("{base}/share");
    // A refused link (v3 B6) comes back with its dialog open, the error
    // inside and what was typed.
    let er = &v.errors;
    let failed = v.edit.is_none() && !er.is_empty();
    let scope = er.value("share-scope", None).unwrap_or("board");
    let now = chrono::Utc::now().timestamp();
    let (ended, open): (Vec<&ShareLink>, Vec<&ShareLink>) = v
        .shares
        .iter()
        .partition(|l| l.expires_at.is_some_and(|t| t <= now));
    html! {
        section.card.wide #share aria-labelledby="share-h" {
            (card_head("share-h", "Links to read only", Some(html! { "For people without an account: Home, or the weekly digest. A link never shows people, replays or settings. Its filters are fixed when you make it." }), html! {}))
            @if !v.admin { p.muted { "Admins make these links, and stop them." } }
            @if v.admin {
                @if let Some(url) = v.made {
                    div #share-made {
                        p { strong { "Your link is ready. " } "Copy it now: it is shown only once. If you lose it, stop sharing it and make a new one." }
                        (crate::rows::copy_text("share-link", "The link to share", url)) (crate::copy_button::script())
                    }
                }
                p.muted {
                    @match open.len() {
                        0 => "No link is open.",
                        1 => { strong { "1 link" } " is open. Anyone who has it can read it." }
                        n => { strong { (n) " links" } " are open. Anyone who has one can read it." }
                    }
                }
                (links(&open, v, page, false))
                @if !ended.is_empty() {
                    h3 #ended { "Ended" }
                    (links(&ended, v, page, true))
                }
                (crate::components::action_dialog(
                    &crate::components::ActionDialog {
                        id: "share-new",
                        icon: "plus",
                        label: "Make a link",
                        action: &make,
                        submit: "Make a link",
                        note: html! { "Anyone with the link reads what it shows, until it ends or you stop sharing it." },
                        open: failed,
                    },
                    html! {
                        (er.summary())
                        input type="hidden" name="once" value=(v.once);
                        div.form-grid {
                            fieldset.field {
                                legend { "What" }
                                div.seg {
                                    label { input type="radio" name="scope" value="board" checked[scope != "digest"]; "Home" }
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
            }
        }
    }
}

/// *Sharing* (#229).
pub(super) fn sharing(p: &ProjectInfo<'_>, v: &SettingsView<'_>, base: &str) -> Markup {
    let page = format!("{base}/sharing");
    html! {
        (read_only(v, base, &page))
        @match &v.status_page {
            Some(card) => (crate::status_page::status_page_card(p, card, crate::setting_line::LinesOf { page: &page, open: v.edit, errors: &v.errors })),
            None => section.card.wide #status-page { p role="status" { "The status page of this app could not be read now." } }
        }
        // `?confirm=revoke&item=<id>`: the dialog revoking that link (#681).
        @for l in v.shares.iter().filter(|l| v.admin && Pending::asks(v.pending.as_ref(), Confirm::Revoke, &l.id)) {
            (crate::detail::word_dialog(&format!("Stop sharing this link to {}?", shows(l)),
                html! { "Whoever has it can no longer read what it shows. There is no undo: make a new link to share again." },
                &format!("{base}/share/{}/revoke", crate::url_enc(&l.id)), Confirm::Revoke, "Stop sharing", &page))
        }
    }
}
