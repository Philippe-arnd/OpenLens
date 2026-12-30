//! The AI page of the administration.

use super::*;

/// Settings → AI (#244).
pub struct AiView<'a> {
    /// Env vars set it (the form is read-only then).
    pub from_env: bool,
    /// The preset the stored settings match (`custom`, or empty when off).
    pub preset: String,
    /// The presets offered (#406).
    pub presets: Vec<AiPreset>,
    /// The models the provider listed at the last save.
    pub models: Vec<String>,
    /// What runs now.
    pub active: Option<String>,
    /// Stored values.
    pub provider: String,
    /// Stored base URL.
    pub base_url: String,
    /// Stored model.
    pub model: String,
    /// Stored fast model.
    pub fast_model: String,
    /// A key is stored (never shown).
    pub key_set: bool,
    /// Daily tokens per project.
    pub budget: i64,
    /// Notice.
    pub notice: Option<&'a str>,
    /// Error.
    pub error: Option<&'a str>,
    /// The save just failed (v3 B6): the dialog comes back open with the
    /// error inside, the values above being what was typed (never the key).
    pub failed: bool,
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

/// How the key and the token budget are handled, under the AI form.
fn ai_terms(budget: i64) -> Markup {
    html! {
        "The key is stored encrypted and never shown again; it only travels in a header to the provider. Each project may use " (compact(budget)) " tokens a day (" code { "OPENLENS_LLM_DAILY_TOKENS" } "), and each person 30 questions an hour. Feedback themes, when a project's admin turns them on, use half of it at most. See docs/ai.md for LiteLLM and Ollama."
    }
}

/// The AI settings page: the model as values, edited in a dialog (v3
/// B6); the key is never shown, only whether one is stored.
pub fn ai_settings(v: &AiView<'_>) -> Markup {
    use crate::components::{ActionDialog, Edit, summary_card};
    let provider = match v.preset.as_str() {
        "" => "Off".to_owned(),
        "custom" => format!(
            "Custom ({})",
            if v.provider == "anthropic" {
                "Anthropic Messages"
            } else {
                "OpenAI Chat Completions"
            }
        ),
        id => v
            .presets
            .iter()
            .find(|p| p.id == id)
            .map_or_else(|| id.to_owned(), |p| p.label.to_owned()),
    };
    let models = html! {
        @if v.model.is_empty() { span.muted { "Picked from the provider's list" } }
        @else { (v.model) " · fast: " (if v.fast_model.is_empty() { v.model.as_str() } else { v.fast_model.as_str() }) }
    };
    let rows = [
        ("Now", html! { (v.active.as_deref().unwrap_or("off")) }),
        ("Provider", html! { (provider) }),
        ("Models", models),
        (
            "API key",
            html! { @if v.key_set { "Stored" } @else { span.muted { "None" } } },
        ),
    ];
    // The provider stays a select: there are more presets than a
    // segmented control holds. The key hint follows the chosen preset
    // through :has() on `.ai-form` (no JavaScript).
    let edit = Edit {
        dialog: ActionDialog {
            id: "ai-edit",
            icon: "edit",
            label: "Edit the model",
            action: "/settings/ai",
            submit: "Save and check",
            note: html! { (ai_terms(v.budget)) },
            open: v.failed,
        },
        fields: html! {
            @if v.failed { @if let Some(e) = v.error { p.alert role="alert" { (e) } } }
            div.ai-form {
                div.form-grid {
                    label.field { "Provider"
                        select name="preset" {
                            option value="off" selected[v.preset.is_empty()] { "off" }
                            @for p in &v.presets {
                                option value=(p.id) selected[v.preset == p.id] { (p.label) }
                            }
                            option value="custom" selected[v.preset == "custom"] { "Custom (any OpenAI-compatible server, Azure, LiteLLM, vLLM…)" }
                        }
                        small { "Off: Ask is turned off." }
                    }
                    label.field { "API key"
                        input type="password" name="key" autocomplete="off" placeholder=(if v.key_set { "stored for this address (empty keeps it)" } else { "paste it here" });
                        small.key-help {
                            @for p in &v.presets {
                                span class={ "for-" (p.id) } { (p.label) " keys look like " code { (p.key_hint) } " · " a href=(p.key_url) rel="noopener" target="_blank" { "get one" } }
                            }
                        }
                    }
                    div.custom-only {
                        label.field { "Protocol"
                            select name="provider" {
                                option value="openai-compatible" selected[v.provider != "anthropic"] { "OpenAI Chat Completions" }
                                option value="anthropic" selected[v.provider == "anthropic"] { "Anthropic Messages" }
                            }
                            small { "What the server speaks." }
                        }
                    }
                    div.url-field {
                        label.field { "Base URL"
                            input type="url" name="base_url" value=(v.base_url) placeholder="empty: the preset's address · http://ollama:11434/v1 · http://litellm:4000/v1" maxlength="300";
                            small { "Empty: the preset's address." }
                        }
                    }
                }
                details.models open[v.preset == "custom"] {
                    summary { "Models" @if !v.model.is_empty() { " · " (v.model) " / " (if v.fast_model.is_empty() { v.model.as_str() } else { v.fast_model.as_str() }) } }
                    datalist id="ai-models" { @for m in &v.models { option value=(m) {} } }
                    div.form-grid {
                        label.field { "Model" input type="text" name="model" list="ai-models" value=(v.model) placeholder="picked from the provider's list" maxlength="120"; small { "For questions and investigations." } }
                        label.field { "Fast model" input type="text" name="fast_model" list="ai-models" value=(v.fast_model) placeholder="for short lookups" maxlength="120"; small { "For short lookups." } }
                    }
                }
            }
        },
        more: html! {
            @if v.key_set { button.btn.ghost type="submit" name="action" value="forget" formnovalidate { "Remove the key" } }
        },
    };
    layout(
        "AI",
        None,
        html! {
            (crate::components::page_header("AI",
                html! { "The model behind Ask. One setting covers every mode: Anthropic, or any server that speaks the OpenAI Chat Completions API (OpenAI, a LiteLLM proxy, OpenRouter, Azure OpenAI, Mistral, vLLM, a local Ollama)." },
                html! {}))
            @if let Some(n) = v.notice { (crate::components::flash(n)) }
            @if !v.failed { @if let Some(e) = v.error { p.alert role="alert" { (e) } } }
            @if v.from_env {
                section.card.wide {
                    h2.violet { (icon("spark")) "Model" }
                    p { "Now: " strong { (v.active.as_deref().unwrap_or("off")) } }
                    p.muted { "Set by the " code { "OPENLENS_LLM_*" } " environment variables, which win over this page." }
                    p.muted.small { (ai_terms(v.budget)) }
                }
            } @else {
                (summary_card("ai", "spark", "Model", &rows, Some(&edit)))
                // Test reads what is saved: one short request to the
                // provider to check the key.
                form.inline method="post" action="/settings/ai" {
                    button.btn type="submit" name="action" value="test" { "Test the saved model" }
                }
            }
        },
    )
}
