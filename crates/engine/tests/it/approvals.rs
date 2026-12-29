//! Approval requests (#804, D-130): a request goes when it no longer
//! applies, not when the store cannot be read, and only a caller of every
//! project files the one that names every project.

use openlens_engine::commands::approvals::{
    Decide, DecideInput, Decision, File, List, ListInput, RequestInput,
};
use openlens_engine::commands::{Caller, Command, Error, Host};
use serde_json::json;

use crate::maintenance::TestHost;

fn request(project: &str, command: &str, input: serde_json::Value) -> RequestInput {
    RequestInput {
        project: project.to_owned(),
        command: command.to_owned(),
        input,
        ..RequestInput::default()
    }
}

#[tokio::test]
async fn a_request_that_cannot_be_checked_now_still_waits() {
    let (h, p) = TestHost::new();
    let agent = Caller::default();
    let page = json!({"enabled": true, "slug": "shop"});
    let filed = File::run(&h, &agent, request(&p.id, "status_page.set", page))
        .await
        .unwrap();
    let approve = DecideInput {
        project: p.id.clone(),
        id: filed.request.id,
        decision: Decision::Approve,
    };
    let left = || async {
        let input = ListInput {
            project: p.id.clone(),
        };
        List::run(&h, &agent, input).await.unwrap().requests.len()
    };
    h.meta().lose_table_for_tests("status_pages").unwrap();
    let failed = Decide::run(&h, &agent, approve).await;
    assert!(matches!(failed, Err(Error::Storage(_))));
    assert_eq!(left().await, 1);
}

#[tokio::test]
async fn a_limited_caller_does_not_file_the_instance_s_page() {
    let (h, p) = TestHost::new();
    let limited = Caller {
        projects: Some(vec![p.id.clone()]),
        ..Caller::default()
    };
    let ask = || request(&p.id, "instance_status_page.set", json!({"enabled": true}));
    let refused = File::run(&h, &limited, ask()).await;
    assert!(matches!(refused, Err(Error::Invalid(_))));
    assert!(File::run(&h, &Caller::default(), ask()).await.is_ok());
}
