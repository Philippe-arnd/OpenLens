//! Integration tests for `openlens-event`.

// Test helpers may unwrap: a failure here is a test failure (clippy.toml
// already allows it inside #[test] functions; this extends it to helpers).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use chrono::{Duration, TimeZone, Utc};
use openlens_event::{CaptureBatch, EventError, RawEvent, limits, normalize_batch};
use serde_json::json;

fn raw(event: &str, props: serde_json::Value) -> RawEvent {
    RawEvent {
        event: event.into(),
        distinct_id: Some("u1".into()),
        properties: props.as_object().cloned(),
        ..Default::default()
    }
}

#[test]
fn promoted_dimensions_leave_the_properties_blob() {
    let now = Utc::now();
    let batch = CaptureBatch {
        batch: vec![raw(
            "$pageview",
            json!({"$role": "owner", "$feature": "export", "$pathname": "/a", "kept": 1}),
        )],
        ..Default::default()
    };
    let out = normalize_batch("p", batch, now).unwrap();
    let ev = &out.events[0];
    assert_eq!(ev.role.as_deref(), Some("owner"));
    assert_eq!(ev.feature.as_deref(), Some("export"));
    assert!(!ev.properties.contains("$role"));
    assert!(ev.properties.contains("kept"));
}

#[test]
fn one_bad_event_does_not_drop_the_batch() {
    let mut bad = raw("x", json!({}));
    bad.distinct_id = None;
    let batch = CaptureBatch {
        batch: vec![raw("ok", json!({})), bad, raw("", json!({}))],
        ..Default::default()
    };
    let out = normalize_batch("p", batch, Utc::now()).unwrap();
    assert_eq!(out.events.len(), 1);
    assert_eq!(out.rejected.len(), 2);
    assert!(
        out.rejected
            .iter()
            .any(|(_, e)| *e == EventError::MissingDistinctId)
    );
}

#[test]
fn client_clock_skew_is_corrected_by_sent_at() {
    let received = Utc.with_ymd_and_hms(2026, 11, 21, 12, 0, 0).unwrap();
    // The client clock runs 2 hours behind: it sent "10:00" at real 12:00.
    let mut ev = raw("x", json!({}));
    ev.timestamp = Some("2026-11-21T09:59:00Z".into());
    let batch = CaptureBatch {
        sent_at: Some("2026-11-21T10:00:00Z".into()),
        batch: vec![ev],
        ..Default::default()
    };
    let out = normalize_batch("p", batch, received).unwrap();
    let ts = out.events[0].timestamp;
    assert!(ts < received && ts > received - Duration::minutes(5));
}

#[test]
fn far_future_timestamps_fall_back_to_receive_time() {
    let received = Utc::now();
    let mut ev = raw("x", json!({}));
    ev.timestamp = Some("2099-01-01T00:00:00Z".into());
    let out = normalize_batch(
        "p",
        CaptureBatch {
            batch: vec![ev],
            ..Default::default()
        },
        received,
    )
    .unwrap();
    assert_eq!(out.events[0].timestamp, received);
}

#[test]
fn oversized_and_deep_input_is_rejected_not_accepted() {
    let mut nested = json!(1);
    for _ in 0..(limits::MAX_DEPTH + 5) {
        nested = json!([nested]);
    }
    let batch = CaptureBatch {
        batch: vec![
            raw("x", json!({ "deep": nested })),
            raw(&"e".repeat(limits::MAX_EVENT_NAME + 1), json!({})),
            raw(
                "x",
                json!({ "big": "b".repeat(limits::MAX_PROPERTIES_BYTES) }),
            ),
        ],
        ..Default::default()
    };
    let out = normalize_batch("p", batch, Utc::now()).unwrap();
    assert!(out.events.is_empty());
    assert_eq!(out.rejected.len(), 3);

    let too_many = CaptureBatch {
        batch: vec![raw("x", json!({})); limits::MAX_BATCH_EVENTS + 1],
        ..Default::default()
    };
    assert!(normalize_batch("p", too_many, Utc::now()).is_err());
}

#[test]
fn hostile_bodies_never_panic() {
    for body in openlens_testkit::hostile_capture_bodies() {
        if let Ok(batch) = serde_json::from_slice::<CaptureBatch>(&body)
            && let Ok(out) = normalize_batch("p", batch, Utc::now())
        {
            // What the writer then reads from each stored event (#449, #482).
            for e in &out.events {
                let _ = openlens_event::facts(&e.event, &e.properties);
            }
        }
    }
}

