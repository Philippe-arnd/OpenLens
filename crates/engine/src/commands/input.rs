//! What several read commands do with their input: the feature asked by a
//! former key, the default environment, and a failed read as an error.

use openlens_featuremap::FeatureMap;

use super::Error;

/// The current key of the feature `asked`, or `asked` itself when the map
/// has none by that key; none when nothing was asked.
pub(super) fn feature(map: Option<&FeatureMap>, asked: Option<&str>) -> Option<String> {
    let k = asked.map(str::trim).filter(|k| !k.is_empty())?;
    Some(
        map.and_then(|m| m.current_key(k))
            .map_or_else(|| k.to_owned(), str::to_owned),
    )
}

/// The environment `asked`, else production.
pub(super) fn environment(asked: Option<&str>) -> String {
    asked
        .map(str::trim)
        .filter(|e| !e.is_empty())
        .unwrap_or(crate::releases::PRODUCTION)
        .to_owned()
}

/// `v` when it is between 1 and `max`, `default` when absent.
pub(super) fn bounded(name: &str, v: Option<i64>, default: i64, max: i64) -> Result<i64, Error> {
    let v = v.unwrap_or(default);
    if (1..=max).contains(&v) {
        Ok(v)
    } else {
        Err(Error::Invalid(format!(
            "{name} must be between 1 and {max}"
        )))
    }
}

/// A read that failed: refused when the input is at fault.
pub(super) fn unreadable(e: crate::EngineError) -> Error {
    match e {
        crate::EngineError::InvalidFilter(_) => Error::Invalid(e.to_string()),
        _ => Error::Unavailable(e.to_string()),
    }
}
