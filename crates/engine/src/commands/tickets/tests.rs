use chrono::NaiveDate;
use openlens_meta::Meta;

use super::hourly::{Issue, comment, keep, shipped};
use super::learning::{attach, read_old};
use super::measure::weeks;
use super::record::{Follow, fallback, follow, number_of, on_repo, record, valid_url};
use super::*;
use crate::findings::{Finding, Kind, NOT_ENOUGH, Number};

fn t(baseline: f64, n: i64, up: bool) -> Ticket {
    Ticket {
        fp: "f".into(),
        kind: "error".into(),
        subject: "s".into(),
        title: "t".into(),
        metric: Some("error_rate".into()),
        baseline: Some(baseline),
        baseline_n: n,
        target: None,
        up,
        created: "2026-11-01".into(),
        issue: None,
        closed: None,
        closed_at: None,
        dropped: None,
        shipped_in: None,
        outcome: None,
        concluded: None,
        seen_finding: None,
        commented: None,
        flag: None,
        method: None,
        recorded: false,
        after: None,
    }
}

fn d(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

/// A finding of an agent on the ticket `fp`, at its `version`.
fn said(id: i64, version: i64, fp: &str, conclusion: &str) -> Finding {
    let mut f = crate::findings::tests::on_release("1.0", conclusion, None);
    f.id = id;
    f.kind = Kind::Ticket;
    f.subject = fp.to_owned();
    f.versions_count = version;
    f.latest.author = "agent \"wiring\"".into();
    f.latest.said.numbers = vec![Number {
        days: Some("2026-12-10 to 2026-12-28".into()),
        ..Number::of("ticket", "Sessions with errors", 0.1)
    }];
    f
}

#[test]
fn the_learning_log_counts_conclusions_and_marks_what_openlens_judged() {
    let with = |w: &str| Ticket {
        outcome: Some((w.into(), "p = 0.01".into())),
        ..t(0.1, 1, false)
    };
    let mut all = vec![
        with(IMPROVED),
        with(WORSE),
        with("no effect"),
        with("no metric"),
        t(0.1, 1, false),
    ];
    read_old(&mut all);
    let l = Learning::of(&all);
    assert_eq!(l.inconclusive, 1, "no effect reads as inconclusive");
    assert_eq!((l.measured, l.judged_by_openlens), (3, 3));
    let old = all[0].concluded.as_ref().unwrap();
    assert_eq!((old.by.as_str(), old.kept), (OPENLENS, true));
    assert!(old.byline().contains("before 0.19"), "{}", old.byline());
    assert_eq!(all[0].outcome.as_ref().unwrap().1, "p = 0.01", "readable");
    assert!(all[4].concluded.is_none());
    // An author's conclusions count beside them, whatever the word.
    for (fp, word) in [("a", IMPROVED), ("b", NO_CHANGE), ("c", NOT_ENOUGH)] {
        let mut k = [Ticket {
            fp: fp.into(),
            ..t(0.1, 1, false)
        }];
        attach(&mut k, &[said(1, 1, fp, word)]);
        all.extend(k);
    }
    let l = Learning::of(&all);
    assert_eq!((l.improved, l.worse, l.inconclusive), (2, 1, 3));
    assert_eq!((l.measured, l.judged_by_openlens), (6, 3));
}

/// #1146: a ticket is concluded by a finding on it, with its author, day
/// and days measured; without one it has no outcome.
#[test]
fn only_a_finding_on_the_ticket_concludes_it() {
    let shipped = Ticket {
        shipped_in: Some("v2|2026-11-05".into()),
        ..t(0.2, 500, false)
    };
    let mut all = [shipped.clone()];
    attach(&mut all, &[said(4, 1, "another", IMPROVED)]);
    assert!(all[0].outcome.is_none() && all[0].concluded.is_none());
    attach(&mut all, &[said(5, 2, "f", IMPROVED)]);
    let c = all[0].concluded.as_ref().unwrap();
    assert_eq!(all[0].outcome.as_ref().unwrap().0, IMPROVED);
    assert_eq!((c.finding, c.kept), (Some((5, 2)), false));
    assert!(c.by.contains("wiring") && c.byline().contains("2026"));
    assert_eq!(c.days.as_deref(), Some("2026-12-10 to 2026-12-28"));
    // Recorded again after that finding: it is about the ticket before.
    let mut again = [Ticket {
        seen_finding: Some((5, 2)),
        ..shipped
    }];
    attach(&mut again, &[said(5, 2, "f", IMPROVED)]);
    assert!(again[0].outcome.is_none());
    attach(&mut again, &[said(5, 3, "f", WORSE)]);
    assert_eq!(again[0].outcome.as_ref().unwrap().0, WORSE, "revised since");
}

fn write_finding(meta: &Meta, p: &str, conclusion: &str) -> i64 {
    let v = openlens_meta::findings::FindingVersion {
        at: 1_798_400_000,
        author: "agent".into(),
        json: serde_json::json!({"conclusion": conclusion, "reason": "Errors halved."}).to_string(),
    };
    let about = openlens_meta::findings::FindingSubject {
        kind: "ticket",
        subject: "f",
        environment: "",
        alone: true,
    };
    match meta.record_finding(p, about, &v).unwrap() {
        openlens_meta::findings::Recorded::New(id) => id,
        other => panic!("{other:?}"),
    }
}

/// The finding stays the one place a conclusion lives: revised, the log
/// follows it; closed, what was learned stays; recorded again with another
/// issue, the ticket before keeps its conclusion and the new one has none.
#[test]
fn a_conclusion_is_read_from_its_finding_and_kept_for_the_ticket_before() {
    let (meta, p) = store();
    let today = d("2026-12-28");
    let a = (1, "https://tracker.example/1".to_owned());
    record(&meta, &p, draft_on("2026-12-01"), a.clone(), None, today).unwrap();
    let id = write_finding(&meta, &p, IMPROVED);
    let all = load(&meta, &p);
    assert_eq!(all[0].outcome.as_ref().unwrap().0, IMPROVED);
    save(&meta, &p, &all);
    let kept = super::stored(&meta, &p);
    assert!(kept[0].outcome.is_none() && kept[0].concluded.is_none());
    assert!(
        meta.close_finding(&p, id, 1_798_400_100, "agent", "Done.")
            .unwrap()
    );
    assert!(
        load(&meta, &p)[0].outcome.is_some(),
        "closed, still learned"
    );
    // The same issue, closed later: still the same ticket.
    let day = Some("2026-12-05".to_owned());
    record(&meta, &p, draft_on("2026-12-01"), a, day, today).unwrap();
    let all = load(&meta, &p);
    assert_eq!(all.len(), 1);
    assert!(all[0].closed.is_some() && all[0].outcome.is_some());
    // Another issue for the same finding of the board: a new attempt.
    let b = (2, "https://tracker.example/2".to_owned());
    record(&meta, &p, draft_on("2026-12-28"), b, None, today).unwrap();
    let all = load(&meta, &p);
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].outcome.as_ref().unwrap().0, IMPROVED);
    assert!(all[1].outcome.is_none(), "{:?}", all[1].concluded);
}

