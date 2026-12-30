//! How a channel stands (#1418): what its last message became, once its
//! retries are over. Read from its delivery log, newest first.

use openlens_meta::AlertDelivery;

use super::RETRY_AFTER;

/// Seconds after a retry was due when it is no longer waited for: a restart
/// drops the retries.
const GRACE: i64 = 60;

/// How a channel stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// Nothing was sent on it yet.
    Unused,
    /// The last message was taken.
    Works,
    /// The last message was not taken yet; it is tried again.
    Trying,
    /// The last message was refused, or got no answer.
    Failed,
}

/// The last attempt of the last message. A retry of an older message that
/// comes after it does not count.
#[must_use]
pub fn last_message(log: &[AlertDelivery]) -> Option<&AlertDelivery> {
    let Some(first) = log.iter().position(|d| d.attempt <= 1) else {
        return log.first();
    };
    let about = |d: &AlertDelivery| (d.project.clone(), d.rule.clone());
    let sent = log.get(first)?;
    log.iter()
        .take(first)
        .find(|d| about(d) == about(sent))
        .or(Some(sent))
}

/// How the channel with this log stands at `now` (Unix seconds).
#[must_use]
pub fn standing(log: &[AlertDelivery], now: i64) -> Standing {
    let Some(last) = last_message(log) else {
        return Standing::Unused;
    };
    if last.error.is_none() {
        return Standing::Works;
    }
    // A test is sent once; a 4xx is never tried again.
    let transient = last.rule != "test" && last.status.is_none_or(|s| s >= 500);
    let next = usize::try_from(last.attempt.max(1) - 1)
        .ok()
        .and_then(|n| RETRY_AFTER.get(n))
        .and_then(|wait| i64::try_from(*wait).ok());
    match next {
        Some(wait) if transient && now < last.at + wait + GRACE => Standing::Trying,
        _ => Standing::Failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(at: i64, rule: &str, attempt: i64, status: Option<i64>) -> AlertDelivery {
        AlertDelivery {
            at,
            project: "p".into(),
            rule: rule.into(),
            attempt,
            status,
            error: (status != Some(200)).then(|| "no".to_owned()),
            excerpt: None,
        }
    }

    #[test]
    fn the_state_is_the_last_messages_after_its_retries() {
        assert_eq!(standing(&[], 0), Standing::Unused);
        assert_eq!(
            standing(&[sent(0, "down", 1, Some(200))], 9),
            Standing::Works
        );
        // Refused for good, and no answer that is still tried.
        assert_eq!(
            standing(&[sent(0, "down", 1, Some(404))], 9),
            Standing::Failed
        );
        let first = sent(0, "down", 1, None);
        assert_eq!(standing(std::slice::from_ref(&first), 9), Standing::Trying);
        // The retry never came: the server was started again.
        assert_eq!(
            standing(std::slice::from_ref(&first), 600),
            Standing::Failed
        );
        let second = sent(60, "down", 2, Some(503));
        assert_eq!(
            standing(&[second.clone(), first.clone()], 90),
            Standing::Trying
        );
        let third = sent(300, "down", 3, Some(503));
        let log = [third, second.clone(), first.clone()];
        assert_eq!(standing(&log, 301), Standing::Failed);
        let third = sent(300, "down", 3, Some(200));
        assert_eq!(standing(&[third, second, first], 301), Standing::Works);
        // A test is not tried again.
        assert_eq!(standing(&[sent(0, "test", 1, None)], 1), Standing::Failed);
    }

    #[test]
    fn a_late_retry_of_an_older_message_does_not_hide_the_last_one() {
        let log = [
            sent(60, "down", 2, None),
            sent(30, "cert", 1, Some(200)),
            sent(0, "down", 1, None),
        ];
        assert_eq!(standing(&log, 61), Standing::Works);
        assert_eq!(last_message(&log).map(|d| d.rule.as_str()), Some("cert"));
    }
}
