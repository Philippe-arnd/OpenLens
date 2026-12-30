//! Ask history, token budget and rate limit. Moved out of ask.rs as is (#307).

use super::*;

/// What the name of every stored conversation starts with.
const CONVERSATION: &str = "ask:";

pub(super) fn history_key(user: &str) -> String {
    format!("{CONVERSATION}{}", crate::short_hash(user))
}

/// Delete the conversations of `project` that name one of `ids`, people
/// erased (D-303), and those given the names of feedback themes, since one
/// can echo what somebody erased wrote (D-431). Blocking.
pub(crate) fn forget_people<'a>(
    state: &AppState,
    project: &str,
    ids: impl Iterator<Item = &'a String>,
) -> Result<(), String> {
    let ids: Vec<Named> = ids.map(|id| Named::new(id)).collect();
    let themes = |v: &Value| {
        let mut turns = v.as_array().into_iter().flatten();
        !ids.is_empty() && turns.any(|t| t["themes"] == true)
    };
    let n = state
        .meta
        .delete_project_settings(project, CONVERSATION, |stored| {
            // One that cannot be read is no conversation any more.
            serde_json::from_str(stored).map_or(true, |v: Value| themes(&v) || says(&v, &ids))
        })
        .map_err(|e| e.to_string())?;
    if n > 0 {
        tracing::info!(
            project,
            conversations = n,
            "Ask: conversations that named someone erased are deleted"
        );
    }
    Ok(())
}

/// [`forget_people`] for those erased while a turn was computed, since the
/// data were at `generation`: it may name them.
pub(super) fn forget_lately(
    state: &AppState,
    project: &str,
    generation: u64,
) -> Result<(), String> {
    if !state.boards.erased_since(project, generation) {
        return Ok(());
    }
    // Longer than a question takes.
    let since = chrono::Utc::now() - chrono::Duration::hours(1);
    let gone = state
        .meta
        .forgotten_since(project, since.timestamp())
        .map_err(|e| e.to_string())?;
    forget_people(state, project, gone.keys())
}

/// An id as a conversation may hold it, in lower case: as it is, and as an
/// address of the dashboard has it.
struct Named([String; 2]);

impl Named {
    fn new(id: &str) -> Self {
        let in_address = id
            .bytes()
            .map(|b| {
                if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                    char::from(b.to_ascii_lowercase()).to_string()
                } else {
                    format!("%{b:02x}")
                }
            })
            .collect();
        Self([id.to_lowercase(), in_address])
    }

    /// Whether `text`, in lower case, has the id as a word of its own: `42`
    /// is not in `1420`.
    fn is_in(&self, text: &str) -> bool {
        let letter = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        self.0.iter().filter(|id| !id.is_empty()).any(|id| {
            text.char_indices().any(|(at, _)| {
                text[at..]
                    .strip_prefix(id.as_str())
                    .is_some_and(|rest| !letter(rest.chars().next()))
                    && !letter(text[..at].chars().next_back())
            })
        })
    }
}

/// Whether a text of `v`, at any depth, names one of `ids`.
fn says(v: &Value, ids: &[Named]) -> bool {
    match v {
        Value::String(s) => {
            let s = s.to_lowercase();
            ids.iter().any(|id| id.is_in(&s))
        }
        Value::Array(a) => a.iter().any(|v| says(v, ids)),
        Value::Object(o) => o.values().any(|v| says(v, ids)),
        _ => false,
    }
}

/// The turns of the last 30 days in a stored conversation.
fn turns_of(stored: Option<&str>) -> Vec<Turn> {
    let cutoff = (chrono::Utc::now() - chrono::Duration::days(30)).to_rfc3339();
    let mut v: Vec<Turn> = stored
        .and_then(|j| serde_json::from_str(j).ok())
        .unwrap_or_default();
    v.retain(|t| t.at >= cutoff);
    v
}

pub(super) fn history(state: &AppState, project: &str, user: &str) -> Result<Vec<Turn>, String> {
    let stored = state
        .meta
        .project_setting(project, &history_key(user))
        .map_err(|err| {
            tracing::error!(project, %err, "Ask conversation not read");
            "The conversation could not be read now.".to_owned()
        })?;
    Ok(turns_of(stored.as_deref()))
}

