//! *Setup progress*'s *Now* line and *What your agent did* (#805), from
//! `setup.activity`. The agent's status lines are its own words: shown
//! quoted and escaped (maud escapes every text), never as markup.

use openlens_engine::commands::setup::Activity;
use openlens_engine::commands::setup::activity::{Kind, NowState};

use crate::*;

/// The *Now* line: what the agent is doing, what waits for the person,
/// that the agent stopped, or that the app is wired.
pub(crate) fn now_card(id: &str, a: &Activity) -> Markup {
    let n = &a.now;
    let step_link = |key: &str| format!("/p/{}/setup#step-{key}", url_enc(id));
    html! {
        section.card.wide aria-labelledby="now-h" {
            div.section-head { h2 #now-h { "Now" } }
            p role="status" {
                @match n.state {
                    NowState::Done => { span.status.good { "Done" } " The app is wired: every required step is done." }
                    NowState::Working => {
                        span.status.good { "Working" } " "
                        @match &n.note {
                            Some(t) => { "Your agent is working: " q { (t) } }
                            None => { "Your agent is working." }
                        }
                    }
                    NowState::Waiting => { span.status { "Waiting for you" } " Your agent's steps are done or on hold until you do yours." }
                    NowState::Quiet => {
                        span.status { "Quiet" } " Your agent last did something "
                        (n.minutes.unwrap_or_default()) " min ago."
                    }
                    NowState::Idle => {
                        span.status { "Stopped" } " "
                        @match n.minutes {
                            Some(m) => { "Your agent has not done anything for " (m) " minutes." }
                            None => { "Your agent has not started on this project yet." }
                        }
                    }
                }
            }
            @if let (NowState::Idle, Some(key)) = (n.state, n.agent_step) {
                p.small { "Paste the prompt again: " a href=(step_link(key)) { "the next step's prompt" } ", or the block of " a href="/setup/agent" { "Connect your coding agent" } "." }
            }
            @if !n.for_you.is_empty() {
                p.small { "Waiting for you:" }
                ul.plain-list.small {
                    @for f in &n.for_you { li { a href=(f.href) { (f.text) } } }
                }
            }
        }
    }
}

/// *What your agent did*: the dated timeline, newest last.
pub(crate) fn timeline_card(a: &Activity) -> Markup {
    html! {
        section.card.wide aria-labelledby="did-h" {
            div.section-head { h2 #did-h { "What your agent did" } }
            @if a.entries.is_empty() {
                p.small.muted { "Nothing yet. Each step your agent takes shows here, with its time." }
            } @else {
                ul.plain-list {
                    @for e in &a.entries {
                        li {
                            span.muted.num { (e.when) } " · "
                            @match e.kind {
                                Kind::Note => { "Your agent said: " q { (e.text) } }
                                Kind::Agent | Kind::Fact => { (e.text) }
                            }
                        }
                    }
                }
                p.small.muted { "Writes made with an API token, what OpenLens saw for the first time and your agent's status lines (kept 7 days)." }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openlens_engine::commands::setup::activity::{Entry, ForYou, Now};

    fn activity(state: NowState, note: &str) -> Activity {
        Activity {
            project: "shop".into(),
            entries: vec![Entry {
                at: 0,
                when: "1 Jan, 00:00 UTC".into(),
                kind: Kind::Note,
                text: note.into(),
            }],
            now: Now {
                state,
                note: Some(note.into()),
                minutes: Some(40),
                for_you: vec![ForYou {
                    text: "App address".into(),
                    href: "/p/shop/setup#step-app_url".into(),
                }],
                agent_step: Some("map"),
            },
            active: state == NowState::Working,
            refresh: false,
        }
    }

    /// The agent's words are escaped: a note with HTML shows as text.
    #[test]
    fn a_note_with_html_is_shown_as_text() {
        let a = activity(NowState::Working, "<script>x</script>");
        let html = format!(
            "{}{}",
            now_card("shop", &a).into_string(),
            timeline_card(&a).into_string()
        );
        assert!(!html.contains("<script>") && html.contains("&lt;script&gt;"));
        assert!(html.contains("Your agent is working"));
        let idle = now_card("shop", &activity(NowState::Idle, "x")).into_string();
        assert!(idle.contains("40 minutes") && idle.contains("#step-map"));
        assert!(idle.contains("#step-app_url"));
    }
}
