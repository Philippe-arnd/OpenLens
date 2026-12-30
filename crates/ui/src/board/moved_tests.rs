//! What left Home (#620, #1317): each block is gone from it, and the page
//! that owns it has it. Split from `tests.rs` to keep each file under 1000
//! lines (#307).

use super::features_tests::used;
use super::moved::{FromHome, audience, feedback, install, plans, visitors};
use super::tests::{compared, full, page, project, shared_page};
use super::*;
use openlens_engine::agent_visitors::{AgentRow, AgentVisitors};
use openlens_engine::board_visit::SinceVisit;
use openlens_engine::capture_coverage::{CaptureCoverage, PageSeen, Seen};
use openlens_engine::lifecycle::{Lifecycle, LifecycleLine, Stage};
use openlens_engine::mood_score::{Answers, MoodScore};
use openlens_engine::plans::PlanMoves;
use openlens_engine::visitors::{VisitorRow, Visitors};
use openlens_engine::{Aside, UnreadBlock, UnreadReason, WithAside};

/// A board with every source of the blocks it shed.
fn with_everything() -> WithAside {
    let seen = Seen {
        served: 100,
        reported: 70,
        matched: 70,
        share: Some(0.7),
        share_range: None,
    };
    let mood = |great| Answers {
        levels: [2, 3, great],
        shown: 40,
    };
    let aside = Aside {
        flag_cohorts: vec![openlens_engine::FlagCohort {
            flag: "new-nav".into(),
            with: openlens_engine::CohortStats::default(),
            without: openlens_engine::CohortStats::default(),
            p_errors: None,
            p_tasks: None,
            p_value: None,
        }],
        lifecycle: Some(Lifecycle {
            days: 30,
            churn_days: 14,
            total: LifecycleLine {
                value: String::new(),
                stages: vec![Stage {
                    key: "account",
                    people: 5,
                }],
                visitor_rate: None,
                retention: None,
                existing: None,
            },
            by: None,
            groups: Vec::new(),
            note: None,
        }),
        visitors: Some(Visitors {
            sessions: 30,
            bounces: 6,
            pages: Vec::new(),
            channels: vec![VisitorRow {
                value: "search".into(),
                sessions: 30,
                visitors: 20,
                ..VisitorRow::default()
            }],
        }),
        agent_visitors: Some(AgentVisitors {
            sessions: 4,
            agents: vec![AgentRow {
                agent: "a-robot".into(),
                by: "automation".into(),
                sessions: 4,
                value: openlens_engine::TaskValue::new(4, 2, true),
                last_seen: None,
            }],
            ..AgentVisitors::default()
        }),
        mood: MoodScore::of(mood(9), mood(4)),
        plans: Some(PlanMoves {
            upgrades: 6,
            prev_upgrades: 3,
            ..PlanMoves::default()
        }),
        ..Aside::default()
    };
    let home = Board {
        role_gaps: vec![("Admin ".into(), 3)],
        roles: vec![openlens_engine::RoleUsers {
            role: Some("member".into()),
            users: 9,
        }],
        vitals: vec![openlens_engine::Vital {
            name: "LCP".into(),
            p75: 4800.0,
            rating: "poor".into(),
            samples: 121,
        }],
        features: vec![used("export", 10, 4), used("billing", 0, 0)],
        latest_release: Some(compared(8)),
        setup: Some((3, 3)),
        capture_coverage: Some(CaptureCoverage {
            pages: vec![PageSeen {
                page: "/pricing".into(),
                seen: seen.clone(),
                previous_share: None,
            }],
            seen,
            ..CaptureCoverage::default()
        }),
        ..full()
    };
    WithAside::of(home, aside)
}

