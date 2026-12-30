//! The AI settings page. Moved out of ask.rs as is (#307).

use super::*;

pub(super) fn ai_view(state: &AppState, notice: Option<String>, error: Option<String>) -> Response {
    ai_render(state, notice, error, None)
}

/// The page after a refused save (v3 B6): its dialog open with the error
/// and what was typed (never the key).
fn ai_failed(state: &AppState, f: &AiForm, error: String) -> Response {
    ai_render(state, None, Some(error), Some(f))
}

/// The AI page; `typed`, the form just refused, replaces the stored values.
fn ai_render(
    state: &AppState,
    notice: Option<String>,
    error: Option<String>,
    typed: Option<&AiForm>,
) -> Response {
    let s = |k: &str| state.meta.setting(k).ok().flatten().unwrap_or_default();
    let t = |k: &str, v: fn(&AiForm) -> &str| match typed {
        Some(f) => v(f).trim().to_owned(),
        None => s(k),
    };
    let cfg = llm::config(state);
    html_page(
        if error.is_some() {
            StatusCode::BAD_REQUEST
        } else {
            StatusCode::OK
        },
        openlens_ui::ai_settings(&openlens_ui::AiView {
            from_env: cfg.as_ref().is_some_and(|c| c.source == "env"),
            active: cfg.as_ref().map(|c| {
                format!(
                    "{} · {} (fast: {})",
                    c.provider.name(),
                    c.model,
                    c.fast_model
                )
            }),
            preset: match typed {
                Some(f) => match f.preset.as_str() {
                    "" | "off" => String::new(),
                    p => p.to_owned(),
                },
                None => crate::llm_presets::detect(
                    &s("ai_preset"),
                    &s("ai_provider"),
                    &s("ai_base_url"),
                )
                .to_owned(),
            },
            presets: crate::llm_presets::PRESETS
                .iter()
                .map(|p| openlens_ui::AiPreset {
                    id: p.id,
                    label: p.label,
                    key_hint: p.key_hint,
                    key_url: p.key_url,
                })
                .collect(),
            models: s("ai_models").lines().map(str::to_owned).collect(),
            provider: t("ai_provider", |f| f.provider.as_str()),
            base_url: t("ai_base_url", |f| f.base_url.as_str()),
            model: t("ai_model", |f| f.model.as_str()),
            fast_model: t("ai_fast_model", |f| f.fast_model.as_str()),
            key_set: !s("ai_key").is_empty() || cfg.as_ref().is_some_and(llm::Config::has_key),
            budget: budget(),
            notice: notice.as_deref(),
            error: error.as_deref(),
            failed: typed.is_some(),
        }),
    )
}

/// `GET /settings/ai` (admins).
pub(crate) async fn ai_page(_: crate::access::Admin, State(state): State<AppState>) -> Response {
    ai_view(&state, None, None)
}

#[derive(Deserialize)]
pub(crate) struct AiForm {
    #[serde(default)]
    action: String,
    /// A preset id (#406), `custom` or `off`; empty: the older form.
    #[serde(default)]
    preset: String,
    /// The protocol, for `custom` (and the older form).
    #[serde(default)]
    provider: String,
    #[serde(default)]
    base_url: String,
    #[serde(default)]
    model: String,
    #[serde(default)]
    fast_model: String,
    /// Empty keeps the stored key for the same address; write-only.
    #[serde(default)]
    key: String,
}

