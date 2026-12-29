//! Cookieless mode (#273): the SDK stores nothing on the device and sends
//! a placeholder; here the anonymous visitor becomes a hash of a daily
//! salt, the project, the client address and the user agent (the address
//! is never stored), and sessions continue while the visitor is active
//! within 30 minutes. The salt changes every UTC day and the previous one
//! is overwritten, so a visitor can't be followed from one day to the next.
//!
//! In the anonymous mode (#1233, D-295) a second placeholder says that
//! somebody is signed in, never who: `cku_` and the same hash. Only the
//! server makes these ids (D-296).

use std::net::IpAddr;

use axum::http::HeaderMap;
use chrono::{DateTime, Utc};
use openlens_engine::population;
use openlens_event::Event;
use openlens_event::daily_id::{self, HASH, USER, VISITOR};
use openlens_meta::Meta;
use rand::Rng;
use sha2::{Digest, Sha256};

use crate::AppState;

/// What the SDK sends for a visitor, and for the session of anybody.
const PLACEHOLDER: &str = "$cookieless";
/// What it sends for somebody signed in, in the anonymous mode.
const SIGNED_IN: &str = "$cookieless_user";
const SESSION_GAP: i64 = 30 * 60;

/// `n` random bytes in hex, from the generator every token here comes from
/// (seeded by the system): it has no failure to miss.
pub(crate) fn random_hex(n: usize) -> String {
    let mut b = vec![0u8; n];
    rand::rng().fill(&mut b[..]);
    hex::encode(b)
}

/// Today's salt, made when the day changes (the old one is overwritten).
pub(crate) fn salt(meta: &Meta, today: &str) -> String {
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
    format!("{VISITOR}{}", &hex::encode(h)[..HASH])
}

/// How the daily id that `id` stands for starts: [`VISITOR`] or [`USER`];
/// none for any other id. One that a client made up counts too: it gets the
/// client's own, so nobody passes for another visitor or lasts for longer
/// than a day.
fn kind(id: &str) -> Option<&'static str> {
    let made = |prefix: &str| daily_id::hash(id, prefix).is_some();
    if id == PLACEHOLDER || made(VISITOR) {
        Some(VISITOR)
    } else if id == SIGNED_IN || made(USER) {
        Some(USER)
    } else {
        None
    }
}

/// Does `id` last for a day only? It then names nobody.
pub(crate) fn is_daily(id: &str) -> bool {
    kind(id).is_some()
}

/// What tells a client from the others for a day: its address (none without
/// a proxy in front) and its browser. Never stored.
pub(crate) struct Client {
    ip: Option<IpAddr>,
    ua: String,
}

impl Client {
    pub(crate) fn of(peer: &crate::capture::Peer, headers: &HeaderMap) -> Self {
        let ua = headers.get("user-agent").and_then(|v| v.to_str().ok());
        Self {
            ip: crate::audience::client_ip(peer, headers),
            ua: ua.unwrap_or("").to_owned(),
        }
    }

    /// Its visitor id in `project` on the day of `now`.
    fn visitor(&self, meta: &Meta, project: &str, now: DateTime<Utc>) -> Option<String> {
        let ip = self.ip?.to_string();
        let today = now.format("%Y-%m-%d").to_string();
        Some(visitor(&salt(meta, &today), project, &ip, &self.ua))
    }

    /// The id that decides the flags of `id`, when that is a daily one: the
    /// visitor's of today, signed in or not, so that the answer is the same
    /// for the day (D-296). Without an address, everybody gets one answer.
    pub(crate) fn flags_id(&self, meta: &Meta, project: &str, id: &str) -> Option<String> {
        is_daily(id).then(|| {
            self.visitor(meta, project, Utc::now())
                .unwrap_or_else(|| PLACEHOLDER.to_owned())
        })
    }
}

fn in_session(e: &Event) -> bool {
    e.session_id.as_deref() == Some(PLACEHOLDER)
}

/// Does this event link a daily id to a login?
fn links(e: &Event) -> bool {
    e.event == openlens_event::names::IDENTIFY
        && crate::identity::anon_of(&e.properties).is_some_and(is_daily)
}

