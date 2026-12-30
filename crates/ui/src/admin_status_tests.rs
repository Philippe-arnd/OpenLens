use super::*;

fn row(id: &str, place: Option<usize>, environments: Option<&[&str]>) -> InstanceStatusRow {
    InstanceStatusRow {
        project: id.into(),
        name: id.to_uppercase(),
        environments: environments.map(|e| e.iter().map(|&e| e.to_owned()).collect()),
        place,
        ..InstanceStatusRow::default()
    }
}

fn view() -> InstanceStatusSettings<'static> {
    InstanceStatusSettings {
        enabled: true,
        title: "Our apps".into(),
        url: "https://lens.example.com/status".into(),
        rows: vec![
            row("shop", Some(1), Some(&["production", "staging"])),
            row("office", None, Some(&["production"])),
            row("landing", None, None),
        ],
        max: 20,
        ..InstanceStatusSettings::default()
    }
}

fn page(v: &InstanceStatusSettings<'_>) -> String {
    instance_status_settings(v).into_string()
}

/// The line of a project.
fn line(html: &str, id: &str) -> String {
    let from = html.find(&format!("id=\"line-p-{id}\"")).unwrap();
    let rest = &html[from..];
    let end = rest[1..].find("id=\"line-").unwrap_or(rest.len() - 1);
    rest[..=end].to_owned()
}

#[test]
fn a_project_says_what_is_public_and_what_would_be() {
    let html = page(&view());
    let shop = line(&html, "shop");
    assert!(shop.contains("Public here: production and staging."));
    assert!(shop.contains(r#"name="show""#) && shop.contains("edit=p-shop"));
    let office = line(&html, "office");
    assert!(office.contains("Turned on, production becomes public here."));
    assert!(office.contains(r#"name="show""#) && !office.contains("edit="));
    let landing = line(&html, "landing");
    assert!(landing.contains("Its own status page is off"));
    assert!(landing.contains("/p/landing/settings/sharing#status-page"));
    assert!(!landing.contains("<form"), "no switch: {landing}");
    assert!(html.contains("Open the page"));
}

#[test]
fn a_line_opens_on_its_name_its_link_and_its_place() {
    let mut v = view();
    v.open = Some("p-shop");
    v.rows[0].address = Some("https://shop.example.com".into());
    let html = page(&v);
    for field in ["name", "link", "place"] {
        assert!(html.contains(&format!("name=\"{field}\"")), "{field}");
    }
    assert!(html.contains("It makes https://shop.example.com public"));
    // A project that is not shown has nothing to open.
    v.open = Some("p-office");
    assert!(!page(&v).contains(r#"name="place""#));
}

#[test]
fn a_full_page_offers_no_other_project_and_says_why() {
    let mut v = view();
    v.max = 1;
    let html = page(&v);
    assert!(html.contains("at most. Take one off to show another"));
    assert!(line(&html, "shop").contains(r#"name="show""#));
    assert!(!line(&html, "office").contains("<form"));
}

#[test]
fn on_with_nothing_to_show_says_so_and_offers_no_dead_link() {
    let mut v = view();
    // Chosen, but its own page is off now.
    v.rows[0].environments = None;
    let html = page(&v);
    assert!(html.contains("No project is shown yet") && !html.contains("Open the page"));
    assert!(line(&html, "shop").contains("It comes back here"));
}
