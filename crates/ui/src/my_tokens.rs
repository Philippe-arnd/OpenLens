//! My profile → API tokens (#807, D-127): the reader's own tokens, never
//! their values, each revocable through the confirmation dialog (#681).
//! Only admins create tokens, in Settings → API tokens.

use super::*;

/// What *My profile → API tokens* shows.
pub struct MyTokensView {
    /// The reader's own tokens (`tokens.list` with them as owner).
    pub tokens: Vec<TokenRow>,
    /// `?revoke=<id>`: the token whose revocation is being confirmed.
    pub revoke: Option<String>,
    /// What just happened.
    pub notice: Option<String>,
    /// What went wrong.
    pub error: Option<String>,
}

/// The page itself.
const PAGE: &str = "/me/tokens";

/// My profile → API tokens: label, scope and projects, last use and
/// client; a Revoke link per token that opens its typed confirmation.
pub fn my_tokens(v: &MyTokensView) -> Markup {
    let when = |t: &str| t.get(..16).unwrap_or(t).replace('T', " ");
    let pending = v
        .revoke
        .as_deref()
        .and_then(|id| v.tokens.iter().find(|t| t.id == id));
    layout(
        "Your API tokens",
        None,
        html! {
            div.heading { div {
                h1 { "Your API tokens" }
                p.muted { "Only an admin creates tokens: ask one when you need a token. Here you see yours (never their values) and revoke those you no longer use." }
            } }
            @if let Some(n) = &v.notice { p.notice role="status" { (n) } }
            @if let Some(e) = &v.error { p.alert role="alert" { (e) } }
            (crate::tables::TableCard {
                label: "Your tokens",
                head: html! { h2 { (icon("shield")) "Your tokens" } },
                cols: &[
                    crate::tables::Col::Shown("Label"), crate::tables::Col::Shown("Scope · projects"),
                    crate::tables::Col::Shown("Last used"), crate::tables::Col::Hidden("Actions"),
                ],
                body: html! {
                    @if v.tokens.is_empty() { tr { td.muted colspan="4" { "You hold no API token." } } }
                    @for t in &v.tokens {
                        tr {
                            td { (t.label) br; span.small.muted.mono { (t.id) } }
                            td.small {
                                span class={ "tag tone-" (match t.scope.as_str() { "admin" => "bad", "write" => "warn", _ => "info" }) } { (t.scope) }
                                " · "
                                @match &t.projects { Some(p) => (p.join(", ")), None => span.muted { "all projects" } }
                            }
                            td.when.muted {
                                (t.last_used.as_deref().map(when).unwrap_or_else(|| "Never used".into()))
                                @if let Some(c) = &t.last_client { br; span.small { (c) } }
                                @if t.unused { br; span.tag.tone-warn { "unused, consider revoking" } }
                            }
                            td { a.btn.ghost href={ (PAGE) "?revoke=" (crate::url_enc(&t.id)) } { "Revoke…" } }
                        }
                    }
                },
                foot: html! {},
            }
            .render())
            @if let Some(t) = pending {
                (crate::detail::confirm_dialog(
                    "Revoke this token?",
                    html! { b { (t.label) } " stops working at once, for every script or agent that uses it. Only an admin can make a new one." },
                    crate::detail::typed_form(
                        &format!("{PAGE}/{}/revoke", crate::url_enc(&t.id)),
                        "revoke",
                        "Revoke the token",
                        PAGE,
                    ),
                ))
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, label: &str) -> TokenRow {
        TokenRow {
            id: id.into(),
            label: label.into(),
            scope: "write".into(),
            projects: Some(vec!["shop".into()]),
            created_at: "2026-11-01T10:00:00Z".into(),
            last_used: Some("2026-11-20T08:30:00Z".into()),
            last_client: Some("Claude Code".into()),
            owner: None,
            unused: false,
            reads_only: false,
        }
    }

    /// No form revokes from the list: each Revoke link opens the dialog of
    /// its own token only, which asks for the word `revoke`.
    #[test]
    fn a_token_is_revoked_only_from_its_own_dialog() {
        let mut v = MyTokensView {
            tokens: vec![row("tok_a", "ci"), row("tok_b", "deploy")],
            revoke: None,
            notice: None,
            error: None,
        };
        let plain = my_tokens(&v).into_string();
        assert!(!plain.contains("<dialog") && !plain.contains("/revoke\""));
        assert!(plain.contains("href=\"/me/tokens?revoke=tok_b\""));
        assert!(plain.contains("Claude Code") && plain.contains("2026-11-20 08:30"));
        assert!(plain.contains("Only an admin creates tokens"));
        v.revoke = Some("tok_b".into());
        let open = my_tokens(&v).into_string();
        assert_eq!(open.matches("<dialog").count(), 1);
        assert!(open.contains("action=\"/me/tokens/tok_b/revoke\""));
        assert!(!open.contains("action=\"/me/tokens/tok_a/revoke\""));
        assert!(open.contains("name=\"confirm\""));
        // A token not listed (someone else's) opens nothing.
        v.revoke = Some("tok_z".into());
        assert!(!my_tokens(&v).into_string().contains("<dialog"));
    }
}