/// The weeks around a change shipped on Wednesday 2026-11-04.
fn around(before: &[f64], to: &str) -> Weeks {
    let monday = |i: i64| (d("2026-11-02") + chrono::Duration::weeks(i)).to_string();
    let n = before.len() as i64;
    let series: Vec<(String, f64)> = before
        .iter()
        .enumerate()
        .map(|(i, v)| (monday(i as i64 - n), *v))
        .chain([(monday(0), 130.0), (monday(1), 104.0), (monday(2), 170.0)])
        .collect();
    weeks(&series, Some(d("2026-11-04")), d(to))
}

#[test]
fn a_number_is_read_by_whole_weeks_against_the_weeks_before() {
    let w = around(&[100.0, 110.0, 90.0, 105.0], "2026-11-22");
    let sides: Vec<&str> = w.points.iter().map(|x| x.side).collect();
    assert_eq!(
        sides,
        [
            "before", "before", "before", "before", "during", "after", "after"
        ]
    );
    let outside: Vec<bool> = w.points.iter().map(|x| x.outside).collect();
    assert_eq!(outside, [false, false, false, false, false, false, true]);
    assert!(w.low < w.centre && w.centre < w.high && w.why.is_none());
    // The last week is not over: left out.
    assert_eq!(
        around(&[100.0, 110.0, 90.0, 105.0], "2026-11-20")
            .points
            .len(),
        6
    );
    // Too few weeks, or weeks that never move: numbers without limits.
    let short = around(&[100.0, 110.0, 90.0], "2026-11-22");
    assert!(short.high.is_none() && short.why.is_some_and(|w| w.contains("fewer than 4")));
    assert_eq!(short.points.len(), 6);
    let flat = around(&[100.0; 5], "2026-11-22");
    assert!(flat.high.is_none() && flat.why.is_some_and(|w| w.contains("nothing varied")));
}

