//! `openlens-cli digest-email on|off` (#1446, D-436): the weekly digest by
//! email, for the person the token belongs to (`digest.subscribe`,
//! `digest.unsubscribe`), through the REST API.

use openlens_agentkit::query_value;

use crate::{Client, out};

/// The arguments of `openlens-cli digest-email`.
#[derive(clap::Args, Debug)]
pub(crate) struct DigestEmailArgs {
    /// `on` to receive it every Monday, `off` to stop.
    choice: Choice,
    /// Project id.
    #[arg(long, default_value = "default")]
    project: String,
}

/// On or off.
#[derive(clap::ValueEnum, Clone, Copy, Debug)]
pub(crate) enum Choice {
    /// Receive it.
    On,
    /// Stop.
    Off,
}

/// `PUT` or `DELETE /api/projects/{project}/digest/email`, printed.
pub(crate) fn run(c: &Client, a: &DigestEmailArgs) -> Result<bool, String> {
    let method = match a.choice {
        Choice::On => "PUT",
        Choice::Off => "DELETE",
    };
    let path = format!("/api/projects/{}/digest/email", query_value(&a.project));
    let (status, v) = c.call(method, &path, None)?;
    out(&v);
    Ok(status == 200)
}
