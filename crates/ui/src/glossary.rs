//! What each KPI counts and over which window (#405): one table, shown on
//! an ⓘ next to every tile's label (hover, keyboard focus, tap), with no
//! script. The wording follows `docs/kpis.md`, the contract.

use maud::{Markup, html};

/// (tile label, definition). Labels with a variable part (the currency of
/// *Revenue*) are matched on the text before ` (`.
pub(crate) const KPI: &[(&str, &str)] = &[
    // The moves between plans (docs/kpis.md), on Revenue.
    (
        "Upgrades",
        "Moves to a higher plan in the order of the feature map, or from a free plan to a paid one, over the last 30 days. A change within one plan is not a move.",
    ),
    (
        "Downgrades",
        "Moves to a lower plan in the order of the feature map, or from a paid plan to a free one, over the last 30 days.",
    ),
    // Audience and Acquisition.
    (
        "Countries",
        "Countries with at least one visitor over the last 30 days, from the IP address, which is never stored.",
    ),
    (
        "Top country",
        "The country with the most visitors over the last 30 days, and its share of the visitors whose country is known.",
    ),
    (
        "Top device",
        "The kind of device most visitors used over the last 30 days, and its share of the visitors whose device is known.",
    ),
    (
        "Users acquired",
        "Users seen in the last 90 days, each counted once, under the source of their first or last touch.",
    ),
    // The lifecycle (#708, docs/kpis.md).
    (
        "Visitors",
        "Anonymous visitors of the period never linked to a user, plus the accounts created in it whose anonymous visits were linked by identify.",
    ),
    (
        "Accounts created",
        "People whose signup falls in the period: the account's created_at when the app sends it with identify or the import, else their first identify ever.",
    ),
    (
        "Invited",
        "Accounts created in the period whose person accepted an invitation (invite_accepted) in it. Shown when the app sends it.",
    ),
    (
        "Activated",
        "Accounts created in the period that reached a success event of the feature map (the value moment).",
    ),
    (
        "Paid",
        "Accounts created in the period whose plan is one of the map's paid `plans:`, or, when the map declares none, with revenue on a success event.",
    ),
    (
        "Retained",
        "Accounts created in the period before the churn window started, active in the last 7 days. Churned: inactive for longer than the churn window. People who signed up before the period are counted apart, as existing users.",
    ),
    (
        "Active people",
        "Distinct identified users with at least one event over the board's period: the last 28 whole days by default (a release or a date range when picked), or the last 30 days on a shared board or one release. Known users: identified users seen in the last 90 days. Today, so far: users with an event today. Robots and, unless ticked, the team are left out. When some users are measured anonymously, the number of a period is the average of its days.",
    ),
    (
        "Stickiness",
        "Daily active people ÷ monthly active people (last 30 days). Higher means people come back more often.",
    ),
    (
        "Finished",
        "Started tasks that were completed, over the board's period (the last 28 whole days by default): a session that uses a feature with a success event starts one task, completed when it reaches that event. A session counts 30 minutes after its last event. Against the same length before.",
    ),
    (
        "Sessions with a completed task",
        "Share of the board's period's sessions (the last 28 whole days by default) with a feature use. A session counts 30 minutes after its last event. Shown instead of Finished when the feature map declares no success event: add one to a feature to measure completion.",
    ),
    (
        "Sessions with errors",
        "Share of the board's period's sessions (the last 28 whole days by default) with at least one captured error.",
    ),
    (
        "Performance",
        "Largest Contentful Paint at the 75th percentile, last 7 days: how long until the main content is on screen. Good up to 2.5 s, poor over 4 s (the public thresholds).",
    ),
    (
        "How people feel",
        "The mood check's answers to \"How's it going today?\" over the period: the share of Great minus the share of Not great, from −100 to +100, with the range it is likely in (95%). Few answers give a wide range. The change against the period before comes with its own range. Counts only: no answer's text.",
    ),
    (
        "Changes that moved their metric",
        "Changes whose ticket has a finding that says *improved*, out of those with a conclusion. Your agent or you conclude, from the numbers OpenLens measures on request; what OpenLens judged itself before 0.19 still counts.",
    ),
    (
        "Deploy frequency",
        "Changes shipped per week over the period: the deploy hook's succeeded deploys, else releases that reached live (95 % of a day's visitors) or were rolled back.",
    ),
    (
        "Lead time",
        "Median time from a release's first commit to live. The first commit's time is read from git by `openlens-cli release --commit`; unknown for releases recorded without it.",
    ),
    (
        "Change failure rate",
        "Changes that failed ÷ changes: failed deploys, deploys or releases rolled back, and releases whose finding is regressed.",
    ),
    (
        "Time to restore",
        "Median time from a failed change to the rollback or the next change that did not fail. Failures not restored yet are counted apart.",
    ),
    (
        "Errors",
        "Errors captured in the last 30 minutes, for everyone.",
    ),
    (
        "Active accounts",
        "Of the accounts with 3 known users or more, those with a user active in the last 30 days, and the largest falls of the share of active people against the 30 days before. Smaller accounts are never named.",
    ),
    (
        "Churn",
        "Users active at the start of the window who have had no event since, ÷ users active at the start.",
    ),
    (
        "Net change",
        "New users + users back after a gap − users gone, over the window.",
    ),
    (
        "Quiet users",
        "Users who have not churned and pass the limits chosen below the table: days since their last activity, and active days lost against the window before.",
    ),
    (
        "Median lifetime",
        "Time after which half the users of a cohort have churned (Kaplan–Meier median).",
    ),
    (
        "Revenue",
        "Sum of the purchase events' amounts in the period, in the project's currency; payers are distinct users who paid.",
    ),
    (
        "Upgrades",
        "Moves to a higher plan of the feature map's `plans:` (or from a free plan to a paid one) sent by identify() in the last 30 days, against the 30 days before; downgrades are the reverse. Shown only when the map declares plans.",
    ),
    (
        "Users",
        "Distinct users who used this feature in the last 30 days: identified people, or every visitor until somebody outside the team is identified.",
    ),
    (
        "Uses",
        "Times the feature was used in the last 30 days, by everyone, visitors included.",
    ),
    (
        "Succeeded",
        "Distinct users who reached its declared success event in the last 30 days.",
    ),
];