/// The comment on the issue says who concluded, over which days, and
/// escapes what they wrote.
#[test]
fn the_comment_names_its_author_and_escapes_their_text() {
    let mut all = [Ticket {
        shipped_in: Some("v2|2026-11-05".into()),
        ..t(0.2, 500, false)
    }];
    assert!(
        comment(&all[0]).is_none(),
        "nothing concluded, nothing said"
    );
    let mut f = said(5, 1, "f", NO_CHANGE);
    let mut member = f.clone();
    member.latest.author = "Ada Lovelace".into();
    let mut theirs = all.clone();
    attach(&mut theirs, &[member]);
    let c = comment(&theirs[0]).unwrap();
    assert!(c.contains("a team member") && !c.contains("Ada"), "{c}");
    f.latest.said.reason = "See <img src=x> @team".into();
    attach(&mut all, &[f]);
    let c = comment(&all[0]).unwrap();
    assert!(c.starts_with("**OpenLens: no change**, by agent"), "{c}");
    assert!(
        c.contains("Shipped in v2.") && c.contains("Measured over 2026"),
        "{c}"
    );
    assert!(c.contains(r"\<img") && !c.contains("@team"), "{c}");
}

fn gh(api: &str) -> GitHub {
    GitHub {
        api: api.into(),
        repo: "acme/shop".into(),
        token: "t".into(),
    }
}

/// D-166: only an issue on the project's own repository, on GitHub's web
/// host for the configured API and with the same number, is read and
/// commented by the hourly pass; any other address is never written to.
#[test]
fn only_an_issue_on_the_projects_repository_is_read_and_commented() {
    let com = gh("https://api.github.com");
    let url = "https://github.com/Acme/Shop/issues/12";
    assert_eq!(number_of(url), 12);
    assert!(on_repo(url, &com, 12));
    assert!(on_repo(
        "https://github.com/acme/shop/issues/12/#top",
        &com,
        12
    ));
    let ghe = gh("https://ghe.example/api/v3");
    assert!(on_repo("https://ghe.example/acme/shop/issues/12", &ghe, 12));
    for (u, n) in [
        ("https://github.com/acme/shop/issues/12", 13),
        ("https://github.com/other/shop/issues/12", 12),
        ("https://github.com/acme/shopping/issues/12", 12),
        ("https://evil.example/acme/shop/issues/12", 12),
        ("https://github.com.evil.example/acme/shop/issues/12", 12),
        ("https://user@github.com/acme/shop/issues/12", 12),
        ("https://github.com/x/acme/shop/issues/12", 12),
        ("https://gitlab.example/acme/shop/-/issues/12", 0),
    ] {
        assert!(!on_repo(u, &com, n), "{u} #{n}");
    }
    assert!(!on_repo("https://github.com/acme/shop/issues/12", &ghe, 12));
    assert_eq!(number_of("https://tracker.example/browse/APP-12"), 0);
    assert!(!valid_url("javascript:alert(1)"));
    assert!(!valid_url("https://a.example/x y"));
}

fn issue(url: &str, recorded: bool) -> Ticket {
    Ticket {
        issue: Some((number_of(url), url.into())),
        recorded,
        ..t(0.1, 1, false)
    }
}

/// A ticket OpenLens filed before D-166 is followed by its number on the
/// configured repository, as before (renamed repository included), and
/// waits without one; an agent's GitHub issue that cannot be commented
/// waits for its comment; another tracker is followed from the agent.
#[test]
fn old_tickets_keep_their_repository_and_github_issues_wait_for_their_comment() {
    let com = gh("https://api.github.com");
    let old = issue("https://github.com/acme/old-name/issues/7", false);
    assert!(matches!(follow(&old, Some(&com)), Follow::GitHub(_)));
    assert!(matches!(follow(&old, None), Follow::Wait));
    let ours = issue("https://github.com/acme/shop/issues/7", true);
    assert!(matches!(follow(&ours, Some(&com)), Follow::GitHub(_)));
    assert!(matches!(follow(&ours, None), Follow::Wait));
    let elsewhere = issue("https://github.com/other/repo/issues/7", true);
    assert!(matches!(follow(&elsewhere, Some(&com)), Follow::Wait));
    let tracker = issue("https://tracker.example/browse/APP-7", true);
    assert!(matches!(follow(&tracker, Some(&com)), Follow::Agent));
    assert!(matches!(follow(&tracker, None), Follow::Agent));
}

