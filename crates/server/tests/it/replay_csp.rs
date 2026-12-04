//! The replay player's Content Security Policy (D-143).

/// Anyone with the public key can forge a recording, so what the player
/// loads stays on this server: no remote host may see the analyst.
pub(crate) fn stays_on_this_server(csp: &str) {
    for name in ["style-src", "img-src", "font-src", "media-src"] {
        let directive = csp
            .split(';')
            .map(str::trim)
            .find(|d| d.starts_with(name))
            .unwrap_or_else(|| panic!("{name} missing: {csp}"));
        assert!(
            !directive.contains("https:")
                && !directive.contains("http:")
                && !directive.split_whitespace().any(|w| w == "*"),
            "{directive}"
        );
    }
}
