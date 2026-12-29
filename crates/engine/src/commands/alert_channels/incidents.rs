//! ntfy, the generic signed body, and the incident services (#800 PR 2):
//! PagerDuty Events API v2 and Opsgenie open an incident on an alert and
//! close it on its resolution, under the same key ([`incident_key`]).
//! They page a person, so what nothing ends opens none (D-277): they get
//! no [`notice`], and a test only closes the test's incident, which checks
//! the address and the key.
//!
//! The generic body is OpenLens's own, versioned ([`GENERIC_VERSION`]) and
//! documented in `docs/alert-webhooks.md`. With a key, it is signed:
//! `X-OpenLens-Signature: t=<unix seconds>,v1=<hex HMAC-SHA256 of
//! "<t>.<body>">`, so a receiver checks both who sent it and when (it
//! refuses an old timestamp: a replay).

use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use openlens_meta::AlertChannel;
use serde_json::json;
use sha2::Sha256;

use super::Message;
use super::config::{Config, OPSGENIE, PAGERDUTY, format_of};
use super::formats::{Outgoing, cut, origin};

/// The version of the generic body; a change that removes or renames a
/// field raises it.
pub const GENERIC_VERSION: u32 = 1;

/// The signature header of the generic body.
pub const SIGNATURE_HEADER: &str = "X-OpenLens-Signature";

/// The key of the incident a message opens or closes, the same for both:
/// `openlens.<project>.<rule>`, with anything but letters, digits, `-`,
/// `_` and `.` replaced by `-` (it goes into a URL path).
#[must_use]
pub fn incident_key(msg: &Message) -> String {
    let raw = format!("openlens.{}.{}", msg.project, msg.rule);
    raw.chars()
        .take(200)
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '-'
            }
        })
        .collect()
}

/// Does the channel open an incident for an alert (PagerDuty, Opsgenie)?
#[must_use]
pub fn opens_incidents(c: &AlertChannel) -> bool {
    let cfg = Config::parse(&c.config);
    matches!(
        format_of(&c.kind, c.target.trim(), &cfg),
        PAGERDUTY | OPSGENIE
    )
}

/// Is a message of this rule a notice: it tells something once, and no
/// later message ends it (planned maintenance, an announcement, what a
/// standing order did)?
#[must_use]
pub fn notice(rule: &str) -> bool {
    matches!(rule, "maintenance" | "announcement")
        || rule.starts_with(crate::commands::orders::PREFIX)
}

/// Does the message close its incident? A resolution does, and a test:
/// it pages nobody and leaves nothing open.
fn closes(msg: &Message) -> bool {
    msg.resolved || msg.rule == "test"
}

/// How bad, on the routing's scale (`critical` for the app or a monitored
/// environment down or a certificate expired, `info` for a test or a
/// board finding, else `warning`), so a channel's minimum severity and
/// the service's agree.
fn severity(msg: &Message) -> &'static str {
    super::routing::Severity::of(&msg.rule).as_str()
}

/// ntfy: the text as the body, the title and priority as headers, and
/// the access token as a bearer when there is one. A topic name posts to
/// ntfy.sh.
pub(crate) fn ntfy(target: &str, msg: &Message, cfg: &Config) -> Outgoing {
    let url = if target.starts_with("https://") {
        target.to_owned()
    } else {
        format!("https://ntfy.sh/{target}")
    };
    let prio = if msg.resolved { "default" } else { "high" };
    let mut headers = vec![
        (
            "Content-Type".to_owned(),
            "text/plain; charset=utf-8".to_owned(),
        ),
        ("Title".to_owned(), cut(&msg.title, 250)),
        ("Priority".to_owned(), prio.to_owned()),
    ];
    if let Some(k) = &cfg.key {
        headers.push(("Authorization".to_owned(), format!("Bearer {k}")));
    }
    Outgoing {
        url,
        headers,
        body: msg.body.clone().into_bytes(),
    }
}

/// The signature of a generic body sent at `t`.
#[must_use]
pub fn sign(key: &str, t: i64, body: &[u8]) -> String {
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(key.as_bytes()) else {
        // HMAC takes a key of any length: never here.
        return String::new();
    };
    mac.update(t.to_string().as_bytes());
    mac.update(b".");
    mac.update(body);
    format!("t={t},v1={}", hex::encode(mac.finalize().into_bytes()))
}

