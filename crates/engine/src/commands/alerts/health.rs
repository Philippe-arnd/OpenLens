//! What the uptime probe asks for and what counts as up (#863, D-139).
//!
//! Behind a reverse proxy (Traefik, Caddy, nginx, a PaaS edge) a stopped
//! app does not answer 5xx: the proxy answers 404 or a parking page. So
//! only a 2xx or 3xx answer is up (redirects are followed, at most 3);
//! any 4xx or 5xx is down, with its status code as the cause.
//!
//! The health path is found by itself: while the project's health path is
//! unset (`/`, the default), the server tries the fixed [`HEALTH_ROUTES`]
//! when the app address is set or changes, and once a day. The first that
//! answers 2xx with something other than an HTML page wins (an SPA serves
//! its `index.html` with 200 on every path, which says nothing). If none
//! qualifies, the probe keeps `/`. A route found before stays while the app
//! fails on it ([`detect_again`], D-277). A path set in Settings › Alerts is
//! the one override and is never replaced.

use openlens_meta::Meta;
use serde::{Deserialize, Serialize};

use super::Settings;
use crate::routes::health::HEALTH_ROUTES;

/// The project setting that holds the last detection.
const DETECTED: &str = "health_detected";

/// One detection: the app address it ran on, the health route found (if
/// any) and when it ran (Unix seconds).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct Detection {
    origin: String,
    path: Option<String>,
    at: i64,
}

/// What a candidate route answered: status, `Content-Type`, and the start
/// of the body (the caller bounds it).
pub type Answer = (u16, Option<String>, Vec<u8>);

/// Is the project's health path left to detection (`/` or empty)?
#[must_use]
pub fn is_unset(health_path: &str) -> bool {
    matches!(health_path.trim(), "" | "/")
}

/// Up or down from the final status code of a probe, and the cause when
/// down. A 4xx names the setting to fix: a stopped app behind a proxy, or
/// a health path that does not exist.
#[must_use]
pub fn verdict(code: u16) -> (bool, Option<String>) {
    match code {
        200..=399 => (true, None),
        400..=499 => (
            false,
            Some(format!(
                "HTTP {code} (app stopped behind its proxy, or a wrong health path: Settings › Alerts)"
            )),
        ),
        _ => (false, Some(format!("HTTP {code}"))),
    }
}

/// Does a candidate's answer show a health route: a 2xx that is not an
/// HTML page? HTML with no tag at all (a bare `ok` sent as `text/html`)
/// still counts.
#[must_use]
pub fn qualifies(answer: &Answer) -> bool {
    let (code, content_type, body) = answer;
    (200..300).contains(code)
        && !content_type
            .as_deref()
            .is_some_and(|t| t.to_ascii_lowercase().contains("html") && body.contains(&b'<'))
}

/// The first of the fixed health routes whose answer qualifies, asked one
/// by one through `fetch` (`None`: no answer).
pub fn detect(mut fetch: impl FnMut(&str) -> Option<Answer>) -> Option<&'static str> {
    HEALTH_ROUTES
        .iter()
        .copied()
        .filter(|r| !r.contains('*'))
        .find(|&r| fetch(r).is_some_and(|a| qualifies(&a)))
}

/// [`detect`] when a route was found `before`. It is asked first and stays
/// while it answers with a server error or not at all: the app is failing,
/// and the home page would say that it is up. Any other answer that is not
/// a health route's (a 404, an HTML page) drops it.
pub fn detect_again(
    before: Option<&str>,
    mut fetch: impl FnMut(&str) -> Option<Answer>,
) -> Option<String> {
    if let Some(route) = before
        && fetch(route).is_none_or(|a| a.0 >= 500 || qualifies(&a))
    {
        return Some(route.to_owned());
    }
    detect(fetch).map(str::to_owned)
}

fn load(meta: &Meta, project: &str) -> Option<Detection> {
    meta.project_setting(project, DETECTED)
        .ok()
        .flatten()
        .and_then(|j| serde_json::from_str(&j).ok())
}

/// The health route detected for the app address `origin`, if any.
#[must_use]
pub fn detected(meta: &Meta, project: &str, origin: &str) -> Option<String> {
    load(meta, project)
        .filter(|d| d.origin == origin)
        .and_then(|d| d.path)
}

/// Is a detection due: the health path unset, and none yet for this
/// address or the last one a day old?
#[must_use]
pub fn detection_due(meta: &Meta, project: &str, s: &Settings, origin: &str, now: i64) -> bool {
    is_unset(&s.health_path)
        && load(meta, project).is_none_or(|d| d.origin != origin || now - d.at >= 86_400)
}

/// Record a detection on `origin` at `now` that found `path` (`None`: the
/// app answered, and no route qualifies).
pub fn record_detection(meta: &Meta, project: &str, origin: &str, path: Option<&str>, now: i64) {
    save(meta, project, origin, path.map(str::to_owned), now);
}

/// Record a detection on `origin` at `now` that keeps the route found
/// before on the same address: one that starts, or one that could not
/// reach the app, never drops a route that worked.
pub fn mark_detection(meta: &Meta, project: &str, origin: &str, now: i64) {
    save(meta, project, origin, detected(meta, project, origin), now);
}

