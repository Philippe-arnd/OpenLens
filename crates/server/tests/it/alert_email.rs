//! The alert emails are logged for their project (#1407), like what the
//! alert channels answer: the last one is the state, no address is kept.

use std::sync::atomic::Ordering;

use openlens_engine::commands::alerts::email::{EmailState, last};

use super::*;

fn owner() -> Vec<String> {
    vec![format!("owner{}example.com", '\u{40}')]
}

#[tokio::test]
async fn the_last_alert_email_is_the_state_and_no_address_is_kept() {
    let h = harness();
    let m = &h.state.meta;
    let project = m.projects().unwrap()[0].id.clone();
    let state = || last(true, m.alert_emails(&project).unwrap().into_iter().next());
    assert_eq!(state().state, EmailState::None);

    let (mailbox, url) = crate::digest_mail::mail_server();
    let to = owner();
    let send = || openlens_server::alert_email_for_tests(&h.state, &url, &to, &project);
    let refused = send().await.unwrap_err();
    let failed = state();
    assert_eq!(failed.state, EmailState::Failed);
    assert_eq!(failed.rule.as_deref(), Some("test"));
    assert_eq!(failed.error.as_deref(), Some(refused.as_str()));
    assert!(refused.contains("451"), "{refused}");
    let line = format!("{:?}", m.alert_emails(&project).unwrap()).to_lowercase();
    assert!(
        !line.contains('\u{40}') && !line.contains("example"),
        "{line}"
    );

    mailbox.up.store(true, Ordering::SeqCst);
    send().await.unwrap();
    let good = state();
    assert_eq!((good.state, good.error), (EmailState::Delivered, None));
    // An alert is plain text: only the digest has an HTML part.
    let message = mailbox.letters().remove(0).message;
    assert!(message.contains("text/plain") && !message.contains("multipart"));
    assert!(good.at >= failed.at);
}

#[tokio::test]
async fn an_address_that_is_not_one_is_not_repeated() {
    let h = harness();
    let project = h.state.meta.projects().unwrap()[0].id.clone();
    let to = vec![format!("not an address{}", '\u{40}')];
    let url = "smtp://127.0.0.1:1";
    let why = openlens_server::alert_email_for_tests(&h.state, url, &to, &project).await;
    assert!(why.is_err_and(|w| !w.contains('\u{40}')));
}

#[tokio::test]
async fn without_smtp_the_answer_says_not_set_up_and_can_be_sent_back() {
    let h = harness();
    let project = h.state.meta.projects().unwrap()[0].id.clone();
    let (_, token) = h
        .state
        .meta
        .create_api_token("write", None, "agent", openlens_meta::OWNER)
        .unwrap();
    // An email that failed before SMTP was taken away is not the news.
    let url = "smtp://127.0.0.1:1";
    let sent = openlens_server::alert_email_for_tests(&h.state, url, &owner(), &project).await;
    assert!(sent.is_err());
    let uri = format!("/api/projects/{project}/alerts");
    let (status, read) =
        crate::alert_rules::call(&h, "GET", &uri, &token, serde_json::Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(read["email_delivery"]["state"], "not_set_up", "{read}");
    assert!(read["email_delivery"]["error"].is_null(), "{read}");
    let (status, _) = crate::alert_rules::call(&h, "PUT", &uri, &token, read).await;
    assert_eq!(status, StatusCode::OK);
    let stored = h.state.meta.project_setting(&project, "alerts").unwrap();
    assert!(stored.is_some_and(|s| !s.contains("email_delivery")));
}
