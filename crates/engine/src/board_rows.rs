//! The rows of the board's queries, made into its numbers.

use super::*;
use crate::ranges::Range;

/// The numbers of people that take long to count (D-266).
#[derive(Default)]
pub(crate) struct Month {
    pub(crate) mau: i64,
    pub(crate) known: i64,
    pub(crate) anonymous: i64,
    /// [`Users::everyone`].
    pub(crate) everyone: Option<i64>,
    /// Different people of the month: `mau` counts them, but for anonymous
    /// users.
    pub(crate) followed: i64,
    /// `mau` before the average: with anonymous users, each person once a
    /// day.
    pub(crate) days: i64,
}

impl Month {
    /// The headline numbers, with those of the day and the week. With
    /// anonymous users, `followed` are the people of the day measured in
    /// detail: how often people come back is known of them only.
    pub(crate) fn users(
        &self,
        dau: i64,
        wau: i64,
        followed: i64,
        daily: openlens_query::Daily,
    ) -> Users {
        // The users of the week are among those of the month, and these
        // among the known ones, which may have been counted earlier. Not so
        // the averages of anonymous users.
        let (mau, day, month) = if daily.on() {
            (self.mau, followed, self.followed.max(followed))
        } else {
            let mau = self.mau.max(wau);
            (mau, dau, mau)
        };
        Users {
            dau,
            wau,
            mau,
            stickiness: if month > 0 {
                day as f64 / month as f64
            } else {
                0.0
            },
            stickiness_range: Range::of(day, month),
            resurrected: None,
            anonymous: self.anonymous,
            everyone: self.everyone,
            known: self.known.max(month),
        }
    }
}

impl Board {
    /// The roles and the role gaps from their rows (`role`, `users`):
    /// every named role, one without a user included; the row without a
    /// role only when it has users.
    pub(crate) fn set_roles(&mut self, rows: &[Map<String, Value>]) {
        for r in rows {
            let role = text(r, "role");
            let users = int(r, "users");
            match role.as_deref().and_then(|v| v.strip_prefix("unmatched:")) {
                Some(raw) => self.role_gaps.push((raw.to_owned(), users)),
                None if role.is_some() || users > 0 => self.roles.push(RoleUsers { role, users }),
                None => {}
            }
        }
    }
}

/// The sessions block from its row.
pub(crate) fn sessions_of(r: &Map<String, Value>) -> Sessions {
    let user_days = int(r, "user_days").max(1) as f64;
    Sessions {
        count: int(r, "sessions"),
        avg_secs: float(r, "avg_secs"),
        bounce_rate: float(r, "bounce_rate"),
        bounce_rate_range: Range::of_share(float(r, "bounce_rate"), int(r, "sessions")),
        error_rate: float(r, "error_rate"),
        error_rate_range: Range::of_share(float(r, "error_rate"), int(r, "sessions")),
        tasks_per_user_day: int(r, "tasks") as f64 / user_days,
        tasks_per_session: int(r, "tasks") as f64 / int(r, "sessions").max(1) as f64,
        value: value_of(r),
    }
}

/// The value number of a sessions or releases row (D-165): task
/// completion when the row carries it (`started`, `completed`), else the
/// share of its sessions that are over (`ended`, D-252) with a completed
/// task (`with_task`).
pub(crate) fn value_of(r: &Map<String, Value>) -> TaskValue {
    if r.contains_key("started") {
        TaskValue::new(int(r, "started"), int(r, "completed"), true)
    } else {
        TaskValue::new(int(r, "ended"), int(r, "with_task"), false)
    }
}
