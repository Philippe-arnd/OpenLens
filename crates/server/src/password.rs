//! Email + password sign-in (#428). The admin token stays the recovery
//! path: it always works on the login page, whatever the passwords.
//!
//! - Hashes are Argon2id (RustCrypto `argon2`, default parameters: 19 MiB,
//!   2 passes), a random 16-byte salt each, stored as a PHC string.
//! - A wrong password, an unknown email, a disabled account or one with no
//!   password all get the same answer after the same delay, and all run one
//!   Argon2 verification ([`check_account`]: a fixed dummy hash stands in
//!   for a missing one), so the time taken tells nothing about the account.
//! - Failures slow the next attempt down instead of locking the account
//!   (no one can lock someone else out): after [`FREE_FAILS`] failures for one
//!   email within [`WINDOW`], each attempt waits [`backoff`] first, then
//!   the checks for one email run one at a time, in turn: attempts queue,
//!   none is refused because another is running, so flooding an email
//!   cannot shut its owner out (SEC-F). One client address gets at most
//!   [`MAX_IP_FAILS`] failures per window, whatever the emails; wrong admin
//!   and API tokens count against the same budget ([`address_failed`]).
//! - At most [`MAX_ARGON2`] hashes or checks run at once (19 MiB each).
//! - The counters live in memory: a restart clears them (one pod).
//! - Changing a password signs out that user's other sessions: a session
//!   issued before `password_at` is refused ([`crate::auth::viewer`]).
//! - `OPENLENS_PASSWORD_LOGIN=off` turns it off (SSO-only installs).

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use argon2::password_hash::{PasswordHash, SaltString};
use argon2::{Argon2, PasswordHasher, PasswordVerifier};

/// Failures per email before attempts slow down.
pub(crate) const FREE_FAILS: u32 = 3;
/// Failures one client address may make within [`WINDOW`].
pub(crate) const MAX_IP_FAILS: u32 = 30;
/// The failure window.
pub(crate) const WINDOW: Duration = Duration::from_secs(15 * 60);
/// Shortest password accepted.
pub(crate) const MIN_LEN: usize = 12;

/// Is password sign-in on?
pub(crate) fn enabled() -> bool {
    !std::env::var("OPENLENS_PASSWORD_LOGIN").is_ok_and(|v| v.trim() == "off")
}

/// Argon2 runs at once, whatever the callers: each takes 19 MiB, so a
/// burst of sign-ins cannot take the server's memory (SEC-F). The others
/// wait their turn on the blocking pool.
pub(crate) const MAX_ARGON2: u32 = 4;

static RUNNING: Mutex<u32> = Mutex::new(0);
static FREED: Condvar = Condvar::new();
#[cfg(test)]
static PEAK: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

fn running() -> MutexGuard<'static, u32> {
    RUNNING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A place among the [`MAX_ARGON2`] running Argon2 computations, given
/// back when dropped.
struct Turn;

impl Turn {
    /// Wait for a place (blocking).
    fn take() -> Turn {
        let mut n = running();
        while *n >= MAX_ARGON2 {
            n = FREED
                .wait(n)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        *n += 1;
        #[cfg(test)]
        PEAK.fetch_max(*n, std::sync::atomic::Ordering::Relaxed);
        Turn
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let mut n = running();
        *n = n.saturating_sub(1);
        FREED.notify_one();
    }
}

/// Hash a password (blocking: about 50 ms).
pub(crate) fn hash(password: &str) -> Result<String, String> {
    let salt = SaltString::encode_b64(&rand::random::<[u8; 16]>()).map_err(|e| e.to_string())?;
    let _turn = Turn::take();
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| e.to_string())
}

thread_local! {
    /// Argon2 verifications run on this thread (tests check that every
    /// sign-in path runs one).
    static RUNS: Cell<u64> = const { Cell::new(0) };
}

/// Does `password` match the stored hash (blocking)?
pub(crate) fn verify(stored: &str, password: &str) -> bool {
    PasswordHash::new(stored).is_ok_and(|h| {
        RUNS.with(|r| r.set(r.get().saturating_add(1)));
        let _turn = Turn::take();
        Argon2::default()
            .verify_password(password.as_bytes(), &h)
            .is_ok()
    })
}

/// A hash of a random password, with the same parameters as real ones,
/// made once: what a sign-in for a missing account or password is checked
/// against, so it costs the same time as a real one.
fn dummy_hash() -> Option<&'static str> {
    static DUMMY: OnceLock<Option<String>> = OnceLock::new();
    DUMMY
        .get_or_init(|| hash(&format!("{:?}", rand::random::<[u8; 16]>())).ok())
        .as_deref()
}

