//! The decisions that wait on each feature, as the inbox counts them, for
//! the handbook (#1442) and the feature's page (#1365). From what is stored
//! only: no board is read, so a goal counts once the hourly pass wrote that
//! it ended (D-381).

use openlens_featuremap::FeatureMap;

use super::*;

/// The key in `map` of the feature `key` names, a former key included.
fn known<'a>(map: &'a FeatureMap, key: &str) -> Option<&'a str> {
    map.features
        .iter()
        .find(|f| f.key == key || f.renamed_from.iter().any(|old| old == key))
        .map(|f| f.key.as_str())
}

/// The decisions waiting on each feature of `map`: those on its finding and
/// on its goals. A feature without any is not there.
///
/// # Errors
/// They cannot be read: that is not a project where nothing waits.
pub fn waiting_on_features(
    meta: &Meta,
    project: &str,
    map: &FeatureMap,
) -> Result<BTreeMap<String, usize>, Error> {
    // The feature of each action, by its id.
    let mut about: BTreeMap<String, &str> = BTreeMap::new();
    for f in crate::findings::open(meta, project).map_err(Error::Storage)? {
        if f.kind == crate::findings::Kind::Feature
            && let Some(key) = known(map, &f.subject)
        {
            about.insert(id_of(project, noted::KIND, &f.id.to_string()), key);
        }
    }
    for g in super::super::goals::stored(meta, project)? {
        if let Some((_, named)) = g.kpi.split_once(':')
            && let Some(key) = known(map, named)
        {
            about.insert(id_of(project, "goal", &g.id), key);
        }
    }
    let mut out = BTreeMap::new();
    for a in waiting::stored(meta, project, Some(map))? {
        if let Some(key) = about.get(&a.id) {
            *out.entry((*key).to_owned()).or_insert(0) += 1;
        }
    }
    Ok(out)
}
