//! The show/hide script of password fields (#827, D-132) and the Copy
//! button of the blocks to paste into a coding agent (#841, D-135): their
//! routes, and the policy of every dashboard page (D-136).

use super::*;

/// The policy of every dashboard page (D-136): its own first-party
/// scripts from the same origin, nothing else. Inline code and `eval` stay
/// refused: neither `'unsafe-inline'` nor `'unsafe-eval'` is given, and no
/// other origin is named.
const DASHBOARD: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; form-action 'self'; frame-ancestors 'none'; base-uri 'none'";

/// The page's policy. Since D-136 it no longer depends on which scripts the
/// page holds: every dashboard page may load its first-party scripts.
pub(super) fn csp(_page: &str) -> &'static str {
    DASHBOARD
}

/// The script at its content-hashed URL, cached for a year like the
/// stylesheet (#579). Only the current name answers.
pub(super) async fn password_toggle_js(Path(file): Path<String>) -> Response {
    if file != openlens_ui::password_toggle_file() {
        return StatusCode::NOT_FOUND.into_response();
    }
    (
        [
            (
                header::CONTENT_TYPE,
                "application/javascript; charset=utf-8",
            ),
            (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        openlens_ui::PASSWORD_TOGGLE_JS,
    )
        .into_response()
}

/// The Copy button's script (D-135), like [`password_toggle_js`].
pub(super) async fn copy_js(Path(file): Path<String>) -> Response {
    if file != openlens_ui::copy_file() {
        return StatusCode::NOT_FOUND.into_response();
    }
    (
        [
            (
                header::CONTENT_TYPE,
                "application/javascript; charset=utf-8",
            ),
            (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        openlens_ui::COPY_JS,
    )
        .into_response()
}

/// The browser-zone script (#858, D-136), like [`password_toggle_js`].
pub(super) async fn tz_js(Path(file): Path<String>) -> Response {
    if file != openlens_ui::tz_file() {
        return StatusCode::NOT_FOUND.into_response();
    }
    (
        [
            (
                header::CONTENT_TYPE,
                "application/javascript; charset=utf-8",
            ),
            (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        openlens_ui::TZ_JS,
    )
        .into_response()
}

/// The action dialogs' focus script (#1028 B2, D-136), like
/// [`password_toggle_js`].
pub(super) async fn dialog_js(Path(file): Path<String>) -> Response {
    if file != openlens_ui::dialog_file() {
        return StatusCode::NOT_FOUND.into_response();
    }
    (
        [
            (
                header::CONTENT_TYPE,
                "application/javascript; charset=utf-8",
            ),
            (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        openlens_ui::DIALOG_JS,
    )
        .into_response()
}

/// The script of the dialog that sets a goal (#1338, D-136), like
/// [`password_toggle_js`].
pub(super) async fn goal_js(Path(file): Path<String>) -> Response {
    if file != openlens_ui::goal_file() {
        return StatusCode::NOT_FOUND.into_response();
    }
    (
        [
            (
                header::CONTENT_TYPE,
                "application/javascript; charset=utf-8",
            ),
            (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        openlens_ui::GOAL_JS,
    )
        .into_response()
}

/// The script of the cards of Next actions (#1329, D-136), like
/// [`password_toggle_js`].
pub(super) async fn cards_js(Path(file): Path<String>) -> Response {
    if file != openlens_ui::cards_file() {
        return StatusCode::NOT_FOUND.into_response();
    }
    (
        [
            (
                header::CONTENT_TYPE,
                "application/javascript; charset=utf-8",
            ),
            (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        openlens_ui::CARDS_JS,
    )
        .into_response()
}

/// The info bubbles' hover script (#1304, D-136), like
/// [`password_toggle_js`].
pub(super) async fn info_js(Path(file): Path<String>) -> Response {
    if file != openlens_ui::info_file() {
        return StatusCode::NOT_FOUND.into_response();
    }
    (
        [
            (
                header::CONTENT_TYPE,
                "application/javascript; charset=utf-8",
            ),
            (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        openlens_ui::INFO_JS,
    )
        .into_response()
}

/// The Ctrl K palette's script (#1028 B3, D-136), like
/// [`password_toggle_js`].
pub(super) async fn palette_js(Path(file): Path<String>) -> Response {
    if file != openlens_ui::palette_file() {
        return StatusCode::NOT_FOUND.into_response();
    }
    (
        [
            (
                header::CONTENT_TYPE,
                "application/javascript; charset=utf-8",
            ),
            (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        openlens_ui::PALETTE_JS,
    )
        .into_response()
}

/// The toasts' script (#1028 B4, D-136), like [`password_toggle_js`].
pub(super) async fn toast_js(Path(file): Path<String>) -> Response {
    if file != openlens_ui::toast_file() {
        return StatusCode::NOT_FOUND.into_response();
    }
    (
        [
            (
                header::CONTENT_TYPE,
                "application/javascript; charset=utf-8",
            ),
            (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        openlens_ui::TOAST_JS,
    )
        .into_response()
}

/// The self-applying filters' script (#1028 B4, D-136), like
/// [`password_toggle_js`].
pub(super) async fn filters_js(Path(file): Path<String>) -> Response {
    if file != openlens_ui::filters_file() {
        return StatusCode::NOT_FOUND.into_response();
    }
    (
        [
            (
                header::CONTENT_TYPE,
                "application/javascript; charset=utf-8",
            ),
            (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        openlens_ui::FILTERS_JS,
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(m: Markup) -> String {
        let r = html(StatusCode::OK, m);
        r.headers()
            .get(header::CONTENT_SECURITY_POLICY)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_owned()
    }

    /// D-136: every dashboard page, with or without a script of its own,
    /// sends the same policy: same-origin scripts only, no inline code, no
    /// `eval`, no foreign origin.
    #[test]
    fn every_dashboard_page_allows_only_its_own_origin_scripts() {
        let errors = openlens_ui::FormErrors::new();
        for csp in [
            policy(openlens_ui::welcome(false, true, &errors)),
            policy(openlens_ui::welcome(false, false, &errors)),
            policy(openlens_ui::login(false, false, false, true)),
            policy(openlens_ui::message("Not found", "No such project.")),
            policy(openlens_ui::setup_agent(&openlens_ui::AgentSetup {
                url: "https://ol.example.com",
                token: Some("olt_abc"),
                ..openlens_ui::AgentSetup::default()
            })),
        ] {
            assert!(csp.contains("default-src 'none'"), "{csp}");
            assert!(csp.contains("script-src 'self';"), "{csp}");
            assert!(csp.contains("frame-ancestors 'none'"), "{csp}");
            assert!(!csp.contains("unsafe"), "{csp}");
            // No other origin: no scheme, no wildcard.
            assert!(!csp.contains("http") && !csp.contains('*'), "{csp}");
        }
    }

    #[tokio::test]
    async fn the_script_answers_at_its_hashed_name_only() {
        let file = openlens_ui::password_toggle_file().to_owned();
        let ok = password_toggle_js(Path(file)).await;
        assert_eq!(ok.status(), StatusCode::OK);
        assert_eq!(
            ok.headers()
                .get(header::CACHE_CONTROL)
                .map(|v| v.as_bytes()),
            Some(&b"public, max-age=31536000, immutable"[..])
        );
        let old = password_toggle_js(Path("0000000000000000.js".to_owned())).await;
        assert_eq!(old.status(), StatusCode::NOT_FOUND);
    }

    /// D-135: the Copy script answers at its hashed name only.
    #[tokio::test]
    async fn the_copy_script_answers_at_its_hashed_name_only() {
        let agent = openlens_ui::setup_agent(&openlens_ui::AgentSetup {
            url: "https://ol.example.com",
            token: Some("olt_abc"),
            ..openlens_ui::AgentSetup::default()
        });
        assert!(policy(agent).contains("script-src 'self';"));
        let ok = copy_js(Path(openlens_ui::copy_file().to_owned())).await;
        assert_eq!(ok.status(), StatusCode::OK);
        let old = copy_js(Path("0000000000000000.js".to_owned())).await;
        assert_eq!(old.status(), StatusCode::NOT_FOUND);
    }

    /// #1028 B2: the dialog script answers at its hashed name only.
    #[tokio::test]
    async fn the_dialog_script_answers_at_its_hashed_name_only() {
        let ok = dialog_js(Path(openlens_ui::dialog_file().to_owned())).await;
        assert_eq!(ok.status(), StatusCode::OK);
        let old = dialog_js(Path("0000000000000000.js".to_owned())).await;
        assert_eq!(old.status(), StatusCode::NOT_FOUND);
    }

    /// #1338: the script of the goal dialog answers at its hashed name only.
    #[tokio::test]
    async fn the_goal_script_answers_at_its_hashed_name_only() {
        let ok = goal_js(Path(openlens_ui::goal_file().to_owned())).await;
        assert_eq!(ok.status(), StatusCode::OK);
        let old = goal_js(Path("0000000000000000.js".to_owned())).await;
        assert_eq!(old.status(), StatusCode::NOT_FOUND);
    }

    /// #1329: the script of the cards answers at its hashed name only.
    #[tokio::test]
    async fn the_cards_script_answers_at_its_hashed_name_only() {
        let ok = cards_js(Path(openlens_ui::cards_file().to_owned())).await;
        assert_eq!(ok.status(), StatusCode::OK);
        let old = cards_js(Path("0000000000000000.js".to_owned())).await;
        assert_eq!(old.status(), StatusCode::NOT_FOUND);
    }

    /// #1304: the info bubbles' script answers at its hashed name only.
    #[tokio::test]
    async fn the_info_script_answers_at_its_hashed_name_only() {
        let ok = info_js(Path(openlens_ui::info_file().to_owned())).await;
        assert_eq!(ok.status(), StatusCode::OK);
        let old = info_js(Path("0000000000000000.js".to_owned())).await;
        assert_eq!(old.status(), StatusCode::NOT_FOUND);
    }

    /// #1028 B4: the toast and filter scripts answer at their hashed
    /// names only.
    #[tokio::test]
    async fn the_toast_and_filter_scripts_answer_at_their_hashed_names_only() {
        let ok = toast_js(Path(openlens_ui::toast_file().to_owned())).await;
        assert_eq!(ok.status(), StatusCode::OK);
        let old = toast_js(Path("0000000000000000.js".to_owned())).await;
        assert_eq!(old.status(), StatusCode::NOT_FOUND);
        let ok = filters_js(Path(openlens_ui::filters_file().to_owned())).await;
        assert_eq!(ok.status(), StatusCode::OK);
        let old = filters_js(Path(openlens_ui::filters_file().replace(".js", "0.js"))).await;
        assert_eq!(old.status(), StatusCode::NOT_FOUND);
    }

    /// #1028 B3: the palette script answers at its hashed name only.
    #[tokio::test]
    async fn the_palette_script_answers_at_its_hashed_name_only() {
        let ok = palette_js(Path(openlens_ui::palette_file().to_owned())).await;
        assert_eq!(ok.status(), StatusCode::OK);
        let old = palette_js(Path("0000000000000000.js".to_owned())).await;
        assert_eq!(old.status(), StatusCode::NOT_FOUND);
    }
}
