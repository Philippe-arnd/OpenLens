//! The Storage page of the administration: disk, backups and S3.

use super::*;

/// The backup plan as the page shows it.
pub struct BackupPlan {
    /// `off`, `daily` or `weekly`.
    pub schedule: String,
    /// Hour, UTC.
    pub hour: u8,
    /// 1 (Monday) to 7.
    pub weekday: u8,
    /// Copies kept.
    pub keep: usize,
    /// Folder as set (empty: default).
    pub dir: String,
    /// Folder used.
    pub folder: String,
    /// Also to S3.
    pub to_s3: bool,
}

/// One backup run.
pub struct BackupRun {
    /// When (RFC 3339).
    pub at: String,
    /// Succeeded.
    pub ok: bool,
    /// Files copied.
    pub files: usize,
    /// Size on disk.
    pub bytes: u64,
    /// Duration.
    pub secs: f64,
    /// Local copy.
    pub dest: String,
    /// S3 object, if uploaded.
    pub s3: Option<String>,
    /// Why it failed.
    pub error: Option<String>,
    /// `schedule` or `manual`.
    pub how: String,
}

/// Everything Settings → Storage and backups shows (#218).
pub struct StorageView {
    /// The S3 settings come from `OPENLENS_S3_*` (read-only here).
    pub from_env: bool,
    /// Bucket.
    pub bucket: Option<String>,
    /// Region.
    pub region: Option<String>,
    /// Endpoint.
    pub endpoint: Option<String>,
    /// Prefix.
    pub prefix: Option<String>,
    /// Access key id.
    pub access_key: Option<String>,
    /// A secret is stored (never shown).
    pub secret_set: bool,
    /// The destination is usable (the secret opens).
    pub secret_ok: bool,
    /// Last good copy.
    pub last_ok: Option<String>,
    /// Objects in the last copy.
    pub last_objects: Option<String>,
    /// Last error.
    pub last_error: Option<String>,
    /// Backup plan.
    pub plan: BackupPlan,
    /// Newest first.
    pub history: Vec<BackupRun>,
    /// A backup runs now.
    pub running: bool,
    /// A local copy can be downloaded.
    pub has_latest: bool,
    /// The data folder.
    pub data_dir: String,
    /// The cold tier is on (#417): old days live on S3 only.
    pub cold_on: bool,
    /// Its switch comes from `OPENLENS_S3_COLD`.
    pub cold_from_env: bool,
    /// Why it moves nothing although on.
    pub cold_blocked: Option<String>,
    /// Days whose only copy is on S3 now.
    pub cold_days: usize,
    /// What the disk allows (#632): the engine's `capacity.get`, or why
    /// it failed.
    pub capacity: Result<openlens_engine::capacity::Capacity, String>,
    /// What is on S3 only (#1227).
    pub s3: crate::S3Holdings,
    /// After an action.
    pub notice: Option<String>,
    /// After a failed action.
    pub error: Option<String>,
    /// The form that failed (v3 B6): its dialog comes back open with the
    /// error inside, the values above being what was typed (secrets
    /// excepted).
    pub failed: Option<StorageForm>,
}

/// A form of Settings → Storage whose save can fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageForm {
    /// The S3 copy.
    S3,
    /// The backup plan.
    Backups,
}

pub(crate) fn bytes(n: u64) -> String {
    match n {
        0..1024 => format!("{n} B"),
        1024..1_048_576 => format!("{:.0} kB", n as f64 / 1024.0),
        1_048_576..1_073_741_824 => format!("{:.1} MB", n as f64 / 1_048_576.0),
        _ => format!("{:.2} GB", n as f64 / 1_073_741_824.0),
    }
}

/// The data directory as a page may print it (#551): its last component
/// only, since the full path can name a home directory.
pub(crate) fn data_dir_name(dir: &str) -> String {
    std::path::Path::new(dir)
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty())
        .map_or_else(|| "the data directory".to_owned(), ToOwned::to_owned)
}

