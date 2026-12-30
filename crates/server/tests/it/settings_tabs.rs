//! A tab of the project settings reads what it shows (UI4-5.1): what the
//! others need costs it nothing, and does not stop it when it cannot be
//! read.

use super::*;

/// *Environments* last: it classifies the hosts in the background.
const TABS: [&str; 6] = [
    "",
    "/install",
    "/alerts",
    "/sharing",
    "/data",
    "/environments",
];

async fn tab(h: &Harness, owner: &str, tab: &str) -> StatusCode {
    let uri = format!("/p/default/settings{tab}");
    get(h, &uri, Some(owner), false).await.status()
}

#[tokio::test]
async fn a_tab_opens_when_only_another_one_cannot_be_read() {
    let cut = "[{\"id\":\"ana wrote thi";
    for lost in ["/install", "/sharing", "/alerts"] {
        let h = harness();
        let owner = login_cookie(&h).await;
        let meta = &h.state.meta;
        match lost {
            "/install" => meta.lose_table_for_tests("feature_maps").unwrap(),
            "/sharing" => meta.lose_table_for_tests("share_links").unwrap(),
            _ => meta.set_project_setting("default", "alerts", cut).unwrap(),
        }
        for t in TABS {
            let s = tab(&h, &owner, t).await;
            assert_eq!(s != StatusCode::OK, t == lost, "{lost} lost, {t:?}: {s}");
        }
    }
}

#[tokio::test]
async fn the_wiring_check_is_counted_on_its_tab_only() {
    let mut h = harness();
    let (s, _) = post(&h, "/capture", batch(&h.key), false).await;
    assert_eq!(s, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
    let owner = login_cookie(&h).await;
    let reads = openlens_query::Reads::default();
    h.state.query = h.state.query.noting(&reads);
    for t in TABS {
        let _ = reads.take();
        assert_eq!(tab(&h, &owner, t).await, StatusCode::OK, "{t:?}");
        let asked = reads.take();
        let counted = asked.iter().any(|r| r.sql.contains("AS identified"));
        assert_eq!(counted, t == "/install", "{t:?}");
        if t == "/data" {
            assert!(asked.is_empty(), "{asked:?}");
        }
    }
}
