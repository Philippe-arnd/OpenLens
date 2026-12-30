//! The AI settings page. Moved out of ask.rs as is (#307).

use super::*;

/// What the page shows besides what is stored.
#[derive(Default)]
struct Shown<'a> {
    notice: Option<String>,
    error: Option<String>,
    /// The form just refused, and why.
    refused: Option<(&'a AiForm, String)>,
    test: Option<openlens_ui::AiTest>,
    /// `?edit=`: the line to open.
    open: Option<&'a str>,
}

/// The page with what was just done, or why not.
fn ai_view(state: &AppState, tz: &str, notice: Option<String>, error: Option<String>) -> Response {
    let shown = Shown {
        notice,
        error,
        ..Shown::default()
    };
    ai_render(state, tz, shown)
}

/// The page after a refused save (v3 B6): its line open with the error
/// and what was typed (never the key).
fn ai_failed(state: &AppState, tz: &str, f: &AiForm, error: String) -> Response {
    let shown = Shown {
        refused: Some((f, error)),
        ..Shown::default()
    };
    ai_render(state, tz, shown)
}

/// The two choices of every project (#1127, D-021), each `None` when it
/// could not be read.
fn choices(state: &AppState) -> Option<Vec<openlens_ui::AiProject>> {
    let read = |id: &str| {
        let kept = state.meta.project_setting(id, "ai_person_level");
        kept.ok().map(|v| v.as_deref() == Some("on"))
    };
    let all = state.meta.projects().ok()?;
    let row = |p: openlens_meta::Project| openlens_ui::AiProject {
        themes: openlens_engine::feedback_themes::switched(&state.meta, &p.id).ok(),
        personal: read(&p.id),
        id: p.id,
        name: p.name,
    };
    Some(all.into_iter().map(row).collect())
}

/// The AI page.
fn ai_render(state: &AppState, tz: &str, shown: Shown<'_>) -> Response {
    let s = |k: &str| state.meta.setting(k).ok().flatten().unwrap_or_default();
    let cfg = llm::config(state);
    let from_env = cfg.as_ref().is_some_and(|c| c.source == "env");
    let (preset, provider, base_url) = (s("ai_preset"), s("ai_provider"), s("ai_base_url"));
    let stored = openlens_ui::AiModel {
        preset: crate::llm_presets::detect(&preset, &provider, &base_url).to_owned(),
        provider,
        base_url,
        model: s("ai_model"),
        fast_model: s("ai_fast_model"),
    };
    let typed = shown.refused.as_ref().map(|(f, _)| {
        let cut = |v: &str| v.trim().to_owned();
        openlens_ui::AiModel {
            preset: match f.preset.as_str() {
                "" | "off" => String::new(),
                p => p.to_owned(),
            },
            provider: cut(&f.provider),
            base_url: cut(&f.base_url),
            model: cut(&f.model),
            fast_model: cut(&f.fast_model),
        }
    });
    let active = cfg.as_ref().map(|c| openlens_ui::AiModel {
        preset: if from_env {
            String::new()
        } else {
            stored.preset.clone()
        },
        provider: c.provider.name().to_owned(),
        base_url: if from_env {
            String::new()
        } else {
            stored.base_url.clone()
        },
        model: c.model.clone(),
        fast_model: c.fast_model.clone(),
    });
    let open = match &shown.refused {
        // Without a server, only its own line has a form to show the error in.
        Some((f, _)) if !stored.preset.is_empty() && matches!(f.line.as_str(), "model" | "key") => {
            Some(f.line.as_str())
        }
        Some(_) => Some("server"),
        None => shown.open,
    };
    let errors = match &shown.refused {
        Some((_, e)) => openlens_ui::FormErrors::form(e),
        None => openlens_ui::FormErrors::new(),
    };
    let failed = shown.error.is_some()
        || shown.refused.is_some()
        || shown.test.as_ref().is_some_and(|t| !t.ok);
    html_page(
        if failed {
            StatusCode::BAD_REQUEST
        } else {
            StatusCode::OK
        },
        openlens_ui::ai_settings(&openlens_ui::AiView {
            from_env,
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
            active,
            stored,
            typed,
            key_set: !s("ai_key").is_empty() || cfg.as_ref().is_some_and(llm::Config::has_key),
            budget: budget(),
            projects: choices(state),
            open,
            test: shown.test,
            notice: shown.notice.as_deref(),
            error: shown.error.as_deref(),
            errors,
            tz,
        }),
    )
}

