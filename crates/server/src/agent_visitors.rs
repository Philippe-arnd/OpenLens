//! Marks the events of browsing agents at ingestion (#1094, D-233), as
//! robots are: the one place that sees the request and the browser's own
//! word. Production events move to the environment `agent`, which no
//! number about people reads. Elsewhere (staging, a developer's machine)
//! automation is how an app is tested, so the events stay and are only
//! marked.

use openlens_engine::agent_visitors::{
    AGENT, AGENT_BY, AGENT_ENVIRONMENT, BY_AUTOMATION, BY_CLAIM, BY_SIGNATURE, UNKNOWN,
};
use openlens_event::{DEFAULT_ENVIRONMENT, Event};
use serde_json::Value;

use crate::signed_agent::Signed;

/// Mark `events` when `signed` says an agent sent the request, or when
/// the browser said it is automated. What the sender wrote in the two
/// properties is never kept: only a verified signature gives a name.
pub(crate) fn mark(events: &mut [Event], signed: Option<&Signed>) {
    for e in events {
        // A cheap look first: people's events carry neither property. The
        // stored text is canonical JSON, so the name is never escaped.
        if signed.is_none() && !e.properties.contains("\"$agent") {
            continue;
        }
        let Ok(Value::Object(mut props)) = serde_json::from_str::<Value>(&e.properties) else {
            continue;
        };
        let automated = match props.remove(AGENT) {
            Some(Value::String(s)) => !s.is_empty(),
            Some(Value::Bool(b)) => b,
            _ => false,
        };
        props.remove(AGENT_BY);
        let found = match signed {
            Some(Signed::By(host)) => Some((host.as_str(), BY_SIGNATURE)),
            Some(Signed::Claimed) => Some((UNKNOWN, BY_CLAIM)),
            None => automated.then_some((UNKNOWN, BY_AUTOMATION)),
        };
        if let Some((name, by)) = found {
            props.insert(AGENT.into(), name.into());
            props.insert(AGENT_BY.into(), by.into());
            if e.environment == DEFAULT_ENVIRONMENT {
                e.environment = AGENT_ENVIRONMENT.to_owned();
            }
        }
        if let Ok(s) = serde_json::to_string(&Value::Object(props)) {
            e.properties = s;
        }
    }
}

#[cfg(test)]
mod tests {
    use openlens_event::{CaptureBatch, normalize_batch};

    use super::*;

    fn events(props: &str) -> Vec<Event> {
        let body =
            format!(r#"{{"batch":[{{"event":"$click","distinct_id":"u","properties":{props}}}]}}"#);
        let batch: CaptureBatch = serde_json::from_str(&body).unwrap();
        normalize_batch("p", batch, chrono::Utc::now())
            .unwrap()
            .events
    }

    #[test]
    fn only_a_verified_signature_names_an_agent() {
        // A sender cannot give itself a name, nor a proof.
        let mut e = events(r#"{"$agent":"agent.example","$agent_by":"signature","a":1}"#);
        mark(&mut e, None);
        assert_eq!(e[0].environment, AGENT_ENVIRONMENT);
        assert!(e[0].properties.contains(r#""$agent":"unknown""#));
        assert!(e[0].properties.contains(r#""$agent_by":"automation""#));
        assert!(e[0].properties.contains(r#""a":1"#), "the rest is kept");

        let mut e = events("{}");
        mark(&mut e, Some(&Signed::Claimed));
        assert!(e[0].properties.contains(r#""$agent_by":"claim""#));
        assert!(e[0].properties.contains(r#""$agent":"unknown""#));

        let mut e = events("{}");
        mark(&mut e, Some(&Signed::By("agent.example".into())));
        assert!(e[0].properties.contains(r#""$agent":"agent.example""#));
        assert!(e[0].properties.contains(r#""$agent_by":"signature""#));
    }

    #[test]
    fn people_and_test_environments_stay_where_they_are() {
        let mut e = events(r#"{"a":1}"#);
        let before = e.clone();
        mark(&mut e, None);
        assert_eq!(e, before);
        let mut e = events(r#"{"$agent":"","$agent_by":"signature"}"#);
        mark(&mut e, None);
        assert_eq!(e[0].environment, DEFAULT_ENVIRONMENT);
        assert!(!e[0].properties.contains("$agent"));
        let mut e = events(r#"{"$agent":"unknown","$environment":"staging"}"#);
        mark(&mut e, None);
        assert_eq!(e[0].environment, "staging");
        assert!(e[0].properties.contains("$agent_by"), "marked all the same");
    }
}
