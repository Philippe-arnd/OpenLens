//! The one-off cleaning of stored page addresses (#290, D-302), and of those
//! that stored errors quote (D-335). Moved out of `lib.rs` (file length, #307).

use crate::AppState;

/// Project setting: how far the addresses on the disk are cleaned.
const DONE: &str = "urls_cleaned";
/// The URLs (before 0.20: `1`), then the paths too (D-302, 0.20.0: `2`), then
/// the addresses in the errors (D-335, 0.20.1: `3`), then those without
/// `http` too (D-365).
const CLEAN: &str = "4";

/// Whether every page address on the disk of `project`, those in its errors
/// too, is as capture stores it now.
pub(crate) fn done(meta: &openlens_meta::Meta, project: &str) -> bool {
    matches!(meta.project_setting(project, DONE), Ok(Some(v)) if v == CLEAN)
}

/// Record that the addresses of `project` need no cleaning.
pub(crate) fn set_done(meta: &openlens_meta::Meta, project: &str) -> openlens_meta::Result<()> {
    meta.set_project_setting(project, DONE, CLEAN)
}

/// One-off rewrite of the page addresses stored before capture cleaned them
/// (#290, D-302, D-335), recorded per project so it runs once. The days that are on
/// S3 only have their own ([`crate::cold`]). The caller holds the
/// maintenance lock.
pub(crate) fn clean(state: &AppState, project: &str) {
    if done(&state.meta, project) {
        return;
    }
    let run = crate::flush_for(state, project).and_then(|()| {
        openlens_storage::clean_urls(&state.data_dir, project).map_err(|e| e.to_string())
    });
    match run {
        Ok(n) => {
            state.boards.closed().project_changed(project);
            tracing::info!(
                project,
                n,
                "query strings removed from stored page addresses"
            );
            if let Err(err) = set_done(&state.meta, project) {
                tracing::warn!(project, %err, "address cleaning not recorded");
            }
        }
        Err(err) => tracing::warn!(project, %err, "address cleaning failed; retried"),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    /// A version before 0.20 recorded that the URLs were clean, and left the
    /// paths as they were.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_paths_are_cleaned_where_the_urls_already_are() {
        let dir = tempfile::tempdir().unwrap();
        let (state, project) = crate::jobs_tests::server_with(dir.path(), &[]).await;
        let day = (chrono::Utc::now() - chrono::Duration::days(3)).date_naive();
        let mut view = crate::jobs_tests::view(&project, day);
        view.path = Some("/reset?token=abc".into());
        let (st, id, root) = (state.clone(), project.clone(), dir.path().to_owned());
        tokio::task::spawn_blocking(move || {
            st.meta.set_project_setting(&id, super::DONE, "1").unwrap();
            st.writer.lock().unwrap().append(&[view]).unwrap();
            super::clean(&st, &id);
            assert!(super::done(&st.meta, &id));
            assert_eq!(openlens_storage::clean_urls(&root, &id).unwrap(), 0);
            assert_eq!(openlens_storage::count_rows(&root, &id).unwrap(), 1);
        })
        .await
        .unwrap();
    }

    /// 0.20.0 recorded that the paths were clean, and left the errors as they
    /// were (D-335). 0.20.1 cleaned the errors by a narrower rule (D-365).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_errors_are_cleaned_where_the_paths_already_are() {
        for (before, message) in [
            ("2", "at https://app.test/?token=abc"),
            ("3", "at wss://app.test/?token=abc"),
        ] {
            cleans_an_error_left_by(before, message).await;
        }
    }

    async fn cleans_an_error_left_by(before: &'static str, message: &str) {
        let dir = tempfile::tempdir().unwrap();
        let (state, project) = crate::jobs_tests::server_with(dir.path(), &[]).await;
        let day = (chrono::Utc::now() - chrono::Duration::days(3)).date_naive();
        let mut error = crate::jobs_tests::view(&project, day);
        error.event = "$error".into();
        error.properties = serde_json::json!({ "$message": message }).to_string();
        let (st, id, root) = (state.clone(), project.clone(), dir.path().to_owned());
        tokio::task::spawn_blocking(move || {
            st.meta
                .set_project_setting(&id, super::DONE, before)
                .unwrap();
            assert!(!super::done(&st.meta, &id));
            st.writer.lock().unwrap().append(&[error]).unwrap();
            super::clean(&st, &id);
            assert!(super::done(&st.meta, &id));
            assert_eq!(openlens_storage::clean_urls(&root, &id).unwrap(), 0);
            assert_eq!(openlens_storage::count_rows(&root, &id).unwrap(), 1);
        })
        .await
        .unwrap();
    }
}