#[test]
fn environment_defaults_to_production_and_aliases_fold() {
    let batch = CaptureBatch {
        batch: vec![
            raw("x", json!({})),
            raw("x", json!({"$environment": "PROD"})),
            raw("x", json!({"$environment": "local", "$release": "v1.2.0"})),
            raw("x", json!({"$environment": "qa-eu"})),
        ],
        ..Default::default()
    };
    let out = normalize_batch("p", batch, Utc::now()).unwrap();
    let envs: Vec<_> = out.events.iter().map(|e| e.environment.as_str()).collect();
    assert_eq!(envs, ["production", "production", "development", "qa-eu"]);
    assert_eq!(out.events[2].release.as_deref(), Some("v1.2.0"));
    assert!(!out.events[2].properties.contains("$release"));
}

#[test]
fn stored_urls_drop_query_and_fragment_but_keep_campaign_tags() {
    let now = Utc::now();
    let url = "https://app.test/reset?token=SECRET123&utm_source=news&email=jean%40exemple.fr&gclid=g1#frag";
    let batch = CaptureBatch {
        batch: vec![raw("$pageview", json!({ "$current_url": url }))],
        ..Default::default()
    };
    let out = normalize_batch("p", batch, now).unwrap();
    let stored = out.events[0].url.clone().unwrap();
    assert!(stored.starts_with("https://app.test/reset"));
    for secret in ["SECRET123", "jean", "frag"] {
        assert!(!stored.contains(secret), "{stored}");
    }
    assert!(stored.contains("utm_source=news") && stored.contains("gclid=g1"));
    assert!(!out.events[0].properties.contains("SECRET123"));
}

/// What stands before the host is not of the page: its environment is the
/// host's.
#[test]
fn an_address_starts_at_its_host() {
    // Written apart: some tools take it for the address of a person.
    let named = |rest: &str| format!("https://bob:s3cret{}{rest}", '\x40');
    for (sent, stored) in [
        (
            named("app.test:8080/a?ref=x"),
            "https://app.test:8080/a?ref=x",
        ),
        (named("app.test"), "https://app.test"),
        (named("app.test/a").replace("https:", ""), "//app.test/a"),
        ("//app.test/\x40bob".to_owned(), "//app.test/\x40bob"),
        (
            "https://app.test/\x40bob".to_owned(),
            "https://app.test/\x40bob",
        ),
        (
            "https://app.test?ref=\x40bob".to_owned(),
            "https://app.test?ref=\x40bob",
        ),
    ] {
        assert_eq!(openlens_event::clean_url(&sent), stored);
    }
    let batch = CaptureBatch {
        batch: vec![raw(
            "$click",
            json!({ "$current_url": named("app.test/a"), "$href": named("app.test/b?c") }),
        )],
        ..Default::default()
    };
    let out = normalize_batch("p", batch, Utc::now()).unwrap();
    let e = &out.events[0];
    let host = e.url.as_deref().and_then(openlens_event::host_of);
    assert_eq!(host.as_deref(), Some("app.test"));
    assert!(e.properties.contains("https://app.test/b\""));
    assert!(!e.properties.contains("s3cret"));
}

/// An advert led to the page, and nothing says which click.
#[test]
fn an_address_can_say_that_there_was_a_click_id_and_not_which() {
    for (stored, noted) in [
        (
            "https://a.test/p?utm_source=ads&GCLID=Cj0K=x&ref=b",
            "https://a.test/p?utm_source=ads&gclid=1&ref=b",
        ),
        ("https://a.test/p?gclid=", "https://a.test/p?gclid=1"),
        ("https://a.test/p?ref=gclid", "https://a.test/p?ref=gclid"),
        ("https://a.test/gclid=Cj0K", "https://a.test/gclid=Cj0K"),
    ] {
        assert_eq!(openlens_event::without_click_id(stored), noted);
    }
}

/// Any client's path loses its query string and fragment too, and what is
/// not stored does not count in the length.
#[test]
fn a_path_or_an_address_is_cut_before_it_is_measured() {
    let long = "a".repeat(limits::MAX_DIMENSION + 1);
    let batch = CaptureBatch {
        batch: vec![
            raw(
                "$pageview",
                json!({ "$pathname": "/reset?token=SECRET123" }),
            ),
            raw("$pageview", json!({ "$pathname": "/reset#SECRET123" })),
            raw("$pageview", json!({ "$pathname": "?token=SECRET123" })),
            raw(
                "$pageview",
                json!({
                    "$pathname": format!("/list?q={long}"),
                    "$current_url": format!("https://app.test/list?q={long}&utm_source=news"),
                }),
            ),
            raw(
                "$request_failed",
                json!({ "$path": "/api/me?token=SECRET123" }),
            ),
            raw("$pageview", json!({ "$pathname": format!("/{long}") })),
        ],
        ..Default::default()
    };
    let out = normalize_batch("p", batch, Utc::now()).unwrap();
    assert_eq!(out.rejected.len(), 1, "a path that is too long by itself");
    let stored = serde_json::to_string(&out.events).unwrap();
    assert!(!stored.contains("SECRET123"), "{stored}");
    let paths: Vec<Option<&str>> = out.events.iter().map(|e| e.path.as_deref()).collect();
    assert_eq!(
        paths,
        [Some("/reset"), Some("/reset"), None, Some("/list"), None]
    );
    assert_eq!(
        out.events[3].url.as_deref(),
        Some("https://app.test/list?utm_source=news")
    );
    assert!(out.events[4].properties.contains("/api/me"));
}

