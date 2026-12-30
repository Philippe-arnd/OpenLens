//! Erasing what a project collected, and keeping the project (#1412).

use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host};

/// The input of `projects.erase_data`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EraseDataInput {
    /// The project's id.
    pub project: String,
    /// Its name, typed by who asks.
    pub confirm: String,
}

/// What an erasure did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Erased {
    /// Everything on this server is erased.
    pub done: bool,
    /// The copy on S3 is still there: the next hourly copy deletes it.
    pub s3_copy_pending: bool,
    /// What is still there and why, when something could not go. Run the
    /// erasure again to finish it.
    pub left: Vec<String>,
}

/// `projects.erase_data`: erase what the project collected (events, daily
/// tables, recordings, people, subscriptions, uptime, conversations with
/// Ask), and keep the project, its key, and what its team set up. There is no
/// undo. As for its deletion, a token needs the `admin` scope.
pub struct EraseData;

impl Command for EraseData {
    const NAME: &'static str = "projects.erase_data";
    const ACCESS: Access = Access::Write;
    type Input = EraseDataInput;
    type Output = Erased;

    async fn run<H: Host>(host: &H, _: &Caller, i: EraseDataInput) -> Result<Erased, Error> {
        let p = host.project(&i.project).await.ok_or(Error::NotFound)?;
        if i.confirm.trim() != p.name.trim() {
            return Err(Error::Invalid(
                "this erases everything the project collected: repeat the project's name in `confirm`"
                    .into(),
            ));
        }
        host.erase_collected(&p.id).await
    }
}
