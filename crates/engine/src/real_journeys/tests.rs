use super::*;

const WORDS: [&str; 4] = ["orders", "new", "pay", "home"];

/// Sessions of `(person, moments)`, folded.
fn read(sessions: &[(&str, &[&str])]) -> Read {
    let words: HashSet<&str> = WORDS.into_iter().collect();
    let mut r = Read::default();
    for (person, moments) in sessions {
        r.add((*person).to_owned(), moments, &words);
    }
    r
}

const PAID: &[&str] = &[
    "p\t/home\t\t",
    "f\t/home\t\torder",
    "p\t/orders/new\torder\t",
    "l\t/orders/new\torder\tPay now",
    "s\t/orders/new\torder\tpaid",
];

#[test]
fn an_address_keeps_only_the_words_of_the_map() {
    let words: HashSet<&str> = WORDS.into_iter().collect();
    for (path, told) in [
        ("/orders/new", "/orders/new"),
        ("/orders/new/", "/orders/new"),
        ("/orders/8812", "/orders/:id"),
        ("/jane-doe/orders", "/:id/orders"),
        ("/orders?email=a@b.c#x", "/orders"),
        ("/", "/"),
        ("", "/"),
    ] {
        assert_eq!(masked(path, &words), told, "{path}");
    }
}

#[test]
fn a_name_that_reads_as_personal_is_not_one() {
    assert_eq!(clean(" Save the card "), Some("Save the card".to_owned()));
    assert_eq!(clean("Order 123456"), Some("Order 123456".to_owned()));
    for bad in ["", "  ", "a@b.c", "call 0612345678", "x\\", "a\nb"] {
        assert_eq!(clean(bad), None, "{bad:?}");
    }
}

#[test]
fn a_path_says_how_often_it_is_taken_and_succeeds() {
    // The fourth person goes there and leaves. The fifth paid before
    // coming to these pages, so that session says nothing about them.
    let left: &[&str] = &PAID[..3];
    let before: &[&str] = &["s\t\t\tpaid", "p\t/home\t\t", "p\t/orders/new\torder\t"];
    let r = read(&[
        ("a", PAID),
        ("b", PAID),
        ("c", PAID),
        ("d", left),
        ("e", before),
    ]);
    let (sessions, covered, paths) = r.paths("paid");
    // The one without a page counts in the sessions, and no path has it.
    assert_eq!(sessions, 4);
    assert!((covered - 0.75).abs() < 1e-9, "{covered}");
    let p = paths.first().unwrap();
    assert_eq!((p.sessions, p.followed, p.succeeded), (3, 4, 3), "{p:?}");
    assert!((p.success_rate - 0.75).abs() < 1e-9);
    let (lo, hi) = p.interval.unwrap();
    assert!(lo < 0.75 && hi > 0.75);
    let pages: Vec<&str> = p.steps.iter().map(|s| s.page.as_str()).collect();
    assert_eq!(pages, ["/home", "/orders/new"]);
    assert_eq!(p.steps[1].feature.as_deref(), Some("order"));
    assert_eq!(p.steps[0].clicks[0].feature.as_deref(), Some("order"));
    assert_eq!(p.steps[1].clicks[0].label.as_deref(), Some("Pay now"));
    assert_eq!(p.steps[1].clicks[0].sessions, 3);
}

#[test]
fn what_fewer_than_three_people_did_is_not_told() {
    // Three sessions, two people.
    let r = read(&[("a", PAID), ("a", PAID), ("b", PAID)]);
    let (sessions, covered, paths) = r.paths("paid");
    assert_eq!((sessions, paths.len()), (3, 0));
    assert!(covered.abs() < 1e-9);

    // The path is told, one person's click on it is not.
    let mut own = PAID.to_vec();
    own.insert(1, "l\t/home\t\tJane's plan");
    let r = read(&[("a", PAID), ("b", PAID), ("c", own.as_slice())]);
    let (_, _, paths) = r.paths("paid");
    assert_eq!(paths.len(), 1);
    assert!(!format!("{paths:?}").contains("Jane"), "{paths:?}");
}

#[test]
fn clicks_are_in_the_order_people_make_them_and_end_at_the_success() {
    let one: &[&str] = &[
        "p\t/orders\t\t",
        "l\t/orders\t\tZip",
        "l\t/orders\t\t",
        "l\t/orders\t\tApply",
        "l\t/orders\t\tZip",
        "s\t/orders\t\tpaid",
        "l\t/orders\t\tShare",
    ];
    let r = read(&[("a", one), ("b", one), ("c", one)]);
    let (_, _, paths) = r.paths("paid");
    let step = &paths[0].steps[0];
    let labels: Vec<&str> = step
        .clicks
        .iter()
        .filter_map(|c| c.label.as_deref())
        .collect();
    assert_eq!(labels, ["Zip", "Apply"]);
    // Clicking twice in a session counts once.
    assert_eq!(step.clicks[0].sessions, 3);
    assert_eq!(step.unnamed_clicks, 3);
}

/// People come to the last page from everywhere: no long path is shared,
/// so the paths are cut until they cover the share aimed at.
#[test]
fn paths_are_cut_until_they_cover_the_successes() {
    let people: Vec<String> = (0..12).map(|i| format!("u{i}")).collect();
    let starts = ["/orders", "/new", "/pay", "/home/new"];
    let moments: Vec<Vec<String>> = (0..12)
        .map(|i| {
            vec![
                format!("p\t{}\t\t", starts[i % 4]),
                format!("p\t{}\t\t", starts[(i / 4 + 1 + i) % 4]),
                "p\t/home\t\t".to_owned(),
                "s\t/home\t\tpaid".to_owned(),
            ]
        })
        .collect();
    let refs: Vec<Vec<&str>> = moments
        .iter()
        .map(|m| m.iter().map(String::as_str).collect())
        .collect();
    let sessions: Vec<(&str, &[&str])> = people
        .iter()
        .zip(&refs)
        .map(|(p, m)| (p.as_str(), m.as_slice()))
        .collect();
    let (n, covered, paths) = read(&sessions).paths("paid");
    assert_eq!(n, 12);
    assert!(covered >= COVER, "{covered}");
    assert!(paths.len() <= MAX_PATHS);
    assert!(paths.iter().all(|p| p.steps.len() < 3), "{paths:?}");
    let told: usize = paths.iter().map(|p| p.sessions).sum();
    assert!((covered - told as f64 / 12.0).abs() < 1e-9);
}

#[test]
fn an_id_depends_on_the_success_and_the_pages_only() {
    let mut quiet = PAID.to_vec();
    quiet.remove(1);
    let id = |m: &[&str], event: &str| {
        read(&[("a", m), ("b", m), ("c", m)]).paths(event).2[0]
            .id
            .clone()
    };
    assert_eq!(id(PAID, "paid"), id(quiet.as_slice(), "paid"));
    assert_ne!(id(PAID, "paid"), id(&PAID[2..], "paid"));
}
