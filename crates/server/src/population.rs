//! Whom the numbers of people stand for, beside them (#1234, D-322): with
//! users measured anonymously, the answers of the API that hold numbers of
//! people get a `population`, and their pages the same words. The agent
//! tools read the API, so they get it too. The board, the digest and the
//! portfolio carry their own, made with their numbers.

use axum::body::{Body, to_bytes};
use axum::extract::{Query, Request, State};
use axum::http::{Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::Response;
use openlens_engine::population::{Population, of};
use serde::Deserialize;

use crate::AppState;

/// The answers with numbers of people: what follows
/// `/api/projects/{project}/`, alone or before a `/`.
const ANSWERS: &[&str] = &[
    "accounts",
    "acquisition",
    "alert-rule-drafts",
    "alert-rule-replay",
    "alert-rules",
    "audience",
    "breakdown",
    "brief",
    "churn",
    "errors",
    "evidence",
    "feature-map/features",
    "feature-map/health",
    "feature-map/overview",
    "feature-map/relations",
    "features",
    "feedback",
    "flows",
    "goals",
    "handbook",
    "impact",
    "insights",
    "kpi-report",
    "lifecycle",
    "next-actions",
    "pages",
    "people",
    "recurring-revenue",
    "releases",
    "rhythm",
    "routes",
    "searches",
    "subtraction",
    "surveys",
    "tickets",
    "use-shape",
];

/// The pages with numbers of people: the word after `/p/{project}/`.
const PAGES: &[&str] = &[
    "accounts",
    "acquisition",
    "actions",
    "ask",
    "audience",
    "breakdown",
    "churn",
    "errors",
    "features",
    "feedback",
    "flags",
    "flows",
    "goals",
    "handbook",
    "handbook.md",
    "map",
    "pages",
    "releases",
    "retention",
    "revenue",
    "routes",
    "rules",
    "surveys",
    "tickets",
    "timeline",
];

tokio::task_local! {
    /// The words of the page being rendered.
    static WORDS: Option<String>;
}

/// For `openlens_ui`: the current request's [`WORDS`].
pub(crate) fn current_words() -> Option<String> {
    WORDS.try_with(Clone::clone).ok().flatten()
}

/// `page`, with `words` for the current request's [`WORDS`]. A page that is
/// sent in two parts is finished after the request: it takes them along.
pub(crate) async fn with_words<F: Future>(words: Option<String>, page: F) -> F::Output {
    WORDS.scope(words, page).await
}

/// The environment a page or an answer is about.
#[derive(Default, Deserialize)]
struct Env {
    env: Option<String>,
    environment: Option<String>,
}

/// The environment of an answer to a question asked with a body, which
/// [`Env`] cannot read: its handler leaves it with the answer.
#[derive(Clone)]
pub(crate) struct Environment(pub(crate) String);

impl Env {
    fn of(req: &Request) -> String {
        let q = Query::<Self>::try_from_uri(req.uri()).map_or_else(|_| Self::default(), |q| q.0);
        [q.env, q.environment]
            .into_iter()
            .flatten()
            .map(|e| e.trim().to_owned())
            .find(|e| !e.is_empty())
            .unwrap_or_else(|| "production".to_owned())
    }
}

/// The project of `path` and what follows it, after `under`.
fn split<'a>(path: &'a str, under: &str) -> Option<(&'a str, &'a str)> {
    path.strip_prefix(under)?
        .split_once('/')
        .filter(|(project, _)| openlens_replay::valid_id(project))
}

/// Does `rest`, after the project, answer with numbers of people?
fn answers(method: &Method, rest: &str) -> bool {
    // An impact is asked with a body, and one person's profile holds no
    // number of people.
    !rest.starts_with("people/")
        && (method == Method::GET || (method == Method::POST && rest == "impact"))
        && ANSWERS.iter().any(|a| {
            rest.strip_prefix(a)
                .is_some_and(|more| more.is_empty() || more.starts_with('/'))
        })
}

/// What the `people` of a comparison are (D-243, D-245, D-322): each day of
/// somebody anonymous, not an average.
const COMPARED: &str = "A comparison takes somebody measured anonymously as another person every \
                        day: its `people` is higher than the number of people behind it, and a \
                        range, a detectable change or a number of days can be a little too small.";

/// What the size of a comparison between users is in `insights` (D-322): its
/// shares are made from the days.
const DAYS: &str = "In the comparisons `finish`, `role_use` and `funnel_step`, `n` counts each \
                    user once a day: it is higher than the number of people behind it.";

/// The note of the answer `rest`, after the project, `general` being that of
/// the others. The measure of a ticket holds comparisons beside other numbers.
fn note_of(rest: &str, general: String) -> String {
    let parts: Vec<&str> = rest.split('/').collect();
    match parts[..] {
        ["evidence", "compare" | "budget"] => {
            format!("Some users are measured anonymously, with a new id every day. {COMPARED}")
        }
        ["tickets", _, "measure"] => format!("{general} {COMPARED}"),
        ["insights"] => format!("{general} {DAYS}"),
        ["acquisition"] => format!("{general} {}", openlens_engine::SIGNED_IN_ANONYMOUSLY),
        _ => general,
    }
}

