//! Static assets at content-hashed, immutable URLs (#579, #675).

use super::*;

async fn text(r: axum::response::Response) -> String {
    let body = axum::body::to_bytes(r.into_body(), 1 << 22).await.unwrap();
    String::from_utf8(body.to_vec()).unwrap()
}

/// #675: the player and its stylesheet answer at their hashed URLs,
/// cached a year; the old addresses still answer, with the same content;
/// an unknown hash does not.
#[tokio::test]
async fn the_player_answers_at_its_hashed_immutable_urls() {
    let h = harness();
    for (src, old) in [
        (openlens_ui::player_js_src(), "/assets/player.js"),
        (openlens_ui::player_css_href(), "/assets/player.css"),
    ] {
        let hashed = get(&h, src, None, false).await;
        assert_eq!(hashed.status(), StatusCode::OK, "{src}");
        assert!(
            hashed.headers()["cache-control"]
                .to_str()
                .unwrap()
                .contains("immutable")
        );
        let stable = get(&h, old, None, false).await;
        assert!(
            !stable.headers()["cache-control"]
                .to_str()
                .unwrap()
                .contains("immutable")
        );
        assert_eq!(text(hashed).await, text(stable).await, "{src}");
    }
    let gone = get(&h, "/assets/player/0000000000000000.js", None, false).await;
    assert_eq!(gone.status(), StatusCode::NOT_FOUND);
}
