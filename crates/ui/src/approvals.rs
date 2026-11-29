//! Approval requests on *Setup progress* (#804, D-130): what the coding
//! agent prepared and waits for a person to approve, at the top of the
//! page. Each request shows the sentence the server wrote, the agent's
//! reason as quoted plain text, and two plain forms, Approve and
//! Decline. No script; one click each.

use openlens_engine::commands::approvals::Request;

use crate::*;

/// Days until `expires_at` (Unix seconds), at least 0.
fn days_left(expires_at: i64, now: i64) -> i64 {
    ((expires_at - now).max(0) + 86_399) / 86_400
}

/// The requests of project `id`, oldest first, for an instance admin (an
/// admin of every project), the only person who sees and decides them.
#[must_use]
pub fn approvals_card(id: &str, list: &[Request]) -> Markup {
    let now = chrono::Utc::now().timestamp();
    let base = format!("/p/{}/setup/approvals", url_enc(id));
    html! {
        section.card.wide aria-labelledby="approvals-h" {
            h2 #approvals-h { (icon("task")) "Waiting for your approval" }
            p.small { "Your coding agent prepared these changes. Nothing happens until you approve one; it is checked again when you do." }
            @for r in list {
                div id={ "approval-" (r.id) } {
                    p { b { (r.description) } }
                    @if !r.why.is_empty() {
                        p.small { "Your agent's reason, in its own words: " q { (r.why) } }
                    }
                    p.small.muted {
                        "Requested by " (r.requested_by) " · gone in " (days_left(r.expires_at, now)) " day(s) if nobody decides"
                    }
                    div.actions {
                        form.inline method="post" action={ (base) "/" (url_enc(&r.id)) "/approve" } {
                            button.btn.primary type="submit" { "Approve" }
                        }
                        form.inline method="post" action={ (base) "/" (url_enc(&r.id)) "/decline" } {
                            button.btn type="submit" { "Decline" }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(why: &str) -> Request {
        Request {
            id: "ab12".into(),
            command: "status_page.set".into(),
            target: String::new(),
            input: serde_json::json!({"enabled": true}),
            description: "Turn on the public status page.".into(),
            why: why.into(),
            requested_by: "api token \"agent\" (tok_1)".into(),
            requested_at: 0,
            expires_at: i64::MAX / 2,
        }
    }

    #[test]
    fn the_reason_is_escaped_and_both_forms_are_there() {
        let r = request("<script>alert(1)</script>");
        let html = approvals_card("shop", &[r]).into_string();
        assert!(!html.contains("<script>") && html.contains("&lt;script&gt;"));
        assert!(html.contains("action=\"/p/shop/setup/approvals/ab12/approve\""));
        assert!(html.contains("action=\"/p/shop/setup/approvals/ab12/decline\""));
    }
}
