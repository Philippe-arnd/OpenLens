//! The browser SDK's scripts: `/c.js` at its stable, pasted address,
//! and the recorder, survey widget and mood check it loads lazily, at
//! their stable and content-hashed URLs (#675, #1083). Moved out of
//! lib.rs as is.

/// The browser SDK, embedded at build time (`sdk/js/dist`, committed).
const SDK_JS: &str = include_str!("../../../sdk/js/dist/openlens.min.js");

/// The SDK as `/c.js` serves it (#675): the recorder and the survey
/// widget it loads lazily point to their content-hashed URLs
/// (`/sdk/r/<hash>.js`, `/sdk/s/<hash>.js`) instead of `/r.js` and `/s.js`,
/// so a release reaches them as soon as `/c.js` is fetched again. The
/// bundle names them in two places each (where it loads them, and the list
/// of its own bundles left out of the build fingerprint), all replaced.
/// Its `$lib_version` becomes the server's version.
fn sdk_body() -> &'static str {
    static BODY: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    BODY.get_or_init(|| {
        SDK_JS
            .replace("/r.js", &recorder_src())
            .replace("/s.js", &survey_src())
            .replace("/m.js", &mood_src())
            .replace(SDK_VERSION_TOKEN, env!("CARGO_PKG_VERSION"))
    })
}

/// The placeholder the browser SDK is built with for `$lib_version`
/// (`sdk/js/src/index.ts`): `/c.js` carries the server's version instead,
/// since the SDK it serves is the one it was released with.
pub(crate) const SDK_VERSION_TOKEN: &str = "0.0.0-openlens-version";

/// `GET /c.js`: the SDK for script-tag installs, at the stable URL pasted
/// into apps. Cached for an hour so that SDK updates roll out quickly
/// without hammering the server; the bundles it loads are immutable.
pub(crate) async fn sdk() -> impl axum::response::IntoResponse {
    (
        [
            ("content-type", "application/javascript; charset=utf-8"),
            ("cache-control", "public, max-age=3600"),
            ("access-control-allow-origin", "*"),
            ("x-content-type-options", "nosniff"),
        ],
        sdk_body(),
    )
}

/// The recorder's file name under `/sdk/r/` (#675).
fn recorder_file() -> &'static str {
    static FILE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    FILE.get_or_init(|| openlens_ui::hashed_name(RECORDER_JS, "js"))
}

fn recorder_src() -> String {
    format!("/sdk/r/{}", recorder_file())
}

/// The survey widget's file name under `/sdk/s/` (#675).
fn survey_file() -> &'static str {
    static FILE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    FILE.get_or_init(|| openlens_ui::hashed_name(SURVEY_JS, "js"))
}

fn survey_src() -> String {
    format!("/sdk/s/{}", survey_file())
}

/// The mood check's file name under `/sdk/m/` (#1083).
fn mood_file() -> &'static str {
    static FILE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    FILE.get_or_init(|| openlens_ui::hashed_name(MOOD_JS, "js"))
}

fn mood_src() -> String {
    format!("/sdk/m/{}", mood_file())
}

/// A lazy SDK bundle at its hashed URL: cached a year and immutable. A
/// `/c.js` cached before an upgrade asks for the previous name for up to
/// an hour: it is sent to the stable URL, which serves the current bundle.
fn hashed_bundle(
    file: &str,
    current: &str,
    body: &'static str,
    stable: &'static str,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    if file != current {
        return axum::response::Redirect::temporary(stable).into_response();
    }
    (
        [
            ("content-type", "application/javascript; charset=utf-8"),
            ("cache-control", "public, max-age=31536000, immutable"),
            ("access-control-allow-origin", "*"),
            ("x-content-type-options", "nosniff"),
        ],
        body,
    )
        .into_response()
}

/// `GET /sdk/r/{file}`: the replay recorder at its hashed URL (#675).
pub(crate) async fn recorder_hashed(
    axum::extract::Path(file): axum::extract::Path<String>,
) -> axum::response::Response {
    hashed_bundle(&file, recorder_file(), RECORDER_JS, "/r.js")
}

/// `GET /sdk/s/{file}`: the survey widget at its hashed URL (#675).
pub(crate) async fn survey_hashed(
    axum::extract::Path(file): axum::extract::Path<String>,
) -> axum::response::Response {
    hashed_bundle(&file, survey_file(), SURVEY_JS, "/s.js")
}

/// `GET /sdk/m/{file}`: the mood check at its hashed URL (#1083).
pub(crate) async fn mood_hashed(
    axum::extract::Path(file): axum::extract::Path<String>,
) -> axum::response::Response {
    hashed_bundle(&file, mood_file(), MOOD_JS, "/m.js")
}

/// The replay recorder (rrweb, MIT), loaded lazily by the SDK.
const RECORDER_JS: &str = include_str!("../../../sdk/js/dist/openlens-replay.min.js");

/// `GET /r.js`: the replay recorder bundle, at the stable URL the npm
/// package and `/c.js` files cached before #675 load.
pub(crate) async fn recorder() -> impl axum::response::IntoResponse {
    (
        [
            ("content-type", "application/javascript; charset=utf-8"),
            ("cache-control", "public, max-age=3600"),
            ("access-control-allow-origin", "*"),
            ("x-content-type-options", "nosniff"),
        ],
        RECORDER_JS,
    )
}

/// The micro-survey widget, loaded by the SDK only when a survey is due.
const SURVEY_JS: &str = include_str!("../../../sdk/js/dist/openlens-survey.min.js");

/// `GET /s.js`: the survey widget bundle, at its stable URL (see `/r.js`).
pub(crate) async fn survey_widget() -> impl axum::response::IntoResponse {
    (
        [
            ("content-type", "application/javascript; charset=utf-8"),
            ("cache-control", "public, max-age=3600"),
            ("access-control-allow-origin", "*"),
            ("x-content-type-options", "nosniff"),
        ],
        SURVEY_JS,
    )
}

/// The mood check (#1083, D-177), loaded by the SDK only while the
/// project has it on and the browser is due to be asked.
const MOOD_JS: &str = include_str!("../../../sdk/js/dist/openlens-mood.min.js");

/// `GET /m.js`: the mood check bundle, at its stable URL (see `/r.js`).
pub(crate) async fn mood_widget() -> impl axum::response::IntoResponse {
    (
        [
            ("content-type", "application/javascript; charset=utf-8"),
            ("cache-control", "public, max-age=3600"),
            ("access-control-allow-origin", "*"),
            ("x-content-type-options", "nosniff"),
        ],
        MOOD_JS,
    )
}
