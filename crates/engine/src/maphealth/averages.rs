//! With anonymous users, map health counts each person once a day and takes
//! its shares and its statuses from that: nothing is rounded there. The
//! numbers of people it shows are the average of the days (#1234, D-322).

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
    for r in &mut h.ladder {
        r.from_users = of(u, r.from_users);
        r.reached = of(u, r.reached);
        r.skipped = of(u, r.skipped);
    }
}
