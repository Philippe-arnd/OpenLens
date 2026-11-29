//! The show/hide script of password fields (#827, D-132) and the Copy
//! button of the blocks to paste into a coding agent (#841, D-135): their
//! routes and the policy of the pages that load them.

use super::*;

/// The policy of every dashboard page: no script at all.
const NO_SCRIPT: &str = "default-src 'none'; style-src 'self'; img-src 'self' data:; form-action 'self'; frame-ancestors 'none'; base-uri 'none'";

/// The same policy plus same-origin scripts, for the pages that hold a
/// password field (and so the toggle's script). Inline code and `eval`
/// stay refused: neither `'unsafe-inline'` nor `'unsafe-eval'` is given.
const PASSWORD_PAGE: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; form-action 'self'; frame-ancestors 'none'; base-uri 'none'";

/// The page's policy: `script-src 'self'` only when the page holds the
/// toggle's or the Copy button's exact `<script>` element, which escaped
/// text cannot produce.
pub(super) fn csp(page: &str) -> &'static str {
    if page.contains(openlens_ui::password_toggle_tag()) || page.contains(openlens_ui::copy_tag()) {
        PASSWORD_PAGE
    } else {
        NO_SCRIPT
    }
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

    #[test]
    fn a_password_page_allows_its_own_scripts_and_no_inline_one() {
        let errors = openlens_ui::FormErrors::new();
        for csp in [
            policy(openlens_ui::welcome(false, true, &errors)),
            policy(openlens_ui::login(false, false, false, true)),
        ] {
            assert!(csp.contains("script-src 'self';"), "{csp}");
            assert!(!csp.contains("unsafe-inline") && !csp.contains("unsafe-eval"));
            assert!(csp.contains("frame-ancestors 'none'"), "{csp}");
        }
    }

    #[test]
    fn a_page_without_a_password_field_keeps_the_no_script_policy() {
        let errors = openlens_ui::FormErrors::new();
        for csp in [
            policy(openlens_ui::welcome(false, false, &errors)),
            policy(openlens_ui::login(false, false, false, false)),
            policy(openlens_ui::message("Not found", "No such project.")),
            // The script's address as text is escaped, never the element.
            policy(openlens_ui::message(
                "x",
                openlens_ui::password_toggle_tag(),
            )),
        ] {
            assert!(!csp.contains("script-src"), "{csp}");
            assert!(csp.contains("default-src 'none'"), "{csp}");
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

    /// D-135: the pages with a block to paste allow their Copy script;
    /// the text of its tag does not.
    #[tokio::test]
    async fn a_page_with_a_block_to_paste_allows_its_copy_script() {
        let agent = openlens_ui::setup_agent(&openlens_ui::AgentSetup {
            url: "https://ol.example.com",
            token: Some("olt_abc"),
            ..openlens_ui::AgentSetup::default()
        });
        assert!(policy(agent).contains("script-src 'self';"));
        let text = policy(openlens_ui::message("x", openlens_ui::copy_tag()));
        assert!(!text.contains("script-src"), "{text}");
        let ok = copy_js(Path(openlens_ui::copy_file().to_owned())).await;
        assert_eq!(ok.status(), StatusCode::OK);
        let old = copy_js(Path("0000000000000000.js".to_owned())).await;
        assert_eq!(old.status(), StatusCode::NOT_FOUND);
    }
}
