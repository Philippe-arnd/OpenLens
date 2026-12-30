//! The product and instance screens (#551): the map health findings, the
//! flags' rollout bars, the forms' fields and the Storage page's paths.

#![allow(clippy::unwrap_used)]
use crate::*;
use std::collections::BTreeSet;

fn p() -> ProjectInfo<'static> {
    ProjectInfo {
        id: "d",
        name: "D",
        key: "k",
    }
}

/// No inline style or script (the CSP).
fn csp_clean(html: &str) {
    // The one script a page may hold here: the add dialogs' (#1028 B2).
    let rest = crate::palette_script::without_palette(html).replace(crate::dialog_tag(), "");
    assert!(!html.contains(" style=") && !rest.contains("<script"));
}

/// The field names a form posts: the `name=` of every control between
/// the form's opening tag (found by `open`) and its end.
fn names(html: &str, open: &str) -> BTreeSet<String> {
    let at = html.find(open).unwrap();
    let form = &html[at..at + html[at..].find("</form>").unwrap()];
    form.split(" name=\"")
        .skip(1)
        .map(|r| r[..r.find('"').unwrap()].to_owned())
        .collect()
}

fn set(v: &[&str]) -> BTreeSet<String> {
    v.iter().map(|s| (*s).to_owned()).collect()
}

fn finding(message: &str, fix: Option<&str>) -> openlens_engine::maphealth::Finding {
    openlens_engine::maphealth::Finding {
        kind: "dead",
        level: "warning",
        feature: Some("export".into()),
        message: message.into(),
        evidence: "0 uses in 30 days".into(),
        numbers: openlens_engine::maphealth::Numbers::count(0),
        fix: fix.map(Into::into),
        impact: 1,
    }
}

#[test]
fn map_health_findings_keep_their_order_and_their_suggested_change() {
    let h = openlens_engine::MapHealth {
        coverage: 0.62,
        warnings: 3,
        findings_left_out: 7,
        partial: vec!["`candidates` are measured on 900 sessions".into()],
        findings: vec![
            finding("Zeta is never used", Some("- key: zeta")),
            finding("Alpha overlaps billing", None),
            finding("Mid has no success", Some("+ success: mid_done")),
        ],
        ..openlens_engine::MapHealth::default()
    };
    let html = map_health("d", &h).into_string();
    assert!(html.contains("<code>candidates</code> are measured on 900 sessions."));
    csp_clean(&html);
    // The share covered and the counts, and no score (D-253).
    assert!(html.contains("62%") && html.contains("3 warnings"));
    assert!(html.contains("7 more") && !html.contains("/ 100"), "{html}");
    // In the order given (the engine ranks them), not sorted.
    let at = |s: &str| html.find(s).unwrap();
    let (z, a, m) = (
        at("Zeta is never used"),
        at("Alpha overlaps billing"),
        at("Mid has no success"),
    );
    assert!(z < a && a < m, "findings reordered");
    // Each suggested change sits folded in a details, inside its own finding.
    assert_eq!(html.matches("<details").count(), 2);
    let fix_z = at("- key: zeta");
    let fix_m = at("+ success: mid_done");
    assert!(z < fix_z && fix_z < a && m < fix_m);
    for fix in [fix_z, fix_m] {
        let open = html[..fix].rfind("<details").unwrap();
        assert!(!html[open..fix].contains("</details>"));
        assert!(html[open..fix].contains("Suggested change"));
    }
    // No finding offers a button that writes anywhere (D-166).
    assert!(!html.contains("/tickets/new"), "{html}");
}

fn flag(key: &str, rollout: u8) -> openlens_flags::Flag {
    openlens_flags::Flag {
        key: key.into(),
        description: String::new(),
        enabled: true,
        rollout,
        roles: Vec::new(),
        accounts: Vec::new(),
        variants: Vec::new(),
        rules: Vec::new(),
        users: Vec::new(),
        holdout: 0,
    }
}

