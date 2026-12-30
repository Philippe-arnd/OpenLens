//! The list of channels, a line at a time (#1418).

use super::*;

/// Its first error comes back in the form of its own line, with what was
/// typed and without the secrets.
#[tokio::test]
async fn a_refused_edit_comes_back_open_in_its_line() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let add = |target: &str| format!("target={target}&label=phone&format=");
    for (scope, page) in [
        ("/p/default", "/p/default/settings/alerts"),
        ("", "/settings/alerts"),
    ] {
        let channels = format!("{scope}/settings/alerts/channels");
        let added = post_form(&h, &channels, &owner, &add("my-secret-topic")).await;
        assert_eq!(added, StatusCode::SEE_OTHER);
        let kept = h.state.meta.all_alert_channels().unwrap();
        let id = kept.iter().map(|c| c.id).max().unwrap();
        let (status, html) = post_form_body(
            &h,
            &format!("{channels}/{id}/edit"),
            &owner,
            "target=has+secret+space&label=tablet&format=",
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{page}");
        let line = &html[html.find(&format!("id=\"channel-{id}\"")).unwrap()..];
        assert!(line[..line.find('>').unwrap()].contains("open"), "{page}");
        assert!(line.contains("value=\"tablet\""), "{page}");
        assert!(
            html.contains(&format!("href=\"#channel-{id}-target\"")),
            "{page}"
        );
        assert!(
            !html.contains("secret space") && !html.contains("my-secret"),
            "{page}"
        );
        // The dialog of a new channel is not the form that failed.
        assert!(!html.contains("id=\"add-channel\" popover open"), "{page}");
        // The page opens the line that the address names.
        let html =
            body_text(get(&h, &format!("{page}?item={id}"), Some(&owner), false).await).await;
        let line = &html[html.find(&format!("id=\"channel-{id}\"")).unwrap()..];
        assert!(line[..line.find('>').unwrap()].contains("open"), "{page}");
        assert!(line.contains("Not used yet"), "{page}");
    }
    let labels = h.state.meta.all_alert_channels().unwrap();
    assert!(
        labels.iter().all(|c| c.label == "phone"),
        "nothing was saved"
    );
}
