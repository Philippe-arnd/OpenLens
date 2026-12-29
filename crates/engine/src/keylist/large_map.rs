//! Every read that names the map's features or events, on the largest map:
//! it answers, and says of two features what a map of these two says.
#![allow(clippy::unwrap_used)]

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Duration, Utc};
use openlens_event::Event;
use openlens_featuremap::{FeatureMap, MAX_FEATURES};
use openlens_query::QueryEngine;
use serde_json::{Value, json};

use crate::Filters;
use crate::verdict_read::{Against, Scope};
use crate::whole::tests::{engine, event};

fn key(i: usize) -> String {
    format!("feature-with-a-long-name-{i:03}")
}

fn done(i: usize) -> String {
    format!("{}-done", key(i))
}

/// The property that the success event of feature `i` requires.
fn required(i: usize) -> String {
    let prop = i % openlens_featuremap::MAX_REQUIRED;
    format!("a-required-property-with-the-longest-name-{prop:02}")
}

/// A map of `n` features, each with all that a query may name: a former
/// key, a success event, an area, the feature before it and a target, and
/// as many declared events and required properties as a map holds.
fn map(n: usize) -> FeatureMap {
    let mut yaml = String::from("features:\n");
    for i in 0..n {
        yaml.push_str(&format!(
            "  - key: {key}\n    name: F{i}\n    area: Area number {i}\n    renamed_from: [former-{i:03}]\n    \
             entry: {{ routes: ['/f{i}'] }}\n    success: {done}\n    targets: {{ completion: 0.9 }}\n",
            key = key(i),
            done = done(i),
        ));
        if i > 0 {
            yaml.push_str(&format!("    requires: [{}]\n", key(i - 1)));
        }
        if i < openlens_featuremap::MAX_EVENTS {
            yaml.push_str(&format!(
                "    events: [{{ name: {}, required: [{}] }}]\n",
                done(i),
                required(i)
            ));
        }
    }
    let parsed = openlens_featuremap::parse(&yaml);
    parsed.map.unwrap_or_else(|| panic!("{:?}", parsed.issues))
}

/// Ann uses the two first features and completes the first, three days ago
/// on v1 and two hours ago on v2; Bob only opens the first.
fn events(now: DateTime<Utc>) -> Vec<Event> {
    const DAYS_AGO: i64 = 3 * 1_440;
    let paid = r#"{"revenue":12,"currency":"EUR","$variants":"beta=on"}"#;
    let answer = r#"{"$about":"former-000","$interaction":"i1","$outcome":"accepted","$prompt_version":"p1","$variants":"beta=on"}"#;
    let on = r#"{"$variants":"beta=on"}"#;
    let off = r#"{"$variants":"beta=off"}"#;
    let first = done(0);
    let first = first.as_str();
    [
        ("ann", "$pageview", "/f0", DAYS_AGO + 60, on),
        ("ann", first, "", DAYS_AGO + 55, paid),
        ("ann", "$identify", "", 125, on),
        ("ann", "$pageview", "/f0", 120, on),
        ("ann", "$ai_outcome", "", 118, answer),
        ("ann", first, "", 115, paid),
        ("ann", "$pageview", "/f1", 110, on),
        ("bob", "$identify", "", 105, off),
        ("bob", "$pageview", "/f0", 100, off),
    ]
    .into_iter()
    .map(|(user, name, path, mins, props)| {
        let mut e = event(user, &format!("{user}-{}", mins / 1_440), name);
        e.uuid = format!("{user}-{mins}");
        e.timestamp = now - Duration::minutes(mins);
        e.received_at = e.timestamp;
        e.path = (!path.is_empty()).then(|| path.to_owned());
        e.release = Some(if mins > DAYS_AGO { "v1" } else { "v2" }.into());
        e.account = Some("acme".into());
        e.flags = (user == "ann").then(|| "beta".to_owned());
        e.properties = props.into();
        e
    })
    .collect()
}