fn store() -> (Meta, String) {
    let meta = Meta::in_memory().unwrap();
    let p = meta.create_project("shop", None).unwrap();
    (meta, p.id)
}

fn draft_on(day: &str) -> Draft {
    Draft {
        ticket: Ticket {
            created: day.into(),
            ..t(0.1, 1, false)
        },
        markdown: String::new(),
        app_outcomes: Vec::new(),
    }
}

/// `closed` lies between the ticket's day and today, which may be tomorrow
/// in UTC (next test); a new address or a new closing day forgets the
/// release found for the old one.
#[test]
fn recording_checks_the_closing_day_and_forgets_the_old_issues_release() {
    let (meta, p) = store();
    let today = d("2026-12-20");
    let a = (1, "https://tracker.example/1".to_owned());
    for bad in ["2026-11-30", "2026-12-22"] {
        let r = record(
            &meta,
            &p,
            draft_on("2026-12-01"),
            a.clone(),
            Some(bad.into()),
            today,
        );
        assert!(r.is_err(), "{bad}");
    }
    let t = record(
        &meta,
        &p,
        draft_on("2026-12-01"),
        a.clone(),
        Some("2026-12-05".into()),
        today,
    )
    .unwrap();
    assert!(t.recorded && t.closed.is_some());
    let mut all = load(&meta, &p);
    all[0].shipped_in = Some("v2|2026-12-06".into());
    save(&meta, &p, &all);
    // A new closing day: the release found for the old one is forgotten.
    let t = record(
        &meta,
        &p,
        draft_on("2026-12-01"),
        a.clone(),
        Some("2026-12-07".into()),
        today,
    )
    .unwrap();
    assert!(t.shipped_in.is_none() && t.closed.as_deref() == Some("2026-12-07"));
    let mut all = load(&meta, &p);
    all[0].shipped_in = Some("v2|2026-12-08".into());
    save(&meta, &p, &all);
    // Another issue: its closing day and release are its own.
    let b = (2, "https://tracker.example/2".to_owned());
    let t = record(&meta, &p, draft_on("2026-12-01"), b, None, today).unwrap();
    assert!(t.shipped_in.is_none() && t.closed.is_none());
    assert_eq!(load(&meta, &p).len(), 1, "one ticket for the finding");
}

/// #1188: an agent ahead of UTC closes an issue on a day UTC has not
/// reached. It is recorded as closed today, so a release of today ships it.
#[test]
fn an_issue_closed_on_the_local_day_ahead_of_utc_is_recorded_as_closed_today() {
    let (meta, p) = store();
    let today = d("2026-12-20");
    let close = |day: &str| {
        let issue = (1, "https://tracker.example/1".to_owned());
        record(
            &meta,
            &p,
            draft_on("2026-12-20"),
            issue,
            Some(day.into()),
            today,
        )
    };
    let t = close("2026-12-21").unwrap();
    assert_eq!(t.closed.as_deref(), Some("2026-12-20"));
    assert!(close("2026-12-22").is_err(), "no time zone is there yet");
}

/// Measured tickets do not count toward the limit: only those still
/// followed do.
#[test]
fn measured_tickets_leave_room_for_new_ones() {
    let (meta, p) = store();
    let measured: Vec<Ticket> = (0..MAX_TICKETS)
        .map(|i| Ticket {
            fp: format!("m{i}"),
            outcome: Some((IMPROVED.into(), String::new())),
            ..t(0.1, 1, false)
        })
        .collect();
    save(&meta, &p, &measured);
    let today = d("2026-12-20");
    let a = (1, "https://tracker.example/1".to_owned());
    assert!(record(&meta, &p, draft_on("2026-12-20"), a.clone(), None, today).is_ok());
    let open: Vec<Ticket> = (0..MAX_TICKETS)
        .map(|i| Ticket {
            fp: format!("o{i}"),
            ..t(0.1, 1, false)
        })
        .collect();
    save(&meta, &p, &open);
    assert!(record(&meta, &p, draft_on("2026-12-20"), a, None, today).is_err());
}

