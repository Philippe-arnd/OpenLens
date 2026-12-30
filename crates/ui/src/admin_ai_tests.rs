use super::*;

fn project(id: &str, themes: Option<bool>, personal: Option<bool>) -> AiProject {
    AiProject {
        id: id.into(),
        name: id.to_uppercase(),
        themes,
        personal,
    }
}

fn view(set: bool) -> AiView<'static> {
    let stored = AiModel {
        preset: "custom".into(),
        provider: "openai-compatible".into(),
        base_url: "https://llm.example.com/v1".into(),
        model: "big".into(),
        fast_model: "small".into(),
    };
    AiView {
        from_env: false,
        presets: vec![],
        models: vec!["big".into()],
        active: set.then(|| stored.clone()),
        stored: if set { stored } else { AiModel::default() },
        typed: None,
        key_set: set,
        budget: 400_000,
        projects: Some(vec![
            project("a", Some(true), Some(false)),
            project("b", Some(false), Some(false)),
            project("c", None, Some(true)),
        ]),
        open: None,
        test: None,
        notice: None,
        error: None,
        errors: FormErrors::new(),
        tz: "UTC",
    }
}

fn page(v: &AiView<'_>) -> String {
    ai_settings(v).into_string()
}

#[test]
fn each_line_opens_alone_and_the_values_stay_beside_it() {
    let mut v = view(true);
    let closed = page(&v);
    assert!(closed.contains("https://llm.example.com/v1") && closed.contains("big"));
    assert!(closed.contains("Saved") && !closed.contains("type=\"password\""));
    v.open = Some("model");
    let html = page(&v);
    assert!(html.contains(r#"name="fast_model""#) && html.contains(r#"<option value="big">"#));
    assert!(!html.contains(r#"name="base_url""#), "one line at a time");
    v.open = Some("server");
    v.typed = Some(AiModel {
        base_url: "https://typed.example.com".into(),
        ..AiModel::default()
    });
    v.errors = FormErrors::form("no answer");
    let html = page(&v);
    assert!(html.contains("https://typed.example.com") && html.contains("No answer"));
    v.open = Some("key");
    let html = page(&v);
    assert!(html.contains("Remove the key") && html.contains(r#"name="key""#));
}

#[test]
fn off_leaves_only_the_server_to_set() {
    let html = page(&view(false));
    assert!(html.contains("edit=server") && !html.contains("edit=model"));
    assert!(!html.contains("Remove the key"));
    assert!(!html.contains("Test the model") && html.contains("Off until a server is set"));
}

#[test]
fn a_key_kept_while_off_can_be_removed_and_a_missing_one_is_said() {
    let mut v = view(false);
    v.key_set = true;
    assert!(page(&v).contains("Remove the key"));
    v.key_set = false;
    v.stored.preset = "openai".into();
    let html = page(&v);
    assert!(html.contains("Not in use") && html.contains("edit=key"));
    assert!(!html.contains("Test the model"));
}

#[test]
fn the_environment_shows_and_nothing_can_be_pressed() {
    let mut v = view(true);
    v.from_env = true;
    v.open = Some("server");
    let html = page(&v);
    assert!(html.contains("Set by the environment") && !html.contains("edit=server"));
    assert!(!html.contains(r#"name="base_url""#));
}

#[test]
fn the_choices_of_the_projects_are_counted_and_an_unread_one_is_said() {
    let mut v = view(true);
    let html = page(&v);
    assert!(html.contains("On in 1 of 2 projects. 1 project could not be read now"));
    assert!(html.contains("On in 1 of 3 projects"));
    v.open = Some("themes");
    let html = page(&v);
    for (id, posts) in [("a", true), ("b", true), ("c", false)] {
        let action = format!(r#"action="/p/{id}/feedback/themes""#);
        assert_eq!(html.contains(&action), posts, "{id}");
    }
    assert_eq!(html.matches(r#"name="back" value="ai""#).count(), 2);
    v.open = Some("personal");
    let html = page(&v);
    assert!(html.contains("the ids of people") && html.contains("/p/c/ask/privacy"));
    v.projects = None;
    assert!(page(&v).contains("The projects could not be read now"));
}

#[test]
fn a_test_says_its_result_beside_its_button() {
    let mut v = view(true);
    v.test = Some(AiTest {
        ok: false,
        said: "The test failed: no route".into(),
        at: chrono::Utc::now(),
    });
    let html = page(&v);
    let row = &html[html.find("id=\"test\"").unwrap()..];
    let row = &row[..row.find("</section>").unwrap()];
    assert!(row.contains("The test failed: no route") && row.contains(" at "));
}
