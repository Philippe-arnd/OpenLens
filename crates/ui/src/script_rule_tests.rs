//! The rule for first-party enhancement scripts (D-136, AGENTS.md rule 12):
//! their size budget, and no inline script nor `on*=` handler on a page.

use crate::{FormErrors, MePassword, MeTab, TotpCard};

/// Every first-party enhancement script in `crates/ui/assets/`. A new one
/// joins this list, so the budget counts it.
const SCRIPTS: &[(&str, &str)] = &[
    ("password-toggle.js", crate::PASSWORD_TOGGLE_JS),
    ("copy.js", crate::COPY_JS),
    ("tz.js", crate::TZ_JS),
    ("dialog.js", crate::DIALOG_JS),
    ("palette.js", crate::PALETTE_JS),
    ("toast.js", crate::TOAST_JS),
    ("filters.js", crate::FILTERS_JS),
    ("info.js", crate::INFO_JS),
    ("goal.js", crate::GOAL_JS),
    ("cards.js", crate::CARDS_JS),
];

/// Each file, gzipped (D-136, D-164).
const FILE_BUDGET_GZ: usize = 4 * 1024;
/// All of them together, gzipped (D-450).
const TOTAL_BUDGET_GZ: usize = 32 * 1024;

fn gzip_best(s: &str) -> usize {
    use std::io::Write;
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    gz.write_all(s.as_bytes()).unwrap_or_else(|e| panic!("{e}"));
    gz.finish().unwrap_or_else(|e| panic!("{e}")).len()
}

#[test]
fn the_scripts_stay_within_their_gzip_budget() {
    let mut total = 0;
    for (name, js) in SCRIPTS {
        let size = gzip_best(js);
        assert!(
            size <= FILE_BUDGET_GZ,
            "{name} is {size} bytes gzipped, over {FILE_BUDGET_GZ}"
        );
        total += size;
    }
    assert!(
        total <= TOTAL_BUDGET_GZ,
        "the first-party scripts are {total} bytes gzipped, over {TOTAL_BUDGET_GZ}"
    );
}

#[test]
fn the_scripts_build_no_code_and_call_no_other_origin() {
    for (name, js) in SCRIPTS {
        for banned in [
            "eval(",
            "Function(",
            "innerHTML",
            "http://",
            "https://",
            "import(",
        ] {
            assert!(!js.contains(banned), "{name} uses {banned}");
        }
    }
}

/// One file hands the field being typed in over to the next page, and
/// removes it when it is read (D-450).
#[test]
fn only_the_filters_use_the_storage_of_the_tab() {
    for (name, js) in SCRIPTS {
        let uses = js.contains("sessionStorage.setItem");
        assert_eq!(uses, *name == "filters.js", "{name}");
        assert_eq!(uses, js.contains("sessionStorage.removeItem"), "{name}");
    }
}

/// The problems of `page` under D-136: a `<script>` that is inline or not
/// from the same origin, or an `on*=` handler attribute.
fn violations(page: &str) -> Vec<String> {
    let mut found = Vec::new();
    for (at, _) in page.match_indices("<script") {
        let rest = &page[at..];
        let open = &rest[..rest.find('>').map_or(rest.len(), |e| e + 1)];
        let same_origin = open.contains(" src=\"/") && !open.contains(" src=\"//");
        if !same_origin || !rest[open.len()..].starts_with("</script>") {
            found.push(open.to_owned());
        }
    }
    // Attribute names only appear inside tags: escaped text holds no `<`.
    for tag in page.split('<').skip(1) {
        let tag = &tag[..tag.find('>').unwrap_or(tag.len())];
        for word in tag.split_whitespace().skip(1) {
            let name = word.split('=').next().unwrap_or_default();
            if word.contains('=')
                && name.len() > 2
                && name.starts_with("on")
                && name.bytes().all(|b| b.is_ascii_lowercase())
            {
                found.push(format!("<{tag}>"));
            }
        }
    }
    found
}

#[test]
fn the_checker_catches_inline_code_and_handlers() {
    assert!(violations(r#"<p>ok</p><script src="/assets/copy/ab.js" defer></script>"#).is_empty());
    assert_eq!(violations("<script>alert(1)</script>").len(), 1);
    assert_eq!(
        violations(r#"<script src="https://cdn.example/x.js"></script>"#).len(),
        1
    );
    assert_eq!(
        violations(r#"<script src="/x.js">alert(1)</script>"#).len(),
        1
    );
    assert_eq!(violations(r#"<img src="/a.png" onerror="x()">"#).len(), 1);
}

#[test]
fn no_page_holds_an_inline_script_or_a_handler_attribute() {
    let errors = FormErrors::new();
    let me = {
        let pw = MePassword {
            enabled: true,
            owner: false,
            has_password: true,
            errors: FormErrors::new(),
            totp: TotpCard::default(),
        };
        crate::me(
            MeTab::SignIn,
            None,
            Some("ana"),
            None,
            None,
            &pw,
            &Default::default(),
        )
    };
    let info = crate::ProjectInfo {
        id: "shop",
        name: "Shop",
        key: "pk",
    };
    let pages = [
        crate::welcome(false, true, &errors),
        crate::welcome_account(
            &crate::WelcomeAccount {
                email: "ana",
                password: true,
                ..crate::WelcomeAccount::default()
            },
            &errors,
        ),
        crate::login(false, false, false, true),
        crate::message("Not found", "<script>alert(1)</script>"),
        crate::setup_agent(&crate::AgentSetup {
            url: "https://ol.example.com",
            token: Some("olt_abc"),
            ..crate::AgentSetup::default()
        }),
        crate::connect_app_page(&crate::ConnectApp::default()),
        me,
        crate::player(
            &info,
            "sess-1",
            None,
            None,
            Some(&[]),
            crate::RowActions::default(),
            &crate::ReplayView {
                recordings: &[],
                digest: Err("not read in this test"),
                tz: "UTC",
            },
        ),
    ];
    let mut scripts = 0;
    for page in pages {
        let page = page.into_string();
        scripts += page.matches("<script").count();
        assert_eq!(violations(&page), Vec::<String>::new());
    }
    // The pages above do load scripts: the check looked at some.
    assert!(scripts > 0);
}
