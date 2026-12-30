//! Product memory (#1092, D-235): the read route of the API, and the two
//! places a prediction comes in: the Approve form of a person, and an
//! agent's token, which must hold `write`.

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use openlens_engine::commands::learnings::predictions::{Direction, Prediction};
use openlens_engine::commands::learnings::{self as cmd, ListInput};
use openlens_engine::commands::{Caller, Command, Error};
use serde::Deserialize;

use crate::AppState;

pub(crate) fn routes() -> Router<AppState> {
    Router::new().route("/api/projects/{project}/learnings", get(api_list))
}

#[derive(Deserialize)]
struct ListQuery {
    #[serde(default)]
    feature: Option<String>,
    #[serde(default)]
    outcome: Option<String>,
    #[serde(default)]
    search: Option<String>,
}

/// `GET /api/projects/{id}/learnings?feature=&outcome=&search=`:
/// `learnings.list`.
async fn api_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<ListQuery>,
) -> Response {
    if let Some(r) = crate::api::guard(&state, &headers) {
        return r;
    }
    let input = ListInput {
        project: id,
        feature: q.feature,
        outcome: q.outcome,
        search: q.search,
    };
    match cmd::List::run(&state, &Caller::default(), input).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => {
            let status = match e {
                Error::NotFound => StatusCode::NOT_FOUND,
                Error::Invalid(_) => StatusCode::UNPROCESSABLE_ENTITY,
                Error::Unavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
                Error::Storage(_) => StatusCode::INTERNAL_SERVER_ERROR,
            };
            crate::apierr::json(status, e)
        }
    }
}

/// Whether the caller's token has the `write` scope at least. Proposing
/// takes a `read` token; a prediction counts in the calibration, and an
/// answer replaces what is there (D-255), so both take `write`. A token
/// that cannot be read has not.
pub(crate) fn may_write(state: &AppState, headers: &HeaderMap) -> bool {
    match crate::scopes::token_id(state, headers) {
        // The automation token.
        None => true,
        Some(id) => state
            .meta
            .api_tokens()
            .is_ok_and(|all| all.iter().any(|t| t.id == id && t.scope != "read")),
    }
}

/// What a person expects, as the Approve form sends it, with the mark of
/// what they read (D-325): every field is optional, and nothing chosen is
/// no prediction.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct ExpectForm {
    #[serde(default)]
    direction: String,
    #[serde(default)]
    size: String,
    /// Percent, 0 to 100.
    #[serde(default)]
    confidence: String,
    #[serde(default)]
    pub(crate) seen: String,
}

impl ExpectForm {
    /// The refusal `e` on the field it is about, as far as its words say it,
    /// with what was typed.
    pub(crate) fn kept(&self, e: &Error) -> openlens_ui::FormErrors {
        let said = e.to_string();
        let about = |words: &[&str]| words.iter().any(|w| said.starts_with(w));
        let (id, said) = if about(&["Say what you expect", "Choose what you expect"]) {
            ("expect-direction", said.as_str())
        } else if about(&["How sure you are"]) {
            ("expect-confidence", said.as_str())
        } else if about(&["prediction.confidence"]) {
            ("expect-confidence", "How sure you are is from 0 to 100%.")
        } else if about(&["By how much"]) {
            ("expect-size", said.as_str())
        } else if about(&["prediction.size"]) {
            ("expect-size", "By how much is a positive number.")
        } else {
            ("", said.as_str())
        };
        openlens_ui::FormErrors::field(id, said)
            .keep("expect-direction", &self.direction)
            .keep("expect-confidence", &self.confidence)
            .keep("expect-size", &self.size)
    }

    /// The prediction, or what to correct.
    pub(crate) fn prediction(&self) -> Result<Option<Prediction>, Error> {
        let (direction, size, sure) = (
            self.direction.trim(),
            self.size.trim(),
            self.confidence.trim(),
        );
        if direction.is_empty() {
            return if size.is_empty() && sure.is_empty() {
                Ok(None)
            } else {
                Err(Error::Invalid(
                    "Say what you expect, or leave the prediction empty.".into(),
                ))
            };
        }
        let number = |s: &str, what: &str| {
            s.parse::<f64>()
                .map_err(|_| Error::Invalid(format!("{what} is a number.")))
        };
        let p = Prediction {
            direction: Direction::parse(direction)
                .ok_or_else(|| Error::Invalid("Choose what you expect from the list.".into()))?,
            size: if size.is_empty() {
                None
            } else {
                Some(number(size, "By how much")?)
            },
            confidence: number(sure, "How sure you are, in percent,")? / 100.0,
        };
        p.check()?;
        Ok(Some(p))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(direction: &str, size: &str, confidence: &str) -> ExpectForm {
        ExpectForm {
            direction: direction.into(),
            size: size.into(),
            confidence: confidence.into(),
            seen: String::new(),
        }
    }

    #[test]
    fn an_empty_form_predicts_nothing_and_a_wrong_one_is_refused() {
        assert_eq!(form("", " ", "").prediction(), Ok(None));
        let p = form("improve", "0.05", "70").prediction().unwrap().unwrap();
        assert_eq!(p.direction, Direction::Improve);
        assert_eq!(p.size, Some(0.05));
        assert!((p.confidence - 0.7).abs() < 1e-9);
        for bad in [
            form("", "", "70"),
            form("improve", "", ""),
            form("improve", "", "NaN"),
            form("improve", "", "101"),
            form("improve", "inf", "70"),
            form("up", "", "70"),
        ] {
            assert!(bad.prediction().is_err(), "{bad:?}");
        }
    }
}
