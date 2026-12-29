//! Accounts on People › Audience (#719, D-216): each account's numbers,
//! sorted by the column the reader picks, and the small accounts counted
//! together. No state: nothing here says an account is at risk. Nothing
//! when the app sends no `account`. For an internal tool an account is a
//! team; the label stays "Accounts".

use crate::*;
use openlens_engine::accounts::{Accounts, Sort};
use openlens_engine::mood_score::{GroupMood, show};

/// How an account's people feel (#1120): the score with its range and the
/// answers behind it. Under 3 people who answered there is no figure at
/// all.
fn felt(m: Option<&GroupMood>) -> Markup {
    html! {
        @match m.and_then(|m| Some((m.net?, m.answers))) {
            Some((n, answers)) => {
                (show(n.score)) " " span.muted.small { (show(n.low)) " to " (show(n.high)) ", " (answers) " answers" }
            }
            None => span.muted { "—" },
        }
    }
}

/// A column header that sorts the list by `by` (its name in `Sort`), or
/// says it is the one in use.
fn sorter(pid: &str, f: &Filters, x: &Accounts, by: &str, label: &str, num: bool) -> Markup {
    let on = Sort::parse(by) == Some(x.sort);
    let order = if matches!(by, "users" | "churned") {
        "descending"
    } else {
        "ascending"
    };
    let href = format!(
        "{}#acc-h",
        detail_url(pid, &format!("/audience?accounts_sort={by}"), f)
    );
    html! {
        th.num[num] scope="col" aria-sort=[on.then_some(order)] {
            @if on || shared() { (label) } @else { a href=(href) { (label) } }
        }
    }
}

