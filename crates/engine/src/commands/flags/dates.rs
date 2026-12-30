//! What is remembered of a flag beside what it says (#1396, D-412): when it
//! was first on, when it was last switched, and since when everyone gets it.
//! [`super::change`] writes them with the flag, for every way to change one.

use chrono::{DateTime, SecondsFormat, Utc};
use openlens_flags::Flag;
use openlens_meta::FlagDates;
use serde::Serialize;

/// The dates of a flag as they are listed (RFC 3339, UTC). A flag from
/// before 0.21 has none until it changes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Dates {
    /// When it was first on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_on_at: Option<String>,
    /// It has never been on. Absent when that is not known.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub never_on: bool,
    /// When it was made, or last switched on or off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub switched_at: Option<String>,
    /// Since when everyone gets it: it is on, at 100%, and leaves nobody
    /// out. Absent when it does not reach everyone, or since when is not
    /// known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub everyone_since: Option<String>,
}

/// [`FlagDates::first_on`] of a flag that was never on.
const NEVER: i64 = 0;

impl Dates {
    /// The dates `kept` of the flag `f`.
    #[must_use]
    pub fn of(f: &Flag, kept: FlagDates) -> Self {
        let day = |at: Option<i64>| {
            let at = DateTime::<Utc>::from_timestamp(at.filter(|at| *at != NEVER)?, 0)?;
            Some(at.to_rfc3339_opts(SecondsFormat::Secs, true))
        };
        Self {
            first_on_at: day(kept.first_on),
            never_on: kept.first_on == Some(NEVER) && !f.enabled,
            switched_at: day(kept.switched),
            // A version from before 0.21 changes a flag without its dates.
            everyone_since: day(kept.everyone).filter(|_| f.for_everyone()),
        }
    }
}

/// What to keep of a flag that is now `now`, changed `at` this time (Unix
/// seconds). `was` is what it said and what was kept, none for a new flag; a
/// flag that could not be read has no [`Flag`], and nothing is known of it.
pub(super) fn next(was: Option<(Option<&Flag>, FlagDates)>, now: &Flag, at: i64) -> FlagDates {
    let Some((was, kept)) = was else {
        return FlagDates {
            first_on: Some(if now.enabled { at } else { NEVER }),
            switched: Some(at),
            everyone: now.for_everyone().then_some(at),
        };
    };
    let Some(was) = was else {
        return FlagDates::default();
    };
    FlagDates {
        first_on: match kept.first_on {
            Some(NEVER) if now.enabled => Some(at),
            known => known,
        },
        switched: if was.enabled == now.enabled {
            kept.switched
        } else {
            Some(at)
        },
        everyone: match (was.for_everyone(), now.for_everyone()) {
            (_, false) => None,
            (true, true) => kept.everyone,
            (false, true) => Some(at),
        },
    }
}

/// The change in words, for the change history: the key, then the state and
/// the percentage when they are new. The key alone for another change.
pub(super) fn said(was: Option<&Flag>, now: &Flag) -> String {
    let state = |f: &Flag| if f.enabled { "on" } else { "off" };
    let mut parts = Vec::new();
    match was {
        None => parts.push(format!("{}, {}%", state(now), now.rollout)),
        Some(was) => {
            if was.enabled != now.enabled {
                parts.push(format!("{} to {}", state(was), state(now)));
            }
            if was.rollout != now.rollout {
                parts.push(format!("{}% to {}%", was.rollout, now.rollout));
            }
        }
    }
    if parts.is_empty() {
        now.key.clone()
    } else {
        format!("{}: {}", now.key, parts.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::flags;
    use openlens_meta::Meta;

    fn flag(enabled: bool, rollout: u8) -> Flag {
        serde_json::from_value(
            serde_json::json!({"key": "new", "enabled": enabled, "rollout": rollout}),
        )
        .unwrap()
    }

    #[test]
    fn everyone_since_follows_the_rollout() {
        let half = next(None, &flag(true, 50), 10);
        assert_eq!((half.first_on, half.everyone), (Some(10), None));
        let step = |from: &Flag, kept, to: &Flag, at| next(Some((Some(from), kept)), to, at);
        let all = step(&flag(true, 50), half, &flag(true, 100), 20);
        assert_eq!((all.everyone, all.switched), (Some(20), Some(10)));
        let mut told = flag(true, 100);
        told.description = "For the team".into();
        assert_eq!(step(&flag(true, 100), all, &told, 30), all);
        let back = step(&told, all, &flag(true, 50), 40);
        assert_eq!((back.everyone, back.first_on), (None, Some(10)));
        // Everyone means that nobody is left out.
        for left in [
            serde_json::json!({"roles": ["admin"]}),
            serde_json::json!({"users": ["ann"]}),
            serde_json::json!({"holdout": 10}),
            serde_json::json!({"rules": [{"property": "plan", "op": "in", "values": ["pro"]}]}),
        ] {
            let mut f = serde_json::to_value(flag(true, 100)).unwrap();
            for (k, v) in left.as_object().unwrap() {
                f[k] = v.clone();
            }
            let f: Flag = serde_json::from_value(f).unwrap();
            assert_eq!(step(&flag(true, 100), all, &f, 50).everyone, None, "{left}");
        }
    }

    #[test]
    fn a_flag_that_is_off_was_never_on_until_it_is() {
        let new = next(None, &flag(false, 100), 10);
        assert!(Dates::of(&flag(false, 100), new).never_on);
        assert_eq!(Dates::of(&flag(false, 100), new).first_on_at, None);
        let on = next(Some((Some(&flag(false, 100)), new)), &flag(true, 100), 20);
        let d = Dates::of(&flag(true, 100), on);
        assert_eq!(d.first_on_at.as_deref(), Some("1970-01-01T00:00:20Z"));
        assert_eq!((d.never_on, d.first_on_at), (false, d.everyone_since));
    }

    /// A flag from before the update: no date is made up, and one of a later
    /// change is kept.
    #[test]
    fn an_old_flag_has_no_date_until_it_changes() {
        let meta = Meta::in_memory().unwrap();
        let old = flag(true, 100);
        let json = serde_json::to_string(&old).unwrap();
        meta.save_flag("p", "new", &json).unwrap();
        let dates = || {
            let all = meta.flags_dated("p").unwrap();
            Dates::of(&serde_json::from_str(&all[0].0).unwrap(), all[0].1)
        };
        assert_eq!(dates(), Dates::default());
        let mut told = old.clone();
        told.description = "For the team".into();
        flags::save(&meta, "p", &told, None).unwrap();
        assert_eq!(dates(), Dates::default());
        flags::save(&meta, "p", &flag(false, 100), None).unwrap();
        flags::save(&meta, "p", &flag(true, 100), None).unwrap();
        let now = dates();
        assert!(now.everyone_since.is_some() && now.switched_at.is_some());
        assert_eq!(now.first_on_at, None, "it was on before, nobody knows when");
        assert!(!now.never_on);
        // What the flag says stays on its own.
        assert!(!meta.flags("p").unwrap()[0].contains("since"));
    }

    #[test]
    fn the_history_says_the_state_and_the_percentage() {
        let (was, now) = (flag(false, 50), flag(true, 100));
        assert_eq!(said(None, &was), "new: off, 50%");
        assert_eq!(said(Some(&was), &now), "new: off to on, 50% to 100%");
        assert_eq!(said(Some(&now), &now), "new");
    }
}
