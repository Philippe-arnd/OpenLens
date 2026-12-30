//! The HTML of the Monday email: what it holds, what it never does, and that
//! no page uses it.

#![allow(clippy::unwrap_used)]

use super::*;
use openlens_engine::digest_week::{DecisionsWeek, FeedbackWeek};
use openlens_engine::owners::OwnedFeature;
use openlens_engine::{OpenAlert, Rollout};

const BASE: &str = "https://stats.example.com";

fn measure(name: &str, now: f64, before: f64, clear: Option<bool>) -> Measure {
    Measure {
        kpi: "error_rate".into(),
        name: name.into(),
        share: true,
        now: Some(now),
        before: Some(before),
        change: Some(now - before),
        clear,
        ..Measure::default()
    }
}

fn week() -> Digest {
    Digest {
        story: vec!["229 active people, 15% fewer than the week before.".into()],
        measures: vec![
            measure("Fewer", 0.02, 0.10, Some(true)),
            measure("More", 0.20, 0.10, Some(true)),
            measure("Same", 0.10, 0.11, Some(false)),
        ],
        decisions: Some(DecisionsWeek {
            waiting: 3,
            titles: vec!["Sort reports?".into()],
        }),
        releases: vec![("v2.5".into(), "Not analysed yet".into())],
        rollouts: Some(vec![Rollout {
            flag: "beta".into(),
            enabled: Some(true),
            rollout: Some(20),
            deleted: false,
        }]),
        alerts_open: Some(vec![OpenAlert {
            rule: "r1".into(),
            since: "2026-12-22".into(),
            cause: "Checkout fails".into(),
        }]),
        feedback: Some(FeedbackWeek {
            total: 5,
            mean: Some(3.4),
            low: 2,
            top: None,
        }),
        ..Digest::default()
    }
}

fn email(parts: &[EmailPart<'_>]) -> String {
    email_html(&EmailView {
        base: BASE,
        parts,
        why: "You asked for this email.",
    })
}

fn one<'a>(d: &'a Digest, name: &'a str, yours: Option<&'a Yours>) -> EmailPart<'a> {
    EmailPart {
        id: "shop",
        name,
        digest: Some(d),
        yours,
    }
}

/// Each value of the attribute `name` in `html`.
fn values<'a>(html: &'a str, name: &str) -> Vec<&'a str> {
    let start = format!(" {name}=\"");
    let each = html.split(&start).skip(1);
    each.map(|x| x.split('"').next().unwrap()).collect()
}

#[test]
fn it_says_the_week_of_the_page_in_one_column() {
    let d = week();
    let owned = Yours {
        features: vec![OwnedFeature {
            key: "checkout".into(),
            name: "Checkout".into(),
            health: Some("12 of 40 active people used it.".into()),
            week: vec![],
            url: format!("{BASE}/p/shop/features/checkout"),
        }],
        more: 2,
    };
    let html = email(&[one(&d, "Shop", Some(&owned))]);
    let mut at = 0;
    for part in [
        "Shop: your week",
        "Your features",
        "12 of 40 active people",
        "And 2 more in the Handbook",
        "229 active people",
        "The numbers",
        "To decide",
        "Sort reports?",
        "See the 3",
        "What changed",
        "v2.5",
        "Checkout fails",
        "What people said",
        "2 rated 1 or 2",
        "Sign in to read them",
        "You asked for this email.",
        "The Digest page",
    ] {
        let next = html[at..].find(part);
        at += next.unwrap_or_else(|| panic!("{part}, in its order: {html}"));
    }
    // A change is a sign or words, and no colour says it.
    for change in ["−8.0 points", "+10.0 points", "No clear change"] {
        assert!(html.contains(change), "{change}: {html}");
    }
    assert_eq!(html.matches("<table").count(), 1);
    for style in values(&html, "style") {
        assert!(!style.contains("background"), "{style}");
        assert!(!style.contains("color:#"), "{style}");
    }
    for never in ["<style", "<script", "<img", "<svg", "<form", "url("] {
        assert!(!html.contains(never), "{never}");
    }
    let links = html.matches("<a ").count();
    assert_eq!(
        html.matches("padding:10px 0;line-height:24px").count(),
        links
    );
    for href in values(&html, "href") {
        assert!(href.starts_with(&format!("{BASE}/")), "{href}");
    }
    assert_eq!(values(&html, "src").len(), 0);
}

#[test]
fn what_the_app_wrote_is_text_and_never_a_link() {
    let mut d = week();
    let name = "<b>x</b> www.evil.example https://evil.example/a a\u{40}evil.example";
    d.releases = vec![(name.into(), name.into())];
    d.story = vec![name.into()];
    d.measures[0].name = name.into();
    d.decisions.as_mut().unwrap().titles = vec![name.into()];
    d.rollouts.as_mut().unwrap()[0].flag = name.into();
    d.alerts_open.as_mut().unwrap()[0].cause = name.into();
    d.feedback.as_mut().unwrap().top = Some((name.into(), 1));
    let html = email(&[one(&d, name, None), one(&d, "Blog", None)]);
    // The title of the document is no text of the message.
    let html = &html[html.find("<body").unwrap()..];
    assert!(html.contains("&lt;b&gt;x"), "{html}");
    for never in [
        "<b>",
        "evil.example",
        "www.evil",
        "https://evil",
        "a\u{40}e",
    ] {
        assert!(!html.contains(never), "{never}: {html}");
    }
    assert_eq!(
        plain("v2.5: 3.4 of 5, Done. Next"),
        "v2.5: 3.4 of 5, Done. Next"
    );
}

#[test]
fn several_projects_have_a_section_each_and_a_failed_one_is_named() {
    let d = week();
    let html = email(&[
        one(&d, "Shop", None),
        EmailPart {
            id: "blog",
            name: "Blog",
            digest: None,
            yours: None,
        },
    ]);
    assert!(html.contains("Your week across 2 projects"));
    let (shop, blog) = (html.find(">Shop</h2>"), html.find(">Blog</h2>"));
    assert!(shop.unwrap() < blog.unwrap(), "in the order given");
    assert!(html[blog.unwrap()..].contains("This week could not be computed."));
    assert!(html.contains("The Digest page of Shop") && html.contains("The Digest page of Blog"));
}

/// The pages forbid inline styles: only the sender of the digest writes this.
#[test]
fn no_page_uses_the_template() {
    let mut dirs = vec![
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../server/src"),
    ];
    let mut uses = Vec::new();
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else if std::fs::read_to_string(&path).is_ok_and(|s| s.contains("email_html(")) {
                uses.push(path.file_name().unwrap().to_string_lossy().into_owned());
            }
        }
    }
    uses.sort();
    assert_eq!(
        uses,
        ["digest.rs", "digest_email.rs", "digest_email_tests.rs"]
    );
}
