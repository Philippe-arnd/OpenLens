//! `features.set_churn_window` over the API (D-420): one value of the map
//! changes, in a new version that says who and what.

use serde_json::json;

use super::alert_rules::call;
use super::*;

const URI: &str = "/api/projects/default/feature-map/churn-window";
const MAP: &str = "version: 1\nchurn_after_days: 14 # two weeks\nfeatures:\n  - key: notes\n    name: Notes\n    success: saved\n    entry: { routes: ['/notes'] }\n";

#[tokio::test]
async fn the_churn_window_changes_in_a_new_version_of_the_map() {
    let h = harness();
    let (s, v) = call(&h, "PUT", URI, "adm_test", json!({"days": 30})).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(v.to_string().contains("push one first"), "{v}");

    crate::voice::put_map(&h, MAP).await;
    let stored = || h.state.meta.feature_map("default").unwrap().unwrap();
    let (first, _) = stored();
    let token = |scope| {
        let meta = &h.state.meta;
        let made = meta.create_api_token(scope, None, "agent", openlens_meta::OWNER);
        made.unwrap().1
    };
    let (s, _) = call(&h, "PUT", URI, &token("read"), json!({"days": 30})).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    for days in [0, 366] {
        let (s, v) = call(&h, "PUT", URI, "adm_test", json!({"days": days})).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    }
    assert_eq!(stored(), (first, MAP.to_owned()), "nothing was saved");

    let body = json!({"days": 30, "seen": first});
    let (s, v) = call(&h, "PUT", URI, &token("write"), body.clone()).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!((&v["before"], &v["changed"]), (&json!(14), &json!(true)));
    let (now, yaml) = stored();
    assert_eq!(v["version"], now);
    assert_eq!(yaml, MAP.replace("14 #", "30 #"));
    let log = h.state.meta.audit_log(10).unwrap();
    let said = format!("{log:?}");
    assert!(said.contains("churn_after_days 14 → 30"), "{said}");

    // The same page sent again: the map it was read from is not the latest.
    let (s, _) = call(&h, "PUT", URI, "adm_test", body).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    // The value it has already: no version, no line in the log.
    let (s, v) = call(&h, "PUT", URI, "adm_test", json!({"days": 30})).await;
    assert_eq!((s, &v["changed"]), (StatusCode::OK, &json!(false)));
    assert_eq!(stored().0, now);
    assert_eq!(h.state.meta.audit_log(10).unwrap().len(), log.len());
}