/// A finding that left the findings is recorded from its ticket still
/// followed, else from its proposal's draft (D-114's fallback).
#[test]
fn a_finding_gone_falls_back_to_its_ticket_or_its_proposal() {
    let followed = Ticket {
        fp: "f1".into(),
        title: "followed".into(),
        ..t(0.1, 1, false)
    };
    let measured = Ticket {
        fp: "f2".into(),
        outcome: Some((IMPROVED.into(), String::new())),
        ..t(0.1, 1, false)
    };
    let proposal = crate::commands::actions::Tracked {
        id: "f2".into(),
        finding: crate::commands::actions::Finding {
            kind: "error".into(),
            subject: "s".into(),
            title: "t".into(),
            evidence: Vec::new(),
            numbers: Vec::new(),
            links: Vec::new(),
            priority: None,
            written: None,
            app_outcomes: Vec::new(),
        },
        since: "2026-12-01".into(),
        proposed: Some(crate::commands::actions::Proposal {
            day: "2026-12-01".into(),
            note: String::new(),
            title: None,
            work: None,
            expected: None,
            removes: None,
            draft: Draft {
                ticket: Ticket {
                    title: "proposed".into(),
                    ..t(0.1, 1, false)
                },
                markdown: "md".into(),
                app_outcomes: Vec::new(),
            },
            reader: false,
            case: Default::default(),
        }),
        approved: None,
        dismissed: None,
        asked: None,
        last: None,
    };
    let tickets = [followed, measured];
    let props = [proposal];
    assert_eq!(
        fallback("f1", &tickets, &props).unwrap().ticket.title,
        "followed"
    );
    assert_eq!(
        fallback("f2", &tickets, &props).unwrap().ticket.title,
        "proposed"
    );
    assert!(fallback("f3", &tickets, &props).is_none());
}

/// The hourly pass waits for GitHub: what is recorded meanwhile stays, and
/// what the pass learned lands on its own ticket.
#[test]
fn a_ticket_recorded_during_the_hourly_pass_is_not_lost() {
    let (meta, p) = store();
    let today = d("2026-12-20");
    let issue = |n: u64| (n, format!("https://github.com/o/r/issues/{n}"));
    let mut read = record(&meta, &p, draft_on("2026-12-01"), issue(1), None, today).unwrap();
    // The pass read it; another finding is recorded before it is done.
    let mut other = draft_on("2026-12-20");
    other.ticket.fp = "other".into();
    record(&meta, &p, other, issue(2), None, today).unwrap();
    let was = read.clone();
    read.closed = Some("2026-12-10".into());
    read.shipped_in = Some("v2|2026-12-11".into());
    keep(&meta, &p, &was, &read).unwrap();
    let all = load(&meta, &p);
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].shipped_in.as_deref(), Some("v2|2026-12-11"));
    assert_eq!((&all[1].closed, &all[1].shipped_in), (&None, &None));
    // Recorded on another issue meanwhile: the old one's release is not its.
    record(&meta, &p, draft_on("2026-12-01"), issue(3), None, today).unwrap();
    keep(&meta, &p, &was, &read).unwrap();
    assert!(load(&meta, &p)[0].shipped_in.is_none());
}

/// What GitHub answers for an issue.
fn answer(v: serde_json::Value) -> Issue {
    Issue::of(&v)
}

/// D-278: a release seen earlier the same day did not ship what was closed
/// after it. A ticket with a day only, as 0.19.0 stored it, goes by the day.
#[test]
fn a_release_ships_an_issue_closed_before_it_was_seen() {
    let seen = |at: &str, name: &str| (at.to_owned(), name.to_owned());
    let releases = [
        seen("2026-12-11 08:00", "1.5"),
        seen("2026-12-10 09:00", "1.4"),
        seen("2026-12-09 09:00", "1.3"),
    ];
    let mut k = t(0.1, 1, false);
    assert!(shipped(&k, &releases).is_none(), "not closed");
    let closed = serde_json::json!({"state": "closed", "closed_at": "2026-12-10T16:00:00Z"});
    assert!(answer(closed).write_on(&mut k));
    assert_eq!(k.closed.as_deref(), Some("2026-12-10"));
    assert_eq!(shipped(&k, &releases).as_deref(), Some("1.5|2026-12-11"));
    // The same moment written in another zone.
    k.closed_at = Some("2026-12-10T10:00:00+02:00".into());
    assert_eq!(shipped(&k, &releases).as_deref(), Some("1.4|2026-12-10"));
    k.closed_at = None;
    assert_eq!(shipped(&k, &releases).as_deref(), Some("1.4|2026-12-10"));
}

