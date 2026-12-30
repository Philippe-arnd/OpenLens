//! People › Audience › Accounts (#1348, D-216): one line per account, with
//! its numbers and its team when open, sorted by the column the reader
//! picks, and the small accounts counted together. No state: nothing here
//! says an account is at risk.

use openlens_engine::accounts::{AccountHealth, Accounts, Keep, MIN_USERS, Sort};
use openlens_engine::mood_score::{GroupMood, show};
use openlens_engine::ranges::Range;
use openlens_engine::use_shape::Shape;

use super::{moves, teams};
use crate::rows::{Choice, ListLine, line_title, list_line, pills, show_more};
use crate::*;

/// What the Accounts page shows.
#[derive(Debug, Clone, Copy)]
pub struct AccountsView<'a> {
    /// `accounts.list`; none when it could not be read.
    pub list: Option<&'a Accounts>,
    /// The growth of the accounts, when the app sends some.
    pub growth: Option<&'a Shape>,
    /// The growth could not be read.
    pub growth_unread: bool,
    /// The limits the reader set.
    pub keep: Keep,
    /// More than the first page of accounts was asked for.
    pub all: bool,
    /// The account to show open: the one a link leads to.
    pub open: Option<&'a str>,
}

/// The place in the page of the account that a link leads to.
const OPEN: &str = "acc-open";

/// The page with `account` open, filters kept.
pub(super) fn link(pid: &str, f: &Filters, account: &str) -> String {
    let page = [("account", account), ("all", "1")];
    let href = crate::explore::filtered_href(pid, "/accounts", f, &page);
    format!("{href}#{OPEN}")
}

/// The columns a list can be sorted by, with their name in the address.
const SORTS: [(&str, &str); 6] = [
    ("users", "Users"),
    ("active", "Active"),
    ("change", "Change"),
    ("churned", "Users lost"),
    ("last_active", "Last activity"),
    ("name", "Name"),
];

/// The page's own query: its order, its limits, and whether it is long.
fn own(sort: Sort, keep: &Keep, all: bool) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    if sort != Sort::default()
        && let Some((name, _)) = SORTS.iter().find(|(n, _)| Sort::parse(n) == Some(sort))
    {
        out.push(("sort", (*name).to_owned()));
    }
    if let Some(d) = keep.idle_days {
        out.push(("idle_days", d.to_string()));
    }
    if let Some(d) = keep.min_drop {
        out.push(("min_drop", d.to_string()));
    }
    if all {
        out.push(("all", "1".to_owned()));
    }
    out
}