/// The active account with this email and password, if any (blocking).
/// Whether the email is unknown, has no password or is disabled, one
/// Argon2 verification runs, so the time taken does not tell.
pub(crate) fn check_account(
    meta: &openlens_meta::Meta,
    email: &str,
    password: &str,
) -> Option<openlens_meta::User> {
    let user = meta.user_by_email(email).ok().flatten();
    let stored = user
        .as_ref()
        .and_then(|u| meta.password_of(&u.id).ok().flatten())
        .map(|(h, _)| h);
    let ok = match stored.as_deref() {
        Some(h) => verify(h, password),
        None => {
            // Same cost, never a match.
            if let Some(dummy) = dummy_hash() {
                verify(dummy, password);
            }
            false
        }
    };
    user.filter(|u| ok && !u.disabled)
}

/// A few of the most used passwords, refused whatever their length.
const COMMON: &[&str] = &[
    "123456789012",
    "password1234",
    "passwordpassword",
    "qwertyuiop12",
    "111111111111",
    "azertyuiop12",
    "iloveyou1234",
    "administrator",
    "changeme1234",
    "letmein12345",
    "welcome12345",
    "openlens1234",
    "000000000000",
    "abcdefghijkl",
    "motdepasse12",
];

/// Why a new password is refused, if it is, and the form field at fault:
/// `password`, or `again` when the two differ (#683).
pub(crate) fn check_new(password: &str, again: &str) -> Result<(), (&'static str, &'static str)> {
    if password != again {
        return Err(("again", "The two passwords differ."));
    }
    if password.chars().count() < MIN_LEN {
        return Err((
            "password",
            "Use at least 12 characters (a few words work well).",
        ));
    }
    if password.len() > 200 {
        return Err(("password", "Use at most 200 characters."));
    }
    let lower = password.to_lowercase();
    let mut chars = lower.chars();
    let one_char = chars.next().is_some_and(|first| chars.all(|c| c == first));
    if COMMON.contains(&lower.as_str()) || one_char {
        return Err(("password", "That password is too common; pick another one."));
    }
    Ok(())
}

/// Failures per key (`e:<email>` or `ip:<address>`), the attempts for it
/// still running, and (for an email) the slot its checks take in turn.
struct Fails {
    n: u32,
    at: Instant,
    running: u32,
    slot: Arc<tokio::sync::Mutex<()>>,
}

impl Fails {
    fn new() -> Self {
        Fails {
            n: 0,
            at: Instant::now(),
            running: 0,
            slot: Arc::default(),
        }
    }
}

static FAILS: Mutex<Option<HashMap<String, Fails>>> = Mutex::new(None);

/// The longest an attempt waits for its email's slot, after its backoff.
/// A check holds the slot only while Argon2 runs (tens of milliseconds),
/// so only a flood of hundreds of attempts at once reaches it.
const SLOT_WAIT: Duration = Duration::from_secs(10);

/// The wait before an attempt after `n` failures: none for the first
/// [`FREE_FAILS`], then 1 s, 2 s, 4 s… up to 30 s.
pub(crate) fn backoff(n: u32) -> Duration {
    match n.checked_sub(FREE_FAILS) {
        None => Duration::ZERO,
        Some(k) => Duration::from_secs((1u64 << k.min(5)).min(30)),
    }
}

fn with<T>(f: impl FnOnce(&mut HashMap<String, Fails>) -> T) -> Option<T> {
    let mut g = FAILS.lock().ok()?;
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 10_000 {
        m.retain(|_, v| v.running > 0 || v.at.elapsed() < WINDOW);
    }
    Some(f(m))
}

/// The entry for `key`, its failures forgotten once the window is over.
fn entry(m: &mut HashMap<String, Fails>, key: String) -> &mut Fails {
    let v = m.entry(key).or_insert_with(Fails::new);
    if v.at.elapsed() >= WINDOW {
        v.n = 0;
    }
    v
}

/// One sign-in attempt for an email, from a client address (`None`: direct
/// local traffic, not limited per address). Hold it while checking the
/// password, then call [`Attempt::done`].
pub(crate) struct Attempt {
    email: String,
    ip: Option<String>,
    /// How long it waits before checking the password.
    wait: Duration,
    /// The email's slot, once taken: one check per email at a time.
    slot: Option<tokio::sync::OwnedMutexGuard<()>>,
    finished: bool,
}

impl Attempt {
    /// Start an attempt: wait out the email's backoff, then take its slot
    /// in turn. `None` only when this address used up its failures (or,
    /// past [`SLOT_WAIT`], under a flood): attempts by others for the same
    /// email queue with this one, they never shut it out (SEC-F).
    pub(crate) async fn begin(email: &str, ip: Option<&str>) -> Option<Attempt> {
        let (mut a, slot) = Self::reserve(email, ip)?;
        // The backoff runs before the slot is taken, so a slowed-down
        // attempt does not hold up the others.
        tokio::time::sleep(a.wait).await;
        a.slot = Some(
            tokio::time::timeout(SLOT_WAIT, slot.lock_owned())
                .await
                .ok()?,
        );
        Some(a)
    }

