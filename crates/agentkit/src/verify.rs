//! The verify checklist (#524, #711), shared by `openlens-cli verify` and
//! the MCP tool `verify`. Moved out of the CLI as is (#780).

use serde_json::{Value, json};

use crate::{Api, Body, SqlRows, api_error};

/// The verify checklist as JSON (shared with the MCP tool).
pub fn verify_report<A: Api + ?Sized>(c: &A, project: &str) -> Result<Value, String> {
    let n = |r: SqlRows| r.rows.first().and_then(|r| r["n"].as_i64()).unwrap_or(0);
    let recent = "timestamp >= now() - INTERVAL '1 day'";
    // Without what an earlier run of this checklist sent ([`linkage`]).
    let app = format!("{recent} AND properties NOT LIKE '%\"$verify\":true%'");
    let events = n(c.sql(
        project,
        &format!("SELECT count(*) AS n FROM events WHERE {app}"),
    )?);
    let identified = n(c.sql(
        project,
        &format!("SELECT count(*) AS n FROM events WHERE {app} AND event = '$identify'"),
    )?);
    let anonymous = n(c.sql(
        project,
        &format!("SELECT count(*) AS n FROM events WHERE {recent} AND {ANONYMOUS_USER}"),
    )?);
    let with_role = n(c.sql(
        project,
        &format!("SELECT count(*) AS n FROM events WHERE {recent} AND role IS NOT NULL"),
    )?);
    let releases = n(c.sql(
        project,
        &format!("SELECT count(DISTINCT release) AS n FROM events WHERE {recent}"),
    )?);

    let bots = n(c.sql(
        project,
        &format!("SELECT count(*) AS n FROM raw_events WHERE {recent} AND environment = 'bot'"),
    )?);

    let (map_status, map) = c.call("GET", &format!("/api/projects/{project}/feature-map"), None)?;
    let mut features = Vec::new();
    let mut partial = false;
    if map_status == 200
        && let Some(m) = map["yaml"].as_str().and_then(openlens_featuremap::stored)
    {
        let (sql, all_rules) = features_sql(&m, recent);
        let read = c.sql(project, &sql)?;
        partial = read.truncated || !all_rules;
        let mut counts: std::collections::HashMap<&str, i64> = std::collections::HashMap::new();
        for r in &read.rows {
            let key = match r["feature"].as_str() {
                Some(k) => m.current_key(k),
                None => r["path"].as_str().and_then(|p| m.feature_for_path(p)),
            };
            if let Some(k) = key {
                *counts.entry(k).or_default() += r["n"].as_i64().unwrap_or(0);
            }
        }
        for f in &m.features {
            // No event among part of the pages is not known to be none.
            let events = counts.get(f.key.as_str()).copied();
            let events = events.or((!partial).then_some(0));
            features.push(json!({ "key": f.key, "events_last_day": events }));
        }
    }
    // Hosts stored as `unknown`: counted in no production number (D-034).
    let (env_status, envs) = c.call(
        "GET",
        &format!("/api/projects/{project}/environments"),
        None,
    )?;
    let unclassified = if env_status == 200 {
        envs["unclassified"].clone()
    } else {
        json!([])
    };
    let classified = unclassified.as_array().is_none_or(Vec::is_empty);
    let rules = if env_status == 200 {
        envs["rules"].clone()
    } else {
        json!([])
    };
    let [users, roles] = signed_in(identified, anonymous, with_role);
    // Nobody in detail: there is no person to link a visit to.
    let linked = if identified == 0 && anonymous > 0 {
        None
    } else {
        Some(linkage(c, project, &rules, LINK_WAIT)?)
    };
    // A monitor's probe counted as app traffic (#861): a measure, required
    // for nothing (D-253).
    let probe = busiest_without_session(&c.sql(project, &route_share_sql(recent))?);
    // What OpenLens sees (#1099, D-241): a measure, required for nothing.
    let seen = capture_coverage(c, project)?;
    let mut checks = vec![
        json!({ "check": "events arrive", "ok": events > 0, "detail": events, "fix": "add the SDK snippet and load a page" }),
        users,
        roles,
        json!({ "check": "release is tagged", "ok": releases > 0, "detail": releases, "fix": "pass release (version or git SHA) to init or data-release" }),
        json!({ "check": "feature map pushed", "ok": map_status == 200, "detail": map["version"], "fix": "openlens-cli features push" }),
        json!({ "check": "hosts are classified", "ok": classified, "detail": unclassified, "fix": "openlens-cli env rule <host> <production|staging|preview|ignore>" }),
    ];
    checks.extend(linked);
    let ok = checks.iter().take(3).all(|c| c["ok"] == true) && map_status == 200;
    // The release layers (#524): reported, not required for `ok`.
    let layers = crate::agent_kit::release_layers(c, project)?;
    let (setup, human_todo) = checklist(c, project)?;
    Ok(json!({ "ok": ok, "checks": checks, "features": features,
        "release_layers": layers,
        "setup": setup,
        "human_todo": human_todo,
        "robots_last_day": bots,
        "capture_coverage": seen,
        "busiest_route_without_session": probe,
        "features_partial": partial,
        "note": if partial { PARTIAL } else { "features with 0 events have not been exercised yet; click through them once to confirm they fire" } }))
}