/// Metric column headers (#405, part 2): (header, definition). Every
/// numeric header (`th.num`) goes through [`th_num`]; the test below fails
/// on a literal one left plain, except the counts in [`NOT_METRIC`].
pub(crate) const COLUMNS: &[(&str, &str)] = &[
    // Visitors and acquisition (#708, #709, docs/kpis.md).
    (
        "Visitors",
        "Anonymous visitors in the window: people browsing without being logged in, counted once per browser.",
    ),
    (
        "All visitors (30 d)",
        "Everyone who came in the last 30 days, logged in or not: the identified users plus the anonymous visitors. Robots and the team are left out. Reach counts the identified users of the last 7 days.",
    ),
    (
        "All visitors",
        "Everyone who came over the page's window, logged in or not: the identified users plus the anonymous visitors. Robots and, unless ticked, the team are left out.",
    ),
    (
        "Users (30 min)",
        "Distinct users (identified people) in this row, over the last 30 minutes.",
    ),
    (
        "All visitors (30 min)",
        "Everyone in this row over the last 30 minutes, logged in or not. The team is left out.",
    ),
    // Declared events (#1079, D-175).
    (
        "Events (30 d)",
        "Times the declared event arrived in the last 30 days, whatever the period chosen above.",
    ),
    (
        "Signup rate",
        "Accounts created out of visitors and accounts: a lower bound, since a visitor who signs up on another device is not linked.",
    ),
    (
        "Rage clicks",
        "Clicks in a burst: three fast clicks on the same element, a sign that it did not respond as expected.",
    ),
    (
        "Reach half",
        "Share of the page's visits that scrolled at least half way down.",
    ),
    (
        "Reach the end",
        "Share of the page's visits that scrolled to the end (90% of the page or more).",
    ),
    (
        "Users",
        "Distinct users in this row, over the page's window: identified people, or every visitor until somebody outside the team is identified. Robots and, unless ticked, the team are left out.",
    ),
    (
        "Sessions",
        "Visits in this row. A session ends after 30 minutes without an event.",
    ),
    ("Errors", "Captured errors in this row."),
    (
        "Events",
        "Every event received for this row, page views and clicks included.",
    ),
    (
        "Now",
        "The KPI's current value, over the window the goal is measured on.",
    ),
    (
        "Last before leaving",
        "Times the form was left unsent with this field as the last one touched: where people gave up.",
    ),
    (
        "Came back to it",
        "Times the form was filled by someone who returned to this field after another one: a sign of hesitation. One fill counts once.",
    ),
    (
        "Time spent",
        "Median time spent in this field, from focus to blur.",
    ),
    ("Features", "Features declared in this area of the map."),
    (
        "Uses (30 d)",
        "Times the features were used in the last 30 days, by everyone, visitors included.",
    ),
    (
        "Uses (7 d)",
        "Times the feature was used in the last 7 days (7 times 24 hours), by everyone, visitors included, in every environment.",
    ),
    (
        "Went on",
        "Users of the first feature who used the second one afterwards.",
    ),
    (
        "Skipped the first",
        "Users of the second feature who never used the first one.",
    ),
    (
        "Sessions together",
        "Sessions of the last 30 days that used both features.",
    ),
    (
        "Lift",
        "How many times more often the two features share a session than if they were unrelated (×1 = no relation).",
    ),
    (
        "Comes first",
        "Of the sessions that used both, the share where the first feature was used before the second.",
    ),
    ("Share", "This row's part of the total."),
    (
        "Length",
        "How long it lasted, from the first failed check to the first good one.",
    ),
    (
        "Reached value",
        "Share of these users who reached a success event (a value moment) in the window.",
    ),
    (
        "Came back",
        "Share of these users active again in a later week.",
    ),
    (
        "Churned",
        "Users with no event for longer than the churn window, ÷ users in this row.",
    ),
    (
        "Stayed",
        "Users still active after this day, ÷ users in this row.",
    ),
    (
        "Tried it",
        "Users who used this feature at least once in the window.",
    ),
    (
        "Did not",
        "Users active in the window who never used this feature.",
    ),
    (
        "Still here at 30 days",
        "Share of this role's users still active 30 days after their first visit.",
    ),
    (
        "Churned users",
        "Churned users whose last session ended here.",
    ),
    (
        "Difference",
        "The first group's share less the second's, in points, with the range it is likely in (95%). A range that holds 0 may be chance.",
    ),
    (
        "Users who stayed",
        "Users still active who also went through this place.",
    ),
    (
        "Active in it",
        "People, or accounts, with a page view, a click or another action in the period; in brackets, the change from the period before.",
    ),
    ("First time", "Active for the first time in this period."),
    (
        "Back again",
        "Active in this period, not in the one before, and seen earlier.",
    ),
    ("In both", "Active in this period and in the one before."),
    ("Left", "Active in the period before, and not in this one."),
    ("One day only", "Active on a single day of the last period."),
    (
        "Half the days or more",
        "Active on at least half of the days of the last period: the core.",
    ),
    (
        "Days between uses",
        "The middle value, over the people counted, of the mean number of days between two days with a use, with its 95% range.",
    ),
    (
        "People counted",
        "People active on 3 days or more in the last 90 days, of all who used it.",
    ),
    ("Quiet for", "Time since this user's last event."),
    (
        "Active days, last window",
        "Distinct days with an event in the latest churn window.",
    ),
    (
        "Window before",
        "Distinct days with an event in the window before it.",
    ),
    ("Nudged", "Users who saw this flag's nudge (flag on)."),
    (
        "Active, last 7 days",
        "Share of these users with an event in the last 7 days.",
    ),
    (
        "Held out",
        "Users kept without the nudge (flag off), to compare with.",
    ),
    ("This week", "The week shown, Monday to Sunday in UTC."),
    ("Week before", "The 7 days before the week shown."),
    (
        "Change",
        "This week compared with the week before, in percent.",
    ),
    (
        "Sessions with errors",
        "Share of these sessions with at least one captured error.",
    ),
    (
        "Times",
        "Occurrences: how many times it happened in the window.",
    ),
    (
        "Active time",
        "Time with user input in the recording; idle stretches of over 2 minutes are left out. The full length is below.",
    ),
    ("Bounce", "Share of sessions with at most one interaction."),
    (
        "Adoption",
        "Share of the period's active people who used the feature; hover for the count.",
    ),
    (
        "Task time",
        "Median time from the first use to the success event (p90 below).",
    ),
    (
        "Time from the step before",
        "Median time from the step before to this one, for the users who reached both, in order.",
    ),
    (
        "Succeeded",
        "Users who reached its declared success event, ÷ its users.",
    ),
    (
        "Users with it on",
        "Users of this feature who had the flag on while using it, last 30 days.",
    ),
    (
        "Uses",
        "Uses of the map's features, by everyone, visitors included.",
    ),
    (
        "Requests",
        "Server requests to this route in the last 7 days, counted by the server SDK's middleware.",
    ),
    (
        "5xx",
        "Share of this route's requests answered with a server error (status 500 to 599).",
    ),
    (
        "p50",
        "Median response time of the route, in ms: the upper bound of the duration bucket that holds it.",
    ),
    (
        "p95",
        "95 % of the route's requests answered within this time, in ms (upper bound of its duration bucket).",
    ),
    (
        "Slowest",
        "The longest response time of the route in the period, in ms.",
    ),
    (
        "vs baseline",
        "The difference with the baseline variant in points, its 95% interval, and the chance p of a difference at least as large if the two were the same.",
    ),
    // Recurring revenue (#1102, docs/kpis.md).
    ("Start", "Recurring revenue a month when the month started."),
    ("New", "From accounts that never paid before."),
    (
        "Resurrected",
        "From accounts that had stopped paying and pay again.",
    ),
    (
        "Expansion",
        "What accounts that already paid pay more: a higher plan, more seats.",
    ),
    ("Contraction", "What accounts that still pay pay less."),
    (
        "Churned revenue",
        "What the accounts that stopped paying paid.",
    ),
    (
        "End",
        "Recurring revenue a month when the month ended, or now: the start and every movement.",
    ),
    (
        "Paying accounts",
        "Accounts with a subscription that pays at the end of the month.",
    ),
    (
        "Quick ratio",
        "What was won (new, resurrected, expansion) divided by what was lost (contraction, churned). None when nothing was lost.",
    ),
    (
        "Net retention",
        "What the accounts paying at the start pay at the end, divided by what they paid at the start. New accounts are left out.",
    ),
    (
        "Gross retention",
        "The same without expansion: how much of the revenue at the start was kept.",
    ),
    (
        "A month now",
        "What the account pays a month, yearly amounts spread over their months.",
    ),
    (
        "A month 30 days ago",
        "What the account paid a month 30 days ago.",
    ),
];

