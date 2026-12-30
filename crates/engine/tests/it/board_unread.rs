//! A block of the board that fails leaves the others as they were, and the
//! board names it (#1206, D-269).

use openlens_engine::{
    Board, BoardBlock, Detail, EngineError, FullBoard, Long, UnreadReason, WithAside, board_aside,
    board_reusing,
};

use super::*;

/// Every block that can be missing, with a piece of its SQL that no other
/// one has. Two halves, so that a block noted under the name of another
/// shows.
const HALVES: [&[(BoardBlock, &str)]; 2] = [
    &[
        (
            BoardBlock::Vitals,
            "approx_percentile_cont(v, 0.75) AS p75, count(*) AS samples",
        ),
        (
            BoardBlock::Lifecycle,
            "s AS (SELECT person, COALESCE(signed_up",
        ),
        (BoardBlock::Mood, "THEN 1 ELSE 0 END) AS shown"),
        (BoardBlock::Server, "AS route, sum("),
        (BoardBlock::Churn, "SELECT u.rk AS rk"),
        (BoardBlock::AgentVisitors, "SELECT s.agent AS agent"),
    ],
    &[
        (
            BoardBlock::Curves,
            "AS date, approx_percentile_cont(vital_value, 0.75) AS p75",
        ),
        (BoardBlock::Visitors, "anon AS (SELECT * FROM ses"),
        (BoardBlock::Performance, "max(lcp) AS lcp"),
        (
            BoardBlock::Plans,
            "SELECT plan, count(DISTINCT distinct_id) AS users",
        ),
        (
            BoardBlock::CaptureCoverage,
            "event = '$pageview' AND path IS NOT NULL",
        ),
        (BoardBlock::FlagCohorts, "string_to_array(flags"),
    ],
];

/// An app where every block has something to show.
fn seed() -> (tempfile::TempDir, QueryEngine) {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let e = |user, session, event, mins_ago, props| E {
        user,
        role: "member",
        session,
        event,
        mins_ago,
        feature: None,
        release: "v1",
        props,
    };
    let lcp = r#"{"$name":"LCP","$value":1800,"$rating":"good"}"#;
    let rows = [
        e("ann", "s1", "$identify", 30, "{}"),
        e("ann", "s1", "$pageview", 29, "{}"),
        e("ann", "s1", "entry_saved", 28, "{}"),
        e("ann", "s1", "$vital", 27, lcp),
        e("bob", "s2", "$identify", 26, "{}"),
        e("bob", "s2", "$pageview", 25, "{}"),
        e("visitor", "s3", "$pageview", 24, "{}"),
        e("robot", "s4", "$pageview", 23, "{}"),
    ];
    let events: Vec<Event> = rows
        .iter()
        .enumerate()
        .map(|(n, e)| {
            let mut event = mk(e, n);
            event.plan = Some("free".into());
            if e.user == "robot" {
                event.environment = openlens_engine::agent_visitors::AGENT_ENVIRONMENT.into();
            }
            event
        })
        .collect();
    w.append(&events).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    (dir, q)
}

fn map() -> openlens_featuremap::FeatureMap {
    parse(
        "roles:\n  - key: member\n    match: [member]\n\
         plans:\n  - key: free\n    match: [free]\n    paid: false\n  - key: pro\n    match: [pro]\n\
         features:\n  - key: write\n    name: Write\n    entry: { routes: ['/'] }\n    success: entry_saved\n",
    )
    .map
    .unwrap()
}

async fn home(q: &QueryEngine) -> openlens_engine::Result<Board> {
    Ok(read(q).await?.home)
}

/// The board of Home, and the blocks that other pages show.
async fn read(q: &QueryEngine) -> openlens_engine::Result<WithAside> {
    let (f, map) = (
        Filters {
            window: openlens_engine::Window::Rolling,
            ..Filters::default()
        },
        map(),
    );
    let long = Long::of(q, "p", &f, Some(1)).await;
    let m = Some((&map, 1));
    let home = board_reusing(q, "p", &f, m, None, &long).await?;
    let aside = board_aside(q, "p", &f, m, &home, &long).await?;
    Ok(WithAside::of(home, aside))
}

/// The board as the API gives it, but for its window, which holds the time.
fn json(b: WithAside) -> serde_json::Value {
    let mut json = FullBoard::of(b.home, b.aside, Detail::default()).json();
    json.as_object_mut().unwrap().remove("window");
    json
}

#[tokio::test]
async fn a_block_that_fails_leaves_the_others_as_they_were() {
    let (_dir, q) = seed();
    // The whole board last: some of its numbers are kept once they are read.
    let mut boards = Vec::new();
    for failing in HALVES {
        let sql: Vec<&str> = failing.iter().map(|(_, sql)| *sql).collect();
        boards.push(read(&q.failing_for_tests(&sql)).await.unwrap());
    }
    let whole = read(&q).await.unwrap();
    whole.home.all_read().unwrap();
    // What this test says of a block means something: it has numbers.
    let there = &whole.aside;
    assert!(there.lifecycle.is_some() && there.visitors.is_some());
    assert!(there.plans.is_some() && there.agent_visitors.is_some());
    let whole = json(whole);
    for (failing, read) in HALVES.into_iter().zip(boards) {
        let b = &read.home;
        for (block, _) in failing {
            assert!(b.is_unread(*block), "{block:?} was read: {:?}", b.unread);
        }
        assert_eq!(b.unread.len(), failing.len(), "{:?}", b.unread);
        assert!(b.unread.iter().all(|u| u.reason == UnreadReason::Memory));
        assert!(matches!(b.all_read(), Err(EngineError::Unread(_))));

        let mut others = whole.clone();
        for (block, _) in failing {
            others.as_object_mut().unwrap().remove(block.key());
        }
        // It explains the vitals.
        if b.is_unread(BoardBlock::Vitals) {
            others.as_object_mut().unwrap().remove("vitals_why");
        }
        let mut left = json(read);
        left.as_object_mut().unwrap().remove("unread");
        assert_eq!(left, others);
    }
}

/// A board without its people is no board, and what reads a whole one gets
/// none that lacks a block.
#[tokio::test]
async fn a_board_without_its_people_or_for_a_decision_still_fails() {
    let (_dir, q) = seed();
    assert!(home(&q.failing_for_tests(&["AS dau, "])).await.is_err());
    let (_, vitals) = HALVES[0][0];
    let q = q.failing_for_tests(&[vitals]);
    home(&q).await.unwrap();
    let whole = board(&q, "p", &Filters::default(), None).await;
    let refused = whole.unwrap_err().to_string();
    assert!(refused.contains("vitals"), "it names the block: {refused}");
}
