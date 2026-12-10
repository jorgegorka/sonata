//! The effort levels a bot's model accepts, from its coding tool's own list of models: Codex's catalog, as `codex
//! debug models` prints it, and Grok's models cache, `~/.grok/models_cache.json`. Claude Code has no list per model.
//! When a list can't be read, or doesn't name the model, the tool's fixed levels (`provider::effort_levels`) stand,
//! and why is logged: a list never stops a bot from being saved or started.
//!
//! Of each list only the models' names, their levels and what tells the default are read. Of Codex's own
//! configuration only the `model` key is read, from `CODEX_HOME/config.toml` (default: `~/.codex/config.toml`). Grok's
//! cache can hold keys: they are skipped as it is parsed, and no parser error of it is logged, since one can quote it.
use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::engine::git::{bounded, Stopped};
use crate::model::Provider;
use crate::provider::effort_levels;

/// How long a list read stays: a tool updated meanwhile is read anew after it.
const FRESH_FOR: Duration = Duration::from_secs(300);
/// How long `codex debug models` may take: it may refresh its catalog first.
const CODEX_LIMIT: Duration = Duration::from_secs(5);

/// A tool's own list of models, as far as effort goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelList {
    /// Each model, by the name a bot gives it, with the levels it accepts: Sonata's names, lowest first.
    models: Vec<(String, Vec<&'static str>)>,
    /// The model the tool starts with when a bot names none, when the list or the tool's settings tell it.
    default: Option<String>,
}

impl ModelList {
    fn levels_of(&self, model: &str) -> Option<Vec<&'static str>> {
        self.models.iter().find(|(name, _)| name == model).map(|(_, levels)| levels.clone())
    }

    /// The levels any listed model accepts, lowest first.
    fn union(&self, provider: Provider) -> Vec<&'static str> {
        known(provider, self.models.iter().flat_map(|(_, levels)| levels.iter().copied()))
    }
}

/// Of `listed`, the levels `provider`'s CLI takes, by Sonata's names and in its order: lowest first.
fn known<'a>(provider: Provider, listed: impl IntoIterator<Item = &'a str>) -> Vec<&'static str> {
    let listed: Vec<&str> = listed.into_iter().collect();
    effort_levels(provider).iter().copied().filter(|level| listed.contains(level)).collect()
}

#[derive(Deserialize)]
struct CodexCatalog {
    models: Vec<CodexModel>,
}

#[derive(Deserialize)]
struct CodexModel {
    slug: String,
    #[serde(default)]
    supported_reasoning_levels: Option<Vec<CodexLevel>>,
    #[serde(default)]
    visibility: Option<String>,
    #[serde(default)]
    priority: Option<i64>,
}

#[derive(Deserialize)]
struct CodexLevel {
    effort: String,
}

/// Of Codex's configuration, the model it starts with; every other key is skipped.
#[derive(Deserialize)]
struct CodexConfig {
    model: Option<String>,
}

/// Codex's catalog, as `codex debug models` prints it. Codex starts with the model its configuration `config` (the
/// text of `config.toml`) names; else with the first by priority that its model picker shows, or the first of all
/// when it shows none (Codex 0.175.0's `mark_default_by_picker_visibility`).
pub fn codex_list(catalog: &str, config: Option<&str>) -> Result<ModelList, String> {
    let catalog: CodexCatalog =
        serde_json::from_str(catalog).map_err(|e| format!("its catalog is not in the format Sonata reads: {e}"))?;
    let mut models = catalog.models;
    if models.is_empty() {
        return Err("its catalog lists no model".into());
    }
    models.sort_by_key(|m| m.priority.unwrap_or(i64::MAX));
    let configured = config
        .and_then(|text| toml::from_str::<CodexConfig>(text).ok()?.model)
        .map(|model| model.trim().to_string())
        .filter(|model| !model.is_empty());
    let shown = models.iter().find(|m| m.visibility.as_deref() == Some("list")).or(models.first());
    let default = configured.or_else(|| shown.map(|m| m.slug.clone()));
    let models = models
        .into_iter()
        .map(|m| {
            let listed = m.supported_reasoning_levels.iter().flatten().map(|l| l.effort.as_str());
            let levels = known(Provider::Codex, listed);
            (m.slug, levels)
        })
        .collect();
    Ok(ModelList { models, default })
}

