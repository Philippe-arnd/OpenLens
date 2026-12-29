//! Route patterns (`/entries/:id/edit`, `/docs/*`): what the map takes, and
//! what a pattern matches. [`route_regex`] is the reference, in the board's
//! queries; [`route_matches`] is the same rule for one path, with nothing to
//! compile.

use crate::{Issue, err, warn};

/// The routes of the feature at `path` (`features[2]`).
pub(crate) fn validate(routes: &[String], path: &str, v: &mut Vec<Issue>) {
    for (j, r) in routes.iter().enumerate() {
        let at = format!("{path}.entry.routes[{j}]");
        if !r.starts_with('/')
            || r.len() > 300
            || r.chars()
                .any(|c| c.is_whitespace() || c.is_control() || c == '\'' || c == '\\')
        {
            v.push(err(
                at,
                "routes start with `/`, use `:param` or `*` for variable parts, and contain no spaces or quotes",
            ));
        } else if r
            .split('/')
            .any(|seg| seg.contains('*') && seg != "*" && !seg.starts_with(':'))
        {
            v.push(err(
                at,
                format!(
                    "`*` is a whole segment, not a part of one, so `{r}` would match no page: write `:param` for one segment (`/files/:name`) or `*` for everything below (`/files/*`)"
                ),
            ));
        } else if !r.is_ascii() && !routes.contains(&encoded(r)) {
            v.push(warn(
                at,
                format!(
                    "browsers send this path percent-encoded: also declare `{}`",
                    encoded(r)
                ),
            ));
        }
    }
}

/// `route` as `location.pathname` gives it: what is not ASCII is
/// percent-encoded.
fn encoded(route: &str) -> String {
    let mut out = String::with_capacity(route.len() * 3);
    let mut bytes = [0u8; 4];
    for c in route.chars() {
        if c.is_ascii() {
            out.push(c);
        } else {
            for b in c.encode_utf8(&mut bytes).bytes() {
                out.push_str(&format!("%{b:02X}"));
            }
        }
    }
    out
}

/// Turn a route pattern into an anchored regex: `:param` matches one
/// segment, `*` one or more, whatever they are. A `/` at the end of the
/// path changes nothing.
pub fn route_regex(route: &str) -> String {
    let mut out = String::from("^");
    for (i, seg) in route.trim_end_matches('/').split('/').enumerate() {
        if i > 0 {
            out.push('/');
        }
        if seg == "*" {
            out.push_str(".*");
        } else if seg.starts_with(':') {
            out.push_str("[^/]+");
        } else {
            out.push_str(&regex::escape(seg));
        }
    }
    if out == "^" {
        out.push('/');
    }
    out.push_str("/?$");
    out
}

/// Whether [`route_regex`] of `route` matches `path`.
pub(crate) fn route_matches(route: &str, path: &str) -> bool {
    let route = route.trim_end_matches('/');
    if route.is_empty() {
        return matches!(path, "/" | "//");
    }
    let route: Vec<&str> = route.split('/').collect();
    segments_match(&route, path)
        || path
            .strip_suffix('/')
            .is_some_and(|path| segments_match(&route, path))
}

/// Segment by segment. Only the last `*` met is tried again with one more
/// segment, so this is at most the product of the two lengths.
fn segments_match(route: &[&str], path: &str) -> bool {
    let path: Vec<&str> = path.split('/').collect();
    let (mut r, mut p) = (0, 0);
    // After the last `*`: the segment of the route that follows it, and the
    // first of the path that it does not take.
    let mut star: Option<(usize, usize)> = None;
    while let Some(seg) = path.get(p) {
        let taken = match route.get(r) {
            Some(&"*") => {
                star = Some((r + 1, p + 1));
                true
            }
            Some(want) if want.starts_with(':') => !seg.is_empty(),
            Some(want) => want == seg,
            None => false,
        };
        if taken {
            (r, p) = (r + 1, p + 1);
        } else if let Some((after, from)) = star {
            star = Some((after, from + 1));
            (r, p) = (after, from + 1);
        } else {
            return false;
        }
    }
    r == route.len()
}
