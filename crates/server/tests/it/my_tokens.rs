//! A member's own API tokens on My profile, and the count per member on
//! the Team page (#807, D-127).

use super::team::api_as;
use super::*;

/// An address on the example domain, built so no literal sits here.
fn address(name: &str) -> String {
    format!("{name}{}example.org", '@')
}

/// A token for `owner` (an email), made by the admin: its id and value.
async fn token_for(h: &Harness, owner: &str, label: &str) -> (String, String) {
    let body = serde_json::json!({
        "scope": "read",
        "projects": ["default"],
        "label": label,
        "owner": owner,
    })
    .to_string();
    let (s, v) = api_as(h, "POST", "/api/tokens", "adm_test", &body).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    (
        v["info"]["id"].as_str().unwrap().to_owned(),
        v["token"].as_str().unwrap().to_owned(),
    )
}

#[tokio::test]
async fn a_member_sees_and_revokes_only_their_own_tokens() {
    let h = harness();
    let (mia, leo) = (address("mia"), address("leo"));
    let mut cookies = Vec::new();
    for who in [&mia, &leo] {
        cookies.push(
            invite(
                &h,
                serde_json::json!({"email": who, "role": "viewer", "projects": ["default"]}),
            )
            .await,
        );
    }
    let (mine, mine_value) = token_for(&h, &mia, "mia-ci").await;
    let (spare, _) = token_for(&h, &mia, "mia-cli").await;
    let (theirs, _) = token_for(&h, &leo, "leo-ci").await;

    // My profile lists my tokens, never their values, and no one else's.
    let r = get(&h, "/me/tokens", Some(&cookies[0]), false).await;
    assert_eq!(r.status(), StatusCode::OK);
    let html = body_text(r).await;
    assert!(html.contains("mia-ci") && html.contains("mia-cli"));
    assert!(!html.contains("leo-ci") && !html.contains(&theirs));
    assert!(!html.contains(&mine_value));
    assert!(html.contains("Only an admin creates tokens"));

    // The Team page counts each member's tokens.
    let admin = login_cookie(&h).await;
    let team = body_text(get(&h, "/users", Some(&admin), false).await).await;
    assert!(
        team.contains("2 tokens") && team.contains("1 token<"),
        "{team}"
    );

    // Someone else's token: refused, and it stays.
    let other = format!("/me/tokens/{theirs}/revoke");
    assert_eq!(
        post_form(&h, &other, &cookies[0], "confirm=revoke").await,
        StatusCode::FORBIDDEN
    );
    let ids = |h: &Harness| -> Vec<String> {
        h.state
            .meta
            .api_tokens()
            .unwrap()
            .into_iter()
            .map(|t| t.id)
            .collect()
    };
    assert!(ids(&h).contains(&theirs));

    // My own: not without the typed word, then gone.
    let path = format!("/me/tokens/{mine}/revoke");
    assert_eq!(
        post_form(&h, &path, &cookies[0], "confirm=yes").await,
        StatusCode::BAD_REQUEST
    );
    assert!(ids(&h).contains(&mine));
    assert!(
        post_form(&h, &path, &cookies[0], "confirm=revoke")
            .await
            .is_redirection()
    );
    let left = ids(&h);
    assert!(!left.contains(&mine));
    assert!(left.contains(&spare) && left.contains(&theirs));
    let after = body_text(get(&h, "/me/tokens", Some(&cookies[0]), false).await).await;
    assert!(!after.contains("mia-ci<") && after.contains("mia-cli"));
}
