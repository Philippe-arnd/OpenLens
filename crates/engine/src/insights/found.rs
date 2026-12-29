//! The candidates of the board (#1149, D-218): every comparison made with
//! it, with both sizes and the uncertainty. They come from the rows the
//! board reads.
//!
//! Before 0.19 a rule picked some of them as cards. A ticket drafted or
//! recorded under a card's name still finds its comparison ([`kind_of`]):
//!
//! | Former card | Kind |
//! | --- | --- |
//! | `stick_driver`, `value_moment` | `retention` |
//! | `churn_point` | `last_place` |
//! | `role_blind_spot` | `role_use` |
//! | `release_regression` | `release_errors` |
//! | `friction` (a feature rarely finished) | `finish` |
//! | `funnel_drop` | `funnel_step` |
//! | `flag_regression`, `flag_win` | `flag_errors`, `flag_value` |
//! | `slow_pages` | `vital` |
//! | `conversion_driver` | `conversion` |
//! | `friction` (recorded sessions) | `friction` |
//! | `unhappy` | `unhappy` |

use std::collections::{BTreeMap, HashMap};

use serde_json::{Map, Value};

use super::{FlagCohort, Funnel};
use crate::candidates::{Candidate, Group};
use crate::{Vital, int, text};

/// Every kind `insights` can list.
pub const KINDS: [&str; 14] = [
    "retention",
    "last_place",
    "role_use",
    "release_errors",
    "finish",
    "funnel_step",
    "flag_errors",
    "flag_value",
    "vital",
    "conversion",
    "friction",
    "unhappy",
    "route",
    "dependency",
];

/// The kinds that compare people: left out with a solo audience (#1002,
/// D-160), where they would compare one person with another.
pub const PEOPLE: [&str; 6] = [
    "retention",
    "last_place",
    "role_use",
    "finish",
    "funnel_step",
    "conversion",
];

/// The repetitions compared in a first week.
const TIMES: [i64; 4] = [1, 2, 3, 5];

/// Today's kind of `kind` on `subject`: a card's name from before 0.19 (an
/// action or a ticket recorded then) gives the kind that replaced it, with
/// the same subject. Any other word is given back.
#[must_use]
pub fn kind_of<'a>(kind: &'a str, subject: &str) -> &'a str {
    match kind {
        "stick_driver" | "value_moment" => "retention",
        "churn_point" => "last_place",
        "role_blind_spot" => "role_use",
        "release_regression" => "release_errors",
        "funnel_drop" => "funnel_step",
        "flag_regression" => "flag_errors",
        "flag_win" => "flag_value",
        "slow_pages" => "vital",
        "conversion_driver" => "conversion",
        // A friction names a page and maybe an element; the card on a
        // feature rarely finished named the feature alone.
        "friction"
            if !subject.starts_with('/')
                && !subject.contains(':')
                && subject != crate::frictions::BEFORE_FIRST_PAGE =>
        {
            "finish"
        }
        _ => kind,
    }
}

type Row = Map<String, Value>;

/// The rows of each feature. A large map has thousands of rows here: they
/// are read once, not once per feature.
fn by_feature(rows: &[Row]) -> BTreeMap<String, Vec<&Row>> {
    let mut out: BTreeMap<String, Vec<&Row>> = BTreeMap::new();
    for r in rows {
        if let Some(f) = text(r, "feature") {
            out.entry(f).or_default().push(r);
        }
    }
    out
}

/// Of the `all` people old enough to judge, `kept` of whom stayed: those
/// who used a feature once, twice, three or five times in their first
/// week, against the others. `early` has the users and those who stayed
/// per feature and number of uses.
pub(super) fn retention(early: &[Row], all: i64, kept: i64) -> Vec<Candidate> {
    let mut out = Vec::new();
    for (f, rows) in by_feature(early) {
        for k in TIMES {
            let (with, kept_with) = rows
                .iter()
                .filter(|r| int(r, "bucket") >= k)
                .fold((0, 0), |(u, s), r| {
                    (u + int(r, "users"), s + int(r, "kept"))
                });
            let who = if k == 1 {
                format!("used {f} in their first week")
            } else {
                format!("used {f} {k} times or more in their first week")
            };
            out.extend(Candidate::shares(
                "retention",
                f.clone(),
                "still active in the churn window",
                (&who, kept_with, with),
                ("the others", kept - kept_with, all - with),
            ));
        }
    }
    out
}

