//! Each person chooses to receive the digest (#1446, D-436): for themselves
//! only, checked again when the email goes out, one email each.

use std::sync::atomic::Ordering;

use chrono::Duration;
use openlens_meta::User;

use super::digest_mail::{Letter, mail_server, monday, seen};
use super::team::api_as;
use super::*;

const ROUTE: &str = "/api/projects/default/digest/email";

fn address(name: &str) -> String {
    format!("{name}{}example.com", '\u{40}')
}

/// Two apps with a user last week each, and a third without one.
fn two_apps() -> Harness {
    let h = harness();
    for name in ["Shop", "Quiet"] {
        h.state.meta.create_project(name, None).unwrap();
    }
    let at = monday() - Duration::hours(8);
    let events = [seen("default", at), seen("shop", at)];
    h.state.writer.lock().unwrap().append(&events).unwrap();
    openlens_server::flush_now(&h.state).unwrap();
    h
}

/// A viewer of `sees`, who asked for the digest of `asks`.
fn reader(h: &Harness, name: &str, sees: &[&str], asks: &[&str]) -> User {
    let sees: Vec<String> = sees.iter().map(|p| (*p).to_owned()).collect();
    let m = &h.state.meta;
    let u = m.upsert_user(&address(name), "viewer", Some(&sees));
    let u = u.unwrap();
    for project in asks {
        m.set_digest_reader(project, &u.id, true).unwrap();
    }
    u
}

fn one(all: &[Letter], who: &User) -> String {
    let mut theirs = all.iter().filter(|l| l.to == [who.email.clone()]);
    let first = theirs.next().unwrap_or_else(|| panic!("no email"));
    assert!(theirs.next().is_none(), "one email each");
    first.text()
}

#[tokio::test]
async fn a_person_chooses_for_themselves_and_the_admin_token_is_nobody() {
    let h = harness();
    let m = &h.state.meta;
    let cookie = invite(
        &h,
        serde_json::json!({"email": address("ana"), "role": "viewer", "projects": ["default"]}),
    )
    .await;
    let ana = m.user_by_email(&address("ana")).unwrap().unwrap();
    let form = "/p/default/digest/email";
    for (choice, on) in [("on", true), ("off", false), ("on", true)] {
        let body = format!("email={choice}");
        let status = post_form(&h, form, &cookie, &body).await;
        assert_eq!(status, StatusCode::SEE_OTHER, "{choice}");
        assert_eq!(m.reads_digest("default", &ana.id).unwrap(), on);
    }
    let other = post_form(&h, "/p/elsewhere/digest/email", &cookie, "email=on").await;
    assert!(other.is_client_error(), "{other}");

    // Who and what in the audit log; the address only as its actor.
    let log = m.audit_log(10).unwrap();
    let line = log.iter().find(|x| x.3 == "digest.unsubscribe");
    let (_, actor, project, _, detail) = line.unwrap();
    assert_eq!((actor, project.as_deref()), (&ana.email, Some("default")));
    assert!(!detail.contains('\u{40}'), "{detail}");

    // Their own read token does the same.
    let its = ["default".to_owned()];
    let (_, token) = m
        .create_api_token("read", Some(&its), "agent", &ana.id)
        .unwrap();
    let (status, v) = api_as(&h, "DELETE", ROUTE, &token, "").await;
    assert_eq!((status, &v["subscribed"]), (StatusCode::OK, &false.into()));
    assert!(!m.reads_digest("default", &ana.id).unwrap());
    let (status, v) = api_as(&h, "PUT", ROUTE, &token, "").await;
    assert_eq!((status, &v["subscribed"]), (StatusCode::OK, &true.into()));
    let shop = m.create_project("Shop", None).unwrap().id;
    let there = format!("/api/projects/{shop}/digest/email");
    let (status, _) = api_as(&h, "PUT", &there, &token, "").await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Nobody has no address.
    let (status, v) = api_as(&h, "PUT", ROUTE, "adm_test", "").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(v["message"].as_str().unwrap().contains("nobody"), "{v}");
    let owner = login_cookie(&h).await;
    let (status, html) = post_form_body(&h, form, &owner, "email=on").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(html.contains("sign in as yourself"), "{html}");
    assert_eq!(m.digest_readers("default").unwrap(), [ana.id]);
}

