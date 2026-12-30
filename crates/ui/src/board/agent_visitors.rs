//! The board's Sessions by agents (#1094, D-233): the sessions browsing
//! agents made in the window, apart from every number about people, with
//! their task success and how each agent was found. Shown only when there
//! are some. Plain table, no script.

use crate::*;
use openlens_engine::WithAside;
use openlens_engine::agent_visitors::{AgentRow, BY_CLAIM, BY_SIGNATURE};

/// How sure the name and the detection are, in words.
fn found(r: &AgentRow) -> &'static str {
    match r.by.as_str() {
        BY_SIGNATURE => "Signature verified",
        BY_CLAIM => "Hint: a signature we could not verify",
        _ => "Hint: the browser says it is automated",
    }
}

/// The Sessions by agents block, when the window has some.
pub(super) fn agent_visitors(w: &WithAside) -> Markup {
    let Some(v) = w.aside.agent_visitors.as_ref() else {
        return html! {};
    };
    let period = super::period(&w.home, "in the last 30 days");
    html! {
        section.card.pad.stack aria-labelledby="agents-h" {
            div.section-head {
                h2 id="agents-h" { "Sessions by agents" }
                span.small.muted {
                    (compact(v.sessions)) " " (period)
                    @if let Some(r) = v.value.rate { ", " (v.value.label()) " " (pct(r)) }
                }
            }
            div.scroll {
                table aria-labelledby="agents-h" {
                    thead { tr {
                        th scope="col" { "Agent" }
                        th scope="col" { "Found by" }
                        th.num scope="col" { "Sessions" }
                        th.num scope="col" { (v.value.label()) }
                    } }
                    tbody {
                        @for r in &v.agents {
                            tr {
                                th scope="row" { span.mono { (r.agent) } }
                                td { (found(r)) }
                                td.num { (compact(r.sessions)) }
                                td.num title={ (compact(r.value.completed)) " of " (compact(r.value.started)) } {
                                    @match r.value.rate { Some(x) => (pct(x)), None => "—" }
                                }
                            }
                        }
                    }
                }
            }
            p.muted.small {
                "Not counted in the numbers about people. An agent that does not sign its requests and does not say it is automated still counts as a person. Your own automated tests on the production app count here."
            }
        }
    }
}
