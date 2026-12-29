//! The S3 destination as commands (#1227, D-307, D-308): what it holds that
//! no project here reads, its deletion, and the way back to the disk for
//! the days of events that are there only. The host talks to the bucket.
//! The two actions start and return: `storage.get` says when they are over.

use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host};

/// The input of `storage.get` and `storage.bring_back`: none, the
/// destination is the instance's.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NoInput {}

/// What S3 holds under one project id that no project here reads. A project
/// deleted before 0.19.1 left it; or it is all that is left of a lost
/// server, or the data of another one with the same bucket and prefix.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Leftover {
    /// The project id in its path.
    pub project: String,
    /// A project here has this id. These files are older than it.
    pub reused: bool,
    /// Files.
    pub objects: usize,
    /// Their size.
    pub bytes: u64,
    /// The UTC days they are of.
    pub days: usize,
    /// The first of them (YYYY-MM-DD).
    pub first_day: Option<String>,
    /// The last of them.
    pub last_day: Option<String>,
}

/// What `storage.get` returns.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Holdings {
    /// The cold tier is on: old days move to S3 (D-032).
    pub cold_tier: bool,
    /// Days of events whose only copy is on S3.
    pub cold_days: usize,
    /// What S3 holds that no project here reads.
    pub leftovers: Vec<Leftover>,
    /// The action under way.
    pub running: Option<String>,
    /// Why the last action stopped before its end.
    pub error: Option<String>,
}

/// The days that `storage.bring_back` brings back.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct ColdDays {
    /// Days of events, over every project.
    pub days: usize,
    /// Their size on S3.
    pub bytes: u64,
}

/// `storage.get`: what the S3 destination holds, read from it now.
pub struct Get;

impl Command for Get {
    const NAME: &'static str = "storage.get";
    const ACCESS: Access = Access::Admin;
    type Input = NoInput;
    type Output = Holdings;

    async fn run<H: Host>(host: &H, _: &Caller, _: NoInput) -> Result<Holdings, Error> {
        host.s3_holdings().await
    }
}

/// The input of `storage.delete_leftovers`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DeleteLeftoversInput {
    /// The project id, as in [`Leftover::project`].
    pub project: String,
}

/// `storage.delete_leftovers`: delete what S3 holds under a project id that
/// no project here reads. There is no undo.
pub struct DeleteLeftovers;

impl Command for DeleteLeftovers {
    const NAME: &'static str = "storage.delete_leftovers";
    const ACCESS: Access = Access::Admin;
    type Input = DeleteLeftoversInput;
    type Output = Leftover;

    async fn run<H: Host>(
        host: &H,
        _: &Caller,
        i: DeleteLeftoversInput,
    ) -> Result<Leftover, Error> {
        host.delete_s3_leftovers(&i.project).await
    }
}

/// `storage.bring_back`: bring every day that is on S3 only back to the
/// disk, for good. Refused while the cold tier is on, and when the disk has
/// not enough room.
pub struct BringBack;

impl Command for BringBack {
    const NAME: &'static str = "storage.bring_back";
    const ACCESS: Access = Access::Admin;
    type Input = NoInput;
    type Output = ColdDays;

    async fn run<H: Host>(host: &H, _: &Caller, _: NoInput) -> Result<ColdDays, Error> {
        host.bring_cold_days_back().await
    }
}