    /// Count the attempt as running (for the email and the address) and
    /// work out its wait; `None` when the address is over its budget.
    /// Running attempts count against the budget, so a burst cannot go
    /// past it before the failures are known.
    fn reserve(email: &str, ip: Option<&str>) -> Option<(Attempt, Arc<tokio::sync::Mutex<()>>)> {
        with(|m| {
            if let Some(ip) = ip {
                let v = entry(m, format!("ip:{ip}"));
                if v.n.saturating_add(v.running) >= MAX_IP_FAILS {
                    return None;
                }
                v.running += 1;
            }
            let v = entry(m, format!("e:{email}"));
            v.running += 1;
            Some((
                Attempt {
                    email: email.to_owned(),
                    ip: ip.map(str::to_owned),
                    wait: backoff(v.n),
                    slot: None,
                    finished: false,
                },
                v.slot.clone(),
            ))
        })
        .flatten()
    }

    /// This step passed but sign-in is not complete (the password was
    /// right, a second-factor code comes next, #440): free the email
    /// without forgetting its failures, so a known password cannot reset
    /// the slow-down on code guesses.
    pub(crate) fn keep(self) {
        // Dropping without `done` frees the email and counts nothing.
        drop(self);
    }

    /// The password was right (`true`: forget this email's failures) or
    /// wrong (`false`: count one for the email and the address).
    pub(crate) fn done(mut self, ok: bool) {
        self.finished = true;
        let (email, ip) = (format!("e:{}", self.email), self.ip.take());
        with(|m| {
            release(m, &email, ip.as_deref());
            if ok {
                if let Some(v) = m.get_mut(&email) {
                    v.n = 0;
                    if v.running == 0 {
                        m.remove(&email);
                    }
                }
                return;
            }
            let mut bump = |k: String| {
                let v = entry(m, k);
                v.n = v.n.saturating_add(1);
                v.at = Instant::now();
            };
            bump(email);
            if let Some(ip) = ip {
                bump(format!("ip:{ip}"));
            }
        });
    }
}

/// Has this client address used up its failures (wrong passwords, codes,
/// admin tokens and API bearer tokens alike, D-141)? `None` (direct local
/// traffic) never has.
pub(crate) fn address_blocked(ip: Option<&str>) -> bool {
    let Some(ip) = ip else {
        return false;
    };
    with(|m| {
        let v = entry(m, format!("ip:{ip}"));
        v.n.saturating_add(v.running) >= MAX_IP_FAILS
    })
    .unwrap_or(true)
}

/// Count one failure for this client address (a wrong admin or API token).
pub(crate) fn address_failed(ip: Option<&str>) {
    let Some(ip) = ip else {
        return;
    };
    with(|m| {
        let v = entry(m, format!("ip:{ip}"));
        v.n = v.n.saturating_add(1);
        v.at = Instant::now();
    });
}

/// An attempt for this email and address is over.
fn release(m: &mut HashMap<String, Fails>, email: &str, ip: Option<&str>) {
    if let Some(v) = m.get_mut(email) {
        v.running = v.running.saturating_sub(1);
    }
    if let Some(ip) = ip
        && let Some(v) = m.get_mut(&format!("ip:{ip}"))
    {
        v.running = v.running.saturating_sub(1);
    }
}