/// Change a conversation as it is stored now, so that two answers at once
/// are both kept. `change` must not call the store.
pub(super) fn change_history<T>(
    state: &AppState,
    project: &str,
    user: &str,
    change: impl FnOnce(&mut Vec<Turn>) -> T,
) -> Result<T, String> {
    state
        .meta
        .edit_project_setting(project, &history_key(user), |now| {
            let mut turns = turns_of(now.as_deref());
            let out = change(&mut turns);
            let start = turns.len().saturating_sub(KEEP_TURNS);
            let j = serde_json::to_string(&turns[start..]).map_err(|e| e.to_string())?;
            Ok::<_, String>((j, out))
        })
        .map_err(|e| e.to_string())
        .and_then(|r| r)
        .map_err(|err| {
            tracing::error!(project, %err, "Ask conversation not stored");
            "The conversation could not be stored now.".to_owned()
        })
}

pub(crate) fn budget() -> i64 {
    std::env::var("OPENLENS_LLM_DAILY_TOKENS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(DAILY_TOKENS)
}

fn today() -> String {
    chrono::Utc::now().format("%Y-%m-%d").to_string()
}

/// The tokens of `day` in the stored `(day, tokens)`.
fn used_on(stored: Option<&str>, day: &str) -> i64 {
    let (d, n): (String, i64) = stored
        .and_then(|j| serde_json::from_str(j).ok())
        .unwrap_or_default();
    if d == day { n } else { 0 }
}

/// Tokens a project used today. A caller about to spend some must stop
/// when they cannot be read.
pub(crate) fn usage(state: &AppState, project: &str) -> Result<i64, String> {
    let stored = state
        .meta
        .project_setting(project, "ask_usage")
        .map_err(|err| {
            tracing::error!(project, %err, "AI tokens not read");
            "The AI tokens used today could not be read now.".to_owned()
        })?;
    Ok(used_on(stored.as_deref(), &today()))
}

/// Count `tokens` in the project's day, whoever else counts at the time.
pub(crate) fn add_usage(state: &AppState, project: &str, tokens: i64) {
    let day = today();
    let added = state
        .meta
        .edit_project_setting(project, "ask_usage", |now| {
            let n = used_on(now.as_deref(), &day).saturating_add(tokens);
            serde_json::to_string(&(&day, n))
                .map(|j| (j, ()))
                .map_err(|e| e.to_string())
        })
        .map_err(|e| e.to_string())
        .and_then(|r| r);
    if let Err(err) = added {
        tracing::error!(project, tokens, %err, "AI tokens not counted");
    }
}

pub(super) fn rate_ok(state: &AppState, user: &str) -> bool {
    state
        .caches
        .ask_rate
        .update(user.to_owned(), |v| {
            let mut v = v.unwrap_or_default();
            v.retain(|t| t.elapsed() < Duration::from_secs(3600));
            if v.len() >= PER_HOUR {
                return (Some(v), false);
            }
            v.push(Instant::now());
            (Some(v), true)
        })
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use std::sync::{Arc, Mutex};

    use super::*;

    fn state(dir: &std::path::Path) -> AppState {
        let meta = openlens_meta::Meta::in_memory().unwrap();
        let (writer, _) =
            openlens_storage::Writer::open(dir, openlens_storage::FlushPolicy::default()).unwrap();
        AppState {
            meta: Arc::new(meta),
            writer: Arc::new(Mutex::new(writer)),
            query: openlens_query::QueryEngine::new(dir, openlens_query::Limits::default()),
            data_dir: dir.to_path_buf(),
            admin_token_hash: "x".into(),
            session_key: "k".into(),
            boards: Default::default(),
            flushing: Default::default(),
            metrics: Default::default(),
            disk_space: crate::disk_space,
            session_gen: Default::default(),
            caches: Default::default(),
        }
    }

    fn turn(question: String) -> Turn {
        Turn {
            at: chrono::Utc::now().to_rfc3339(),
            question,
            answer: "a".into(),
            evidence: Vec::new(),
            tokens: 1,
            cached: 0,
            pending: None,
            more_pending: Vec::new(),
            facts: Vec::new(),
            limit: None,
            chart: None,
            themes: false,
        }
    }

    #[tokio::test]
    async fn questions_at_the_same_time_are_all_counted_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let state = state(dir.path());
        std::thread::scope(|s| {
            for t in 0..5 {
                let state = &state;
                s.spawn(move || {
                    for i in 0..100 {
                        add_usage(state, "p", 3);
                        if i < 5 {
                            change_history(state, "p", "u", |all| {
                                all.push(turn(format!("{t}-{i}")));
                            })
                            .unwrap();
                        }
                    }
                });
            }
        });
        assert_eq!(usage(&state, "p"), Ok(1500));
        assert_eq!(history(&state, "p", "u").unwrap().len(), 25);
    }

    #[tokio::test]
    async fn a_conversation_that_names_someone_erased_is_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let state = state(dir.path());
        let keep = |user: &str, text: &str| {
            change_history(&state, "p", user, |all| {
                all.push(turn("Who left?".into()));
                all.push(turn(text.into()));
            })
            .unwrap();
        };
        keep("said", "**Ana B** opened it twice.");
        keep("address", "See /p/p/people/ana%20b.");
        keep("other", "Johana Barr opened it.");
        // In a fact or a limit alone (#1434).
        for (user, fact) in [("fact", true), ("limit", false)] {
            let mut t = turn("Who?".into());
            if fact {
                t.facts.push(openlens_ui::AskFact {
                    query: Some("SELECT count(*) WHERE user_key = 'ana b'".into()),
                    ..Default::default()
                });
            } else {
                t.limit = Some("Only Ana B did it.".into());
            }
            change_history(&state, "p", user, |all| all.push(t)).unwrap();
        }
        // The name of a theme can echo what the person wrote.
        let mut themed = turn("What do people say?".into());
        themed.themes = true;
        change_history(&state, "p", "themed", |all| all.push(themed)).unwrap();
        forget_people(&state, "p", std::iter::empty()).unwrap();
        assert_eq!(history(&state, "p", "themed").unwrap().len(), 1);
        // Another project, where the same id is someone else.
        change_history(&state, "q", "said", |all| all.push(turn("ana b".into()))).unwrap();
        state
            .meta
            .set_project_setting("p", "ask_model", "ana b")
            .unwrap();
        forget_people(&state, "p", [&"ana b".to_owned()].into_iter()).unwrap();
        let left = |project: &str, user: &str| history(&state, project, user).unwrap().len();
        assert_eq!(
            ["said", "address", "fact", "limit", "themed", "other"].map(|u| left("p", u)),
            [0, 0, 0, 0, 0, 2]
        );
        assert_eq!(left("q", "said"), 1);
        assert!(
            state
                .meta
                .project_setting("p", "ask_model")
                .unwrap()
                .is_some()
        );
    }

    /// As 0.20 wrote it, without the facts and the limit.
    #[tokio::test]
    async fn a_conversation_of_an_older_version_is_still_read() {
        let dir = tempfile::tempdir().unwrap();
        let state = state(dir.path());
        let old = json!([{
            "at": chrono::Utc::now().to_rfc3339(), "question": "How many?",
            "answer": "Ten.", "evidence": [["Errors", "/p/p/errors"]],
            "tokens": 12, "cached": 3, "pending": null,
        }]);
        state
            .meta
            .set_project_setting("p", &history_key("u"), &old.to_string())
            .unwrap();
        let turns = history(&state, "p", "u").unwrap();
        assert_eq!(turns.len(), 1);
        assert_eq!(turns[0].evidence.len(), 1);
        assert!(turns[0].facts.is_empty() && turns[0].limit.is_none());
    }

    #[tokio::test]
    async fn a_budget_that_cannot_be_read_is_not_an_unused_one() {
        let dir = tempfile::tempdir().unwrap();
        let state = state(dir.path());
        assert_eq!(usage(&state, "p"), Ok(0));
        state.meta.lose_table_for_tests("settings").unwrap();
        assert!(usage(&state, "p").is_err());
        assert!(history(&state, "p", "u").is_err());
    }
}
