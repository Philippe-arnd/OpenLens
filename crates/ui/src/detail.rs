//! Detail pages and danger zones (#545): the entity header, mini cards,
//! KPI tiles, and the confirmation of a destructive action without script.
//!
//! A destructive button is a link to the same page with
//! `?confirm=<action>`. Given that action, the page renders as usual plus
//! an open `<dialog>` holding the confirmation form, which posts exactly
//! what the form did before (same action, method and fields): the server
//! still checks the confirmation.

use super::*;

/// A destructive action a page can ask to confirm (`?confirm=<action>`).
/// Anything else in `confirm` is ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Confirm {
    /// Forget a person (Person page).
    Forget,
    /// Delete or remove the page's subject: a flag, a survey, an
    /// announcement, a team member, or the project (Settings → Data).
    Delete,
    /// Erase what the project collected, and keep it (Settings → Data).
    EraseData,
    /// Sign out every other session (Administration → API tokens).
    SignOut,
    /// Remove one row: a goal, an objective, a scheduled job (#681).
    Remove,
    /// Revoke an API token, a share link or an invitation (#681).
    Revoke,
    /// Rotate a secret: the capture key or the deploy hook URL (#681).
    Rotate,
    /// Move the old days of events to S3, which becomes their only copy
    /// (Storage, #1429).
    Move,
}

impl Confirm {
    /// The action named by a `confirm` query value, if it is one we know.
    pub fn parse(raw: Option<&str>) -> Option<Self> {
        match raw? {
            "forget" => Some(Self::Forget),
            "delete" => Some(Self::Delete),
            "erase-data" => Some(Self::EraseData),
            "sign-out" => Some(Self::SignOut),
            "remove" => Some(Self::Remove),
            "revoke" => Some(Self::Revoke),
            "rotate" => Some(Self::Rotate),
            "move" => Some(Self::Move),
            _ => None,
        }
    }

    /// Its query value.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Forget => "forget",
            Self::Delete => "delete",
            Self::EraseData => "erase-data",
            Self::SignOut => "sign-out",
            Self::Remove => "remove",
            Self::Revoke => "revoke",
            Self::Rotate => "rotate",
            Self::Move => "move",
        }
    }

    /// Whether `typed` is this action's own name, the word typed to
    /// confirm it when the thing has no short name of its own (#681). The
    /// server checks it before acting.
    pub fn typed(self, typed: &str) -> bool {
        typed.trim().eq_ignore_ascii_case(self.as_str())
    }
}

/// One row's destructive action asked to confirm, on a page that lists
/// several things (#681): `?confirm=<action>&item=<id>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    /// The action.
    pub action: Confirm,
    /// The row it acts on (its id, as in its form's action).
    pub item: String,
}

impl Pending {
    /// The row action named by a `confirm` and an `item` query value, if
    /// the action is one we know and the item is a plausible id.
    pub fn parse(confirm: Option<&str>, item: Option<&str>) -> Option<Self> {
        let item = item?.trim();
        if item.is_empty() || item.len() > 200 {
            return None;
        }
        Some(Self {
            action: Confirm::parse(confirm)?,
            item: item.to_owned(),
        })
    }

    /// Whether `p` asks to confirm `action` on `item`.
    pub(crate) fn asks(p: Option<&Self>, action: Confirm, item: &str) -> bool {
        p.is_some_and(|p| p.action == action && p.item == item)
    }
}

/// `page` (a path with or without a query) asking to confirm `action`.
pub(crate) fn confirm_href(page: &str, action: Confirm) -> String {
    let sep = if page.contains('?') { '&' } else { '?' };
    format!("{page}{sep}confirm={}", action.as_str())
}

/// Who reads a list page whose rows have destructive actions, and the row
/// action they asked to confirm (#681).
#[derive(Debug, Clone, Copy, Default)]
pub struct RowActions<'a> {
    /// The reader: their id, and whether they are an admin.
    pub me: Option<(&'a str, bool)>,
    /// `?confirm=<action>&item=<id>`.
    pub pending: Option<&'a Pending>,
}

impl RowActions<'_> {
    /// The reader is an admin.
    pub(crate) fn admin(&self) -> bool {
        self.me.is_some_and(|(_, admin)| admin)
    }
}