/// `POST /settings/ai` (admins): save, test, or forget the key.
pub(crate) async fn ai_save(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(f): Form<AiForm>,
) -> Response {
    match f.action.as_str() {
        "test" => {
            let Some(cfg) = llm::config(&state) else {
                return ai_view(
                    &state,
                    None,
                    Some("Nothing to test: save a provider first.".into()),
                );
            };
            let body = llm::body(
                &cfg,
                &cfg.model,
                "Reply with the single word OK.",
                "",
                &[Msg::User("Test".into())],
                &[],
            );
            let c2 = cfg.clone();
            let t0 = Instant::now();
            match tokio::task::spawn_blocking(move || llm::send(&c2, &body, MODEL_TIME)).await {
                Ok(Ok(llm::Reply {
                    stopped: Some(s), ..
                })) => ai_view(
                    &state,
                    None,
                    Some(format!("The test failed: {}.", s.said())),
                ),
                Ok(Ok(r)) => ai_view(
                    &state,
                    Some(format!(
                        "It works: {} answered \"{}\" in {:.1} s ({} tokens).",
                        cfg.model,
                        r.text.trim().chars().take(40).collect::<String>(),
                        t0.elapsed().as_secs_f64(),
                        r.input_tokens + r.output_tokens
                    )),
                    None,
                ),
                Ok(Err(e)) => ai_view(&state, None, Some(format!("The test failed: {e}"))),
                Err(e) => ai_view(&state, None, Some(e.to_string())),
            }
        }
        "forget" => {
            if let Err(e) = state.meta.set_setting("ai_key", "") {
                return ai_view(&state, None, Some(not_saved(&e)));
            }
            crate::privacy::audit(&state, &headers, None, "ai.key_removed", "");
            ai_view(&state, Some("The key is removed.".into()), None)
        }
        _ if crate::llm_presets::preset(&f.preset).is_some() => {
            save_preset(&state, &headers, f).await
        }
        _ => {
            if f.preset == "off" {
                let off = [("ai_provider", ""), ("ai_preset", "")];
                if let Err(e) = state.meta.set_settings(&off) {
                    return ai_failed(&state, &f, not_saved(&e));
                }
                crate::privacy::audit(&state, &headers, None, "ai.settings", "off");
                return ai_view(&state, Some("Saved: AI is off.".into()), None);
            }
            let provider = match f.provider.as_str() {
                "" | "off" => "",
                "anthropic" => "anthropic",
                "openai-compatible" => "openai-compatible",
                _ => return ai_failed(&state, &f, "Pick a provider.".into()),
            };
            let base = f.base_url.trim();
            if !base.is_empty() && !(base.starts_with("https://") || base.starts_with("http://")) {
                return ai_failed(
                    &state,
                    &f,
                    "The base URL starts with https:// (or http:// for a server on this network)."
                        .into(),
                );
            }
            if provider == "openai-compatible" && (base.is_empty() || f.model.trim().is_empty()) {
                return ai_failed(
                    &state,
                    &f,
                    "An OpenAI-compatible server needs its base URL and a model.".into(),
                );
            }
            let cut = |v: &str| v.chars().take(300).collect::<String>();
            let (base, model, fast) = (cut(base), cut(f.model.trim()), cut(f.fast_model.trim()));
            let key = match key_for(&state, &f, provider, &base) {
                Ok(k) => k,
                Err(e) => return ai_failed(&state, &f, e),
            };
            let mut values = vec![
                ("ai_preset", if provider.is_empty() { "" } else { "custom" }),
                ("ai_provider", provider),
                ("ai_base_url", base.as_str()),
                ("ai_model", model.as_str()),
                ("ai_fast_model", fast.as_str()),
            ];
            // Off keeps the key, for the address it was given for.
            if !provider.is_empty() {
                values.push(("ai_key", key.sealed.as_str()));
            }
            if let Err(e) = state.meta.set_settings(&values) {
                return ai_failed(&state, &f, not_saved(&e));
            }
            crate::privacy::audit(
                &state,
                &headers,
                None,
                "ai.settings",
                &crate::audit_log::ai(provider, &model, &fast),
            );
            let said = if key.left_out && !provider.is_empty() {
                "Saved, without the previous key: it was for another address. Paste this server's key if it needs one."
            } else {
                "Saved."
            };
            ai_view(&state, Some(said.into()), None)
        }
    }
}

/// What a page says when the store refused a change; the log says why.
fn not_saved(err: &openlens_meta::MetaError) -> String {
    tracing::error!(%err, "AI settings not saved");
    "This could not be saved now. Nothing changed: try again.".into()
}

/// Where a key is sent: the address, with Anthropic's own when empty.
fn address<'a>(provider: &str, base: &'a str) -> &'a str {
    match base.trim().trim_end_matches('/') {
        "" if provider == "anthropic" => llm::ANTHROPIC,
        b => b,
    }
}

/// The key a save goes with.
struct Key {
    /// As stored; empty: none.
    sealed: String,
    plain: Option<String>,
    /// A key is stored, but for another address.
    left_out: bool,
}

/// The key to use at `base`: the one typed, else the stored one when it was
/// given for that same address. A key goes nowhere else.
fn key_for(state: &AppState, f: &AiForm, provider: &str, base: &str) -> Result<Key, String> {
    let typed = f.key.trim();
    if !typed.is_empty() {
        return Ok(Key {
            sealed: crate::secrets::seal(&state.data_dir, typed)?,
            plain: Some(typed.to_owned()),
            left_out: false,
        });
    }
    let stored = |k: &str| {
        state
            .meta
            .setting(k)
            .map(Option::unwrap_or_default)
            .map_err(|err| {
                tracing::error!(%err, "AI settings not read");
                "The stored settings could not be read now. Nothing changed: try again.".to_owned()
            })
    };
    let sealed = stored("ai_key")?;
    let (was, at) = (stored("ai_provider")?, stored("ai_base_url")?);
    if !sealed.is_empty() && address(&was, &at) == address(provider, base) {
        return Ok(Key {
            plain: crate::secrets::open(&state.data_dir, &sealed).ok(),
            sealed,
            left_out: false,
        });
    }
    Ok(Key {
        left_out: !sealed.is_empty(),
        sealed: String::new(),
        plain: None,
    })
}