/// Numeric headers that are plain facts, not metrics (no definition).
#[cfg(test)]
pub(crate) const NOT_METRIC: &[&str] = &["Size", "Files", "Took", "Comments", "Step"];

thread_local! {
    /// Distinct ids for the tooltips of one page (a header can repeat).
    static SEQ: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// The definition of a column header, if there is one.
pub(crate) fn column(label: &str) -> Option<&'static str> {
    COLUMNS.iter().find(|(k, _)| *k == label).map(|(_, d)| *d)
}

fn col_info(label: &str) -> Markup {
    let Some(def) = column(label) else {
        return html! {};
    };
    let id = format!(
        "col-{}",
        SEQ.with(|c| {
            c.set(c.get().wrapping_add(1));
            c.get()
        })
    );
    bubble(&id, label, html! { (def) })
}

/// The ⓘ button and the bubble it opens, the one function for all of them
/// (#1304): native `popovertarget`, so a click, a tap or Enter opens it,
/// Escape or a click elsewhere closes it, and the browser sets
/// `aria-expanded` (#682). With a mouse it opens on hover too
/// ([`crate::info_script`]). The bubble is the next sibling of the button,
/// so a click inside it does not toggle it. `id` is unique in the page,
/// `what` is what the text is about.
pub(crate) fn bubble(id: &str, what: &str, body: Markup) -> Markup {
    html! {
        button.kpi-info type="button" popovertarget=(id) aria-label={ "What is " (what) "?" } { (crate::icon("info")) }
        span.kpi-def popover="auto" id=(id) { (body) }
    }
}