/// The session of visitor `id` for a batch received at `t` (Unix seconds):
/// the open one, or a new one after [`SESSION_GAP`]. None when no event of
/// the batch belongs to a session: what a page does on its own in a tab
/// nobody uses does not keep one open.
fn session(
    open: &crate::cache::Bounded<String, (String, i64)>,
    events: &[Event],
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
    state: &AppState,
    events: &mut [Event],
    peer: &crate::capture::Peer,
    headers: &HeaderMap,
) {
    let marked = |e: &Event| is_daily(&e.distinct_id) || in_session(e) || links(e);
    if !events.iter().any(marked) {
        return;
    }
    let now = Utc::now();
    let Some(project) = events.first().map(|e| e.project.clone()) else {
        return;
    };
    // Without an address (no proxy in front), each request is its own visitor.
    let id = Client::of(peer, headers)
        .visitor(&state.meta, &project, now)
        .unwrap_or_else(|| format!("{VISITOR}{}", random_hex(HASH / 2)));
    // By the visitor's id for everybody: signing in goes on with the session.
    let sid = session(&state.caches.cookieless, events, &id, now.timestamp());
    let hash = id.strip_prefix(VISITOR).unwrap_or(&id);
    for e in events.iter_mut() {
        if let Some(kind) = kind(&e.distinct_id) {
            e.distinct_id = format!("{kind}{hash}");
        }
        if in_session(e) {
            e.session_id.clone_from(&sid);
        }
        // The daily id must never become a durable link to a login.
        if links(e)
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

/// Is `e` of somebody signed in and anonymous, robots left out?
fn of_user(e: &Event) -> bool {
    kind(&e.distinct_id) == Some(USER) && e.environment != crate::capture::BOT_ENVIRONMENT
}

/// Note, once per project, that its stored `events` hold somebody signed in
/// and anonymous ([`Meta::anonymous_users_since`]). A project already noted
/// costs nothing while it is cached, then one metadata access.
pub(crate) fn note_seen(state: &AppState, events: &[Event]) {
    let seen = &state.caches.anonymous_users_seen;
    for e in events {
        if of_user(e)
            && seen.get(&e.project).is_none()
            && note(state, &e.project, e.received_at.timestamp())
        {
            seen.insert(e.project.clone(), ());
        }
    }
}

/// [`note_seen`] for the `events` that `project` imports: their people came
/// on the days of the events, not on the day of the import.
pub(crate) fn note_imported(state: &AppState, project: &str, events: &[Event]) {
    let theirs = events.iter().filter(|e| of_user(e));
    if let Some(first) = theirs.map(|e| e.timestamp.timestamp()).min()
        && note(state, project, first)
    {
        let seen = &state.caches.anonymous_users_seen;
        seen.insert(project.to_owned(), ());
    }
}

/// Take the note of `project` back once its events of the days that
/// OpenLens counts people over hold nobody signed in and anonymous (D-323):
/// each person counts once again over several days. The note stays when that
/// cannot be told: events that cannot be written, days on S3 only, a query
/// that fails.
pub(crate) async fn hourly(state: &AppState, project: &str) {
    let since = match state.meta.anonymous_users_since(project) {
        Ok(Some(since)) => since,
        Ok(None) => return,
        Err(err) => {
            tracing::warn!(%project, %err, "anonymous users: the note was not read");
            return;
        }
    };
    // Whoever comes from here on is in this cache again, whoever came before
    // is in the files.
    let (seen, key) = (&state.caches.anonymous_users_seen, project.to_owned());
    seen.remove(&key);
    let now = Utc::now();
    let (st, id) = (state.clone(), key.clone());
    let all_here = tokio::task::spawn_blocking(move || {
        crate::flush_for(&st, &id).is_ok()
            && population::first_counted(now)
                .iter_days()
                .take_while(|day| *day <= now.date_naive())
                .all(|day| !crate::cold::is_cold(&st.data_dir, &id, day))
    });
    if !all_here.await.unwrap_or(false) {
        return;
    }
    match population::anonymous_left(&state.query, project, now).await {
        Ok(false) => {}
        Ok(true) => return,
        Err(err) => {
            tracing::warn!(%project, %err, "anonymous users: their events were not read");
            return;
        }
    }
    if seen.get(&key).is_some() {
        return;
    }
    match state.meta.forget_anonymous_users(project, since) {
        Ok(true) => {}
        Ok(false) => return,
        Err(err) => {
            tracing::warn!(%project, %err, "anonymous users: the note was not taken back");
            return;
        }
    }
    // The other way round, as when the first one came ([`note`]).
    state.query.identity_changed(project);
    crate::privacy::erased(state, project);
    tracing::info!(%project, "nobody is measured anonymously any more: numbers of people over several days count each one once");
    // Somebody who came between the last look and the note's end.
    if seen.remove(&key).is_some() {
        note(state, project, now.timestamp());
    }
}

/// Note that somebody signed in and anonymous used `project` at `at`; false
/// when it could not be written.
fn note(state: &AppState, project: &str, at: i64) -> bool {
    match state.meta.note_anonymous_user(project, at) {
        // From now on, visitors are no users and numbers over several days
        // are averages, from this day (D-322): none from before may be shown
        // beside those.
        Ok(true) => {
            state.query.identity_changed(project);
            crate::privacy::erased(state, project);
            true
        }
        Ok(false) => true,
        Err(err) => {
            tracing::warn!(%project, %err, "anonymous users: not noted");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    #[test]
    fn a_daily_id_is_a_placeholder_or_one_the_server_could_have_made() {
        let hash = "0123456789abcdef0123";
        for (id, kind) in [
            ("$cookieless", Some("ck_")),
            ("$cookieless_user", Some("cku_")),
            (&*format!("ck_{hash}"), Some("ck_")),
            (&*format!("cku_{hash}"), Some("cku_")),
            // An app's own ids stay what they are.
            ("ck_live", None),
            ("cku_17", None),
            (&*format!("ck_{hash}4"), None),
            (&*format!("cku_{}", hash.to_uppercase()), None),
            (&*format!("cks_{hash}"), None),
            (hash, None),
            ("", None),
        ] {
            assert_eq!(super::kind(id), kind, "{id}");
        }
    }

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
