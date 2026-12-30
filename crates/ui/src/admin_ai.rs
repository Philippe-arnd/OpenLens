//! The AI page of the administration (#1426): the model, what it is used
//! for, and what it may read.

use super::*;
use crate::draw::Tone;
use crate::project_settings::switch_form;
use crate::rows::{SettingRow, setting_row, setting_rows, state};
use crate::setting_line::{Line, LineForm, LinesOf, card_head, closed, opened, setting_lines};

const PAGE: &str = "/settings/ai";

/// What says which model to call. The key is never part of it.
#[derive(Debug, Clone, Default)]
pub struct AiModel {
    /// The preset it matches (`custom`, or empty when off).
    pub preset: String,
    /// The protocol.
    pub provider: String,
    /// The address of the server.
    pub base_url: String,
    /// The model.
    pub model: String,
    /// The model for short lookups.
    pub fast_model: String,
}

/// A project and its two choices; `None`: that one could not be read.
pub struct AiProject {
    /// Its id.
    pub id: String,
    /// Its name.
    pub name: String,
    /// Feedback themes are on.
    pub themes: Option<bool>,
    /// The model may read what one person did.
    pub personal: Option<bool>,
}

/// The result of the test just asked.
pub struct AiTest {
    /// The model answered.
    pub ok: bool,
    /// What it said, or why not.
    pub said: String,
    /// When.
    pub at: chrono::DateTime<chrono::Utc>,
}

/// Administration → AI (#244).
pub struct AiView<'a> {
    /// The environment sets it: nothing here changes it.
    pub from_env: bool,
    /// The presets offered (#406).
    pub presets: Vec<AiPreset>,
    /// The models the provider listed at the last save.
    pub models: Vec<String>,
    /// What runs now.
    pub active: Option<AiModel>,
    /// What is stored.
    pub stored: AiModel,
    /// What was typed in the form just refused (never the key).
    pub typed: Option<AiModel>,
    /// A key is stored (never shown).
    pub key_set: bool,
    /// Daily tokens per project.
    pub budget: i64,
    /// Every project; `None` when they could not be read.
    pub projects: Option<Vec<AiProject>>,
    /// The line open on its form.
    pub open: Option<&'a str>,
    /// The test just asked, on this one page only.
    pub test: Option<AiTest>,
    /// Notice.
    pub notice: Option<&'a str>,
    /// Error.
    pub error: Option<&'a str>,
    /// The errors of the open line.
    pub errors: FormErrors,
    /// The reader's time zone.
    pub tz: &'a str,
}

/// One provider preset in the picker (#406).
pub struct AiPreset {
    /// Form value.
    pub id: &'static str,
    /// Shown name.
    pub label: &'static str,
    /// What a key looks like.
    pub key_hint: &'static str,
    /// Where to get a key.
    pub key_url: &'static str,
}

/// The name of the provider in use.
fn provider<'a>(v: &'a AiView<'_>, m: &'a AiModel) -> &'a str {
    match m.preset.as_str() {
        "" | "custom" if m.provider == "anthropic" => "Anthropic format",
        "" | "custom" => "OpenAI format",
        id => v
            .presets
            .iter()
            .find(|p| p.id == id)
            .map_or(id, |p| p.label),
    }
}

/// The form of *Server*: the provider, its protocol and address, or off. The
/// fields a provider does not need are hidden by the stylesheet, which reads
/// the choice made (no script).
fn server_fields(v: &AiView<'_>, m: &AiModel) -> Markup {
    html! {
        input type="hidden" name="line" value="server";
        div.ai-form {
            label.field { "Provider"
                select name="preset" {
                    option value="off" selected[m.preset.is_empty()] { "Off" }
                    @for p in &v.presets { option value=(p.id) selected[m.preset == p.id] { (p.label) } }
                    option value="custom" selected[m.preset == "custom"] { "Another server" }
                }
                small { "Off: Ask stops, and so do the themes." }
            }
            div.custom-only {
                label.field { "What the server speaks"
                    select name="provider" {
                        option value="openai-compatible" selected[m.provider != "anthropic"] { "The OpenAI format (chat completions)" }
                        option value="anthropic" selected[m.provider == "anthropic"] { "The Anthropic format (messages)" }
                    }
                }
            }
            div.url-field {
                label.field { "Address" input type="url" name="base_url" value=(m.base_url) placeholder="http://ollama:11434/v1" maxlength="300"; }
            }
            div.custom-only {
                label.field { "Model" input type="text" name="model" value=(m.model) maxlength="120"; }
            }
            label.field { "Key"
                input type="password" name="key" autocomplete="off";
                small { "Empty: the saved key stays, for the same address only. It is never sent to another one." }
                small.key-help {
                    @for p in &v.presets {
                        span class={ "for-" (p.id) } { (p.label) " keys look like " code { (p.key_hint) } ". " a href=(p.key_url) rel="noopener" target="_blank" { "Get one" } }
                    }
                }
            }
        }
    }
}