#[test]
fn people_who_can_only_look_get_no_form_on_flags_and_surveys() {
    let survey = openlens_flags::survey::Survey {
        key: "useful".into(),
        question: "How useful was that?".into(),
        kind: "rating".into(),
        choices: Vec::new(),
        trigger: "entry_saved".into(),
        enabled: true,
        sample: 10,
        roles: Vec::new(),
        target: None,
    };
    let sizes = std::collections::BTreeMap::new();
    let listed = openlens_engine::commands::surveys::Listed {
        survey: survey.clone(),
        feature: None,
    };
    let flag_list = |all: &[openlens_flags::Flag], may_change: bool| {
        let kept = openlens_meta::FlagDates::default;
        let all: Vec<_> = all
            .iter()
            .map(|f| openlens_engine::commands::flags::Listed::new(f.clone(), kept()))
            .collect();
        let view = FlagsView {
            flags: &all,
            effects: FlagEffects::Unread,
            may_change,
            tz: "UTC",
        };
        flags(&p(), &view).into_string()
    };
    let list = |all: &[openlens_engine::commands::surveys::Listed], may_change: bool| {
        let view = SurveysView {
            surveys: all,
            results: Ok(&[]),
            days: &Days::default(),
            texts: false,
            map: None,
            sizes: &sizes,
            admin: false,
            may_change,
        };
        surveys(&p(), &view).into_string()
    };
    let pages = |may_change: bool| {
        [
            flag_list(&[flag("broad", 80)], may_change),
            flag_list(&[], may_change),
            list(std::slice::from_ref(&listed), may_change),
            list(&[], may_change),
            survey_edit(&p(), Some(&survey), None, None, may_change).into_string(),
        ]
    };
    // What only someone who may change them finds.
    let write = [
        "action=\"/p/d/flags",
        "action=\"/p/d/surveys",
        "New flag",
        "New question",
        ">Edit<",
    ];
    for page in pages(false) {
        csp_clean(&page);
        assert!(!write.iter().any(|w| page.contains(w)), "{page}");
    }
    for page in pages(true) {
        assert!(write.iter().any(|w| page.contains(w)), "{page}");
    }
    // The state itself still shows.
    let [table, _, list, ..] = pages(false);
    assert!(table.contains("80%") && list.contains("How useful was that?"));
}

#[test]
fn the_survey_editor_posts_the_same_fields_with_one_answer_type_checked() {
    let html = survey_edit(&p(), None, None, None, true).into_string();
    csp_clean(&html);
    assert_eq!(
        names(&html, "action=\"/p/d/surveys-edit\""),
        set(&[
            "original",
            "key",
            "question",
            "kind",
            "choices",
            "trigger",
            "sample",
            "roles",
            "cohort",
            "target_feature",
            "target_step",
            "target_idle_days",
            "target_min_drop",
            "enabled"
        ])
    );
    let radios: Vec<&str> = html
        .split("<input ")
        .skip(1)
        .filter(|t| t.contains("name=\"kind\""))
        .collect();
    assert_eq!(radios.len(), 4);
    assert!(radios.iter().all(|t| t.contains("type=\"radio\"")));
    assert_eq!(
        radios
            .iter()
            .filter(|t| t[..t.find('>').unwrap()].contains(" checked"))
            .count(),
        1
    );
}

#[test]
fn the_instance_forms_post_the_same_fields() {
    let team = users(&TeamView {
        rows: &[],
        projects: &[("d".to_owned(), "D".to_owned())],
        link: None,
        q: "",
        notice: None,
        errors: &crate::FormErrors::new(),
        tz: "UTC",
    })
    .into_string();
    csp_clean(&team);
    assert_eq!(
        names(&team, "method=\"post\" action=\"/users\""),
        set(&["email", "name", "role", "projects"])
    );
    let tokens = tokens(&TokensView {
        tokens: Vec::new(),
        projects: vec![("d".into(), "D".into())],
        created: None,
        notice: None,
        error: None,
        errors: crate::FormErrors::new(),
        tz: "UTC".into(),
        confirm: None,
        pending: None,
        admin_token_agent: None,
        members: vec![],
        me: None,
        owner_filter: None,
        without_owner: 0,
    })
    .into_string();
    csp_clean(&tokens);
    assert_eq!(
        names(&tokens, "action=\"/settings/tokens\""),
        set(&["label", "owner", "scope", "project"])
    );
    let mut view = storage_view("/srv/openlens/data");
    view.open = Some("copy".into());
    let storage = storage(&view).into_string();
    assert_eq!(
        names(&storage, "action=\"/settings/storage/s3\""),
        set(&[
            "bucket",
            "region",
            "endpoint",
            "prefix",
            "access_key",
            "secret",
            "action"
        ])
    );
}

