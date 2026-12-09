use super::*;

/// `new`, checked to be saved. `efforts` gives the levels a bot of a tool and model can have
/// (`Engine::efforts`); it is asked only when an effort is set.
pub(super) fn checked_bot(new: NewBot, efforts: impl FnOnce(Provider, Option<&str>) -> Efforts) -> Result<NewBot> {
    let display_name = new.display_name.trim().to_string();
    if display_name.is_empty() {
        return Err(Refusal::NameRequired.into());
    }
    if adapter_for(new.provider).is_none() {
        return Err(Refusal::ProviderUnavailable(new.provider.as_str().into()).into());
    }
    if let Some(model) = new.model.as_deref().map(str::trim).filter(|m| !m.is_empty()) {
        if new.provider == Provider::Opencode && !names_its_provider(model) {
            return Err(Refusal::ModelFormat(model.to_string()).into());
        }
    }
    let effort = new.effort.as_deref().map(str::trim).filter(|e| !e.is_empty()).map(str::to_string);
    if let Some(effort) = &effort {
        let Efforts { model, levels } = efforts(new.provider, new.model.as_deref());
        let provider = new.provider.as_str().to_string();
        if levels.is_empty() {
            return Err(Refusal::EffortNotOffered { provider, model }.into());
        }
        if !levels.contains(&effort.as_str()) {
            let levels = levels.join(", ");
            return Err(Refusal::EffortUnknown { provider, model, effort: effort.clone(), levels }.into());
        }
    }
    Ok(NewBot { display_name, effort, ..new })
}

fn names_its_provider(model: &str) -> bool {
    model.split_once('/').is_some_and(|(provider, name)| !provider.trim().is_empty() && !name.trim().is_empty())
}

impl Engine {
    /// The coding tools' own lists of models, which give the effort levels a bot's model takes (`efforts`). Until they
    /// are set, each tool's fixed levels stand.
    pub fn set_model_lists(&self, lists: ModelLists) {
        *self.inner.model_lists.write().unwrap() = Some(Arc::new(lists));
    }

    /// The effort levels a bot of `provider` with `model` (none: the tool's default) can have: its model's own, from
    /// the tool's list of models, when it can be read and names the model; else the tool's fixed levels. Reading
    /// Codex's list runs `codex debug models`, found on the engine's command PATH, at most every few minutes.
    pub fn efforts(&self, provider: Provider, model: Option<&str>) -> Efforts {
        let lists = self.inner.model_lists.read().unwrap().clone();
        let list = lists.and_then(|lists| {
            let path = self.command_path().or_else(|| std::env::var_os("PATH")).unwrap_or_default();
            lists.list(provider, &path)
        });
        efforts_in(provider, model, list.as_ref())
    }

    /// `bot` as it starts: without an effort its model no longer takes, its tool updated since it was saved, which
    /// would stop it starting. It starts on its CLI's own setting instead, and the log says why.
    pub(super) async fn with_effort_its_model_takes(&self, bot: Bot) -> Bot {
        let Some(effort) = bot.effort.clone() else { return bot };
        let (engine, provider, model) = (self.clone(), bot.provider, bot.model.clone());
        // Reading Codex's list runs `codex debug models`, so it stays off the async workers.
        let offered = tokio::task::spawn_blocking(move || engine.efforts(provider, model.as_deref())).await;
        let Ok(Efforts { model, levels }) = offered else { return bot };
        if levels.contains(&effort.as_str()) {
            return bot;
        }
        let model = model.as_deref().unwrap_or("its default model");
        tracing::warn!(bot = %bot.handle, effort, model, levels = %levels.join(", "), "the bot's model no longer takes its effort; it starts on its CLI's own setting");
        Bot { effort: None, ..bot }
    }

