//! The drafts of a project in two steps (#1375, D-401): what its history
//! says, which takes many reads, then the list to show, which takes none. A
//! page keeps the first and makes the second each time, so a draft accepted
//! or dismissed leaves the list at once.

use chrono::{DateTime, Utc};
use openlens_meta::Project;

use super::super::{Error, Host};
use super::{list, stored, unknown};
use crate::rules::drafts::{Draft, Drafts, MAX_TIME, propose};
use crate::rules::replay::{Replay, replay};
use crate::rules::{Rule, State};

/// What the history says of a project's drafts. No personal data: routes,
/// hosts, features, and counts.
#[derive(Debug, Clone, Default)]
pub struct Suggested {
    /// The rules proposed, also those decided on since.
    proposed: Drafts,
    /// The stored drafts replayed, as they were then.
    tried: Vec<Tried>,
}

/// A stored draft and its replay; none when the time ran out.
#[derive(Debug, Clone)]
struct Tried {
    key: String,
    rule: Rule,
    replay: Option<Replay>,
}

/// Whether the two say the same, whatever their state.
fn same(a: &Rule, b: &Rule) -> bool {
    let bare = |r: &Rule| Rule {
        state: State::Draft,
        paused_until: None,
        ..r.clone()
    };
    bare(a) == bare(b)
}

fn untried(why: &str) -> Replay {
    Replay {
        note: Some(why.to_owned()),
        ..Replay::default()
    }
}

/// Read the history for the drafts of `p` at `now`: those it suggests, then
/// the replay of the stored ones, and of the dismissed ones when they are
/// asked for. It stores and sends nothing.
///
/// # Errors
/// The store.
pub async fn suggest<H: Host>(
    host: &H,
    p: &Project,
    dismissed: bool,
    tz: chrono_tz::Tz,
    now: DateTime<Utc>,
) -> Result<Suggested, Error> {
    let started = std::time::Instant::now();
    let all = list(host, &p.id, now.timestamp())?;
    let proposed = Box::pin(propose(host, p, None, tz, now)).await;
    let mut tried = Vec::new();
    for r in all {
        if r.state != State::Draft && !(dismissed && r.state == State::Dismissed) {
            continue;
        }
        let replay = if started.elapsed() > 2 * MAX_TIME {
            None
        } else {
            Some(Box::pin(replay(host, p, &r.rule, tz, now)).await)
        };
        tried.push(Tried {
            key: r.key,
            rule: r.rule,
            replay,
        });
    }
    Ok(Suggested { proposed, tried })
}

impl Suggested {
    /// When it was computed (Unix seconds); 0 when it never was.
    #[must_use]
    pub fn at(&self) -> i64 {
        self.proposed.at
    }

    /// Whether everything could be read in time.
    #[must_use]
    pub fn complete(&self) -> bool {
        self.proposed.complete && self.tried.iter().all(|t| t.replay.is_some())
    }

    /// The rule proposed under `key`.
    #[must_use]
    pub fn proposed(&self, key: &str) -> Option<&Rule> {
        let mut all = self.proposed.drafts.iter();
        all.find(|d| d.key == key).map(|d| &d.rule)
    }

    /// The replay of the stored draft `key`, if it was made for `rule` as it
    /// is now. The inner one is none when the time ran out.
    fn replayed(&self, key: &str, rule: &Rule) -> Option<Option<Replay>> {
        let tried = self.tried.iter();
        let mut tried = tried.filter(|t| t.key == key && same(&t.rule, rule));
        if let Some(t) = tried.next() {
            return Some(t.replay.clone());
        }
        let mut drafts = self.proposed.drafts.iter();
        drafts
            .find(|d| d.key == key && same(&d.rule, rule))
            .map(|d| Some(d.replay.clone()))
    }

    /// The drafts to show now: the stored ones, then those proposed whose
    /// key is still free. Nothing is computed.
    ///
    /// # Errors
    /// The store.
    pub fn shown<H: Host>(
        &self,
        host: &H,
        project: &str,
        dismissed: bool,
        now: i64,
    ) -> Result<Drafts, Error> {
        let all = list(host, project, now)?;
        let mut out = Drafts {
            at: self.proposed.at,
            history_days: self.proposed.history_days,
            complete: self.proposed.complete,
            drafts: Vec::new(),
        };
        // A key that is taken was decided on, or is shown from the store.
        let free = |d: &&Draft| all.iter().all(|r| r.key != d.key);
        let proposed: Vec<Draft> = self.proposed.drafts.iter().filter(free).cloned().collect();
        for r in all {
            let wanted = r.state == State::Draft || (dismissed && r.state == State::Dismissed);
            if !wanted {
                continue;
            }
            let replay = match self.replayed(&r.key, &r.rule) {
                Some(Some(replay)) => replay,
                Some(None) => {
                    out.complete = false;
                    untried("Not replayed: out of time, ask for this one alone")
                }
                None => untried("Not replayed yet"),
            };
            out.drafts.push(Draft {
                key: r.key,
                words: r.words,
                rule: r.rule,
                evidence: r.reason,
                replay,
                stored: true,
            });
        }
        out.drafts.extend(proposed);
        Ok(out)
    }
}

/// Refuse the draft of `input`: the stored one, else `proposed`.
///
/// # Errors
/// A rule that is not a draft, no such draft, no reason, or the store.
pub fn dismiss<H: Host>(
    host: &H,
    project: &str,
    input: &super::RemoveInput,
    proposed: Option<Rule>,
) -> Result<super::RuleView, Error> {
    let act = super::Act::new(&input.by, &input.reason, "dismiss")?;
    let key = input.key.as_str();
    let before = stored(host, project, key)?;
    let rule = match &before {
        Some((r, _)) if r.state == State::Draft => r.clone(),
        Some(_) => return Err(Error::Invalid("only a draft is dismissed".into())),
        None => proposed.ok_or_else(|| unknown(key))?,
    };
    let rule = Rule {
        state: State::Dismissed,
        ..rule
    };
    super::change(host, project, key, before.as_ref(), Some(&rule), &act)?;
    super::view(host, project, key, Utc::now().timestamp())
}
