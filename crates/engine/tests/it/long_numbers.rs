//! The long numbers of the board (#1199, D-266): kept in proportion to what
//! they cost to count, then given to the boards that follow.

use std::time::Duration;

use openlens_engine::releases::traffic;
use openlens_engine::{EngineError, Filters, Long, Window, board_reusing, new_release};

use super::dataset;

/// `value`, for which queries ran as long as they do on a large app.
async fn slowly<T>(value: T) -> Result<T, EngineError> {
    openlens_query::ran_for(Duration::from_millis(300));
    Ok(value)
}

/// D-266: a number that took long to count is given again to the boards that
/// differ by their window or their zone alone, and they know when it was
/// counted. Another role or another map counts something else.
#[tokio::test]
async fn a_long_number_is_counted_once_for_every_window_and_zone() {
    let (_dir, q) = dataset();
    let q = q.keeping_long();
    let f = Filters::default();
    let first = Long::of(&q, "p", &f, Some(1)).await;
    assert_eq!(first.read("users", slowly(1)).await.unwrap(), 1);
    assert_eq!(first.read_window("visitors", slowly(1)).await.unwrap(), 1);
    assert_eq!(first.oldest(), None, "counted with this board");
    assert!(first.counted() >= 2 * Duration::from_millis(300));

    let other = Filters {
        window: Window::Rolling,
        tz: "Asia/Tokyo".into(),
        ..f.clone()
    };
    let later = Long::of(&q, "p", &other, Some(1)).await;
    assert_eq!(later.read_window("visitors", slowly(2)).await.unwrap(), 2);
    assert_eq!(later.oldest(), None, "it covers the window of the board");
    let counted = later.counted();
    assert_eq!(later.read("users", slowly(2)).await.unwrap(), 1, "kept");
    assert_eq!(later.counted(), counted, "it cost this board nothing");
    assert!(later.oldest().is_some());

    let admins = Filters {
        role: Some("admin".into()),
        ..f.clone()
    };
    for (f, map) in [(&admins, 1), (&f, 2)] {
        let long = Long::of(&q, "p", f, Some(map)).await;
        assert_eq!(long.read("users", slowly(3)).await.unwrap(), 3);
    }
}

/// D-266: only the server keeps them. Any other engine counts them each
/// time, as this one does in the tests.
#[tokio::test]
async fn an_engine_keeps_no_long_number_unless_asked_to() {
    let (_dir, q) = dataset();
    let long = Long::of(&q, "p", &Filters::default(), None).await;
    assert_eq!(long.read("users", slowly(1)).await.unwrap(), 1);
    assert_eq!(long.read("users", slowly(2)).await.unwrap(), 2);
}

/// D-266: the board gives the users of the month as they were counted last,
/// beside those of the day and of the week, which it counts itself. The
/// month never has fewer than the week.
#[tokio::test]
async fn a_board_shows_the_kept_users_of_the_month_beside_live_ones() {
    let (_dir, q) = dataset();
    let q = q.keeping_long();
    let f = Filters::default();
    let users = async |kept: Option<(i64, i64, i64)>| {
        q.kept().forget("p");
        if let Some(month) = kept {
            let earlier = Long::of(&q, "p", &f, None).await;
            earlier.read("users", slowly(month)).await.unwrap();
        }
        let long = Long::of(&q, "p", &f, None).await;
        let b = board_reusing(&q, "p", &f, None, None, &long).await.unwrap();
        (b.users, long.oldest().is_some())
    };
    let (kept, before) = users(Some((40, 50, 6))).await;
    assert_eq!((kept.mau, kept.known, kept.anonymous), (40, 50, 6));
    assert!(before, "counted before the board");
    assert_eq!(kept.wau, 3);

    let (few, _) = users(Some((1, 1, 0))).await;
    assert_eq!((few.mau, few.known, few.wau), (3, 3, 3));

    let (live, before) = users(None).await;
    assert_eq!((live.mau, live.known, live.wau), (3, 3, 3));
    assert!(!before);
}

/// D-266: when they take long to read, a board gives the releases as they
/// were read last, until events come in for one that nobody had seen.
#[tokio::test]
async fn a_board_shows_the_kept_releases_until_a_new_one_comes() {
    let (_dir, q) = dataset();
    let q = q.keeping_long();
    // An earlier board read them before the first of them came out.
    let earlier = Long::of(&q, "p", &Filters::default(), None).await;
    let none = async { slowly(traffic(&q, "p", "UTC", Some("elsewhere")).await?).await };
    earlier.read_window("releases", none).await.unwrap();

    let f = Filters {
        window: Window::Rolling,
        ..Filters::default()
    };
    let shown = async || {
        let long = Long::of(&q, "p", &f, None).await;
        let b = board_reusing(&q, "p", &f, None, None, &long).await.unwrap();
        (b.window.unwrap().releases, long.oldest().is_some())
    };
    let (kept, before) = shown().await;
    assert!(kept.is_empty(), "{kept:?}");
    assert!(before, "read before the board");
    new_release(&q, "p");
    assert_eq!(shown().await.0, ["v2", "v1"]);
}