/// Each block, what marks it, and the page that has it now.
#[test]
fn each_block_left_home_for_its_page() {
    let b = with_everything();
    let p = project();
    let f = Filters::default();
    let home = FromHome::Read(Box::new(b.clone()));
    let bar = Board::default();
    let since = SinceVisit {
        at: chrono::Utc::now(),
        findings: 2,
        releases: 0,
        worse: 0,
        goals: Vec::new(),
    };
    let audience = crate::people::audience(
        &p,
        &bar,
        &f,
        &crate::people::AudienceView {
            ask: &crate::people::AudienceAsk::default(),
            counted: crate::people::Counted::People,
            weeks: None,
            shape: None,
            list: None,
            people: &Default::default(),
            refused: None,
            accounts: Some(false),
            home: &home,
        },
    );
    let steps = b.aside.lifecycle.clone().unwrap();
    let acquired = crate::people::lifecycle(&p, &bar, &f, &steps, false, &home);
    let view = crate::FeedbackView {
        report: Err("Not read."),
        names: &[],
        themes: None,
        home: &home,
        older: false,
    };
    let feedback = crate::feedback_page(&p, &bar, &f, &view);
    let revenue = crate::people::revenue(&p, &b, &f, &crate::people::RevenueView::default());
    let board = FromHome::Read(Box::new(b.home.clone()));
    let timeline = crate::timeline_page::timeline(
        &p,
        &crate::TimelineView {
            marks: &[],
            releases_unread: false,
            home: &board,
            since: Some((&since, "UTC")),
            show: crate::TimelineShow::All,
            days: 28,
            me: "u1",
            admin: false,
            today: "2026-12-30",
            pending: None,
        },
    );
    let features = super::moved::features(p.id, &f, &board);
    let on_home = [page(&b.home), shared_page(&b.home)];
    for (block, mark, now) in [
        ("lifecycle", r#"id="life-h""#, &acquired),
        ("visitors", r#"id="visit-h""#, &acquired),
        ("sessions by agents", r#"id="agents-h""#, &audience),
        ("sessions per day", r#"id="sess-h""#, &audience),
        ("how people feel", ">How people feel<", &feedback),
        ("upgrades", ">Upgrades<", &revenue),
        ("since your visit", "Since your visit", &timeline),
        ("most done tasks", r#"id="tasks-h""#, &features),
        ("unused features", "Not used in", &features),
        ("paths to success", "/flows?to=success", &features),
        (
            "findings",
            r#"id="find-h""#,
            &findings_section(p.id, &f, &b.home),
        ),
        (
            "what OpenLens sees",
            "/pricing",
            &install(p.id, Some(&b.home)),
        ),
    ] {
        assert!(now.0.contains(mark), "{block}: {}", now.0);
        for html in &on_home {
            assert!(!html.contains(mark), "{block} left Home: {html}");
        }
    }
    // These have a page of their own that never needed Home.
    for (block, mark) in [
        ("status strip", "Production right now"),
        ("frictions", r#"id="fric-h""#),
        ("in flight", r#"id="loop-h""#),
        ("Web Vitals", r#"id="wv-h""#),
        ("release table", "v2 compared with v1"),
        ("revenue", r#"id="rev-h""#),
        ("role gaps", r#"id="gaps-h""#),
        ("roles", "Who uses the app"),
        ("funnels", r#"id="fun-h""#),
        ("flag cohorts", r#"id="flags-h""#),
        ("flags", "new-nav"),
        ("paths to value", "Paths to value"),
        ("retention curve", r#"id="ret-h""#),
        ("weekly cohorts", "First seen (week of)"),
        ("task times", "Task time"),
    ] {
        for html in &on_home {
            assert!(!html.contains(mark), "{block} left Home: {html}");
        }
    }
}

/// What a page shows from Home.
type Page = fn(&FromHome<WithAside>) -> Markup;

/// On its new page a block that could not be read still says so, alone and
/// with why; one that is not counted yet says that.
#[test]
fn a_moved_block_says_why_it_is_not_there() {
    let without = |block| {
        let mut b = with_everything();
        b.home.unread = vec![UnreadBlock {
            block,
            reason: UnreadReason::TimeLimit,
            error: "table secret_9 not found".into(),
        }];
        FromHome::Read(Box::new(b))
    };
    let why = UnreadReason::TimeLimit.words();
    let all: [(BoardBlock, &str, Page); 4] = [
        (BoardBlock::Visitors, "Visitors", visitors),
        (BoardBlock::AgentVisitors, "Sessions by agents", audience),
        (BoardBlock::Curves, "Sessions per day", audience),
        (BoardBlock::Mood, "How people feel", feedback),
    ];
    for (block, what, page) in all {
        let html = page(&without(block)).into_string();
        assert!(
            html.contains(&format!("{what}: could not be read now, {why}.")),
            "{what}: {html}"
        );
        assert_eq!(html.matches("could not be read").count(), 1, "{html}");
        assert!(!html.contains("secret_9"), "{html}");
        let waits = page(&FromHome::BeingCounted).into_string();
        assert!(
            waits.contains(&format!("{what}: being counted.")),
            "{waits}"
        );
        let failed = page(&FromHome::Unread(UnreadReason::Memory)).into_string();
        assert!(failed.contains(UnreadReason::Memory.words()), "{failed}");
    }
    let FromHome::Read(b) = without(BoardBlock::Plans) else {
        panic!("read")
    };
    let html = plans(&b).into_string();
    assert!(html.contains("Could not be read now"), "{html}");
    // Nothing is counted for the settings.
    let none = install("p1", None).into_string();
    assert!(none.contains("Not counted yet.") && none.contains(r#"href="/p/p1""#));
}

/// The score of the mood check has its range and the one before; without an
/// answer it says so, and an app that never asked shows nothing.
#[test]
fn how_people_feel_has_its_range_and_no_verdict() {
    let b = with_everything();
    let home = |b: &WithAside| feedback(&FromHome::Read(Box::new(b.clone()))).into_string();
    let html = home(&b);
    assert!(html.contains("range ") && html.contains(" pts"), "{html}");
    assert!(html.contains("14 answers"), "{html}");
    assert!(html.contains("of those asked answered"), "{html}");
    let mut never = b;
    never.aside.mood = None;
    assert!(!home(&never).contains("How people feel"));
}

/// A finding on a feature says how much feedback the feature got this week
/// and links to it (#718); one without feedback, or on a release of the
/// same name, says nothing.
#[test]
fn a_finding_on_a_feature_links_the_week_feedback() {
    use crate::analysed::finding;
    use openlens_engine::findings::Kind;
    let said = vec![
        finding(Kind::Feature, "export", "painful"),
        finding(Kind::Feature, "search", "healthy"),
        finding(Kind::Release, "search", "healthy"),
    ];
    let said_on = |b: &Board| findings_section("p1", &Filters::default(), b).into_string();
    let quiet = Board {
        analysed: openlens_engine::analysed::Analysed::of(said, "production"),
        ..full()
    };
    assert!(!said_on(&quiet).contains("feedback this week"));
    let heard = Board {
        feedback_week: vec![("search".into(), 3)],
        ..quiet
    };
    let html = said_on(&heard);
    assert_eq!(html.matches("3 feedback this week").count(), 1, "{html}");
    assert!(html.contains("/p/p1/features/search?"), "{html}");
}