/// The events of somebody signed in and measured anonymously (D-295): the
/// server gives them `cku_` and 20 hexadecimal digits. An app's own id that
/// only starts the same is not one. The rule is `openlens_event::daily_id::is_user`,
/// which the server's own queries use; this crate only speaks SQL to it.
const ANONYMOUS_USER: &str = "regexp_match(distinct_id, '^cku_[0-9a-f]{20}$') IS NOT NULL";

/// The checks on who is signed in: identified with a role, or anonymous on
/// purpose (D-332). An app that does neither is told to call `identify`,
/// which both modes need. From the events of the last day.
fn signed_in(identified: i64, anonymous: i64, with_role: i64) -> [Value; 2] {
    if anonymous == 0 {
        return [
            json!({ "check": "users are identified", "ok": identified > 0, "detail": identified, "fix": "call openlens.identify(user.id, { role }) after login, in the anonymous mode too: it then says only that somebody is signed in, and nothing for a person marked internal" }),
            json!({ "check": "roles are sent", "ok": with_role > 0, "detail": with_role, "fix": "pass the user's real role field to identify()" }),
        ];
    }
    let seen = match identified {
        0 => format!(
            "{anonymous} events of people signed in and measured anonymously, and nobody identified: that is the anonymous mode, not a gap"
        ),
        n => format!(
            "{anonymous} events of people signed in and measured anonymously, and {n} logins of people measured in detail"
        ),
    };
    let roles = match with_role {
        0 => json!("none, and none is needed: the anonymous mode sends no role"),
        n => json!(n),
    };
    [
        json!({ "check": "signed-in people are counted", "ok": true, "detail": seen }),
        json!({ "check": "roles are sent", "ok": true, "detail": roles }),
    ]
}

/// Said when the events of the last day could not all be given a feature.
const PARTIAL: &str = "the events of the last day could not all be matched to a feature: a count is a minimum, and null means not known. `map_health` counts every feature over 30 days";

/// The longest feature expression put in a query, which the server
/// refuses over 20,000 characters.
const MAX_RULES_SQL: usize = 18_000;

/// Events per feature as the board counts them (`FeatureMap::feature_sql`):
/// a former key is its feature's, and so is a success event sent without
/// a feature. Events with neither come per page, for the caller to match
/// with the map's routes. Also whether the query holds all these rules: on
/// a very large map the success events are left out.
fn features_sql(m: &openlens_featuremap::FeatureMap, recent: &str) -> (String, bool) {
    let mut named = m.clone();
    for f in &mut named.features {
        f.entry.routes.clear();
    }
    let rules = named.feature_sql();
    let whole = rules.len() <= MAX_RULES_SQL;
    let feature = if whole { rules.as_str() } else { "feature" };
    let sql = format!(
        "SELECT feature, CASE WHEN feature IS NULL THEN path END AS path, count(*) AS n \
         FROM (SELECT {feature} AS feature, path FROM events WHERE {recent}) e \
         WHERE feature IS NOT NULL OR path IS NOT NULL GROUP BY 1, 2 ORDER BY feature, n DESC"
    );
    (sql, whole)
}