#[derive(Deserialize)]
struct GrokCache {
    models: BTreeMap<String, GrokEntry>,
}

/// A model of Grok's cache: only its `info` is read, never the keys beside it.
#[derive(Deserialize)]
struct GrokEntry {
    info: GrokInfo,
}

#[derive(Deserialize)]
struct GrokInfo {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    supports_reasoning_effort: Option<bool>,
    #[serde(default)]
    reasoning_efforts: Option<Vec<GrokEffort>>,
}

#[derive(Deserialize)]
struct GrokEffort {
    value: String,
}

/// Grok's models cache, `~/.grok/models_cache.json`. A model that doesn't support a reasoning effort accepts no level.
/// The cache marks no model as the one Grok starts with.
pub fn grok_list(cache: &str) -> Result<ModelList, String> {
    let cache: GrokCache =
        serde_json::from_str(cache).map_err(|_| "its models cache is not in the format Sonata reads".to_string())?;
    if cache.models.is_empty() {
        return Err("its models cache lists no model".into());
    }
    let models = cache
        .models
        .into_iter()
        .map(|(key, entry)| {
            let levels = match entry.info.supports_reasoning_effort {
                Some(false) => Vec::new(),
                _ => known(Provider::Grok, entry.info.reasoning_efforts.iter().flatten().map(|e| e.value.as_str())),
            };
            (entry.info.id.unwrap_or(key), levels)
        })
        .collect();
    Ok(ModelList { models, default: None })
}

/// The effort levels a bot can have, and the model they are for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Efforts {
    /// The model whose own levels these are: the bot's, or the one its tool starts with. None: they are the tool's,
    /// from its fixed list or of all the models it lists.
    pub model: Option<String>,
    /// Lowest first; none when there is no effort setting.
    pub levels: Vec<&'static str>,
}

/// The levels a bot of `provider` with `model` (none: the tool's default) can have, by `list`, the tool's own list of
/// models: the model's own levels when it names the model. No model set: those of the model the tool starts with,
/// when known, else those any listed model accepts. No list, or a model it doesn't name: the tool's fixed levels.
pub fn efforts_in(provider: Provider, model: Option<&str>, list: Option<&ModelList>) -> Efforts {
    let fixed = || Efforts { model: None, levels: effort_levels(provider).to_vec() };
    let Some(list) = list else { return fixed() };
    match model.map(str::trim).filter(|m| !m.is_empty()) {
        Some(model) => match list.levels_of(model) {
            Some(levels) => Efforts { model: Some(model.to_string()), levels },
            None => fixed(),
        },
        None => match list.default.as_deref().and_then(|d| Some((d, list.levels_of(d)?))) {
            Some((default, levels)) => Efforts { model: Some(default.to_string()), levels },
            None => Efforts { model: None, levels: list.union(provider) },
        },
    }
}

/// Where the coding tools' own lists of models are read from.
pub trait ListSource: Send + Sync {
    /// What `codex debug models` prints, `codex` found on `path`; Err: why it can't be read.
    fn codex_catalog(&self, path: &OsStr) -> Result<String, String>;
    /// The text of Codex's own configuration, which may name the model it starts with; None when there is none.
    fn codex_config(&self) -> Option<String>;
    /// The text of Grok's models cache; Err: why it can't be read.
    fn grok_cache(&self) -> Result<String, String>;
}

/// The lists of the installed tools. Codex's home is captured once, for both its command and its configuration.
struct InstalledTools {
    home: PathBuf,
    codex_home: PathBuf,
}

impl InstalledTools {
    /// An unset or empty `CODEX_HOME` uses the ordinary home; paths stay in their native encoding.
    fn new(home: &Path, codex_home: Option<&OsStr>) -> Self {
        Self {
            home: home.to_path_buf(),
            codex_home: codex_home
                .filter(|path| !path.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join(".codex")),
        }
    }
}

