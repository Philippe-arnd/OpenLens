//! Heavy pages streamed the way the board is (#686, D-073): a page that is
//! not ready within [`QUICK`] sends its shell first (head, sidebar and a
//! waiting panel), then its content when it is computed. The panel hides
//! itself, in CSS, once the content follows it. Errors after the first byte
//! show in the page (status 200).

use std::convert::Infallible;
use std::future::Future;
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::http::{StatusCode, header};
use axum::response::Response;
use futures::StreamExt;
use maud::{Markup, PreEscaped};

/// How long a page may take before its shell is sent first: a page ready
/// sooner goes out whole, with its own status and no panel to flash, and a
/// slower one shows its waiting panel well within a second.
const QUICK: Duration = Duration::from_millis(500);

/// The largest page body read back to stream its content.
const MAX_PAGE: usize = 64 * 1024 * 1024;

/// `page` at once when it is ready within [`QUICK`]; otherwise `shell` (a
/// page whose `<main>` ends with the waiting panel,
/// [`openlens_ui::waiting_shell`]) at once, then the content of `page`'s
/// `<main>` when it is ready.
pub(crate) async fn page<F>(shell: Markup, page: F) -> Response
where
    F: Future<Output = Response> + Send + 'static,
{
    // A slow page is finished once the request is over.
    let words = crate::population::current_words();
    let mut page = Box::pin(crate::population::with_words(words, page));
    if let Ok(r) = tokio::time::timeout(QUICK, &mut page).await {
        return r;
    }
    let shell = shell.into_string();
    let Some(cut) = shell.rfind("</main>") else {
        return page.await;
    };
    let (open, close) = (shell[..cut].to_owned(), shell[cut..].to_owned());
    let rest = async move {
        let r = page.await;
        let bytes = axum::body::to_bytes(r.into_body(), MAX_PAGE)
            .await
            .unwrap_or_default();
        let full = String::from_utf8_lossy(&bytes);
        let filters = full_filters(&full);
        let inner = main_content(&full).map_or_else(
            || {
                "<p class=\"alert\" role=\"alert\">Couldn't finish this page. Reload it.</p>"
                    .to_owned()
            },
            str::to_owned,
        );
        Ok::<_, Infallible>(Bytes::from(filters + &inner + &close))
    };
    let stream = futures::stream::iter([Ok::<_, Infallible>(Bytes::from(open))])
        .chain(futures::stream::once(rest));
    let mut r = crate::web::html_page(StatusCode::OK, PreEscaped(String::new()));
    r.headers_mut().remove(header::CONTENT_LENGTH);
    *r.body_mut() = Body::from_stream(stream);
    r
}

/// The whole filter bar of `page`, with the lists that needed a query, as an
/// inert `<template>`: `filters.js` completes the bar of the shell from it
/// (D-371). Nothing for a page without a bar, such as an error.
pub(crate) fn full_filters(page: &str) -> String {
    page.split_once(openlens_ui::FILTERS_START)
        .and_then(|(_, rest)| rest.split_once(openlens_ui::FILTERS_END))
        .map_or_else(String::new, |(bar, _)| {
            format!("<template id=\"filters-full\">{bar}</template>")
        })
}

/// What a whole page has inside its `<main>`, whatever attributes the tag
/// carries (`id="main"`, the skip link's target, #680), without the filters
/// and the tabs, which the shell sent already.
pub(crate) fn main_content(page: &str) -> Option<&str> {
    let open = page.find("<main")?;
    let start = open + page.get(open..)?.find('>')? + 1;
    let end = page.rfind("</main>")?;
    let inner = page.get(start..end)?;
    Some(
        inner
            .split_once(openlens_ui::PAGE_START)
            .map_or(inner, |(_, body)| body),
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn shell() -> Markup {
        PreEscaped(
            "<html><body><main id=\"main\"><div class=\"board-waiting\">Computing…</div></main><footer></footer></body></html>"
                .to_owned(),
        )
    }

    fn whole(status: StatusCode, inner: &str) -> Response {
        crate::web::html_page(
            status,
            PreEscaped(format!(
                "<html><body><main id=\"main\" tabindex=\"-1\">{inner}</main></body></html>"
            )),
        )
    }

    #[tokio::test]
    async fn a_quick_page_goes_out_whole_with_its_own_status() {
        let r = page(shell(), async { whole(StatusCode::BAD_REQUEST, "nope") }).await;
        assert_eq!(r.status(), StatusCode::BAD_REQUEST);
        let body = axum::body::to_bytes(r.into_body(), 1 << 20).await.unwrap();
        let body = String::from_utf8_lossy(&body);
        assert!(
            body.contains("nope") && !body.contains("Computing"),
            "{body}"
        );
    }

    #[tokio::test]
    async fn a_slow_page_sends_its_waiting_panel_before_its_content() {
        let (tx, rx) = futures::channel::oneshot::channel::<()>();
        let r = page(shell(), async move {
            let _ = rx.await;
            whole(StatusCode::OK, "<p>the flow</p>")
        })
        .await;
        let mut chunks = r.into_body().into_data_stream();
        let first = chunks.next().await.unwrap().unwrap();
        let first = String::from_utf8_lossy(&first).into_owned();
        assert!(first.contains("Computing"), "{first}");
        assert!(
            !first.contains("</main>") && !first.contains("the flow"),
            "{first}"
        );
        tx.send(()).unwrap();
        let second = chunks.next().await.unwrap().unwrap();
        let second = String::from_utf8_lossy(&second).into_owned();
        // The content lands after the panel, in the same `<main>`.
        assert!(second.starts_with("<p>the flow</p></main>"), "{second}");
        assert!(!second.contains("<main"), "{second}");
    }

    /// Audience and Lifecycle say whom they count from these words.
    #[tokio::test]
    async fn a_slow_page_still_knows_whom_its_numbers_stand_for() {
        use crate::population::{current_words, with_words};
        let (tx, rx) = futures::channel::oneshot::channel::<()>();
        let slow = page(shell(), async move {
            let _ = rx.await;
            let words = current_words().unwrap_or_else(|| "nobody said".to_owned());
            whole(StatusCode::OK, &words)
        });
        let r = with_words(Some("measured in detail".to_owned()), slow).await;
        assert_eq!(current_words(), None, "the request is over");
        tx.send(()).unwrap();
        let body = axum::body::to_bytes(r.into_body(), 1 << 20).await.unwrap();
        let body = String::from_utf8_lossy(&body);
        assert!(body.contains("Computing"), "sent in two parts: {body}");
        assert!(body.contains("measured in detail"), "{body}");
    }

    /// The shell has the filters and the tabs: a second bar would open the
    /// first one's lists.
    #[test]
    fn the_content_sent_later_has_no_second_bar() {
        let start = openlens_ui::PAGE_START;
        let page = format!("<main id=\"main\"><nav>tabs</nav>{start}<h1>Flow</h1></main>");
        assert_eq!(main_content(&page), Some("<h1>Flow</h1>"));
    }

    #[test]
    fn the_whole_filter_bar_follows_as_a_template() {
        let (start, end) = (openlens_ui::FILTERS_START, openlens_ui::FILTERS_END);
        let page = format!("<header>{start}<select></select>{end}</header><main>x</main>");
        assert_eq!(
            full_filters(&page),
            "<template id=\"filters-full\"><select></select></template>"
        );
        assert_eq!(full_filters("<header></header><main>x</main>"), "");
    }
}
