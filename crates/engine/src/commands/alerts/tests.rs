use super::Settings;

#[test]
fn settings_have_defaults_and_are_checked() {
    let s = Settings::default();
    assert!(s.down && s.cert && s.budget_spent && s.email && s.validate().is_ok());
    assert!(
        Settings {
            health_path: "healthz".into(),
            ..s.clone()
        }
        .validate()
        .is_err()
    );
    assert!(Settings { down_wait: 0, ..s }.validate().is_err());
    let partial: Settings =
        serde_json::from_str(r#"{"cert": false, "traffic": false}"#).unwrap_or_default();
    assert!(
        !partial.cert && partial.down,
        "missing fields take the defaults, former ones are left out"
    );
    for old in super::REPLACED {
        assert!(super::replaced(old).is_some_and(|m| m.contains("alert rules")));
    }
    assert!(super::replaced("cert").is_none());
}
