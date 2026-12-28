//! Accounts on People › Audience (#719): each account's health, at risk
//! first, and the small accounts counted together. Nothing when the app
//! sends no `account`. For an internal tool an account is a team; the
//! label stays "Accounts".

use crate::*;
use openlens_engine::accounts::{AccountState, Accounts};
use openlens_engine::mood_score::{GroupMood, show};

/// The tone of a state's tag.
fn tone(s: AccountState) -> &'static str {
    match s {
        AccountState::AtRisk => "bad",
        AccountState::Inactive => "warn",
        AccountState::Healthy => "good",
    }
}

/// How an account's people feel (#1120): the score with its range, or
/// how many answers it has. Under 3 people who answered there is no
/// figure at all.
fn felt(m: Option<&GroupMood>) -> Markup {
    html! {
        @match m {
            Some(GroupMood { net: Some(n), .. }) => {
                (show(n.score)) " " span.muted.small { (show(n.low)) " to " (show(n.high)) }
            }
            Some(m) => span.muted.small { (m.answers) " of " (m.needed) " answers" },
            None => span.muted { "—" },
        }
    }
}

/// The section, or nothing when there is no account.
pub(super) fn section(x: &Accounts) -> Markup {
    if x.accounts.is_empty() && x.small.accounts == 0 {
        return html! {};
    }
    let listed = x.at_risk + x.inactive + x.healthy;
    // The column only once an account's people answered (#1120).
    let asked = x.accounts.iter().any(|a| a.mood.is_some());
    html! {
        section.card.pad.stack aria-labelledby="acc-h" {
            div.section-head {
                h2 id="acc-h" { "Accounts" }
                span.muted.small { (listed) " listed · " (x.at_risk) " at risk · " (x.inactive) " inactive" }
            }
            @if !x.accounts.is_empty() {
                div.scroll { table.plain {
                    thead { tr {
                        th scope="col" { "Account" } th scope="col" { "State" }
                        (th_num("Users")) (th_num("Active, 30 days")) (th_num("30 days before"))
                        (th_num("Back the next week")) (th_num("Churned")) th scope="col" { "Plan" }
                        @if asked { (th_num("How people feel")) }
                    } }
                    tbody { @for a in &x.accounts {
                        tr {
                            th scope="row" { (a.account) }
                            td { span class={ "tag tone-" (tone(a.state)) } { (a.state.label()) } }
                            td.num { (compact(a.users)) }
                            td.num { (compact(a.active)) " " span.muted.small { (ranged(a.active_share, a.active_share_range)) } }
                            td.num.muted { (ranged(a.previous_share, a.previous_share_range)) }
                            td.num { @match a.retention { Some(r) => { (ranged(r, a.retention_range)) }, None => span.muted { "—" } } }
                            td.num { (compact(a.churned)) " " span.muted.small { (ranged(a.churned_share, a.churned_share_range)) } }
                            td { (a.plan.as_deref().unwrap_or("—")) }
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
            @if x.truncated { p.muted.small { "Only part of the accounts could be read." } }
            p.muted.small { "Last " (x.days) " days in " (x.environment) ". At risk: the share of active users fell by a third or more against the 30 days before, or a quarter of the users churned. Inactive: no active user for 14 days. Each share has its 95% range on hover, and accounts are ordered by what their size supports." }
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
            previous_share: 0.6,
            previous_share_range: None,
            retention: None,
            retention_range: None,
            churned: 0,
            churned_share: 0.0,
            churned_share_range: None,
            plan: None,
            last_active: None,
            state: AccountState::Healthy,
            mood,
            team: None,
        }
    }

    /// #1097: a share says how sure it is, on hover.
    #[test]
    fn an_accounts_share_carries_its_range() {
        let mut a = account("acme", None);
        a.active_share_range = openlens_engine::ranges::Range::of(a.active, a.users);
        let x = Accounts {
            accounts: vec![a.clone()],
            healthy: 1,
            ..Accounts::default()
        };
        let html = section(&x).into_string();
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
            healthy: 1,
            ..Accounts::default()
        };
        assert!(!section(&quiet).into_string().contains("How people feel"));
        let answers = |levels| Answers { levels, shown: 0 };
        let x = Accounts {
            accounts: vec![
                account("acme", GroupMood::of(&answers([2, 3, 7]), 4)),
                account("duo", GroupMood::of(&answers([1, 1, 1]), 3)),
                account("solo", GroupMood::of(&answers([0, 0, 2]), 2)),
            ],
            healthy: 3,
            ..Accounts::default()
        };
        let html = section(&x).into_string();
        assert!(html.contains("How people feel"), "{html}");
        assert!(html.contains("+42"), "{html}");
        assert!(html.contains("3 of 10 answers"), "{html}");
        // Two people answered in `solo`: no figure of theirs.
        let solo = &html[html.find("solo").unwrap()..];
        assert!(!solo.contains("2 of 10"), "{html}");
    }
}
