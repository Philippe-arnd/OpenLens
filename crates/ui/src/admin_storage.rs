//! The Storage page of the administration: disk, backups and S3.

use super::*;
use crate::detail::{confirm_href, word_dialog};
use crate::draw::Tone;
use crate::page_head::{PageHead, page_head};
use crate::project_settings::switch_button;
use crate::rows::state;
use crate::setting_line::{
    Line, LineForm, LinesOf, card_head, closed, edit_href, opened, setting_lines,
};

const PAGE: &str = "/settings/storage";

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
    /// After an action that failed and that has no line of its own.
    pub error: Option<String>,
    /// The line open: `runs`, `when`, `keep`, `kept`, `copy` or `on-s3`.
    pub open: Option<String>,
    /// The errors of the open line, the values above being what was typed
    /// in it (secrets excepted).
    pub errors: FormErrors,
    /// Asked to confirm that old days move to S3.
    pub confirm_move: bool,
    /// The reader's time zone.
    pub tz: String,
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

const DAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

/// A stored time as the reader reads it.
fn at(raw: &str, tz: &str) -> String {
    match chrono::DateTime::parse_from_rfc3339(raw) {
        Ok(t) => crate::replay_story::when(t.with_timezone(&chrono::Utc), tz),
        Err(_) => raw.to_owned(),
    }
}

impl StorageView {
    /// The copy on S3 works: only then may old days have it as their only
    /// place.
    fn copy_works(&self) -> bool {
        self.secret_ok && self.last_ok.is_some() && self.last_error.is_none()
    }

    /// Why something failed, without a full path of the server.
    fn said(&self, why: &str) -> String {
        let folder = shown_path(&self.plan.folder, &self.data_dir);
        let mut said = why.to_owned();
        for (full, short) in [
            (&self.plan.folder, folder),
            (&self.data_dir, data_dir_name(&self.data_dir)),
        ] {
            if full.len() > 1 {
                said = said.replace(full.as_str(), &short);
            }
        }
        said
    }

    /// Why the last copy failed; the time it is stored with is left out.
    fn copy_error(&self) -> Option<String> {
        let stored = self.last_error.as_deref()?;
        let why = match stored.split_once(' ') {
            Some((t, why)) if chrono::DateTime::parse_from_rfc3339(t).is_ok() => why,
            _ => stored,
        };
        Some(self.said(why))
    }
}

