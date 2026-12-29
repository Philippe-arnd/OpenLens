use super::{Settings, cert_checks};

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

#[test]
fn a_certificate_is_expired_from_its_last_second_on() {
    let now = chrono::Utc::now().timestamp();
    let failing = |env, at| -> Vec<(String, bool)> {
        cert_checks(env, "https://shop.example", at)
            .into_iter()
            .map(|(rule, failing, _)| (rule, failing))
            .collect()
    };
    let of = |cert, expired| {
        vec![
            ("cert".to_owned(), cert),
            ("cert_expired".to_owned(), expired),
        ]
    };
    assert_eq!(failing(None, now + 60 * 86_400), of(false, false));
    assert_eq!(failing(None, now + 3 * 86_400), of(true, false));
    assert_eq!(failing(None, now + 3600), of(true, false));
    // Expired: nothing says that the warning is over.
    for ago in [1, 3 * 3600, 5 * 86_400] {
        assert_eq!(
            failing(None, now - ago),
            [("cert_expired".to_owned(), true)],
            "{ago} s ago"
        );
        assert_eq!(
            failing(Some("staging"), now - ago),
            [("env:staging:cert_expired".to_owned(), true)]
        );
    }
}
