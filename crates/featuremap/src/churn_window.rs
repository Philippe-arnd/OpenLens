//! One value of a map changed in its text (D-420): the map is the only
//! place of the churn window, and its author's comments stay.

use crate::parse;

const KEY: &str = "churn_after_days";

/// What follows `key:` when `line` is that key at the top level.
fn value_of<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let rest = line.strip_prefix(key)?;
    rest.trim_start_matches([' ', '\t']).strip_prefix(':')
}

/// Where a comment starts in the rest of a line, the spaces before it
/// included; its end when there is none.
fn comment_at(rest: &str) -> usize {
    let hash = rest
        .match_indices('#')
        .map(|(i, _)| i)
        .find(|i| rest[..*i].ends_with([' ', '\t']));
    hash.map_or(rest.len(), |i| rest[..i].trim_end().len())
}

/// `src` with `churn_after_days: days`, every other line as it is. The
/// result reads as the same map with that one value changed.
///
/// # Errors
/// Why, for a person: the map has errors, the number is out of the map's
/// limits, or the line cannot be found in the text.
pub fn with_churn_days(src: &str, days: u32) -> Result<String, String> {
    let first_error = |p: &crate::Parsed| {
        let e = p.issues.iter().find(|i| i.level == "error");
        e.map_or_else(String::new, |i| {
            [i.path.as_str(), i.message.as_str()]
                .into_iter()
                .filter(|t| !t.is_empty())
                .collect::<Vec<_>>()
                .join(": ")
        })
    };
    let stored = parse(src);
    let Some(mut want) = stored.map.clone() else {
        return Err(format!(
            "the feature map has errors, push a corrected one first: {}",
            first_error(&stored)
        ));
    };
    want.churn_after_days = Some(days);
    let changed = edited(src, days);
    let read = parse(&changed);
    if read.map.as_ref() == Some(&want) {
        return Ok(changed);
    }
    if read.issues.iter().any(|i| i.path == KEY) {
        return Err(first_error(&read));
    }
    // Written in a way this does not follow, such as on one line.
    Err(format!(
        "the value could not be changed in the text of the map: write `{KEY}: {days}` in it and push it"
    ))
}

fn edited(src: &str, days: u32) -> String {
    let eol = if src.contains("\r\n") { "\r\n" } else { "\n" };
    let lines: Vec<&str> = src.split_inclusive('\n').collect();
    let mut out = String::with_capacity(src.len() + 32);
    if let Some(at) = lines.iter().position(|l| value_of(l, KEY).is_some()) {
        for (i, line) in lines.iter().enumerate() {
            match value_of(line, KEY).filter(|_| i == at) {
                Some(rest) => {
                    let body = rest.trim_end_matches(['\n', '\r']);
                    let (comment, end) = (&body[comment_at(body)..], &rest[body.len()..]);
                    out.push_str(&format!("{KEY}: {days}{comment}{end}"));
                }
                None => out.push_str(line),
            }
        }
        return out;
    }
    // Under `version`, else before the first key.
    let version = lines.iter().position(|l| value_of(l, "version").is_some());
    let first = || {
        lines
            .iter()
            .position(|l| l.starts_with(|c: char| c.is_ascii_lowercase()))
    };
    let at = version.map(|i| i + 1).or_else(first).unwrap_or(lines.len());
    for line in &lines[..at] {
        out.push_str(line);
    }
    if !out.is_empty() && !out.ends_with('\n') {
        out.push_str(eol);
    }
    out.push_str(&format!("{KEY}: {days}{eol}"));
    for line in &lines[at..] {
        out.push_str(line);
    }
    out
}
