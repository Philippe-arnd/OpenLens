//! Cookieless mode (#273): the SDK stores nothing on the device and sends
//! a placeholder; here the anonymous visitor becomes a hash of a daily
//! salt, the project, the client address and the user agent (the address
//! is never stored), and sessions continue while the visitor is active
//! within 30 minutes. The salt changes every UTC day and the previous one
//! is overwritten, so a visitor can't be followed from one day to the next.

use axum::http::HeaderMap;
use rand::Rng;
use sha2::{Digest, Sha256};

const PLACEHOLDER: &str = "$cookieless";
const SESSION_GAP: i64 = 30 * 60;

/// `n` random bytes in hex, from the generator every token here comes from
/// (seeded by the system): it has no failure to miss.
pub(crate) fn random_hex(n: usize) -> String {
    let mut b = vec![0u8; n];
    rand::rng().fill(&mut b[..]);
    hex::encode(b)
}

/// Today's salt, made when the day changes (the old one is overwritten).
pub(crate) fn salt(meta: &openlens_meta::Meta, today: &str) -> String {
    if let Ok(Some(v)) = meta.setting("cookieless_salt")
        && let Some((day, s)) = v.split_once(':')
        && day == today
    {
        return s.to_owned();
    }
    let s = random_hex(16);
    let _ = meta.set_setting("cookieless_salt", &format!("{today}:{s}"));
    s
}

/// The visitor id for this request today.
pub(crate) fn visitor(salt: &str, project: &str, ip: &str, ua: &str) -> String {
    let h = Sha256::digest(format!("{salt}\n{project}\n{ip}\n{ua}").as_bytes());
    format!("ck_{}", &hex::encode(h)[..20])
}

fn in_session(e: &openlens_event::Event) -> bool {
    e.session_id.as_deref() == Some(PLACEHOLDER)
}

/// The session of visitor `id` for a batch received at `t` (Unix seconds):
/// the open one, or a new one after [`SESSION_GAP`]. None when no event of
/// the batch belongs to a session: what a page does on its own in a tab
/// nobody uses does not keep one open.
fn session(
    open: &crate::cache::Bounded<String, (String, i64)>,
    events: &[openlens_event::Event],
    id: &str,
    t: i64,
) -> Option<String> {
    if !events.iter().any(in_session) {
        return None;
    }
    open.update(id.to_owned(), |e| {
        let mut e = e.unwrap_or_else(|| (format!("cks_{}", random_hex(8)), t));
        if t - e.1 > SESSION_GAP {
            e.0 = format!("cks_{}", random_hex(8));
        }
        e.1 = t;
        let sid = e.0.clone();
        (Some(e), sid)
    })
}

/// Replace the placeholders of cookieless events (no-op otherwise).
pub(crate) fn resolve(
    state: &crate::AppState,
    events: &mut [openlens_event::Event],
    peer: &crate::capture::Peer,
    headers: &HeaderMap,
) {
    let marked = |e: &openlens_event::Event| e.distinct_id == PLACEHOLDER || in_session(e);
    if !events.iter().any(marked) {
        return;
    }
    let now = chrono::Utc::now();
    let today = now.format("%Y-%m-%d").to_string();
    let ua = headers
        .get("user-agent")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let Some(project) = events.first().map(|e| e.project.clone()) else {
        return;
    };
    // Without an address (no proxy in front), each request is its own visitor.
    let id = match crate::audience::client_ip(peer, headers) {
        Some(ip) => visitor(&salt(&state.meta, &today), &project, &ip.to_string(), ua),
        None => format!("ck_{}", random_hex(10)),
    };
    let sid = session(&state.caches.cookieless, events, &id, now.timestamp());
    for e in events.iter_mut() {
        if e.distinct_id == PLACEHOLDER {
            e.distinct_id.clone_from(&id);
        }
        if in_session(e) {
            e.session_id.clone_from(&sid);
        }
        // The daily id must never become a durable link to a login.
        if e.event == "$identify"
            && e.properties.contains(PLACEHOLDER)
            && let Ok(serde_json::Value::Object(mut p)) =
                serde_json::from_str::<serde_json::Value>(&e.properties)
        {
            p.remove("$anon_distinct_id");
            if let Ok(s) = serde_json::to_string(&serde_json::Value::Object(p)) {
                e.properties = s;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    #[test]
    fn events_without_a_session_do_not_keep_one_open() {
        let open = crate::cache::Bounded::new(10, std::time::Duration::from_secs(60));
        let event = |sid: Option<&str>| {
            let mut e = crate::jobs_tests::view("p", chrono::NaiveDate::default());
            e.session_id = sid.map(str::to_owned);
            e
        };
        let (used, alone) = (event(Some(super::PLACEHOLDER)), event(None));
        let at = |minute: i64, batch: &[openlens_event::Event]| {
            super::session(&open, batch, "ck_1", minute * 60)
        };
        let first = at(0, std::slice::from_ref(&used));
        assert!(first.is_some());
        let batch = [alone.clone(), used.clone()];
        assert_eq!(at(20, &batch), first, "one event of the session renews it");
        assert_eq!(at(45, std::slice::from_ref(&alone)), None);
        let later = at(51, &[used]);
        assert!(
            later.is_some() && later != first,
            "31 minutes after the last use"
        );
    }

    #[test]
    fn the_visitor_id_changes_with_the_day_salt() {
        let a = super::visitor("salt1", "p", "203.0.113.1", "UA");
        assert_eq!(a, super::visitor("salt1", "p", "203.0.113.1", "UA"));
        assert_ne!(
            a,
            super::visitor("salt2", "p", "203.0.113.1", "UA"),
            "a new day, a new id"
        );
        assert_ne!(a, super::visitor("salt1", "p", "203.0.113.2", "UA"));
        assert!(a.starts_with("ck_") && !a.contains("203"));
        let m = openlens_meta::Meta::in_memory().unwrap();
        let s1 = super::salt(&m, "2026-11-23");
        assert_eq!(s1, super::salt(&m, "2026-11-23"));
        let s2 = super::salt(&m, "2026-11-24");
        assert_ne!(s1, s2);
        assert!(
            !m.setting("cookieless_salt")
                .ok()
                .flatten()
                .unwrap_or_default()
                .contains(&s1),
            "yesterday's salt is gone"
        );
    }
}
