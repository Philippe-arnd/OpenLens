//! The stylesheet: the files of `assets/css/`, put together at compile time
//! in the order below, and served as one file. The order matters: inside a
//! `@layer`, a later rule wins over an earlier one of the same weight.
//!
//! The parts of UI v4 and each of its screens have their own file
//! (`v4_*.css`), so that two changes made at the same time do not meet. An
//! empty one is a screen not redrawn yet. Put the rules inside
//! `@layer components { }`, and what moves inside `@layer motion { }`.
//! A rule that a v4 file replaces is removed from the older file (D-377).

/// Stylesheet, served at [`crate::css_href`] (and at `/assets/app.css` for
/// pages cached before #579), without the comments of its files: they are for
/// who writes it, and were a fifth of the download.
pub static CSS: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| without_comments(FILES));

/// `css` without what stands between `/*` and `*/`. No string of ours holds
/// either (tested).
fn without_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some((before, comment)) = rest.split_once("/*") {
        out.push_str(before);
        rest = comment.split_once("*/").map_or("", |(_, after)| after);
    }
    out.push_str(rest);
    out
}

/// The files as written.
const FILES: &str = concat!(
    include_str!("../assets/css/tokens.css"),
    include_str!("../assets/css/base.css"),
    include_str!("../assets/css/layout.css"),
    include_str!("../assets/css/components.css"),
    include_str!("../assets/css/utilities.css"),
    include_str!("../assets/css/goto.css"),
    include_str!("../assets/css/slo.css"),
    include_str!("../assets/css/status_page.css"),
    include_str!("../assets/css/shell.css"),
    include_str!("../assets/css/entry.css"),
    include_str!("../assets/css/tables.css"),
    include_str!("../assets/css/forms.css"),
    include_str!("../assets/css/board.css"),
    include_str!("../assets/css/motion.css"),
    include_str!("../assets/css/detail.css"),
    include_str!("../assets/css/behaviour.css"),
    include_str!("../assets/css/people.css"),
    include_str!("../assets/css/quality.css"),
    include_str!("../assets/css/product.css"),
    include_str!("../assets/css/fidelity.css"),
    include_str!("../assets/css/v4_tone.css"),
    include_str!("../assets/css/v4_measure.css"),
    include_str!("../assets/css/v4_feature_line.css"),
    include_str!("../assets/css/v4_shapes.css"),
    include_str!("../assets/css/v4_bars.css"),
    include_str!("../assets/css/v4_rows.css"),
    include_str!("../assets/css/v4_overlay.css"),
    include_str!("../assets/css/v4_filter_bar.css"),
    include_str!("../assets/css/v4_nav.css"),
    include_str!("../assets/css/v4_palette.css"),
    include_str!("../assets/css/v4_home.css"),
    include_str!("../assets/css/v4_actions.css"),
    include_str!("../assets/css/v4_goals.css"),
    include_str!("../assets/css/v4_errors.css"),
    include_str!("../assets/css/v4_churn.css"),
    include_str!("../assets/css/v4_audience.css"),
    include_str!("../assets/css/v4_retention.css"),
    include_str!("../assets/css/v4_acquisition.css"),
    include_str!("../assets/css/v4_revenue.css"),
    include_str!("../assets/css/v4_features.css"),
    include_str!("../assets/css/v4_feature.css"),
    include_str!("../assets/css/v4_releases.css"),
    include_str!("../assets/css/v4_live.css"),
    include_str!("../assets/css/v4_uptime.css"),
    include_str!("../assets/css/v4_rules.css"),
    include_str!("../assets/css/v4_timeline.css"),
    include_str!("../assets/css/v4_replay.css"),
    include_str!("../assets/css/v4_routes.css"),
    include_str!("../assets/css/v4_replays.css"),
    include_str!("../assets/css/v4_pages.css"),
    include_str!("../assets/css/v4_forms.css"),
    include_str!("../assets/css/v4_flags.css"),
    include_str!("../assets/css/v4_surveys.css"),
    include_str!("../assets/css/v4_feedback.css"),
    include_str!("../assets/css/v4_events.css"),
    include_str!("../assets/css/v4_person.css"),
    include_str!("../assets/css/v4_settings.css"),
    include_str!("../assets/css/v4_admin.css"),
    include_str!("../assets/css/v4_ask.css"),
    include_str!("../assets/css/v4_heatmap.css"),
    include_str!("../assets/css/v4_flow.css"),
    include_str!("../assets/css/v4_handbook.css"),
    include_str!("../assets/css/v4_digest.css"),
    include_str!("../assets/css/forced_colours.css"),
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_comments_are_left_out() {
        assert_eq!(without_comments("a{} /* x */b{}/**/"), "a{} b{}");
        assert_eq!(without_comments("a{} /* open"), "a{} ");
        assert!(!CSS.contains("/*") && !CSS.contains("*/"));
        // Every rule is still there, and no string held a comment mark.
        assert_eq!(FILES.matches("/*").count(), FILES.matches("*/").count());
        for line in FILES.lines().filter(|l| l.contains("/*")) {
            let before = line.split("/*").next().unwrap_or_default();
            assert_eq!(before.matches('"').count() % 2, 0, "{line}");
        }
    }
}