/// The runs, the download and how to restore: what *See all* opens.
fn runs(v: &StorageView, folder: &str) -> Markup {
    let dir = data_dir_name(&v.data_dir);
    html! {
        @if v.history.is_empty() { p.muted { "No backup yet." } } @else {
            div.table-scroll { table {
                thead { tr { th { "When" } th { "Result" } th.num { "Size" } th.num { "Files" } th.num { "Took" } th { "Where" } } }
                tbody { @for r in &v.history {
                    tr {
                        td { (at(&r.at, &v.tz)) @if r.how == "manual" { br; span.muted.small { "Asked for" } } }
                        td {
                            @if r.ok { (state("Done", Tone::Better)) }
                            @else { (state("Failed", Tone::Worse)) br; span.small { (v.said(r.error.as_deref().unwrap_or(""))) } }
                        }
                        td.num { (bytes(r.bytes)) }
                        td.num { (r.files) }
                        td.num { (duration(r.secs)) }
                        td { (shown_path(&r.dest, &v.data_dir)) @if let Some(k) = &r.s3 { br; "On S3: " (k) } }
                    }
                } }
            } }
        }
        @if v.has_latest { p { a.btn href="/settings/storage/backups/latest.tar.gz" { (icon("download")) "Download the latest" } } }
        h3 { "Bring a backup back" }
        p { "It replaces the data, so stop the server first. " code { "<data>" } " is the data folder (" code { (dir) } ", " code { "OPENLENS_DATA_DIR" } " where the server runs) and " code { "<backups>" } " is the folder of the backups (" code { (folder) } ")." }
        pre.snippet { code { "# stop OpenLens, then
mv <data> <data>.old
cp -a <backups>/<copy> <data>
# start OpenLens" } }
        p.muted.small { "From S3: download " code { "backups/<copy>.tar.gz" } ", " code { "tar xzf" } " it and use the folder inside. The S3 secret is not in a backup: enter it again after." }
        p { a href=(PAGE) { "Close" } }
    }
}

/// The last backup, in a line.
fn last_backup(v: &StorageView) -> Markup {
    let good = v.history.iter().find(|r| r.ok);
    html! {
        @match v.history.first() {
            None => { span.muted { "None yet" } }
            Some(r) if r.ok => {
                (at(&r.at, &v.tz)) ", " (bytes(r.bytes)) " " (state("Done", Tone::Better))
            }
            Some(r) => {
                (at(&r.at, &v.tz)) " " (state("Failed", Tone::Worse))
                br;
                span.muted {
                    @match good { Some(g) => { "The last good one: " (at(&g.at, &v.tz)) } None => "No good one yet" }
                }
            }
        }
    }
}

fn when_fields(p: &BackupPlan) -> Markup {
    html! {
        input type="hidden" name="line" value="when";
        label.field { "When"
            select name="schedule" {
                @for (k, l) in [("off", "Off"), ("daily", "Every day"), ("weekly", "Every week")] {
                    option value=(k) selected[p.schedule == k] { (l) }
                }
            }
        }
        label.field { "Hour, UTC" select name="hour" { @for h in 0u8..24 { option value=(h) selected[p.hour == h] { (format!("{h:02}:00")) } } } }
        label.field { "Day"
            select name="weekday" { @for (i, d) in DAYS.iter().enumerate() { option value=(i + 1) selected[usize::from(p.weekday) == i + 1] { (d) } } }
            small { "For every week only." }
        }
    }
}

fn keep_fields(p: &BackupPlan, folder: &str) -> Markup {
    html! {
        input type="hidden" name="line" value="keep";
        label.field { "Copies" input type="number" name="keep" min="1" max="60" value=(p.keep) required; small { "The oldest goes first. Each takes as much room as the data." } }
        label.field { "Folder" input type="text" name="dir" value=(p.dir) placeholder=(folder) maxlength="300"; small { "Empty: " code { (folder) } "." } }
        label.check { input type="checkbox" name="to_s3" value="on" checked[p.to_s3]; " Also on S3, with the copy below" }
    }
}

/// *Backups*.
fn backups_card(v: &StorageView, of: LinesOf<'_>, folder: &str) -> Markup {
    let p = &v.plan;
    let hour = format!("{:02}:00 UTC", p.hour);
    let day = usize::from(p.weekday).checked_sub(1);
    let day = day.and_then(|i| DAYS.get(i)).copied().unwrap_or("week");
    let form = |fields| {
        Some(LineForm {
            action: "/settings/storage/backups",
            fields,
            submit: "Save",
            more: html! {},
        })
    };
    let lines = [
        Line {
            form: form(when_fields(p)),
            ..Line::shown(
                "when",
                "When",
                html! {
                    @match p.schedule.as_str() {
                        "daily" => { "Every day at " (hour) }
                        "weekly" => { "Every " (day) " at " (hour) }
                        _ => { span.muted { "Off" } }
                    }
                },
            )
        },
        Line {
            form: form(keep_fields(p, folder)),
            ..Line::shown(
                "keep",
                "Keep",
                html! {
                    @if p.keep == 1 { "The last one" } @else { "The last " (p.keep) }
                    br; span.muted { "In " (folder) @if p.to_s3 { ", and on S3" } }
                },
            )
        },
    ];
    html! {
        section.card.wide #backups aria-labelledby="backups-h" {
            (card_head("backups-h", "Backups", Some(html! { "A backup is made while the server runs. When one fails, the admins of every project get an email, if emails are set up." }), html! {}))
            p.muted { "A copy of everything at one moment, which you can bring back." }
            dl.srows {
                @if of.open == Some("runs") { (opened("runs", "Last backup", runs(v, folder))) }
                @else { (closed(PAGE, "runs", "Last backup", last_backup(v), "See all")) }
            }
            (setting_lines(of, &lines))
        }
    }
}

fn copy_fields(v: &StorageView) -> Markup {
    html! {
        p.muted { "Copied every hour: each day of events once it is over, and the settings once a day." }
        label.field { "Bucket" input type="text" name="bucket" value=[v.bucket.as_deref()] maxlength="63" required; }
        label.field { "Region" input type="text" name="region" value=[v.region.as_deref()] placeholder="us-east-1" maxlength="40"; }
        label.field { "Address" input type="url" name="endpoint" value=[v.endpoint.as_deref()] placeholder="https://" maxlength="200"; small { "Empty for AWS. For R2, MinIO or Garage, the address of the server." } }
        label.field { "Prefix" input type="text" name="prefix" value=[v.prefix.as_deref()] placeholder="openlens" maxlength="100"; small { "The folder in the bucket." } }
        label.field { "Access key" input type="text" name="access_key" value=[v.access_key.as_deref()] maxlength="200" autocomplete="off" required; }
        label.field { "Secret key"
            input type="password" name="secret" maxlength="200" autocomplete="new-password";
            small { @if v.secret_set { "Saved. Empty: it stays the same." } @else { "Stored encrypted, never shown again." } }
        }
    }
}

/// The *Copy* line: where, and how the last copy went.
fn copy_line<'a>(v: &'a StorageView, open: bool) -> Line<'a> {
    let set = v.bucket.is_some();
    let value = html! {
        @match &v.bucket {
            None => { span.muted { "Not set up" } }
            Some(b) => {
                (b)
                @if let Some(e) = v.endpoint.as_deref().filter(|e| !e.is_empty()) { " at " (e) } @else { " at AWS" }
                br;
                @if let Some(e) = v.copy_error() { (state("The last copy failed", Tone::Worse)) " " (e) br; }
                span.muted {
                    @match &v.last_ok {
                        Some(t) => { "Last copy " (at(t, &v.tz)) @if let Some(n) = &v.last_objects { ", " (n) " files" } }
                        None => "No copy yet",
                    }
                }
            }
        }
    };
    let remove = html! { @if set { button.btn.ghost type="submit" name="action" value="remove" formnovalidate { "Remove" } } };
    Line {
        note: match (v.from_env, set) {
            (true, _) => "Set by the environment of the server",
            (_, false) => "Backups stay on this machine only",
            _ => "",
        },
        form: (!v.from_env && (set || open)).then(|| LineForm {
            action: "/settings/storage/s3",
            fields: copy_fields(v),
            submit: "Save",
            more: remove,
        }),
        action: html! {
            @if set {
                form.inline method="post" action="/settings/storage/s3" { button.btn.ghost.sm type="submit" name="action" value="test" { "Test" span.sr-only { " the connection" } } }
            } @else if !v.from_env {
                a.btn.ghost.sm href=(edit_href(PAGE, "copy")) { "Set it up" }
            }
        },
        ..Line::shown("copy", "Copy", value)
    }
}

