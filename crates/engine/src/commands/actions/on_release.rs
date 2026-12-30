//! The decisions that wait on each release, as the inbox counts them, for the
//! Releases page (#1368): those on its finding.

use super::*;

/// The decisions waiting on each release of `environment`. A release without
/// any is not there.
///
/// # Errors
/// They cannot be read: that is not a project where nothing waits.
pub fn waiting_on_releases(
    meta: &Meta,
    project: &str,
    environment: &str,
) -> Result<BTreeMap<String, usize>, Error> {
    let tracked = read(meta, project)?;
    let tickets = tickets::read(meta, project)?;
    let now = noted::all(meta, project, None).map_err(Error::Storage)?;
    // The release of each action, by its id.
    let about: BTreeMap<String, String> = crate::findings::open(meta, project)
        .map_err(Error::Storage)?
        .into_iter()
        .filter(|f| f.kind == crate::findings::Kind::Release && f.environment == environment)
        .map(|f| (id_of(project, noted::KIND, &f.id.to_string()), f.subject))
        .collect();
    let all = assemble(project, now, &tracked, &tickets, today());
    let mut out = BTreeMap::new();
    for a in inbox::split(all, false).0 {
        if let Some(release) = about.get(&a.id) {
            *out.entry(release.clone()).or_insert(0) += 1;
        }
    }
    Ok(out)
}
