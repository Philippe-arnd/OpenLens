//! What each code of the audit log says in a sentence (#1430). The codes
//! stay in the export and over the API; the page never shows one, except a
//! code that this version does not know.

/// How the detail of an entry goes with its words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum With {
    /// After the words: "Changed the alert settings: app down on, …".
    Detail,
    /// The words say all: the detail is for the export.
    Nothing,
    /// `off`, or a first word that says so, has words of its own.
    Off(&'static str),
}
use With::{Detail, Nothing, Off};

/// The codes, with the words of each.
const WORDS: &[(&str, &str, With)] = &[
    ("action.approve", "Approved a next action", Detail),
    ("action.ask_more", "Asked more about a next action", Detail),
    ("action.dismiss", "Set aside a next action", Detail),
    (
        "action.predict",
        "Said what a next action should change",
        Detail,
    ),
    ("action.propose", "Proposed a next action", Detail),
    (
        "action.undo",
        "Took back the decision on a next action",
        Detail,
    ),
    ("ai.key_removed", "Removed the key of the AI server", Detail),
    (
        "ai.person_level",
        "Let the model read what one person did",
        Off("Stopped the model reading what one person did"),
    ),
    (
        "ai.settings",
        "Changed the AI server",
        Off("Turned the AI off"),
    ),
    ("alert_channels.add", "Added an alert channel", Detail),
    (
        "alert_channels.inherit",
        "Changed which alert channels the project uses",
        Nothing,
    ),
    ("alert_channels.remove", "Removed an alert channel", Detail),
    (
        "alert_channels.test",
        "Sent a test to an alert channel",
        Detail,
    ),
    ("alert_channels.update", "Changed an alert channel", Detail),
    ("alerts.update", "Changed the alert settings", Detail),
    (
        "announcement.add_update",
        "Added news to an announcement",
        Detail,
    ),
    ("announcement.close", "Closed an announcement", Detail),
    ("announcement.create", "Published an announcement", Detail),
    ("announcement.delete", "Deleted an announcement", Detail),
    (
        "announcement.send",
        "Turned on sending the announcements to the alert channels",
        Off("Turned off sending the announcements to the alert channels"),
    ),
    ("announcement.update", "Changed an announcement", Detail),
    ("approval.approve", "Approved a request", Detail),
    ("approval.decline", "Declined a request", Detail),
    ("approval.request", "Asked for an approval", Detail),
    ("ask.apply", "Applied a change that Ask proposed", Detail),
    ("ask.question", "Asked a question", Detail),
    ("audit.export", "Exported the audit log", Detail),
    ("auth.account_created", "Set up their account", Nothing),
    (
        "auth.admin_token_failed",
        "Tried to sign in with a wrong admin token",
        Detail,
    ),
    ("auth.password_failed", "Gave a wrong password", Detail),
    ("auth.password_ok", "Signed in with a password", Detail),
    ("auth.password_set", "Set a password", Nothing),
    ("auth.signed_out", "Signed out", Detail),
    (
        "auth.totp_failed",
        "Gave a wrong authenticator code",
        Detail,
    ),
    ("auth.totp_off", "Turned their authenticator off", Detail),
    ("auth.totp_ok", "Gave their second sign-in step", Detail),
    ("auth.totp_on", "Turned their authenticator on", Detail),
    ("backup.plan", "Changed the backups", Detail),
    ("backup.run", "Asked for a backup", Detail),
    ("churn.export", "Exported the people who left", Detail),
    (
        "deploys.rotate_hook",
        "Changed the address that receives the deploys",
        Detail,
    ),
    (
        "document.reset",
        "Put a document back to its first text",
        Detail,
    ),
    (
        "environments.allow",
        "Allowed data that was held back",
        Detail,
    ),
    (
        "environments.relabel",
        "Moved events to another environment",
        Detail,
    ),
    ("environments.set", "Changed the environments", Nothing),
    ("environments.update", "Changed the environments", Detail),
    ("feature_map.save", "Saved the feature map", Detail),
    ("feedback.record", "Recorded what someone said", Detail),
    (
        "feedback.themes",
        "Turned the feedback themes on",
        Off("Turned the feedback themes off"),
    ),
    ("finding.close", "Closed a finding", Detail),
    ("finding.record", "Recorded a finding", Detail),
    ("finding.revise", "Changed a finding", Detail),
    ("flag.delete", "Deleted a flag", Detail),
    (
        "flag.forget",
        "Took an erased person out of the flags",
        Detail,
    ),
    ("flag.save", "Set a flag", Detail),
    ("goal.change", "Changed a goal", Detail),
    ("goal.remove", "Removed a goal", Detail),
    ("goal.set", "Set a goal", Detail),
    (
        "instance_status_page.set",
        "Changed the status page of the server",
        Detail,
    ),
    ("jobs.remove", "Removed a scheduled job", Detail),
    (
        "jobs.set_availability",
        "Counted the scheduled jobs in the availability",
        Off("Left the scheduled jobs out of the availability"),
    ),
    ("maintenance.cancel", "Cancelled a maintenance", Detail),
    ("maintenance.end_now", "Ended a maintenance", Detail),
    ("maintenance.extend", "Made a maintenance longer", Detail),
    ("maintenance.schedule", "Planned a maintenance", Detail),
    (
        "mood.set",
        "Turned the mood question on",
        Off("Turned the mood question off"),
    ),
    ("objective.remove", "Removed an objective", Detail),
    ("objective.set", "Set an objective", Detail),
    ("orders.failed", "Could not run a standing order", Detail),
    ("orders.revoke", "Stopped a standing order", Detail),
    ("orders.run", "Ran a standing order", Detail),
    ("orders.set", "Gave a standing order", Detail),
    ("orders.undo", "Undid what a standing order did", Detail),
    ("person.export", "Exported the data of a person", Detail),
    ("person.forget", "Erasure of a person", Detail),
    ("project.create", "Created the project", Nothing),
    ("project.delete", "Deleted the project", Nothing),
    (
        "project.erase_data",
        "Erased what the project collected",
        Detail,
    ),
    (
        "project.icon",
        "Asked for the icon of the app again",
        Detail,
    ),
    (
        "project.rotate_key",
        "Changed the key of the project",
        Detail,
    ),
    (
        "project.update",
        "Changed the settings of the project",
        Detail,
    ),
    (
        "release.write_back",
        "Wrote the result of a release where it was asked",
        Detail,
    ),
    ("rules.decline", "Answered the proposed alert rules", Detail),
    ("rules.dismiss", "Set aside an alert rule", Detail),
    ("rules.pause", "Paused an alert rule", Detail),
    ("rules.remove", "Removed an alert rule", Detail),
    ("rules.restore", "Brought back an alert rule", Detail),
    ("rules.set", "Set an alert rule", Detail),
    ("sessions.revoke", "Signed out every other session", Nothing),
    ("setup.handed", "Handed the setup to a coding agent", Detail),
    ("share.create", "Made a share link", Detail),
    ("share.revoke", "Revoked a share link", Detail),
    ("status_page.set", "Changed the status page", Detail),
    ("storage.bring_back", "Brought days back from S3", Detail),
    (
        "storage.cold",
        "Turned on moving old days to S3",
        Off("Turned off moving old days to S3"),
    ),
    (
        "storage.delete_leftovers",
        "Deleted files on S3 that no project reads",
        Detail,
    ),
    ("storage.s3_remove", "Removed the copy on S3", Detail),
    ("storage.s3_save", "Set the copy on S3", Detail),
    ("subscriptions.record", "Recorded subscriptions", Detail),
    ("survey.delete", "Deleted a survey", Detail),
    ("survey.save", "Saved a survey", Detail),
    // Written before 0.12.
    ("ticket.file", "Filed a ticket", Detail),
    ("ticket.record", "Recorded a ticket", Detail),
    ("tickets.target", "Changed where the tickets go", Detail),
    ("token.assign", "Gave an API token to someone", Detail),
    ("token.create", "Created an API token", Detail),
    ("token.revoke", "Revoked an API token", Detail),
    ("uptime.set_target", "Set an availability target", Detail),
    ("user.account_created", "Set up their account", Nothing),
    ("user.delete", "Removed a member of the team", Detail),
    ("user.disable", "Turned off the account of a member", Detail),
    ("user.enable", "Turned on the account of a member", Detail),
    ("user.invite", "Invited someone", Detail),
    ("user.link", "Made a sign-in link for a member", Detail),
    (
        "user.password_reset",
        "Reset the password of a member",
        Detail,
    ),
    (
        "user.revoke",
        "Revoked the sign-in links of a member",
        Detail,
    ),
    (
        "user.unlink",
        "Unlinked a member from single sign-on",
        Detail,
    ),
    ("user.update", "Changed the access of a member", Detail),
];

