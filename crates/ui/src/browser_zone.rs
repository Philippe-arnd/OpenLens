//! The browser's time zone (#858): a first-party enhancement script under
//! the rule of D-136 that sets the `tz` cookie to the zone the browser
//! reports. The server reads it first, then My profile's zone, then UTC.
//! The server adds it to every dashboard page it serves ([`with_tz_script`]);
//! share links and status pages, which run no script, never get it.
//!
//! Progressive enhancement: without it, times follow My profile, else UTC.

/// The script, served at [`tz_src`].
pub const TZ_JS: &str = include_str!("../assets/tz.js");

/// The script's file name under `/assets/tz/`: the start of its SHA-256
/// and `.js`, cached a year (#579).
pub fn tz_file() -> &'static str {
    static FILE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    FILE.get_or_init(|| crate::hashed_name(TZ_JS, "js"))
}

/// Where the pages load the script: `/assets/tz/<hash>.js`.
pub fn tz_src() -> &'static str {
    static SRC: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SRC.get_or_init(|| format!("/assets/tz/{}", tz_file()))
}

/// The script's exact element.
pub fn tz_tag() -> &'static str {
    static TAG: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    TAG.get_or_init(|| format!("<script src=\"{}\" defer></script>", tz_src()))
}

/// `page` with the script at the end of its head. A page without a head
/// (a fragment) is left as it is. Escaped text never holds `</head>`, so
/// the first one is the page's own.
pub fn with_tz_script(page: String) -> String {
    match page.find("</head>") {
        Some(at) => {
            let mut out = String::with_capacity(page.len() + tz_tag().len());
            out.push_str(&page[..at]);
            out.push_str(tz_tag());
            out.push_str(&page[at..]);
            out
        }
        None => page,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_script_lands_once_in_the_head_and_never_from_text() {
        let page = crate::message("Not found", "</head><p>x</p>").into_string();
        let with = super::with_tz_script(page.clone());
        assert_eq!(with.matches(super::tz_tag()).count(), 1);
        let head_end = with.find("</head>").unwrap_or(0);
        assert!(with.find(super::tz_tag()).is_some_and(|at| at < head_end));
        assert_eq!(with.len(), page.len() + super::tz_tag().len());
        // A fragment stays a fragment.
        assert_eq!(super::with_tz_script("<p>x</p>".into()), "<p>x</p>");
    }
}
