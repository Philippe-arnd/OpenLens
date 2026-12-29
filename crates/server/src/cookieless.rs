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
//!
//! Someone the app names (`identify`) keeps the app's id. Nothing stored
//! leads from that id to the daily one: they share no event and no session
//! (D-304).

use std::collections::HashMap;
use std::net::IpAddr;

use axum::http::HeaderMap;
use chrono::{DateTime, TimeDelta, Utc};
use openlens_engine::population;
use openlens_event::Event;
use openlens_event::daily_id::{self, HASH, USER, VISITOR};
use openlens_meta::Meta;
use rand::Rng;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::AppState;

/// What the SDK sends for a visitor, and for the session of anybody.
const PLACEHOLDER: &str = "$cookieless";
/// What it sends for somebody signed in, in the anonymous mode.
const SIGNED_IN: &str = "$cookieless_user";
/// The click id of a page's address, as the SDK sends it.
const CLICK_ID: &str = "$gclid";
const SESSION_GAP: i64 = 30 * 60;
/// How long before `identify` a page may have started and still be the page
/// of the person named: the browser sends what waits every 5 seconds.
const SAME_PAGE: TimeDelta = TimeDelta::seconds(10);

/// `n` random bytes in hex, from the generator every token here comes from
/// (seeded by the system): it has no failure to miss.
pub(crate) fn random_hex(n: usize) -> String {
    let mut b = vec![0u8; n];
    rand::rng().fill(&mut b[..]);
    hex::encode(b)
}

/// The salt in `stored`, when it serves on the day `today`: made that day, or
/// the day after by a request that came at the same time as this one, just
/// after midnight.
fn serving(stored: Option<&str>, today: &str) -> Option<String> {
    let (day, salt) = stored?.split_once(':')?;
    let next = || {
        let today: chrono::NaiveDate = today.parse().ok()?;
        Some(today.succ_opt()?.to_string())
    };
    (day == today || next().as_deref() == Some(day)).then(|| salt.to_owned())
}

/// Today's salt, made once when the day changes (the old one is overwritten,
/// and [`empty_log`] takes it out of the log).
pub(crate) fn salt(meta: &Meta, today: &str) -> String {
    const KEY: &str = "cookieless_salt";
    let stored = meta.setting(KEY).ok().flatten();
    if let Some(salt) = serving(stored.as_deref(), today) {
        return salt;
    }
    let mut made = false;
    let stored = meta.change_setting(KEY, |stored| {
        made = serving(stored, today).is_none();
        made.then(|| format!("{today}:{}", random_hex(16)))
    });
    if made {
        // Not here: a request does not wait for the reads under way.
        meta.mark_log();
    }
    let stored = stored.ok().flatten();
    serving(stored.as_deref(), today).unwrap_or_else(|| random_hex(16))
}

/// Empty the log of `meta.db` when something in it must go: an old salt, or
/// someone an erasure could not take out of it. Every minute, until it is
/// done. Blocking.
pub(crate) fn empty_log(meta: &Meta) {
    if meta.log_to_empty().is_none() {
        return;
    }
    let why = match meta.empty_log() {
        Ok(true) => return,
        Ok(false) => "a read uses it".to_owned(),
        Err(err) => err.to_string(),
    };
    // One failure is a long read; five in a row are worth a line.
    if let Some(tries) = meta.log_to_empty()
        && tries > 0
        && tries.is_multiple_of(5)
    {
        tracing::warn!(tries, why, "the log of meta.db is still not emptied");
    }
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

/// The kind of the daily id that this event links to a login, if it does.
fn linked_kind(e: &Event) -> Option<&'static str> {
    if e.event != openlens_event::names::IDENTIFY {
        return None;
    }
    crate::identity::anon_of(&e.properties).and_then(kind)
}

/// Does this event link a daily id to a login?
fn links(e: &Event) -> bool {
    linked_kind(e).is_some()
}

/// Change the properties of `e`; those that are no object stay.
fn edit(e: &mut Event, change: impl FnOnce(&mut serde_json::Map<String, Value>)) {
    if let Ok(Value::Object(mut p)) = serde_json::from_str(&e.properties) {
        change(&mut p);
        e.properties = Value::Object(p).to_string();
    }
}

/// An advert's click id lasts for longer than a day, and its seller knows
/// whose click it was. Beside a daily id, only that there was one is kept.
fn forget_click(e: &mut Event) {
    if let Some(url) = e.url.as_mut().filter(|u| u.contains('?')) {
        *url = openlens_event::without_click_id(url);
    }
    if e.properties.contains(CLICK_ID) {
        edit(e, |p| {
            if let Some(id) = p.get_mut(CLICK_ID) {
                *id = "1".into();
            }
        });
    }
}

/// Keep nothing beside a daily id that leads to the person, whoever sent it.
/// In a small team a role, an account or a plan names somebody (D-295).
fn name_nobody(e: &mut Event) {
    (e.role, e.account, e.plan) = (None, None, None);
    forget_click(e);
}

/// [`name_nobody`] for the daily ids of the `events` that are imported.
pub(crate) fn clean_imported(events: &mut [Event]) {
    for e in events.iter_mut().filter(|e| is_daily(&e.distinct_id)) {
        name_nobody(e);
    }
}

