//! The weekly digest by email: a mail server that is down on Monday morning
//! delays it and does not lose it, and nobody gets it twice.

use std::io::{BufRead, BufReader};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use chrono::{DateTime, Datelike, Duration, NaiveTime, Utc};

use super::*;

/// An email it took: who it was for, and the message as it was sent.
#[derive(Clone)]
pub(crate) struct Letter {
    pub(crate) to: Vec<String>,
    pub(crate) message: String,
}

impl Letter {
    /// Its parts in their order, decoded: one for a plain email.
    pub(crate) fn parts(&self) -> Vec<String> {
        let Some((_, rest)) = self.message.split_once("boundary=\"") else {
            return vec![decoded(&self.message)];
        };
        let mark = format!("--{}", rest.split('"').next().unwrap());
        let parts = self.message.split(&mark).skip(1);
        parts
            .filter(|p| !p.starts_with("--"))
            .map(|p| decoded(p.trim_start()))
            .collect()
    }

    /// Its headers, then its parts, decoded.
    pub(crate) fn text(&self) -> String {
        let head = self.message.split("\n\n").next().unwrap();
        format!("{head}\n{}", self.parts().join("\n"))
    }
}

/// A message or one of its parts, as it reads: the long lines joined and the
/// characters outside of ASCII put back.
pub(crate) fn decoded(part: &str) -> String {
    let (head, body) = part.split_once("\n\n").unwrap();
    assert!(!head.to_lowercase().contains("base64"), "{head}");
    if !head.to_lowercase().contains("quoted-printable") {
        return part.to_owned();
    }
    let joined = body.replace("=\n", "");
    let mut bytes = Vec::new();
    let mut rest = joined.as_bytes();
    while let Some((first, after)) = rest.split_first() {
        let hex = after.get(..2).filter(|_| *first == b'=');
        let hex = hex.and_then(|h| std::str::from_utf8(h).ok());
        match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(b) => {
                bytes.push(b);
                rest = &after[2..];
            }
            None => {
                bytes.push(*first);
                rest = after;
            }
        }
    }
    format!("{head}\n\n{}", String::from_utf8(bytes).unwrap())
}

/// What the mail server does: whether it takes emails, how many it refused
/// and how many it took.
#[derive(Default)]
pub(crate) struct Mailbox {
    pub(crate) up: AtomicBool,
    refused: AtomicUsize,
    taken: AtomicUsize,
    /// An address it takes nothing for; empty: none.
    pub(crate) refuses: Mutex<String>,
    letters: Mutex<Vec<Letter>>,
}

impl Mailbox {
    fn counts(&self) -> (usize, usize) {
        (
            self.refused.load(Ordering::SeqCst),
            self.taken.load(Ordering::SeqCst),
        )
    }

    /// The emails it took since the last call.
    pub(crate) fn letters(&self) -> Vec<Letter> {
        std::mem::take(&mut *self.letters.lock().unwrap())
    }
}

/// One SMTP conversation, enough of it for a plain email.
fn talk(c: TcpStream, m: &Mailbox) -> std::io::Result<()> {
    let mut out = c.try_clone()?;
    let mut lines = BufReader::new(c).lines();
    out.write_all(b"220 test\r\n")?;
    let mut to = Vec::new();
    while let Some(line) = lines.next() {
        let line = line?;
        let for_whom = line.split_once('<').and_then(|(_, a)| a.split_once('>'));
        let for_whom = for_whom.map_or("", |(a, _)| a).to_owned();
        let line = line.to_ascii_uppercase();
        let refuses = m.refuses.lock().unwrap().clone();
        // A refusal names the address, as real servers do.
        let refusal = format!("451 {line} try later\r\n");
        let answer: &[u8] = if line.starts_with("MAIL") && !m.up.load(Ordering::SeqCst) {
            m.refused.fetch_add(1, Ordering::SeqCst);
            refusal.as_bytes()
        } else if line.starts_with("MAIL") {
            to.clear();
            b"250 ok\r\n"
        } else if line.starts_with("RCPT") && !refuses.is_empty() && for_whom == refuses {
            m.refused.fetch_add(1, Ordering::SeqCst);
            refusal.as_bytes()
        } else if line.starts_with("RCPT") {
            to.push(for_whom);
            b"250 ok\r\n"
        } else if line.starts_with("DATA") {
            out.write_all(b"354 go on\r\n")?;
            let mut message = String::new();
            for text in lines.by_ref() {
                let text = text?;
                if text == "." {
                    break;
                }
                message.push_str(&text);
                message.push('\n');
            }
            m.letters.lock().unwrap().push(Letter {
                to: to.clone(),
                message,
            });
            m.taken.fetch_add(1, Ordering::SeqCst);
            b"250 taken\r\n"
        } else if line.starts_with("QUIT") {
            out.write_all(b"221 bye\r\n")?;
            return Ok(());
        } else {
            b"250 ok\r\n"
        };
        out.write_all(answer)?;
    }
    Ok(())
}