/// The section, or nothing when there is no account.
pub(super) fn section(pid: &str, f: &Filters, x: &Accounts) -> Markup {
    if x.accounts.is_empty() && x.small.accounts == 0 {
        return html! {};
    }
    // The column only once an account's people answered (#1120).
    let asked = x.accounts.iter().any(|a| a.mood.is_some());
    let points = |c: f64| {
        let p = (c * 100.0).round() as i64;
        match p {
            0 => "=".to_owned(),
            p if p > 0 => format!("+{p} pts"),
            p => format!("−{} pts", -p),
        }
    };
    // The column only when the app records subscriptions (#1102).
    let paid = x.accounts.iter().any(|a| !a.recurring.is_empty());
    html! {
        section.card.pad.stack aria-labelledby="acc-h" {
            div.section-head {
                h2 id="acc-h" { "Accounts" }
                span.muted.small {
                    (x.active) " of " (x.listed) " active"
                    @if x.matched > x.accounts.len() { " · the first " (x.accounts.len()) " shown" }
                }
            }
            @if !x.accounts.is_empty() {
                div.scroll { table.plain {
                    thead { tr {
                        (sorter(pid, f, x, "name", "Account", false))
                        (sorter(pid, f, x, "users", "Users", true))
                        (sorter(pid, f, x, "active", "Active, 30 days", true))
                        (sorter(pid, f, x, "change", "Against 30 days before", true))
                        (th_num("Back the next week"))
                        (sorter(pid, f, x, "churned", "Users lost", true))
                        (sorter(pid, f, x, "last_active", "Last activity", false))
                        th scope="col" { "Plan" }
                        @if paid { (th_num("A month now")) }
                        @if asked { (th_num("How people feel")) }
                    } }
                    tbody { @for a in &x.accounts {
                        tr {
                            th scope="row" { (a.account) }
                            td.num { (compact(a.users)) }
                            td.num { (compact(a.active)) " " span.muted.small { (ranged(a.active_share, a.active_share_range)) } }
                            td.num { (points(a.change)) " " span.muted.small { "from " (ranged(a.previous_share, a.previous_share_range)) } }
                            td.num { @match a.retention { Some(r) => { (ranged(r, a.retention_range)) }, None => span.muted { "—" } } }
                            td.num { (compact(a.churned)) " " span.muted.small { (ranged(a.churned_share, a.churned_share_range)) } }
                            td.when { @match (&a.last_active, a.idle_days) {
                                (Some(_), Some(0)) => { "today" },
                                (Some(d), Some(n)) => { (d) " " span.muted.small { (n) @if n == 1 { " day ago" } @else { " days ago" } } },
                                _ => span.muted { "over 60 days ago" },
                            } }
                            td { (a.plan.as_deref().unwrap_or("—")) }
                            @if paid { td.num {
                                @if a.recurring.is_empty() { span.muted { "—" } }
                                @for (i, l) in a.recurring.iter().enumerate() { @if i > 0 { " + " } (super::money(l.now, &l.currency)) }
                            } }
                            @if asked { td.num { (felt(a.mood.as_ref())) } }
                        }
                    } }
                } }
            }
            @if x.small.accounts > 0 {
                p.muted.small {
                    (compact(x.small.accounts)) " small account" @if x.small.accounts != 1 { "s" }
                    " (fewer than 3 known users) counted together: " (compact(x.small.users)) " users, "
                    (compact(x.small.active)) " active in the last 30 days."
                }
            }
            @if x.truncated { p.muted.small {
                "Only part of the accounts could be read."
                @if x.unread > 0 { " Not shown, as what their people did is not known: " (x.unread) "." }
            } }
            @if x.mood_unread { p.muted.small { "How people feel could not be read for every account." } }
            p.muted.small { "Last " (x.days) " days in " (x.environment) ". Active: the share of an account's known users who used the app; the change is in points of that share. Users lost: active in the 30 days before and not since. Each share has its 95% range on hover, and accounts are ordered by what their size supports." }
            @if asked { p.muted.small { "How people feel: the mood check's net score with its range, shown once at least 3 different people in the account answered." } }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openlens_engine::accounts::AccountHealth;
    use openlens_engine::mood_score::Answers;

    fn account(name: &str, mood: Option<GroupMood>) -> AccountHealth {
        AccountHealth {
            account: name.into(),
            users: 5,
            active: 3,
            active_share: 0.6,
            active_share_range: None,
            previous_share: 0.8,
            change: -0.2,
            previous_share_range: None,
            retention: None,
            retention_range: None,
            churned: 0,
            churned_share: 0.0,
            churned_share_range: None,
            plan: None,
            last_active: Some("2026-12-01".into()),
            idle_days: Some(9),
            mood,
            team: None,
            recurring: Vec::new(),
        }
    }

    /// #1097: a share says how sure it is, on hover.
    #[test]
    fn an_accounts_share_carries_its_range() {
        let mut a = account("acme", None);
        a.active_share_range = openlens_engine::ranges::Range::of(a.active, a.users);
        let x = Accounts {
            accounts: vec![a.clone()],
            listed: 1,
            active: 1,
            ..Accounts::default()
        };
        let html = section("p1", &Filters::default(), &x).into_string();
        let words = range_words(a.active_share_range.unwrap());
        assert!(
            html.contains(&format!("title=\"95% range: {words}\"")),
            "{html}"
        );
    }

    #[test]
    fn how_people_feel_shows_only_once_three_people_in_an_account_answered() {
        // No account's people answered: no column.
        let quiet = Accounts {
            accounts: vec![account("acme", None)],
            listed: 1,
            active: 1,
            ..Accounts::default()
        };
        let html = section("p1", &Filters::default(), &quiet).into_string();
        assert!(!html.contains("How people feel"));
        // Numbers and columns to sort by, no state (#1147).
        assert!(
            html.contains("−20 pts") && html.contains("9 days ago"),
            "{html}"
        );
        assert!(html.contains("accounts_sort=change"), "{html}");
        assert!(
            !html.contains("accounts_sort=users"),
            "the one in use: {html}"
        );
        for word in ["at risk", "inactive", "healthy", "tone-"] {
            assert!(!html.contains(word), "{word}: {html}");
        }
        let answers = |levels| Answers { levels, shown: 0 };
        let x = Accounts {
            accounts: vec![
                account("acme", GroupMood::of(&answers([2, 3, 7]), 4)),
                account("duo", GroupMood::of(&answers([3, 0, 0]), 3)),
                account("solo", GroupMood::of(&answers([0, 0, 2]), 2)),
            ],
            listed: 3,
            active: 3,
            ..Accounts::default()
        };
        let html = section("p1", &Filters::default(), &x).into_string();
        assert!(html.contains("How people feel"), "{html}");
        assert!(html.contains("+42"), "{html}");
        assert!(
            html.contains("−100") && html.contains("3 answers"),
            "{html}"
        );
        // Two people answered in `solo`: no figure of theirs.
        let solo = &html[html.find("solo").unwrap()..];
        assert!(!solo.contains("2 answers"), "{html}");
    }
}