impl ListSource for InstalledTools {
    fn codex_catalog(&self, path: &OsStr) -> Result<String, String> {
        let codex = crate::detect::find_executable("codex", &path.to_string_lossy())
            .ok_or_else(|| "codex is not on the PATH".to_string())?;
        let mut command = Command::new(&codex);
        herdr_client::host_command_env(&mut command);
        command.args(["debug", "models"]).env("PATH", path).env("CODEX_HOME", &self.codex_home);
        match bounded(command, CODEX_LIMIT, true) {
            Ok(ran) if ran.status.success() => Ok(ran.stdout),
            Ok(ran) => Err(format!("codex debug models failed ({})", ran.status)),
            Err(Stopped::TimedOut) => Err(format!("codex debug models took longer than {} s", CODEX_LIMIT.as_secs())),
            Err(Stopped::Missing) => Err("codex is not on the PATH".into()),
            Err(Stopped::Io(e)) => Err(format!("could not run codex debug models: {e}")),
        }
    }

    fn codex_config(&self) -> Option<String> {
        std::fs::read_to_string(self.codex_home.join("config.toml")).ok()
    }

    fn grok_cache(&self) -> Result<String, String> {
        std::fs::read_to_string(self.home.join(".grok").join("models_cache.json"))
            .map_err(|e| format!("could not read ~/.grok/models_cache.json: {}", e.kind()))
    }
}

/// A list as last read, or None when it couldn't be, with when and on which PATH.
struct Read {
    at: Instant,
    path: OsString,
    list: Option<ModelList>,
}

/// The coding tools' own lists of models, each kept for a few minutes once read (`FRESH_FOR`), and read anew sooner
/// when the PATH their CLI is found on changes.
pub struct ModelLists {
    source: Box<dyn ListSource>,
    codex: Mutex<Option<Read>>,
    grok: Mutex<Option<Read>>,
}

impl ModelLists {
    pub fn new(source: impl ListSource + 'static) -> Self {
        Self { source: Box::new(source), codex: Mutex::new(None), grok: Mutex::new(None) }
    }

    /// The lists of the tools installed for the user whose home folder is `home`. Codex uses the captured
    /// `CODEX_HOME`, or `home/.codex` when unset or empty, for its catalog command and its default-model configuration.
    pub fn in_home(home: &Path) -> Self {
        Self::new(InstalledTools::new(home, std::env::var_os("CODEX_HOME").as_deref()))
    }