fn model_fields(v: &AiView<'_>, m: &AiModel) -> Markup {
    html! {
        input type="hidden" name="line" value="model";
        datalist id="ai-models" { @for m in &v.models { option value=(m) {} } }
        label.field { "Model" input type="text" name="model" list="ai-models" value=(m.model) maxlength="120"; small { "For questions and investigations." } }
        label.field { "Fast model" input type="text" name="fast_model" list="ai-models" value=(m.fast_model) maxlength="120"; small { "For short lookups and for the themes." } }
    }
}

/// *Model*: three lines and the test.
fn model_card(v: &AiView<'_>) -> Markup {
    let now = v.active.as_ref().unwrap_or(&v.stored);
    let typed = v.typed.as_ref().unwrap_or(&v.stored);
    let on = v.active.is_some();
    let set = on || !v.stored.preset.is_empty();
    let form = |fields, more| {
        (!v.from_env).then_some(LineForm {
            action: PAGE,
            fields,
            submit: "Save and check",
            more,
        })
    };
    let note = if v.from_env {
        "Set by the environment of the server"
    } else {
        ""
    };
    let server = html! {
        @if set {
            (provider(v, now))
            @if !now.base_url.is_empty() { br; span.muted { (now.base_url) } }
            @if !on { br; "Not in use: something is missing, the key for example." }
        } @else { span.muted { "Off" } }
    };
    let model = html! {
        @if set {
            (now.model)
            @if !now.fast_model.is_empty() && now.fast_model != now.model { br; span.muted { "Short lookups: " (now.fast_model) } }
        } @else { span.muted { "Not chosen" } }
    };
    let forget = html! {
        @if v.key_set { button.btn.ghost type="submit" name="action" value="forget" formnovalidate { "Remove the key" } }
    };
    let lines = [
        Line {
            note,
            form: form(server_fields(v, typed), html! {}),
            ..Line::shown("server", "Server", server)
        },
        Line {
            note,
            form: set.then(|| form(model_fields(v, typed), html! {})).flatten(),
            ..Line::shown("model", "Model", model)
        },
        Line {
            note: if v.from_env {
                note
            } else {
                "Stored encrypted, never shown again"
            },
            form: set
                .then(|| {
                    form(
                        html! {
                            input type="hidden" name="line" value="key";
                            label.field { "New key" input type="password" name="key" autocomplete="off" required; small { "It replaces the saved one, for this server." } }
                        },
                        forget,
                    )
                })
                .flatten(),
            // Off: nothing to replace, but a key kept can still be removed.
            action: html! {
                @if !set && v.key_set && !v.from_env {
                    form.inline method="post" action=(PAGE) { button.btn.ghost.sm type="submit" name="action" value="forget" { "Remove the key" } }
                }
            },
            ..Line::shown(
                "key",
                "Key",
                html! { @if v.key_set { "Saved" } @else { span.muted { "None" } } },
            )
        },
    ];
    let of = LinesOf {
        page: PAGE,
        open: v.open,
        errors: &v.errors,
    };
    html! {
        section.card.wide #ai aria-labelledby="ai-h" {
            (card_head("ai-h", "Model", None, html! {}))
            p.muted { "Anthropic, or any server that speaks the OpenAI format: LiteLLM, OpenRouter, Mistral, vLLM, Ollama." }
            (setting_lines(of, &lines))
            @if on {
                div.ai-test #test {
                    form.inline method="post" action={ (PAGE) "#test" } {
                        button.btn type="submit" name="action" value="test" { "Test the model" }
                    }
                    @if let Some(t) = &v.test {
                        p role="status" {
                            (state(&t.said, if t.ok { Tone::Better } else { Tone::Worse }))
                            " " span.muted.small { (crate::replay_story::when(t.at, v.tz)) }
                        }
                    }
                }
            }
        }
    }
}