#[derive(Deserialize, Default)]
pub(crate) struct AiQuery {
    #[serde(default)]
    edit: Option<String>,
}

/// `GET /settings/ai[?edit=<line>]` (admins).
pub(crate) async fn ai_page(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Query(q): axum::extract::Query<AiQuery>,
) -> Response {
    let shown = Shown {
        open: q.edit.as_deref(),
        ..Shown::default()
    };
    ai_render(&state, &auth::tz_for(&state, &headers), shown)
}

#[derive(Deserialize)]
pub(crate) struct AiForm {
    #[serde(default)]
    action: String,
    /// The line of the page it comes from: `server`, `model` or `key`. What
    /// the line does not show is taken from what is stored ([`complete`]).
    #[serde(default)]
    line: String,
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
    Form(mut f): Form<AiForm>,
) -> Response {
    let tz = auth::tz_for(&state, &headers);
    let tz = tz.as_str();
    if let Err(e) = complete(&state, &mut f) {
        return ai_failed(&state, tz, &f, e);
    }
    match f.action.as_str() {
        "test" => {
            let test = tested(&state).await;
            let shown = Shown {
                test: Some(test),
                ..Shown::default()
            };
            ai_render(&state, tz, shown)
        }
        "forget" => {
            if let Err(e) = state.meta.set_setting("ai_key", "") {
                return ai_view(&state, tz, None, Some(not_saved(&e)));
            }
            crate::privacy::audit(&state, &headers, None, "ai.key_removed", "");
            ai_view(&state, tz, Some("The key is removed.".into()), None)
        }
        _ if crate::llm_presets::preset(&f.preset).is_some() => {
            save_preset(&state, &headers, tz, f).await
        }
        _ => {
            if f.preset == "off" {
                let off = [("ai_provider", ""), ("ai_preset", "")];
                if let Err(e) = state.meta.set_settings(&off) {
                    return ai_failed(&state, tz, &f, not_saved(&e));
                }
                crate::privacy::audit(&state, &headers, None, "ai.settings", "off");
                return ai_view(&state, tz, Some("Saved: AI is off.".into()), None);
            }
            let provider = match f.provider.as_str() {
                "" | "off" => "",
                "anthropic" => "anthropic",
                "openai-compatible" => "openai-compatible",
                _ => return ai_failed(&state, tz, &f, "Pick a provider.".into()),
            };
            let base = f.base_url.trim();
            if !base.is_empty() && !(base.starts_with("https://") || base.starts_with("http://")) {
                return ai_failed(
                    &state,
                    tz,
                    &f,
                    "The base URL starts with https:// (or http:// for a server on this network)."
                        .into(),
                );
            }
            if provider == "openai-compatible" && (base.is_empty() || f.model.trim().is_empty()) {
                return ai_failed(
                    &state,
                    tz,
                    &f,
                    "An OpenAI-compatible server needs its base URL and a model.".into(),
                );
            }
            let cut = |v: &str| v.chars().take(300).collect::<String>();
            let (base, model, fast) = (cut(base), cut(f.model.trim()), cut(f.fast_model.trim()));
            let key = match key_for(&state, &f, provider, &base) {
                Ok(k) => k,
                Err(e) => return ai_failed(&state, tz, &f, e),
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
                return ai_failed(&state, tz, &f, not_saved(&e));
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
            ai_view(&state, tz, Some(said.into()), None)
        }
    }
}

/// One short request to the model that is saved.
async fn tested(state: &AppState) -> openlens_ui::AiTest {
    let result = |ok, said| openlens_ui::AiTest {
        ok,
        said,
        at: chrono::Utc::now(),
    };
    let Some(cfg) = llm::config(state) else {
        return result(false, "Nothing to test: save a server first.".to_owned());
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
    let why = match tokio::task::spawn_blocking(move || llm::send(&c2, &body, MODEL_TIME)).await {
        Ok(Ok(llm::Reply {
            stopped: Some(s), ..
        })) => format!("{}.", s.said()),
        Ok(Ok(r)) => {
            let said = format!(
                "It works: {} answered \"{}\" in {:.1} s ({} tokens).",
                cfg.model,
                r.text.trim().chars().take(40).collect::<String>(),
                t0.elapsed().as_secs_f64(),
                r.input_tokens + r.output_tokens
            );
            return result(true, said);
        }
        Ok(Err(e)) => e,
        Err(e) => e.to_string(),
    };
    result(false, format!("The test failed: {why}"))
}

/// Fill what the line of `f` does not show from what is stored: the lines
/// *Model* and *Key* never say an address, so a key typed there, or the one
/// stored, goes to the server that is saved.
fn complete(state: &AppState, f: &mut AiForm) -> Result<(), String> {
    if !matches!(f.line.as_str(), "server" | "model" | "key") || f.action == "forget" {
        return Ok(());
    }
    let stored = |k: &str| {
        let kept = state.meta.setting(k).map_err(|e| not_saved(&e))?;
        Ok::<_, String>(kept.unwrap_or_default())
    };
    let (provider, base) = (stored("ai_provider")?, stored("ai_base_url")?);
    if f.line == "server" {
        // The fast model of another server means nothing there; a preset
        // sorts this out itself ([`forget_previous`]).
        let same = address(&provider, &base) == address(&f.provider, &f.base_url);
        if same || f.preset != "custom" {
            f.fast_model = stored("ai_fast_model")?;
        }
        return Ok(());
    }
    if f.line == "key" {
        f.fast_model = stored("ai_fast_model")?;
    }
    (f.provider, f.base_url) = (provider, base);
    f.preset = crate::llm_presets::detect(&stored("ai_preset")?, &f.provider, &f.base_url).into();
    if f.preset.is_empty() {
        return Err("Set the server first.".into());
    }
    if f.line == "key" {
        f.model = stored("ai_model")?;
        if f.key.trim().is_empty() {
            return Err("Paste the new key.".into());
        }
    }
    Ok(())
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
async fn save_preset(state: &AppState, headers: &HeaderMap, tz: &str, mut f: AiForm) -> Response {
    let Some(p) = crate::llm_presets::preset(&f.preset) else {
        return ai_failed(state, tz, &f, "Pick a provider.".into());
    };
    forget_previous(state, p, &mut f);
    let base = match f.base_url.trim() {
        "" => p.base.to_owned(),
        b if b.starts_with("https://") || b.starts_with("http://") => b.to_owned(),
        _ => {
            return ai_failed(
                state,
                tz,
                &f,
                "The base URL starts with https:// (or http:// for a server on this network)."
                    .into(),
            );
        }
    };
    let key = match key_for(state, &f, p.protocol.name(), &base) {
        Ok(k) => k,
        Err(e) => return ai_failed(state, tz, &f, e),
    };
    if key.plain.is_none() && p.id != "ollama" {
        return ai_failed(
            state,
            tz,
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
        return ai_failed(state, tz, &f, not_saved(&e));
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
            tz,
            Some(format!(
                "Connected: {}, model {main}, fast model {fast}.",
                p.label
            )),
            None,
        ),
        Some(e) => ai_view(
            state,
            tz,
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
    /// `ai`: posted from the AI page, which it returns to (#1426).
    #[serde(default)]
    back: String,
}

/// `POST /p/{id}/ask/privacy` (admins): allow person-level detail or not.
pub(crate) async fn privacy(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(f): Form<PrivacyForm>,
) -> Response {
    // The box of the Ask page sends nothing when it is not ticked; the switch
    // of the AI page says `off`.
    let on = f.person_level.is_some_and(|v| v != "off");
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
    if f.back == "ai" {
        return Redirect::to("/settings/ai?edit=personal#line-personal").into_response();
    }
    Redirect::to(&format!("/p/{id}/ask")).into_response()
}
