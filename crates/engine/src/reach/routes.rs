//! Is a failed request's path one the server SDK counts (#959)? A request
//! to a server without the SDK (another service behind the same origin, a
//! CDN, a third-party API) is in no filter whether it arrived or not: its
//! reach stays unknown. A path matches a route template segment by
//! segment: `:id`, `{id}`, `<id>` and `[id]` (and any segment holding
//! one) stand for one segment, a last `*` for the rest. The SDK's pseudo
//! routes (`(static)`, `(unmatched)`, `(regex)`) match nothing.

use serde::Serialize;

/// A route the server SDK counted: method and template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Template {
    /// `GET`, `PUT`…
    pub method: String,
    /// `/api/tasks/:id`.
    pub route: String,
}

impl Template {
    /// `PUT /api/tasks/:id`.
    #[must_use]
    pub fn name(&self) -> String {
        format!("{} {}", self.method, self.route)
    }
}

/// The path part of what the browser SDK sent as `$path`: the pathname on
/// the page's own origin, `host/pathname` on another one. Without its
/// query, fragment and trailing slash.
fn path_of(sent: &str) -> &str {
    let p = sent.split(['?', '#']).next().unwrap_or_default();
    let p = if p.starts_with('/') {
        p
    } else {
        p.find('/').map_or("/", |i| &p[i..])
    };
    let t = p.trim_end_matches('/');
    if t.is_empty() { "/" } else { t }
}

/// One segment of a template standing for any one segment of a path.
fn is_param(seg: &str) -> bool {
    seg.contains(':')
        || seg.contains('{')
        || (seg.starts_with('<') && seg.ends_with('>'))
        || (seg.starts_with('[') && seg.ends_with(']'))
}

/// Does `path` (as the browser SDK sent it) match template `t` for
/// `method` (any method when the browser did not say)?
#[must_use]
pub fn matches(t: &Template, method: Option<&str>, path: &str) -> bool {
    if t.route.starts_with('(') || path.is_empty() {
        return false;
    }
    if method.is_some_and(|m| !m.eq_ignore_ascii_case(&t.method)) {
        return false;
    }
    let route = t.route.trim_end_matches('/');
    let mut want = route.split('/').skip(1);
    let mut got = path_of(path).split('/').skip(1).filter(|s| !s.is_empty());
    loop {
        match (want.next(), got.next()) {
            // `*` (Express 5: `*name`) takes the rest, `assets*` a prefix.
            (Some(w), _) if w.starts_with('*') => return true,
            (Some(w), Some(g)) if w.ends_with('*') && !is_param(w) => {
                return g.starts_with(w.trim_end_matches('*'));
            }
            (None, None) => return true,
            (Some(w), Some(g)) if w == g || is_param(w) => {}
            // An optional last parameter (`:id?`) may be absent.
            (Some(w), None) if is_param(w) && w.ends_with('?') => {}
            _ => return false,
        }
    }
}