/// Where the people who left were last seen, against how many of everyone
/// ever go there. The first are part of the second and being last seen is
/// not a visit, so no p-value.
pub(super) fn last_place(churned: &[Row], left: i64, reach: &[Row]) -> Vec<Candidate> {
    let everyone = reach.first().map_or(0, |r| int(r, "everyone"));
    churned
        .iter()
        .filter_map(|r| {
            let place = text(r, "place")?;
            let visits = reach
                .iter()
                .find(|x| text(x, "place").as_deref() == Some(place.as_str()))
                .map_or(0, |x| int(x, "users"));
            Candidate::shares(
                "last_place",
                place,
                "last seen there, against ever went there",
                ("people who left, last seen there", int(r, "users"), left),
                ("everyone, ever there", visits, everyone),
            )
            .map(Candidate::untested)
        })
        .collect()
}

/// Each role against the other users, per feature. `roles` has the users
/// per role and feature, `totals` the users per role. The raw values no
/// role of the map matches are the map's role gaps, not roles.
pub(super) fn role_use(roles: &[Row], totals: &[(String, i64)]) -> Vec<Candidate> {
    let all: i64 = totals.iter().map(|(_, n)| n).sum();
    let mut out = Vec::new();
    for (f, rows) in by_feature(roles) {
        let users: HashMap<String, i64> = rows
            .iter()
            .filter_map(|r| Some((text(r, "role")?, int(r, "users"))))
            .collect();
        let used = |role: &str| users.get(role).copied().unwrap_or(0);
        let overall: i64 = totals.iter().map(|(r, _)| used(r)).sum();
        for (role, n) in totals {
            if role.starts_with("unmatched:") {
                continue;
            }
            let mine = used(role);
            out.extend(Candidate::shares(
                "role_use",
                format!("{role}:{f}"),
                format!("used {f} in 30 days"),
                (role, mine, *n),
                ("the other users", overall - mine, all - n),
            ));
        }
    }
    out
}

/// The newest release against the one before: sessions with an error.
pub(super) fn release(rows: &[Row]) -> Option<Candidate> {
    let [new, old] = rows else {
        return None;
    };
    let (name, before) = (text(new, "release")?, text(old, "release")?);
    Candidate::shares(
        "release_errors",
        name.clone(),
        "sessions with an error",
        (&name, int(new, "bad"), int(new, "sessions")),
        (&before, int(old, "bad"), int(old, "sessions")),
    )
}

/// The people who started each feature with a success event, and those of
/// them who reached it.
pub(super) fn finish(rows: &[Row], successes: &[(String, String)]) -> Vec<Candidate> {
    rows.iter()
        .filter_map(|r| {
            let f = text(r, "feature")?;
            if !successes.iter().any(|(k, _)| *k == f) {
                return None;
            }
            Candidate::step(
                "finish",
                f,
                "people who reached its success event, in 30 days",
                ("started it", int(r, "started")),
                ("reached its success event", int(r, "succeeded")),
            )
        })
        .collect()
}

/// Every step of the funnels against the step before.
pub(crate) fn funnel_steps(funnels: &[Funnel]) -> Vec<Candidate> {
    funnels
        .iter()
        .flat_map(|f| {
            f.steps.windows(2).filter_map(move |w| match w {
                [from, to] => Candidate::step(
                    "funnel_step",
                    format!("{}:{}", f.feature, to.event),
                    "people who went on to the next step, within a day of starting",
                    (&from.event, from.user_days),
                    (&to.event, to.user_days),
                ),
                _ => None,
            })
        })
        .collect()
}

/// Each flag's sessions against the others: those with an error, and the
/// value number (D-165).
pub(crate) fn flags(cohorts: &[FlagCohort]) -> Vec<Candidate> {
    let mut out = Vec::new();
    for c in cohorts {
        let (w, o) = (&c.with, &c.without);
        let bad = |s: &super::CohortStats| (s.error_rate * s.sessions as f64).round() as i64;
        out.extend(Candidate::shares(
            "flag_errors",
            c.flag.clone(),
            "sessions with an error",
            ("the flag on", bad(w), w.sessions),
            ("the others", bad(o), o.sessions),
        ));
        out.extend(Candidate::shares(
            "flag_value",
            c.flag.clone(),
            if w.value.completion {
                "tasks started that were completed"
            } else {
                "sessions with a completed task"
            },
            ("the flag on", w.value.completed, w.value.started),
            ("the others", o.value.completed, o.value.started),
        ));
    }
    out
}