fn storage_view(data_dir: &str) -> StorageView {
    StorageView {
        from_env: false,
        bucket: Some("my-bucket".into()),
        region: None,
        endpoint: None,
        prefix: None,
        access_key: Some("AKIA".into()),
        secret_set: true,
        secret_ok: true,
        last_ok: None,
        last_objects: None,
        last_error: None,
        plan: BackupPlan {
            schedule: "daily".into(),
            hour: 3,
            weekday: 1,
            keep: 7,
            dir: String::new(),
            folder: format!("{data_dir}/backups"),
            to_s3: false,
        },
        history: vec![BackupRun {
            at: "2026-11-26T03:00:00Z".into(),
            ok: true,
            files: 12,
            bytes: 4096,
            secs: 1.5,
            dest: format!("{data_dir}/backups/2026-11-26T0300"),
            s3: None,
            error: None,
            how: "schedule".into(),
        }],
        running: false,
        has_latest: true,
        data_dir: data_dir.into(),
        cold_on: false,
        cold_from_env: false,
        cold_blocked: None,
        cold_days: 0,
        capacity: Ok(openlens_engine::capacity::derive(
            &openlens_engine::capacity::Inputs::default(),
        )),
        s3: crate::S3Holdings::default(),
        notice: None,
        error: None,
        open: None,
        errors: crate::FormErrors::new(),
        confirm_move: false,
        tz: "UTC".into(),
    }
}

#[test]
fn the_storage_page_never_prints_the_full_data_path() {
    let dir = "/home/alice/openlens-data";
    let mut view = storage_view(dir);
    let mut html = String::new();
    for line in ["", "runs", "when", "keep", "kept", "copy", "on-s3"] {
        view.open = Some(line.into());
        html.push_str(&storage(&view).into_string());
    }
    csp_clean(&html);
    assert!(
        !html.contains(dir) && !html.contains("/home/alice"),
        "{html}"
    );
    // The directory is still named, by its last component.
    assert!(html.contains("openlens-data"));
    // A path elsewhere shows by its last component only.
    assert_eq!(
        crate::admin_storage::shown_path("/home/alice/backups", dir),
        "…/backups"
    );
}

#[test]
fn the_capacity_card_prints_the_engines_reasons_or_why_the_floors_apply() {
    use openlens_engine::capacity::{Inputs, ProjectUse, Usage, Volume, derive};
    let esc = |t: &str| maud::html! { (t) }.into_string();
    let page = |c: &openlens_engine::capacity::Capacity| {
        let mut v = storage_view("/srv/openlens-data");
        v.capacity = Ok(c.clone());
        v.open = Some("kept".into());
        let html = storage(&v).into_string();
        csp_clean(&html);
        // Every value's reason, as the engine gives it.
        for cap in [
            &c.replays_per_day,
            &c.replay_retention_days,
            &c.event_retention_days,
            &c.stats_window,
        ] {
            assert!(html.contains(&esc(&cap.reason)), "{}\n{html}", cap.reason);
        }
        assert!(html.contains(&esc(&c.budget_source)), "{html}");
        html
    };
    // The volume cannot be read: one line says the floors apply and why,
    // and the budget is not shown as zero.
    let floors = derive(&Inputs::default());
    assert!(!floors.derived);
    let html = page(&floors);
    assert!(html.contains("The lowest values apply"), "{html}");
    assert!(html.contains(&esc(&floors.reason)), "{html}");
    assert!(
        html.contains("not known yet") && !html.contains(">0 kB<"),
        "{html}"
    );
    // A measured disk: the values follow it, the floors line goes, and an
    // override is named next to the budget.
    let gb = 1_000_000_000u64;
    let project = ProjectUse {
        project: "p".into(),
        event_bytes: 20 * gb,
        replay_bytes: 9 * gb,
        event_bytes_per_day: 50_000_000,
        replay_bytes_per_day: 300_000_000,
        replay_bytes_per_recording: 1_000_000,
        stats: None,
    };
    let derived = derive(&Inputs {
        volume: Some(Volume {
            available: 1_500 * gb,
            total: 2_000 * gb,
        }),
        usage: Some(Usage {
            used: 29 * gb,
            upgrade_copy: 0,
            projects: vec![project],
            measured_at: "2026-11-27T10:00:00+00:00".into(),
            kinds: Default::default(),
        }),
        budget_override: Some("40%".into()),
    });
    assert!(derived.derived, "{}", derived.reason);
    let html = page(&derived);
    assert!(!html.contains("The lowest values apply"), "{html}");
    assert!(html.contains("Set by the environment"), "{html}");
    // A failed command says so instead of an empty card.
    let mut v = storage_view("/srv/openlens-data");
    v.capacity = Err("no disk here".into());
    assert!(storage(&v).into_string().contains("no disk here"));
}