/// A numeric (metric) column header with its definition on an ⓘ.
pub(crate) fn th_num(label: &str) -> Markup {
    html! { th.num scope="col" { (label) " " (col_info(label)) } }
}

/// A text column header that holds a computed judgement (significance).
pub(crate) fn th_def(label: &str) -> Markup {
    html! { th scope="col" { (label) " " (col_info(label)) } }
}

/// The definition of a tile label, if there is one.
pub(crate) fn definition(label: &str) -> Option<&'static str> {
    let key = label.split(" (").next().unwrap_or(label);
    KPI.iter()
        .find(|(k, _)| *k == key)
        .map(|(_, d)| *d)
        // The number of a column says the same on a tile.
        .or_else(|| column(key))
}

/// The ⓘ button that opens a definition on click, Enter or tap.
pub(crate) fn info(label: &str) -> Markup {
    let Some(def) = definition(label) else {
        return html! {};
    };
    let id: String = format!(
        "def-{}",
        label
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            })
            .collect::<String>()
    );
    bubble(&id, label, html! { (def) })
}

/// The ⓘ of a Web Vital (#408): what the visitor feels and the
/// thresholds, from the engine's knowledge table.
pub(crate) fn vital_info(name: &str) -> Markup {
    let Some(g) = openlens_engine::vitals_guide(name) else {
        return html! {};
    };
    let id = format!("def-vital-{}", name.to_ascii_lowercase());
    let show = |v| openlens_engine::vitals::show(name, v);
    bubble(
        &id,
        name,
        html! { strong { (g.title) } ". " (g.feels) " Good: " (show(g.good)) " or less; poor: above " (show(g.poor)) "." },
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    /// Every `tile(` call's label (third argument, a literal) has an entry.
    #[test]
    fn every_tile_has_a_definition() {
        let sources = [
            include_str!("board/mod.rs"),
            include_str!("board/findings.rs"),
            include_str!("board/tiles.rs"),
            include_str!("board/charts.rs"),
            include_str!("board/moved.rs"),
            include_str!("board/lifecycle.rs"),
            include_str!("vitals.rs"),
            include_str!("events.rs"),
            include_str!("uptime_page.rs"),
            include_str!("flow.rs"),
            include_str!("admin_ai.rs"),
            include_str!("admin_storage.rs"),
            include_str!("admin_tokens.rs"),
            include_str!("tickets_page.rs"),
            include_str!("manage.rs"),
            include_str!("flags_page.rs"),
            include_str!("pages_page.rs"),
            include_str!("replays_page.rs"),
            include_str!("surveys_page.rs"),
            include_str!("goals.rs"),
            include_str!("admin_audit.rs"),
            include_str!("forms_page.rs"),
            include_str!("timeline_page.rs"),
            include_str!("team.rs"),
            include_str!("admin_about.rs"),
            include_str!("digest_page.rs"),
            include_str!("heatmap.rs"),
            include_str!("users_page.rs"),
            include_str!("features.rs"),
            include_str!("explore.rs"),
            include_str!("feature_page.rs"),
            include_str!("people/mod.rs"),
            include_str!("people/churn.rs"),
            include_str!("people/usage.rs"),
            include_str!("tables.rs"),
            include_str!("live.rs"),
            include_str!("live_screens.rs"),
            include_str!("detail.rs"),
            include_str!("releases.rs"),
            include_str!("project_settings/mod.rs"),
            include_str!("project_settings/alerts.rs"),
            include_str!("project_settings/data.rs"),
            include_str!("project_settings/general.rs"),
            include_str!("project_settings/install.rs"),
            include_str!("project_settings/sharing.rs"),
            include_str!("profile.rs"),
            include_str!("environments.rs"),
            include_str!("delivery.rs"),
        ];
        let mut seen = 0;
        for src in sources {
            // (kpi_to(&detail_url(.., "/path", f), "Label", "Question", k, curve)): the board (#543, #616)
            for call in src.split("(kpi_to(").skip(1) {
                let label = call
                    .split('"')
                    .skip(1)
                    .step_by(2)
                    .find(|l| !l.starts_with('/'))
                    .unwrap();
                seen += 1;
                assert!(
                    super::definition(label).is_some(),
                    "tile {label:?} has no glossary entry"
                );
            }
            // detail::kpi("Label", value, foot): the detail pages (#545)
            for call in src.split("detail::kpi(").skip(1) {
                let label = call.split('"').nth(1).unwrap();
                seen += 1;
                assert!(
                    super::definition(label).is_some(),
                    "tile {label:?} has no glossary entry"
                );
            }
            // kpi_tile(href, "Label", …) and plain_tile("Label", …): Home's
            // blocks and the People pages (#1317). A label that is not a
            // literal on the line of the call is checked where it is written.
            for name in ["(kpi_tile(", "(plain_tile("] {
                for call in src.split(name).skip(1) {
                    let line = call.lines().next().unwrap_or_default();
                    let label = line
                        .split('"')
                        .skip(1)
                        .step_by(2)
                        .find(|l| !l.starts_with(['/', '#']));
                    // `Top {}`: its name is known only when the page is drawn.
                    let Some(label) = label.filter(|l| !l.starts_with("Top {")) else {
                        continue;
                    };
                    seen += 1;
                    assert!(
                        super::definition(label).is_some(),
                        "tile {label:?} has no glossary entry"
                    );
                }
            }
            // A word boundary before `tile(`: `digest_tile(` and the like
            // are other helpers, not the board's tile.
            let calls = src.match_indices("tile(").filter(|(i, _)| {
                !src[..*i]
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
            });
            for call in calls.map(|(i, _)| &src[i + "tile(".len()..]) {
                // tile("accent", "glyph", "Label" | &format!("Label (…)", …)
                let args: Vec<&str> = call.splitn(4, ',').collect();
                if args.len() < 3 {
                    continue;
                }
                let raw = args[2].trim();
                let Some(start) = raw.find('"') else { continue };
                let label = raw[start + 1..].split('"').next().unwrap();
                seen += 1;
                assert!(
                    super::definition(label).is_some(),
                    "tile {label:?} has no glossary entry"
                );
            }
        }
        assert!(seen >= 14, "found {seen} tiles");
    }

    /// No literal numeric header is left without a definition, and every
    /// `th_num("…")` / `th_def("…")` label has one.
    #[test]
    fn every_metric_column_has_a_definition() {
        let sources = [
            include_str!("board/mod.rs"),
            include_str!("board/findings.rs"),
            include_str!("board/tiles.rs"),
            include_str!("board/charts.rs"),
            include_str!("vitals.rs"),
            include_str!("events.rs"),
            include_str!("uptime_page.rs"),
            include_str!("flow.rs"),
            include_str!("admin_ai.rs"),
            include_str!("admin_storage.rs"),
            include_str!("admin_tokens.rs"),
            include_str!("tickets_page.rs"),
            include_str!("manage.rs"),
            include_str!("flags_page.rs"),
            include_str!("pages_page.rs"),
            include_str!("replays_page.rs"),
            include_str!("surveys_page.rs"),
            include_str!("goals.rs"),
            include_str!("admin_audit.rs"),
            include_str!("forms_page.rs"),
            include_str!("timeline_page.rs"),
            include_str!("team.rs"),
            include_str!("admin_about.rs"),
            include_str!("digest_page.rs"),
            include_str!("heatmap.rs"),
            include_str!("users_page.rs"),
            include_str!("features.rs"),
            include_str!("explore.rs"),
            include_str!("feature_page.rs"),
            include_str!("people/mod.rs"),
            include_str!("people/churn.rs"),
            include_str!("tables.rs"),
            include_str!("live.rs"),
            include_str!("live_screens.rs"),
            include_str!("detail.rs"),
            include_str!("releases.rs"),
            include_str!("project_settings/mod.rs"),
            include_str!("project_settings/alerts.rs"),
            include_str!("project_settings/data.rs"),
            include_str!("project_settings/general.rs"),
            include_str!("project_settings/install.rs"),
            include_str!("project_settings/sharing.rs"),
            include_str!("profile.rs"),
            include_str!("slo.rs"),
            include_str!("environments.rs"),
            include_str!("next_actions.rs"),
        ];
        let mut seen = 0;
        for src in sources {
            for rest in src.split("th.num { \"").skip(1) {
                let label = rest.split('"').next().unwrap();
                assert!(
                    super::NOT_METRIC.contains(&label),
                    "numeric header {label:?}: use th_num, or list it in NOT_METRIC"
                );
            }
            assert!(
                !src.contains("th.num title="),
                "a title= header: use th_num"
            );
            // The v2 tables (#544): `Col::Num("…")` renders through th_num.
            for rest in src.split("Col::Num(\"").skip(1) {
                let label = rest.split('"').next().unwrap();
                seen += 1;
                assert!(
                    super::column(label).is_some() || super::NOT_METRIC.contains(&label),
                    "table header {label:?}: add a definition, or list it in NOT_METRIC"
                );
            }
            for f in ["th_num(\"", "th_def(\""] {
                for rest in src.split(f).skip(1) {
                    let label = rest.split('"').next().unwrap();
                    seen += 1;
                    assert!(
                        super::column(label).is_some(),
                        "header {label:?} has no definition"
                    );
                }
            }
        }
        assert!(seen >= 70, "found {seen} metric headers");
    }

    #[test]
    fn column_tooltips_have_distinct_ids() {
        let a = super::th_num("Users").into_string();
        let b = super::th_num("Users").into_string();
        assert!(a.contains("popovertarget=\"col-") && a.contains("popover=\"auto\""));
        assert_ne!(a, b, "a repeated header gets its own id");
        assert!(
            super::th_def("vs baseline")
                .into_string()
                .contains("95% interval")
        );
    }

    /// A vital's ⓘ reads the engine's table: its meaning and thresholds.
    #[test]
    fn vital_info_shows_the_table_entry() {
        let g = openlens_engine::vitals_guide("INP").unwrap();
        let html = super::vital_info("INP").into_string();
        assert!(html.contains(g.title) && html.contains("200 ms") && html.contains("500 ms"));
        assert!(html.contains("id=\"def-vital-inp\""));
        assert!(super::vital_info("XYZ").into_string().is_empty());
    }

    #[test]
    fn the_info_mark_is_a_button_that_opens_its_definition() {
        let html = super::info("Stickiness").into_string();
        assert!(html.contains("<button class=\"kpi-info\" type=\"button\""));
        assert!(html.contains("popovertarget=\"def-stickiness\""));
        assert!(!html.contains("tabindex") && !html.contains("<span class=\"kpi-info\""));
        assert!(html.contains("id=\"def-stickiness\""));
        assert!(
            super::info("Revenue (EUR)")
                .into_string()
                .contains("purchase")
        );
        assert!(super::info("Nothing").into_string().is_empty());
    }
}
