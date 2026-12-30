//! `alerts.set` changes the settings it is given and leaves the others
//! (#1420), with no other write in between: two people who change two
//! settings at the same time both keep their change.

use openlens_meta::{Meta, MetaError};
use serde_json::{Map, Value, json};

use super::{Settings, replaced};
use crate::commands::Error;

/// What a client may send back of a value it was shown hidden: the stored
/// value is kept.
const HIDDEN: &str = "(set)";

/// The stored settings with the fields of `change` over them. A hidden
/// value sent back unchanged keeps the stored one; an unknown field is
/// refused.
///
/// # Errors
/// What is wrong, for the person.
pub fn merged(stored: &Settings, change: &Map<String, Value>) -> Result<Settings, String> {
    let mut v = json!(stored);
    let Some(o) = v.as_object_mut() else {
        return Err("settings unreadable".into());
    };
    for (k, val) in change {
        if k == "webhook" || k == "ntfy" {
            // What an older client read and sends back is no change.
            if matches!(val.as_str(), Some("" | HIDDEN)) {
                continue;
            }
            return Err(format!(
                "`{k}` is an alert channel now: POST /api/projects/{{id}}/alert-channels (#800)"
            ));
        }
        if k == "email_delivery" {
            // What was read with the settings (#1407), sent back with them.
            continue;
        }
        if let Some(why) = replaced(k) {
            return Err(why);
        }
        if !o.contains_key(k) {
            return Err(format!("unknown setting `{k}`"));
        }
        if val.as_str() == Some(HIDDEN) {
            continue;
        }
        o.insert(k.clone(), val.clone());
    }
    serde_json::from_value(v).map_err(|e| e.to_string())
}

/// Store `change` over the settings of the project, once checked, and
/// answer the settings now.
pub(super) fn store(
    meta: &Meta,
    project: &str,
    change: &Map<String, Value>,
) -> Result<Settings, Error> {
    let unread = |e: MetaError| Error::Storage(e.to_string());
    let edit = |now: Option<String>| {
        let settings = merged(&Settings::parse(now).map_err(unread)?, change)
            .and_then(|s| s.validate().map(|()| s))
            .map_err(Error::Invalid)?;
        let json = serde_json::to_string(&settings).map_err(|e| Error::Storage(e.to_string()))?;
        Ok((json, settings))
    };
    meta.edit_project_setting(project, "alerts", edit)
        .map_err(unread)?
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::commands::alerts::REPLACED;

    fn change(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn a_change_keeps_what_it_does_not_name_and_refuses_unknown_fields() {
        let stored = Settings::default();
        let merged = |v: Value| merged(&stored, &change(v));
        let mut back = json!(stored);
        back["cert"] = json!(!stored.cert);
        back["email_delivery"] = json!({ "state": "failed" });
        let s = merged(back).unwrap();
        assert_ne!(s.cert, stored.cert);
        assert_eq!(s.down_wait, stored.down_wait);
        assert!(merged(json!({ "nope": true })).is_err());
        assert!(merged(json!({ "down_wait": "soon" })).is_err());
        // The alerts rules replaced (#1143): said, whatever the value.
        for old in REPLACED {
            for on in [true, false] {
                let gone = merged(json!({ old: on, "down_wait": 5 }));
                assert!(gone.is_err_and(|m| m.contains("alert rules")), "{old}");
            }
        }
        // A webhook is an alert channel now (#800): said, not dropped.
        let moved = merged(json!({ "webhook": "https://hooks.example/x" }));
        assert!(moved.is_err_and(|m| m.contains("alert-channels")));
    }

    #[test]
    fn each_change_is_over_what_is_stored_now() {
        let meta = Meta::in_memory().unwrap();
        let store = |v: Value| store(&meta, "p", &change(v));
        store(json!({ "down": false })).unwrap();
        store(json!({ "quiet": [22, 7] })).unwrap();
        assert!(store(json!({ "cert": false, "down_wait": 0 })).is_err());
        let now = Settings::read(&meta, "p").unwrap();
        assert_eq!((now.down, now.quiet), (false, Some((22, 7))));
        assert!(now.cert, "a refused change stores nothing");
        // Settings that cannot be read are not replaced by the defaults.
        meta.set_project_setting("p", "alerts", "{").unwrap();
        assert!(matches!(
            store(json!({ "down": true })),
            Err(Error::Storage(_))
        ));
    }
}
