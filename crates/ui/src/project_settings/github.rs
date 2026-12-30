//! The row *GitHub* of the *Install* tab (#1336): the repository whose
//! issues and releases OpenLens reads. The form was on the Tickets page,
//! which is gone.

use super::*;
use crate::components::{ActionDialog, dialog_box};
use crate::rows::{SettingRow, setting_rows};

/// The GitHub connection of a project.
#[derive(Debug, Clone, Copy)]
pub struct Github<'a> {
    /// `owner/name`; empty when none is set.
    pub repo: &'a str,
    /// A token is stored, for every project. Never the token itself.
    pub token: bool,
    /// The reader is an instance admin, who may change it (D-254).
    pub admin: bool,
}

/// The dialog's element id.
const DIALOG: &str = "github";

/// What the connection is now, in words. Its repository and its token are
/// for the instance admins.
fn value(g: &Github<'_>) -> Markup {
    let on = !g.repo.is_empty() && g.token;
    html! {
        (if on { "Connected" } else { "Not connected" })
        @if g.admin {
            @if !g.repo.is_empty() { " · " code { (g.repo) } }
            @if !on && g.token { ". A token is stored: choose the repository." }
            @if !on && !g.token && !g.repo.is_empty() { ". No token is stored." }
        }
    }
}

/// The row, with *Change* and *Disconnect* for an instance admin.
pub(super) fn github(p: &ProjectInfo<'_>, g: &Github<'_>) -> Markup {
    let action = format!("/p/{}/tickets/target", p.id);
    let note = if g.admin {
        "OpenLens opens no issue. It reads the recorded issues on this repository to know when they close, and comments the finding on them. Without it, your agent records the day an issue closed."
    } else {
        "An instance admin connects the app's repository."
    };
    let buttons = html! {
        @if g.admin {
            button.btn.ghost.sm type="button" popovertarget=(DIALOG) { (if g.repo.is_empty() { "Connect" } else { "Change" }) span.sr-only { " GitHub" } }
            @if !g.repo.is_empty() {
                form method="post" action=(action) {
                    input type="hidden" name="repo" value="";
                    button.btn.ghost.sm type="submit" { "Disconnect" span.sr-only { " GitHub" } }
                }
            }
        }
    };
    html! {
        section.card.wide {
            (setting_rows(&[SettingRow { label: "GitHub", value: value(g), note, action: buttons }]))
        }
        @if g.admin {
            (dialog_box(
                &ActionDialog {
                    id: DIALOG,
                    icon: "code",
                    label: "Connect GitHub",
                    action: &action,
                    submit: "Save",
                    note: html! {},
                    open: false,
                },
                fields(g),
                html! {},
            ))
        }
    }
}

fn fields(g: &Github<'_>) -> Markup {
    let hint = if g.token {
        "stored (leave empty to keep it)"
    } else {
        "fine-grained, Issues: read and write"
    };
    html! {
        div.form-grid {
            label.field { "Repository"
                input type="text" name="repo" value=(g.repo) placeholder="owner/name" maxlength="140" required;
                small { "The app's repository, as owner/name." }
            }
            label.field { "Token"
                input type="password" name="token" autocomplete="off" placeholder=(hint);
                small { "Stored encrypted (or set " code { "OPENLENS_GITHUB_TOKEN" } ") and shared by every project. Disconnect keeps it." }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: ProjectInfo<'static> = ProjectInfo {
        id: "p1",
        name: "App",
        key: "",
    };

    fn row(repo: &str, token: bool, admin: bool) -> String {
        github(&P, &Github { repo, token, admin }).into_string()
    }

    #[test]
    fn everybody_reads_whether_it_is_connected_and_only_an_instance_admin_changes_it() {
        let html = row("acme/app", true, false);
        assert!(html.contains(">Connected<"), "{html}");
        assert!(!html.contains("<form") && !html.contains("acme/app"));
        assert!(row("acme/app", false, false).contains(">Not connected<"));
        let html = row("acme/app", true, true);
        for shown in ["acme/app", "Change", "Disconnect", "/p/p1/tickets/target"] {
            assert!(html.contains(shown), "{shown}: {html}");
        }
        assert!(html.contains(">Disconnect<"), "{html}");
        let html = row("", true, true);
        assert!(html.contains("A token is stored"), "{html}");
        assert!(!html.contains(">Disconnect<"), "nothing to stop: {html}");
        // So nobody replaces it for want of seeing it.
        assert!(html.contains("leave empty to keep it"), "{html}");
        let html = row("acme/app", false, true);
        assert!(html.contains("No token is stored"), "{html}");
        assert!(!html.contains("leave empty to keep it"), "{html}");
        assert!(row("", true, false).contains("An instance admin connects"));
    }
}
