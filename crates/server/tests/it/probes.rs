//! The uptime checks of a round run together (#1158): an app that does
//! not answer never delays another, their number is bounded, and one
//! target is never asked twice at once.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use super::*;

type Found = (bool, Option<u16>, Option<i64>, Option<String>);

/// A minute without any of the periodic work.
const MINUTE: u64 = 9;

fn down() -> Found {
    (false, Some(503), Some(1), Some("HTTP 503".into()))
}

/// A project whose address is `https://<host>.example`. Its health path is
/// set, so no detection asks the network.
fn app(h: &Harness, host: &str) -> String {
    let m = &h.state.meta;
    let p = m.create_project(host, None).unwrap().id;
    m.set_project_setting(&p, "app_url", &format!("https://{host}.example"))
        .unwrap();
    m.set_project_setting(&p, "alerts", r#"{"health_path":"/ping"}"#)
        .unwrap();
    p
}

fn is_down(h: &Harness, project: &str) -> bool {
    h.state
        .meta
        .open_incident(project, "down")
        .unwrap()
        .is_some()
}

/// The slow apps answer only once the healthy one was asked, as if they
/// all timed out: one after the other, the round would be stuck on the
/// first until it gives up.
#[tokio::test]
async fn slow_apps_do_not_delay_a_healthy_one_and_are_reported_down() {
    static HEALTHY: AtomicBool = AtomicBool::new(false);
    static STUCK: AtomicBool = AtomicBool::new(false);
    fn ask(url: &str) -> Found {
        if url.contains("healthy") {
            HEALTHY.store(true, Ordering::SeqCst);
            return (true, Some(200), Some(1), None);
        }
        let t = Instant::now();
        while !HEALTHY.load(Ordering::SeqCst) && !STUCK.load(Ordering::SeqCst) {
            if t.elapsed() > Duration::from_secs(20) {
                STUCK.store(true, Ordering::SeqCst);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        down()
    }
    let mut h = harness();
    openlens_server::probe_for_tests(&mut h.state, ask);
    let slow: Vec<String> = (0..12).map(|k| app(&h, &format!("slow{k}"))).collect();
    let healthy = app(&h, "zz-healthy");
    openlens_server::alert_tick(&h.state, MINUTE).await;
    assert!(
        !STUCK.load(Ordering::SeqCst),
        "the healthy app waited for the slow ones"
    );
    assert_eq!(h.state.meta.checks(&healthy, 0).unwrap().len(), 1);
    // A second failed check in a row takes each slow app down.
    openlens_server::alert_tick(&h.state, MINUTE).await;
    for p in &slow {
        assert!(is_down(&h, p), "{p}");
    }
    assert!(!is_down(&h, &healthy));
}

/// Two failed checks in a row are an outage even when the round between
/// them came late.
#[tokio::test]
async fn a_late_round_still_reports_an_app_that_is_down() {
    let mut h = harness();
    openlens_server::probe_for_tests(&mut h.state, |_| down());
    let p = app(&h, "late");
    let before = chrono::Utc::now().timestamp() - 300;
    h.state
        .meta
        .record_check(&p, before, false, Some(503), Some(1), Some("HTTP 503"))
        .unwrap();
    openlens_server::alert_tick(&h.state, MINUTE).await;
    assert!(is_down(&h, &p));
}

#[tokio::test]
async fn the_number_of_requests_at_once_is_bounded() {
    static NOW: AtomicUsize = AtomicUsize::new(0);
    static MOST: AtomicUsize = AtomicUsize::new(0);
    static ASKED: AtomicUsize = AtomicUsize::new(0);
    fn ask(_: &str) -> Found {
        let n = NOW.fetch_add(1, Ordering::SeqCst) + 1;
        MOST.fetch_max(n, Ordering::SeqCst);
        ASKED.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(20));
        NOW.fetch_sub(1, Ordering::SeqCst);
        (true, Some(200), Some(1), None)
    }
    let mut h = harness();
    openlens_server::probe_for_tests(&mut h.state, ask);
    let apps = 80;
    for k in 0..apps {
        app(&h, &format!("app{k}"));
    }
    openlens_server::alert_tick(&h.state, MINUTE).await;
    assert_eq!(ASKED.load(Ordering::SeqCst), apps, "each app once");
    assert!(MOST.load(Ordering::SeqCst) < apps, "never all at once");
}

#[tokio::test]
async fn two_rounds_never_ask_one_target_at_the_same_time() {
    static RUNNING: Mutex<Vec<String>> = Mutex::new(Vec::new());
    static OVERLAP: AtomicBool = AtomicBool::new(false);
    static ASKED: AtomicUsize = AtomicUsize::new(0);
    fn ask(url: &str) -> Found {
        ASKED.fetch_add(1, Ordering::SeqCst);
        {
            let mut r = RUNNING.lock().unwrap();
            if r.iter().any(|u| u == url) {
                OVERLAP.store(true, Ordering::SeqCst);
            }
            r.push(url.to_owned());
        }
        std::thread::sleep(Duration::from_millis(200));
        RUNNING.lock().unwrap().retain(|u| u != url);
        (true, Some(200), Some(1), None)
    }
    let mut h = harness();
    openlens_server::probe_for_tests(&mut h.state, ask);
    for k in 0..3 {
        app(&h, &format!("app{k}"));
    }
    tokio::join!(
        openlens_server::alert_tick(&h.state, MINUTE),
        openlens_server::alert_tick(&h.state, MINUTE)
    );
    assert!(!OVERLAP.load(Ordering::SeqCst));
    // Once its request ended, a target is asked again.
    let before = ASKED.load(Ordering::SeqCst);
    openlens_server::alert_tick(&h.state, MINUTE).await;
    assert!(ASKED.load(Ordering::SeqCst) > before);
}

/// An outage does not outlive its check: with the app address removed, or
/// the *down* alert off, nothing would ever say that it is over. Nobody saw
/// the app come back either, so no message says so.
#[tokio::test]
async fn an_outage_ends_quietly_when_its_check_is_removed() {
    for (setting, value) in [
        ("app_url", ""),
        ("alerts", r#"{"down":false,"health_path":"/ping"}"#),
    ] {
        let mut h = harness();
        openlens_server::probe_for_tests(&mut h.state, |_| down());
        let p = app(&h, "gone");
        let m = h.state.meta.clone();
        let channel = m
            .add_alert_channel(&openlens_meta::AlertChannel {
                id: 0,
                project: p.clone(),
                kind: "webhook".into(),
                target: "https://127.0.0.1/hook".into(),
                label: String::new(),
                created_at: 0,
                config: String::new(),
            })
            .unwrap();
        for _ in 0..2 {
            openlens_server::alert_tick(&h.state, MINUTE).await;
        }
        let (id, _, _) = m.open_incident(&p, "down").unwrap().unwrap();
        m.incident_notified(id, chrono::Utc::now().timestamp())
            .unwrap();
        openlens_server::alert_tick(&h.state, MINUTE).await;
        assert!(is_down(&h, &p), "still checked, still down");
        m.set_project_setting(&p, setting, value).unwrap();
        openlens_server::alert_tick(&h.state, MINUTE).await;
        assert!(!is_down(&h, &p), "{setting}");
        assert!(m.alert_deliveries(channel).unwrap().is_empty(), "{setting}");
    }
}
