//! Recurring revenue (#1102): what the app's server records with a token,
//! from the API to the pages, goals and accounts; and who cannot write it.

use super::team::api_as;
use super::*;
use serde_json::{Value, json};

const WRITE: &str = "/api/projects/default/subscriptions";
const READ: &str = "/api/projects/default/recurring-revenue";

async fn read(h: &Harness, uri: &str) -> Value {
    let (s, v) = api_as(h, "GET", uri, "adm_test", "").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v
}

async fn record(h: &Harness, body: Value) -> Value {
    let (s, v) = api_as(h, "POST", WRITE, "adm_test", &body.to_string()).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v
}

async fn token(h: &Harness, scope: &str) -> String {
    let body = json!({"scope": scope, "projects": ["default"], "label": scope}).to_string();
    let (s, v) = api_as(h, "POST", "/api/tokens", "adm_test", &body).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v["token"].as_str().unwrap().to_owned()
}

fn ago(days: i64) -> String {
    (chrono::Utc::now() - chrono::Duration::days(days)).to_rfc3339()
}

fn close(a: &Value, b: f64) -> bool {
    a.as_f64().is_some_and(|a| (a - b).abs() < 1e-6)
}

/// `n` members of `account`, active now, on the feature `reports`.
async fn people(h: &Harness, account: &str, n: usize) {
    let events: Vec<Value> = (0..n)
        .flat_map(|i| {
            let who = format!("{account}{i}");
            [
                json!({"event": "$identify", "distinct_id": who, "properties": {"$account": account}}),
                json!({"event": "$feature", "distinct_id": who, "properties": {"$account": account, "$feature": "reports", "$pathname": "/"}}),
            ]
        })
        .collect();
    let body = json!({ "key": h.key, "batch": events }).to_string();
    let (status, _) = post(h, "/capture", body.into_bytes(), false).await;
    assert_eq!(status, StatusCode::OK);
    openlens_server::flush_now(&h.state).unwrap();
}

fn not_available(goals: &Value) -> bool {
    goals["not_available"]
        .as_array()
        .unwrap()
        .iter()
        .any(|g| g["kpi"] == "recurring_revenue")
}

