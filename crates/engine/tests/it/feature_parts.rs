//! A feature's page on an app too large for one of its reads: the others
//! still answer, and the page says which one is missing and why. One of
//! them kept the whole page from showing on a small server.

use openlens_engine::maphealth::{PARTS, UnreadPart, feature_context_of};
use openlens_engine::{FeatureContext, Filters, History, UnreadReason, feature_context};
use openlens_event::Event;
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

/// Four people, three of whom used *search* with a flag on, and an error.
fn seed() -> Vec<Event> {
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
    evs
}

/// A tab of the page asks for what it shows: the rest is not read, and is
/// not said to be missing.
#[tokio::test]
async fn only_the_parts_asked_for_are_read() {
    // Each part, a piece of its query, and the fields that come from it.
    let parts: [(&str, &str, &[&str]); 7] = [
        (
            "map",
            "SELECT feature, cur, sum(events)",
            &[
                "health",
                "findings",
                "candidates",
                "partial",
                "ladder",
                "relations",
            ],
        ),
        ("roles", "'(no role)'", &["roles"]),
        ("pages", "SELECT path, count(*) AS n", &["pages"]),
        ("releases", "'untagged'", &["releases"]),
        ("errors", "'(no message)'", &["errors"]),
        ("sessions", "AS at, ", &["sessions"]),
        ("flags", "string_to_array(flags", &["flags"]),
    ];
    assert_eq!(parts.map(|x| x.0), PARTS);
    let (_dir, q) = store(&seed());
    let whole = to_value(page(&q, &[]).await).unwrap();
    let empty = to_value(FeatureContext::default()).unwrap();
    let (map, f, h) = (map(), Filters::default(), History::default());
    for (part, ..) in parts {
        let asked = [part];
        let is_asked = |x: &str| asked.contains(&x);
        let others = parts.iter().filter(|x| !is_asked(x.0));
        let failing: Vec<&str> = others.map(|x| x.1).collect();
        let q = q.failing_for_tests(&failing);
        let ctx = feature_context_of(&q, "p", &map, &h, &f, "search", &asked).await;
        let ctx = ctx.unwrap().unwrap();
        assert!(ctx.unread.is_empty(), "{part}: {:?}", ctx.unread);
        let ctx = to_value(&ctx).unwrap();
        for (x, _, fields) in &parts {
            let expected = if is_asked(x) { &whole } else { &empty };
            for field in *fields {
                assert_eq!(ctx[field], expected[field], "{field}, for {part}");
            }
        }
    }
}

/// The tab of the flags takes their shares of the users of the feature, and
/// says it when it cannot count them.
#[tokio::test]
async fn the_flags_alone_say_when_their_share_is_missing() {
    let (_dir, q) = store(&seed());
    let q = q.failing_for_tests(&["count(DISTINCT who) AS n FROM"]);
    let (map, f, h) = (map(), Filters::default(), History::default());
    let ctx = feature_context_of(&q, "p", &map, &h, &f, "search", &["flags"]).await;
    let ctx = ctx.unwrap().unwrap();
    let unread: Vec<_> = ctx.unread.iter().map(|x| x.part).collect();
    assert_eq!(unread, ["users"]);
    assert_eq!((ctx.flags[0].users, ctx.flags[0].share), (3, None));
}

#[tokio::test]
async fn a_part_that_cannot_be_read_leaves_the_others() {
    let (_dir, q) = store(&seed());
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
