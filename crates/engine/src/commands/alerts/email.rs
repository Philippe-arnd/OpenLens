//! How the last alert email of a project went (#1407), for the alert
//! settings. The process that sends the emails logs them
//! ([`openlens_meta::Meta::record_alert_email`]).

use openlens_meta::AlertDelivery;
use serde::Serialize;

/// Where the alert emails of a project stand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EmailState {
    /// This server cannot send email (no SMTP).
    NotSetUp,
    /// No alert email was sent yet.
    None,
    /// The mail server took the last one.
    Delivered,
    /// The last one was not sent.
    Failed,
}

/// The last alert email of a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LastEmail {
    /// How it went.
    pub state: EmailState,
    /// When (Unix seconds).
    pub at: Option<i64>,
    /// The alert it was about (`down`, `cert`, `test`...).
    pub rule: Option<String>,
    /// Why it was not sent, without any address.
    pub error: Option<String>,
}

/// What the log says, on a server that can send email or not. Without SMTP
/// an old failure is not the news: email is not set up.
#[must_use]
pub fn last(smtp: bool, sent: Option<AlertDelivery>) -> LastEmail {
    let Some(d) = sent.filter(|_| smtp) else {
        return LastEmail {
            state: if smtp {
                EmailState::None
            } else {
                EmailState::NotSetUp
            },
            at: None,
            rule: None,
            error: None,
        };
    };
    LastEmail {
        state: if d.error.is_some() {
            EmailState::Failed
        } else {
            EmailState::Delivered
        },
        at: Some(d.at),
        rule: Some(d.rule),
        error: d.error,
    }
}
