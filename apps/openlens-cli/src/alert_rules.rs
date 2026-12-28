//! `openlens-cli alert-rules` (#1139, D-201): read and change a project's
//! alert rules through the REST API, as the MCP tools `alert_rules` and
//! `set_alert_rule` do. (`openlens-cli rules` prints the AGENTS.md block.)

use clap::Subcommand;
use openlens_agentkit::query_value;
use serde_json::{Map, Value, json};

use crate::{Body, Client, out};

#[derive(Subcommand)]
pub(crate) enum AlertRulesCmd {
    /// Every rule, with its state, its words, who changed it last and why,
    /// and what its last check said.
    List {
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
    },
    /// Create a rule, or change the fields given:
    /// `alert-rules set silence measure=events condition=nothing
    /// window_minutes=120 days=mon,tue,wed,thu,fri from_hour=8 to_hour=19
    /// tz=Europe/Paris --reason "office hours app"`.
    Set {
        /// The rule's key: a-z, 0-9, -, _ and .
        key: String,
        /// `field=value`; `field=null` clears one.
        #[arg(required = true, value_parser = field)]
        fields: Vec<(String, Value)>,
        /// Why, for whoever reads the history.
        #[arg(long)]
        reason: String,
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
    },
    /// Pause a rule, until a time, for some minutes, or until `resume`.
    Pause {
        /// The rule's key.
        key: String,
        /// End: RFC 3339, or `YYYY-MM-DD HH:MM` in UTC.
        #[arg(long, conflicts_with = "minutes")]
        until: Option<String>,
        /// Length in minutes.
        #[arg(long)]
        minutes: Option<u32>,
        /// Why.
        #[arg(long)]
        reason: String,
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
    },
    /// Resume a paused rule, or accept a draft.
    Resume {
        /// The rule's key.
        key: String,
        /// Why.
        #[arg(long)]
        reason: String,
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
    },
    /// Remove a rule; its history stays, and `restore` brings it back.
    Remove {
        /// The rule's key.
        key: String,
        /// Why.
        #[arg(long)]
        reason: String,
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
    },
    /// Who changed what, when, why, and the value before.
    History {
        /// One rule's key (every rule without it).
        key: Option<String>,
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
    },
    /// Rules to choose from, made from the app's last 28 days, with how
    /// often each would have fired.
    Drafts {
        /// The dismissed ones too.
        #[arg(long)]
        dismissed: bool,
        /// Time zone of the hours and dates (default: UTC).
        #[arg(long)]
        tz: Option<String>,
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
    },
    /// How often a rule would have fired over the last 28 days:
    /// `alert-rules replay --key errors value=5`.
    Replay {
        /// `field=value` to try over the rule.
        #[arg(value_parser = field)]
        fields: Vec<(String, Value)>,
        /// The rule or draft to start from (a new rule without it).
        #[arg(long)]
        key: Option<String>,
        /// Time zone of the dates (default: UTC).
        #[arg(long)]
        tz: Option<String>,
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
    },
    /// Refuse a draft: it is not proposed again.
    Dismiss {
        /// The draft's key.
        key: String,
        /// Why.
        #[arg(long)]
        reason: String,
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
    },
    /// Record that the project's owner wants no rule: the setup does not
    /// ask again.
    Decline {
        /// Why, in the owner's words.
        #[arg(long)]
        reason: String,
        /// Forget the answer.
        #[arg(long)]
        undo: bool,
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
    },
    /// Undo a change of a rule: the last one, or `--change`.
    Restore {
        /// The rule's key.
        key: String,
        /// The change's id, from `history`.
        #[arg(long)]
        change: Option<i64>,
        /// Why.
        #[arg(long, default_value = "")]
        reason: String,
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
    },
}

/// `field=value`: a number, `true`, `false` or `null` as such, `days` as
/// a list, anything else as text.
fn field(raw: &str) -> Result<(String, Value), String> {
    let (k, v) = raw
        .split_once('=')
        .ok_or_else(|| format!("`{raw}` is not field=value"))?;
    let value = match k {
        "days" => json!(
            v.split(',')
                .map(str::trim)
                .filter(|d| !d.is_empty())
                .collect::<Vec<_>>()
        ),
        "subject" | "tz" if v != "null" => json!(v),
        _ => serde_json::from_str(v).unwrap_or_else(|_| json!(v)),
    };
    Ok((k.to_owned(), value))
}