#[tokio::test]
async fn the_movements_add_up_and_nothing_shows_without_a_subscription() {
    let h = harness();
    let owner = login_cookie(&h).await;
    people(&h, "acme", 3).await;
    people(&h, "duo", 2).await;

    // Nothing recorded: no view, and goals say why.
    let v = read(&h, READ).await;
    assert!(
        v["currencies"].as_array().unwrap().is_empty() && v["note"].is_string(),
        "{v}"
    );
    let page = body_text(get(&h, "/p/default/revenue", Some(&owner), false).await).await;
    assert!(!page.contains("Recurring revenue"), "{page}");
    assert!(not_available(
        &read(&h, "/api/projects/default/goals").await
    ));
    let accounts = read(&h, "/api/projects/default/accounts").await;
    assert!(
        accounts["accounts"][0].get("recurring").is_none(),
        "{accounts}"
    );

    // acme goes from 100 to 160 a month with 8 seats; duo from 50 to 20;
    // gone paid a year at once, 10 a month, then left.
    let sub = |account: &str, amount: f64, status: &str, days: i64| {
        json!({"account": account, "plan": "pro", "amount": amount, "currency": "EUR",
               "status": status, "at": ago(days)})
    };
    record(&h, sub("acme", 100.0, "active", 130)).await;
    let mut up = sub("acme", 160.0, "active", 40);
    up["seats"] = json!(8);
    assert_eq!(record(&h, up.clone()).await["recorded"], true);
    assert_eq!(
        record(&h, up).await["recorded"],
        false,
        "a webhook sent twice"
    );
    record(&h, sub("duo", 50.0, "active", 120)).await;
    record(&h, sub("duo", 20.0, "past_due", 35)).await;
    let mut year = sub("gone", 120.0, "active", 110);
    year["interval"] = json!("year");
    record(&h, year).await;
    record(&h, sub("gone", 0.0, "canceled", 50)).await;

    let v = read(&h, READ).await;
    let eur = &v["currencies"][0];
    assert_eq!(eur["currency"], "EUR", "{v}");
    assert!(close(&eur["now"], 180.0), "{v}");
    let months = eur["months"].as_array().unwrap();
    let mut last = 0.0;
    for m in months {
        let n = |k: &str| m[k].as_f64().unwrap();
        assert!((n("start") - last).abs() < 1e-6, "{m}");
        let sum = n("start") + n("new") + n("resurrected") + n("expansion")
            - n("contraction")
            - n("churned");
        assert!((sum - n("end")).abs() < 1e-6, "{m}");
        last = n("end");
    }
    assert!((last - 180.0).abs() < 1e-6, "{v}");
    let total = |k: &str| months.iter().filter_map(|m| m[k].as_f64()).sum::<f64>();
    assert!((total("new") - 160.0).abs() < 1e-6, "{v}");
    assert!((total("churned") - 10.0).abs() < 1e-6, "{v}");

    // Under 3 users: counted, never named.
    assert_eq!(eur["by_account"].as_array().unwrap().len(), 1, "{v}");
    assert_eq!(eur["by_account"][0]["account"], "acme", "{v}");
    assert!(close(&eur["small"]["now"], 20.0), "{v}");
    assert!(
        !v.to_string().contains("duo") && !v.to_string().contains("gone"),
        "{v}"
    );
    // Both sides used the feature; `gone` pays less and did nothing.
    assert_eq!(
        (
            &v["behaviour"]["accounts_more"],
            &v["behaviour"]["accounts_less"]
        ),
        (&json!(1), &json!(2)),
        "{v}"
    );
    assert_eq!(
        v["behaviour"]["features"][0],
        json!({"feature": "reports", "more": 1, "less": 1}),
        "{v}"
    );

    // The accounts carry it, with the seats their subscription pays.
    let a = read(&h, "/api/projects/default/accounts").await;
    let acme = &a["accounts"][0];
    assert!(close(&acme["recurring"][0]["now"], 160.0), "{a}");
    assert_eq!(acme["team"]["seats"], json!({"used": 3, "paid": 8}), "{a}");
    assert!(!a.to_string().contains("duo"), "{a}");

    let goals = read(&h, "/api/projects/default/goals").await;
    assert!(!not_available(&goals), "{goals}");
    let offered = goals["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["kpi"] == "recurring_revenue")
        .unwrap_or_else(|| panic!("{goals}"));
    assert!(close(&offered["current"], 180.0), "{goals}");

    let page = body_text(get(&h, "/p/default/revenue", Some(&owner), false).await).await;
    assert!(
        page.contains("Recurring revenue (EUR)") && page.contains("acme"),
        "{page}"
    );
    assert!(!page.contains("duo") && !page.contains(" style="), "{page}");

    // Another environment has its own.
    let staging = read(&h, &format!("{READ}?env=staging")).await;
    assert!(
        staging["currencies"].as_array().unwrap().is_empty(),
        "{staging}"
    );
    // The history goes with the project.
    h.state.meta.delete_project("default").unwrap();
    assert!(
        h.state
            .meta
            .subscriptions("default", "production")
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn only_a_write_token_records_revenue_and_never_a_card() {
    let h = harness();
    let good = json!({"account": "acme", "amount": 49, "currency": "EUR", "status": "active"});
    // The public capture key opens nothing, in a header or as an event.
    let r = router(h.state.clone())
        .oneshot(
            Request::post(WRITE)
                .header("x-openlens-key", &h.key)
                .header("content-type", "application/json")
                .body(Body::from(good.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
    let forged = json!({"key": h.key, "batch": [
        {"event": "$subscription", "distinct_id": "eve", "properties": {"account": "acme", "amount": 9000, "currency": "EUR", "status": "active"}}
    ]});
    let _ = post(&h, "/capture", forged.to_string().into_bytes(), false).await;
    openlens_server::flush_now(&h.state).unwrap();
    // A read token reads only.
    let reader = token(&h, "read").await;
    let (s, _) = api_as(&h, "POST", WRITE, &reader, &good.to_string()).await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    // A card, an address or an unknown field refuses the whole call.
    let writer = token(&h, "write").await;
    let with = |k: &str, v: Value| {
        let mut b = good.clone();
        b[k] = v;
        b
    };
    let address = format!("bob{}corp.example", '@');
    for bad in [
        with("card", json!({"last4": "4242"})),
        with("billing_address", json!("1 Main Street")),
        with("plan", json!("4242".repeat(4))),
        with("account", json!(address)),
        with("currency", json!("euros")),
        with("amount", json!(-5)),
    ] {
        let (s, v) = api_as(&h, "POST", WRITE, &writer, &bad.to_string()).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{bad}: {v}");
    }
    let stored = |h: &Harness| h.state.meta.subscriptions("default", "production").unwrap();
    assert!(stored(&h).is_empty());

    // The app's server, with its own token on this project.
    let (s, v) = api_as(&h, "POST", WRITE, &writer, &good.to_string()).await;
    assert_eq!((s, &v["recorded"]), (StatusCode::OK, &json!(true)), "{v}");
    assert_eq!(stored(&h).len(), 1);
}

/// The tab comes with the first payment in production; before it, the address
/// answers with what to send (#1357). A line of the page opens its account.
#[tokio::test]
async fn the_revenue_tab_comes_with_the_first_payment() {
    let h = harness();
    let owner = login_cookie(&h).await;
    people(&h, "acme", 3).await;
    let page = |uri: &'static str| {
        let (h, owner) = (&h, &owner);
        async move { body_text(get(h, uri, Some(owner), false).await).await }
    };
    // The tab is in the bar of its section, which Audience shows (Accounts has
    // the way back to it instead); the search always has the page.
    let tab = |html: &str| {
        let at = html
            .find("class=\"section-tabs\" aria-label=\"People\"")
            .unwrap();
        let bar = &html[at..at + html[at..].find("</nav>").unwrap()];
        bar.contains("/p/default/revenue")
    };
    assert!(!tab(&page("/p/default/audience").await));
    let empty = page("/p/default/revenue").await;
    assert!(empty.contains("No payment recorded yet") && empty.contains("order_paid"));

    let sub = json!({"account": "acme", "amount": 49, "currency": "EUR", "status": "active", "at": ago(5)});
    record(&h, sub).await;
    assert!(tab(&page("/p/default/audience").await));
    let html = page("/p/default/revenue").await;
    assert!(html.contains("New on ") && html.contains("3 of 3 active"));
    let open = page("/p/default/accounts?account=acme&all=1").await;
    assert!(open.contains("id=\"acc-open\" open"), "{open}");
}