/// *Move old days to S3*: off at once, on after a confirmation.
fn move_line(v: &StorageView) -> Line<'static> {
    let ready = v.copy_works();
    Line {
        note: match (v.cold_from_env, v.cold_on, ready) {
            (true, _, _) => "Set by the environment of the server",
            (_, true, _) => "The days older than 120 days leave this server",
            (_, _, true) => "It frees space. Old periods load slower",
            _ => "Needs a copy that works first. It frees space, and old periods load slower",
        },
        action: html! {
            @if v.cold_from_env {}
            @else if v.cold_on { (switch_button("/settings/storage/cold", "on", "Move old days to S3", true)) }
            @else if ready { a.btn.ghost.sm href=(confirm_href(PAGE, Confirm::Move)) { "Turn it on…" } }
        },
        ..Line::shown(
            "move",
            "Move old days to S3",
            html! { @if v.cold_on { "On" } @else { span.muted { "Off" } } },
        )
    }
}

/// *A copy on S3*.
fn s3_card(v: &StorageView, of: LinesOf<'_>) -> Markup {
    let lines = [copy_line(v, of.open == Some("copy")), move_line(v)];
    html! {
        section.card.wide #s3 aria-labelledby="s3-h" {
            (card_head("s3-h", "A copy on S3", None, html! {}))
            p.muted { "Works with AWS, R2, MinIO and Garage. It survives the loss of this machine." }
            @if v.secret_set && !v.secret_ok && !v.from_env { p.alert role="alert" { "The saved secret key cannot be read any more: enter it again." } }
            @if v.cold_days > 0 {
                p.alert role="status" { strong { (v.cold_days) @if v.cold_days == 1 { " day" } @else { " days" } " of events " @if v.cold_days == 1 { "is" } @else { "are" } " only on S3." } " Losing the bucket, or a rule that deletes its old files, loses them." }
            }
            @if let Some(why) = &v.cold_blocked { p.alert role="alert" { "No day moves: " (why) "." } }
            (setting_lines(of, &lines))
            @if v.bucket.is_some() { dl.srows { (crate::s3_holdings::line(&v.s3, v.cold_days, v.cold_on, of.open == Some("on-s3"))) } }
        }
    }
}