/// The generic body, version 1: the fields below, plus `text` and
/// `content` (the title and text on two lines), which every webhook got
/// before formats existed. Signed when the channel has a key.
pub(crate) fn generic(target: &str, msg: &Message, cfg: &Config, now: DateTime<Utc>) -> Outgoing {
    let text = format!("{}\n{}", msg.title, msg.body);
    let body = json!({
        "version": GENERIC_VERSION,
        "state": if msg.resolved { "resolved" } else { "open" },
        "project": msg.project,
        "rule": msg.rule,
        "incident": incident_key(msg),
        "severity": severity(msg),
        "title": msg.title,
        "body": msg.body,
        "at": now.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        "text": text,
        "content": text,
    });
    let mut out = Outgoing::json(target.to_owned(), &body);
    if let Some(k) = &cfg.key {
        let sig = sign(k, now.timestamp(), &out.body);
        out.headers.push((SIGNATURE_HEADER.to_owned(), sig));
    }
    out
}

/// PagerDuty Events API v2: `trigger` with a summary, a source and a
/// severity, then `resolve` with the same `dedup_key`.
pub(crate) fn pagerduty(target: &str, msg: &Message, cfg: &Config) -> Result<Outgoing, String> {
    let key = cfg
        .key
        .as_deref()
        .ok_or("PagerDuty needs the routing key")?;
    let url = format!("{}/v2/enqueue", origin(target));
    let dedup = incident_key(msg);
    let body = if closes(msg) {
        json!({ "routing_key": key, "event_action": "resolve", "dedup_key": dedup })
    } else {
        let source = if msg.project.is_empty() {
            "OpenLens".to_owned()
        } else {
            format!("OpenLens: {}", msg.project)
        };
        json!({
            "routing_key": key,
            "event_action": "trigger",
            "dedup_key": dedup,
            "payload": {
                "summary": cut(&format!("{}: {}", msg.title, msg.body), 1024),
                "source": source,
                "severity": severity(msg),
            },
        })
    };
    Ok(Outgoing::json(url, &body))
}