/// Give to the person that `$identify` names what the page did just before,
/// in the same request. An app says who is signed in on every page it loads,
/// after the first page view: without this, each page of a signed-in person
/// would also be the visit of somebody else (D-304). What came earlier, or
/// before somebody else, stays a visitor's.
fn name_the_page(events: &mut [Event]) {
    let mut start = 0;
    for i in 0..events.len() {
        let (before, rest) = events.split_at_mut(i);
        let Some(e) = rest.first() else { return };
        if kind(&e.distinct_id) == Some(VISITOR) {
            continue;
        }
        if linked_kind(e) == Some(VISITOR) && !is_daily(&e.distinct_id) {
            let page = before.iter_mut().skip(start);
            for v in page.filter(|v| e.timestamp - v.timestamp <= SAME_PAGE) {
                v.distinct_id.clone_from(&e.distinct_id);
            }
        }
        start = i + 1;
    }
}

/// Give its session to each event of a batch received at `t` (Unix seconds)
/// that is in one: the open session, or a new one after [`SESSION_GAP`].
/// The daily ids of the visitor `id` share theirs, so an anonymous sign-in
/// goes on with it; a person the app names has their own (D-304). An event
/// without a session does not keep one open: that is what a page does on its
/// own in a tab nobody uses.
fn give_sessions(
    open: &crate::cache::Bounded<String, (String, i64)>,
    events: &mut [Event],
    id: &str,
    t: i64,
) {
    let mut given: HashMap<String, Option<String>> = HashMap::new();
    for e in events.iter_mut().filter(|e| in_session(e)) {
        let of = if is_daily(&e.distinct_id) {
            id.to_owned()
        } else {
            format!("{id} {}", e.distinct_id)
        };
        let sid = given.entry(of).or_insert_with_key(|of| {
            open.update(of.clone(), |s| {
                let mut s = s.unwrap_or_else(|| (format!("cks_{}", random_hex(8)), t));
                if t - s.1 > SESSION_GAP {
                    s.0 = format!("cks_{}", random_hex(8));
                }
                s.1 = t;
                let sid = s.0.clone();
                (Some(s), sid)
            })
        });
        e.session_id.clone_from(sid);
    }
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
    name_the_page(events);
    let hash = id.strip_prefix(VISITOR).unwrap_or(&id);
    for e in events.iter_mut() {
        if let Some(kind) = kind(&e.distinct_id) {
            e.distinct_id = format!("{kind}{hash}");
            name_nobody(e);
        }
        // The daily id must never become a durable link to a login.
        if links(e) {
            edit(e, |p| {
                p.remove("$anon_distinct_id");
            });
        }
    }
    give_sessions(&state.caches.cookieless, events, &id, now.timestamp());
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
            let mut batch = batch.to_vec();
            super::give_sessions(&open, &mut batch, "ck_1", minute * 60);
            batch.into_iter().find_map(|e| e.session_id)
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

    /// The first page view of a load goes with the person that the page then
    /// names. Nothing else does.
    #[test]
    fn a_page_is_of_the_person_it_names() {
        let mut second = 0;
        let mut event = |id: &str, after: i64, anon: &str| {
            let mut e = crate::jobs_tests::view("p", chrono::NaiveDate::default());
            second += after;
            e.timestamp += chrono::TimeDelta::seconds(second);
            e.distinct_id = id.to_owned();
            if !anon.is_empty() {
                e.event = "$identify".into();
                e.properties = format!(r#"{{"$anon_distinct_id":"{anon}"}}"#);
            }
            e
        };
        let (visitor, signed_in) = (super::PLACEHOLDER, super::SIGNED_IN);
        let mut events = [
            event(visitor, 0, ""),
            // Eleven seconds later: the browser could not send for a while.
            event(visitor, 11, ""),
            event("ana", 10, visitor),
            event("ana", 1, ""),
            // She leaves, and somebody else signs in.
            event(visitor, 1, ""),
            event("bo", 1, visitor),
            // The anonymous mode, then the detailed one (D-296).
            event(visitor, 1, ""),
            event(signed_in, 1, ""),
            event(visitor, 1, ""),
            event("cy", 1, "device-1"),
            event(visitor, 1, ""),
            event("cy", 1, signed_in),
            event(visitor, 1, ""),
            event(signed_in, 1, visitor),
        ];
        super::name_the_page(&mut events);
        let ids: Vec<&str> = events.iter().map(|e| e.distinct_id.as_str()).collect();
        assert_eq!(ids[..6], [visitor, "ana", "ana", "ana", "bo", "bo"]);
        let left = [visitor, signed_in, visitor, "cy", visitor, "cy"];
        assert_eq!(ids[6..12], left);
        assert_eq!(ids[12..], [visitor, signed_in]);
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
        // Requests that find a new day at the same time share its salt, and one
        // that came just before midnight does not bring its day back.
        let at_once: Vec<String> = std::thread::scope(|s| {
            let one = || super::salt(&m, "2026-11-24");
            let all: Vec<_> = (0..8).map(|_| s.spawn(one)).collect();
            all.into_iter().map(|t| t.join().unwrap()).collect()
        });
        let s2 = super::salt(&m, "2026-11-24");
        assert!(at_once.iter().all(|s| *s == s2), "{at_once:?} {s2}");
        assert_eq!(super::salt(&m, "2026-11-23"), s2);
        assert_ne!(s1, s2);
        assert!(
            !m.setting("cookieless_salt")
                .ok()
                .flatten()
                .unwrap_or_default()
                .contains(&s1),
            "yesterday's salt is gone"
        );
        // The request only says that the log is to empty; the minute does it.
        assert_eq!(m.log_to_empty(), Some(0));
        super::empty_log(&m);
        assert_eq!(m.log_to_empty(), None);
        super::salt(&m, "2026-11-24");
        assert_eq!(m.log_to_empty(), None, "the same salt");
        // A clock that was wrong and is set back starts again.
        assert_ne!(super::salt(&m, "2026-11-01"), s2);
    }
}
