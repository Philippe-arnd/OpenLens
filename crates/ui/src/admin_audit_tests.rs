use super::*;

const NOW: i64 = 1_800_000_000; // 15 January 2027, 08:00 UTC

fn made(id: i64, at: i64, by: Actor) -> Entry {
    Entry {
        id,
        at,
        actor: String::new(),
        by,
        project: Some("shop".into()),
        action: "flag.save".into(),
        detail: "beta to 20%".into(),
    }
}

fn person(name: &str) -> Actor {
    Actor {
        name: name.into(),
        kind: ActorKind::Person,
        owner: None,
    }
}

fn view(entries: Vec<Entry>) -> AuditView {
    AuditView {
        entries,
        filters: AuditFilters::default(),
        projects: vec![("shop".into(), "Shop front".into())],
        people: vec![("ann".into(), "Ann Lee".into())],
        more: AuditMore::No,
        tz: "UTC".into(),
    }
}

#[test]
fn entries_are_under_their_day_in_the_zone_of_the_reader() {
    let now = DateTime::from_timestamp(NOW, 0).unwrap();
    let mut v = view(vec![
        made(4, NOW - 60, person("Ann")),
        made(3, NOW - 9 * 3600, person("Ann")),
        made(2, NOW - 86_400, person("Ann")),
        made(1, NOW - 40 * 86_400, person("Ann")),
    ]);
    let html = days(&v, now).into_string();
    let heads: Vec<&str> = html
        .split("<h3>")
        .skip(1)
        .filter_map(|h| h.split("</h3>").next())
        .collect();
    assert_eq!(heads, ["Today", "Yesterday", "6 December 2026"]);
    assert!(html.contains("07:59") && html.contains("Shop front"));
    // Nine hours before 08:00 UTC is the same day in Tokyo.
    v.tz = "Asia/Tokyo".into();
    let html = days(&v, now).into_string();
    let today = html.split("Yesterday").next().unwrap();
    assert_eq!(today.matches("<li").count(), 2, "{html}");
}

#[test]
fn an_agent_has_the_name_of_its_token_and_its_owner() {
    let of = |name: &str, kind, owner: Option<&str>| {
        who(&Actor {
            name: name.into(),
            kind,
            owner: owner.map(str::to_owned),
        })
    };
    let agent = of("Coding agent", ActorKind::Token, Some("Ann Lee"));
    assert_eq!(
        agent,
        ("Coding agent".into(), Some("Token of Ann Lee".into()))
    );
    assert_eq!(
        of("admin token", ActorKind::Token, None).0,
        "The admin token"
    );
    assert_eq!(of("OpenLens", ActorKind::Server, None).0, "OpenLens itself");
    assert_eq!(
        of("anonymous", ActorKind::Unknown, None).0,
        "Somebody not signed in"
    );
    assert_eq!(of("owner", ActorKind::Person, None).0, "The owner");
}

#[test]
fn a_text_is_escaped_and_the_code_is_not_on_the_page() {
    let mut e = made(1, NOW, person("<b>Ann</b>"));
    e.detail = "<script>x</script> to 20%".into();
    let html = audit(&view(vec![e])).into_string();
    assert!(html.contains("Set a flag: &lt;script&gt;x&lt;/script&gt; to 20%"));
    assert!(html.contains("&lt;b&gt;Ann&lt;/b&gt;"));
    assert!(!html.contains("flag.save"), "{html}");
}

#[test]
fn show_more_and_export_keep_the_filters() {
    let mut v = view(vec![made(7, NOW, person("Ann"))]);
    v.filters = AuditFilters {
        text: "a & b".into(),
        project: "shop".into(),
        actor: String::new(),
    };
    v.more = AuditMore::Limit(200);
    let html = audit(&v).into_string();
    let kept = "text=a%20%26%20b&amp;project=shop";
    assert!(
        html.contains(&format!("href=\"/audit.csv?{kept}\"")),
        "{html}"
    );
    assert!(html.contains(&format!("href=\"/audit?{kept}&amp;limit=200#e-7\"")));
    v.more = AuditMore::Before(7);
    let html = audit(&v).into_string();
    assert!(html.contains(&format!("href=\"/audit?{kept}&amp;before=7\"")));
}

#[test]
fn an_empty_log_and_no_result_are_not_the_same() {
    let mut v = view(vec![]);
    assert!(audit(&v).into_string().contains("Nothing yet."));
    v.filters.actor = "someone gone".into();
    let html = audit(&v).into_string();
    assert!(html.contains("Nothing found.") && html.contains("Show the whole log"));
    // What was asked stays chosen, also when it is not in the list.
    assert!(
        html.contains(r#"<option value="someone gone" selected>"#),
        "{html}"
    );
}