/// A mail server on this machine, and its address.
pub(crate) fn mail_server() -> (Arc<Mailbox>, String) {
    let mailbox = Arc::new(Mailbox::default());
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("smtp://{}", server.local_addr().unwrap());
    let m = mailbox.clone();
    std::thread::spawn(move || {
        for c in server.incoming().flatten() {
            let _ = talk(c, &m);
        }
    });
    (mailbox, url)
}

/// Monday of this week, at 7:00 UTC.
pub(crate) fn monday() -> DateTime<Utc> {
    let today = Utc::now().date_naive();
    let back = i64::from(today.weekday().num_days_from_monday());
    (today - Duration::days(back))
        .and_time(NaiveTime::MIN)
        .and_utc()
        + Duration::hours(7)
}

/// A user of `project`, who came at `at`.
pub(crate) fn seen(project: &str, at: DateTime<Utc>) -> openlens_event::Event {
    openlens_event::Event {
        uuid: format!("seen-{project}"),
        project: project.into(),
        event: "$pageview".into(),
        distinct_id: "u1".into(),
        session_id: Some("s1".into()),
        timestamp: at,
        received_at: at,
        url: None,
        path: Some("/".into()),
        feature: None,
        role: None,
        account: None,
        plan: None,
        environment: "production".into(),
        release: None,
        flags: None,
        properties: "{}".into(),
    }
}

/// A server with one user, who came at `at`.
async fn with_a_user_at(at: DateTime<Utc>) -> Harness {
    let h = harness();
    let seen = seen("default", at);
    h.state.writer.lock().unwrap().append(&[seen]).unwrap();
    openlens_server::flush_now(&h.state).unwrap();
    h
}

/// The email of a Monday covers the week that ended the day before: the
/// user came on its last evening.
async fn with_a_user() -> Harness {
    with_a_user_at(monday() - Duration::hours(8)).await
}

/// Nothing goes out for the week that has just started, nor for one before
/// the two that the email compares.
#[tokio::test]
async fn the_email_covers_the_week_that_ended_the_day_before() {
    for (hours, sent) in [(-8, 1), (1, 0), (-15 * 24, 0)] {
        let h = with_a_user_at(monday() + Duration::hours(hours)).await;
        let (mailbox, url) = mail_server();
        mailbox.up.store(true, Ordering::SeqCst);
        openlens_server::digest_for_tests(&h.state, &url, &owner(), monday()).await;
        assert_eq!(mailbox.counts(), (0, sent), "{hours} hours from Monday");
    }
}

fn owner() -> Vec<String> {
    vec![format!("owner{}example.com", '@')]
}

#[tokio::test]
async fn a_digest_that_could_not_be_sent_goes_out_later_and_once() {
    let h = with_a_user().await;
    let (mailbox, url) = mail_server();
    let to = owner();
    openlens_server::digest_for_tests(&h.state, &url, &to, monday()).await;
    assert_eq!(mailbox.counts(), (1, 0));
    mailbox.up.store(true, Ordering::SeqCst);
    for minutes in [10, 20, 30, 300] {
        let at = monday() + Duration::minutes(minutes);
        openlens_server::digest_for_tests(&h.state, &url, &to, at).await;
    }
    assert_eq!(mailbox.counts(), (1, 1));
}

#[tokio::test]
async fn a_digest_nobody_takes_is_not_tried_all_day() {
    let h = with_a_user().await;
    let (mailbox, url) = mail_server();
    let to = owner();
    let passes = 16 * 6;
    for k in 0..passes {
        let at = monday() + Duration::minutes(10 * k);
        openlens_server::digest_for_tests(&h.state, &url, &to, at).await;
    }
    let (refused, taken) = mailbox.counts();
    assert!(
        refused > 1 && refused < 10,
        "{refused} tries in {passes} passes"
    );
    assert_eq!(taken, 0);
}

#[tokio::test]
async fn a_digest_whose_mark_cannot_be_stored_is_not_sent() {
    let h = with_a_user().await;
    let (mailbox, url) = mail_server();
    mailbox.up.store(true, Ordering::SeqCst);
    h.state.meta.lose_table_for_tests("settings").unwrap();
    openlens_server::digest_for_tests(&h.state, &url, &owner(), monday()).await;
    assert_eq!(mailbox.counts(), (0, 0));
}
