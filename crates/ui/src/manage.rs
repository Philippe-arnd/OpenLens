//! The replay player.
//!
//! Moved out of `lib.rs` as is (#307).

use super::*;

/// The replay player page. The player script (rrweb Replayer, MIT) is the
/// only script the dashboard serves (D-011). `comments` is none when they
/// cannot be read.
pub fn player(
    p: &ProjectInfo<'_>,
    session: &str,
    at: Option<&str>,
    t: Option<u64>,
    comments: Option<&[openlens_meta::ReplayComment]>,
    viewer: RowActions<'_>,
    view: &crate::ReplayView<'_>,
) -> Markup {
    use crate::replay_story as story;
    let (unread, comments) = (comments.is_none(), comments.unwrap_or_default());
    let who = view
        .recordings
        .iter()
        .find(|r| r.session_id == session)
        .map(|r| r.distinct_id.as_str());
    let base = format!("/p/{}/replays/{}", p.id, url_enc(session));
    let may_delete = |c: &openlens_meta::ReplayComment| {
        viewer
            .me
            .is_some_and(|(id, admin)| admin || id == c.user_id)
    };
    // `?confirm=delete&item=<id>`: the dialog deleting that comment (#681).
    let deleting = comments.iter().find(|c| {
        may_delete(c) && Pending::asks(viewer.pending, Confirm::Delete, &c.id.to_string())
    });
    // A link to a comment holds its moment: it opens the fold, with or
    // without a script.
    let pinned = unread
        || deleting.is_some()
        || t.is_some_and(|t| comments.iter().any(|c| u64::try_from(c.at_ms) == Ok(t)));
    let data: Vec<serde_json::Value> = comments
        .iter()
        .map(|c| serde_json::json!({ "id": c.id, "ms": c.at_ms, "body": c.body, "author": c.author }))
        .collect();
    let data = serde_json::Value::Array(data).to_string();
    // The trail ends on the person (#1061): `… › Replays › u276`.
    let mut crumbs = crate::shell::Crumbs::of("Replays", Some(p));
    if let Some(last) = crumbs.0.last_mut() {
        last.1 = Some(format!("/p/{}/replays", p.id));
    }
    crumbs.0.push((who.unwrap_or(session).to_owned(), None));
    crate::shell::layout_with(
        "Replay",
        Some(p),
        &crumbs,
        html! {
            (story::header(p, who.unwrap_or("A visitor"), view, session))
            link rel="stylesheet" href=(crate::player_css_href());
            div.replay-grid {
                section.card.replay-main aria-label="Recording (masked inputs)" {
                    div #ol-player data-src={ (base) "/events.json" } data-timeline={ (base) "/timeline.json" } data-at=[at] data-t=[t] data-comments=(data) data-frictions=[story::markers(view)] {
                        p.muted.ol-loading { "Loading the recording…" }
                        noscript { p { "The video needs JavaScript. What happened is told beside it, or below it on a phone." } }
                    }
                }
                (story::panel(&base, view))
            }
            section.card.wide.comments aria-label="Comments" {
                details open[pinned] {
                    summary { "Comments (" (if unread { "not read".to_owned() } else { comments.len().to_string() }) ")" }
                    @if unread { p.muted.small { "The comments cannot be read right now." } }
                    @else if comments.is_empty() { p.muted.small { "None yet. Pause where something happens and say what you see." } }
                    @else {
                        ol.comment-list {
                            @for c in comments {
                                li id={ "c" (c.id) } {
                                    a.ol-c-at href={ (base) "?t=" (c.at_ms) "#c" (c.id) } data-t=(c.at_ms) { (duration(c.at_ms as f64 / 1000.0)) }
                                    " "
                                    span.comment-body { (c.body) }
                                    span.muted.small { " — " (c.author) " · " (local_time(&c.created_at, view.tz, false)) }
                                    @if may_delete(c) {
                                        " "
                                        a.btn.ghost href=(crate::detail::confirm_item_href(&base, Confirm::Delete, &c.id.to_string())) aria-label="Delete this comment" { "Delete…" }
                                    }
                                }
                            }
                        }
                    }
                    form #ol-comment.comment-form method="post" action={ (base) "/comments" } {
                        input type="hidden" name="at" value=(t.unwrap_or(0));
                        label for="ol-comment-body" { "Comment at the current moment" }
                        textarea #ol-comment-body name="body" required maxlength="2000" rows="2" placeholder="The form error shows here" {}
                        button type="submit" { "Add" }
                    }
                }
            }
            (story::same_error(p, view))
            script src=(crate::player_js_src()) defer {}
            @if let Some(c) = deleting {
                (crate::detail::word_dialog("Delete this comment?", html! { "“" (c.body) "” leaves the recording." },
                    &format!("{base}/comments/{}/delete", c.id), Confirm::Delete, "Delete", &base))
            }
        },
    )
}

#[cfg(test)]
mod tests {
    /// Just before midnight UTC is the next day in Paris.
    #[test]
    fn a_comment_has_the_day_of_the_reader() {
        let c = openlens_meta::ReplayComment {
            id: 1,
            session: "s1".into(),
            at_ms: 0,
            user_id: "owner".into(),
            author: "owner".into(),
            body: "Here".into(),
            created_at: "2026-11-01T23:30:00.5+00:00".into(),
        };
        let page = |tz: &str, comments: Option<&[openlens_meta::ReplayComment]>| {
            let view = crate::ReplayView {
                recordings: &[],
                digest: Err("not read"),
                tz,
            };
            let p = crate::ProjectInfo {
                id: "d",
                name: "D",
                key: "k",
            };
            let viewer = crate::RowActions {
                me: None,
                pending: None,
            };
            super::player(&p, "s1", None, None, comments, viewer, &view).into_string()
        };
        let one = Some(std::slice::from_ref(&c));
        assert!(page("UTC", one).contains("2026-11-01"));
        // The player writes its own clock from it.
        assert!(page("UTC", one).contains("data-t=\"0\""));
        assert!(page("Europe/Paris", one).contains("2026-11-02"));
        // Folded, with the count, until a link leads to one of them.
        assert!(page("UTC", one).contains("<details><summary>Comments (1)"));
        // Comments that cannot be read are not "none".
        assert!(page("UTC", Some(&[])).contains("None yet"));
        assert!(!page("UTC", None).contains("None yet"));
    }
}
