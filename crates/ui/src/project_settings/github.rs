//! The row *GitHub* of the *Install* tab (#1336): the repository whose
//! issues and releases OpenLens reads. The form was on the Tickets page,
//! which is gone.

use super::*;
use crate::setting_line::{Line, LineForm};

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

/// The key of the line: `?edit=github` opens it.
pub const GITHUB_LINE: &str = "github";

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

/// The line, with *Edit* and *Disconnect* for an instance admin. `action`
/// is where both post.
pub(super) fn line<'a>(
    p: &ProjectInfo<'_>,
    g: &Github<'_>,
    er: &FormErrors,
    action: &'a str,
) -> Line<'a> {
    let note = if g.admin {
        "OpenLens opens no issue. It reads the recorded issues on this repository to know when they close, and comments the finding on them. Without it, your agent records the day an issue closed."
    } else {
        "An instance admin connects the app's repository."
    };
    Line {
        note,
        form: g.admin.then(|| LineForm {
            action,
            fields: fields(g, er),
            submit: "Save",
            more: html! {},
        }),
        action: html! {
            @if g.admin && !g.repo.is_empty() {
                form method="post" action=(action) {
                    input type="hidden" name="repo" value="";
                    button.btn.ghost.sm type="submit" { "Disconnect" span.sr-only { ": GitHub, from " (p.name) } }
                }
            }
        },
        ..Line::shown(GITHUB_LINE, "GitHub", value(g))
    }
}

fn fields(g: &Github<'_>, er: &FormErrors) -> Markup {
    let hint = if g.token {
        "stored (leave empty to keep it)"
    } else {
        "fine-grained, Issues: read and write"
    };
    html! {
        div.form-grid {
            label.field { "Repository" (er.message("github-repo"))
                input #github-repo type="text" name="repo" value=[er.value("github-repo", Some(g.repo))] placeholder="owner/name" maxlength="140" required
                    aria-invalid=[er.invalid("github-repo")] aria-describedby=[er.described_by("github-repo")];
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
    use crate::setting_line::{LinesOf, setting_lines};

    const P: ProjectInfo<'static> = ProjectInfo {
        id: "p1",
        name: "App",
        key: "",
    };

    const TARGET: &str = "/p/p1/tickets/target";

    /// The line, open on its form or not.
    fn row(g: Github<'_>, open: bool, errors: &FormErrors) -> String {
        let of = LinesOf {
            page: "/p/p1/settings/install",
            open: open.then_some(GITHUB_LINE),
            errors,
        };
        setting_lines(of, &[line(&P, &g, errors, TARGET)]).into_string()
    }

    #[test]
    fn everybody_reads_whether_it_is_connected_and_only_an_instance_admin_changes_it() {
        let none = FormErrors::new();
        let of = |repo, token, admin| row(Github { repo, token, admin }, false, &none);
        let html = of("acme/app", true, false);
        assert!(html.contains(">Connected<"), "{html}");
        for hidden in ["<form", "acme/app", "edit=github"] {
            assert!(!html.contains(hidden), "{hidden}: {html}");
        }
        assert!(of("acme/app", false, false).contains(">Not connected<"));
        assert!(of("", true, false).contains("An instance admin connects"));
        let html = of("acme/app", true, true);
        for shown in [
            "acme/app",
            "?edit=github#line-github",
            ">Disconnect<",
            TARGET,
        ] {
            assert!(html.contains(shown), "{shown}: {html}");
        }
        let html = of("", true, true);
        assert!(html.contains("A token is stored"), "{html}");
        assert!(!html.contains(">Disconnect<"), "nothing to stop: {html}");
        let html = of("acme/app", false, true);
        assert!(html.contains("No token is stored"), "{html}");
    }

    #[test]
    fn its_form_opens_in_the_line_and_keeps_what_was_typed() {
        let none = FormErrors::new();
        let of = |token, admin| {
            let repo = "acme/app";
            row(Github { repo, token, admin }, true, &none)
        };
        let html = of(true, true);
        assert!(html.contains("name=\"token\"") && html.contains("value=\"acme/app\""));
        // So nobody replaces it for want of seeing it.
        assert!(html.contains("leave empty to keep it"), "{html}");
        assert!(!of(false, true).contains("leave empty to keep it"));
        assert!(!of(true, false).contains("<form"), "a viewer opens nothing");
        let er = FormErrors::field("github-repo", "owner/name please").keep("github-repo", "acme");
        let repo = "acme/app";
        let html = row(
            Github {
                repo,
                token: true,
                admin: true,
            },
            true,
            &er,
        );
        assert!(
            html.contains("value=\"acme\"") && html.contains("name please"),
            "{html}"
        );
    }
}