/// What every read says of the two first features of `map`.
async fn said(q: &QueryEngine, map: &FeatureMap, now: DateTime<Utc>) -> Value {
    let f = Filters::default();
    let (p, some) = ("p", Some((map, 1)));
    let ours = |k: &str| k == key(0) || k == key(1);

    let health = crate::map_health(q, p, map, &f).await.unwrap();
    let of_two = health.features.iter().filter(|x| ours(&x.key));
    let areas = health.areas.iter().filter(|a| a.users > 0);
    let bound = q.with_params(&f.params().unwrap());
    let release = Some(("v2".to_owned(), (now - Duration::minutes(125)).timestamp()));
    let tracked = crate::tracking::load(&bound, p, map, &f, release).await;
    let tracked = tracked.unwrap().events.remove(&done(0)).unwrap();

    let board = Box::pin(crate::board(q, p, &f, some)).await.unwrap();
    let by = crate::lifecycle::By::None;
    let lifecycle = crate::lifecycle::lifecycle(q, p, some, &f, by).await;
    let every: Vec<String> = map.features.iter().map(|x| x.key.clone()).collect();
    let (reach, each) = crate::impact::reach(q, p, map, &f, &every).await.unwrap();
    let touch = crate::Touch::First;
    let acquisition = crate::acquisition(q, p, Some(map), &f, "channel", touch).await;
    let seats = BTreeMap::from([("acme".to_owned(), 3)]);
    let team = crate::teams::read(q, p, Some(map), &f, seats, now).await;
    let (ann, _, _) = crate::person_story::read(q, p, Some(map), "ann")
        .await
        .unwrap();
    let digest = crate::digest(q, p, some).await.unwrap();
    let releases = crate::releases::releases(q, p, "UTC", None, &[], &[])
        .await
        .unwrap();
    let scope = Scope {
        environment: "production",
        tz: "UTC",
        map: some,
        goals: &[],
        touched: &HashMap::new(),
    };
    let against = Against::Release("v1".into());
    let report =
        crate::verdict_read::compare_release(q, p, scope, &releases.releases, "v2", &against, now)
            .await;
    let ai = crate::ai_outcomes::outcomes(q, p, Some(map), &f, None, 30).await;
    let weekly = crate::goals::weekly(q, p, Some(map), &f).await.unwrap();
    let of_first = |of: &BTreeMap<String, Vec<(String, f64)>>| of.get(&key(0)).cloned();
    let asked = crate::FlowQuery::default();

    json!({
        "health": of_two.map(|x| (x.uses, x.users, x.success_users)).collect::<Vec<_>>(),
        "areas": areas.map(|a| (&a.area, a.users)).collect::<Vec<_>>(),
        "ladder": health.ladder.iter().find(|r| r.from == key(0)).unwrap().reached,
        "relations": crate::feature_relations(q, p, map, None, &f).await.unwrap(),
        "tracked": (tracked.all, tracked.release, tracked.before, tracked.without.get(&required(0))),
        "flags": board.flag_cohorts,
        "sessions": board.sessions,
        "task_times": board.detail.task_times,
        "lifecycle": lifecycle.unwrap().total,
        "reach": (reach, each.get(&key(0)), each.get(&key(1))),
        "variants": crate::variant_readout(q, p, Some(map), &f, "beta", &[]).await.unwrap(),
        "revenue": crate::revenue(q, p, Some(map), &f).await.unwrap(),
        "acquisition": acquisition.unwrap(),
        "team": team.unwrap().reached,
        "activated": ann.activated,
        "digest": digest.tasks.iter().filter(|(k, _)| ours(k)).collect::<Vec<_>>(),
        "release": report.unwrap().unwrap(),
        "ai": ai.unwrap().features,
        "agents": crate::agent_visitors::read(q, p, Some(map), 30, now).await.unwrap(),
        "below": crate::rules::features::below(q, p, map, now).await,
        "weekly": (of_first(&weekly.adoption), of_first(&weekly.success), weekly.revenue),
        "flow": crate::flows(q, p, Some(map), &f, &asked).await.unwrap(),
    })
}

#[tokio::test]
async fn the_largest_map_says_of_two_features_what_a_small_one_says() {
    let now = Utc::now();
    let (_dir, q) = engine(&events(now), openlens_query::Limits::default().max_rows);
    let large = said(&q, &map(MAX_FEATURES), now).await;
    // Another engine: some numbers are kept once they are read.
    let (_dir, q) = engine(&events(now), openlens_query::Limits::default().max_rows);
    let small = said(&q, &map(2), now).await;
    let differ: Vec<String> = small
        .as_object()
        .unwrap()
        .iter()
        .filter(|(what, said)| &large[*what] != *said)
        .map(|(what, said)| format!("{what}: {}\nnot: {said}", large[what]))
        .collect();
    assert!(differ.is_empty(), "{}", differ.join("\n"));
    // And they say something.
    assert_eq!(large["health"][0][2], 1, "{}", large["health"]);
    assert_eq!(large["areas"].as_array().unwrap().len(), 2);
    assert_eq!(large["ladder"], 1);
    assert_eq!(large["tracked"][0], 2, "{}", large["tracked"]);
    assert_eq!(large["tracked"][3], 1, "{}", large["tracked"]);
    assert_eq!(large["flags"][0]["with"]["value"]["completed"], 2);
    assert_eq!(large["task_times"][0]["tasks"], 2);
    assert_eq!(large["reach"][0]["users"], 2);
    let arms = large["variants"].as_array().unwrap();
    assert!(arms.iter().any(|a| a["reached"] == 1), "{arms:?}");
    assert_eq!(large["team"]["acme"], 1);
    assert_eq!(large["activated"], true);
    assert_eq!(large["weekly"][2]["now"], 24.0, "{}", large["weekly"]);
    assert_eq!(large["flow"]["succeeded"], 2, "{}", large["flow"]);
    assert_eq!(large["ai"][0]["feature"], key(0));
    assert_eq!(large["ai"][0]["rates"]["success"]["count"], 1);
    let below: Vec<&Value> = large["below"].as_array().unwrap().iter().collect();
    assert_eq!(below.len(), 2, "{below:?}");
}