/// Run one `alert-rules` subcommand: true when the server agreed.
pub(crate) fn run(c: &Client, cmd: &AlertRulesCmd) -> Result<bool, String> {
    let at = |project: &str, tail: &str| format!("/api/projects/{}/{tail}", query_value(project));
    let one = |key: &str| format!("alert-rules/{}", query_value(key));
    let zone = |tz: &Option<String>| {
        tz.as_deref()
            .map_or_else(String::new, |t| format!("&tz={}", query_value(t)))
    };
    let set = |project: &str, key: &str, mut body: Map<String, Value>, reason: &str| {
        body.insert("reason".into(), json!(reason));
        c.call(
            "PUT",
            &at(project, &one(key)),
            Some(Body::Json(Value::Object(body))),
        )
    };
    let (status, v): (u16, Value) = match cmd {
        AlertRulesCmd::List { project } => c.call("GET", &at(project, "alert-rules"), None)?,
        AlertRulesCmd::Set {
            key,
            fields,
            reason,
            project,
        } => set(project, key, fields.iter().cloned().collect(), reason)?,
        AlertRulesCmd::Resume {
            key,
            reason,
            project,
        } => {
            let state = [("state".to_owned(), json!("active"))];
            set(project, key, state.into_iter().collect(), reason)?
        }
        AlertRulesCmd::Pause {
            key,
            until,
            minutes,
            reason,
            project,
        } => c.call(
            "POST",
            &at(project, &format!("{}/pause", one(key))),
            Some(Body::Json(
                json!({ "until": until, "minutes": minutes, "reason": reason }),
            )),
        )?,
        AlertRulesCmd::Remove {
            key,
            reason,
            project,
        } => c.call(
            "DELETE",
            &at(
                project,
                &format!("{}?reason={}", one(key), query_value(reason)),
            ),
            None,
        )?,
        AlertRulesCmd::History { key, project } => {
            let q = key
                .as_deref()
                .map_or_else(String::new, |k| format!("?key={}", query_value(k)));
            c.call("GET", &at(project, &format!("alert-rule-history{q}")), None)?
        }
        AlertRulesCmd::Drafts {
            dismissed,
            tz,
            project,
        } => {
            let q = format!("alert-rule-drafts?dismissed={dismissed}{}", zone(tz));
            c.call("GET", &at(project, &q), None)?
        }
        AlertRulesCmd::Replay {
            fields,
            key,
            tz,
            project,
        } => {
            let fields: Map<String, Value> = fields.iter().cloned().collect();
            let q = format!(
                "alert-rule-replay?key={}&fields={}{}",
                query_value(key.as_deref().unwrap_or_default()),
                query_value(&Value::Object(fields).to_string()),
                zone(tz)
            );
            c.call("GET", &at(project, &q), None)?
        }
        AlertRulesCmd::Dismiss {
            key,
            reason,
            project,
        } => c.call(
            "POST",
            &at(project, &format!("{}/dismiss", one(key))),
            Some(Body::Json(json!({ "reason": reason }))),
        )?,
        AlertRulesCmd::Decline {
            reason,
            undo,
            project,
        } => c.call(
            "PUT",
            &at(project, "alert-rules-declined"),
            Some(Body::Json(json!({ "reason": reason, "undo": undo }))),
        )?,
        AlertRulesCmd::Restore {
            key,
            change,
            reason,
            project,
        } => c.call(
            "POST",
            &at(project, &format!("{}/restore", one(key))),
            Some(Body::Json(json!({ "change": change, "reason": reason }))),
        )?,
    };
    out(&v);
    Ok((200..300).contains(&status))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_reads_as_its_type() {
        assert_eq!(field("value=2.5").unwrap().1, json!(2.5));
        assert_eq!(field("urgent=true").unwrap().1, json!(true));
        assert_eq!(field("value=null").unwrap().1, Value::Null);
        assert_eq!(field("days=mon, tue").unwrap().1, json!(["mon", "tue"]));
        assert_eq!(
            field("subject=POST /api/orders").unwrap().1,
            json!("POST /api/orders")
        );
        assert!(field("value").is_err());
    }
}
