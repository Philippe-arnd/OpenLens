//! How the app is used over time: `use.rhythm` (#1098, D-226), how often
//! people come back to the app and to each feature, with the windows that
//! fit it. Written in [`crate::rhythm`].

use super::views::FilteredInput;
use super::{Access, Caller, Command, Error, Host};
use crate::EngineError;
use crate::rhythm;

/// An engine error as a command's.
fn refused(e: EngineError) -> Error {
    match e {
        EngineError::InvalidFilter(_) => Error::Invalid(e.to_string()),
        EngineError::Query(_) => Error::Unavailable(e.to_string()),
    }
}

/// `use.rhythm`: the app's rhythm and each feature's.
pub struct Rhythm;

impl Command for Rhythm {
    const NAME: &'static str = "use.rhythm";
    const ACCESS: Access = Access::Read;
    type Input = FilteredInput;
    type Output = rhythm::Rhythm;

    async fn run<H: Host>(
        host: &H,
        _: &Caller,
        input: FilteredInput,
    ) -> Result<rhythm::Rhythm, Error> {
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let map = host.feature_map(&p.id).await;
        let map = map.as_ref().map(|(m, v)| (m, *v));
        rhythm::read(host.query(), &p.id, map, &input.filters, true)
            .await
            .map_err(refused)
    }
}