/// The dialog sends the stored address and models back, also those it hides
/// for the provider picked. After a change of provider, forget those that
/// belong to the previous one.
fn forget_previous(state: &AppState, p: &crate::llm_presets::Preset, f: &mut AiForm) {
    let stored = |k: &str| state.meta.setting(k).ok().flatten().unwrap_or_default();
    let (provider, base) = (stored("ai_provider"), stored("ai_base_url"));
    if crate::llm_presets::detect(&stored("ai_preset"), &provider, &base) == p.id {
        return;
    }
    let typed = address("", &f.base_url);
    // The dialog shows the address for Ollama only: elsewhere, one that did
    // not change was not meant.
    let previous = !typed.is_empty()
        && typed == address("", &base)
        && (p.id != "ollama"
            || crate::llm_presets::PRESETS
                .iter()
                .any(|q| q.id != p.id && q.base == typed));
    if previous {
        f.base_url.clear();
    }
    let new = match f.base_url.trim() {
        "" => p.base,
        b => b,
    };
    if address(&provider, &base) != address(p.protocol.name(), new) {
        for (typed, key) in [
            (&mut f.model, "ai_model"),
            (&mut f.fast_model, "ai_fast_model"),
        ] {
            if typed.trim() == stored(key) {
                typed.clear();
            }
        }
    }
}

/// Save a provider preset (#406): fill the protocol and address, check the
/// key by listing the models, and pick the main and fast models from that
/// list (the form's model fields, when filled, win).
async fn save_preset(state: &AppState, headers: &HeaderMap, mut f: AiForm) -> Response {
    let Some(p) = crate::llm_presets::preset(&f.preset) else {
        return ai_failed(state, &f, "Pick a provider.".into());
    };
    forget_previous(state, p, &mut f);
    let base = match f.base_url.trim() {
        "" => p.base.to_owned(),
        b if b.starts_with("https://") || b.starts_with("http://") => b.to_owned(),
        _ => {
            return ai_failed(
                state,
                &f,
                "The base URL starts with https:// (or http:// for a server on this network)."
                    .into(),
            );
        }
    };
    let key = match key_for(state, &f, p.protocol.name(), &base) {
        Ok(k) => k,
        Err(e) => return ai_failed(state, &f, e),
    };
    if key.plain.is_none() && p.id != "ollama" {
        return ai_failed(
            state,
            &f,
            format!("Paste the {} API key ({}).", p.label, p.key_hint),
        );
    }
    let (protocol, b2, k2) = (p.protocol, base.clone(), key.plain.clone());
    let listed = tokio::task::spawn_blocking(move || {
        crate::llm_presets::list_models(protocol, &b2, k2.as_deref())
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    let (ids, check) = match listed {
        Ok(ids) => (ids, None),
        Err(e) => (Vec::new(), Some(e)),
    };
    let (mut main, mut fast) = if ids.is_empty() {
        (p.fallback.0.to_owned(), p.fallback.1.to_owned())
    } else {
        crate::llm_presets::pick(p, &ids)
    };
    if !f.model.trim().is_empty() {
        main = f.model.trim().chars().take(120).collect();
    }
    if !f.fast_model.trim().is_empty() {
        fast = f.fast_model.trim().chars().take(120).collect();
    }
    let models: Vec<&str> = ids.iter().take(300).map(String::as_str).collect();
    let models = models.join("\n");
    let values = [
        ("ai_preset", p.id),
        ("ai_provider", p.protocol.name()),
        ("ai_base_url", base.as_str()),
        ("ai_model", main.as_str()),
        ("ai_fast_model", fast.as_str()),
        ("ai_models", models.as_str()),
        ("ai_key", key.sealed.as_str()),
    ];
    if let Err(e) = state.meta.set_settings(&values) {
        return ai_failed(state, &f, not_saved(&e));
    }
    crate::privacy::audit(
        state,
        headers,
        None,
        "ai.settings",
        &crate::audit_log::ai(p.id, &main, &fast),
    );
    match check {
        None => ai_view(
            state,
            Some(format!(
                "Connected: {}, model {main}, fast model {fast}.",
                p.label
            )),
            None,
        ),
        Some(e) => ai_view(
            state,
            None,
            Some(format!(
                "Saved with the default models ({main}, {fast}), but the check failed: {e}."
            )),
        ),
    }
}

#[derive(Deserialize)]
pub(crate) struct PrivacyForm {
    #[serde(default)]
    person_level: Option<String>,
}

/// `POST /p/{id}/ask/privacy` (admins): allow person-level detail or not.
pub(crate) async fn privacy(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(f): Form<PrivacyForm>,
) -> Response {
    let on = f.person_level.is_some();
    if let Err(e) =
        state
            .meta
            .set_project_setting(&id, "ai_person_level", if on { "on" } else { "" })
    {
        return store_failed("Not saved", &not_saved(&e));
    }
    crate::privacy::audit(
        &state,
        &headers,
        Some(&id),
        "ai.person_level",
        if on { "on" } else { "off" },
    );
    Redirect::to(&format!("/p/{id}/ask")).into_response()
}