/// `page` asking to confirm `action` on one of its rows, `item` (#681).
pub(crate) fn confirm_item_href(page: &str, action: Confirm, item: &str) -> String {
    format!(
        "{}&item={}",
        confirm_href(page, action),
        crate::url_enc(item)
    )
}

/// The dialog confirming `action` on a row that has no short name of its
/// own: the action's name is typed (`delete`, `remove`, `revoke`), then
/// the form posts to `post`, which checks it (#681).
pub(crate) fn word_dialog(
    title: &str,
    text: Markup,
    post: &str,
    action: Confirm,
    button: &str,
    cancel: &str,
) -> Markup {
    confirm_dialog(
        title,
        text,
        typed_form(post, action.as_str(), button, cancel),
    )
}

/// The two letters of an entity's monogram.
pub(crate) fn monogram(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_whitespace())
        .take(2)
        .collect::<String>()
        .to_uppercase()
}

/// The header of a detail page: a monogram, the title, a line of facts
/// and the page's actions.
pub(crate) fn entity(mono: &str, title: Markup, facts: Markup, actions: Markup) -> Markup {
    html! {
        div.entity {
            span.avatar.lg aria-hidden="true" { (monogram(mono)) }
            div.entity-main { h1 { (title) } (facts) }
            @if !actions.0.is_empty() { div.actions { (actions) } }
        }
    }
}

/// One block of a danger zone: what it does, and its button.
pub(crate) fn danger_item(title: &str, text: Markup, action: Markup) -> Markup {
    html! {
        div.item {
            div { b { (title) } p { (text) } }
            (action)
        }
    }
}

/// A danger zone: always the last card of its page.
pub(crate) fn danger_zone(id: &str, title: &str, items: Markup) -> Markup {
    html! {
        section.card.danger aria-labelledby=(id) {
            h2 id=(id) { (icon("alert")) (title) }
            (items)
        }
    }
}

/// Brackets the confirmation dialog in a page's body so that the shell
/// can lift it out and render the rest of the page `inert` (#681). maud
/// escapes `<` in any text, so only [`confirm_dialog`] writes them.
pub(crate) const DIALOG_START: &str = "<!--confirm-dialog-->";
/// The end of the bracket opened by [`DIALOG_START`].
pub(crate) const DIALOG_END: &str = "<!--/confirm-dialog-->";

/// The open confirmation dialog over the page. `form` is the existing
/// confirmation form, with a Cancel link back to the page without
/// `confirm`. The shell renders it after the page, whose content is then
/// `inert`: Tab and screen readers stay in the dialog, with no script.
pub(crate) fn confirm_dialog(title: &str, text: Markup, form: Markup) -> Markup {
    html! {
        (PreEscaped(DIALOG_START))
        div.scrim {
            dialog.dialog open aria-labelledby="confirm-h" {
                h2 #confirm-h { (title) }
                p { (text) }
                (form)
            }
        }
        (PreEscaped(DIALOG_END))
    }
}

