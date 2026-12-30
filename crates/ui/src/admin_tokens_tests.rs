use super::*;

fn row(label: &str, scope: &str, last_used: Option<&str>) -> TokenRow {
    TokenRow {
        id: format!("tok_{label}"),
        label: label.into(),
        scope: scope.into(),
        projects: None,
        created_at: "2025-11-01T10:00:00Z".into(),
        last_used: last_used.map(str::to_owned),
        last_client: None,
        owner: Some("Ana".into()),
        unused: true,
        reads_only: false,
    }
}

fn view(tokens: Vec<TokenRow>) -> TokensView {
    TokensView {
        tokens,
        members: vec![("u_ana".into(), "Ana".into())],
        me: None,
        owner_filter: None,
        without_owner: 0,
        projects: vec![("shop".into(), "Shopfront".into())],
        created: None,
        notice: None,
        error: None,
        errors: FormErrors::new(),
        tz: "UTC".into(),
        confirm: None,
        pending: None,
        admin_token_agent: None,
    }
}

#[test]
fn the_sentence_states_facts_and_names_three_tokens_at_most() {
    let used = Some("2025-09-02T10:00:00Z");
    let html = tokens(&view(vec![row("laptop", "read", used)])).into_string();
    assert!(
        html.contains("has not been used since 2 Sep 2025"),
        "{html}"
    );
    let html = tokens(&view(vec![row("laptop", "read", None)])).into_string();
    assert!(html.contains("has never been used. It was made on 1 Nov 2025"));
    let five = ["a1", "b2", "c3", "d4", "e5"].map(|l| row(l, "read", used));
    let html = tokens(&view(five.into())).into_string();
    assert_eq!(html.matches("has not been used since").count(), 3);
    assert!(html.contains("2 others") && !html.contains("onsider revoking"));
}

#[test]
fn a_line_says_what_the_token_may_do_in_words() {
    for (scope, said) in [
        ("read", "Ana, reads, all projects"),
        ("write", "Ana, reads and writes, all projects"),
        ("admin", "Ana, everything, as an admin, all projects"),
        ("erase", "Ana, only erases people, Shopfront"),
    ] {
        let mut t = row("ci", scope, None);
        t.unused = false;
        if scope == "erase" {
            t.projects = Some(vec!["shop".into()]);
        }
        t.reads_only = scope == "write";
        let html = tokens(&view(vec![t])).into_string();
        assert!(html.contains(said), "{scope}: {html}");
        let why = html.contains("because its owner is a viewer");
        assert_eq!(why, scope == "write", "{scope}");
        assert!(!html.contains("Every owner"), "one owner needs no filter");
    }
}

#[test]
fn a_token_without_an_owner_can_be_given_one() {
    let mut t = row("old", "read", None);
    t.owner = None;
    let mut v = view(vec![t, row("ci", "read", None)]);
    v.without_owner = 1;
    let html = tokens(&v).into_string();
    assert!(html.contains(r#"action="/settings/tokens/tok_old/owner""#));
    assert!(!html.contains(r#"action="/settings/tokens/tok_ci/owner""#));
    assert!(html.contains("1 token has no owner") && html.contains("Every owner"));
}

#[test]
fn a_refused_token_comes_back_with_what_was_typed() {
    let mut v = view(vec![]);
    v.errors = FormErrors::form("no")
        .keep("token-label", "nightly")
        .keep("token-scope", "erase")
        .keep("token-projects", "shop");
    let html = tokens(&v).into_string();
    let dialog = crate::components::tests::dialog_of(&html, "create-token");
    for kept in [
        " open",
        r#"value="nightly""#,
        r#"value="erase" checked"#,
        r#"value="shop" checked"#,
    ] {
        assert!(dialog.contains(kept), "{kept}: {dialog}");
    }
}
