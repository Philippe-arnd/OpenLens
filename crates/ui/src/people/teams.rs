//! Teams that grow (#1103), on the Accounts page: per account, its
//! invitations, its seats and how far its members got. Nothing when the app
//! sends no invitation and no seats. Numbers only (D-200).

use crate::*;
use openlens_engine::accounts::Accounts;
use openlens_engine::teams::Team;

/// What the line of an account says of its team, label by label: only what
/// is known.
pub(super) fn facts(t: &Team) -> Vec<(&'static str, Markup)> {
    let mut out = Vec::new();
    if let Some(i) = &t.invitations {
        out.push((
            "Invitations",
            html! { (compact(i.sent)) " sent, " (compact(i.accepted)) " accepted" },
        ));
    }
    if let Some(s) = &t.seats {
        out.push((
            "Seats",
            html! { (compact(s.used)) " used by its known users, " (compact(s.paid)) " paid" },
        ));
    }
    if let Some(n) = t.reached_success {
        out.push((
            "Success",
            html! {
                (compact(n)) " reached a success event"
                @if let Some(s) = t.reached_success_share { " (" (pct(s)) ")" }
            },
        ));
    }
    if let Some(d) = t.days_to_three_members {
        out.push((
            "Days to 3 members",
            html! { (format!("{d:.1}")) ", from its first member's signup to its third's" },
        ));
    }
    out
}

/// The invitations of every account together, the small ones too; nothing
/// when the app sends none.
pub(super) fn invitations(x: &Accounts) -> Markup {
    html! {
        @if let Some(i) = &x.invitations {
            p.muted.small {
                "Invitations, all accounts together: " (compact(i.sent)) " sent, " (compact(i.accepted)) " accepted"
                @if let Some(n) = i.accepted_of_sent { ", " (compact(n)) " of those sent" }
                "."
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openlens_engine::teams::Invitations;

    #[test]
    fn invitations_show_and_an_app_without_them_sees_no_word_of_them() {
        assert!(invitations(&Accounts::default()).into_string().is_empty());
        let x = Accounts {
            invitations: Some(Invitations {
                sent: 7,
                accepted: 4,
                accepted_of_sent: None,
            }),
            ..Accounts::default()
        };
        let html = invitations(&x).into_string();
        assert!(html.contains("7 sent, 4 accepted"), "{html}");
        assert!(!html.contains("of those sent"), "{html}");
    }
}
