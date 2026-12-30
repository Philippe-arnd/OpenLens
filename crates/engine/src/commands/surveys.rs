//! `surveys.list` (#1398): the micro-surveys of a project with their answers
//! over a period. `GET /api/projects/{id}/surveys`, `openlens-cli surveys` and
//! the MCP `surveys` tool run it, and the Surveys page and the exit survey
//! read their answers through [`results`].
//!
//! The free answers go only to a caller allowed to read personal text
//! ([`Caller::detail`]), as those of `feedback.list` do (D-116); the others get
//! their number. The rules are in [`crate::surveys`].

use openlens_flags::survey::Survey;
use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host};
use crate::surveys::{SurveyResults, feature_of, survey_results};
use crate::{Filters, PagePeriod, UnreadReason};

/// What says that the surveys are not known: it does not look like a project
/// without any (#1277).
pub const UNREAD: &str = "The surveys could not be read now";

/// The input of `surveys.list`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ListInput {
    /// Project id.
    pub project: String,
    /// The board filters; the defaults (production, UTC days) when absent.
    #[serde(default)]
    pub filters: Filters,
    /// The last days read, 1 to 90; when absent, the period of `filters`,
    /// else 30 days.
    #[serde(default)]
    pub days: Option<i64>,
}

/// One survey.
#[derive(Debug, Clone, Serialize)]
pub struct Listed {
    /// Its definition.
    #[serde(flatten)]
    pub survey: Survey,
    /// The feature whose event shows it; none when no feature has it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
}

/// The surveys of a project and their answers.
#[derive(Debug, Clone, Serialize)]
pub struct Surveys {
    /// The period of the answers.
    pub period: PagePeriod,
    /// The surveys, by key.
    pub surveys: Vec<Listed>,
    /// The answers of each survey that had one or was closed, those of a
    /// survey that is gone included; absent when they could not be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub results: Option<Vec<SurveyResults>>,
    /// Why the answers could not be read: they are unknown, not none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub results_unread: Option<String>,
    /// Whether the free answers are given: only to admins and the automation
    /// token.
    pub texts: bool,
}

/// The surveys stored for `project`; one that cannot be understood is left
/// out.
///
/// # Errors
/// [`Error::Storage`] when they cannot be read.
pub(super) fn stored<H: Host>(host: &H, project: &str) -> Result<Vec<Survey>, Error> {
    let rows = host.meta().surveys(project);
    Ok(rows
        .map_err(|e| Error::Storage(e.to_string()))?
        .iter()
        .filter_map(|j| serde_json::from_str(j).ok())
        .collect())
}

/// The answers to `surveys` over `period`, with the free ones when `texts`.
///
/// # Errors
/// A failed read.
pub async fn results<H: Host>(
    host: &H,
    project: &str,
    surveys: &[Survey],
    (f, period): (&Filters, &PagePeriod),
    texts: bool,
) -> crate::Result<Vec<SurveyResults>> {
    let map = host.feature_map(project).await;
    let src = crate::source(map.as_ref().map(|(m, _)| m));
    survey_results(host.query(), project, &src, f, period, surveys, texts).await
}

/// `surveys.list`: the surveys and their answers.
pub struct List;

impl Command for List {
    const NAME: &'static str = "surveys.list";
    const ACCESS: Access = Access::Read;
    type Input = ListInput;
    type Output = Surveys;

    async fn run<H: Host>(host: &H, caller: &Caller, input: ListInput) -> Result<Surveys, Error> {
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let (f, period) = super::days::period(host, &p.id, input.filters, input.days).await?;
        let surveys =
            stored(host, &p.id).map_err(|e| Error::Unavailable(format!("{UNREAD}: {e}")))?;
        let read = results(host, &p.id, &surveys, (&f, &period), caller.detail).await;
        let (results, results_unread) = match read {
            Ok(r) => (Some(r), None),
            Err(e) => (None, Some(UnreadReason::of(&e).words().to_owned())),
        };
        let map = host.feature_map(&p.id).await.map(|(m, _)| m);
        Ok(Surveys {
            period,
            surveys: surveys
                .into_iter()
                .map(|survey| Listed {
                    feature: feature_of(map.as_ref(), &survey.trigger),
                    survey,
                })
                .collect(),
            results,
            results_unread,
            texts: caller.detail,
        })
    }
}
