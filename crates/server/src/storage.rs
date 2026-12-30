//! Settings → Storage and backups (#218): the S3 destination (the
//! environment wins and is shown read-only; the secret is write-only and
//! sealed), its test and status, the backup plan, its history, *Back up
//! now* and the latest copy as a download. Admins only.

use axum::extract::{Form, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use openlens_engine::commands::{Caller, Command};
use serde::Deserialize;

use crate::AppState;
use crate::web::html_page;

async fn render(state: &AppState, notice: Option<String>, error: Option<String>) -> Response {
    html_page(
        StatusCode::OK,
        openlens_ui::storage(&view(state, notice, error).await),
    )
}

/// The page after a refused save of the S3 copy (v3 B6): a 400, its
/// dialog open with the error and what was typed (never the secret).
async fn s3_failed(state: &AppState, f: &S3Form, error: String) -> Response {
    s3_dialog(state, f, StatusCode::BAD_REQUEST, error).await
}

/// The page when the store took no write: a 500 with the error, never a
/// notice that it is done.
async fn not_stored(state: &AppState, error: impl std::fmt::Display) -> Response {
    let error = format!("Not saved, nothing changed: {error}");
    html_page(
        StatusCode::INTERNAL_SERVER_ERROR,
        openlens_ui::storage(&view(state, None, Some(error)).await),
    )
}

async fn s3_dialog(state: &AppState, f: &S3Form, status: StatusCode, error: String) -> Response {
    let mut v = view(state, None, Some(error)).await;
    let typed = |x: &str| Some(x.trim().to_owned()).filter(|x| !x.is_empty());
    v.bucket = typed(&f.bucket);
    v.region = typed(&f.region);
    v.endpoint = typed(&f.endpoint);
    v.prefix = typed(&f.prefix);
    v.access_key = typed(&f.access_key);
    v.failed = Some(openlens_ui::StorageForm::S3);
    html_page(status, openlens_ui::storage(&v))
}

/// What the storage page shows.
async fn view(
    state: &AppState,
    notice: Option<String>,
    error: Option<String>,
) -> openlens_ui::StorageView {
    let meta = &state.meta;
    let s = |k: &str| meta.setting(k).ok().flatten().filter(|v| !v.is_empty());
    let from_env = crate::s3::config().is_some();
    let env_cfg = crate::s3::config();
    openlens_ui::StorageView {
        from_env,
        bucket: env_cfg
            .as_ref()
            .map(|c| c.bucket.clone())
            .or_else(|| s("s3:bucket")),
        region: env_cfg
            .as_ref()
            .map(|c| c.region.clone())
            .or_else(|| s("s3:region")),
        endpoint: env_cfg
            .as_ref()
            .and_then(|c| c.endpoint.clone())
            .or_else(|| s("s3:endpoint")),
        prefix: env_cfg
            .as_ref()
            .map(|c| c.prefix.trim_end_matches('/').to_owned())
            .or_else(|| s("s3:prefix")),
        access_key: env_cfg
            .as_ref()
            .map(|c| c.access_key.clone())
            .or_else(|| s("s3:access_key")),
        secret_set: from_env || s("s3:secret").is_some(),
        secret_ok: crate::s3::configured(meta, &state.data_dir).is_some(),
        last_ok: s("s3:last_ok"),
        last_objects: s("s3:last_objects"),
        last_error: s("s3:last_error"),
        plan: {
            let p = crate::backups::Plan::load(meta);
            openlens_ui::BackupPlan {
                schedule: p.schedule.clone(),
                hour: p.hour,
                weekday: p.weekday,
                keep: p.keep,
                dir: p.dir.clone(),
                folder: p.folder(&state.data_dir).display().to_string(),
                to_s3: p.to_s3,
            }
        },
        history: crate::backups::history(meta)
            .into_iter()
            .map(|r| openlens_ui::BackupRun {
                at: r.at,
                ok: r.ok,
                files: r.files,
                bytes: r.bytes,
                secs: r.secs,
                dest: r.dest,
                s3: r.s3,
                error: r.error,
                how: r.how,
            })
            .collect(),
        running: crate::backups::running(state),
        has_latest: crate::backups::latest(state).is_some(),
        data_dir: state.data_dir.display().to_string(),
        cold_on: crate::cold::enabled(meta),
        cold_from_env: crate::cold::from_env(),
        cold_blocked: crate::cold::blocked(meta),
        cold_days: crate::cold::cold_days(&state.data_dir).len(),
        capacity: openlens_engine::commands::capacity::Get::run(
            state,
            &Caller::default(),
            openlens_engine::commands::capacity::GetInput::default(),
        )
        .await
        .map_err(|e| e.to_string()),
        s3: {
            let asked = crate::s3_asked::asked(state);
            openlens_ui::S3Holdings {
                running: asked.running,
                error: asked.error,
                ..Default::default()
            }
        },
        notice,
        error,
        failed: None,
    }
}

#[derive(Deserialize)]
pub(crate) struct PageQuery {
    /// Given: the bucket is read too (#1227).
    #[serde(default)]
    look: Option<String>,
    #[serde(default)]
    confirm: Option<String>,
    #[serde(default)]
    item: Option<String>,
}

/// `GET /settings/storage`.
pub(crate) async fn page(
    _: crate::access::Admin,
    State(state): State<AppState>,
    Query(q): Query<PageQuery>,
) -> Response {
    use openlens_engine::commands::storage::{Get, NoInput};
    let mut v = view(&state, None, None).await;
    if q.look.is_some() {
        let read = Get::run(&state, &Caller::default(), NoInput {}).await;
        v.s3.read = Some(read.map_err(|e| e.to_string()));
        v.s3.pending = openlens_ui::Pending::parse(q.confirm.as_deref(), q.item.as_deref());
    }
    html_page(StatusCode::OK, openlens_ui::storage(&v))
}

/// The page after an action of [`crate::s3_asked`].
pub(crate) async fn after(state: &AppState, done: Result<String, String>) -> Response {
    match done {
        Ok(notice) => render(state, Some(notice), None).await,
        Err(why) => render(state, None, Some(why)).await,
    }
}

#[derive(Deserialize)]
pub(crate) struct ColdForm {
    #[serde(default)]
    on: Option<String>,
}

/// `POST /settings/storage/cold`: the cold tier opt-in (#417).
pub(crate) async fn cold(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(f): Form<ColdForm>,
) -> Response {
    if crate::cold::from_env() {
        return render(
            &state,
            None,
            Some("OPENLENS_S3_COLD sets the cold tier; change it there.".into()),
        )
        .await;
    }
    let on = f.on.is_some();
    if let Err(e) = state
        .meta
        .set_setting(crate::cold::OPT_IN, if on { "on" } else { "" })
    {
        return not_stored(&state, e).await;
    }
    crate::privacy::audit(
        &state,
        &headers,
        None,
        "storage.cold",
        if on { "on" } else { "off" },
    );
    let notice = if on {
        "Cold tier on: from the next hourly S3 pass, days older than 120 days live on S3 only, once the bucket's lifecycle rules are checked."
    } else {
        "Cold tier off: no more days leave the disk. Days already on S3 stay readable there."
    };
    render(&state, Some(notice.into()), None).await
}

#[derive(Deserialize)]
pub(crate) struct S3Form {
    #[serde(default)]
    action: String,
    #[serde(default)]
    bucket: String,
    #[serde(default)]
    region: String,
    #[serde(default)]
    endpoint: String,
    #[serde(default)]
    prefix: String,
    #[serde(default)]
    access_key: String,
    /// Empty keeps the stored one.
    #[serde(default)]
    secret: String,
}

/// Why `f` may not be done now: days live on S3 only, and it would remove
/// the destination or point it somewhere else, so nothing here could find
/// them again.
fn strands_cold_days(state: &AppState, f: &S3Form) -> Option<String> {
    let stored = |key: &str| {
        let v = state.meta.setting(&format!("s3:{key}")).ok().flatten();
        v.unwrap_or_default()
    };
    let same = |key: &str, new: &str| stored(key) == new;
    let kept = match f.action.as_str() {
        "test" => true,
        // No destination yet, or none any more: giving one strands nothing.
        _ if stored("bucket").is_empty() => true,
        "remove" => false,
        _ => {
            same("bucket", f.bucket.trim())
                && same("endpoint", f.endpoint.trim().trim_end_matches('/'))
                && same("prefix", f.prefix.trim().trim_matches('/'))
        }
    };
    let days = if kept {
        0
    } else {
        crate::cold::cold_days(&state.data_dir).len()
    };
    (days > 0).then(|| {
        format!(
            "{days} days of events are on S3 only: this destination is the way back to them. Turn the cold tier off, then use *Bring them back* on this page."
        )
    })
}

/// `POST /settings/storage/s3`: `save`, `test` or `remove`.
pub(crate) async fn s3(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(f): Form<S3Form>,
) -> Response {
    if crate::s3::config().is_some() && f.action != "test" {
        return render(
            &state,
            None,
            Some("The S3 settings come from the environment; change them there.".into()),
        )
        .await;
    }
    if let Some(why) = strands_cold_days(&state, &f) {
        return if f.action == "remove" {
            render(&state, None, Some(why)).await
        } else {
            s3_failed(&state, &f, why).await
        };
    }
    match f.action.as_str() {
        "remove" => {
            let keys = crate::s3::KEYS.map(|k| format!("s3:{k}"));
            let empty: Vec<(&str, &str)> = keys.iter().map(|k| (k.as_str(), "")).collect();
            if let Err(e) = state.meta.set_settings(&empty) {
                return not_stored(&state, e).await;
            }
            crate::privacy::audit(&state, &headers, None, "storage.s3_remove", "");
            render(
                &state,
                Some("S3 destination removed. Local data is untouched.".into()),
                None,
            )
            .await
        }
        "test" => {
            let (meta, dir) = (state.meta.clone(), state.data_dir.clone());
            let res = tokio::task::spawn_blocking(move || {
                let (cfg, _) =
                    crate::s3::configured(&meta, &dir).ok_or("no S3 destination is set")?;
                crate::s3::test(&cfg)
            })
            .await;
            match res {
                Ok(Ok(())) => {
                    render(
                        &state,
                        Some(
                            "Connection works: a probe object was written, read back and deleted."
                                .into(),
                        ),
                        None,
                    )
                    .await
                }
                Ok(Err(e)) => render(&state, None, Some(format!("Test failed: {e}"))).await,
                Err(_) => render(&state, None, Some("Test failed.".into())).await,
            }
        }
        _ => {
            let bucket = f.bucket.trim();
            let endpoint = f.endpoint.trim().trim_end_matches('/');
            if bucket.is_empty() || f.access_key.trim().is_empty() {
                return s3_failed(&state, &f, "Bucket and access key are required.".into()).await;
            }
            if !bucket
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.' || b == b'_')
            {
                return s3_failed(
                    &state,
                    &f,
                    "The bucket name has characters S3 does not accept.".into(),
                )
                .await;
            }
            if !endpoint.is_empty()
                && !endpoint.starts_with("https://")
                && !endpoint.starts_with("http://")
            {
                return s3_failed(
                    &state,
                    &f,
                    "The endpoint starts with https:// (or http:// on a private network).".into(),
                )
                .await;
            }
            let had_secret = state
                .meta
                .setting("s3:secret")
                .ok()
                .flatten()
                .is_some_and(|s| !s.is_empty());
            if f.secret.is_empty() && !had_secret {
                return s3_failed(&state, &f, "Enter the secret key.".into()).await;
            }
            let sealed;
            // All or none: a new bucket never goes with an old secret.
            let mut set = vec![
                ("s3:bucket", bucket),
                ("s3:region", f.region.trim()),
                ("s3:endpoint", endpoint),
                ("s3:prefix", f.prefix.trim().trim_matches('/')),
                ("s3:access_key", f.access_key.trim()),
            ];
            if !f.secret.is_empty() {
                sealed = match crate::secrets::seal(&state.data_dir, f.secret.trim()) {
                    Ok(sealed) => sealed,
                    Err(e) => return s3_failed(&state, &f, e).await,
                };
                set.push(("s3:secret", sealed.as_str()));
            }
            if let Err(e) = state.meta.set_settings(&set) {
                let error = format!("Not saved, nothing changed: {e}");
                return s3_dialog(&state, &f, StatusCode::INTERNAL_SERVER_ERROR, error).await;
            }
            crate::privacy::audit(&state, &headers, None, "storage.s3_save", bucket);
            render(&state, Some("Saved. Use *Test the connection* to check it; the next copy runs within the hour.".into()), None).await
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct PlanForm {
    schedule: String,
    hour: u8,
    #[serde(default)]
    weekday: Option<u8>,
    keep: usize,
    #[serde(default)]
    dir: String,
    #[serde(default)]
    to_s3: Option<String>,
}

/// `POST /settings/storage/backups`: the plan.
pub(crate) async fn plan(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(f): Form<PlanForm>,
) -> Response {
    let mut p = crate::backups::Plan {
        schedule: f.schedule,
        hour: f.hour,
        weekday: f.weekday.unwrap_or(1),
        keep: f.keep,
        dir: f.dir.trim().to_owned(),
        to_s3: f.to_s3.as_deref() == Some("on"),
        since: None,
    };
    if let Err(e) = p.validate() {
        // The plan's dialog comes back open with what was typed (v3 B6).
        let mut v = view(&state, None, Some(e)).await;
        v.plan = openlens_ui::BackupPlan {
            schedule: p.schedule.clone(),
            hour: p.hour,
            weekday: p.weekday,
            keep: p.keep,
            dir: p.dir.clone(),
            folder: p.folder(&state.data_dir).display().to_string(),
            to_s3: p.to_s3,
        };
        v.failed = Some(openlens_ui::StorageForm::Backups);
        return html_page(StatusCode::BAD_REQUEST, openlens_ui::storage(&v));
    }
    p.start_from(&crate::backups::Plan::load(&state.meta), chrono::Utc::now());
    match serde_json::to_string(&p) {
        Ok(j) => {
            if let Err(e) = state.meta.set_setting("backup:plan", &j) {
                return not_stored(&state, e).await;
            }
            crate::privacy::audit(
                &state,
                &headers,
                None,
                "backup.plan",
                &crate::audit_log::backups(&p),
            );
            render(&state, Some("Backup plan saved.".into()), None).await
        }
        Err(e) => render(&state, None, Some(e.to_string())).await,
    }
}

/// `POST /settings/storage/backups/run`: back up now (in the background).
pub(crate) async fn run_now(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    if crate::backups::running(&state) {
        return render(&state, None, Some("A backup is already running.".into())).await;
    }
    let st = state.clone();
    tokio::spawn(async move {
        let _ = tokio::task::spawn_blocking(move || crate::backups::run(&st, "manual")).await;
    });
    crate::privacy::audit(&state, &headers, None, "backup.run", "");
    Redirect::to("/settings/storage").into_response()
}

/// `GET /settings/storage/backups/latest.tar.gz`.
pub(crate) async fn latest(_: crate::access::Admin, State(state): State<AppState>) -> Response {
    let st = state.clone();
    let made = tokio::task::spawn_blocking(move || {
        let Some(dir) = crate::backups::latest(&st) else {
            return Ok(None);
        };
        let name = dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        Ok::<_, String>(Some((crate::backups::packed(&dir)?, name)))
    })
    .await
    .map_err(|e| e.to_string())
    .and_then(|r| r);
    let (file, name) = match made {
        Ok(Some(made)) => made,
        Ok(None) => {
            return html_page(
                StatusCode::NOT_FOUND,
                openlens_ui::message("No backup", "There is no local backup to download yet."),
            );
        }
        Err(e) => {
            return html_page(
                StatusCode::INTERNAL_SERVER_ERROR,
                openlens_ui::message(
                    "No download",
                    &format!("The latest backup could not be packed: {e}"),
                ),
            );
        }
    };
    let file = tokio::fs::File::from_std(file);
    let body = axum::body::Body::from_stream(tokio_util::io::ReaderStream::new(file));
    let mut r = body.into_response();
    let h = r.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/gzip"),
    );
    if let Ok(v) =
        HeaderValue::from_str(&format!("attachment; filename=\"openlens-{name}.tar.gz\""))
    {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}
