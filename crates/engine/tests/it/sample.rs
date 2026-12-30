//! The known events that the board numbers of these tests are read from.

use chrono::{Duration, Utc};
use openlens_event::Event;
use openlens_query::{Limits, QueryEngine};
use openlens_storage::{FlushPolicy, Writer};

/// One event, in short.
pub(super) struct E<'a> {
    pub user: &'a str,
    pub role: &'a str,
    pub session: &'a str,
    pub event: &'a str,
    pub mins_ago: i64,
    pub feature: Option<&'a str>,
    pub release: &'a str,
    pub props: &'a str,
}

pub(super) fn mk(e: &E<'_>, n: usize) -> Event {
    let ts = Utc::now() - Duration::minutes(e.mins_ago);
    Event {
        uuid: format!("{}-{}-{n}", e.user, e.mins_ago),
        project: "p".into(),
        event: e.event.into(),
        distinct_id: e.user.into(),
        session_id: Some(e.session.into()),
        timestamp: ts,
        received_at: ts,
        url: None,
        path: Some("/".into()),
        feature: e.feature.map(Into::into),
        role: Some(e.role.into()),
        account: None,
        plan: None,
        environment: "production".into(),
        release: Some(e.release.into()),
        flags: None,
        properties: e.props.into(),
    }
}

pub(super) fn dataset() -> (tempfile::TempDir, QueryEngine) {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let base = |user, role, session, event, mins_ago, feature, release| E {
        user,
        role,
        session,
        event,
        mins_ago,
        feature,
        release,
        props: "{}",
    };
    let rows = vec![
        // admin: a 10-minute session with an export, on v2
        base("a1", "admin", "s1", "$pageview", 20, None, "v2"),
        base("a1", "admin", "s1", "$click", 10, Some("export"), "v2"),
        // member: two sessions, one bounce, one with an error, on v1 then v2
        base("m1", "member", "s2", "$pageview", 60 * 30, None, "v1"),
        base("m1", "member", "s3", "$pageview", 5, None, "v2"),
        base("m1", "member", "s3", "$error", 4, None, "v2"),
        base("m1", "member", "s3", "$click", 3, Some("search"), "v2"),
        base("m2", "member", "s4", "$click", 2, Some("search"), "v2"),
        E {
            props: r#"{"$name":"LCP","$value":1800,"$rating":"good"}"#,
            ..base("a1", "admin", "s1", "$vital", 9, None, "v2")
        },
        E {
            props: r#"{"$name":"LCP","$value":5200,"$rating":"poor"}"#,
            ..base("m1", "member", "s3", "$vital", 2, None, "v2")
        },
    ];
    let evs: Vec<_> = rows.iter().enumerate().map(|(i, e)| mk(e, i)).collect();
    w.append(&evs).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    (dir, q)
}
