//! Which recorded visit a page's heatmap is drawn over (#1227).
//!
//! A session that viewed a page can have a recording that never shows it:
//! it started on another page, or its first chunks were lost. The player
//! then draws nothing (D-289), so the recording is chosen by what it
//! shows, not by the session's page views.

use std::path::Path;

use openlens_replay::{MAX_TEXT_BYTES, each_event, load};
use serde::Deserialize;

/// Recordings read for one page. With [`MAX_TEXT_BYTES`] of text in all, a
/// protection: the reader waits for them.
const MAX_READ: usize = 20;

/// The first of `sessions` whose recording shows the page `path`; none
/// when no recording read shows it. It reads files: call it off the async
/// runtime.
#[must_use]
pub fn visit(root: &Path, project: &str, sessions: &[String], path: &str) -> Option<String> {
    let mut left = MAX_TEXT_BYTES;
    for session in sessions.iter().take(MAX_READ) {
        // One that is gone, or cannot be read: the next one.
        let Ok(Some(recording)) = load(root, project, session) else {
            continue;
        };
        if shows(&recording.events, path) {
            return Some(session.clone());
        }
        left = left.checked_sub(recording.events.len() as u64)?;
    }
    None
}

/// What names a page in a recorder event.
#[derive(Deserialize)]
struct Event {
    #[serde(rename = "type")]
    kind: i64,
    data: Option<Data>,
}

#[derive(Deserialize)]
struct Data {
    href: Option<String>,
    tag: Option<String>,
    payload: Option<Page>,
}

#[derive(Deserialize)]
struct Page {
    href: Option<String>,
}

impl Event {
    /// The address of the page shown from this event on, when it says so:
    /// a full picture's, or a route the recorder saw change. The same rule
    /// as `pictureOf` in the player (`sdk/js/src/player-rules.ts`).
    fn address(self) -> Option<String> {
        let data = self.data?;
        match self.kind {
            4 => data.href,
            5 if data.tag.as_deref() == Some("page") => data.payload?.href,
            _ => None,
        }
    }
}

/// Whether the recording `events`, a JSON array, shows the page `path`: it is
/// there while the player has a full picture (type 2) to draw it from, which
/// a recording without its first chunks may never get. The player draws
/// nothing of a recording of one event.
fn shows(events: &str, path: &str) -> bool {
    let (mut n, mut there, mut picture, mut shown) = (0_usize, false, false, false);
    each_event(events.as_bytes(), |raw| {
        n += 1;
        if shown {
            return;
        }
        if let Ok(event) = serde_json::from_str::<Event>(raw) {
            picture |= event.kind == 2;
            if let Some(page) = event.address().and_then(|href| page_of(&href)) {
                there = page == path;
            }
        }
        shown = there && picture;
    });
    shown && n > 1
}

/// The page of `href` as the events name it (`$pathname`): its path, or
/// path and hash route. The same as `routeOf` in the SDK.
fn page_of(href: &str) -> Option<String> {
    let (_, rest) = href.split_once("://")?;
    let (page, hash) = rest.split_once('#').unwrap_or((rest, ""));
    let page = page.split('?').next().unwrap_or_default();
    let path = page.split_once('/').map_or("", |(_, path)| path);
    let route = hash.strip_prefix('!').unwrap_or(hash);
    let route = route.split(['?', '#']).next().unwrap_or_default();
    if route.starts_with('/') {
        let path = path.strip_suffix('/').unwrap_or(path);
        let slash = if path.is_empty() { "" } else { "/" };
        return Some(format!("{slash}{path}{route}"));
    }
    Some(format!("/{path}"))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn record(root: &Path, session: &str, events: &serde_json::Value) {
        let chunk = serde_json::value::RawValue::from_string(events.to_string()).unwrap();
        let now = chrono::Utc::now();
        openlens_replay::append(root, "p", session, "u", 0, &chunk, now).unwrap();
    }

    #[test]
    fn a_page_is_named_as_in_the_events() {
        for (href, page) in [
            ("https://app.test", "/"),
            ("https://app.test/", "/"),
            ("https://app.test/a/b?token=1#top", "/a/b"),
            ("https://app.test/#/notes?x=1", "/notes"),
            ("https://app.test/app/#!/notes", "/app/notes"),
            ("http://localhost:3000/a/", "/a/"),
        ] {
            assert_eq!(page_of(href).as_deref(), Some(page), "{href}");
        }
        assert_eq!(page_of("about:blank"), None);
    }

    /// The newest session has a recording of another page only: the next one
    /// that shows the page is drawn.
    #[test]
    fn the_recording_is_the_first_that_shows_the_page() {
        let dir = tempfile::tempdir().unwrap();
        let full = |href: &str| {
            serde_json::json!([
                {"type": 4, "timestamp": 1, "data": {"href": href, "width": 1280, "height": 800}},
                {"type": 2, "timestamp": 2, "data": {"node": {"type": 0, "id": 1}}},
            ])
        };
        record(dir.path(), "other", &full("https://app.test/"));
        record(
            dir.path(),
            "cut",
            &serde_json::json!([{"type": 3, "timestamp": 5}]),
        );
        record(dir.path(), "seen", &full("https://app.test/pricing"));
        // Its first chunk was lost: it names the page and never draws it.
        let team = |at: i64| {
            serde_json::json!({"type": 5, "timestamp": at,
                "data": {"tag": "page", "payload": {"href": "https://app.test/team"}}})
        };
        let blank = serde_json::json!([{"type": 3, "timestamp": 5}, team(6)]);
        record(dir.path(), "blank", &blank);
        let mut routed = full("https://app.test/");
        routed.as_array_mut().unwrap().push(team(9));
        record(dir.path(), "routed", &routed);

        let sessions: Vec<String> = ["gone", "other", "cut", "blank", "routed", "seen"]
            .map(str::to_owned)
            .to_vec();
        let of = |path| visit(dir.path(), "p", &sessions, path);
        assert_eq!(of("/pricing").as_deref(), Some("seen"));
        assert_eq!(of("/team").as_deref(), Some("routed"));
        assert_eq!(of("/").as_deref(), Some("other"));
        assert_eq!(of("/nowhere"), None);
    }
}