    pub fn update_bot(&self, bot_id: &str, edit: NewBot) -> Result<Bot> {
        self.store.require_active()?;
        let edit = checked_bot(edit, |provider, model| self.efforts(provider, model))?;
        let edit = NewBot { skill_ids: self.checked_skill_ids(&edit.skill_ids)?, ..edit };
        let before = self.store.get_bot(bot_id)?;
        let bot = self.store.update_bot(bot_id, &edit)?.ok_or_else(|| Refusal::BotNotFound(bot_id.into()))?;
        let model = |bot: &Bot| bot.model.as_deref().map(str::trim).filter(|m| !m.is_empty()).map(str::to_string);
        let new_model = before.is_some_and(|before| before.provider == bot.provider && model(&before) != model(&bot));
        if new_model && adapter_for(bot.provider).is_some_and(|adapter| adapter.keeps_its_model_on_resume()) {
            self.store.forget_cli_sessions(&bot.id)?;
            tracing::info!(bot = %bot.handle, "a new model: the bot's sessions start new conversations");
        }
        tracing::info!(bot = %bot.handle, config_version = bot.config_version, provider = bot.provider.as_str(), "bot edited");
        Ok(bot)
    }

    pub async fn delete_bot(&self, bot_id: &str) -> Result<PathBuf> {
        if self.inner.live.lock().await.values().any(|l| l.bot_id == bot_id && l.status == BotStatus::Starting) {
            return Err(Refusal::BotStarting.into());
        }
        for session in self.store.sessions_of(bot_id)? {
            if let Some((run, key)) = self.store.orchestration_of_session(&session.id)? {
                let direct = key
                    .as_ref()
                    .is_none_or(|key| run.tasks.iter().any(|t| t.spec.key == *key && t.workflow_run_id.is_none()));
                if direct && run.status == crate::orchestration::Status::Active {
                    self.cancel_orchestration(&run.id, key.as_deref()).await?;
                }
            }
        }
        let (bot, numbers, states, cancelled) = {
            let mut live = self.inner.live.lock().await;
            if live.values().any(|l| l.bot_id == bot_id && l.status == BotStatus::Starting) {
                return Err(Refusal::BotStarting.into());
            }
            let numbers: HashMap<String, i64> =
                self.store.sessions_of(bot_id)?.into_iter().map(|s| (s.id, s.number)).collect();
            let (bot, cancelled) = self.store.delete_bot(bot_id)?.ok_or_else(|| Refusal::BotNotFound(bot_id.into()))?;
            let sessions: Vec<String> =
                live.iter().filter(|(_, l)| l.bot_id == bot_id).map(|(id, _)| id.clone()).collect();
            let states: Vec<(i64, Live)> = sessions
                .iter()
                .filter_map(|id| Some((numbers.get(id).copied().unwrap_or(0), live.remove(id)?)))
                .collect();
            (bot, numbers, states, cancelled)
        };
        self.pause_runs_missing_a_session(Some(&bot.handle));
        self.inner.shown.lock().unwrap().remove(bot_id);
        self.inner.shown_sessions.lock().unwrap().retain(|_, (b, _)| b != bot_id);
        self.inner.start_locks.lock().unwrap().remove(bot_id);
        self.inner.written.lock().unwrap().remove(bot_id);
        let mut sessions: Vec<(String, i64)> = numbers.into_iter().collect();
        sessions.sort_by_key(|(_, number)| *number);
        for (session_id, _) in sessions {
            self.emit(UiEvent::SessionRemoved { session_id, bot_id: bot.id.clone(), thread_ids: Vec::new() });
        }
        for message in cancelled {
            self.emit(UiEvent::MessageUpdated { message });
        }
        for (session, state) in &states {
            if let Some(flight) = state.in_flight.as_ref().or(state.limited_turn.as_ref()).filter(|f| !f.follow_up) {
                match self.store.set_message_status(&flight.message_id, MessageStatus::Cancelled) {
                    Ok(message) => self.emit(UiEvent::MessageUpdated { message }),
                    Err(e) if removed_with_its_conversation(&e) => {
                        tracing::info!(bot = %bot.handle, session, message_id = %flight.message_id, "the message was removed with its conversation")
                    }
                    Err(e) => {
                        tracing::error!(bot = %bot.handle, session, message_id = %flight.message_id, error = %e, "could not cancel the deleted bot's message")
                    }
                }
            }
            if let Some(rt) = &state.rt {
                if let Err(e) = self.inner.runtime.stop_bot(rt).await {
                    tracing::warn!(bot = %bot.handle, session, error = %e, "could not close the deleted bot's terminal");
                }
            }
        }
        tracing::info!(bot = %bot.handle, "bot deleted");
        self.bot_directory(&bot)
    }
}
