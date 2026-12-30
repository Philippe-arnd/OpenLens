//! Every link works (#1040): the pages reachable from the project menu,
//! on a slice of the demo data, as an admin and as a viewer. Every
//! internal link they hold is a valid URL (its values encoded), answers
//! without a 404 or a server error, and its `#anchor`, when the crawl
//! fetched its page, names an element there.
//!
//! Kept small for the PR gate (about 15 s): the admin goes two levels
//! from the board, the viewer one (what differs for a viewer is on the
//! menu's pages); one URL per path, two per section, each level fetched
//! in parallel.

use std::collections::{HashMap, HashSet};

use super::*;

/// Pages fetched at most: the admin's, the viewer's.
const ADMIN_PAGES: usize = 18;
const VIEWER_PAGES: usize = 10;
/// Query variants of one path fetched at most: the first one only, as
/// each new set of filters computes the board again.
const PER_PATH: usize = 1;
/// URLs under one section (`/p/default/people/…`) fetched at most, so a
/// table of people or sessions costs a few requests, not one per row.
const PER_SECTION: usize = 2;

/// A slice of the demo data (`cargo xtask demo`: the first 5 of its 300
/// users) and one person whose id and session need encoding in a link,
/// plus a feature map whose area has spaces and an ampersand.
async fn demo(h: &Harness) {
    let mut events: Vec<_> = openlens_testkit::planted_dataset("default")
        .into_iter()
        .filter(|e| {
            e.distinct_id
                .strip_prefix('u')
                .and_then(|n| n.parse::<u32>().ok())
                .is_some_and(|n| n < 5)
        })
        .collect();
    let odd: Vec<_> = events
        .iter()
        .rev()
        .take(5)
        .cloned()
        .enumerate()
        .map(|(i, mut e)| {
            e.uuid = format!("00000000-0000-7000-8000-ffffffffff{i:02x}");
            e.distinct_id = "ana lima & co #1+".into();
            e.session_id = Some("odd session&1".into());
            e
        })
        .collect();
    events.extend(odd);
    h.state.writer.lock().unwrap().append(&events).unwrap();
    openlens_server::flush_now(&h.state).unwrap();
    let map = "features:\n  \
        - key: search\n    name: Search\n    area: Find & reuse\n    entry: { routes: ['/search'] }\n  \
        - key: export\n    name: Export\n    area: Find & reuse\n    requires: [search]\n    entry: { routes: ['/export'] }\n  \
        - key: reports\n    name: Reports\n    entry: { routes: ['/reports'] }\n  \
        - key: billing\n    name: Billing\n    area: Money\n    entry: { routes: ['/billing'] }\n";
    let resp = router(h.state.clone())
        .oneshot(
            Request::put("/api/projects/default/feature-map")
                .header("authorization", "Bearer adm_test")
                .body(Body::from(map))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK, "the feature map is stored");
}

/// The `href` values of a page, unescaped.
fn hrefs(html: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(i) = rest.find(" href=\"") {
        rest = &rest[i + 7..];
        let Some(end) = rest.find('"') else { break };
        out.push(
            rest[..end]
                .replace("&quot;", "\"")
                .replace("&#39;", "'")
                .replace("&lt;", "<")
                .replace("&gt;", ">")
                .replace("&amp;", "&"),
        );
        rest = &rest[end..];
    }
    out
}

/// An internal page link: `(url, fragment)`. Not other sites, `mailto:`,
/// assets, the API (a bearer token's) or the login links.
fn internal(href: &str) -> Option<(String, Option<String>)> {
    let (url, frag) = match href.split_once('#') {
        Some((u, f)) => (u, Some(f.to_owned()).filter(|f| !f.is_empty())),
        None => (href, None),
    };
    if !url.starts_with('/') || url.starts_with("//") {
        return None;
    }
    let path = url.split('?').next().unwrap_or(url);
    let skipped = ["/assets/", "/api/", "/l/", "/logout"];
    if skipped.iter().any(|s| path.starts_with(s)) {
        return None;
    }
    Some((url.to_owned(), frag))
}

/// The first three segments of a path: its section.
fn section(path: &str) -> String {
    path.split('/').take(4).collect::<Vec<_>>().join("/")
}

/// One page: its status, whether it is HTML, and its body.
async fn fetch(state: State, url: String, cookie: String) -> (StatusCode, bool, Vec<u8>) {
    let req = Request::get(url.as_str())
        .header("cookie", cookie)
        .body(Body::empty())
        .unwrap();
    let resp = router(state).oneshot(req).await.unwrap();
    let status = resp.status();
    let html = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|t| t.starts_with("text/html"));
    let body = axum::body::to_bytes(resp.into_body(), 1 << 24)
        .await
        .map(|b| b.to_vec())
        .unwrap_or_default();
    (status, html, body)
}

