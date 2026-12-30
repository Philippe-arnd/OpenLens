//! The daily check for a newer release (#198): the footer notice, louder
//! when the release fixes a published advisory (#416).

use std::time::Duration;

use openlens_ui::UpdateCheck;

/// `vX.Y.Z` as numbers; pre-releases and other tags are ignored.
fn stable_version(tag: &str) -> Option<(u64, u64, u64)> {
    let mut it = tag.strip_prefix('v').unwrap_or(tag).split('.');
    let v = (
        it.next()?.parse().ok()?,
        it.next()?.parse().ok()?,
        it.next()?.parse().ok()?,
    );
    it.next().is_none().then_some(v)
}

/// Ask GitHub for the newest stable release: it when newer than `current`
/// (#198), `Some(None)` when nothing is, none without an answer that can be
/// read (#1415).
fn newer_release(current: &str) -> Option<Option<openlens_ui::Update>> {
    let body: serde_json::Value =
        ureq::get("https://api.github.com/repos/Philippe-arnd/OpenLens/releases/latest")
            .header("user-agent", "openlens-update-check")
            .header("accept", "application/vnd.github+json")
            .config()
            .timeout_global(Some(Duration::from_secs(10)))
            .build()
            .call()
            .ok()?
            .body_mut()
            .read_json()
            .ok()?;
    release_update(&body, current)
}

/// Read a `/releases/latest` answer: the tag when newer than `current`,
/// and whether its notes carry a `Security` heading (#416: the release
/// fixes a published advisory, so the footer says so louder). None when
/// the answer names no version.
fn release_update(body: &serde_json::Value, current: &str) -> Option<Option<openlens_ui::Update>> {
    let tag = body.get("tag_name")?.as_str()?.to_owned();
    if stable_version(&tag)? <= stable_version(current)? {
        return Some(None);
    }
    let security = body
        .get("body")
        .and_then(|b| b.as_str())
        .is_some_and(|notes| {
            notes.lines().any(|l| {
                let l = l.trim();
                l.starts_with('#')
                    && l.trim_start_matches('#')
                        .trim()
                        .eq_ignore_ascii_case("security")
            })
        });
    Some(Some(openlens_ui::Update { tag, security }))
}

/// Where the check stands after one try: an answer replaces what was known
/// and gives its time; without one, both stay as they were (#1415).
fn after(
    before: UpdateCheck,
    answer: Option<Option<openlens_ui::Update>>,
    now: i64,
) -> UpdateCheck {
    match answer {
        Some(newer) => UpdateCheck {
            newer,
            checked_at: Some(now),
            failed: false,
            ..before
        },
        None => UpdateCheck {
            failed: true,
            ..before
        },
    }
}

/// Check for a newer release once a day (first check a minute after start).
pub(crate) async fn update_check() {
    if std::env::var("OPENLENS_UPDATE_CHECK").is_ok_and(|v| v == "off") {
        openlens_ui::set_update_check(UpdateCheck {
            off: true,
            ..UpdateCheck::default()
        });
        return;
    }
    let mut known = UpdateCheck::default();
    tokio::time::sleep(Duration::from_secs(60)).await;
    loop {
        let found = tokio::task::spawn_blocking(|| newer_release(env!("CARGO_PKG_VERSION")))
            .await
            .ok()
            .flatten();
        if let Some(Some(u)) = &found {
            if u.security {
                tracing::warn!(release = %u.tag, "a newer OpenLens release fixes security advisories");
            } else {
                tracing::info!(release = %u.tag, "a newer OpenLens release is available");
            }
        }
        known = after(known, found, chrono::Utc::now().timestamp());
        openlens_ui::set_update_check(known.clone());
        tokio::time::sleep(Duration::from_secs(24 * 3600)).await;
    }
}

#[cfg(test)]
mod version_tests {
    #[test]
    fn only_newer_stable_releases_count() {
        use super::stable_version as v;
        assert!(v("v0.3.0") > v("0.2.0"));
        assert!(v("v0.10.0") > v("v0.9.9"));
        assert_eq!(v("v0.2.0-261122-755dcee"), None);
        assert_eq!(v("nightly"), None);
    }

    #[test]
    fn a_security_heading_makes_a_security_update() {
        let r =
            |body: &serde_json::Value, current: &str| super::release_update(body, current).unwrap();
        let plain = serde_json::json!({"tag_name": "v0.5.0", "body": "## Added\n- things"});
        let sec =
            serde_json::json!({"tag_name": "v0.5.0", "body": "## Added\n\n### Security\n- GHSA-x"});
        assert!(!r(&plain, "0.4.0").unwrap().security);
        assert!(r(&sec, "0.4.0").unwrap().security);
        assert_eq!(r(&sec, "0.4.0").unwrap().tag, "v0.5.0");
        assert!(r(&sec, "0.5.0").is_none(), "same version");
        let no_tag = serde_json::json!({"body": "x"});
        assert!(
            super::release_update(&no_tag, "0.4.0").is_none(),
            "no tag: not an answer"
        );
        let no_body = serde_json::json!({"tag_name": "v0.5.0"});
        assert!(!r(&no_body, "0.4.0").unwrap().security);
        let mention = serde_json::json!({"tag_name": "v0.5.0", "body": "Security is great"});
        assert!(
            !r(&mention, "0.4.0").unwrap().security,
            "only a heading counts"
        );
    }

    #[test]
    fn a_failed_check_hides_nothing_and_keeps_the_time_of_the_last_good_one() {
        use super::{UpdateCheck, after};
        let newer = openlens_ui::Update {
            tag: "v0.5.0".into(),
            security: true,
        };
        let found = after(UpdateCheck::default(), Some(Some(newer.clone())), 100);
        assert_eq!((found.checked_at, found.failed), (Some(100), false));
        let failed = after(found, None, 200);
        assert_eq!(failed.newer, Some(newer), "still known");
        assert_eq!((failed.checked_at, failed.failed), (Some(100), true));
        let current = after(failed, Some(None), 300);
        assert_eq!(current.newer, None, "an answer replaces it");
        assert_eq!((current.checked_at, current.failed), (Some(300), false));
    }
}
