//! The weekly digest by email: a mail server that is down on Monday morning
//! delays it and does not lose it, and nobody gets it twice.

use std::io::{BufRead, BufReader};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use chrono::{DateTime, Datelike, Duration, NaiveTime, Utc};

use super::*;

/// What the mail server does: whether it takes emails, how many it refused
/// and how many it took.
#[derive(Default)]
pub(crate) struct Mailbox {
    pub(crate) up: AtomicBool,
    refused: AtomicUsize,
    taken: AtomicUsize,
}

impl Mailbox {
    fn counts(&self) -> (usize, usize) {
        (
            self.refused.load(Ordering::SeqCst),
            self.taken.load(Ordering::SeqCst),
        )
    }
}

/// One SMTP conversation, enough of it for a plain email.
fn talk(c: TcpStream, m: &Mailbox) -> std::io::Result<()> {
    let mut out = c.try_clone()?;
    let mut lines = BufReader::new(c).lines();
    out.write_all(b"220 test\r\n")?;
    while let Some(line) = lines.next() {
        let line = line?.to_ascii_uppercase();
        // A refusal names the address, as real servers do.
        let refusal = format!("451 {line} try later\r\n");
        let answer: &[u8] = if line.starts_with("MAIL") && !m.up.load(Ordering::SeqCst) {
            m.refused.fetch_add(1, Ordering::SeqCst);
            refusal.as_bytes()
        } else if line.starts_with("DATA") {
            out.write_all(b"354 go on\r\n")?;
            for text in lines.by_ref() {
                if text? == "." {
                    break;
                }
            }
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
fn monday() -> DateTime<Utc> {
    let today = Utc::now().date_naive();
    let back = i64::from(today.weekday().num_days_from_monday());
    (today - Duration::days(back))
        .and_time(NaiveTime::MIN)
        .and_utc()
        + Duration::hours(7)
}

async fn with_a_user() -> Harness {
    let h = harness();
    post(&h, "/capture", batch(&h.key), false).await;
    openlens_server::flush_now(&h.state).unwrap();
    h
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