/// Of the pages the server served in the last 7 days, the share a browser
/// reported, as `kpi_report` gives it (#1099, D-241); unknown, with why,
/// when it cannot be read.
fn capture_coverage<A: Api + ?Sized>(c: &A, project: &str) -> Result<Value, String> {
    let (status, v) = c.call("GET", &format!("/api/projects/{project}/kpi-report"), None)?;
    Ok(match v.get("capture_coverage") {
        Some(seen) if status == 200 && !seen.is_null() => seen.clone(),
        _ => json!({ "share": null, "why": "The KPI report could not be read." }),
    })
}

/// The route stats of the last day per method and route: requests, and
/// how many points carried a session in an exemplar.
fn route_share_sql(recent: &str) -> String {
    format!(
        r#"SELECT concat(regexp_match(properties, '"http\.request\.method":"([A-Z]{{1,10}})"')[1], ' ', regexp_match(properties, '"http\.route":"([^"]{{1,300}})"')[1]) AS route, sum(COALESCE(CAST(regexp_match(properties, '"count":([0-9]{{1,18}})')[1] AS BIGINT), 0)) AS n, sum(CASE WHEN properties LIKE '%"session.id"%' THEN 1 ELSE 0 END) AS sessions FROM raw_events WHERE {recent} AND event = '$request_stats' GROUP BY 1 ORDER BY n DESC"#
    )
}

/// Of the last day's requests, the route that took the most of those with
/// no session on any of them: a monitoring probe when it holds most of the
/// traffic (#861), and for the reader to say. None when every route had a
/// session, or nothing was measured. `partial` when the routes were not all
/// read: `of` is then a minimum.
fn busiest_without_session(read: &SqlRows) -> Option<Value> {
    let rows = &read.rows;
    let total: i64 = rows.iter().filter_map(|r| r["n"].as_i64()).sum();
    rows.iter()
        .filter(|r| r["sessions"].as_i64() == Some(0))
        .filter_map(|r| Some((r["route"].as_str()?, r["n"].as_i64()?)))
        .filter(|(_, n)| *n > 0)
        .max_by_key(|(_, n)| *n)
        .map(|(route, n)| {
            json!({ "route": route, "requests": n, "of": total,
                "share": n as f64 / total as f64, "partial": read.truncated,
                "note": "a monitoring probe has no session: when this is one, point it at /api/health or a HEALTH_ROUTES path (the SDK skips known monitors by user agent)" })
        })
}

/// The project's one checklist (#799), as `setup.status` has it (with
/// what the map covers), and the labels of the required steps that wait
/// for the human: tell your user, with the checklist's `watch_url`.
fn checklist<A: Api + ?Sized>(c: &A, project: &str) -> Result<(Value, Value), String> {
    let (status, v) = c.call("GET", &format!("/api/setup?project={project}"), None)?;
    let setup = (status == 200)
        .then_some(&v)
        .and_then(|v| v["projects"].as_array())
        .and_then(|ps| ps.iter().find(|p| p["id"] == project))
        .cloned()
        .unwrap_or(Value::Null);
    let todo: Vec<Value> = setup["steps"]
        .as_array()
        .map(|steps| {
            steps
                .iter()
                .filter(|s| s["by"] == "human" && s["required"] == true && s["done"] == false)
                .map(|s| s["label"].clone())
                .collect()
        })
        .unwrap_or_default();
    Ok((setup, Value::Array(todo)))
}

/// The name of the linkage check in the verify report (#711).
pub(crate) const LINK_CHECK: &str = "visitor linked to the person";

/// How long the linkage check waits for the server to store and link its
/// test events (they are flushed every ~10 s, the links read every 30 s).
const LINK_WAIT: std::time::Duration = std::time::Duration::from_secs(45);

