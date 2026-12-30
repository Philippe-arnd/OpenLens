//! How the app is used over time: `use.rhythm` (#1098, D-226), how often
//! people come back to the app and to each feature, with the windows that
//! fit it. Written in [`crate::rhythm`].
//!
//! `use.shape` (#1105, D-227) is the shape of use: the active-days curve
//! and growth accounting. Written in [`crate::use_shape`].

use openlens_meta::Project;
use serde::{Deserialize, Serialize};

use super::views::FilteredInput;
use super::{Access, Caller, Command, Error, Host};
use crate::rhythm::{self, Cadence};
use crate::use_shape::{self, Ask, Short};
use crate::{EngineError, Filters};

/// The longest feature key or account taken, in bytes.
const MAX_TEXT: usize = 200;

/// An engine error as a command's.
fn refused(e: EngineError) -> Error {
    match e {
        EngineError::InvalidFilter(_) => Error::Invalid(e.to_string()),
        EngineError::Query(_) | EngineError::Unread(_) => Error::Unavailable(e.to_string()),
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

/// The input of `use.shape`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShapeInput {
    /// Project id.
    pub project: String,
    /// The environment, role and release.
    pub filters: Filters,
    /// Only the use of this feature (an old key counts as the feature
    /// renamed from it).
    #[serde(default)]
    pub feature: Option<String>,
    /// Only the people of this account.
    #[serde(default)]
    pub account: Option<String>,
    /// `week`, `month` (28 days) or `quarter` (84 days); the one that fits
    /// the app's rhythm when absent.
    #[serde(default)]
    pub period: Option<String>,
}

/// `value`, trimmed; none when empty, an error when it is too long.
fn short_text(value: Option<&str>, what: &str) -> Result<Option<String>, Error> {
    match value.map(str::trim) {
        None | Some("") => Ok(None),
        Some(v) if v.len() > MAX_TEXT => Err(Error::Invalid(format!(
            "{what} is longer than {MAX_TEXT} bytes"
        ))),
        Some(v) => Ok(Some(v.to_owned())),
    }
}

/// The period a request names, `week`, `month` or `quarter`; none when it
/// names none.
pub(super) fn period(value: Option<&str>) -> Result<Option<Cadence>, Error> {
    match value.map(str::trim) {
        None | Some("") => Ok(None),
        Some("week") => Ok(Some(Cadence::Daily)),
        Some("month") => Ok(Some(Cadence::Weekly)),
        Some("quarter") => Ok(Some(Cadence::Monthly)),
        Some(_) => Err(Error::Invalid(
            "period must be week, month or quarter".to_owned(),
        )),
    }
}

/// `use.shape`: how many days people are active, and who came and left.
pub struct Shape;

impl Command for Shape {
    const NAME: &'static str = "use.shape";
    const ACCESS: Access = Access::Read;
    type Input = ShapeInput;
    type Output = use_shape::Shape;

    async fn run<H: Host>(
        host: &H,
        _: &Caller,
        input: ShapeInput,
    ) -> Result<use_shape::Shape, Error> {
        let period = period(input.period.as_deref())?;
        let account = short_text(input.account.as_deref(), "account")?;
        let asked = short_text(input.feature.as_deref(), "feature")?;
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let map = host.feature_map(&p.id).await;
        let map = map.as_ref().map(|(m, v)| (m, *v));
        // An old key is the feature renamed from it.
        let feature = asked
            .as_deref()
            .map(|k| map.and_then(|(m, _)| m.current_key(k)).unwrap_or(k));
        // The accounts are read from the events: only for an app that
        // sends some.
        let accounts = host
            .meta()
            .account_plans(&p.id)
            .is_ok_and(|known| !known.is_empty());
        let ask = Ask {
            period,
            feature,
            account: account.as_deref(),
            groups: true,
            accounts,
        };
        use_shape::read(host.query(), &p.id, map, &input.filters, ask)
            .await
            .map_err(refused)?
            .ok_or_else(|| {
                Error::Invalid(format!(
                    "fewer than {} people of this account were seen: its use is not shown",
                    use_shape::MIN_PEOPLE
                ))
            })
    }
}

/// The shape of use in a few numbers, for `kpi_report` and the digest.
/// `Ok(None)` when nobody was active in the last two periods; an error
/// when the days cannot be read, which is not the same.
///
/// # Errors
/// A filter is refused, or the days cannot be read.
pub(crate) async fn short<H: Host>(
    host: &H,
    p: &Project,
    f: &Filters,
) -> Result<Option<Short>, Error> {
    let map = host.feature_map(&p.id).await;
    let map = map.as_ref().map(|(m, v)| (m, *v));
    let shape = use_shape::read(host.query(), &p.id, map, f, Ask::default())
        .await
        .map_err(refused)?;
    Ok(shape.and_then(Short::of))
}
