//! The numbers and the curve of a next action (#1321): what a card draws.

use openlens_engine::commands::actions::{self, Action, Curve, CurveInput, NextInput, Tag};
use openlens_engine::commands::{Caller, Command, Error, Host};
use openlens_meta::Project;
use openlens_meta::findings::{FindingSubject, FindingVersion};

use super::next_actions::{NOTED, Shop};

/// Record a finding on `subject` that keeps one comparison.
fn conclude(h: &Shop, p: &Project, (kind, subject): (&str, &str), label: &str) {
    let said = serde_json::json!({
        "conclusion": "mixed",
        "reason": "Fewer people finish.",
        "next_step": "Ask for the address later.",
        "numbers": [{
            "read": "release_report", "label": label, "value": 0.30, "before": 0.50,
            "n": 1000, "n_before": 900, "share": true,
        }],
    });
    h.meta()
        .record_finding(
            &p.id,
            FindingSubject {
                kind,
                subject,
                environment: "production",
                alone: true,
            },
            &FindingVersion {
                at: chrono::Utc::now().timestamp(),
                author: "agent".into(),
                json: said.to_string(),
            },
        )
        .unwrap();
}

async fn list(h: &Shop, p: &Project) -> Vec<Action> {
    let input = NextInput {
        project: p.id.clone(),
        state: None,
    };
    let r = actions::Next::run(h, &Caller::default(), input).await;
    r.unwrap().actions
}

async fn curve(h: &Shop, p: &Project, id: &str) -> Result<actions::ActionCurve, Error> {
    let input = CurveInput {
        project: p.id.clone(),
        id: id.into(),
    };
    Curve::run(h, &Caller::default(), input).await
}

#[tokio::test]
async fn a_card_gives_its_numbers_and_one_without_any_keeps_its_sentences() {
    let (h, p) = Shop::new();
    conclude(&h, &p, ("feature", "search"), "Searches that find");
    let all = list(&h, &p).await;
    let bare = all.iter().find(|a| a.finding.subject == NOTED).unwrap();
    assert!(bare.finding.numbers.is_empty(), "{bare:?}");
    assert!(!bare.finding.evidence.is_empty(), "{bare:?}");
    let v = serde_json::to_value(bare).unwrap();
    assert!(v.get("numbers").is_none(), "{v}");

    let card = all.iter().find(|a| a.finding.subject != NOTED).unwrap();
    let [fact] = card.finding.numbers.as_slice() else {
        panic!("one number: {card:?}");
    };
    assert_eq!(
        (fact.number.n, fact.number.n_before),
        (Some(1000), Some(900))
    );
    assert_eq!(fact.number.before, Some(0.5));
    assert_eq!(fact.tag, Some(Tag::Change));
    assert!(fact.range.is_some_and(|r| r.high < 0.0), "{fact:?}");
    assert_eq!(fact.standing, None, "no way is wanted");
    // The sentences stay as they were.
    let line = fact.number.line();
    assert!(card.finding.evidence.contains(&line), "{card:?}");
}

/// The label of a number can name the account it is about (D-117).
#[tokio::test]
async fn the_card_of_an_account_never_names_it() {
    let (h, p) = Shop::new();
    // With three people, the findings page may name it. The card still not.
    for n in 0..3 {
        let who = format!("u{n}");
        h.meta()
            .identify(&p.id, &who, None, Some("Acme"), None, chrono::Utc::now())
            .unwrap();
    }
    conclude(&h, &p, ("account", "Acme"), "Sessions of Acme");
    let all = list(&h, &p).await;
    let card = all.iter().find(|a| a.finding.subject != NOTED).unwrap();
    assert!(card.finding.numbers.is_empty(), "{card:?}");
    let v = serde_json::to_string(card).unwrap();
    assert!(!v.contains("Acme"), "{v}");
    assert_eq!(curve(&h, &p, &card.id).await.unwrap().curve, None);
}

#[tokio::test]
async fn a_curve_that_cannot_be_read_is_an_error_for_it_alone() {
    let (mut h, p) = Shop::new();
    let id = actions::id_of(&p.id, "finding", NOTED);
    // Without a map there is no feature to draw, and nothing is measured yet.
    assert_eq!(curve(&h, &p, &id).await.unwrap().curve, None);
    h.map = openlens_featuremap::parse(
        "features:\n  - key: checkout\n    name: Checkout\n    success: order_placed\n",
    )
    .map;
    assert_eq!(curve(&h, &p, &id).await.unwrap().curve, None);
    let unknown = curve(&h, &p, "nope").await;
    assert!(matches!(unknown, Err(Error::Invalid(_))), "{unknown:?}");

    let day = openlens_storage::rollup::last_closed(chrono::Utc::now());
    let dir = openlens_storage::rollup::rollups_dir(h.data_dir(), &p.id)
        .unwrap()
        .join(format!("date={day}"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("person_day.parquet"), "broken").unwrap();
    let broken = curve(&h, &p, &id).await;
    assert!(matches!(broken, Err(Error::Unavailable(_))), "{broken:?}");
    assert_eq!(list(&h, &p).await.len(), 1, "the card stays");
}
