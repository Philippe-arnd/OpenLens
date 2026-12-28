//! `help:` at the top of the map (#1104, D-220): where the app's own help
//! lives, as its links write it. A click on a link to one of these
//! addresses is a person asking for help.

use super::{Issue, err};

/// Most help addresses in a map.
pub const MAX_HELP: usize = 20;
/// Longest help address, in bytes.
pub const MAX_HELP_LEN: usize = 150;

/// `link` as it is compared: trimmed, without its last slash.
fn base(link: &str) -> &str {
    link.trim().trim_end_matches('/')
}

/// Is this an address a link can point to: a path of the app (`/help`) or
/// a full address (`https://docs.example.com`), without query or fragment?
#[must_use]
pub fn valid_help(link: &str) -> bool {
    let b = base(link);
    let rest = b
        .strip_prefix("https://")
        .or_else(|| b.strip_prefix("http://"))
        .or_else(|| b.strip_prefix('/'));
    b.len() <= MAX_HELP_LEN
        && rest.is_some_and(|r| !r.is_empty() && !r.starts_with('/'))
        && b.bytes()
            .all(|c| c.is_ascii_graphic() && !matches!(c, b'"' | b'\'' | b'\\' | b'?' | b'#'))
}

/// The issues of the `help:` section.
pub(super) fn check(help: &[String], v: &mut Vec<Issue>) {
    if help.len() > MAX_HELP {
        v.push(err("help", format!("at most {MAX_HELP} addresses")));
    }
    for (i, link) in help.iter().enumerate() {
        if !valid_help(link) {
            v.push(err(
                format!("help[{i}]"),
                format!(
                    "write the address as the app's links do, `/help` or `https://docs.example.com` ({MAX_HELP_LEN} characters at most, no `?` or `#`)"
                ),
            ));
        }
    }
}

/// The beginnings of the stored link (`$href`) of a click to one of
/// `help`: the address itself, a page under it, or an anchor in it, each
/// as the click's properties write it. Invalid addresses are left out.
#[must_use]
pub fn href_marks(help: &[String]) -> Vec<String> {
    help.iter()
        .take(MAX_HELP)
        .filter(|l| valid_help(l))
        .flat_map(|l| ['"', '/', '#'].map(|end| format!("\"$href\":\"{}{end}", base(l))))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_help_address_covers_its_pages_and_not_its_neighbours() {
        let marks = href_marks(&["/help/".into(), "https://docs.example.com".into()]);
        let hit = |props: &str| marks.iter().any(|m| props.contains(m.as_str()));
        assert!(hit(r#"{"$href":"/help"}"#));
        assert!(hit(r#"{"$href":"/help/export"}"#));
        assert!(hit(r#"{"$href":"/help#export"}"#));
        assert!(hit(r#"{"$href":"https://docs.example.com/a"}"#));
        assert!(!hit(r#"{"$href":"/helpers"}"#));
        assert!(!hit(r#"{"$href":"https://docs.example.com.evil.test"}"#));
    }

    #[test]
    fn an_address_that_is_none_is_refused() {
        for bad in ["", "/", "help", "https://", "//x", "/a?b", "/a\"b", "/a b"] {
            assert!(!valid_help(bad), "{bad}");
        }
        assert!(href_marks(&["/".into()]).is_empty());
    }
}
