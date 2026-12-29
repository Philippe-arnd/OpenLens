//! The ids the server makes for people it must not know from one day to the
//! next (#273, #1233): `ck_` and 20 hex characters for a visitor, `cku_` and
//! the same ones for somebody signed in and measured anonymously. The hash
//! is the browser's and the address's of one UTC day, so an id is of one
//! person and one day.

/// What the id of a visitor starts with, then the hash.
pub const VISITOR: &str = "ck_";
/// The same for somebody signed in.
pub const USER: &str = "cku_";
/// Characters of the hash, in lowercase hex.
pub const HASH: usize = 20;

/// The hash of `id` when it is `prefix` and a hash, nothing else: an app's
/// own id that only starts the same (`cku_17`) has none.
#[must_use]
pub fn hash<'a>(id: &'a str, prefix: &str) -> Option<&'a str> {
    id.strip_prefix(prefix)
        .filter(|h| h.len() == HASH && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
}

/// Is `id` somebody signed in and measured anonymously?
#[must_use]
pub fn is_user(id: &str) -> bool {
    hash(id, USER).is_some()
}

/// Is `id` of one day, a visitor's or a user's?
#[must_use]
pub fn is_daily(id: &str) -> bool {
    is_user(id) || hash(id, VISITOR).is_some()
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_the_whole_form_is_an_anonymous_user() {
        let h = "0123456789abcdef0123";
        assert!(super::is_user(&format!("cku_{h}")));
        assert!(super::is_daily(&format!("cku_{h}")) && super::is_daily(&format!("ck_{h}")));
        for id in [
            format!("ck_{h}"),
            format!("cku_{h}4"),
            format!("cku_{}", h.to_uppercase()),
            format!("cks_{h}"),
            "cku_17".to_owned(),
            "cku_".to_owned(),
            String::new(),
        ] {
            assert!(!super::is_user(&id), "{id}");
        }
    }
}
