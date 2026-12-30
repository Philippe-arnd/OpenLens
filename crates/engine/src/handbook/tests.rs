#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::*;

fn user(email: &str, name: Option<&str>) -> User {
    User {
        id: email.to_owned(),
        email: email.to_owned(),
        role: "viewer".to_owned(),
        projects: None,
        created_at: "2026-12-01T00:00:00Z".to_owned(),
        name: name.map(str::to_owned),
        timezone: None,
        disabled: false,
        last_sign_in: None,
        oidc_iss: None,
        oidc_sub: None,
    }
}

#[test]
fn an_owner_maps_to_one_team_member_or_says_why_not() {
    let mut team = vec![
        user("ana@example.com", Some("Ana Lima")),
        user("bo@example.com", Some("Bo")),
        user("bo2@example.com", Some("bo")),
        user("cy@example.com", None),
    ];
    // By email or a unique display name, case aside: the name is shown,
    // never the email.
    let o = owner_of("ANA@example.com", &team, "default");
    assert_eq!(o.member.as_deref(), Some("Ana Lima"));
    assert_eq!(
        owner_of("ana lima", &team, "default").member.as_deref(),
        Some("Ana Lima")
    );
    assert_eq!(
        owner_of("cy@example.com", &team, "default")
            .member
            .as_deref(),
        Some("a team member")
    );
    // A team name, an ambiguous name: not routed, and why.
    let why = |w: &str, team: &[User]| owner_of(w, team, "default").not_routed;
    assert_eq!(
        why("product", &team),
        Some("no team member has this email or display name")
    );
    assert_eq!(
        why("Bo", &team),
        Some("several team members have this display name")
    );
    // Disabled, or not on the project.
    team[0].disabled = true;
    assert_eq!(why("Ana Lima", &team), Some("this team member is disabled"));
    team[0].disabled = false;
    team[0].projects = Some(vec!["other".to_owned()]);
    assert_eq!(
        why("ana@example.com", &team),
        Some("this team member cannot see the project")
    );
}

fn ticket(title: &str, subject: &str, metric: Option<&str>, closed: bool) -> Ticket {
    serde_json::from_value(serde_json::json!({
        "fp": title, "kind": "insight", "subject": subject, "title": title,
        "metric": metric, "created": "2026-12-01",
        "closed": closed.then_some("2026-12-10"),
        "outcome": closed.then_some(["improved", "+6 pts"]),
    }))
    .unwrap()
}

fn goal(kpi: &str) -> crate::goals::Goal {
    serde_json::from_value(serde_json::json!({
        "id": kpi, "kpi": kpi, "target": 0.8, "up": true, "deadline": "2027-02-01",
        "baseline": 0.5, "created": "2026-12-01",
    }))
    .unwrap()
}

fn brief() -> HealthBrief {
    HealthBrief {
        summary: "Most people use it.".to_owned(),
        users: 40,
        active: 50,
        completion: Some((60, 100)),
        feedback: Some((12, Some(4.2))),
        targets: Vec::new(),
    }
}