/// The server reads the environment the browser SDK would detect (D-034),
/// so the two must agree, pattern by pattern, with `sdk/js/src/env.ts`.
#[test]
fn hostname_patterns_agree_with_the_browser_sdk() {
    use openlens_event::{detected_environment, sdk_guess};
    for (host, env) in [
        ("localhost", Some("development")),
        ("127.0.0.1", Some("development")),
        ("app.local", Some("development")),
        ("shop.test", Some("development")),
        ("staging.app.com", Some("staging")),
        ("app-stg.example.org", Some("staging")),
        ("pr-42.app.com", Some("preview")),
        ("app-pr-7.example.org", Some("preview")),
        ("x.vercel.app", Some("preview")),
        ("review.app.com", Some("preview")),
        // Look-alikes the SDK does not match.
        ("prestaging.app.com", None),
        ("pr-x.app.com", None),
        ("pr-12abc.app.com", None),
        ("kanban-test.example.net", None),
        ("app.com", None),
    ] {
        assert_eq!(detected_environment(host), env, "{host}");
    }
    assert_eq!(sdk_guess("kanban-test.example.net"), "production");
}

#[test]
fn the_host_of_a_page_has_no_port_path_or_case() {
    use openlens_event::host_of;
    assert_eq!(
        host_of("https://App.Example.com:8443/a/b?x=1").as_deref(),
        Some("app.example.com")
    );
    assert_eq!(host_of("http://[::1]:3000/").as_deref(), Some("[::1]"));
    assert_eq!(host_of("/relative/path"), None);
    assert_eq!(host_of("https:///nohost"), None);
}

