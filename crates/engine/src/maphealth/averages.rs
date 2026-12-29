//! With anonymous users, map health counts each person once a day and takes
//! its shares and its statuses from that: nothing is rounded there. The
//! numbers of people it shows are the average of the days (#1234, D-322).
//! The adoption ladder follows people from one feature to another: it counts
//! those measured in detail, once each (D-340).

use super::{MapHealth, Usage};
use crate::Span;

/// The last 30 days.
const NOW: Span = Span {
    start: 30 * 86_400,
    end: 0,
};
/// The 30 days before.
const BEFORE: Span = Span {
    start: 60 * 86_400,
    end: 30 * 86_400,
};

/// `n` users of the last 30 days, as shown.
pub(super) fn of(u: &Usage, n: i64) -> i64 {
    NOW.mean(u.daily, n)
}

/// With anonymous users, how many people measured in detail used the feature
/// `key` in the last 30 days: who the ladder counts. None without them.
pub(super) fn followed(u: &Usage, key: &str) -> Option<i64> {
    let of = || u.followed.get(key).copied().unwrap_or(0);
    u.daily.on().then(of)
}

/// Whom the ladder counts, after "users": nothing when it is everyone.
pub(super) fn who(u: &Usage) -> &'static str {
    if u.daily.on() {
        " who share detailed usage"
    } else {
        ""
    }
}

/// Every number of people of `h`, as shown. The shares stay.
pub(super) fn show(h: &mut MapHealth, u: &Usage) {
    for f in &mut h.features {
        f.user_days = f.users;
    }
    if !u.daily.on() {
        return;
    }
    for f in &mut h.features {
        f.users = of(u, f.users);
        f.success_users = of(u, f.success_users);
        f.prev_users = BEFORE.mean(u.daily, f.prev_users);
        f.prev_success_users = BEFORE.mean(u.daily, f.prev_success_users);
    }
    for a in &mut h.areas {
        a.users = of(u, a.users);
    }
}
