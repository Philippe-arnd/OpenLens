//! Every link works (#1040): the pages reachable from the project menu,
//! on a slice of the demo data, as an admin and as a viewer. Every
//! internal link they hold is a valid URL (its values encoded), answers
//! without a 404 or a server error, and its `#anchor`, when the crawl
//! fetched its page, names an element there.
//!
//! Kept small for the PR gate: two levels from the board, one URL per path,
//! a few per section and [`MAX_PAGES`] per role.

use std::collections::{HashMap, HashSet, VecDeque};

use super::*;

/// Pages fetched per role at most.
const MAX_PAGES: usize = 60;
/// Query variants of one path fetched at most: the first one only, as
/// each new set of filters computes the board again.
const PER_PATH: usize = 1;
/// URLs under one section (`/p/default/people/…`) fetched at most, so a
/// table of people or sessions costs a few requests, not one per row.
const PER_SECTION: usize = 4;
/// Levels below the seeds: the menu's pages, then what they link to.
const DEPTH: usize = 2;

/// A slice of the demo data (`cargo xtask demo`: the first 10 of its 300
/// users) and one person whose id and session need encoding in a link,
/// plus a feature map whose area has spaces and an ampersand.
async fn demo(h: &Harness) {
    let mut events: Vec<_> = openlens_testkit::planted_dataset("default")
        .into_iter()
        .filter(|e| {
            e.distinct_id
                .strip_prefix('u')
                .and_then(|n| n.parse::<u32>().ok())
                .is_some_and(|n| n < 10)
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

/// Crawl from the board as `cookie`; the problems found, one per line.
async fn crawl(h: &Harness, who: &str, cookie: &str) -> Vec<String> {
    let mut problems = Vec::new();
    let mut queue: VecDeque<(String, usize, String)> = VecDeque::new();
    let mut seen: HashSet<String> = HashSet::new();
    for seed in ["/p/default", "/projects"] {
        seen.insert(seed.to_owned());
        queue.push_back((seed.to_owned(), 0, "(start)".to_owned()));
    }
    let mut per_path: HashMap<String, usize> = HashMap::new();
    let mut per_section: HashMap<String, usize> = HashMap::new();
    // The HTML of the pages fetched, by path (every query variant one
    // after the other), and the anchors to check.
    let mut pages: HashMap<String, String> = HashMap::new();
    let mut anchors: Vec<(String, String, String)> = Vec::new();
    let mut fetched = 0;
    while let Some((url, depth, from)) = queue.pop_front() {
        if fetched >= MAX_PAGES {
            break;
        }
        let path = url.split('?').next().unwrap_or(&url).to_owned();
        let n = per_path.entry(path.clone()).or_default();
        let s = per_section.entry(section(&path)).or_default();
        if *n >= PER_PATH || *s >= PER_SECTION {
            continue;
        }
        *n += 1;
        *s += 1;
        fetched += 1;
        let resp = get(h, &url, Some(cookie), false).await;
        let status = resp.status();
        if status == StatusCode::NOT_FOUND || status.is_server_error() {
            problems.push(format!(
                "{who}: {url} (linked from {from}) answers {status}"
            ));
            continue;
        }
        let html_page = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|t| t.starts_with("text/html"));
        let Ok(bytes) = axum::body::to_bytes(resp.into_body(), 1 << 24).await else {
            continue;
        };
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
            if let Some(frag) = frag {
                anchors.push((url.clone(), link_path, frag));
            }
            if depth < DEPTH && seen.insert(link.clone()) {
                queue.push_back((link, depth + 1, url.clone()));
            }
        }
        pages.entry(path).or_default().push_str(&html);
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

#[tokio::test]
async fn every_link_from_the_menu_works_for_an_admin_and_a_viewer() {
    let h = harness();
    demo(&h).await;
    let admin = login_cookie(&h).await;
    let viewer = invite(
        &h,
        serde_json::json!({"email": format!("vi{}example.com", '\u{40}'), "role": "viewer", "projects": ["default"]}),
    )
    .await;
    let mut problems = crawl(&h, "admin", &admin).await;
    problems.extend(crawl(&h, "viewer", &viewer).await);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The Uptime page refreshes itself every minute; on an older page of
/// incidents the refresh stays on that page (#1040).
#[tokio::test]
async fn the_uptime_refresh_keeps_the_page_of_incidents() {
    let h = harness();
    let cookie = login_cookie(&h).await;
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
}