#[test]
fn every_feature_is_listed_by_area_and_the_markdown_says_the_same() {
    let map = openlens_featuremap::parse(
        "features:
  - key: checkout
    name: Checkout
    area: Buying
    owner: ana@example.com
    success: paid
    entry: { routes: ['/pay', '/pay/:id'] }
    purpose: Pay for the cart
    targets: { completion: 0.8 }
  - key: settings
    name: Settings
    owner: product
  - key: cart
    name: Cart
    area: Buying
",
    )
    .map
    .unwrap();
    let team = vec![user("ana@example.com", Some("Ana Lima"))];
    let tickets = vec![
        ticket(
            "Make paying faster",
            "drop:checkout",
            Some("success:checkout"),
            true,
        ),
        ticket("Unrelated", "fp-123", None, false),
    ];
    let history = crate::inforce::History::default();
    let mut read = Read {
        at: Utc::now(),
        version: 3,
        features: BTreeMap::new(),
        uses: Some(Uses {
            period: Some("Last 28 days".to_owned()),
            features: BTreeMap::from([
                (
                    "checkout".to_owned(),
                    Used {
                        users: 12,
                        share: Some(0.4),
                        finished_users: Some(6),
                        finished: Some(0.5),
                    },
                ),
                (
                    "settings".to_owned(),
                    Used {
                        users: 3,
                        share: Some(0.1),
                        ..Used::default()
                    },
                ),
            ]),
        }),
    };
    read.features.insert("checkout".to_owned(), brief());
    let findings = Ok(BTreeMap::from([(
        "checkout".to_owned(),
        Noted {
            id: 1,
            conclusion: "painful".to_owned(),
            reason: "One in three gives up.".to_owned(),
            priority: None,
            next_step: None,
            by: "by agent, 27 Dec 2026".to_owned(),
        },
    )]));
    let goals = [goal("success:checkout"), goal("wau")];
    let waiting = BTreeMap::from([("checkout".to_owned(), 1)]);
    let sources = |health| Sources {
        project: "default",
        environment: "production",
        map: &map,
        version: 3,
        health,
        goals: Some(&goals),
        waiting: Some(&waiting),
        tickets: &tickets,
        findings: &findings,
        history: &history,
        users: &team,
        digest_to: &[],
    };

    // While the health is being read: every feature, said so.
    let h = build(&sources(None));
    assert_eq!(h.features, 3);
    let names: Vec<Option<&str>> = h.areas.iter().map(|a| a.name.as_deref()).collect();
    assert_eq!(
        names,
        [Some("Buying"), None],
        "the features without an area last"
    );
    let keys: Vec<&str> = h.areas[0].features.iter().map(|e| e.key.as_str()).collect();
    assert_eq!(keys, ["checkout", "cart"], "the map's order");
    assert!(h.health_read_at.is_none());
    assert!(h.notes[0].contains("being read"), "{:?}", h.notes);
    assert!(
        h.markdown.contains("- **Health:** Being read."),
        "{}",
        h.markdown
    );
    assert_eq!((h.owners_routed, h.owners_not_routed), (1, 1));
    // An owner who is no team member is an owner: only one feature has none.
    let nobody: Vec<&str> = h.without_owner.iter().map(|x| x.key.as_str()).collect();
    assert_eq!(nobody, ["cart"]);
    assert!(h.markdown.contains("- **Used by:** Being read."));
    assert!(
        h.notes
            .iter()
            .any(|n| n.starts_with("1 owner is not routed"))
    );

    // What the owner hears: named in alerts, or first in the digest too.
    assert!(
        h.markdown.contains(" (Ana Lima), named in alerts only"),
        "{}",
        h.markdown
    );
    let to = [team[0].email.clone()];
    let first = build(&Sources {
        digest_to: &to,
        ..sources(None)
    });
    let news = |k: usize| first.areas[0].features[k].owner_news;
    assert_eq!((news(0), news(1)), (Some("gets the digest first"), None));
    assert_eq!(first.areas[1].features[0].owner_news, None, "not routed");

    // Once read: the summary, the numbers and the targets.
    let h = build(&sources(Some(&read)));
    let checkout = &h.areas[0].features[0];
    assert_eq!(checkout.health.as_ref().map(|x| x.users), Some(40));
    assert_eq!(checkout.tickets.len(), 1, "only the ticket naming it");
    assert_eq!(checkout.tickets[0].state, "closed");
    assert_eq!(checkout.tickets[0].learned.as_deref(), Some("improved"));
    assert_eq!(
        checkout.owner.as_ref().and_then(|o| o.member.as_deref()),
        Some("Ana Lima")
    );
    let md = &h.markdown;
    for line in [
        "Without an owner: Cart.",
        "- **Used by:** 40% of the active people (12), 50% of them finish it (6)",
        "- **Used by:** 10% of the active people (3)\n",
        "- **Used by:** Could not be read right now.",
        "(Last 28 days)",
        "- **To decide:** 1 recommendation waits for a decision",
        "at least 80% by 2027-02-01",
        "- **Pages:** `/pay`, `/pay/:id`",
        "## Buying",
        "### Checkout (`checkout`)",
        "Pay for the cart",
        "- **Health:** Most people use it.",
        "- **Numbers:** used by 40 of 50 active users · task completion 60% (60 of 100 sessions) · 12 feedbacks, 4.2 / 5",
        "- **Owner:** ana@example.com (Ana Lima)",
        "- **Targets:** completion 80% (not read yet)",
        "- **Tickets:** “Make paying faster” (closed, improved)",
        "## No area",
        "- **Finding:** painful: One in three gives up. (by agent, 27 Dec 2026)",
        "- **Owner:** product (not routed: no team member has this email or display name)",
        "- **Health:** Could not be read right now: see its page.",
    ] {
        assert!(md.contains(line), "{line} missing:\n{md}");
    }
    // A goal on the whole app is not one of a feature.
    let of = |i: usize| h.areas[0].features[i].goals.as_ref().map(Vec::len);
    assert_eq!((of(0), of(1)), (Some(1), Some(0)));

    // Unread is not none.
    let unread = build(&Sources {
        goals: None,
        waiting: None,
        ..sources(Some(&read))
    });
    let cart = &unread.areas[0].features[1];
    assert!(cart.goals.is_none() && cart.waiting.is_none());
    for line in [
        "> The goals could not be read now.",
        "> What waits for a decision could not be read now.",
        "- **Goals:** Could not be read right now.",
        "- **Pages:** `/pay`, `/pay/:id`",
    ] {
        assert!(unread.markdown.contains(line), "{line}");
    }
    // Never a team member's email beyond what the map wrote.
    assert!(!md.contains("bo@"), "{md}");
}