#[tokio::test]
async fn an_email_goes_to_those_who_asked_and_may_still_open_the_project() {
    let h = two_apps();
    let m = &h.state.meta;
    let ana = reader(&h, "ana", &["default", "shop"], &["default", "shop"]);
    let bo = reader(&h, "bo", &["default", "shop"], &["shop"]);
    // Nobody came to the third app: no email about it.
    reader(&h, "gil", &["quiet"], &["quiet"]);
    let off = reader(&h, "cy", &["default"], &["default"]);
    m.set_user_disabled(&off.id, true).unwrap();
    let gone = reader(&h, "dee", &["default"], &["default"]);
    m.delete_user(&gone.id).unwrap();
    let moved = reader(&h, "eve", &["default"], &["default"]);
    let elsewhere = ["shop".to_owned()];
    m.upsert_user(&moved.email, "viewer", Some(&elsewhere))
        .unwrap();

    let (mailbox, url) = mail_server();
    mailbox.up.store(true, Ordering::SeqCst);
    openlens_server::digest_for_tests(&h.state, &url, &[], monday()).await;
    let got = mailbox.letters();
    assert_eq!(got.len(), 2, "Ana and Bo only");
    let both = one(&got, &ana);
    assert!(both.contains("Your week across 2 projects"), "{both}");
    assert!(both.contains("/p/default") && both.contains("/p/shop"));
    assert!(!both.contains(&bo.email), "no address of another");
    let shop = one(&got, &bo);
    assert!(shop.contains("Shop: your week"), "{shop}");
    assert!(!shop.contains("/p/default"), "{shop}");
}

#[tokio::test]
async fn who_is_in_the_servers_list_too_gets_one_email() {
    let h = two_apps();
    let ana = reader(&h, "ana", &["default"], &["default"]);
    let bo = reader(&h, "bo", &["shop"], &["shop"]);
    let (mailbox, url) = mail_server();
    mailbox.up.store(true, Ordering::SeqCst);
    let list = [ana.email.clone()];
    openlens_server::digest_for_tests(&h.state, &url, &list, monday()).await;
    let got = mailbox.letters();
    assert_eq!(got.len(), 2);
    assert!(one(&got, &ana).contains("/p/shop"), "the list: every app");
    assert!(!one(&got, &bo).contains("/p/default"));
}

#[tokio::test]
async fn a_failure_for_one_person_is_tried_again_for_that_person() {
    let h = two_apps();
    let ana = reader(&h, "ana", &["default"], &["default"]);
    let bo = reader(&h, "bo", &["default"], &["default"]);
    let (mailbox, url) = mail_server();
    mailbox.up.store(true, Ordering::SeqCst);
    *mailbox.refuses.lock().unwrap() = bo.email.clone();
    openlens_server::digest_for_tests(&h.state, &url, &[], monday()).await;
    let got = mailbox.letters();
    assert_eq!(got.len(), 1);
    one(&got, &ana);
    mailbox.refuses.lock().unwrap().clear();
    for minutes in [10, 30, 300] {
        let at = monday() + Duration::minutes(minutes);
        openlens_server::digest_for_tests(&h.state, &url, &[], at).await;
    }
    let got = mailbox.letters();
    assert_eq!(got.len(), 1, "Bo, once");
    one(&got, &bo);
}

#[tokio::test]
async fn an_owner_who_asked_reads_their_features_first() {
    let h = two_apps();
    let ana = reader(&h, "ana", &["default"], &["default"]);
    let bo = reader(&h, "bo", &["default"], &["default"]);
    let map = format!(
        "features:\n  - key: home\n    name: Home page\n    owner: {}\n    entry: {{ routes: ['/'] }}\n",
        ana.email
    );
    h.state.meta.save_feature_map("default", &map).unwrap();
    let (mailbox, url) = mail_server();
    mailbox.up.store(true, Ordering::SeqCst);
    openlens_server::digest_for_tests(&h.state, &url, &[], monday()).await;
    let got = mailbox.letters();
    assert!(one(&got, &ana).contains("## Your features"));
    assert!(!one(&got, &bo).contains("## Your features"));
}

/// The text first, whole, then the same week in HTML (#1447).
#[tokio::test]
async fn the_email_has_a_text_and_an_html_part_that_link_to_this_server_only() {
    let h = two_apps();
    let ana = reader(&h, "ana", &["default", "shop"], &["default", "shop"]);
    let (mailbox, url) = mail_server();
    mailbox.up.store(true, Ordering::SeqCst);
    openlens_server::digest_for_tests(&h.state, &url, &[], monday()).await;
    let got = mailbox.letters().remove(0);
    assert!(got.message.contains("multipart/alternative"));
    let parts = got.parts();
    let [text, html] = parts.as_slice() else {
        panic!("{} parts", parts.len());
    };
    assert!(text.starts_with("Content-Type: text/plain"), "{text}");
    assert!(text.contains("# Your week across 2 projects"), "{text}");
    assert!(text.contains("All projects at once: "), "{text}");
    assert!(html.starts_with("Content-Type: text/html"), "{html}");
    for part in [text, html] {
        assert!(part.contains("you asked for it"), "{part}");
        assert!(part.contains("/p/shop/digest"), "{part}");
        assert!(!part.contains(&ana.email), "no address in what it says");
    }
    // As the links of the text, when no public URL is set.
    let links: Vec<&str> = html.split(" href=\"").skip(1).collect();
    assert!(links.len() > 4, "{html}");
    for link in links {
        assert!(link.starts_with("http://localhost:8686/"), "{link}");
    }
}
