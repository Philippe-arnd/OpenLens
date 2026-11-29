//! The environments to offer (#802, D-126): one source for every
//! environment selector, and the `production` rule of the project's app
//! address (#799, point 7a).

use openlens_event::{DEFAULT_ENVIRONMENT, UNKNOWN_ENVIRONMENT, detected_environment, host_of};
use openlens_query::QueryEngine;

use super::list::HOST_SQL;
use super::{IGNORE, Rules, WINDOW_DAYS, visible};
use crate::{Result, text};

/// Hosts the `unknown` query returns at most.
const MAX_UNKNOWN_HOSTS: usize = 500;

/// The environment the app address's host is classified as (#799).
pub const APP_HOST_ENVIRONMENT: &str = DEFAULT_ENVIRONMENT;

/// The hosts whose events are stored as `unknown` over the last
/// [`WINDOW_DAYS`] days (engine command `unknown_hosts`). Events with no
/// page address (server SDKs) are left out: OpenLens does not guess
/// their environment, and they never put `unknown` back in a selector
/// (D-126). They stay readable through `sql` and the filters.
pub async fn unknown_hosts(q: &QueryEngine, project: &str) -> Result<Vec<String>> {
    let since = (chrono::Utc::now() - chrono::Duration::days(WINDOW_DAYS))
        .format("%Y-%m-%d")
        .to_string();
    let sql = format!(
        "SELECT DISTINCT {HOST_SQL} AS host FROM events \
         WHERE date >= '{since}' AND environment = '{UNKNOWN_ENVIRONMENT}' AND url IS NOT NULL \
         LIMIT {MAX_UNKNOWN_HOSTS}"
    );
    let r = q.sql(project, &sql).await?;
    Ok(r.rows
        .iter()
        .filter_map(|row| text(row, "host"))
        .filter(|h| !h.is_empty())
        .collect())
}

/// What an environment selector offers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Offered {
    /// The environments, in the order seen.
    pub environments: Vec<String>,
    /// Hosts stored as `unknown` that no rule classifies yet: `unknown`
    /// is offered as "N hosts to classify", leading to the rules.
    pub unclassified: usize,
}

/// The environments a selector offers (engine command
/// `offered_environments`, #802): `seen` without the hidden ones (except
/// `selected`), and without `unknown` once no `unknown` event of the
/// window is left to a host: every host with `unknown` events has a rule
/// and was re-labelled, or is ignored. `unknown_hosts` is what
/// [`unknown_hosts`] read; `None` (not read) keeps `unknown` as seen.
#[must_use]
pub fn offered(
    rules: &Rules,
    seen: Vec<String>,
    selected: &str,
    unknown_hosts: Option<&[String]>,
) -> Offered {
    let mut environments = visible(rules, seen, selected);
    let mut unclassified = 0;
    if let Some(hosts) = unknown_hosts
        && environments.iter().any(|e| e == UNKNOWN_ENVIRONMENT)
    {
        unclassified = hosts.iter().filter(|h| rules.lookup(h).is_none()).count();
        let left = hosts.iter().any(|h| rules.lookup(h) != Some(IGNORE));
        if !left && selected != UNKNOWN_ENVIRONMENT {
            environments.retain(|e| e != UNKNOWN_ENVIRONMENT);
        }
    }
    Offered {
        environments,
        unclassified,
    }
}

/// The host of the project's app address that gets a `production` rule
/// when the address is set or changed (#799, point 7a): `None` when the
/// address has no host, a rule already covers the host, or a hostname
/// pattern classifies it (`localhost`, `staging.`, …).
#[must_use]
pub fn app_host_rule(rules: &Rules, app_url: &str) -> Option<String> {
    let host = host_of(app_url.trim())?;
    if host.is_empty() || rules.lookup(&host).is_some() || detected_environment(&host).is_some() {
        return None;
    }
    Some(host)
}

#[cfg(test)]
mod tests {
    use super::super::set_environment_rule;
    use super::*;

    fn seen() -> Vec<String> {
        ["production", "unknown", "staging"]
            .map(String::from)
            .to_vec()
    }

    #[test]
    fn unknown_leaves_the_selector_once_its_hosts_are_attached() {
        let mut r = Rules::default();
        let hosts = vec!["journal.example.com".to_owned()];
        // A host to classify: `unknown` stays and says how many.
        let o = offered(&r, seen(), "production", Some(&hosts));
        assert!(o.environments.contains(&"unknown".to_owned()));
        assert!(o.unclassified > 0);
        // A rule without the re-labelling: its events are still unknown.
        assert!(set_environment_rule(&mut r, "journal.example.com", "production").is_ok());
        let o = offered(&r, seen(), "production", Some(&hosts));
        assert!(o.environments.contains(&"unknown".to_owned()));
        assert_eq!(o.unclassified, 0);
        // Re-labelled: no unknown event left to a host.
        let o = offered(&r, seen(), "production", Some(&[]));
        assert!(!o.environments.contains(&"unknown".to_owned()));
        // Opened by name, it stays; not read, it stays as seen.
        assert!(
            offered(&r, seen(), "unknown", Some(&[]))
                .environments
                .contains(&"unknown".to_owned())
        );
        assert!(
            offered(&r, seen(), "production", None)
                .environments
                .contains(&"unknown".to_owned())
        );
        // An ignored host does not keep it either.
        assert!(set_environment_rule(&mut r, "*.junk.example.com", "ignore").is_ok());
        let junk = vec!["a.junk.example.com".to_owned()];
        assert!(
            !offered(&r, seen(), "production", Some(&junk))
                .environments
                .contains(&"unknown".to_owned())
        );
    }

    #[test]
    fn the_app_address_host_gets_a_rule_only_when_nothing_classifies_it() {
        let mut r = Rules::default();
        assert_eq!(
            app_host_rule(&r, "https://Journal.example.com/app").as_deref(),
            Some("journal.example.com")
        );
        assert_eq!(app_host_rule(&r, "http://localhost:3000"), None);
        assert_eq!(app_host_rule(&r, "not an address"), None);
        assert!(set_environment_rule(&mut r, "journal.example.com", "staging").is_ok());
        assert_eq!(app_host_rule(&r, "https://journal.example.com"), None);
    }
}
