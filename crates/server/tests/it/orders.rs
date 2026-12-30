//! Standing orders on the dashboard and over the API (#1090, D-234): an
//! admin signed in switches one on and stops it on Alert rules (#1379); a token,
//! the automation token included, and a project's admin do not.

use super::agent_views::over_mcp;
use super::team::api_as;
use super::*;
use openlens_engine::commands::{Host, orders};

const PAGE: &str = "/p/default/rules";

async fn ready(h: &Harness) {
    let rule = serde_json::json!({"condition": "nothing", "reason": "quiet"}).to_string();
    let uri = "/api/projects/default/alert-rules/silence";
    let (s, v) = api_as(h, "PUT", uri, "adm_test", &rule).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let f = serde_json::json!({"key": "editor", "enabled": true, "rollout": 100}).to_string();
    h.state.meta.save_flag("default", "editor", &f).unwrap();
}

/// The value of the form's rule: its key and what the person saw of it.
fn rule_value(page: &str) -> String {
    let at = page.find("value=\"silence:").unwrap() + "value=\"".len();
    page[at..].split('"').next().unwrap().replace(':', "%3A")
}

#[tokio::test]
async fn an_admin_switches_an_order_on_and_stops_it() {
    let h = harness();
    let admin = login_cookie(&h).await;
    let text = body_text(get(&h, PAGE, Some(&admin), false).await).await;
    assert!(text.contains("OpenLens changes nothing by itself"));
    ready(&h).await;
    let text = body_text(get(&h, PAGE, Some(&admin), false).await).await;
    let body = format!(
        "rule={}&act=flag_off%3Aeditor&days=30&max_runs=2&note=night",
        rule_value(&text)
    );
    // Neither the automation token nor an admin of this project only.
    let limited = invite(
        &h,
        serde_json::json!({"email": "limited\u{40}example.com", "role": "admin", "projects": ["default"]}),
    )
    .await;
    assert_eq!(
        post_form(&h, "/p/default/orders", &limited, &body).await,
        StatusCode::FORBIDDEN
    );
    let r = router(h.state.clone())
        .oneshot(
            Request::post("/p/default/orders")
                .header("authorization", "Bearer adm_test")
                .header("content-type", "application/x-www-form-urlencoded")
                .header("sec-fetch-site", "same-origin")
                .body(Body::from(body.clone()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        post_form(&h, "/p/default/orders", &admin, &body).await,
        StatusCode::SEE_OTHER
    );
    let (s, v) = api_as(&h, "GET", "/api/projects/default/orders", "adm_test", "").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["orders"].as_array().unwrap().len(), 1);
    assert_eq!(v["orders"][0]["state"], "on");
    let id = v["orders"][0]["id"].as_str().unwrap().to_owned();
    let seen = body_text(get(&h, PAGE, Some(&limited), false).await).await;
    assert!(seen.contains("turn the flag `editor` off") && !seen.contains("/revoke"));
    let stop = format!("/p/default/orders/{id}/revoke");
    assert_eq!(
        post_form(&h, &stop, &admin, "").await,
        StatusCode::SEE_OTHER
    );
    let log = format!("{:?}", h.state.meta.audit_log(20).unwrap());
    assert!(log.contains("orders.set") && log.contains("orders.revoke"));
}

/// Each of the three forms leads back to Alert rules; Next actions says
/// where the orders are and has no form of them; the dialog of the rule says
/// that a change stops the order.
#[tokio::test]
async fn the_three_forms_lead_back_to_the_alert_rules() {
    let h = harness();
    let admin = login_cookie(&h).await;
    ready(&h).await;
    let actions = body_text(get(&h, "/p/default/actions", Some(&admin), false).await).await;
    assert!(!actions.contains("id=\"orders\""), "no order, no line");
    let body = format!(
        "rule={}&act=flag_off%3Aeditor&days=30&max_runs=2",
        rule_value(&body_text(get(&h, PAGE, Some(&admin), false).await).await)
    );
    let now = chrono::Utc::now().timestamp();
    let to = |uri: String, body: String| {
        let (app, admin) = (router(h.state.clone()), admin.clone());
        async move {
            let r = app
                .oneshot(
                    Request::post(uri)
                        .header("cookie", admin)
                        .header("origin", "http://localhost:8686")
                        .header("content-type", "application/x-www-form-urlencoded")
                        .body(Body::from(body))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(r.status(), StatusCode::SEE_OTHER);
            assert_eq!(r.headers()["location"], "/p/default/rules#orders");
        }
    };
    to("/p/default/orders".into(), body).await;
    let id = orders::list(&h.state.meta, "default", now).unwrap()[0]
        .id
        .clone();
    let actions = body_text(get(&h, "/p/default/actions", Some(&admin), false).await).await;
    assert!(actions.contains("id=\"orders\"") && actions.contains("/p/default/rules#orders"));
    assert!(!actions.contains("/p/default/orders"), "{actions}");
    let edit = format!("{PAGE}/edit?key=silence");
    let warned = "it stops acting until someone switches a new order on";
    let dialog = body_text(get(&h, &edit, Some(&admin), false).await).await;
    assert!(dialog.contains(warned), "{dialog}");
    to(format!("/p/default/orders/{id}/revoke"), String::new()).await;
    let dialog = body_text(get(&h, &edit, Some(&admin), false).await).await;
    assert!(!dialog.contains(warned), "a stopped order holds no rule");

    // An order that acted, whose run is undone.
    let body = format!(
        "rule={}&act=flag_off%3Aeditor&days=30&max_runs=1",
        rule_value(&body_text(get(&h, PAGE, Some(&admin), false).await).await)
    );
    to("/p/default/orders".into(), body).await;
    // The server's own state: the harness only wraps it.
    let host: &AppState = &h.state;
    let p = Host::project(host, "default").await.unwrap();
    let t = chrono::Utc::now() + chrono::Duration::minutes(1);
    let seen = format!("{} 0", t.timestamp());
    host.meta
        .set_project_setting("default", "alert_rules_pass", &seen)
        .unwrap();
    openlens_engine::rules::pass::run(host, &p, t, None, true).await;
    assert_eq!(orders::pass::run(host, &p, t).await, 1);
    let page = body_text(get(&h, PAGE, Some(&admin), false).await).await;
    let undo = page.find("/p/default/orders/runs/").unwrap();
    let undo = page[undo..].split('"').next().unwrap().to_owned();
    to(undo, String::new()).await;
}

#[tokio::test]
async fn an_agent_reads_the_orders_and_has_no_tool_to_set_one() {
    let h = harness();
    ready(&h).await;
    let (_, token) = h
        .state
        .meta
        .create_api_token("read", None, "agent", openlens_meta::OWNER)
        .unwrap();
    let v = over_mcp(&h, &token, "standing_orders", serde_json::json!({})).await;
    assert!(v.to_string().contains("request_approval"), "{v}");
    for (method, path) in [
        ("POST", "/api/projects/default/orders"),
        ("DELETE", "/api/projects/default/orders"),
    ] {
        let (s, _) = api_as(&h, method, path, "adm_test", "{}").await;
        assert!(!s.is_success(), "{method} {path}");
    }
}
