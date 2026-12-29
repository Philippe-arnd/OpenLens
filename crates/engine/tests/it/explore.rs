//! The win-back flags (#269): who came back is counted, whatever the length
//! of the flag's list, and a failed read is not nobody (rule 11).

use openlens_engine::commands::explore::{FlagAudience, FlagAudiences, FlagAudiencesInput};
use openlens_engine::commands::{Caller, Command, Error, Host};
use openlens_meta::Project;

use super::*;
use crate::maintenance::TestHost;

/// A project whose flag lists `users` people, the last of them active now.
fn seeded(users: usize) -> (TestHost, Project) {
    let (h, p) = TestHost::new();
    let ids: Vec<String> = (0..users).map(|n| format!("u{n}")).collect();
    let flag = serde_json::json!({"key": "back", "enabled": true, "rollout": 100, "users": ids});
    h.meta()
        .save_flag(&p.id, "back", &flag.to_string())
        .unwrap();
    let visit = E {
        user: ids.last().unwrap(),
        role: "member",
        session: "s1",
        event: "$pageview",
        mins_ago: 5,
        feature: None,
        release: "v1",
        props: "{}",
    };
    let mut visit = mk(&visit, 0);
    visit.project.clone_from(&p.id);
    let (mut w, _) = Writer::open(h.data_dir(), FlushPolicy::default()).unwrap();
    w.append(&[visit]).unwrap();
    w.flush().unwrap();
    (h, p)
}

async fn read(h: &TestHost, p: &Project) -> Result<Vec<FlagAudience>, Error> {
    let input = FlagAudiencesInput {
        project: p.id.clone(),
        filters: None,
    };
    FlagAudiences::run(h, &Caller::default(), input).await
}

#[tokio::test]
async fn who_came_back_is_counted_however_long_the_list() {
    let (h, p) = seeded(openlens_flags::MAX_USERS);
    let a = read(&h, &p).await.unwrap();
    assert_eq!(a[0].treated, openlens_flags::MAX_USERS as i64);
    assert_eq!(a[0].treated_active, 1);
}

#[tokio::test]
async fn a_count_that_fails_is_an_error_and_not_nobody() {
    let (mut h, p) = seeded(2);
    assert_eq!(read(&h, &p).await.unwrap()[0].treated_active, 1);
    h.fail_queries(&["SELECT DISTINCT distinct_id"]);
    assert!(matches!(read(&h, &p).await, Err(Error::Unavailable(_))));
    h.meta().lose_table_for_tests("flags").unwrap();
    assert!(matches!(read(&h, &p).await, Err(Error::Storage(_))));
}
