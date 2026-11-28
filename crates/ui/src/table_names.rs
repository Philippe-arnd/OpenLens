//! Accessible names for tables (#685). A table inside a card takes the
//! name of the card's `h2`: `aria-labelledby` points to it, and an `h2`
//! with no `id` gets one (both added after the tag's other attributes).
//! Done once on the finished page, so every table
//! in every card is named without each page repeating the wiring.
//!
//! A table that already has a name (`aria-label`, `aria-labelledby`, a
//! `<caption>`) is left alone, and so is one that no card heading
//! precedes: a wrong name is worse than none.

/// The tag starting at `at` (up to its `>`), if `s` has one there.
fn tag_at(s: &str, at: usize) -> Option<&str> {
    let rest = s.get(at..)?;
    rest.get(..=rest.find('>')?)
}

/// Whether `tag` is `<name` followed by a space or `>`.
fn is(tag: &str, name: &str) -> bool {
    tag.strip_prefix('<')
        .and_then(|t| t.strip_prefix(name))
        .is_some_and(|t| t.starts_with([' ', '>']))
}

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let key = format!(" {name}=\"");
    let from = tag.find(&key)? + key.len();
    let v = tag.get(from..)?;
    v.get(..v.find('"')?)
}

fn opens_card(tag: &str) -> bool {
    ["section", "div", "details", "article"]
        .iter()
        .any(|n| is(tag, n))
        && attr(tag, "class").is_some_and(|c| c.split(' ').any(|w| w == "card"))
}

/// `html` with every unnamed table in a card pointing at the card's `h2`.
pub(crate) fn name_tables(html: String) -> String {
    let mut edits: Vec<(usize, String)> = Vec::new();
    let mut heading: Option<String> = None;
    let mut in_card = false;
    let mut next_id = 0usize;
    let mut i = 0;
    while let Some(off) = html.get(i..).and_then(|r| r.find('<')) {
        let at = i + off;
        i = at + 1;
        let Some(tag) = tag_at(&html, at) else {
            break;
        };
        if opens_card(tag) {
            in_card = true;
            heading = None;
        } else if in_card && heading.is_none() && is(tag, "h2") {
            let id = if let Some(id) = attr(tag, "id") {
                id.to_owned()
            } else {
                next_id += 1;
                let id = format!("tn-{next_id}");
                edits.push((at + tag.len() - 1, format!(" id=\"{id}\"")));
                id
            };
            heading = Some(id);
        } else if is(tag, "table")
            && let Some(id) = &heading
            && attr(tag, "aria-label").is_none()
            && attr(tag, "aria-labelledby").is_none()
        {
            let body = html.get(at..).unwrap_or("");
            let end = body.find("</table>").unwrap_or(body.len());
            if !body.get(..end).is_some_and(|t| t.contains("<caption")) {
                edits.push((at + tag.len() - 1, format!(" aria-labelledby=\"{id}\"")));
            }
        }
    }
    if edits.is_empty() {
        return html;
    }
    let mut out = String::with_capacity(html.len() + edits.len() * 32);
    let mut last = 0;
    for (pos, text) in edits {
        out.push_str(html.get(last..pos).unwrap_or(""));
        out.push_str(&text);
        last = pos;
    }
    out.push_str(html.get(last..).unwrap_or(""));
    out
}

#[cfg(test)]
mod tests {
    use super::name_tables;

    #[test]
    fn a_table_takes_the_name_of_its_cards_heading() {
        let out = name_tables(
            r#"<section class="card wide"><h2 class="violet">Roles</h2><div class="scroll"><table class="plain"><tr></tr></table></div></section>"#
                .to_owned(),
        );
        assert!(out.contains(r#"<h2 class="violet" id="tn-1">"#), "{out}");
        assert!(
            out.contains(r#"<table class="plain" aria-labelledby="tn-1">"#),
            "{out}"
        );
    }

    #[test]
    fn an_existing_id_is_used_and_a_table_never_borrows_another_cards_heading() {
        let out = name_tables(
            r#"<div class="card"><h2 id="a">A</h2><table></table></div><div class="card"><table></table></div><table></table>"#
                .to_owned(),
        );
        assert!(out.contains(r#"<table aria-labelledby="a">"#));
        assert_eq!(out.matches("aria-labelledby").count(), 1, "{out}");
    }

    #[test]
    fn named_tables_and_captioned_tables_are_left_alone() {
        let page = r#"<div class="card"><h2>H</h2><table aria-label="x"></table><table><caption>c</caption></table><table aria-labelledby="y"></table></div>"#;
        let out = name_tables(page.to_owned());
        assert_eq!(out.matches("aria-labelledby").count(), 1, "{out}");
        assert!(out.contains(r#"<table aria-label="x">"#));
    }

    #[test]
    fn a_page_without_cards_or_tables_is_returned_unchanged() {
        let page = "<p>a &lt; b</p><h2>x</h2>";
        assert_eq!(name_tables(page.to_owned()), page);
    }
}