/// Crawl from the board as `cookie`, one level at a time, the pages of a
/// level fetched side by side; the problems found, one per line.
/// `depth`: levels below the seeds (1: the menu's pages; 2: what they
/// link to); `max`: pages fetched at most.
async fn crawl(h: &Harness, who: &str, cookie: &str, depth: usize, max: usize) -> Vec<String> {
    let last = depth;
    let mut problems = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut level: Vec<(String, String)> = Vec::new();
    for seed in ["/p/default", "/projects"] {
        seen.insert(seed.to_owned());
        level.push((seed.to_owned(), "(start)".to_owned()));
    }
    let mut per_path: HashMap<String, usize> = HashMap::new();
    let mut per_section: HashMap<String, usize> = HashMap::new();
    // The HTML of the pages fetched, by path (every query variant one
    // after the other), and the anchors to check.
    let mut pages: HashMap<String, String> = HashMap::new();
    let mut anchors: Vec<(String, String, String)> = Vec::new();
    let mut fetched = 0;
    for depth in 0..=last {
        let mut batch = Vec::new();
        for (url, from) in std::mem::take(&mut level) {
            let path = url.split('?').next().unwrap_or(&url).to_owned();
            let n = per_path.entry(path.clone()).or_default();
            let s = per_section.entry(section(&path)).or_default();
            if fetched >= max || *n >= PER_PATH || *s >= PER_SECTION {
                continue;
            }
            *n += 1;
            *s += 1;
            fetched += 1;
            batch.push((url, path, from));
        }
        let mut set = tokio::task::JoinSet::new();
        for (i, (url, _, _)) in batch.iter().enumerate() {
            let (state, url, cookie) = (h.state.clone(), url.clone(), cookie.to_owned());
            set.spawn(async move { (i, fetch(state, url, cookie).await) });
        }
        let mut answers: Vec<_> = set.join_all().await;
        answers.sort_by_key(|(i, _)| *i);
        for ((url, path, from), (_, (status, html_page, bytes))) in batch.into_iter().zip(answers) {
            if status == StatusCode::NOT_FOUND || status.is_server_error() {
                problems.push(format!(
                    "{who}: {url} (linked from {from}) answers {status}"
                ));
                continue;
            }
            if !html_page {
                continue;
            }
            let html = String::from_utf8_lossy(&bytes).into_owned();
            for href in hrefs(&html) {
                if let Some(frag) = href.strip_prefix('#').filter(|f| !f.is_empty()) {
                    anchors.push((url.clone(), path.clone(), frag.to_owned()));
                    continue;
                }
                let Some((link, frag)) = internal(&href) else {
                    continue;
                };
                if link.parse::<axum::http::Uri>().is_err() || link.contains(' ') {
                    problems.push(format!("{who}: {url} links to an invalid URL: {href}"));
                    continue;
                }
                let link_path = link.split('?').next().unwrap_or(&link).to_owned();
                // Its page went away (#1336): the address only redirects.
                if link_path.ends_with("/tickets") {
                    problems.push(format!("{who}: {url} links to {link}"));
                }
                if let Some(frag) = frag {
                    anchors.push((url.clone(), link_path, frag));
                }
                if depth < last && seen.insert(link.clone()) {
                    level.push((link, url.clone()));
                }
            }
            pages.entry(path).or_default().push_str(&html);
        }
    }
    for (from, path, frag) in anchors {
        if let Some(html) = pages.get(&path)
            && !html.contains(&format!("id=\"{frag}\""))
        {
            problems.push(format!(
                "{who}: {from} links to {path}#{frag}, and no element has that id"
            ));
        }
    }
    problems.sort();
    problems.dedup();
    problems
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_link_from_the_menu_works_for_an_admin_and_a_viewer() {
    let h = harness();
    demo(&h).await;
    let admin = login_cookie(&h).await;
    let viewer = invite(
        &h,
        serde_json::json!({"email": format!("vi{}example.com", '\u{40}'), "role": "viewer", "projects": ["default"]}),
    )
    .await;
    // Side by side: a level waits for its slowest page, so the time is the
    // admin's three levels, not the sum of both crawls.
    let (mut problems, theirs) = tokio::join!(
        crawl(&h, "admin", &admin, 2, ADMIN_PAGES),
        crawl(&h, "viewer", &viewer, 1, VIEWER_PAGES)
    );
    problems.extend(theirs);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The Uptime page refreshes itself every minute; on an older page of
/// incidents the refresh stays on that page (#1040).
#[tokio::test]
async fn the_uptime_refresh_keeps_the_page_of_incidents() {
    let h = harness();
    // An admin has forms on this page: the header would load it again over
    // what they type, so its script does it.
    let admin = login_cookie(&h).await;
    let theirs = get(&h, "/p/default/uptime", Some(&admin), false).await;
    assert!(theirs.headers().get("refresh").is_none());
    assert!(body_text(theirs).await.contains("data-reload=\"60\""));
    let who = serde_json::json!({"email": format!("vi{}example.com", '\u{40}'), "role": "viewer", "projects": ["default"]});
    let cookie = invite(&h, who).await;
    let refresh = |r: &axum::response::Response| {
        r.headers()
            .get("refresh")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_owned()
    };
    let first = get(&h, "/p/default/uptime", Some(&cookie), false).await;
    assert!(!refresh(&first).contains("before="), "{}", refresh(&first));
    let older = get(
        &h,
        "/p/default/uptime?before=1700000000",
        Some(&cookie),
        false,
    )
    .await;
    assert_eq!(older.status(), StatusCode::OK);
    assert!(
        refresh(&older).ends_with("/p/default/uptime?before=1700000000"),
        "{}",
        refresh(&older)
    );
    // *More* stays as it is (#1373).
    let more = get(&h, "/p/default/uptime?more=1", Some(&cookie), false).await;
    assert!(refresh(&more).ends_with("/p/default/uptime?more=1"));
    // And on the period of the response times (#1154), never on an
    // unknown one.
    let period = |r: &axum::response::Response| {
        let to = refresh(r);
        to.split("range=").nth(1).map(str::to_owned)
    };
    let week = get(&h, "/p/default/uptime?range=7d", Some(&cookie), false).await;
    assert_eq!(period(&week).as_deref(), Some("7d"));
    let odd = get(&h, "/p/default/uptime?range=x%0A", Some(&cookie), false).await;
    assert_eq!(odd.status(), StatusCode::OK);
    assert_eq!(period(&odd).as_deref(), Some("24h"));
}