/// A local path as a page may print it (#551): inside the data directory,
/// from the directory's last component on; elsewhere, its last component
/// only. Never the full path.
pub(crate) fn shown_path(path: &str, data_dir: &str) -> String {
    let p = std::path::Path::new(path);
    if !data_dir.is_empty()
        && let Ok(rest) = p.strip_prefix(data_dir)
    {
        let base = data_dir_name(data_dir);
        return if rest.as_os_str().is_empty() {
            base
        } else {
            format!("{base}/{}", rest.display())
        };
    }
    match p.file_name().and_then(|n| n.to_str()) {
        Some(name) if p.components().count() > 1 => format!("…/{name}"),
        Some(name) => name.to_owned(),
        None => "—".to_owned(),
    }
}

/// Settings → Storage and backups (#218, #551): what the disk allows
/// (#632), the S3 copy, the cold tier and the backup plan as values,
/// each edited in a dialog (v3 B6), the backup runs as a table, then how
/// to restore. Local paths are printed
/// from the data directory's name on, never in full.
pub fn storage(v: &StorageView) -> Markup {
    use crate::components::{ActionDialog, Edit, summary_card};
    let ro = v.from_env;
    let dir = data_dir_name(&v.data_dir);
    let folder = shown_path(&v.plan.folder, &v.data_dir);
    let day = [
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
    ];
    layout(
        "Storage and backups",
        None,
        html! {
            (crate::components::page_header("Storage and backups",
                html! { "The local data directory (" code { (dir) } ") holds your data. S3 keeps a copy of closed days, and, only if you turn the cold tier on, becomes the only copy of days older than 120 days. Backups are point-in-time copies you can restore." },
                html! {}))
            @if v.cold_days > 0 {
                p.alert role="status" { strong { (v.cold_days) " event days live only on S3." } " Losing the bucket, or a lifecycle rule that expires its objects, loses them. Keep the bucket and its versioning." }
            }
            @if let Some(n) = &v.notice { (crate::components::flash(n)) }
            // A failed save shows its error in its dialog, open.
            @if v.failed.is_none() { @if let Some(e) = &v.error { p.alert role="alert" { (e) } } }
            (crate::capacity::card(&v.capacity))
            (summary_card("s3", "layers", "S3-compatible copy", &[
                ("Bucket", html! { @match &v.bucket { Some(b) => code { (b) }, None => span.muted { "Not set: no copy is made" } } }),
                ("Where", html! {
                    (v.endpoint.as_deref().filter(|e| !e.is_empty()).unwrap_or("AWS"))
                    @if let Some(r) = v.region.as_deref().filter(|r| !r.is_empty()) { " · " (r) }
                    @if let Some(x) = v.prefix.as_deref().filter(|x| !x.is_empty()) { " · prefix " code { (x) } }
                }),
                ("Keys", html! {
                    @if v.access_key.is_some() && v.secret_set { "Stored" } @else { span.muted { "Not set" } }
                    @if ro { " " span.tag.tone-info { "set by environment" } }
                }),
                ("Last copy", html! {
                    @match &v.last_ok {
                        Some(t) => { span.tag.tone-good { (icon("task")) (t.get(..16).unwrap_or(t).replace('T', " ")) " UTC" } @if let Some(n) = &v.last_objects { " " (n) " objects" } },
                        None => span.tag { "No copy yet" },
                    }
                    @if let Some(e) = &v.last_error { " " span.tag.tone-bad { (icon("alert")) "Last error" } " " (e) }
                }),
            ], (!ro).then_some(&Edit {
                dialog: ActionDialog {
                    id: "s3-edit",
                    icon: "edit",
                    label: "Edit the S3 copy",
                    action: "/settings/storage/s3",
                    submit: "Save",
                    note: html! { "Copied hourly: every closed day of events, and a daily snapshot of the metadata." },
                    open: v.failed == Some(StorageForm::S3),
                },
                fields: html! {
                    @if v.failed == Some(StorageForm::S3) { @if let Some(e) = &v.error { p.alert role="alert" { (e) } } }
                    div.form-grid {
                        label.field { "Bucket" input type="text" name="bucket" value=[v.bucket.as_deref()] maxlength="63" required; }
                        label.field { "Region" input type="text" name="region" value=[v.region.as_deref()] placeholder="us-east-1" maxlength="40"; }
                        label.field { "Endpoint" input type="url" name="endpoint" value=[v.endpoint.as_deref()] placeholder="AWS: empty · R2, MinIO, Garage: https://…" maxlength="200"; small { "Empty for AWS." } }
                        label.field { "Prefix" input type="text" name="prefix" value=[v.prefix.as_deref()] placeholder="openlens" maxlength="100"; }
                        label.field { "Access key" input type="text" name="access_key" value=[v.access_key.as_deref()] maxlength="200" autocomplete="off" required; }
                        label.field { "Secret key" input type="password" name="secret" placeholder=(if v.secret_set { "stored · leave empty to keep" } else { "" }) maxlength="200" autocomplete="new-password"; small { "Stored sealed and never shown again." } }
                    }
                },
                more: html! {
                    @if v.bucket.is_some() { button.btn.ghost type="submit" name="action" value="remove" formnovalidate { "Remove" } }
                },
            })))
            @if ro { p.small { "The " code { "OPENLENS_S3_*" } " variables win; change them where the server runs." } }
            @if v.secret_set && !v.secret_ok && !ro { p.alert role="alert" { "The stored secret can't be opened (the server's secret key changed, or the store was restored): enter it again." } }
            // Test reads what is saved.
            @if v.bucket.is_some() {
                form.inline method="post" action="/settings/storage/s3" { button.btn type="submit" name="action" value="test" { "Test the connection" } }
            }
            (summary_card("cold", "layers", "Cold tier: old days on S3 only", &[
                ("State", html! {
                    @if v.cold_on { span.tag.tone-warn { "on" } " Days older than 120 days live on S3 only" } @else { span.tag { "off" } " Every day stays on the disk" }
                    @if v.cold_from_env { " " span.tag.tone-info { "set by environment" } }
                }),
            ], (!v.cold_from_env).then_some(&Edit {
                dialog: ActionDialog {
                    id: "cold-edit",
                    icon: "edit",
                    label: "Edit the cold tier",
                    action: "/settings/storage/cold",
                    submit: "Save",
                    note: html! {},
                    // Its save cannot fail but for the environment, and
                    // then there is no dialog.
                    open: false,
                },
                fields: html! {
                    p.small { "When on, event days older than 120 days leave the disk once S3 holds every file of them, checked. S3 then becomes their " strong { "only" } " copy (D-031). OpenLens first reads the bucket's lifecycle rules and moves nothing if one expires objects or moves the events to Glacier or Deep Archive in under 400 days, or if they cannot be read." }
                    label.switch {
                        input type="checkbox" role="switch" name="on" checked[v.cold_on];
                        span { b { "Move days older than 120 days to S3 and remove them from the disk" } small { "S3 becomes their only copy." } }
                    }
                },
                more: html! {},
            })))
            @if let Some(b) = &v.cold_blocked { p.alert role="alert" { "Nothing moves: " (b) "." } }
            @if v.bucket.is_some() { (crate::s3_holdings::card(&v.s3, v.cold_days, v.cold_on)) }
            (summary_card("backups", "clock", "Backups", &[
                ("When", html! {
                    @match v.plan.schedule.as_str() {
                        "daily" => { "Every day at " (format!("{:02}:00", v.plan.hour)) " UTC" },
                        "weekly" => { "Every " (day.get(usize::from(v.plan.weekday).saturating_sub(1)).copied().unwrap_or("week")) " at " (format!("{:02}:00", v.plan.hour)) " UTC" },
                        _ => span.muted { "Off" },
                    }
                }),
                ("Keep", html! { (v.plan.keep) " copies" }),
                ("Folder", html! { code { (folder) } @if v.plan.to_s3 { " · also to S3" } }),
            ], Some(&Edit {
                dialog: ActionDialog {
                    id: "backups-edit",
                    icon: "edit",
                    label: "Edit the backups",
                    action: "/settings/storage/backups",
                    submit: "Save",
                    note: html! { "Each copy is consistent while the server runs and takes as much room as the data. Failures are emailed to the admins of every project when SMTP is set." },
                    open: v.failed == Some(StorageForm::Backups),
                },
                fields: html! {
                    @if v.failed == Some(StorageForm::Backups) { @if let Some(e) = &v.error { p.alert role="alert" { (e) } } }
                    div.form-grid {
                        label.field { "When"
                            select name="schedule" {
                                @for (k, l) in [("off", "Off"), ("daily", "Every day"), ("weekly", "Every week")] {
                                    option value=(k) selected[v.plan.schedule == k] { (l) }
                                }
                            }
                        }
                        label.field { "At (UTC)" select name="hour" { @for h in 0u8..24 { option value=(h) selected[v.plan.hour == h] { (format!("{h:02}:00")) } } } }
                        label.field { "On (weekly)" select name="weekday" { @for (i, d) in day.iter().enumerate() { option value=(i + 1) selected[usize::from(v.plan.weekday) == i + 1] { (d) } } } }
                        label.field { "Keep" input type="number" name="keep" min="1" max="60" value=(v.plan.keep); small { "Copies, the oldest removed first." } }
                        label.field { "Folder" input type="text" name="dir" value=(v.plan.dir) placeholder=(folder) maxlength="300"; small { "Empty: " code { (folder) } "." } }
                    }
                    label.switch {
                        input type="checkbox" role="switch" name="to_s3" checked[v.plan.to_s3];
                        span { b { "Also to S3 (.tar.gz)" } small { "Uses the S3 copy's bucket." } }
                    }
                },
                more: html! {},
            })))
            div.actions.backup-actions {
                form.inline method="post" action="/settings/storage/backups/run" {
                    button type="submit" disabled[v.running] { (if v.running { "Backing up…" } else { "Back up now" }) }
                }
                @if v.has_latest { a.btn href="/settings/storage/backups/latest.tar.gz" { (icon("download")) "Download the latest" } }
            }
            @if !v.history.is_empty() {
                (crate::tables::TableCard {
                    label: "Backup runs",
                    head: html! { h2 { (icon("clock")) "Backup runs" } },
                    cols: &[
                        crate::tables::Col::Shown("When (UTC)"), crate::tables::Col::Signal("Result"),
                        crate::tables::Col::Num("Size"), crate::tables::Col::Num("Files"),
                        crate::tables::Col::Num("Took"), crate::tables::Col::Shown("Where"),
                    ],
                    body: html! { @for r in &v.history {
                        tr {
                            td.when { (r.at.get(..16).unwrap_or(&r.at).replace('T', " ")) " " span.muted { (r.how) } }
                            td { @if r.ok { span.tag.tone-good { (icon("task")) "ok" } } @else { span.tag.tone-bad { (icon("alert")) "failed" } br; span.small { (r.error.as_deref().unwrap_or("")) } } }
                            td.num { (bytes(r.bytes)) }
                            td.num { (r.files) }
                            td.num { (duration(r.secs)) }
                            td.path { (shown_path(&r.dest, &v.data_dir)) @if let Some(k) = &r.s3 { br; "s3: " (k) } }
                        }
                    } },
                    foot: html! {},
                }
                .render())
            }
            section.card.wide {
                h2.coral { (icon("shield")) "Restore" }
                p { "Restoring replaces the data, so it is done with the server stopped. Below, " code { "<data>" } " is the data directory (" code { (dir) } ", " code { "OPENLENS_DATA_DIR" } " where the server runs):" }
                pre.snippet { code { "# stop OpenLens, then
mv <data> <data>.old
cp -a <backups>/<copy> <data>
# start OpenLens" } }
                p.muted.small { code { "<backups>" } " is the backup folder (" code { (folder) } "). From S3: download " code { "backups/<copy>.tar.gz" } ", " code { "tar xzf" } " it and use the folder inside. S3 secrets are not in backups: enter them again after a restore." }
            }
        },
    )
}