/// 1 person in 40 of a day is shown as 1 of 4 people: the page writes the
/// engine's share, never one made from the people it shows (D-322).
#[test]
fn a_page_shows_the_share_that_the_engine_made() {
    let h = openlens_engine::MapHealth {
        ladder: vec![openlens_engine::maphealth::Rung {
            from: "search".into(),
            to: "export".into(),
            from_users: 4,
            reached: 1,
            reached_rate: Some(0.025),
            ..Default::default()
        }],
        ..Default::default()
    };
    let ladder = map_health("d", &h).into_string();
    assert!(ladder.contains("<strong>2.5%</strong>"), "{ladder}");
    assert!(!ladder.contains("25%"), "{ladder}");

    let measures = openlens_engine::feature_health::Measures::default();
    let h = openlens_engine::feature_health::describe("search", "Search", "production", measures);
    let ctx = openlens_engine::FeatureContext {
        flags: vec![openlens_engine::maphealth::FeatureFlag {
            flag: "beta".into(),
            users: 1,
            share: Some(0.025),
            ..Default::default()
        }],
        ..Default::default()
    };
    let flag = crate::feature_health::people_and_changes("d", &h, &ctx).into_string();
    assert!(flag.contains(" on for 2.5% of its users"), "{flag}");
}

#[test]
fn a_message_page_is_one_empty_state_card() {
    let html = message("Not available", "Ask is turned off.").into_string();
    csp_clean(&html);
    assert_eq!(html.matches("class=\"card empty message\"").count(), 1);
    assert!(html.contains("Ask is turned off.") && html.contains("href=\"/\""));
}

#[test]
fn the_feature_map_holds_who_uses_what_as_a_table() {
    // #620: the full roles × features matrix, gone from the board with
    // #618, is on the Feature map: one row per feature of the map, one
    // column per role, the share printed in every cell and shaded by a
    // class (no style), the raw roles no role matches below it.
    let yaml = "version: 1\nroles:\n  - key: admin\n    match: [\"admin\"]\n  - key: member\n    match: [\"member\"]\nfeatures:\n  - key: reports\n    name: Reports\n    entry:\n      routes: [\"/reports\"]\n  - key: export\n    name: Export\n    entry:\n      routes: [\"/export\"]\n";
    let m = openlens_featuremap::parse(yaml).map.unwrap();
    let role = |r: &str, users| openlens_engine::RoleUsers {
        role: Some(r.into()),
        users,
    };
    let mut x = openlens_engine::RoleMatrix {
        roles: vec![role("member", 100), role("admin", 10)],
        cells: vec![
            ("member".into(), "reports".into(), 90),
            ("admin".into(), "reports".into(), 1),
        ],
        // The engine's: the page makes none from the rounded numbers.
        shares: vec![
            ("member".into(), "reports".into(), 0.9),
            ("admin".into(), "reports".into(), 0.025),
        ],
        gaps: vec![("Admin ".into(), 3)],
    };
    let html = crate::features::role_matrix("d", &m, &x).into_string();
    csp_clean(&html);
    let table = &html[html.find("<table class=\"heat\">").unwrap()..];
    assert!(table.contains("<caption"), "{table}");
    let head = &table[..table.find("</thead>").unwrap()];
    assert!(head.find(">member<") < head.find(">admin<"), "{head}");
    assert!(
        head.contains("100 users") && head.contains("10 users"),
        "{head}"
    );
    // Rows in the map's order, each a link to its page.
    let row = |k: &str| table.find(&format!("href=\"/p/d/features/{k}\"")).unwrap();
    assert!(row("reports") < row("export"));
    // More of a role's users, a darker cell; nobody, a dash.
    let reports = &table[row("reports")..row("export")];
    let shade = |s: &str| -> u8 {
        let at = reports.find(&format!(">{s}<")).unwrap();
        let cls = &reports[..at];
        let p = &cls[cls.rfind("hc p").unwrap() + 4..];
        p[..p.find('"').unwrap()].parse().unwrap()
    };
    assert!(shade("90%") > shade("2.5%"), "{reports}");
    let export = &table[row("export")..];
    assert_eq!(export.matches(">—<").count(), 2, "{export}");
    assert!(html.contains("<code>Admin </code> 3 users"), "{html}");
    assert!(!html.contains(" more"), "{html}");
    // Many of them: the first ones, and how many others there are.
    x.gaps = (0..30).map(|i| (format!("raw {i}"), 2)).collect();
    let many = crate::features::role_matrix("d", &m, &x).into_string();
    assert_eq!(many.matches("<code>raw ").count(), 12, "{many}");
    assert!(many.contains(" and 18 more"), "{many}");
    // No role at all: the card says where roles come from.
    let none = crate::features::role_matrix("d", &m, &openlens_engine::RoleMatrix::default())
        .into_string();
    assert!(none.contains("No identified user") && !none.contains("<table"));
}

#[test]
fn a_findings_backticked_words_show_as_code_not_backticks() {
    let html = crate::features::ticks("`/home` is used but `x` is not").into_string();
    assert!(!html.contains('`'), "{html}");
    assert!(html.contains("<code>/home</code>") && html.contains("<code>x</code>"));
}
