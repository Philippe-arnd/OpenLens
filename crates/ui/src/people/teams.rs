//! Teams that grow on People › Audience (#1103): per account, its
//! invitations, its seats and how far its members got, under the
//! accounts' health. Nothing when the app sends no invitation and no
//! seats. Numbers only (D-200).

use crate::*;
use openlens_engine::accounts::Accounts;

/// A count, or a dash when there is none to give.
fn count(n: Option<i64>) -> Markup {
    html! { @match n { Some(n) => { (compact(n)) }, None => span.muted { "—" } } }
}

/// The section, or nothing when the app says nothing about teams.
pub(super) fn section(x: &Accounts) -> Markup {
    let teams: Vec<_> = x
        .accounts
        .iter()
        .filter_map(|a| Some((a, a.team.as_ref()?)))
        .collect();
    if teams.is_empty() && x.invitations.is_none() {
        return html! {};
    }
    html! {
        section.card.pad.stack aria-labelledby="teams-h" {
            div.section-head {
                h2 id="teams-h" { "Teams that grow" }
                @if let Some(i) = &x.invitations {
                    span.muted.small {
                        (compact(i.sent)) " invitations sent · " (compact(i.accepted)) " accepted"
                        @if let Some(n) = i.accepted_of_sent { " · " (compact(n)) " of those sent" }
                    }
                }
            }
            @if !teams.is_empty() {
                div.scroll { table.plain {
                    thead { tr {
                        th scope="col" { "Account" }
                        (th_num("Invitations sent")) (th_num("Accepted")) (th_num("Seats used"))
                        (th_num("Seats paid")) (th_num("Reached a success event")) (th_num("Days to 3 members"))
                    } }
                    tbody { @for (a, t) in &teams {
                        tr {
                            th scope="row" { (a.account) }
                            td.num { (count(t.invitations.map(|i| i.sent))) }
                            td.num { (count(t.invitations.map(|i| i.accepted))) }
                            td.num { (count(t.seats.map(|s| s.used))) }
                            td.num { (count(t.seats.map(|s| s.paid))) }
                            td.num {
                                (count(t.reached_success))
                                @if let Some(s) = t.reached_success_share { " " span.muted.small { (pct(s)) } }
                            }
                            td.num { @match t.days_to_three_members { Some(d) => { (format!("{d:.1}")) }, None => span.muted { "—" } } }
                        }
                    } }
                } }
            }
            p.muted.small { "Last " (x.days) " days in " (x.environment) ". Seats used: the account's known users. Days to 3 members: from its first member's signup to its third's. Accounts with fewer than 3 known users are not named; their invitations are in the total." }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openlens_engine::teams::Invitations;

    #[test]
    fn invitations_show_and_an_app_without_them_sees_no_section() {
        assert!(section(&Accounts::default()).into_string().is_empty());
        let x = Accounts {
            invitations: Some(Invitations {
                sent: 7,
                accepted: 4,
                accepted_of_sent: None,
            }),
            ..Accounts::default()
        };
        let html = section(&x).into_string();
        assert!(html.contains("7 invitations sent"), "{html}");
        assert!(!html.contains("of those sent"), "{html}");
    }
}
