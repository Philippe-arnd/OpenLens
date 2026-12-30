//! The email of a login link: plain text, to an account alone.

use std::sync::atomic::Ordering;

use super::digest_mail::mail_server;
use super::*;

/// The digest has an HTML part beside its text (D-436), sent by the same
/// function. A login link has none: what it opens is written out (#1519).
#[tokio::test]
async fn the_email_of_a_login_link_is_plain_text() {
    let h = harness();
    let address = |name: &str| format!("{name}{}example.com", '\u{40}');
    let (ana, nobody) = (address("ana"), address("nobody"));
    h.state.meta.upsert_user(&ana, "viewer", None).unwrap();
    let (mailbox, url) = mail_server();
    mailbox.up.store(true, Ordering::SeqCst);
    let base = "https://lens.example.com";
    for to in [&nobody, &ana] {
        openlens_server::login_email_for_tests(&h.state, &url, base, to).await;
    }
    let letters = mailbox.letters();
    assert_eq!(letters.len(), 1, "nothing to who has no account");
    let letter = &letters[0];
    assert_eq!(letter.to, [ana]);
    let (head, _) = letter.message.split_once("\n\n").unwrap();
    let head = head.to_lowercase();
    assert!(head.contains("content-type: text/plain"), "{head}");
    assert!(!head.contains("multipart"), "{head}");
    let whole = &letter.parts()[0];
    let (_, text) = whole.split_once("\n\n").unwrap();
    assert!(!text.contains('<'), "no HTML: {text}");
    // The link is whole in the text, and it opens a session.
    let link = text.lines().find_map(|l| l.strip_prefix(base)).unwrap();
    let r = use_link(&h, link).await;
    assert!(r.headers().contains_key("set-cookie"), "{link}");
}