/// The linkage check (#711): an anonymous page view, then an `$identify`
/// that links its anonymous id, sent with the project key; the page view
/// must then belong to the person in `events`. The test person is marked
/// as the team's own (`$internal`) and sent in `development`, so it
/// counts in no production number. `rules` are the project's host rules,
/// to say when there is no second production host (no landing page).
pub(crate) fn linkage<A: Api + ?Sized>(
    c: &A,
    project: &str,
    rules: &Value,
    wait: std::time::Duration,
) -> Result<Value, String> {
    let fix = "check that the server is up to date; in the app, call openlens.identify(user.id, …) right after account creation and at login";
    let hosts: Vec<&str> = rules
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|r| r["env"] == "production")
                .filter_map(|r| r["host"].as_str())
                .filter(|h| !h.starts_with("*."))
                .collect()
        })
        .unwrap_or_default();
    let hosts_note = if hosts.len() < 2 {
        "the project has one production host: no landing page on another host to link".to_owned()
    } else {
        format!("production hosts linked by the SDK: {}", hosts.join(", "))
    };
    let check = |ok: bool, detail: String| json!({ "check": LINK_CHECK, "ok": ok, "detail": format!("{detail}; {hosts_note}"), "fix": fix });
    let (status, list) = c.call("GET", "/api/projects", None)?;
    let key = (status == 200)
        .then_some(&list)
        .and_then(|l| l["projects"].as_array())
        .and_then(|ps| ps.iter().find(|p| p["id"] == project))
        .and_then(|p| p["key"].as_str())
        .map(str::to_owned);
    let Some(key) = key else {
        return Ok(check(
            false,
            "not run: the project's capture key could not be read with this token".into(),
        ));
    };
    let stamp = chrono::Utc::now();
    let tag = stamp.timestamp_nanos_opt().unwrap_or_default();
    let (anon, person) = (format!("verify-anon-{tag}"), format!("verify-person-{tag}"));
    let at = |ms: i64| (stamp + chrono::Duration::milliseconds(ms)).to_rfc3339();
    let props = json!({ "$environment": "development", "$lib": "openlens-cli", "$verify": true });
    let mut page = props.clone();
    page["$pathname"] = json!("/openlens-verify");
    let mut identify = props;
    identify["$anon_distinct_id"] = json!(anon);
    identify["$internal"] = json!(true);
    let body = json!({
        "key": key,
        "batch": [
            { "event": "$pageview", "distinct_id": anon, "timestamp": at(0), "properties": page },
            { "event": "$identify", "distinct_id": person, "timestamp": at(1), "properties": identify },
        ],
    });
    let (status, v) = c.call("POST", "/capture", Some(Body::Json(body)))?;
    if status != 200 {
        return Ok(check(
            false,
            format!("the test events were refused: {}", api_error(status, &v)),
        ));
    }
    let n = |r: SqlRows| r.rows.first().and_then(|r| r["n"].as_i64()).unwrap_or(0);
    let recent = "timestamp >= now() - INTERVAL '1 hour' AND event = '$pageview'";
    let started = std::time::Instant::now();
    loop {
        let linked = n(c.sql(
            project,
            &format!(
                "SELECT count(*) AS n FROM events WHERE {recent} AND distinct_id = '{person}'"
            ),
        )?);
        if linked > 0 {
            return Ok(check(
                true,
                format!(
                    "an anonymous page view was given to the person once identified ({} s)",
                    started.elapsed().as_secs()
                ),
            ));
        }
        if started.elapsed() >= wait {
            break;
        }
        std::thread::sleep(std::time::Duration::from_secs(3));
    }
    let stored = n(c.sql(
        project,
        &format!("SELECT count(*) AS n FROM raw_events WHERE {recent} AND distinct_id = '{anon}'"),
    )?);
    let why = if stored > 0 {
        "the anonymous page view is stored but still not given to the person"
    } else {
        "the test page view was not stored yet"
    };
    Ok(check(false, format!("{why} after {} s", wait.as_secs())))
}