impl Drop for Attempt {
    /// An attempt dropped without [`Attempt::done`] (an error on the way)
    /// frees its email.
    fn drop(&mut self) {
        if !self.finished {
            let e = format!("e:{}", self.email);
            with(|m| release(m, &e, self.ip.as_deref()));
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn hashes_verify_and_never_hold_the_password() {
        let h = hash("correct horse battery").unwrap();
        assert!(h.starts_with("$argon2id$"));
        assert!(!h.contains("correct horse"));
        assert!(verify(&h, "correct horse battery"));
        assert!(!verify(&h, "correct horse batterz"));
        assert!(!verify("not a hash", "x"));
        assert_ne!(h, hash("correct horse battery").unwrap(), "salted");
    }

    #[test]
    fn unknown_or_passwordless_accounts_cost_one_verification_too() {
        let meta = openlens_meta::Meta::in_memory().unwrap();
        let runs = || RUNS.with(Cell::get);
        let pw = "violet tram seven";
        let start = runs();
        assert!(check_account(&meta, &addr("unk"), pw).is_none());
        let unknown = runs();
        assert!(unknown > start, "an unknown email runs a verification");
        let u = meta.upsert_user(&addr("acct"), "viewer", None).unwrap();
        assert!(check_account(&meta, &addr("acct"), pw).is_none());
        let no_password = runs();
        assert!(no_password > unknown, "so does an account with no password");
        meta.set_password_hash(&u.id, &hash(pw).unwrap(), 0)
            .unwrap();
        assert!(check_account(&meta, &addr("acct"), pw).is_some());
        meta.set_user_disabled(&u.id, true).unwrap();
        assert!(check_account(&meta, &addr("acct"), pw).is_none());
        assert!(runs() > no_password, "and a disabled account");
    }

    #[test]
    fn argon2_runs_a_few_at_a_time_whatever_the_callers() {
        let h = hash("violet tram seven").unwrap();
        let threads: Vec<_> = (0..4 * MAX_ARGON2)
            .map(|_| {
                let h = h.clone();
                std::thread::spawn(move || verify(&h, "violet tram seven"))
            })
            .collect();
        for t in threads {
            assert!(t.join().unwrap(), "every check still answers");
        }
        let peak = PEAK.load(std::sync::atomic::Ordering::Relaxed);
        assert!(peak <= MAX_ARGON2, "{peak} ran at once");
    }

    #[test]
    fn weak_or_mistyped_passwords_are_refused() {
        assert!(check_new("short", "short").is_err());
        // A mismatch is the second field's error, the rest the first's (#683).
        assert!(matches!(
            check_new("long enough pass", "long enough pasz"),
            Err(("again", _))
        ));
        assert!(matches!(check_new("short", "short"), Err(("password", _))));
        assert!(check_new("Password1234", "Password1234").is_err(), "common");
        assert!(check_new("aaaaaaaaaaaaaa", "aaaaaaaaaaaaaa").is_err());
        assert!(check_new("violet tram seven", "violet tram seven").is_ok());
    }

    /// A test address with this local part.
    fn addr(local: &str) -> String {
        format!("{local}@example.com")
    }

    /// The wait an attempt for `e` would get now (the attempt is dropped,
    /// counting nothing).
    fn wait_of(e: &str) -> Duration {
        Attempt::reserve(e, None).unwrap().0.wait
    }

    #[test]
    fn failures_slow_down_one_email_never_lock_it() {
        let e = &addr("slow");
        for i in 0..FREE_FAILS + 2 {
            assert_eq!(wait_of(e), backoff(i));
            Attempt::reserve(e, None).unwrap().0.done(false);
        }
        assert_eq!(backoff(FREE_FAILS), Duration::from_secs(1));
        assert_eq!(backoff(FREE_FAILS + 1), Duration::from_secs(2));
        assert_eq!(backoff(FREE_FAILS + 20), Duration::from_secs(30));
        // Still allowed (slowly), and a good sign-in forgets the failures.
        Attempt::reserve(e, None).unwrap().0.done(true);
        assert_eq!(wait_of(e), Duration::ZERO);
    }

    #[tokio::test]
    async fn a_flood_on_an_email_queues_its_owner_never_refuses_them() {
        const E: &str = concat!("flood", "@example.com"); // spawned tasks need a static address
        let e = E;
        // Someone else's attempt is running for this email...
        let first = Attempt::begin(e, Some("198.51.100.1")).await.unwrap();
        // ...and more of theirs, from many addresses, queue behind it.
        let flood: Vec<_> = (2..12)
            .map(|i| {
                tokio::spawn(async move {
                    if let Some(a) = Attempt::begin(e, Some(&format!("198.51.100.{i}"))).await {
                        a.done(false);
                    }
                })
            })
            .collect();
        // The owner's attempt waits its turn instead of being refused.
        let owner = tokio::spawn(async move {
            Attempt::begin(e, Some("192.0.2.1"))
                .await
                .map(|a| a.done(true))
        });
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
        assert!(!owner.is_finished(), "one check per email at a time");
        first.done(false);
        for f in flood {
            f.await.unwrap();
        }
        assert!(owner.await.unwrap().is_some(), "the owner's attempt ran");
    }

    #[test]
    fn wrong_tokens_use_up_the_same_address_budget() {
        let ip = Some("203.0.113.90");
        for _ in 0..MAX_IP_FAILS - 1 {
            address_failed(ip);
        }
        assert!(!address_blocked(ip));
        assert!(Attempt::reserve(&addr("tok"), ip).is_some());
        address_failed(ip);
        assert!(address_blocked(ip));
        assert!(Attempt::reserve(&addr("tok"), ip).is_none());
        assert!(!address_blocked(None), "local traffic is not limited");
    }

    #[test]
    fn one_address_has_a_failure_budget_across_emails() {
        let ip = Some("203.0.113.77");
        for i in 0..MAX_IP_FAILS {
            Attempt::reserve(&format!("ip-test-{i}@example.com"), ip)
                .unwrap()
                .0
                .done(false);
        }
        assert!(Attempt::reserve(&addr("budget"), ip).is_none());
        assert!(Attempt::reserve(&addr("budget"), Some("203.0.113.78")).is_some());
    }
}
