#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::*;

const ANA: &str = "ana@shop.example";
const BO: &str = "bo@shop.example";

fn yours(name: &str, more: usize) -> Yours {
    Yours {
        features: vec![OwnedFeature {
            key: "checkout".into(),
            name: name.into(),
            health: Some("Used but painful. Many sessions meet an error.".into()),
            week: vec!["Completed tasks this week: 3 new this week.".into()],
            url: "https://x/p/p1/features/checkout".into(),
        }],
        more,
    }
}

#[test]
fn an_owners_copy_opens_with_their_features_and_the_others_do_not_change() {
    let md = "# Shop: your week\n\nThe story.\n";
    let to = vec![ANA.to_owned(), BO.to_owned()];
    // Nobody owns anything: one email to all, as before.
    let none = vec![("Shop".to_owned(), BTreeMap::new())];
    assert_eq!(copies(&to, md, &none), [(to.clone(), md.to_owned())]);

    let mut news = vec![(
        "Shop".to_owned(),
        BTreeMap::from([(ANA.to_owned(), yours("Checkout", 0))]),
    )];
    let got = copies(&to, md, &news);
    assert_eq!(got.len(), 2);
    assert_eq!(got[0], (vec![BO.to_owned()], md.to_owned()));
    assert_eq!(got[1].0, [ANA]);
    assert_eq!(
        got[1].1,
        "# Shop: your week\n\n## Your features\n\n- **Checkout**: Used but painful. Many sessions \
         meet an error. Completed tasks this week: 3 new this week. \
         https://x/p/p1/features/checkout\n\nThe story.\n"
    );

    // Two projects: each line says which.
    news.push((
        "Blog".to_owned(),
        BTreeMap::from([(ANA.to_owned(), yours("Editor", 2))]),
    ));
    let got = copies(&to, md, &news);
    let mine = &got[1].1;
    assert!(mine.contains("- **Checkout** (Shop): ") && mine.contains("- **Editor** (Blog): "));
    assert!(mine.contains("- and 2 more (Blog)"), "{mine}");
}

#[test]
fn a_recipient_is_known_by_their_address() {
    assert_eq!(address(ANA), ANA);
    assert_eq!(address(&format!("Ana Lima <{}>", ANA.to_uppercase())), ANA);
}