/// Opsgenie Alert API: create an alert under an alias, then close it by
/// that alias. The API key goes in `Authorization: GenieKey …`.
pub(crate) fn opsgenie(target: &str, msg: &Message, cfg: &Config) -> Result<Outgoing, String> {
    let key = cfg.key.as_deref().ok_or("Opsgenie needs the API key")?;
    let base = origin(target);
    let alias = incident_key(msg);
    let mut out = if closes(msg) {
        Outgoing::json(
            format!("{base}/v2/alerts/{alias}/close?identifierType=alias"),
            &json!({}),
        )
    } else {
        let priority = match severity(msg) {
            "critical" => "P1",
            "info" => "P5",
            _ => "P3",
        };
        Outgoing::json(
            format!("{base}/v2/alerts"),
            &json!({
                "message": cut(&msg.title, 130),
                "alias": alias,
                "description": cut(&msg.body, 15_000),
                "priority": priority,
            }),
        )
    };
    out.headers
        .push(("Authorization".to_owned(), format!("GenieKey {key}")));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::super::formats::build;
    use super::super::formats::tests::{body, channel, message};
    use super::*;

    fn keyed(key: &str) -> Config {
        Config {
            key: Some(key.into()),
            ..Config::default()
        }
    }

    #[test]
    fn an_incident_is_opened_then_resolved_under_the_same_key() {
        let pd = channel("https://events.pagerduty.com/v2/enqueue", &keyed("RK"));
        let open = build(&pd, &message(false), Utc::now()).unwrap();
        let shut = build(&pd, &message(true), Utc::now()).unwrap();
        let (o, s) = (body(&open), body(&shut));
        assert_eq!(o["event_action"], "trigger");
        assert_eq!(s["event_action"], "resolve");
        assert_eq!(o["dedup_key"], s["dedup_key"]);
        assert_eq!(o["payload"]["severity"], "critical");

        let og = channel("https://api.opsgenie.com", &keyed("GK"));
        let open = build(&og, &message(false), Utc::now()).unwrap();
        let shut = build(&og, &message(true), Utc::now()).unwrap();
        let alias = body(&open)["alias"].as_str().unwrap().to_owned();
        assert!(
            shut.url.contains(&format!("/v2/alerts/{alias}/close")),
            "{}",
            shut.url
        );
        assert!(
            open.headers
                .iter()
                .any(|(n, v)| n == "Authorization" && v == "GenieKey GK")
        );
    }

    #[test]
    fn a_test_opens_no_incident() {
        let test = Message {
            rule: "test".into(),
            ..message(false)
        };
        let pd = channel("https://events.pagerduty.com/v2/enqueue", &keyed("RK"));
        let o = body(&build(&pd, &test, Utc::now()).unwrap());
        assert_eq!(o["event_action"], "resolve");
        assert_eq!(o["routing_key"], "RK", "the key is checked");
        let og = channel("https://api.opsgenie.com", &keyed("GK"));
        let o = build(&og, &test, Utc::now()).unwrap();
        assert!(o.url.contains("/close"), "{}", o.url);
        let hook = channel("https://example.org/hook", &Config::default());
        let o = body(&build(&hook, &test, Utc::now()).unwrap());
        assert_eq!(o["state"], "open", "the other formats are as they were");
    }

    #[test]
    fn an_incident_key_is_safe_in_a_url_path() {
        let m = Message {
            project: "a/b".into(),
            rule: "env:staging:down".into(),
            ..message(false)
        };
        let k = incident_key(&m);
        assert!(
            !k.contains('/') && !k.contains(':') && !k.contains('?'),
            "{k}"
        );
        assert_eq!(
            severity(&m),
            "critical",
            "an environment's down is critical too"
        );
    }

    #[test]
    fn the_generic_body_is_versioned_and_its_signature_covers_the_time_and_the_body() {
        let key = "a-signing-key-of-32-characters!!";
        let c = channel("https://example.org/hook", &keyed(key));
        let now = Utc::now();
        let o = build(&c, &message(false), now).unwrap();
        let b = body(&o);
        assert_eq!(b["version"], GENERIC_VERSION);
        assert_eq!(b["state"], "open");
        let sig = o
            .headers
            .iter()
            .find(|(n, _)| n == SIGNATURE_HEADER)
            .map(|(_, v)| v.clone())
            .unwrap();
        assert_eq!(sig, sign(key, now.timestamp(), &o.body));
        assert_ne!(
            sig,
            sign(key, now.timestamp() - 1, &o.body),
            "the time is signed"
        );
        assert_ne!(sig, sign(key, now.timestamp(), b"{}"), "the body is signed");
        let unsigned = build(
            &channel("https://example.org/hook", &Config::default()),
            &message(false),
            now,
        )
        .unwrap();
        assert!(unsigned.headers.iter().all(|(n, _)| n != SIGNATURE_HEADER));
        // The documented scheme, as a receiver computes it with any HMAC
        // library: HMAC-SHA256(key, "<t>.<body>"), hex.
        assert_eq!(
            sign(key, 1_700_000_000, br#"{"version":1}"#),
            "t=1700000000,v1=b3ac99ba8073be75dc4efad907f9419a120b059c0845704ed3d3e0d08b87730c"
        );
    }

    #[test]
    fn ntfy_takes_a_self_hosted_server_and_its_token() {
        let c = channel("https://ntfy.example.org/ops", &keyed("tk_abc"));
        let o = build(&c, &message(false), Utc::now()).unwrap();
        assert_eq!(o.url, "https://ntfy.example.org/ops");
        assert!(
            o.headers
                .iter()
                .any(|(n, v)| n == "Authorization" && v == "Bearer tk_abc")
        );
        let public = build(
            &channel("ops-alerts", &Config::default()),
            &message(true),
            Utc::now(),
        )
        .unwrap();
        assert_eq!(public.url, "https://ntfy.sh/ops-alerts");
        assert!(public.headers.iter().all(|(n, _)| n != "Authorization"));
    }
}
