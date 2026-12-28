//! The verify checklist (#524, #711), shared by `openlens-cli verify` and
//! the MCP tool `verify`. Moved out of the CLI as is (#780).

use serde_json::{Value, json};

use crate::{Api, Body, api_error};

/// The verify checklist as JSON (shared with the MCP tool).
pub fn verify_report<A: Api + ?Sized>(c: &A, project: &str) -> Result<Value, String> {
    let n = |rows: Vec<Value>| rows.first().and_then(|r| r["n"].as_i64()).unwrap_or(0);
    let recent = "timestamp >= now() - INTERVAL '1 day'";
    let events = n(c.sql(
        project,
        &format!("SELECT count(*) AS n FROM events WHERE {recent}"),
    )?);
    let identified = n(c.sql(
        project,
        &format!("SELECT count(*) AS n FROM events WHERE {recent} AND event = '$identify'"),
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
    if map_status == 200
        && let Some(m) = map["yaml"]
            .as_str()
            .and_then(|y| openlens_featuremap::parse(y).map)
    {
        // Raw events carry `feature` only for data-feature/feature() uses;
        // route entry points are resolved here with the map, like the board does.
        let rows = c.sql(
            project,
            &format!(
                "SELECT feature, path, count(*) AS n FROM events WHERE {recent} \
                 AND (feature IS NOT NULL OR path IS NOT NULL) GROUP BY feature, path"
            ),
        )?;
        let mut counts: std::collections::HashMap<String, i64> = std::collections::HashMap::new();
        for r in &rows {
            let n = r["n"].as_i64().unwrap_or(0);
            let key = r["feature"].as_str().map(str::to_owned).or_else(|| {
                r["path"]
                    .as_str()
                    .and_then(|p| m.feature_for_path(p))
                    .map(str::to_owned)
            });
            if let Some(k) = key {
                *counts.entry(k).or_default() += n;
            }
        }
        for f in &m.features {
            features.push(json!({ "key": f.key, "events_last_day": counts.get(&f.key).copied().unwrap_or(0) }));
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
    let linked = linkage(c, project, &rules, LINK_WAIT)?;
    // A monitor's probe counted as app traffic (#861): reported, not
    // required for `ok`.
    let probe = probe_dominated(&c.sql(project, &route_share_sql(recent))?);
    // What OpenLens sees (#1099, D-241): a measure, required for nothing.
    let seen = capture_coverage(c, project)?;
    let checks = json!([
        { "check": "events arrive", "ok": events > 0, "detail": events, "fix": "add the SDK snippet and load a page" },
        { "check": "users are identified", "ok": identified > 0, "detail": identified, "fix": "call openlens.identify(user.id, { role }) after login" },
        { "check": "roles are sent", "ok": with_role > 0, "detail": with_role, "fix": "pass the user's real role field to identify()" },
        { "check": "release is tagged", "ok": releases > 0, "detail": releases, "fix": "pass release (version or git SHA) to init or data-release" },
        { "check": "feature map pushed", "ok": map_status == 200, "detail": map["version"], "fix": "openlens-cli features push" },
        { "check": "hosts are classified", "ok": classified, "detail": unclassified, "fix": "openlens-cli env rule <host> <production|staging|preview|ignore>" },
        linked,
        { "check": "route stats are app traffic", "ok": probe.is_none(), "detail": probe,
          "fix": "looks like a monitoring probe: point it at /api/health or a HEALTH_ROUTES path (the SDK skips known monitors by user agent)" },
    ]);
    let ok = checks
        .as_array()
        .is_some_and(|a| a.iter().take(3).all(|c| c["ok"] == true))
        && map_status == 200;
    // The release layers (#524): reported, not required for `ok`.
    let layers = crate::agent_kit::release_layers(c, project)?;
    let (setup, human_todo) = checklist(c, project)?;
    Ok(json!({ "ok": ok, "checks": checks, "features": features,
        "release_layers": layers,
        "setup": setup,
        "human_todo": human_todo,
        "robots_last_day": bots,
        "capture_coverage": seen,
        "note": "features with 0 events have not been exercised yet; click through them once to confirm they fire" }))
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

/// Requests a day's route stats need before one route's share is read as
/// a probe: below that, a quiet app's few real requests say nothing.
const PROBE_MIN_REQUESTS: i64 = 100;

/// The route stats of the last day per method and route: requests, and
/// how many points carried a session in an exemplar.
fn route_share_sql(recent: &str) -> String {
    format!(
        r#"SELECT concat(regexp_match(properties, '"http\.request\.method":"([A-Z]{{1,10}})"')[1], ' ', regexp_match(properties, '"http\.route":"([^"]{{1,300}})"')[1]) AS route, sum(COALESCE(CAST(regexp_match(properties, '"count":([0-9]{{1,18}})')[1] AS BIGINT), 0)) AS n, sum(CASE WHEN properties LIKE '%"session.id"%' THEN 1 ELSE 0 END) AS sessions FROM raw_events WHERE {recent} AND event = '$request_stats' GROUP BY 1"#
    )
}

/// The route that holds more than half of a day's requests (at least
/// [`PROBE_MIN_REQUESTS`]) with no session on any of them: most likely a
/// monitoring probe, not people (#861). `{route, share}` when found.
fn probe_dominated(rows: &[Value]) -> Option<Value> {
    let total: i64 = rows.iter().filter_map(|r| r["n"].as_i64()).sum();
    if total < PROBE_MIN_REQUESTS {
        return None;
    }
    rows.iter()
        .filter(|r| r["sessions"].as_i64() == Some(0))
        .filter_map(|r| Some((r["route"].as_str()?, r["n"].as_i64()?)))
        .find(|(_, n)| n * 2 > total)
        .map(|(route, n)| json!({ "route": route, "share": (n * 100 / total) }))
}

/// The project's one checklist (#799), as `setup.status` has it (with the
/// map's health score), and the labels of the required steps that wait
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
    let n = |rows: Vec<Value>| rows.first().and_then(|r| r["n"].as_i64()).unwrap_or(0);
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