/// The page at these choices, filters kept.
fn href(pid: &str, f: &Filters, page: &[(&'static str, String)]) -> String {
    let page: Vec<(&str, &str)> = page.iter().map(|(k, v)| (*k, v.as_str())).collect();
    crate::explore::filtered_href(pid, "/accounts", f, &page)
}

/// The Accounts page.
pub fn accounts(p: &ProjectInfo<'_>, b: &Board, f: &Filters, v: &AccountsView<'_>) -> Markup {
    let sort = v.list.map_or_else(Sort::default, |x| x.sort);
    let page = own(sort, &v.keep, v.all);
    let query: Vec<String> = page.iter().map(|(k, v)| format!("{k}={v}")).collect();
    let action = if query.is_empty() {
        "/accounts".to_owned()
    } else {
        format!("/accounts?{}", query.join("&"))
    };
    layout_in(
        "Accounts",
        Some(p),
        context_bar(p.id, b, f, &action, false),
        html! {
            (page_head(&PageHead {
                title: "Accounts",
                about: Some(html! {
                    "An account is the company or the team that your app sends with a person. Active: the share of its known users who used the app. The change is in points of that share, against the 30 days before. A share has its 95% range beside it: with few users, it can move by chance."
                }),
                line: html! {
                    @if let Some(x) = v.list {
                        strong { (compact(count(x.active))) } " of " (compact(count(x.listed))) " accounts of " (MIN_USERS)
                        " known users or more were active in the last " (x.days) " days, in " (x.environment) "."
                    }
                    @if f.role.is_some() || f.release.is_some() || f.internal {
                        " Of the filters, only the environment changes this page."
                    }
                },
                actions: html! {},
            }))
            (growth(v))
            @match v.list {
                Some(x) if x.listed == 0 && x.small.accounts == 0 && !x.truncated => (none_sent()),
                Some(x) => (listed(p.id, f, v, x)),
                None => section.card { h2 { "Accounts" } p.muted { "Could not be read now. Reload to try again." } },
            }
        },
    )
}

/// A count of a list as a number to print.
fn count(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

/// What to do when the app sends no account.
fn none_sent() -> Markup {
    html! {
        section.card aria-labelledby="acc-none" {
            h2 id="acc-none" { "No account yet" }
            p { "Your app does not say which company or team a person belongs to. Send it when the person logs in:" }
            pre.snippet { code { "openlens.identify(user.id, { account: \"acme\" })" } }
            p.muted.small { "This page fills with the next events. An account needs " (MIN_USERS) " known users to have a line of its own." }
        }
    }
}

/// The accounts that came and left, period by period.
fn growth(v: &AccountsView<'_>) -> Markup {
    let drawn = v
        .growth
        .and_then(|s| Some((s, s.accounts.as_deref()?)))
        .filter(|(_, g)| !g.is_empty());
    html! {
        @match drawn {
            Some((s, g)) => section.card aria-labelledby="acc-moves" {
                div.title-row {
                    h2 id="acc-moves" { "Accounts that came and left" }
                    (crate::glossary::bubble("acc-moves-about", "this drawing", html! {
                        "Accounts with somebody active in each period of " (s.period_days) " days. Above the line, those who stayed, then those who are new or back. Under it, those of the period before with nobody active. Whole days in UTC, up to yesterday. The small accounts are in these numbers."
                    }))
                }
                (moves::moves(&format!("Accounts active in each period of {} days, with those that are new or back and those that left", s.period_days), g))
                @for n in &s.notes { p.muted.small { (n) } }
            },
            None if v.growth_unread => section.card { h2 { "Accounts that came and left" } p.muted { "Could not be read now. Reload to try again." } },
            None => { @if let Some(s) = v.growth { @for n in &s.notes { p.muted.small { (n) } } } }
        }
    }
}

/// The list: how it is sorted, its limits, its lines, then the small
/// accounts together.
fn listed(pid: &str, f: &Filters, v: &AccountsView<'_>, x: &Accounts) -> Markup {
    let to = |sort: Sort| href(pid, f, &own(sort, &v.keep, v.all));
    let hrefs: Vec<String> = SORTS
        .iter()
        .map(|(n, _)| to(Sort::parse(n).unwrap_or_default()))
        .collect();
    let sorts: Vec<Choice<'_>> = SORTS
        .iter()
        .zip(&hrefs)
        .map(|((name, label), href)| Choice {
            label,
            count: None,
            href,
            on: Sort::parse(name) == Some(x.sort),
        })
        .collect();
    // The labels only when the app says something of them.
    let paid = x.accounts.iter().any(|a| !a.recurring.is_empty());
    let asked = x.accounts.iter().any(|a| a.mood.is_some());
    let more = x.matched > x.accounts.len();
    html! {
        section.card aria-labelledby="acc-h" {
            h2 id="acc-h" { "Accounts" }
            div.list-tools {
                span.muted.small { "Sort by" }
                (pills("Sort by", &sorts))
            }
            (limits(pid, f, v, x.sort))
            @if x.accounts.is_empty() {
                p.muted { (if x.listed == 0 { "No account has enough known users for a line of its own." } else { "No account passes these limits." }) }
            } @else {
                div.err-heads aria-hidden="true" { span { "Account" } span.acc-n { "Active, 30 days" } span.acc-n { "Change" } span.acc-n { "Last activity" } }
                @for a in &x.accounts { (line(a, paid, asked, v.open == Some(a.account.as_str()))) }
                @if let Some(name) = v.open.filter(|n| x.accounts.iter().all(|a| a.account != *n)) {
                    p.muted.small { strong { (name) } " is not in this list." }
                }
            }
            @if more {
                @if v.all {
                    p.muted.small { "The first " (x.accounts.len()) " of " (compact(count(x.matched))) " accounts are on this page." }
                } @else {
                    (show_more(&href(pid, f, &own(x.sort, &v.keep, true)), &format!("Show more of the {} accounts", compact(count(x.matched)))))
                }
            }
            @if x.small.accounts > 0 {
                p id="acc-small" {
                    (compact(x.small.accounts)) (if x.small.accounts == 1 { " small account" } else { " small accounts together" })
                    span.muted.small {
                        ": fewer than " (MIN_USERS) " known users each, " (compact(x.small.users)) " users in all, "
                        (compact(x.small.active)) " active in the last " (x.days) " days."
                    }
                }
            }
            (teams::invitations(x))
            @if x.truncated { p.muted.small {
                "Only part of the accounts could be read."
                @if x.unread > 0 { " Not shown, as what their people did is not known: " (x.unread) "." }
            } }
            @if x.mood_unread { p.muted.small { "How people feel could not be read for every account." } }
        }
    }
}

/// The two limits a reader can set; none is set for them.
fn limits(pid: &str, f: &Filters, v: &AccountsView<'_>, sort: Sort) -> Markup {
    let kept = own(sort, &Keep::default(), v.all);
    let kept: Vec<(&str, &str)> = kept.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let on = v.keep != Keep::default();
    let value = |n: Option<String>| n.unwrap_or_default();
    html! {
        details.acc-limits open[on] {
            summary { "Show only some accounts" }
            form.form-grid method="get" action={ "/p/" (pid) "/accounts" } {
                @for (k, v) in crate::explore::kept_pairs(f, &kept) { input type="hidden" name=(k) value=(v); }
                label.field { "Without activity for, in days"
                    input type="number" name="idle_days" min="0" max="60" value=(value(v.keep.idle_days.map(|d| d.to_string())));
                }
                label.field { "Active share down by, in points"
                    input type="number" name="min_drop" min="0" max="100" step="any" value=(value(v.keep.min_drop.map(|d| d.to_string())));
                }
                div.ll-actions {
                    button.btn type="submit" { "Show" }
                    @if on { a href=(href(pid, f, &own(sort, &Keep::default(), v.all))) { "Every account" } }
                }
            }
        }
    }
}

/// A share with its 95% range in words: "60% (23% to 88%)".
fn with_range(share: f64, range: Option<Range>) -> String {
    match range {
        Some(r) => format!("{} ({})", pct(share), range_words(r)),
        None => pct(share),
    }
}

/// A change in points of a share, signed.
fn points(change: f64) -> String {
    match (change * 100.0).round() as i64 {
        0 => "No change".to_owned(),
        n if n > 0 => format!("+{n} pts"),
        n => format!("−{} pts", -n),
    }
}

/// When somebody of the account was last there.
fn last(a: &AccountHealth) -> String {
    match (&a.last_active, a.idle_days) {
        (Some(_), Some(0)) => "Today".to_owned(),
        (Some(_), Some(1)) => "Yesterday".to_owned(),
        (Some(_), Some(n)) => format!("{n} days ago"),
        _ => "Over 60 days ago".to_owned(),
    }
}

/// How an account's people feel (#1120): the score with its range and the
/// answers behind it. Under 3 people who answered there is no figure at
/// all.
fn felt(m: Option<&GroupMood>) -> Markup {
    html! {
        @match m.and_then(|m| Some((m.net?, m.answers))) {
            Some((n, answers)) => {
                (show(n.score)) " " span.muted { "(" (show(n.low)) " to " (show(n.high)) "), " (answers) " answers" }
            }
            None => span.muted { "Fewer than " (MIN_USERS) " people answered" },
        }
    }
}

/// One account. `paid` and `asked`: the app records subscriptions, and asks
/// people how they feel; `open`: a link led to it.
fn line(a: &AccountHealth, paid: bool, asked: bool, open: bool) -> Markup {
    let cells = html! {
        (line_title(&a.account, a.plan.as_deref().unwrap_or("")))
        span.acc-n { strong.num { (compact(a.active)) } " of " (compact(a.users)) " " span.muted.small { (with_range(a.active_share, a.active_share_range)) } }
        span.acc-n { (points(a.change)) " " span.muted.small { "from " (with_range(a.previous_share, a.previous_share_range)) } }
        span.acc-n { span.sr-only { "Last activity: " } (last(a)) }
    };
    let mut facts = vec![(
        "Users lost",
        html! {
            (compact(a.churned)) ", " (with_range(a.churned_share, a.churned_share_range))
            span.muted { ": active in the 30 days before and not since" }
        },
    )];
    if let Some(r) = a.retention {
        facts.push((
            "Back the next week",
            html! { (with_range(r, a.retention_range)) },
        ));
    }
    if let Some(d) = &a.last_active {
        facts.push(("Last activity", html! { (crate::tables::day_label(d)) }));
    }
    if let Some(plan) = &a.plan {
        facts.push(("Plan", html! { (plan) }));
    }
    if paid {
        facts.push((
            "Revenue a month",
            html! {
                @if a.recurring.is_empty() { span.muted { "No subscription" } }
                @for (i, l) in a.recurring.iter().enumerate() { @if i > 0 { " + " } (super::money(l.now, &l.currency)) }
            },
        ));
    }
    if asked {
        facts.push(("How people feel", felt(a.mood.as_ref())));
    }
    if let Some(t) = &a.team {
        facts.extend(teams::facts(t));
    }
    list_line(&ListLine {
        id: open.then_some(OPEN),
        cells,
        facts,
        actions: html! {},
        open,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use openlens_engine::accounts::SmallAccounts;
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

    fn page(x: &Accounts, keep: Keep) -> String {
        let p = ProjectInfo {
            id: "p1",
            name: "P",
            key: "k",
        };
        let view = AccountsView {
            list: Some(x),
            growth: None,
            growth_unread: false,
            keep,
            all: false,
            open: None,
        };
        accounts(&p, &Board::default(), &Filters::default(), &view).into_string()
    }

    fn of(accounts: Vec<AccountHealth>) -> Accounts {
        Accounts {
            listed: accounts.len(),
            active: accounts.len(),
            matched: accounts.len(),
            accounts,
            ..Accounts::default()
        }
    }

    /// #1097: a share says how sure it is.
    #[test]
    fn an_accounts_share_carries_its_range() {
        let mut a = account("acme", None);
        a.active_share_range = Range::of(a.active, a.users);
        let words = range_words(a.active_share_range.unwrap());
        let html = page(&of(vec![a]), Keep::default());
        assert!(html.contains(&format!("60% ({words})")), "{html}");
    }

    #[test]
    fn the_sorts_are_links_and_no_line_judges_an_account() {
        let html = page(&of(vec![account("acme", None)]), Keep::default());
        assert!(
            html.contains("−20 pts") && html.contains("9 days ago"),
            "{html}"
        );
        for sort in ["active", "change", "churned", "last_active", "name"] {
            assert!(html.contains(&format!("sort={sort}")), "{sort}: {html}");
        }
        assert!(!html.contains("sort=users"), "the usual one: {html}");
        // What the app does not send has no label, and no limit is set.
        for word in [
            "at risk",
            "inactive",
            "healthy",
            "How people feel",
            "Revenue a month",
            "Invitations",
            "Seats",
            "small account",
        ] {
            assert!(!html.contains(word), "{word}: {html}");
        }
        assert!(
            html.contains("name=\"idle_days\"")
                && !html.contains("details class=\"acc-limits\" open")
        );
        // A limit stays when the order changes.
        let keep = Keep {
            idle_days: Some(14),
            min_drop: None,
        };
        let mut x = of(vec![account("acme", None)]);
        x.accounts.clear();
        let html = page(&x, keep);
        assert!(html.contains("No account passes these limits"), "{html}");
        assert!(html.contains("idle_days=14&amp;"), "{html}");
    }

    /// The engine never names an account under 3 known users: they are one
    /// line together.
    #[test]
    fn small_accounts_are_one_line_and_three_users_are_an_account() {
        let mut three = account("trio", None);
        three.users = 3;
        let mut x = of(vec![three]);
        x.small = SmallAccounts {
            accounts: 4,
            users: 8,
            active: 5,
        };
        let html = page(&x, Keep::default());
        assert!(
            html.contains("trio") && html.contains("4 small accounts together"),
            "{html}"
        );
        // Only small ones: the page has their line, and no way to send one.
        x.accounts.clear();
        x.listed = 0;
        let html = page(&x, Keep::default());
        assert!(
            html.contains("4 small accounts together") && !html.contains("identify("),
            "{html}"
        );
        assert!(page(&Accounts::default(), Keep::default()).contains("identify(user.id"));
    }

    #[test]
    fn how_people_feel_shows_only_once_three_people_in_an_account_answered() {
        let answers = |levels| Answers { levels, shown: 0 };
        let x = of(vec![
            account("acme", GroupMood::of(&answers([2, 3, 7]), 4)),
            account("duo", GroupMood::of(&answers([3, 0, 0]), 3)),
            account("solo", GroupMood::of(&answers([0, 0, 2]), 2)),
        ]);
        let html = page(&x, Keep::default());
        assert!(
            html.contains("How people feel") && html.contains("+42"),
            "{html}"
        );
        assert!(
            html.contains("−100") && html.contains("3 answers"),
            "{html}"
        );
        // Two people answered in `solo`: no figure of theirs.
        let solo = &html[html.find("solo").unwrap()..];
        assert!(!solo.contains("2 answers"), "{html}");
    }
}