/// The sentence of an entry, as a text: the page escapes it. A code that is
/// not known shows as it is, with its detail; an entry without a detail says
/// only what was done.
pub(crate) fn sentence(code: &str, detail: &str) -> String {
    // `(api)` says how it was asked, which the actor says already.
    let detail = detail.trim();
    let detail = detail.strip_suffix("(api)").unwrap_or(detail).trim_end();
    let (words, detail) = match WORDS.iter().find(|w| w.0 == code) {
        None => (code, detail),
        Some((_, words, Nothing)) => (*words, ""),
        Some((_, _, Off(words))) if detail == "off" => (*words, ""),
        Some((_, words, _)) if detail == "on" => (*words, ""),
        Some((_, words, _)) => (*words, detail),
    };
    if detail.is_empty() {
        words.to_owned()
    } else {
        format!("{words}: {detail}")
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};

    use super::*;

    fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
        for file in std::fs::read_dir(dir).unwrap() {
            let path = file.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap().to_owned();
            if name.contains("tests") {
                continue;
            }
            if path.is_dir() {
                sources(&path, out);
            } else if name.ends_with(".rs") {
                out.push(path);
            }
        }
    }

    /// `subject.verb`, and not the name of a file.
    fn is_code(text: &str) -> bool {
        let word = |w: &str| {
            !w.is_empty()
                && w.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        };
        text.split_once('.').is_some_and(|(a, b)| {
            word(a) && word(b) && !["rs", "json", "yaml", "csv", "md"].contains(&b)
        })
    }

    /// Every code that the source of the server and of the engine writes:
    /// the texts of that shape in each file that writes to the log.
    fn written() -> BTreeSet<String> {
        let here = std::env::var("CARGO_MANIFEST_DIR")
            .unwrap_or_else(|_| env!("CARGO_MANIFEST_DIR").to_owned());
        let crates = Path::new(&here).parent().unwrap();
        let mut files = Vec::new();
        for part in ["server/src", "engine/src"] {
            sources(&crates.join(part), &mut files);
        }
        let mut codes = BTreeSet::new();
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap();
            let text = text.split("#[cfg(test)]\nmod tests {").next().unwrap();
            if !["audit(", "audit_by(", "audit_as("]
                .iter()
                .any(|call| text.contains(call))
            {
                continue;
            }
            for line in text.lines().filter(|l| !l.trim_start().starts_with("//")) {
                let quoted = line.split('"').filter(|t| is_code(t));
                codes.extend(quoted.map(str::to_owned));
                // `user.{action}`: the actions are the arm that leads there.
                if line.contains("\"revoke\" | \"disable\"") {
                    let actions = line
                        .split('"')
                        .filter(|t| t.chars().all(char::is_alphabetic));
                    let actions = actions.filter(|t| !t.is_empty() && *t != "delete");
                    codes.extend(actions.map(|a| format!("user.{a}")));
                }
            }
        }
        // Commands named beside the entries they read.
        for command in ["setup.activity", "setup.note"] {
            codes.remove(command);
        }
        codes
    }

    #[test]
    fn every_code_that_the_source_writes_has_a_sentence() {
        let written = written();
        for known in [
            "user.unlink",
            "storage.s3_save",
            "orders.failed",
            "alert_channels.test",
        ] {
            assert!(
                written.contains(known),
                "{known} was not found: {written:?}"
            );
        }
        let without: Vec<&String> = written
            .iter()
            .filter(|code| !WORDS.iter().any(|w| w.0 == code.as_str()))
            .collect();
        assert!(without.is_empty(), "no sentence in WORDS for {without:?}");
        let gone: Vec<&str> = WORDS
            .iter()
            .map(|w| w.0)
            .filter(|code| !written.contains(*code) && *code != "ticket.file")
            .collect();
        assert!(gone.is_empty(), "nothing writes {gone:?} any more");
    }

    #[test]
    fn a_detail_is_said_and_a_missing_one_is_not_made_up() {
        assert_eq!(sentence("alerts.update", ""), "Changed the alert settings");
        assert_eq!(
            sentence("flag.save", "beta to 20%"),
            "Set a flag: beta to 20%"
        );
        assert_eq!(sentence("project.delete", "(api)"), "Deleted the project");
        assert_eq!(
            sentence("user.delete", "x (api)"),
            "Removed a member of the team: x"
        );
        assert_eq!(sentence("mood.set", "on"), "Turned the mood question on");
        assert_eq!(sentence("mood.set", "off"), "Turned the mood question off");
        assert_eq!(
            sentence("ai.settings", "openai, model m"),
            "Changed the AI server: openai, model m"
        );
        // Another version's code is never an empty line.
        assert_eq!(sentence("later.thing", ""), "later.thing");
        assert_eq!(sentence("later.thing", "a"), "later.thing: a");
    }
}