    /// `provider`'s own list, its CLI found on `path`. None when it keeps none, or when it can't be read: why is
    /// logged, once per read.
    pub fn list(&self, provider: Provider, path: &OsStr) -> Option<ModelList> {
        let slot = match provider {
            Provider::Codex => &self.codex,
            Provider::Grok => &self.grok,
            _ => return None,
        };
        let mut slot = slot.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(read) = slot.as_ref().filter(|read| read.at.elapsed() < FRESH_FOR && read.path == path) {
            return read.list.clone();
        }
        let read = match provider {
            Provider::Codex => self
                .source
                .codex_catalog(path)
                .and_then(|catalog| codex_list(&catalog, self.source.codex_config().as_deref())),
            _ => self.source.grok_cache().and_then(|cache| grok_list(&cache)),
        };
        let list = match read {
            Ok(list) => {
                tracing::info!(provider = provider.as_str(), models = list.models.len(), default = ?list.default, "read the tool's own list of models");
                Some(list)
            }
            Err(why) => {
                tracing::warn!(provider = provider.as_str(), why = %why, "could not read the tool's own list of models; its bots are offered its fixed effort levels");
                None
            }
        };
        *slot = Some(Read { at: Instant::now(), path: path.to_owned(), list: list.clone() });
        list
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    /// Cut from what `codex debug models` printed (Codex 0.175.0): gpt-6-luna and the hidden gpt-reserve take
    /// low..max, gpt-6.2-sol and gpt-6-astra also ultra. Not in priority order.
    const CODEX: &str = include_str!("../tests/fixtures/models/codex-debug-models.json");
    /// Cut from Grok 1.0.106's `~/.grok/models_cache.json`: grok-4.7 and grok-4.6 take low..xhigh, grok-4.5 low..high.
    const GROK: &str = include_str!("../tests/fixtures/models/grok-models-cache.json");

    fn levels(
        provider: Provider,
        model: Option<&str>,
        list: Option<&ModelList>,
    ) -> (Option<String>, Vec<&'static str>) {
        let efforts = efforts_in(provider, model, list);
        (efforts.model, efforts.levels)
    }

    const UP_TO_MAX: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
    const UP_TO_ULTRA: [&str; 6] = ["low", "medium", "high", "xhigh", "max", "ultra"];

    #[test]
    fn codex_reads_the_default_model_from_its_selected_home() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let custom = tmp.path().join("custom-codex");
        std::fs::create_dir_all(home.join(".codex")).unwrap();
        std::fs::create_dir_all(&custom).unwrap();
        std::fs::write(home.join(".codex/config.toml"), "model = \"gpt-6-luna\"\n").unwrap();
        std::fs::write(custom.join("config.toml"), "model = \"gpt-6-astra\"\n").unwrap();

        let tools = InstalledTools::new(&home, Some(custom.as_os_str()));
        let list = codex_list(CODEX, tools.codex_config().as_deref()).unwrap();
        assert_eq!(levels(Provider::Codex, None, Some(&list)), (Some("gpt-6-astra".into()), UP_TO_ULTRA.to_vec()));
        for unset in [None, Some(OsStr::new(""))] {
            let tools = InstalledTools::new(&home, unset);
            let list = codex_list(CODEX, tools.codex_config().as_deref()).unwrap();
            assert_eq!(levels(Provider::Codex, None, Some(&list)), (Some("gpt-6-luna".into()), UP_TO_MAX.to_vec()));
        }
    }

