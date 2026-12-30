//! *Storage* in the administration (#1429): one line saved at a time, and
//! old days that move to S3 only on purpose.

use super::*;

const PLAN: &str = "/settings/storage/backups";
const MOVE: &str = "/settings/storage/cold";

fn plan(h: &Harness) -> serde_json::Value {
    let kept = h.state.meta.setting("backup:plan").unwrap().unwrap();
    serde_json::from_str(&kept).unwrap()
}

#[tokio::test]
async fn a_line_of_the_plan_leaves_the_others_as_they_are() {
    let h = harness();
    let owner = login_cookie(&h).await;
    for form in [
        "line=when&schedule=weekly&hour=4&weekday=2",
        "line=keep&keep=5&dir=&to_s3=on",
        "line=when&schedule=daily&hour=6&weekday=2",
    ] {
        let (s, page) = post_form_body(&h, PLAN, &owner, form).await;
        assert_eq!(s, StatusCode::OK, "{page}");
    }
    let p = plan(&h);
    assert_eq!(p["schedule"], "daily");
    assert_eq!(p["hour"], 6);
    assert_eq!(p["keep"], 5);
    assert_eq!(p["to_s3"], true);
    // The box that is not ticked says no.
    post_form_body(&h, PLAN, &owner, "line=keep&keep=5&dir=").await;
    assert_eq!(plan(&h)["to_s3"], false);

    // Refused: the line is open with what was typed, and nothing changes.
    let (s, page) = post_form_body(&h, PLAN, &owner, "line=keep&keep=61&dir=").await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(page.contains("error-summary") && page.contains("value=\"61\""));
    assert_eq!(plan(&h)["keep"], 5);
}

#[tokio::test]
async fn old_days_move_to_s3_only_with_a_working_copy_and_the_word_typed() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let on = || h.state.meta.setting("s3_cold").unwrap().unwrap_or_default() == "on";
    let ask = "/settings/storage?confirm=move";
    let asked = async || {
        let page = body_text(get(&h, ask, Some(&owner), false).await).await;
        page.contains("S3 becomes the only copy")
    };
    let refused = async |form: &str| {
        let (s, page) = post_form_body(&h, MOVE, &owner, form).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{form}");
        assert!(page.contains("Nothing changed"), "{form}");
        assert!(!on(), "{form}");
    };
    refused("confirm=move").await;
    assert!(!asked().await, "no copy yet");

    let save = "action=save&bucket=kept&endpoint=http://127.0.0.1:9&access_key=A&secret=S1";
    post_form(&h, "/settings/storage/s3", &owner, save).await;
    refused("confirm=move").await;
    let m = &h.state.meta;
    m.set_setting("s3:last_ok", &chrono::Utc::now().to_rfc3339())
        .unwrap();
    m.set_setting("s3:last_error", "it does not answer")
        .unwrap();
    refused("confirm=move").await;
    m.set_setting("s3:last_error", "").unwrap();
    assert!(asked().await);
    for form in ["", "on=on", "confirm=yes"] {
        refused(form).await;
    }
    let (s, _) = post_form_body(&h, MOVE, &owner, "confirm=move").await;
    assert_eq!(s, StatusCode::OK);
    assert!(on());
    // Off needs neither.
    m.set_setting("s3:last_error", "it does not answer")
        .unwrap();
    post_form(&h, MOVE, &owner, "on=off").await;
    assert!(!on());
}

#[tokio::test]
async fn the_files_of_the_bucket_open_in_their_line() {
    let h = harness();
    let owner = login_cookie(&h).await;
    let page = async |uri: &str| body_text(get(&h, uri, Some(&owner), false).await).await;
    assert!(!page("/settings/storage").await.contains("What is on S3"));
    h.state.meta.set_setting("s3:bucket", "kept").unwrap();
    assert!(page("/settings/storage").await.contains("edit=on-s3"));
    let html = page("/settings/storage?look=s3").await;
    assert!(html.contains("The bucket could not be read"), "{html}");
}
