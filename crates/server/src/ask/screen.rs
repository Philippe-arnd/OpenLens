//! The dashboard page a question comes from, and what of it the provider
//! reads.

use axum::http::HeaderMap;

/// A dashboard page as the provider may read it: which screen it is, and
/// no more. The query (a search, an account) and what follows `people` or
/// `replays` (an id that can be an email address) stay here.
pub(super) fn screen(path: &str) -> String {
    let path = path.split(['?', '#']).next().unwrap_or(path);
    let parts: Vec<&str> = path.split('/').collect();
    let keep = parts
        .iter()
        .skip(3)
        .position(|p| matches!(*p, "people" | "replays"))
        .map_or(parts.len(), |i| i + 4);
    parts.get(..keep).unwrap_or(&parts).join("/")
}

/// The dashboard page the person came from (same site only).
pub(super) fn came_from(headers: &HeaderMap, project: &str) -> Option<String> {
    let r = headers.get("referer")?.to_str().ok()?;
    let path = r
        .split_once("://")
        .map_or(r, |(_, rest)| rest.find('/').map_or("", |i| &rest[i..]));
    (path.starts_with(&format!("/p/{project}")) && !path.contains("/ask") && path.len() <= 300)
        .then(|| path.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_provider_is_told_the_screen_not_the_person() {
        for (page, said) in [
            ("/p/shop", "/p/shop"),
            ("/p/shop/features/export", "/p/shop/features/export"),
            ("/p/shop/people/ana%40x.example", "/p/shop/people"),
            ("/p/shop/replays/s1?t=3", "/p/shop/replays"),
            ("/p/shop/people?q=ana", "/p/shop/people"),
            ("/p/people/errors", "/p/people/errors"),
        ] {
            assert_eq!(screen(page), said);
        }
    }
}