fn save(meta: &Meta, project: &str, origin: &str, path: Option<String>, now: i64) {
    let d = Detection {
        origin: origin.to_owned(),
        path,
        at: now,
    };
    if let Ok(j) = serde_json::to_string(&d) {
        let _ = meta.set_project_setting(project, DETECTED, &j);
    }
}

/// The path the probe asks for: the one set in Settings › Alerts, else the
/// route detected on the app address, else `/`.
#[must_use]
pub fn probe_path(meta: &Meta, project: &str, s: &Settings) -> String {
    if !is_unset(&s.health_path) {
        return s.health_path.clone();
    }
    meta.project_setting(project, "app_url")
        .ok()
        .flatten()
        .and_then(|o| detected(meta, project, &o))
        .unwrap_or_else(|| "/".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_2xx_and_3xx_are_up_and_a_4xx_names_the_setting() {
        for code in [200, 204, 301, 302] {
            assert!(verdict(code).0, "{code}");
            assert!(verdict(code).1.is_none(), "{code}");
        }
        for code in [401, 404, 500, 503] {
            let (up, cause) = verdict(code);
            assert!(!up, "{code}");
            assert!(
                cause.is_some_and(|c| c.contains(&format!("HTTP {code}"))),
                "{code}"
            );
        }
        assert!(
            verdict(404)
                .1
                .is_some_and(|c| c.contains("health path") && c.contains("Settings")),
            "a 404 says which setting to fix"
        );
    }

    fn html_page() -> Answer {
        (
            200,
            Some("text/html; charset=utf-8".into()),
            b"<!doctype html><div id=app></div>".to_vec(),
        )
    }

    #[test]
    fn detection_skips_an_spa_fallback_and_finds_the_json_health_route() {
        let mut asked = Vec::new();
        let found = detect(|path| {
            asked.push(path.to_owned());
            Some(if path == "/api/health" {
                (
                    200,
                    Some("application/json".into()),
                    b"{\"ok\":true}".to_vec(),
                )
            } else {
                html_page()
            })
        });
        assert_eq!(found, Some("/api/health"));
        assert!(
            asked.len() > 1,
            "HTML answers before it were tried and passed over"
        );
    }

    #[test]
    fn an_app_that_only_serves_html_keeps_the_home_page() {
        assert_eq!(detect(|_| Some(html_page())), None);
        assert_eq!(detect(|_| None), None, "an app that does not answer");
        assert_eq!(
            detect(|_| Some((
                404,
                Some("text/plain".into()),
                b"404 page not found".to_vec()
            ))),
            None,
            "a proxy's 404 on every path"
        );
        assert!(
            qualifies(&(200, Some("text/html".into()), b"ok".to_vec())),
            "a bare ok sent as text/html is a health route"
        );
    }

    #[test]
    fn a_failing_health_route_is_not_a_missing_one() {
        let other = "/api/health";
        let ok = || -> Answer { (200, Some("application/json".into()), b"{}".to_vec()) };
        let page = |code: u16| -> Answer { (code, Some("text/plain".into()), b"no".to_vec()) };
        // What `/healthz` answers, while another route is a good one.
        let again = |known: Option<Answer>| {
            detect_again(Some("/healthz"), move |path| match path {
                "/healthz" => known.clone(),
                p if p == other => Some(ok()),
                _ => Some(html_page()),
            })
        };
        for kept in [Some(page(503)), Some(page(500)), None, Some(ok())] {
            assert_eq!(again(kept.clone()).as_deref(), Some("/healthz"), "{kept:?}");
        }
        for gone in [page(404), html_page()] {
            assert_eq!(again(Some(gone)).as_deref(), Some(other));
        }
        assert_eq!(
            detect_again(None, |_| Some(page(503))),
            None,
            "a server error is not enough to find one"
        );
    }

    #[test]
    fn a_health_path_set_by_hand_wins_over_detection() {
        let meta = Meta::in_memory().unwrap();
        let _ = meta.set_project_setting("p", "app_url", "https://app.example");
        let unset = Settings::default();
        assert!(detection_due(&meta, "p", &unset, "https://app.example", 0));
        record_detection(&meta, "p", "https://app.example", Some("/api/health"), 0);
        assert_eq!(probe_path(&meta, "p", &unset), "/api/health");
        assert!(!detection_due(
            &meta,
            "p",
            &unset,
            "https://app.example",
            60
        ));
        assert!(
            detection_due(&meta, "p", &unset, "https://new.example", 60),
            "a new address is detected again"
        );
        mark_detection(&meta, "p", "https://app.example", 90_000);
        assert_eq!(
            probe_path(&meta, "p", &unset),
            "/api/health",
            "a detection that could not reach the app keeps the route"
        );
        record_detection(&meta, "p", "https://app.example", None, 180_000);
        assert_eq!(
            probe_path(&meta, "p", &unset),
            "/",
            "a route that no longer qualifies is dropped"
        );
        let set = Settings {
            health_path: "/internal/up".into(),
            ..Settings::default()
        };
        assert_eq!(probe_path(&meta, "p", &set), "/internal/up");
        assert!(!detection_due(&meta, "p", &set, "https://new.example", 0));
    }
}
