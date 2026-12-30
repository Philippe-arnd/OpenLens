//! The feature maps and the source maps of a project, read off the async
//! threads.

use super::*;

/// The name under which a release's source maps are kept: what a file name
/// cannot hold is `_`, as `openlens-cli sourcemaps` sends it (`web/1.4.2`).
pub(crate) fn map_release(release: &str) -> String {
    let kept = |c: char| c.is_ascii_alphanumeric() || "-_.@+".contains(c);
    release
        .chars()
        .map(|c| if kept(c) { c } else { '_' })
        .collect()
}

/// The original source position of each error group's latest stack, using
/// the source maps uploaded for that occurrence's release.
pub(crate) async fn resolve_frames(
    state: &AppState,
    project: &str,
    groups: &[openlens_engine::ErrorGroup],
) -> Vec<Option<openlens_errors::Original>> {
    let root = state.data_dir.clone();
    let project = project.to_owned();
    let work: Vec<(Option<String>, Option<String>)> = groups
        .iter()
        .map(|g| (g.stack.clone(), g.last_release.as_deref().map(map_release)))
        .collect();
    tokio::task::spawn_blocking(move || {
        let stacks: Vec<Option<(&str, &str)>> = work
            .iter()
            .map(|(stack, release)| Some((release.as_deref()?, stack.as_deref()?)))
            .collect();
        openlens_errors::resolve(&root, &project, &stacks)
    })
    .await
    .unwrap_or_else(|_| vec![None; groups.len()])
}

/// The project's latest feature map, if it has one; or why it cannot be
/// read.
pub(crate) async fn read_map(
    state: &AppState,
    project: &str,
) -> Result<Option<(openlens_featuremap::FeatureMap, i64)>, String> {
    let meta = state.meta.clone();
    let p = project.to_owned();
    let stored = tokio::task::spawn_blocking(move || meta.feature_map(&p))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    Ok(stored.and_then(|(version, yaml)| openlens_featuremap::stored(&yaml).map(|m| (m, version))))
}

/// [`read_map`], for what has no way to say that it could not be read: no
/// map then.
pub(crate) async fn load_map(
    state: &AppState,
    project: &str,
) -> Option<(openlens_featuremap::FeatureMap, i64)> {
    read_map(state, project).await.ok().flatten()
}

/// The stored versions of a project's map (the newest 50) with when each
/// was saved, and the releases of `environment` recorded with one, for the
/// numbers counted with the version in force (#283, D-070).
pub(crate) async fn map_history(
    state: &AppState,
    project: &str,
    environment: &str,
) -> openlens_engine::History {
    let meta = state.meta.clone();
    let (p, e) = (project.to_owned(), environment.to_owned());
    tokio::task::spawn_blocking(move || openlens_engine::History::load(&meta, &p, &e))
        .await
        .unwrap_or_default()
}

/// Keep the map versions a feature's releases were counted with for the
/// first time (D-070); a failure is logged, the page is already computed.
pub(crate) async fn record_release_maps(
    state: &AppState,
    project: &str,
    f: &openlens_engine::Filters,
    counted: &[openlens_engine::maphealth::FeatureRelease],
) {
    let rows = openlens_engine::inforce::to_record(f, counted);
    if rows.is_empty() {
        return;
    }
    let meta = state.meta.clone();
    let p = project.to_owned();
    let done = tokio::task::spawn_blocking(move || meta.record_release_maps(&p, &rows)).await;
    if let Ok(Err(err)) = done {
        tracing::warn!(project, %err, "release map versions not recorded");
    }
}