    #[test]
    fn a_missing_custom_codex_config_does_not_read_another_homes_model() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        std::fs::create_dir_all(home.join(".codex")).unwrap();
        std::fs::write(home.join(".codex/config.toml"), "model = \"gpt-6-luna\"\n").unwrap();
        let custom = tmp.path().join("custom-codex");
        let tools = InstalledTools::new(&home, Some(custom.as_os_str()));
        assert_eq!(tools.codex_config(), None);
        let list = codex_list(CODEX, tools.codex_config().as_deref()).unwrap();
        assert_eq!(levels(Provider::Codex, None, Some(&list)), (Some("gpt-6.2-sol".into()), UP_TO_ULTRA.to_vec()));
    }

    #[cfg(unix)]
    #[test]
    fn the_codex_catalog_command_uses_the_same_home_without_losing_path_bytes() {
        use std::os::unix::ffi::{OsStrExt, OsStringExt};
        use std::os::unix::fs::PermissionsExt;

        let tmp = tempfile::tempdir().unwrap();
        let bin = tmp.path().join("bin");
        let home = tmp.path().join("home");
        let custom = tmp.path().join(OsString::from_vec(b"codex home-\xff".to_vec()));
        std::fs::create_dir_all(&bin).unwrap();
        let executable = bin.join("codex");
        std::fs::write(&executable, "#!/bin/sh\nprintf '%s' \"$CODEX_HOME\" > \"$0.home\"\n/bin/cat \"$0.json\"\n")
            .unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(bin.join("codex.json"), CODEX).unwrap();

        let tools = InstalledTools::new(&home, Some(custom.as_os_str()));
        assert_eq!(tools.codex_home, custom);
        let catalog = tools.codex_catalog(bin.as_os_str()).unwrap();
        assert_eq!(std::fs::read(bin.join("codex.home")).unwrap(), custom.as_os_str().as_bytes());
        assert_eq!(catalog, CODEX);
    }

    #[test]
    fn a_codex_model_takes_the_levels_its_catalog_lists() {
        let list = codex_list(CODEX, None).unwrap();
        let some = |m: &str| Some(m.to_string());
        assert_eq!(levels(Provider::Codex, Some("gpt-6-luna"), Some(&list)), (some("gpt-6-luna"), UP_TO_MAX.to_vec()));
        assert_eq!(
            levels(Provider::Codex, Some(" gpt-6-astra "), Some(&list)),
            (some("gpt-6-astra"), UP_TO_ULTRA.to_vec())
        );
        assert_eq!(levels(Provider::Codex, Some("gpt-reserve"), Some(&list)).1, UP_TO_MAX, "a hidden model too");
    }

    #[test]
    fn with_no_model_set_codex_starts_with_its_configured_one_else_the_first_its_picker_shows() {
        let list = codex_list(CODEX, None).unwrap();
        assert_eq!(list.default.as_deref(), Some("gpt-6.2-sol"), "priority 1, ahead of gpt-6-luna in the file");
        assert_eq!(levels(Provider::Codex, None, Some(&list)), (Some("gpt-6.2-sol".into()), UP_TO_ULTRA.to_vec()));
        let config = "approval_policy = \"never\"\nmodel = \"gpt-6-luna\"\n\n[mcp_servers.docs]\ncommand = \"x\"\n";
        let configured = codex_list(CODEX, Some(config)).unwrap();
        assert_eq!(
            levels(Provider::Codex, Some(""), Some(&configured)),
            (Some("gpt-6-luna".into()), UP_TO_MAX.to_vec())
        );
        // The first model by priority is hidden from the picker: the first it shows is the default.
        let hidden_first = r#"{"models": [
            {"slug": "b", "priority": 2, "visibility": "list", "supported_reasoning_levels": [{"effort": "low"}]},
            {"slug": "a", "priority": 1, "visibility": "hide", "supported_reasoning_levels": [{"effort": "high"}]}]}"#;
        assert_eq!(codex_list(hidden_first, None).unwrap().default.as_deref(), Some("b"));
        let none_shown = r#"{"models": [{"slug": "b", "priority": 2},
            {"slug": "a", "priority": 1, "supported_reasoning_levels": null}]}"#;
        assert_eq!(codex_list(none_shown, None).unwrap().default.as_deref(), Some("a"));
        // A configuration that can't be read, or names no model, leaves the catalog's default.
        for config in ["model = [", "model = \"  \"", "[profiles.x]\nmodel = \"gpt-6-luna\"\n"] {
            assert_eq!(codex_list(CODEX, Some(config)).unwrap().default.as_deref(), Some("gpt-6.2-sol"), "{config}");
        }
    }

    #[test]
    fn a_default_codex_does_not_list_gives_the_levels_of_any_model() {
        let config = "model = \"gpt-7-nova\"\n";
        let list = codex_list(CODEX, Some(config)).unwrap();
        assert_eq!(levels(Provider::Codex, None, Some(&list)), (None, UP_TO_ULTRA.to_vec()));
        let luna_only = r#"{"models": [{"slug": "gpt-6-luna", "supported_reasoning_levels": [{"effort": "low"},
            {"effort": "minimal"}, {"effort": "high"}]}]}"#;
        let list = codex_list(luna_only, Some(config)).unwrap();
        assert_eq!(levels(Provider::Codex, None, Some(&list)), (None, vec!["low", "high"]), "Sonata's names only");
    }

    #[test]
    fn a_grok_model_takes_the_levels_its_cache_lists_and_none_without_a_reasoning_effort() {
        let list = grok_list(GROK).unwrap();
        let some = |m: &str| Some(m.to_string());
        assert_eq!(
            levels(Provider::Grok, Some("grok-4.7"), Some(&list)),
            (some("grok-4.7"), vec!["low", "medium", "high", "xhigh"])
        );
        assert_eq!(
            levels(Provider::Grok, Some("grok-4.5"), Some(&list)),
            (some("grok-4.5"), vec!["low", "medium", "high"])
        );
        assert_eq!(
            levels(Provider::Grok, None, Some(&list)),
            (None, vec!["low", "medium", "high", "xhigh"]),
            "no default"
        );
        let plain = r#"{"models": {"grok-code": {"api_key": "xai-not-read", "info": {"id": "grok-code",
            "supports_reasoning_effort": false, "reasoning_efforts": [{"value": "high"}]}},
            "grok-mini": {"info": {"id": "grok-mini", "reasoning_efforts": null}}}}"#;
        let list = grok_list(plain).unwrap();
        assert_eq!(levels(Provider::Grok, Some("grok-code"), Some(&list)), (some("grok-code"), vec![]));
        assert_eq!(levels(Provider::Grok, Some("grok-mini"), Some(&list)), (some("grok-mini"), vec![]));
    }

    #[test]
    fn an_unknown_model_or_a_list_that_cant_be_read_gives_the_tools_fixed_levels() {
        let list = codex_list(CODEX, None).unwrap();
        assert_eq!(levels(Provider::Codex, Some("gpt-7-nova"), Some(&list)), (None, UP_TO_ULTRA.to_vec()));
        assert_eq!(
            levels(Provider::Grok, Some("grok-4"), Some(&grok_list(GROK).unwrap())).1,
            ["low", "medium", "high", "xhigh"]
        );
        assert_eq!(levels(Provider::Codex, Some("gpt-6-luna"), None), (None, UP_TO_ULTRA.to_vec()));
        assert_eq!(levels(Provider::Claude, Some("opus"), None), (None, UP_TO_MAX.to_vec()));
        assert_eq!(levels(Provider::Opencode, None, None), (None, vec![]));
        for text in ["", "{}", "{\"models\": []}", "not json"] {
            assert!(codex_list(text, None).is_err(), "{text}");
            assert!(grok_list(text).is_err(), "{text}");
        }
        let error = grok_list("{\"models\": {\"x\": {\"api_key\": \"xai-secret\", \"info\": 3}}}").unwrap_err();
        assert!(
            !error.contains("xai-secret") && !error.contains('3'),
            "a parser error never quotes the cache: {error}"
        );
    }

    /// Feeds the lists' text, and counts how often each is read.
    struct Fed {
        codex: Result<&'static str, &'static str>,
        grok: Result<&'static str, &'static str>,
        reads: Arc<AtomicUsize>,
    }

    impl ListSource for Fed {
        fn codex_catalog(&self, _path: &OsStr) -> Result<String, String> {
            self.reads.fetch_add(1, Ordering::SeqCst);
            self.codex.map(str::to_string).map_err(str::to_string)
        }
        fn codex_config(&self) -> Option<String> {
            None
        }
        fn grok_cache(&self) -> Result<String, String> {
            self.reads.fetch_add(1, Ordering::SeqCst);
            self.grok.map(str::to_string).map_err(str::to_string)
        }
    }

    #[test]
    fn a_list_is_read_once_until_the_path_changes_and_one_that_cant_be_read_gives_none() {
        let reads = Arc::new(AtomicUsize::new(0));
        let lists = ModelLists::new(Fed { codex: Ok(CODEX), grok: Err("no such file"), reads: reads.clone() });
        let path = OsStr::new("/usr/local/bin");
        assert_eq!(lists.list(Provider::Codex, path), Some(codex_list(CODEX, None).unwrap()));
        assert!(lists.list(Provider::Codex, path).is_some());
        assert_eq!(reads.load(Ordering::SeqCst), 1, "kept once read");
        assert!(lists.list(Provider::Codex, OsStr::new("/opt/homebrew/bin")).is_some());
        assert_eq!(reads.load(Ordering::SeqCst), 2, "another PATH may find another codex");
        assert_eq!(lists.list(Provider::Grok, path), None);
        assert_eq!(lists.list(Provider::Grok, path), None);
        assert_eq!(reads.load(Ordering::SeqCst), 3, "a list that can't be read is not tried again at once");
        assert_eq!(lists.list(Provider::Claude, path), None, "Claude Code keeps no list");
        assert_eq!(reads.load(Ordering::SeqCst), 3);
    }
}