/// A type-to-confirm form: `word` typed again in `confirm`, posted to
/// `action`, as the forms of these actions always were.
pub(crate) fn typed_form(action: &str, word: &str, button: &str, cancel: &str) -> Markup {
    html! {
        form.confirm-form method="post" action=(action) {
            label.field { span { "Type " b.mono { (word) } " to confirm" }
                input type="text" name="confirm" required autocomplete="off" autofocus; }
            div.actions {
                a.btn href=(cancel) { "Cancel" }
                button.btn.danger-solid type="submit" { (button) }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    const P: ProjectInfo<'static> = ProjectInfo {
        id: "p1",
        name: "Shop",
        key: "pk_test",
    };

    fn person_page(confirm: Option<&str>) -> String {
        person(
            &P,
            crate::PersonPage {
                who: "ana",
                person: None,
                roles: &[],
                replays: &[],
                events: &[],
                plans: &[],
                story: None,
                mood: &[],
            },
            "UTC",
            true,
            Confirm::parse(confirm),
        )
        .into_string()
    }

    /// A confirmation dialog's start, apart from the page's own add
    /// dialogs (#1028 B2).
    const CONFIRM: &str = "<dialog class=\"dialog\"";

    /// The `<form …>…</form>` blocks of `html` posting to `action`.
    fn forms_to<'a>(html: &'a str, action: &str) -> Vec<&'a str> {
        html.match_indices("<form ")
            .map(|(i, _)| &html[i..i + html[i..].find("</form>").unwrap()])
            .filter(|f| f.contains(&format!("action=\"{action}\"")))
            .collect()
    }

    /// The `name`s of the fields of a form.
    fn names(form: &str) -> Vec<&str> {
        form.split(" name=\"")
            .skip(1)
            .map(|t| &t[..t.find('"').unwrap()])
            .collect()
    }

    #[test]
    fn confirm_opens_one_dialog_with_the_forget_form_and_nothing_else_does() {
        let open = person_page(Some("forget"));
        assert_eq!(open.matches("<dialog").count(), 1, "{open}");
        let dialog = &open[open.find("<dialog").unwrap()..open.find("</dialog>").unwrap()];
        assert!(dialog.contains(" open"), "{dialog}");
        let forms = forms_to(dialog, "/p/p1/people/ana/forget");
        assert_eq!(forms.len(), 1, "{dialog}");
        assert!(forms[0].contains("method=\"post\""));
        assert_eq!(
            names(forms[0]),
            vec!["confirm"],
            "the server reads `confirm`"
        );
        assert!(forms[0].contains("autofocus"));
        // Cancel goes back to the page itself, without `confirm`.
        assert!(dialog.contains("href=\"/p/p1/people/ana\""), "{dialog}");
        for other in [None, Some("drop-everything"), Some("delete")] {
            let page = person_page(other);
            assert!(!page.contains("<dialog"), "{other:?}");
            assert!(forms_to(&page, "/p/p1/people/ana/forget").is_empty());
            // The page itself is the same; the button links to the dialog.
            assert!(page.contains("href=\"/p/p1/people/ana?confirm=forget\""));
        }
    }

    #[test]
    fn the_danger_zone_is_the_last_card_of_the_person_page() {
        for confirm in [None, Some("forget")] {
            let html = person_page(confirm);
            let last = html.rfind("class=\"card").unwrap();
            assert!(
                html[last..].starts_with("class=\"card danger\""),
                "{confirm:?}: {}",
                &html[last..]
            );
            assert!(
                !html.contains("style=")
                    && !crate::palette_script::without_palette(&html).contains("<script")
            );
        }
    }

    /// A busy person's page lists their latest events only, links to all
    /// of them, and still ends on the danger zone (#590).
    #[test]
    fn the_person_page_lists_the_latest_events_and_links_to_all() {
        let rows: Vec<EventRow> = (0..crate::explore::LATEST + 40)
            .map(|i| EventRow {
                timestamp: format!("2026-11-26 {:02}:{:02}:00", 23 - i / 60, 59 - i % 60),
                uuid: format!("e{i}"),
                event: format!("ev-{i}"),
                distinct_id: "ana".into(),
                role: None,
                path: Some("/home".into()),
                feature: None,
                release: None,
                session_id: None,
                browser: None,
            })
            .collect();
        let html = person(
            &P,
            crate::PersonPage {
                who: "ana",
                person: None,
                roles: &[],
                replays: &[],
                events: &rows,
                plans: &[],
                story: None,
                mood: &[],
            },
            "UTC",
            true,
            None,
        )
        .into_string();
        let listed = rows
            .iter()
            .filter(|r| html.contains(&format!(">{}<", r.event)))
            .count();
        assert!(listed > 0 && listed < rows.len(), "{listed}");
        assert!(listed <= crate::explore::LATEST);
        // The newest are the ones listed.
        assert!(html.contains(">ev-0<"));
        let all = "href=\"/p/p1/events?person=ana&amp;days=90\"";
        assert!(html.matches(all).count() >= 2, "header and table head");
        // The trail ends on the person, its section one step back.
        let trail = &html[html.find("class=\"crumbs\"").unwrap()..];
        let trail = &trail[..trail.find("</nav>").unwrap()];
        assert!(trail.contains("aria-current=\"page\">ana<"), "{trail}");
        assert!(trail.contains("href=\"/p/p1/audience\""), "{trail}");
        let last = html.rfind("class=\"card").unwrap();
        assert!(html[last..].starts_with("class=\"card danger\""));
        // One action in view; export and forget under ⋯, forget last
        // and through its confirmation (v3 B6).
        let head = &html[html.find("class=\"entity\"").unwrap()..];
        let head = &head[..head.find("class=\"kpis\"").unwrap()];
        assert_eq!(head.matches("class=\"btn\"").count(), 1, "{head}");
        let menu = &head[head.find("id=\"person-more\" popover").unwrap()..];
        let export = menu.find("href=\"/p/p1/people/ana/export.json\"").unwrap();
        let forget = menu
            .find("href=\"/p/p1/people/ana?confirm=forget\"")
            .unwrap();
        assert!(export < forget, "{menu}");
    }

    #[test]
    fn a_viewer_gets_no_danger_zone_and_no_dialog() {
        let html = person(
            &P,
            crate::PersonPage {
                who: "ana",
                person: None,
                roles: &[],
                replays: &[],
                events: &[],
                plans: &[],
                story: None,
                mood: &[],
            },
            "UTC",
            false,
            Some(Confirm::Forget),
        )
        .into_string();
        assert!(!html.contains("card danger") && !html.contains("<dialog"));
        assert!(!html.contains("person-more") && !html.contains("export.json"));
    }

    #[test]
    fn a_persons_mood_answers_show_to_an_admin_only() {
        // #1120: their own answers, with what they wrote, for an admin.
        let answers = [openlens_engine::mood_score::PersonAnswer {
            at: "2026-12-20 14:00:00".into(),
            level: 1,
            text: Some("The export ate my notes".into()),
            feature: Some("export".into()),
        }];
        let page = |admin| {
            person(
                &P,
                crate::PersonPage {
                    who: "ana",
                    person: None,
                    roles: &[],
                    replays: &[],
                    events: &[],
                    plans: &[],
                    story: None,
                    mood: &answers,
                },
                "UTC",
                admin,
                None,
            )
            .into_string()
        };
        let html = page(true);
        assert!(html.contains("Mood check"), "{html}");
        assert!(html.contains("Not great") && html.contains("The export ate my notes"));
        let viewer = page(false);
        assert!(!viewer.contains("Mood check") && !viewer.contains("The export ate my notes"));
    }

    #[test]
    fn the_flag_editor_confirms_its_deletion_in_a_dialog() {
        let flag = openlens_flags::Flag {
            key: "new-editor".into(),
            description: String::new(),
            enabled: true,
            rollout: 10,
            roles: vec![],
            accounts: vec![],
            variants: vec![],
            rules: vec![],
            users: vec![],
            holdout: 0,
        };
        let plain = flag_edit(&P, Some(&flag), None, &[], None, true).into_string();
        let open = flag_edit(&P, Some(&flag), None, &[], Some(Confirm::Delete), true).into_string();
        assert!(!plain.contains("<dialog"));
        assert!(plain.contains("href=\"/p/p1/flags-edit?key=new-editor&amp;confirm=delete\""));
        let form = forms_to(&open, "/p/p1/flags/new-editor/delete");
        assert_eq!(form.len(), 1);
        assert_eq!(names(form[0]), vec!["confirm"]);
        let last = open.rfind("class=\"card").unwrap();
        assert!(open[last..].starts_with("class=\"card danger\""));
        // Another action's name does not open it.
        let other =
            flag_edit(&P, Some(&flag), None, &[], Some(Confirm::Forget), true).into_string();
        assert!(!other.contains("<dialog"));
        // Someone who can only look gets neither the form nor its deletion.
        let look =
            flag_edit(&P, Some(&flag), None, &[], Some(Confirm::Delete), false).into_string();
        assert!(
            !look.contains("method=\"post\" action=\"/p/p1/flags")
                && !look.contains("<dialog")
                && look.contains("Admins and App maintainers"),
            "{look}"
        );
    }

    #[test]
    fn the_tokens_page_confirms_sign_out_everywhere_with_the_same_post() {
        let mut v = TokensView {
            tokens: vec![],
            projects: vec![],
            created: None,
            notice: None,
            error: None,
            errors: crate::FormErrors::new(),
            tz: "UTC".into(),
            confirm: None,
            pending: None,
            admin_token_agent: None,
            members: vec![],
            me: None,
            owner_filter: None,
            without_owner: 0,
        };
        let plain = tokens(&v).into_string();
        assert!(!plain.contains(CONFIRM));
        assert!(forms_to(&plain, "/settings/sessions/revoke").is_empty());
        v.confirm = Some(Confirm::SignOut);
        let open = tokens(&v).into_string();
        let dialog = &open[open.find(CONFIRM).unwrap()..open.rfind("</dialog>").unwrap()];
        assert_eq!(forms_to(dialog, "/settings/sessions/revoke").len(), 1);
        let last = open.rfind("class=\"card").unwrap();
        assert!(open[last..].starts_with("class=\"card danger\""));
    }

    /// A row's destructive action (#681): no form posts it from the list;
    /// its link opens the dialog for that row only, whose form asks for the
    /// action's name, and the page behind it is inert.
    #[test]
    fn a_row_action_posts_only_from_its_own_dialog() {
        let row = |id: &str, label: &str| TokenRow {
            id: id.into(),
            label: label.into(),
            scope: "read".into(),
            projects: None,
            created_at: "2026-11-01T10:00:00Z".into(),
            last_used: None,
            last_client: None,
            owner: None,
            unused: false,
            reads_only: false,
        };
        let mut v = TokensView {
            tokens: vec![row("tok_a", "ci"), row("tok_b", "deploy")],
            projects: vec![],
            created: None,
            notice: None,
            error: None,
            errors: crate::FormErrors::new(),
            tz: "UTC".into(),
            confirm: None,
            pending: None,
            admin_token_agent: None,
            members: vec![],
            me: None,
            owner_filter: None,
            without_owner: 0,
        };
        let plain = tokens(&v).into_string();
        assert!(!plain.contains(CONFIRM) && !plain.contains(" inert"));
        for id in ["tok_a", "tok_b"] {
            assert!(forms_to(&plain, &format!("/settings/tokens/{id}/revoke")).is_empty());
            assert!(plain.contains(&format!(
                "href=\"/settings/tokens?confirm=revoke&amp;item={id}\""
            )));
        }
        v.pending = Pending::parse(Some("revoke"), Some("tok_b"));
        let open = tokens(&v).into_string();
        assert_eq!(open.matches(CONFIRM).count(), 1);
        assert!(open.contains("<div class=\"shell\" inert>"));
        let form = forms_to(&open, "/settings/tokens/tok_b/revoke");
        assert_eq!(form.len(), 1);
        assert_eq!(names(form[0]), vec!["confirm"]);
        assert!(
            form[0].contains("<b class=\"mono\">revoke</b>"),
            "{}",
            form[0]
        );
        assert!(forms_to(&open, "/settings/tokens/tok_a/revoke").is_empty());
        // Another action on that row, a row not listed, or no row at all
        // opens nothing.
        for (action, item) in [
            ("delete", Some("tok_b")),
            ("revoke", Some("tok_c")),
            ("revoke", None),
        ] {
            v.pending = Pending::parse(Some(action), item);
            assert!(
                !tokens(&v).into_string().contains(CONFIRM),
                "{action} {item:?}"
            );
        }
    }

    #[test]
    fn the_typed_word_is_the_action_name_only() {
        assert!(Confirm::Revoke.typed(" Revoke "));
        for typed in ["", "yes", "revoked", "delete", "rev oke"] {
            assert!(!Confirm::Revoke.typed(typed), "{typed}");
        }
    }

    #[test]
    fn only_known_actions_parse() {
        for a in [
            Confirm::Forget,
            Confirm::Delete,
            Confirm::SignOut,
            Confirm::Remove,
            Confirm::Revoke,
            Confirm::Rotate,
        ] {
            assert_eq!(Confirm::parse(Some(a.as_str())), Some(a));
        }
        for raw in ["", "Forget", "forget ", "delete-all", "<b>"] {
            assert_eq!(Confirm::parse(Some(raw)), None, "{raw}");
        }
    }
}