/// Add whom the numbers stand for to the pages and the answers with numbers
/// of people. The access layer is outside this one: a page is read by
/// somebody who may see it; an answer is only completed once it was given.
pub(crate) async fn layer(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let path = req.uri().path().to_owned();
    let env = Env::of(&req);
    if let Some((project, page)) = split(&path, "/p/") {
        let first = page.split('/').next().unwrap_or_default();
        let shown = req.method() == Method::GET && PAGES.contains(&first);
        let words = if shown {
            of(&state.query, project, &env).await.map(|p| p.note)
        } else {
            None
        };
        return with_words(words, next.run(req)).await;
    }
    let asked = split(&path, "/api/projects/").filter(|(_, rest)| answers(req.method(), rest));
    let r = next.run(req).await;
    let json = r
        .headers()
        .get(header::CONTENT_TYPE)
        .is_some_and(|t| t.as_bytes() == b"application/json");
    let env = r
        .extensions()
        .get::<Environment>()
        .map_or(env, |e| e.0.clone());
    match asked {
        Some((project, rest)) if r.status() == StatusCode::OK && json => {
            match of(&state.query, project, &env).await {
                Some(mut p) => {
                    p.note = note_of(rest, p.note);
                    with(r, &p).await
                }
                None => r,
            }
        }
        _ => r,
    }
}

/// The answer `r` with its `population`.
async fn with(r: Response, p: &Population) -> Response {
    let (mut parts, body) = r.into_parts();
    let (Ok(body), Ok(more)) = (to_bytes(body, usize::MAX).await, serde_json::to_string(p)) else {
        return crate::apierr::json(
            StatusCode::INTERNAL_SERVER_ERROR,
            "the answer could not be written",
        );
    };
    parts.headers.remove(header::CONTENT_LENGTH);
    Response::from_parts(parts, Body::from(added(&body, &more)))
}

/// The JSON object `body` with one more key, `population`; anything else as
/// it is. The object is not read again: some hold megabytes.
fn added(body: &[u8], population: &str) -> Vec<u8> {
    let body = body.trim_ascii();
    let Some(open) = body
        .strip_suffix(b"}")
        .filter(|b| b.starts_with(b"{"))
        .map(<[u8]>::trim_ascii_end)
    else {
        return body.to_vec();
    };
    let comma = if open.len() == 1 { "" } else { "," };
    [
        open,
        format!("{comma}\"population\":{population}}}").as_bytes(),
    ]
    .concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_object_gets_one_more_key_and_the_rest_stays() {
        let p = r#"{"people":5}"#;
        for (body, now) in [
            (r#"{"a":1}"#, r#"{"a":1,"population":{"people":5}}"#),
            ("{}", r#"{"population":{"people":5}}"#),
            ("{ }\n", r#"{"population":{"people":5}}"#),
            ("[1]", "[1]"),
            ("", ""),
        ] {
            assert_eq!(added(body.as_bytes(), p), now.as_bytes(), "{body}");
        }
    }

    /// The people of a comparison are a sum of days, and the general note
    /// says that a number of people is their average.
    #[test]
    fn a_comparison_has_a_note_of_its_own() {
        let of = |rest: &str| note_of(rest, "An average.".to_owned());
        for rest in ["evidence/compare", "evidence/budget"] {
            assert!(of(rest).ends_with(COMPARED) && !of(rest).contains("average"));
        }
        assert_eq!(of("tickets/f1/measure"), format!("An average. {COMPARED}"));
        assert_eq!(of("insights"), format!("An average. {DAYS}"));
        for rest in ["evidence/chart", "tickets", "releases/compare"] {
            assert_eq!(of(rest), "An average.", "{rest}");
        }
    }

    /// Acquisition has no column for the people signed in anonymously: its
    /// note says so.
    #[test]
    fn the_note_of_acquisition_says_whom_it_leaves_out() {
        let note = note_of("acquisition", "An average.".to_owned());
        assert!(note.starts_with("An average. People signed in anonymously are neither users"));
    }

    #[test]
    fn only_reads_with_numbers_of_people_are_completed() {
        let (get, post) = (Method::GET, Method::POST);
        assert!(answers(&get, "churn") && answers(&get, "releases/v1/report"));
        assert!(answers(&get, "people") && !answers(&get, "people/ann"));
        assert!(answers(&post, "impact") && !answers(&post, "goals"));
        // The board carries its own.
        for other in [
            "board",
            "churned",
            "events",
            "feature-map",
            "feature-map/versions",
        ] {
            assert!(!answers(&get, other), "{other}");
        }
        assert_eq!(
            split("/api/projects/p1/churn/flags", "/api/projects/"),
            Some(("p1", "churn/flags"))
        );
        assert_eq!(split("/api/projects", "/api/projects/"), None);
    }
}
