//! A feature's page on an app too large for one of its reads: the others
//! still answer, and the page says which one is missing and why. One of
//! them kept the whole page from showing on a small server.

use openlens_engine::maphealth::UnreadPart;
use openlens_engine::{FeatureContext, Filters, History, UnreadReason, feature_context};
use openlens_query::QueryEngine;
use serde_json::{Value, to_value};

use super::lifecycle::{ev, store};
use super::users_rule::{Kind, map, people};

/// The page of *search*, where the queries with one of `failing` fail.
async fn page(q: &QueryEngine, failing: &[&str]) -> FeatureContext {
    let q = q.failing_for_tests(failing);
    let (f, h) = (Filters::default(), History::default());
    let ctx = feature_context(&q, "p", &map(), &h, &f, "search").await;
    ctx.unwrap().unwrap()
}

/// `ctx` without what `lost` names.
fn without(ctx: &FeatureContext, lost: &[&str]) -> Value {
    let mut v = to_value(ctx).unwrap();
    let fields = v.as_object_mut().unwrap();
    fields.retain(|k, _| k != "unread" && !lost.contains(&k.as_str()));
    v
}

#[tokio::test]
async fn a_part_that_cannot_be_read_leaves_the_others() {
    let who = Kind {
        came: 4,
        used: 3,
        done: 2,
    };
    let mut evs = people("user", who, Some("{}"));
    evs.push(ev("user-0", "$error", "s-user-0", 70, "/search", "{}"));
    for e in &mut evs {
        e.flags = Some("beta".into());
        e.role = Some("member".into());
    }
    let (_dir, q) = store(&evs);
    let whole = page(&q, &[]).await;
    assert!(whole.unread.is_empty(), "{:?}", whole.unread);
    let read = to_value(&whole).unwrap();
    for part in ["roles", "pages", "releases", "errors", "sessions", "flags"] {
        assert!(!read[part].as_array().unwrap().is_empty(), "{part}: {read}");
    }

    // A piece of its query, its name, and the fields that come from it.
    let parts: [(&str, &str, &[&str]); 10] = [
        ("AS unit, ", "candidates", &["candidates"]),
        ("count(*) AS everyone", "drift", &["findings"]),
        (
            "SELECT count(DISTINCT session_id) AS n FROM r",
            "relations",
            &["relations", "candidates"],
        ),
        ("'(no role)'", "roles", &["roles"]),
        ("SELECT path, count(*) AS n", "pages", &["pages"]),
        ("'untagged'", "releases", &["releases"]),
        ("'(no message)'", "errors", &["errors"]),
        ("AS at, ", "sessions", &["sessions"]),
        ("string_to_array(flags", "flags", &["flags"]),
        // Without the health of the map, nobody knows of how many users a
        // flag had a share.
        (
            "SELECT feature, cur, sum(events)",
            "map",
            &[
                "health",
                "findings",
                "candidates",
                "partial",
                "ladder",
                "relations",
                "flags",
            ],
        ),
    ];
    for (sql, part, lost) in parts {
        let ctx = page(&q, &[sql]).await;
        let [
            UnreadPart {
                part: named,
                reason,
                error,
            },
        ] = &ctx.unread[..]
        else {
            panic!("{part}: {:?}", ctx.unread);
        };
        assert_eq!((*named, *reason), (part, UnreadReason::Memory));
        assert!(!error.is_empty(), "for the server's log");
        let words = ctx.unread[0].words();
        assert!(
            words.contains("more memory") && !words.starts_with(part),
            "{words}"
        );
        assert_eq!(without(&ctx, lost), without(&whole, lost), "{part}");
    }
    let ctx = page(&q, &["SELECT feature, cur, sum(events)"]).await;
    assert_eq!((ctx.flags[0].users, ctx.flags[0].share), (3, None));
}
