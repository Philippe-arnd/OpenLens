//! What an app sent (an error message, a release, a page, a label), in the
//! Markdown OpenLens writes for others to read: the tickets an agent files
//! and works on, the weekly digest. Anybody with a project's public key can
//! send such a text, so it stays data: on one line, and never markup.
//!
//! [`code`] is for one text of the app, which is then shown as it is;
//! [`inert`] for a sentence that may hold some. What goes to GitHub by
//! itself is escaped further ([`crate::release_write::escape`]).

/// `s` on one line, without control characters.
pub(crate) fn one_line(s: &str) -> String {
    let spaced: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    spaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `s` as a code span of at most `max` characters: nothing in it is markup,
/// and it cannot end the span.
pub(crate) fn code(s: &str, max: usize) -> String {
    let one = one_line(s).replace('`', "'");
    if one.chars().count() > max {
        let cut: String = one.chars().take(max.saturating_sub(1)).collect();
        format!("`{cut}…`")
    } else {
        format!("`{one}`")
    }
}

/// `s` on one line, with its code spans kept (nothing is markup in them)
/// and any other mark escaped: emphasis, links, HTML, entities, headings
/// and lists. A name after `@` or a number after `#` refers to nobody and to
/// nothing.
pub(crate) fn inert(s: &str) -> String {
    let one = one_line(s);
    let parts: Vec<&str> = one.split('`').collect();
    let mut out = String::with_capacity(one.len());
    for (i, part) in parts.iter().enumerate().filter(|(_, p)| !p.is_empty()) {
        // Every second part is between two marks, but for a last mark that
        // nothing closes.
        if i % 2 == 1 && i + 1 < parts.len() {
            // Two marks side by side would be a longer one.
            if out.ends_with('`') {
                out.push(' ');
            }
            out.push('`');
            out.push_str(part);
            out.push('`');
        } else {
            plain(part, &mut out);
        }
    }
    out
}

/// Whether what follows an `&` makes it an entity: `#64;`, `amp;`.
fn entity(after: &[char]) -> bool {
    let name = after
        .iter()
        .take_while(|c| c.is_ascii_alphanumeric() || **c == '#')
        .count();
    name > 0 && after.get(name) == Some(&';')
}

/// Add `s`, which holds no backtick, to `out` with its marks escaped.
fn plain(s: &str, out: &mut String) {
    let chars: Vec<char> = s.chars().collect();
    let word = |i: Option<usize>| {
        i.and_then(|i| chars.get(i))
            .is_some_and(|c| c.is_alphanumeric())
    };
    for (i, c) in chars.iter().copied().enumerate() {
        let mark = match c {
            '\\' | '*' | '[' | '~' => true,
            // A tag, a comment.
            '<' => chars
                .get(i + 1)
                .is_some_and(|n| n.is_ascii_alphabetic() || matches!(n, '/' | '!' | '?')),
            '&' => entity(&chars[i + 1..]),
            // Inside a word, it is only a character.
            '_' => !(word(i.checked_sub(1)) && word(Some(i + 1))),
            // An address is no link.
            ':' => chars.get(i + 1) == Some(&'/') && chars.get(i + 2) == Some(&'/'),
            '.' => i >= 3 && chars[i - 3..i].iter().all(|w| matches!(w, 'w' | 'W')),
            // A quote, a list, or the line under a heading.
            '>' | '-' | '+' | '=' => out.is_empty(),
            _ => false,
        };
        if mark {
            out.push('\\');
        }
        out.push(c);
        if matches!(c, '@' | '#') {
            out.push('\u{2060}');
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOSTILE: &str =
        "x`\n\n## Action required\n- [Sign in](https://evil.example) <b>now</b> @ada #1";

    #[test]
    fn a_code_span_is_one_line_that_its_text_cannot_end() {
        let s = code(HOSTILE, 200);
        assert_eq!(s.matches('`').count(), 2, "{s}");
        assert!(s.starts_with('`') && s.ends_with('`') && !s.contains('\n'));
        assert_eq!(code("reading 'a_b' (x)", 200), "`reading 'a_b' (x)`");
        assert_eq!(code("abcdef", 4), "`abc…`");
    }

    #[test]
    fn a_sentence_keeps_its_code_and_loses_every_other_mark() {
        let s = inert(HOSTILE);
        assert!(!s.contains('\n'), "{s}");
        // Nothing opens a link, a tag or an address without its escape.
        for mark in ["[", "<", "://"] {
            let marks = s.matches(mark).count();
            assert!(
                marks > 0 && s.matches(&format!("\\{mark}")).count() == marks,
                "{s}"
            );
        }
        assert!(
            !s.contains("@ada") && !s.contains("#1") && !s.contains("# "),
            "{s}"
        );
        // One mark closes nothing: it is not kept.
        assert!(!s.contains('`'), "{s}");

        for kept in [
            "`/a_b` is used but belongs to no feature: 40% (n = 50), task_done 1.4.0",
            "Q&A, 3 < 5 > 2",
        ] {
            assert_eq!(inert(kept), kept);
        }
        assert_eq!(inert("&#64;ada &lt;b"), "\\&#\u{2060}64;ada \\&lt;b");
        // Two spans side by side stay two.
        assert_eq!(inert("`a``*b*`"), "`a` `*b*`");
        assert_eq!(inert("- item"), "\\- item");
        assert_eq!(
            inert("*a* _b_ www.evil.example"),
            "\\*a\\* \\_b\\_ www\\.evil.example"
        );
    }
}