/// Each Web Vital's p75 against the public limit above which it is poor.
pub(crate) fn vitals(vitals: &[Vital]) -> Vec<Candidate> {
    vitals
        .iter()
        .filter(|v| v.samples > 0)
        .filter_map(|v| {
            let g = crate::vitals_guide(&v.name)?;
            Some(Candidate::values(
                "vital",
                v.name.clone(),
                "p75 over 7 days, against the public limit of poor",
                if v.name == "CLS" { "score" } else { "ms" },
                Group {
                    who: "measurements".to_owned(),
                    value: v.p75,
                    n: v.samples,
                },
                Group {
                    who: "the limit of poor".to_owned(),
                    value: g.poor,
                    n: 0,
                },
            ))
        })
        .collect()
}

/// The free users who used each feature in their first week against those
/// who did not: how many moved to a paid plan. `early` is per feature
/// (feature, users, converted), of `all` free users, `converted` of whom
/// moved.
pub(crate) fn conversion(all: i64, converted: i64, early: &[(String, i64, i64)]) -> Vec<Candidate> {
    early
        .iter()
        .filter_map(|(f, with, moved)| {
            Candidate::shares(
                "conversion",
                f.clone(),
                "free users who moved to a paid plan within 30 days",
                (&format!("used {f} in their first week"), *moved, *with),
                ("the others", converted - moved, all - with),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::candidates::{Compared, MAX_LIMIT, Pick, pick};
    use serde_json::json;

    fn row(v: Value) -> Row {
        v.as_object().cloned().unwrap()
    }

    fn found(all: Vec<Candidate>, f: &Pick) -> Vec<Candidate> {
        let f = Pick {
            limit: Some(MAX_LIMIT),
            ..f.clone()
        };
        pick(Compared::of(all), &f).candidates
    }

    /// The former cards, found again with their former limits as filters
    /// (#1149): 8 people a side, and the gap each card needed.
    #[test]
    fn the_former_cards_are_found_with_their_limits_as_filters() {
        let limits = |kind: &str, gap: f64| Pick {
            kind: Some(kind.to_owned()),
            min_size: Some(8),
            min_difference: Some(gap),
            ..Pick::default()
        };
        // Stick driver and value moment: 45 of 50 stay, against 10 of 50.
        let early = [
            row(json!({"feature": "invite", "bucket": 1, "users": 20, "kept": 16})),
            row(json!({"feature": "invite", "bucket": 3, "users": 30, "kept": 29})),
            row(json!({"feature": "rare", "bucket": 1, "users": 2, "kept": 2})),
        ];
        let all = retention(&early, 100, 55);
        assert!(all.iter().any(|c| c.subject == "rare"), "{all:?}");
        let got = found(all, &limits("retention", 0.1));
        assert!(got.iter().all(|c| c.subject == "invite"), "{got:?}");
        assert!(got.iter().any(|c| c.a.n == 50 && c.b.n == 50), "{got:?}");
        assert!(
            got.iter()
                .any(|c| c.a.who.contains("3 times") && c.a.n == 30)
        );

        // Churn point: 30% of 40 who left, 10% of everyone ever goes there.
        let got = found(
            last_place(
                &[row(json!({"place": "billing", "users": 12}))],
                40,
                &[row(
                    json!({"place": "billing", "users": 20, "everyone": 200}),
                )],
            ),
            &limits("last_place", 0.05),
        );
        assert_eq!(got.len(), 1);
        assert!(got[0].p.is_none() && got[0].a.value >= 0.25, "{got:?}");

        // Role blind spot: 1 of 40 viewers, 30 of 60 of the others.
        let roles = [
            row(json!({"role": "viewer", "feature": "export", "users": 1})),
            row(json!({"role": "admin", "feature": "export", "users": 30})),
        ];
        let totals = [
            ("viewer".to_owned(), 40),
            ("admin".to_owned(), 60),
            ("unmatched:x".to_owned(), 3),
        ];
        let got = found(role_use(&roles, &totals), &limits("role_use", 0.24));
        assert!(got.iter().any(|c| c.subject == "viewer:export"));
        assert!(got.iter().all(|c| !c.subject.starts_with("unmatched:")));

        // A release with more errors.
        let new = row(json!({"release": "2", "sessions": 200, "bad": 40}));
        let old = row(json!({"release": "1", "sessions": 200, "bad": 10}));
        let c = release(&[new.clone(), old]).unwrap();
        assert!((c.difference.unwrap() - 0.15).abs() < 1e-9 && c.p.unwrap() < 0.05);
        assert!(release(&[new]).is_none());

        // Friction: 6 of 20 finish. A drop of 40% at a step.
        let fr = [row(
            json!({"feature": "pay", "started": 20, "succeeded": 6}),
        )];
        let ok = [("pay".to_owned(), "paid".to_owned())];
        assert_eq!(found(finish(&fr, &ok), &limits("finish", 0.5)).len(), 1);
        assert!(finish(&fr, &[]).is_empty());
        let step = |event: &str, users: i64| super::super::FunnelStep {
            event: event.to_owned(),
            users,
            user_days: users,
            conversion: 0.0,
            median_secs: 0.0,
        };
        let f = Funnel {
            feature: "pay".to_owned(),
            steps: vec![step("cart", 50), step("card", 45), step("paid", 20)],
        };
        let got = found(funnel_steps(&[f]), &limits("funnel_step", 0.4));
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].subject, "pay:paid");

        // Conversion: 30 of 60 against 10 of 140.
        let early = [("invite".to_owned(), 60, 30)];
        let got = found(conversion(200, 40, &early), &limits("conversion", 0.1));
        assert_eq!((got[0].a.n, got[0].b.n), (60, 140));

        // A slow vital: over the limit.
        let v = Vital {
            name: "LCP".to_owned(),
            p75: 5_000.0,
            rating: "poor".to_owned(),
            samples: 9,
        };
        let got = found(vitals(&[v]), &limits("vital", 0.0));
        assert!(
            got[0].difference.unwrap() > 0.0 && got[0].size() == 9,
            "{got:?}"
        );
    }

    /// 500 features used by 50 roles: the rows were read again for each
    /// feature and role, which took minutes.
    #[test]
    fn each_role_of_a_large_map_is_compared_with_its_own_numbers() {
        let rows: Vec<Row> = (0..500)
            .flat_map(|f| (0..50).map(move |r| (f, r)))
            .map(|(f, r)| {
                row(json!({"role": format!("r{r}"), "feature": format!("f{f}"), "users": r + 1}))
            })
            .collect();
        let totals: Vec<(String, i64)> = (0..50).map(|r| (format!("r{r}"), 100)).collect();
        let all = role_use(&rows, &totals);
        assert_eq!(all.len(), 500 * 50);
        let c = all.iter().find(|c| c.subject == "r9:f123").unwrap();
        // 10 of the 100 people of the role, and the 1,275 users less them.
        assert_eq!((c.a.n, c.b.n), (100, 4_900));
        assert!((c.a.value - 0.1).abs() < 1e-9, "{c:?}");
        assert!((c.b.value - 1_265.0 / 4_900.0).abs() < 1e-9, "{c:?}");
    }

    #[test]
    fn a_flag_gives_its_errors_and_its_value_whatever_the_sample() {
        let side = |sessions: i64, error_rate: f64, done: i64| super::super::CohortStats {
            users: 3,
            sessions,
            error_rate,
            value: crate::TaskValue::new(sessions, done, false),
            ..super::super::CohortStats::default()
        };
        let c = FlagCohort {
            flag: "new-nav".to_owned(),
            with: side(10, 0.2, 5),
            without: side(40, 0.05, 30),
            p_errors: None,
            p_tasks: None,
            p_value: None,
        };
        let got = flags(&[c]);
        assert_eq!(got.len(), 2);
        assert!((got[0].difference.unwrap() - 0.15).abs() < 1e-9, "{got:?}");
        assert!((got[1].difference.unwrap() + 0.25).abs() < 1e-9, "{got:?}");
        assert!(got.iter().all(|c| c.size() == 10 && c.interval.is_some()));
    }

    #[test]
    fn a_card_from_before_0_19_names_the_comparison_that_replaced_it() {
        for (card, subject, kind) in [
            ("stick_driver", "invite", "retention"),
            ("value_moment", "invite", "retention"),
            ("churn_point", "billing", "last_place"),
            ("role_blind_spot", "viewer:export", "role_use"),
            ("release_regression", "2", "release_errors"),
            ("friction", "checkout", "finish"),
            ("funnel_drop", "pay:paid", "funnel_step"),
            ("flag_regression", "new-nav", "flag_errors"),
            ("flag_win", "new-nav", "flag_value"),
            ("slow_pages", "LCP", "vital"),
            ("conversion_driver", "invite", "conversion"),
        ] {
            assert_eq!(kind_of(card, subject), kind, "{card}");
            assert!(KINDS.contains(&kind), "{kind}");
        }
        // A friction of the recordings stays one, and so does every kind.
        for subject in ["/notes:Help", "/notes", "before first page view"] {
            assert_eq!(kind_of("friction", subject), "friction", "{subject}");
        }
        assert!(KINDS.iter().all(|k| kind_of(k, "/a:b") == *k));
        assert_eq!(kind_of("nothing", "x"), "nothing");
    }

    #[test]
    fn every_kind_that_compares_people_is_a_kind() {
        assert!(PEOPLE.iter().all(|k| KINDS.contains(k)));
    }
}