/// D-278: an issue opened again before its release waits, and nothing is
/// looked for while GitHub does not say whether it is still closed.
#[test]
fn an_issue_opened_again_is_not_closed_any_more() {
    let (meta, p) = store();
    let at = (7, "https://github.com/o/r/issues/7".to_owned());
    let was = record(&meta, &p, draft_on("2026-12-01"), at, None, d("2026-12-20")).unwrap();
    let mut k = was.clone();
    let closed = serde_json::json!({"state": "closed", "state_reason": "completed", "closed_at": "2026-12-10T16:00:00Z"});
    assert!(answer(closed).write_on(&mut k));
    keep(&meta, &p, &was, &k).unwrap();
    let stored = load(&meta, &p).remove(0);
    assert!(stored.closed.is_some() && stored.closed_at.is_some());

    let mut unread = stored.clone();
    assert!(!Issue::Unread.write_on(&mut unread));
    assert_eq!(unread, stored);
    assert_eq!(answer(serde_json::json!({"message": "?"})), Issue::Unread);
    // Closed on a day someone recorded: it goes on without GitHub.
    unread.closed_at = None;
    assert!(Issue::Unread.write_on(&mut unread));

    let mut open = stored.clone();
    let again = serde_json::json!({"state": "open", "state_reason": "reopened", "closed_at": null});
    assert!(!answer(again).write_on(&mut open));
    keep(&meta, &p, &stored, &open).unwrap();
    let stored = load(&meta, &p).remove(0);
    assert_eq!((stored.closed, stored.closed_at), (None, None));
}

/// D-278: an issue closed without being done ships nothing, and leaves room
/// for others. Recorded again, it is followed again.
#[test]
fn an_issue_closed_without_being_done_ships_nothing() {
    let read = |reason: serde_json::Value| {
        let mut k = t(0.1, 1, false);
        let v = serde_json::json!({"state": "closed", "state_reason": reason, "closed_at": "2026-12-10T16:00:00Z"});
        (answer(v).write_on(&mut k), k.dropped)
    };
    assert_eq!(read("completed".into()), (true, None));
    assert_eq!(read(serde_json::Value::Null), (true, None));
    for reason in ["not_planned", "duplicate"] {
        assert_eq!(read(reason.into()), (false, Some(reason.to_owned())));
    }
    let (meta, p) = store();
    let all: Vec<Ticket> = (0..MAX_TICKETS)
        .map(|i| Ticket {
            fp: if i == 0 { "f".into() } else { format!("o{i}") },
            issue: Some((1, "https://github.com/o/r/issues/1".into())),
            closed: Some("2026-12-10".into()),
            dropped: Some("not_planned".into()),
            ..t(0.1, 1, false)
        })
        .collect();
    save(&meta, &p, &all);
    let again = |n: u64, fp: &str| {
        let mut new = draft_on("2026-12-01");
        new.ticket.fp = fp.into();
        let at = (n, format!("https://github.com/o/r/issues/{n}"));
        record(&meta, &p, new, at, None, d("2026-12-20")).unwrap()
    };
    assert_eq!(again(2, "new").issue.unwrap().0, 2);
    let same = again(1, "f");
    assert_eq!((same.dropped, same.closed), (None, None));
}

/// Tickets that cannot be read are not an empty list to write over.
#[test]
fn unreadable_tickets_are_not_replaced() {
    let (meta, p) = store();
    let broken = r#"[{"fp": 1}]"#;
    meta.set_project_setting(&p, "tickets", broken).unwrap();
    let issue = (1, "https://github.com/o/r/issues/1".to_owned());
    let r = record(
        &meta,
        &p,
        draft_on("2026-12-01"),
        issue,
        None,
        d("2026-12-20"),
    );
    assert!(r.is_err());
    let kept = meta.project_setting(&p, "tickets").unwrap();
    assert_eq!(kept.as_deref(), Some(broken));
}

#[test]
fn a_repository_is_an_owner_and_a_name() {
    for (raw, stored) in [
        ("acme/app", "acme/app"),
        (" https://github.com/acme/my.app_2/ ", "acme/my.app_2"),
        ("", ""),
    ] {
        assert_eq!(repository(raw).unwrap(), stored);
    }
    for bad in [
        "acme", "a/b/c", "../app", "acme/..", "./app", "acme/.", "/app", "a b/c",
    ] {
        assert!(repository(bad).is_err(), "{bad}");
    }
}
