//! The request path as the request log writes it (GHSA-cw55-f4wj-33cv):
//! a route whose path carries a credential is logged with that part
//! replaced, so whoever reads the log cannot replay it.
//!
//! The routes with a secret in their path:
//! - `/hooks/deploy/{secret}`, a deploy hook's secret (#504);
//! - `/check-in/{key}/{slug}`, a project key (#609); the SDK form
//!   `/check-in/{slug}` carries none and is logged as it is;
//! - `/l/{token}`, a single-use sign-in link, the owner link included;
//! - `/s/{token}`, a share link.

/// The path as logged: no secret in the path is ever written.
pub(crate) fn redact(path: &str) -> &str {
    if path.starts_with("/hooks/deploy/") {
        return "/hooks/deploy/<secret>";
    }
    if path.starts_with("/l/") {
        return "/l/<token>";
    }
    if path.starts_with("/s/") {
        return "/s/<token>";
    }
    match path.strip_prefix("/check-in/") {
        Some(rest) if rest.contains('/') => "/check-in/<key>/<slug>",
        _ => path,
    }
}

#[cfg(test)]
mod tests {
    use super::redact;

    #[test]
    fn a_deploy_hook_secret_is_never_logged() {
        assert!(!redact("/hooks/deploy/dh_abcdef").contains("dh_abcdef"));
    }

    #[test]
    fn a_check_in_key_is_never_logged() {
        let p = redact("/check-in/olk_secretkey/nightly-export");
        assert!(!p.contains("olk_secretkey"));
        // The SDK form has no key in its path: logged as it is.
        assert_eq!(
            redact("/check-in/nightly-export"),
            "/check-in/nightly-export"
        );
    }

    #[test]
    fn a_sign_in_link_token_is_never_logged() {
        assert!(!redact("/l/ll_ownertoken123").contains("ll_ownertoken123"));
    }

    #[test]
    fn a_share_link_token_is_never_logged() {
        assert!(!redact("/s/sh_sharetoken456").contains("sh_sharetoken456"));
    }

    #[test]
    fn other_paths_are_logged_as_they_are() {
        for p in ["/p/demo/uptime", "/sdk/s/openlens.js", "/settings", "/"] {
            assert_eq!(redact(p), p);
        }
    }
}