/// "On in 2 of 3 projects", and what could not be read.
fn counted(all: &[AiProject], of: fn(&AiProject) -> Option<bool>) -> Markup {
    let on = all.iter().filter(|p| of(p) == Some(true)).count();
    let unread = all.iter().filter(|p| of(p).is_none()).count();
    let n = all.len() - unread;
    html! {
        @if n > 0 {
            @if on == 0 { "Off" @if n > 1 { " in every project" } }
            @else { "On in " (on) " of " (n) @if n == 1 { " project" } @else { " projects" } }
        }
        @if unread > 0 {
            @if n > 0 { ". " }
            (unread) @if unread == 1 { " project" } @else { " projects" } " could not be read now"
        }
    }
}

/// A choice of each project: a line that opens on one switch per project.
struct PerProject<'a> {
    key: &'a str,
    label: &'a str,
    about: Markup,
    /// After `/p/<id>`.
    route: &'a str,
    field: &'a str,
    of: fn(&AiProject) -> Option<bool>,
}

fn per_project(v: &AiView<'_>, c: &PerProject<'_>) -> Markup {
    let Some(all) = v.projects.as_deref() else {
        let row = SettingRow {
            label: c.label,
            value: html! { "The projects could not be read now. Try again." },
            note: "",
            action: html! {},
        };
        return setting_row(None, &row);
    };
    if v.open != Some(c.key) {
        return closed(PAGE, c.key, c.label, counted(all, c.of), "Choose");
    }
    let switch = |p: &AiProject, on| {
        let back = html! { input type="hidden" name="back" value="ai"; };
        let action = format!("/p/{}{}", crate::url_enc(&p.id), c.route);
        switch_form(
            &action,
            c.field,
            &format!("{} for {}", c.label, p.name),
            on,
            back,
        )
    };
    let lines: Vec<SettingRow<'_>> = all
        .iter()
        .map(|p| {
            let now = (c.of)(p);
            SettingRow {
                label: &p.name,
                value: html! {
                    @match now { Some(true) => "On", Some(false) => { span.muted { "Off" } } None => "Could not be read now. Try again." }
                },
                note: "",
                action: html! { @if let Some(on) = now { (switch(p, on)) } },
            }
        })
        .collect();
    opened(
        c.key,
        c.label,
        html! {
            p { (c.about) }
            @if lines.is_empty() { p.muted { "No project yet." } } @else { (setting_rows(&lines)) }
            p { a href=(PAGE) { "Close" } }
        },
    )
}

/// The AI page. The key is never shown, only whether one is stored.
pub fn ai_settings(v: &AiView<'_>) -> Markup {
    let on = v.active.is_some();
    let themes = PerProject {
        key: "themes",
        label: "Themes in Feedback",
        about: html! { "Once a day, the new texts that people wrote go to the fast model, which groups them. Each project decides, because these texts then leave this server." },
        route: "/feedback/themes",
        field: "on",
        of: |p| p.themes,
    };
    let personal = PerProject {
        key: "personal",
        label: "What one person did",
        about: html! { "Off: Ask counts people and never lists them. On: to answer a question, the model may receive the ids of people, their sessions, the pages they opened and the details of their events. Replays are never sent." },
        route: "/ask/privacy",
        field: "person_level",
        of: |p| p.personal,
    };
    layout(
        "AI",
        None,
        html! {
            (crate::page_head::admin_head(html! { "The model behind Ask. Your coding agent uses its own model: nothing here changes it." }))
            @if let Some(n) = v.notice { (flash(n)) }
            @if let Some(e) = v.error { p.alert role="alert" { (e) } }
            (model_card(v))
            section.card.wide aria-labelledby="ai-use-h" {
                (card_head("ai-use-h", "What it is used for", None, html! {}))
                p.muted { "Your coding agent uses its own model. Nothing here changes it." }
                dl.srows {
                    (setting_row(None, &SettingRow {
                        label: "Ask",
                        value: html! { @if on { "On" } @else { span.muted { "Off until a server is set" } } },
                        note: "Questions in your words, about a project",
                        action: html! {},
                    }))
                    (per_project(v, &themes))
                }
                p.muted.small {
                    "Each project may use " (compact(v.budget)) " tokens a day, and each person may ask 30 questions an hour. The themes use half of it at most."
                }
            }
            section.card.wide aria-labelledby="ai-read-h" {
                (card_head("ai-read-h", "What it may read", None, html! {}))
                p.muted { "Conversations are kept for 30 days." }
                dl.srows {
                    (setting_row(None, &SettingRow {
                        label: "Totals and definitions",
                        value: html! { "Always" },
                        note: "Without them it cannot answer",
                        action: html! {},
                    }))
                    (per_project(v, &personal))
                }
            }
        },
    )
}

#[cfg(test)]
#[path = "admin_ai_tests.rs"]
mod tests;
