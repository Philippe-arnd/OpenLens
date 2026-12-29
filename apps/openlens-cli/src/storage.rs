//! `openlens-cli storage` (#1227, D-307, D-308): what the S3 destination
//! holds, and the two actions on it (`storage.*`, admin token).

use clap::Subcommand;

use crate::{Client, out, query_value};

#[derive(Subcommand)]
pub(crate) enum StorageCmd {
    /// What S3 holds, read from the bucket now: the days of events that are
    /// there only, the files that no project here reads, and the action
    /// under way.
    Show,
    /// Delete the files of one project id that no project here reads, as
    /// `show` lists them. There is no undo. They may be all that is left of
    /// a lost server, or belong to another one with the same bucket.
    DeleteLeftovers {
        /// The project id.
        project: String,
    },
    /// Bring the days of events that are on S3 only back to the server's
    /// disk. The cold tier must be off, with twice their size free.
    BringBack,
}

/// Run one `storage` subcommand: true when the server agreed.
pub(crate) fn run(c: &Client, cmd: &StorageCmd) -> Result<bool, String> {
    let (status, v) = match cmd {
        StorageCmd::Show => c.call("GET", "/api/storage", None)?,
        StorageCmd::DeleteLeftovers { project } => {
            let path = format!("/api/storage/leftovers/{}", query_value(project));
            c.call("DELETE", &path, None)?
        }
        StorageCmd::BringBack => c.call("POST", "/api/storage/bring-back", None)?,
    };
    out(&v);
    Ok((200..300).contains(&status))
}