/// Settings → Storage and backups (#218, #1429): the backups, the space and
/// the copy on S3, each edited in its line. Local paths are printed from the
/// data directory's name on, never in full.
pub fn storage(v: &StorageView) -> Markup {
    let folder = shown_path(&v.plan.folder, &v.data_dir);
    let of = LinesOf {
        page: PAGE,
        open: v.open.as_deref(),
        errors: &v.errors,
    };
    let used = v.capacity.as_ref().ok().and_then(|c| c.used_bytes);
    let failed = v.history.first().filter(|r| !r.ok);
    layout(
        "Storage and backups",
        None,
        html! {
            (page_head(&PageHead {
                title: "Administration",
                about: Some(html! { "Where the data is, and its copies." }),
                line: html! {
                    "For the whole OpenLens server, every project. Only admins see it."
                    @if let Some(b) = used { " " (openlens_engine::capacity::bytes_text(b)) " on this server." }
                },
                actions: html! {
                    form.inline method="post" action="/settings/storage/backups/run" {
                        button.btn.primary type="submit" disabled[v.running] { (if v.running { "Backing up…" } else { "Back up now" }) }
                    }
                },
            }))
            @if let Some(n) = &v.notice { (flash(n)) }
            @if let Some(e) = &v.error { p.alert role="alert" { (v.said(e)) } }
            @if v.running { p role="status" { "A backup is being made. " a href=(PAGE) { "See if it is over" } } }
            @if let Some(r) = failed {
                p.alert role="alert" { "The last backup failed, " (at(&r.at, &v.tz)) ": " (v.said(r.error.as_deref().unwrap_or("no reason was kept"))) }
            }
            (backups_card(v, of, &folder))
            (crate::capacity::space(&v.capacity, PAGE, of.open == Some("kept")))
            (s3_card(v, of))
            @if v.confirm_move {
                (word_dialog("Move old days to S3?",
                    html! { "S3 becomes the only copy of the days of events older than 120 days: once every file is there and checked, they leave this server. If the bucket is lost, they are lost. OpenLens first reads the rules of the bucket, and moves nothing if one deletes the files, or archives them, before 400 days." },
                    "/settings/storage/cold", Confirm::Move, "Move old days", PAGE))
            }
        },
    )
}

#[cfg(test)]
#[path = "admin_storage_tests.rs"]
mod tests;