/// The typed facts of a `$vital` (#449) keep a value only where the
/// pattern the engine used on the text would have found it, so old files
/// (read through the pattern) and new ones agree; hostile text is bounded.
#[test]
fn vital_facts_keep_what_the_patterns_found_and_nothing_else() {
    use openlens_event::vital;
    let props = |extra: &str| format!(r#"{{"$name":"INP","$value":250{extra}}}"#);
    let v = vital("$vital", &props(r#","$input":"pointer","$processing":80"#)).unwrap();
    assert_eq!(v.value, Some(250.0));
    assert_eq!(
        v.kind.as_deref(),
        Some("pointer"),
        "$input when no $el_type"
    );
    assert_eq!(v.parts.iter().flatten().count(), 1);

    let at = |n: usize| "a".repeat(n);
    let el = |s: &str| {
        vital("$vital", &props(&format!(r#","$el":{}"#, json!(s))))
            .unwrap()
            .el
    };
    assert_eq!(el(&at(120)).map(|e| e.len()), Some(120));
    for bad in [
        at(121),
        "a\"b".into(),
        "a\\b".into(),
        "a\nb".into(),
        String::new(),
    ] {
        assert_eq!(el(&bad), None, "{bad:?}");
    }
    // Non-ASCII counts in characters, as the pattern does.
    assert!(el(&"é".repeat(120)).is_some());

    let one = |extra: &str| vital("$vital", &props(extra)).unwrap();
    assert_eq!(one(r#","$device":"watch""#).device, None);
    assert_eq!(one(r#","$el_type":"Image""#).kind, None);
    let text_value = vital("$vital", r#"{"$name":"INP","$value":"250"}"#).unwrap();
    assert_eq!(text_value.value, None);

    // No valid name, not a vital, not an object, too large: no facts.
    let huge = props(&format!(r#","$x":"{}""#, at(limits::MAX_PROPERTIES_BYTES)));
    for (event, text) in [
        ("$vital", r#"{"$name":"lcp","$value":1}"#.to_owned()),
        ("$pageview", props("")),
        ("$vital", "[1,2]".into()),
        ("$vital", "{".into()),
        ("$vital", huge),
    ] {
        let head: String = text.chars().take(40).collect();
        assert!(vital(event, &text).is_none(), "{event} {head}");
    }
}

/// The error, acquisition and friction facts (#482) are what the engine's
/// old expressions returned from the text, escapes included, and nothing
/// where they found nothing; hostile text is bounded.
#[test]
fn error_acquisition_and_friction_facts_are_what_the_patterns_returned() {
    use openlens_event::{Facts, facts};
    let stored = |v: serde_json::Value| v.to_string();

    // `((?:[^"\\]|\\.)*)` returns the string as spelled; `([^"]*)` stops
    // at the first quote, the one of an escaped `\"`.
    let e = facts(
        "$error",
        &stored(json!({
            "$message": "bad \"x\"\nline",
            "$source": "https://a.test/a\"b.js",
            "$stack": "at f (a.js:1:2)\n",
        })),
    );
    assert_eq!(e.message.as_deref(), Some(r#"bad \"x\"\nline"#));
    assert_eq!(e.source.as_deref(), Some(r"https://a.test/a\"));
    assert_eq!(e.stack.as_deref(), Some(r"at f (a.js:1:2)\n"));
    let e = facts("$error", &stored(json!({"$message": 5, "$source": ""})));
    assert_eq!((e.message, e.source.as_deref()), (None, Some("")));

    // `([^"]{1,200})`: up to the first quote, 1 to 200 characters.
    let a = |props: serde_json::Value| facts("$pageview", &stored(props)).acquisition;
    assert_eq!(
        a(json!({"$channel": "search", "$utm_campaign": "a\"b", "$ref_host": "é".repeat(200)}))
            .map(|v| v.map(|s| s.chars().count())),
        [Some(6), None, Some(2), Some(200)]
    );
    for bad in [String::new(), "x".repeat(201)] {
        assert_eq!(a(json!({ "$utm_source": bad }))[1], None, "{bad:?}");
    }
    // A leading quote leaves its backslash, as the pattern did.
    assert_eq!(a(json!({"$utm_source": "\"x"}))[1].as_deref(), Some("\\"));
    assert_eq!(a(json!({"$channel": ["search"]}))[0], None);

    // `LIKE '%"$rage":true%'`, on clicks only.
    let rage = |event: &str, props: &str| facts(event, props).rage;
    assert_eq!(rage("$click", r#"{"$rage":true}"#), Some(true));
    for no in [r#"{"$rage":"true"}"#, r#"{"$rage":false}"#, "{}"] {
        assert_eq!(rage("$click", no), Some(false), "{no}");
    }
    assert_eq!(rage("$pageview", r#"{"$rage":true}"#), None);

    // `$rating` even without a valid `$name`; only on `$vital`.
    let v = facts("$vital", r#"{"$name":"lcp","$rating":"poor"}"#);
    assert_eq!((v.vital, v.rating.as_deref()), (None, Some("poor")));
    assert_eq!(facts("$vital", r#"{"$rating":"POOR"}"#).rating, None);

    // Another event, not an object, too large: nothing.
    let huge = stored(json!({"$message": "a".repeat(limits::MAX_PROPERTIES_BYTES)}));
    for (event, text) in [
        ("$custom", stored(json!({"$message": "m", "$channel": "x"}))),
        ("$error", "[1]".to_owned()),
        ("$error", "{".to_owned()),
        ("$error", huge),
    ] {
        let head: String = text.chars().take(40).collect();
        assert_eq!(facts(event, &text), Facts::default(), "{event} {head}");
    }
}

/// A feedback's text is cleaned and cut to 1,000 characters, its rating
/// kept only from 1 to 5, and its feature kept as a property, not the
/// `feature` column (a feedback is no use of the feature, #718); one with
/// neither text nor rating is refused.
#[test]
fn feedback_text_is_cleaned_and_cut() {
    let long = format!(
        "  Too\nslow\u{7}{}",
        "é".repeat(2 * openlens_event::feedback::MAX_CHARS)
    );
    let batch = CaptureBatch {
        batch: vec![
            raw(
                "$feedback",
                json!({"text": long, "feature": "export", "rating": 9}),
            ),
            raw("$feedback", json!({"$text": "  \u{1}  ", "$rating": "4"})),
            raw("$feedback", json!({"$text": " \n "})),
        ],
        ..Default::default()
    };
    let out = normalize_batch("p", batch, Utc::now()).unwrap();
    assert_eq!(out.events.len(), 2);
    assert!(
        out.rejected
            .iter()
            .any(|(i, e)| *i == 2 && *e == EventError::EmptyFeedback)
    );
    let props: serde_json::Value = serde_json::from_str(&out.events[0].properties).unwrap();
    let text = props["$text"].as_str().unwrap();
    assert!(text.chars().count() <= openlens_event::feedback::MAX_CHARS);
    assert!(text.chars().count() < long.chars().count());
    assert!(text.starts_with("Too slow") && !text.chars().any(char::is_control));
    assert_eq!(props["$about"], "export");
    assert!(props.get("$rating").is_none() && props.get("text").is_none());
    assert!(out.events[0].feature.is_none());
    let rated: serde_json::Value = serde_json::from_str(&out.events[1].properties).unwrap();
    assert_eq!(rated["$rating"], 4);
    assert!(rated.get("$text").is_none());
}

/// #707 (D-111): a signup date is kept only when it can be one: not in
/// the future, not a placeholder before 1990, not unreadable.
#[test]
fn a_signup_date_is_ignored_when_it_cannot_be_one() {
    let now = Utc::now();
    let year_ago = (now - Duration::days(365)).to_rfc3339();
    let kept = openlens_event::signup_of(&json!({ "$created_at": year_ago }).to_string(), now);
    assert!(kept.is_some_and(|t| t < now));
    for bad in [
        (now + Duration::days(2)).to_rfc3339(),
        "1970-01-01T00:00:00Z".to_owned(),
        "yesterday".to_owned(),
        "9".repeat(100),
    ] {
        let props = json!({ "$created_at": bad }).to_string();
        assert!(openlens_event::signup_of(&props, now).is_none(), "{bad}");
    }
    assert!(openlens_event::signup_of(r#"{"$created_at":12}"#, now).is_none());
}

/// The mood check's answer keeps its level and names its feature as a
/// property, never the `feature` column; one without a level is refused
/// (#1083, D-177).
#[test]
fn a_mood_answer_is_no_use_of_its_feature() {
    let batch = CaptureBatch {
        batch: vec![
            raw("$mood", json!({"$level": 2, "$feature": "editor"})),
            raw("$mood", json!({"$text": "no level"})),
            raw("$mood_shown", json!({"$feature": "editor", "$level": 3})),
        ],
        ..Default::default()
    };
    let out = normalize_batch("p", batch, Utc::now()).unwrap();
    assert_eq!(out.events.len(), 2);
    assert!(
        out.rejected
            .iter()
            .any(|(i, e)| *i == 1 && *e == EventError::NoMoodLevel)
    );
    assert!(out.events.iter().all(|e| e.feature.is_none()));
    let answer: serde_json::Value = serde_json::from_str(&out.events[0].properties).unwrap();
    assert_eq!(answer["$level"], 2);
    assert_eq!(answer["$about"], "editor");
    let shown: serde_json::Value = serde_json::from_str(&out.events[1].properties).unwrap();
    assert!(shown.get("$level").is_none(), "{shown}");
    assert_eq!(shown["$about"], "editor");
}

/// What someone heard is built by `feedback.record` only (#1130): capture
/// refuses the name, and the builder cleans the text, checks the source,
/// feature and rating, and names no one when no person is known.
#[test]
fn a_recorded_feedback_is_built_by_openlens_and_refused_from_capture() {
    use openlens_event::feedback::{Heard, NO_PERSON, recorded};
    let batch = CaptureBatch {
        batch: vec![raw(
            "$feedback_recorded",
            json!({"$text": "Forged", "$source": "email"}),
        )],
        ..Default::default()
    };
    let out = normalize_batch("p", batch, Utc::now()).unwrap();
    assert!(out.events.is_empty());
    assert!(
        out.rejected
            .iter()
            .any(|(_, e)| *e == EventError::Reserved("$feedback_recorded"))
    );

    let heard = Heard {
        project: "p",
        text: " Export\ttimes out ",
        source: "email",
        about: Some("export"),
        rating: Some(2),
        distinct_id: None,
    };
    let e = recorded(&heard, Utc::now()).unwrap();
    assert_eq!(
        (
            e.event.as_str(),
            e.distinct_id.as_str(),
            e.environment.as_str()
        ),
        ("$feedback_recorded", NO_PERSON, "production")
    );
    let props: serde_json::Value = serde_json::from_str(&e.properties).unwrap();
    assert_eq!(props["$text"], "Export times out");
    assert_eq!(props["$source"], "email");
    assert_eq!(props["$about"], "export");
    assert_eq!(props["$rating"], 2);
    let named = recorded(
        &Heard {
            distinct_id: Some(" ana "),
            ..heard
        },
        Utc::now(),
    )
    .unwrap();
    assert_eq!(named.distinct_id, "ana");
    for bad in [
        Heard {
            text: " \n ",
            ..heard
        },
        Heard {
            source: "chat",
            ..heard
        },
        Heard {
            rating: Some(6),
            ..heard
        },
        Heard {
            about: Some("not a key"),
            ..heard
        },
    ] {
        assert!(recorded(&bad, Utc::now()).is_err(), "{bad:?}");
    }
}

/// The stored properties of one `$error`.
fn stored_error(props: serde_json::Value) -> serde_json::Value {
    let batch = CaptureBatch {
        batch: vec![raw("$error", props)],
        ..Default::default()
    };
    let out = normalize_batch("p", batch, Utc::now()).unwrap();
    serde_json::from_str(&out.events[0].properties).unwrap()
}

/// A secret quoted by an error is never stored (#1161, D-189), and the
/// words around it stay. The tokens are put together here so that no
/// scanner takes this file for a leak.
#[test]
fn secrets_in_an_error_are_masked() {
    let body = "a1B2c3D4e5F6g7H8i9J0k1L2";
    let jwt = format!("eyJ{body}.eyJ{body}.{body}");
    let pem = |label: &str| format!("-----{label} RSA PRIVATE KEY-----");
    let cases: [(&str, String, &str); 19] = [
        ("401 for Bearer ", body.into(), " on /me"),
        ("sent Basic ", "YTpi".into(), ""),
        ("bad session ", jwt, "."),
        ("push refused: ", format!("ghp_{body}"), " expired"),
        ("charge: ", format!("sk_live_{body}"), ""),
        ("role ", format!("AKIA{}", "ABCDEFGH12345678"), " denied"),
        (
            "cannot reach postgres://app:",
            "p@ss:w0rd".into(),
            "@db:5432/app",
        ),
        ("cannot load //app:", "p@ss:w0rd".into(), "@db.test/app"),
        (
            "{\"url\":\"https:\\/\\/app:",
            "w0rd".into(),
            "@db.test\\/app\"}",
        ),
        ("login password=", "hunter2".into(), "&next=/home"),
        ("DB_PASSWORD: ", "Hunter2!".into(), ", retrying"),
        ("body {\"apiKey\":\"", "secretvalue".into(), "\",\"n\":1}"),
        (
            "body {\\\"client_secret\\\":\\\"",
            "x y z 1".into(),
            "\\\"}",
        ),
        ("X-Api-Key: ", "99ab-cd".into(), "\nHost: a"),
        ("Authorization: Token ", "abc123".into(), "\nHost: a"),
        ("card ", format!("4242{}", " 4242".repeat(3)), " declined"),
        (
            "key:\n",
            format!("{}\nMIIE\n{}", pem("BEGIN"), pem("END")),
            "\ndone",
        ),
        // Cut before its end by the SDK's length limit.
        ("private_key=", format!("{}\nMIIE", pem("BEGIN")), ""),
        ("sent Bearer ", format!("{}\nMIIE", pem("BEGIN")), ""),
    ];
    for (before, secret, after) in cases {
        let text = format!("{before}{secret}{after}");
        let props = stored_error(json!({
            "$message": text,
            "$stack": text,
            "context": { "calls": [text] },
        }));
        let expected = format!("{before}{}{after}", openlens_event::secrets::MASK);
        for got in [
            &props["$message"],
            &props["$stack"],
            &props["context"]["calls"][0],
        ] {
            assert_eq!(got, &expected);
        }
        // An export imported again is stored as it was.
        assert_eq!(openlens_event::secrets::mask(&expected), expected);
    }
    let named = stored_error(json!({"$message": "x", "ctx": {"db_password": "plain", "port": 1}}));
    assert_eq!(named["ctx"]["db_password"], openlens_event::secrets::MASK);
    assert_eq!(named["ctx"]["port"], 1);
}

/// The addresses an error quotes are stored like the page's own, without
/// what follows `?` or `#`. The position in a frame stays, and so does the
/// sentence around them.
#[test]
fn the_addresses_of_an_error_lose_their_query() {
    let cases = [
        (
            "https://a.example/n?id=marie:9:121",
            "https://a.example/n:9:121",
        ),
        (
            "Error: boom\n    at f (http://a.example/n?q=(x)&id=marie:9:121)\n    at HTTPS://a.example/v.js?v=3:1:200",
            "Error: boom\n    at f (http://a.example/n:9:121)\n    at HTTPS://a.example/v.js:1:200",
        ),
        (
            "f@https://a.example:8443/v.js?v=2:3:10",
            "f@https://a.example:8443/v.js:3:10",
        ),
        (
            "eval at g (http://a.example/n?id=marie:9:12), <anonymous>:1:1",
            "eval at g (http://a.example/n:9:12), <anonymous>:1:1",
        ),
        (
            "{\"u\":\"https://a.example/b?x=1#f\",\"n\":2}",
            "{\"u\":\"https://a.example/b\",\"n\":2}",
        ),
        (
            "GET https://a.example/u?mail=x: 500, why?",
            "GET https://a.example/u: 500, why?",
        ),
        (
            "(see http://a.example/#marie). né ?",
            "(see http://a.example/). né ?",
        ),
        ("https://a.example/n?id=é", "https://a.example/n"),
        (
            "wss://a.example/live?id=marie: closed",
            "wss://a.example/live: closed",
        ),
        (
            "at setup (webpack:///./src/App.vue?3f2e:12:5)",
            "at setup (webpack:///./src/App.vue:12:5)",
        ),
        (
            "GET /api/users?mail=marie&n=1 failed, see (../b?c[]=d#e).",
            "GET /api/users failed, see (../b).",
        ),
        ("/reset#code=marie:3:4", "/reset:3:4"),
        // Too many digits for a column.
        ("https://a.example/n?at=1:0612345678", "https://a.example/n"),
    ];
    for (sent, kept) in cases {
        let props = stored_error(json!({"$message": sent, "$source": sent, "$stack": sent}));
        for key in ["$message", "$source", "$stack"] {
            assert_eq!(props[key], kept);
        }
        // An export imported again is stored as it was, and not copied.
        assert!(matches!(
            openlens_event::address::without_queries(kept),
            std::borrow::Cow::Borrowed(_)
        ));
    }
    // A sentence, a condition and the name of a method are no address.
    for text in [
        "and/or? yes",
        "a/b?c==d:e",
        "a/b?c=>d",
        "app/user.rb#name= failed",
        "why?x=1",
        "1://a?b",
    ] {
        assert_eq!(openlens_event::address::without_queries(text), text);
    }
    for cut in [
        "?",
        "/?a=",
        "é/?é=é",
        "http://",
        "https://?",
        "http://?:1",
        "://?",
        "http://a?)",
        "http://a?:",
    ] {
        let _ = openlens_event::address::without_queries(cut);
    }
}

/// Browser SDKs before 0.19.1 send the target of a link as the page writes
/// it.
#[test]
fn a_clicked_link_says_which_page_it_leads_to_and_nothing_else() {
    for (sent, kept) in [
        ("https://a.example/b?x=1#c", Some("https://a.example/b")),
        ("/reset#token-abc", Some("/reset")),
        ("/at/10:30", Some("/at/10:30")),
        ("mailto:someone.private", None),
        ("tel:0612345678", None),
        ("#top", None),
    ] {
        let batch = CaptureBatch {
            batch: vec![raw("$click", json!({"$tag": "a", "$href": sent}))],
            ..Default::default()
        };
        let out = normalize_batch("p", batch, Utc::now()).unwrap();
        let props: serde_json::Value = serde_json::from_str(&out.events[0].properties).unwrap();
        assert_eq!(props.get("$href").and_then(|v| v.as_str()), kept, "{sent}");
    }
}

/// Under a name of a secret, a value that is no text is masked too; what
/// holds nothing stays, since it explains the error.
#[test]
fn a_named_secret_is_masked_whatever_its_type() {
    let mask = openlens_event::secrets::MASK;
    let props = stored_error(json!({
        "password": 12_345_678,
        "headers": {"authorization": ["abc123"], "x-api-key": {"v": "abc123"}},
        "token": null, "secret": "", "db_password": false, "credentials": [], "retries": 3,
    }));
    assert_eq!(
        props,
        json!({
            "password": mask,
            "headers": {"authorization": mask, "x-api-key": mask},
            "token": null, "secret": "", "db_password": false, "credentials": [], "retries": 3,
        })
    );
}

/// A quoted value ends at the quote that closes it, not at one it holds,
/// however many times the text around it was escaped.
#[test]
fn a_quote_inside_a_secret_does_not_end_it() {
    let mask = |t: &str| openlens_event::secrets::mask(t).into_owned();
    for value in ["ab\"cd-secret", "ab\\", "ab\\\"cd", "\"", "ab\\\\\"cd\\"] {
        let mut text = json!({"password": value, "n": 1}).to_string();
        let mut expected = json!({"password": "[masked]", "n": 1}).to_string();
        for _ in 0..3 {
            // The backslashes that end a value stay: they say nothing.
            let got = mask(&text).replace('\\', "");
            assert_eq!(got, expected.replace('\\', ""), "{text}");
            text = json!({ "body": text }).to_string();
            expected = json!({ "body": expected }).to_string();
        }
    }
    assert_eq!(
        mask("password='it\\'s me', n=1"),
        "password='[masked]', n=1"
    );
    // Cut inside the value: the quote that ends the text around it stays.
    assert_eq!(
        mask(r#"{"body":"{\"token\":\"Ab1","n":1}"#),
        r#"{"body":"{\"token\":\"[masked]","n":1}"#
    );
}

/// Masking reads a long text about once, whatever it holds: a value ends
/// where a PEM block starts, and what comes before the block is masked.
#[test]
fn masking_takes_a_time_that_follows_the_length() {
    let before = "token:-----BEGIN:token:Ab1-----BEGIN:";
    let after = "token:-----BEGIN:token:[masked]-----BEGIN:";
    let n = 12_000;
    let started = std::time::Instant::now();
    let masked = openlens_event::secrets::mask(&before.repeat(n)).into_owned();
    let took = started.elapsed();
    assert!(masked == after.repeat(n), "{}", &masked[..200]);
    assert!(took.as_secs() < 5, "{took:?}");
    // Each value opens where the one before it still looks for its end.
    for part in ["pwd=\"a\\\"", "pwd=\\\"a\\\\\\\"", "token:\"a\\\\\\\""] {
        let started = std::time::Instant::now();
        let masked = openlens_event::secrets::mask(&part.repeat(40_000)).into_owned();
        let took = started.elapsed();
        assert!(masked.contains("[masked]"), "{part}");
        assert!(took.as_secs() < 5, "{part}: {took:?}");
    }
    let quoted = openlens_event::secrets::mask("pwd=\"Ab1-----BEGIN\"");
    assert_eq!(quoted, "pwd=\"[masked]-----BEGIN\"");
}

/// What helps to read, group and resolve an error stays as sent, and other
/// events are not touched (#1161).
#[test]
fn ordinary_error_text_is_not_masked() {
    for text in [
        "TypeError: Cannot read properties of undefined (reading 'token')",
        "Unexpected token: 'else' at line 3",
        "SyntaxError: Unexpected token: }",
        "Invalid token: expected 3 parts",
        "password: undefined",
        "if (token === null)",
        "basic authentication is off, bearer credentials missing",
        "used input_tokens=1234 of max_tokens: 4096",
        "at getToken (https://app.test/assets/token.js:12:4567)\n    at token:12:5",
        "f@https://app.test:8443/a.js:3:10",
        "user 4f9c2d1e-8b7a-4c6d-9e0f-1a2b3c4d5e6f at 1798476444123",
        "-----BEGIN PUBLIC KEY----- é\u{1F600}",
        "-----BEGIN",
        "Bearer ",
        "Bearer JWT expected",
        "WWW-Authenticate: Bearer realm=\"api\"",
        "token:",
    ] {
        let props = stored_error(json!({"$message": text, "$stack": text}));
        assert_eq!(props["$message"], text);
        assert_eq!(props["$stack"], text);
    }
    // Sixteen digits that are no card: the check digit is wrong.
    let order = format!("order 4242{} 4241 not found", " 4242".repeat(2));
    assert_eq!(openlens_event::secrets::mask(&order), order);
    // A frame whose address carries a token keeps its position.
    let frame = openlens_event::secrets::mask("at f (https://a.test/b.js?token=a1b2c3d4:12:345)");
    assert!(
        frame.ends_with(":12:345)") && !frame.contains("a1b2c3d4"),
        "{frame}"
    );

    let batch = CaptureBatch {
        batch: vec![raw("signup", json!({"note": "password=hunter2"}))],
        ..Default::default()
    };
    let out = normalize_batch("p", batch, Utc::now()).unwrap();
    assert!(out.events[0].properties.contains("hunter2"));
}

/// #1103: whatever the app sends with an invitation, the invitee's address
/// is not stored: not as a property, not nested, not in the page's path or
/// address, not as the invitation's id. The id that links the two events
/// and the account stay.
#[test]
fn an_invitation_never_keeps_the_invitees_address() {
    let who = format!("bob{}corp.example", '@');
    let encoded = "bob%40corp.example";
    let batch = CaptureBatch {
        batch: vec![
            raw(
                "invite_sent",
                json!({
                    "invite_id": "inv_42", "$account": "acme", "$feature": "team",
                    "email": who, "to": [who], "invitee": {"address": who, "name": "Bob Martin"},
                    "message": "Bob Martin, join us", "$email": who,
                    "$pathname": format!("/invite/{who}"),
                    "$current_url": format!("https://app.example/invite/{encoded}"),
                }),
            ),
            raw(
                "invite_accepted",
                json!({"invite_id": who, "$account": "acme"}),
            ),
            raw(
                "invite_accepted",
                json!({"invite_id": 42, "$release": "web@1.4.2", "$account": "acme@eu"}),
            ),
        ],
        ..Default::default()
    };
    let out = normalize_batch("p", batch, Utc::now()).unwrap();
    assert_eq!(out.events.len(), 3, "{:?}", out.rejected);
    for e in &out.events {
        let stored = serde_json::to_string(e).unwrap();
        assert!(
            !stored.contains("corp.example") && !stored.contains("Martin"),
            "{stored}"
        );
    }
    let sent = &out.events[0];
    assert_eq!(sent.account.as_deref(), Some("acme"));
    assert_eq!(sent.feature.as_deref(), Some("team"));
    let id = |i: usize| -> serde_json::Value {
        let p: serde_json::Value = serde_json::from_str(&out.events[i].properties).unwrap();
        p["invite_id"].clone()
    };
    assert_eq!(id(0), "inv_42");
    assert!(id(1).is_null(), "an address is no invitation id");
    assert_eq!(id(2), "42");
    // What every event of the app says is no address of the invitee.
    assert_eq!(out.events[2].release.as_deref(), Some("web@1.4.2"));
    assert_eq!(out.events[2].account.as_deref(), Some("acme@eu"));
}
