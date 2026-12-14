use std::path::{Path, PathBuf};

use crate::limits::{claude_limit, codex_limit, grok_limit, opencode_limit, Skip, UsageLimit};
use crate::model::{Bot, Provider};
use crate::runtime::TrustPrompt;

pub const CLAUDE_TRUST_OPTION: &str = "Yes, I trust this folder";

pub const CODEX_TRUST_OPTION: &str = "Trust and continue";

pub const CODEX_SIGN_IN_TEXT: &str = "1. Sign in with ChatGPT";

pub const GROK_TRUST_QUESTION: &str = "Do you trust the contents of this directory?";

/// The option Antigravity CLI offers on `Do you trust the contents of this project?`.
pub const ANTIGRAVITY_TRUST_OPTION: &str = "Yes, I trust this folder";

fn model_of(bot: &Bot) -> Option<&str> {
    bot.model.as_deref().map(str::trim).filter(|m| !m.is_empty())
}

/// The effort levels each coding tool takes at launch, as its CLI names them, lowest first. A tool not listed has no
/// effort setting. A model may take fewer: the tool's own list of models says which (`efforts`); this list stands
/// when that can't be read, and no other level is saved. The app's `EFFORT_LEVELS` (`botForm.ts`) is tested
/// against it.
/// - Claude Code: `--effort`, as `claude --help` lists them (2.1.340).
/// - Codex: `-c model_reasoning_effort`, the levels the models in Codex 0.175.0's own model list offer: `ultra`, which
///   also hands work to sub-agents, only on some. It parses more names: `none` and `minimal`, which none of those
///   models offers, and `persistent`.
/// - Grok: `--reasoning-effort`, the levels its `/effort` takes (Grok 1.0.106's guide). A model takes only those its
///   menu offers.
/// - OpenCode has no effort switch: its `provider/model#variant` names a variant, which is the model's to name.
/// - Antigravity CLI: `--effort`, `low` through `max`, as its command reference names them. A model takes only some.
pub const EFFORT_LEVELS: &[(Provider, &[&str])] = &[
    (Provider::Claude, &["low", "medium", "high", "xhigh", "max"]),
    (Provider::Codex, &["low", "medium", "high", "xhigh", "max", "ultra"]),
    (Provider::Grok, &["low", "medium", "high", "xhigh"]),
    (Provider::Antigravity, &["low", "medium", "high", "xhigh", "max"]),
];

/// The effort levels `provider`'s CLI takes (`EFFORT_LEVELS`); none for a tool with no effort setting.
pub fn effort_levels(provider: Provider) -> &'static [&'static str] {
    EFFORT_LEVELS.iter().find(|(p, _)| *p == provider).map_or(&[], |(_, levels)| levels)
}

/// The effort `bot` starts with: its level when its tool takes it. Saving refuses another, and the engine leaves off
/// one its model no longer takes (`Engine::with_effort_its_model_takes`), so none here is the CLI's own setting.
fn effort_of(bot: &Bot) -> Option<&str> {
    bot.effort.as_deref().filter(|effort| effort_levels(bot.provider).contains(effort))
}

/// What the installed CLI's `--help` lists, read once per installed copy (`BotRuntime::cli_help`). An option it
/// doesn't list is left out of the launch: a CLI refuses an option it doesn't know, and the bot would not start.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CliHelp(String);

impl CliHelp {
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    /// Whether `option` appears as a word of its own, so `--chrome` is not read as `--no-chrome`.
    pub fn lists(&self, option: &str) -> bool {
        self.0.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-')).any(|word| word == option)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginCheck {
    Json(&'static [&'static str]),
    ExitStatus(&'static [&'static str]),
    JsonList(&'static [&'static str]),
}

pub trait ProviderAdapter: Send + Sync {
    fn provider(&self) -> Provider;
    fn executable(&self) -> &'static str;
    fn login_check(&self) -> Option<LoginCheck> {
        None
    }
    fn herdr_kind(&self) -> &'static str;
    /// Whether some launch options depend on what the installed CLI lists in its `--help`.
    fn reads_help(&self) -> bool {
        false
    }
    fn launch_args(&self, bot: &Bot, resume: Option<&str>, help: &CliHelp) -> Vec<String>;
    /// Arguments that name the bot's folder. The start path appends them after `launch_args`.
    fn cwd_args(&self, _cwd: &Path) -> Vec<String> {
        Vec::new()
    }
    /// The conversation id this CLI cached for `workspace`, when herdr has not reported one.
    fn conversation_id(&self, _home: &Path, _workspace: &Path) -> Option<String> {
        None
    }
    fn new_session_args(&self, _session_id: &str) -> Option<Vec<String>> {
        None
    }
    fn cli_session_id(&self, app_id: &str) -> String {
        app_id.to_string()
    }
    fn launch_env(&self, _bot: &Bot) -> Vec<(String, String)> {
        Vec::new()
    }
    fn interrupt_keys(&self) -> &'static [&'static str] {
        &["esc"]
    }
    fn extra_context_files(&self) -> Vec<(PathBuf, String)>;
    fn skill_dir(&self) -> &'static str;
    fn trust_prompt(&self) -> Option<TrustPrompt>;
    fn rereads_context_on_resume(&self) -> bool;
    fn keeps_its_model_on_resume(&self) -> bool {
        false
    }
    fn background_work(&self, _screen: &str) -> bool {
        false
    }
    fn reads_background_work(&self) -> bool {
        false
    }
    fn wakes_after_background_work(&self) -> bool {
        true
    }
    fn current_step(&self, _screen: &str) -> Option<String> {
        None
    }
    fn reads_step(&self) -> bool {
        false
    }
    fn sign_in_text(&self) -> Option<&'static str> {
        None
    }
    fn session_id_from_sbot(&self) -> bool {
        false
    }
    fn usage_limit(&self, _screen: &str, _skip: &Skip) -> Option<UsageLimit> {
        None
    }
}

pub struct ClaudeAdapter;

impl ProviderAdapter for ClaudeAdapter {
    fn rereads_context_on_resume(&self) -> bool {
        true
    }

    fn provider(&self) -> Provider {
        Provider::Claude
    }

    fn executable(&self) -> &'static str {
        "claude"
    }

    fn login_check(&self) -> Option<LoginCheck> {
        Some(LoginCheck::Json(&["auth", "status", "--json"]))
    }

    fn herdr_kind(&self) -> &'static str {
        "claude"
    }

    fn reads_help(&self) -> bool {
        true
    }

    fn launch_args(&self, bot: &Bot, resume: Option<&str>, help: &CliHelp) -> Vec<String> {
        // `disableClaudeAiConnectors` backs up `launch_env`'s connectors switch: an `env` block in the user's own
        // settings could replace the variable, but this setting's `true` wins from any settings source.
        // `autoMemoryEnabled` backs up the memory switch, and outranks the user's, project and local settings, but
        // only while that variable is neither true nor false: a false one (`0`, say) turns memory on.
        let mut args = vec![
            "--dangerously-skip-permissions".to_string(),
            "--settings".to_string(),
            r#"{"skipDangerousModePermissionPrompt":true,"disableClaudeAiConnectors":true,"autoMemoryEnabled":false}"#
                .to_string(),
            "--disallowedTools".to_string(),
            "AskUserQuestion".to_string(),
        ];
        // Claude in Chrome acts in the user's own Chrome, signed in as them. A Claude Code without it refuses the
        // switch, and has nothing to turn off.
        if help.lists("--no-chrome") {
            args.push("--no-chrome".into());
        }
        if let Some(model) = model_of(bot) {
            args.push("--model".into());
            args.push(model.into());
        }
        // A Claude Code without `--effort` refuses it: the bot starts on its own setting instead.
        if let Some(effort) = effort_of(bot).filter(|_| help.lists("--effort")) {
            args.push("--effort".into());
            args.push(effort.into());
        }
        if let Some(id) = resume {
            args.push("--resume".into());
            args.push(id.into());
        }
        args
    }

    fn new_session_args(&self, session_id: &str) -> Option<Vec<String>> {
        Some(vec!["--session-id".into(), session_id.into()])
    }

    // The claude.ai connectors (Gmail, Slack, Atlassian...) act as the user, from their account. Claude Code stops
    // fetching them when this is `false`. Its automatic memory would carry a bot's own notes into its later tasks,
    // past the lessons the PM keeps; `1` turns it off. One that doesn't know a variable ignores it, so no `--help`
    // check is needed.
    fn launch_env(&self, _bot: &Bot) -> Vec<(String, String)> {
        vec![
            ("ENABLE_CLAUDEAI_MCP_SERVERS".to_string(), "false".to_string()),
            ("CLAUDE_CODE_DISABLE_AUTO_MEMORY".to_string(), "1".to_string()),
        ]
    }

    fn extra_context_files(&self) -> Vec<(PathBuf, String)> {
        vec![(PathBuf::from("CLAUDE.md"), "@AGENTS.md\n".to_string())]
    }

    fn skill_dir(&self) -> &'static str {
        ".claude/skills"
    }

    fn trust_prompt(&self) -> Option<TrustPrompt> {
        Some(TrustPrompt::Menu { option: CLAUDE_TRUST_OPTION })
    }

    fn usage_limit(&self, screen: &str, skip: &Skip) -> Option<UsageLimit> {
        claude_limit(screen, skip)
    }

    fn background_work(&self, screen: &str) -> bool {
        claude_background_work(screen)
    }

    fn reads_background_work(&self) -> bool {
        true
    }

    fn current_step(&self, screen: &str) -> Option<String> {
        claude_step(screen)
    }

    fn reads_step(&self) -> bool {
        true
    }
}

fn claude_step(screen: &str) -> Option<String> {
    let lines: Vec<&str> = screen.lines().collect();
    let rules: Vec<usize> = lines.iter().enumerate().filter(|(_, line)| is_rule(line)).map(|(i, _)| i).collect();
    let top = *rules.get(rules.len().checked_sub(2)?)?;
    for at in (0..top).rev() {
        let line = lines[at];
        if line.starts_with("❯ ") {
            return None;
        }
        let Some(text) = line.strip_prefix("⏺ ").or_else(|| {
            line.strip_prefix("  ").filter(|rest| rest.starts_with(|c: char| !c.is_whitespace() && c != '⎿'))
        }) else {
            continue;
        };
        let text = without_timer(text.trim());
        let tool = lines.get(at + 1).is_some_and(|next| next.starts_with("  ⎿  "))
            || (text.starts_with("Running ") && text.ends_with('…'));
        if tool {
            let step = text.trim_end_matches('…').trim_end();
            return (!step.is_empty()).then(|| step.to_string());
        }
        if line.starts_with("⏺ ") {
            return None;
        }
    }
    None
}

fn without_timer(text: &str) -> &str {
    let is_timer = |timer: &str| {
        timer.split(' ').all(|part| {
            part.len() > 1
                && part.ends_with(['h', 'm', 's'])
                && part[..part.len() - 1].chars().all(|c| c.is_ascii_digit())
        })
    };
    match text.rsplit_once(" · ") {
        Some((head, timer)) if is_timer(timer) => head.trim_end(),
        _ => text,
    }
}

fn claude_background_work(screen: &str) -> bool {
    let lines: Vec<&str> = screen.lines().collect();
    let rules: Vec<usize> = lines.iter().enumerate().filter(|(_, line)| is_rule(line)).map(|(i, _)| i).collect();
    let Some(&bottom) = rules.last() else { return false };
    let shells = lines[bottom + 1..].iter().any(|line| line.split('·').any(|part| is_shell_count(part.trim())));
    let waiting = rules.len() >= 2
        && lines[..rules[rules.len() - 2]]
            .iter()
            .rev()
            .find(|line| !line.trim().is_empty())
            .is_some_and(|line| line.contains("Waiting for ") && line.contains(" background agent"));
    shells || waiting
}

fn is_rule(line: &str) -> bool {
    let line = line.trim();
    !line.is_empty() && line.chars().all(|c| c == '─')
}

fn is_shell_count(part: &str) -> bool {
    match part.split_once(' ') {
        Some((count, "shell" | "shells")) => !count.is_empty() && count.chars().all(|c| c.is_ascii_digit()),
        _ => false,
    }
}

/// What Codex bots start without: computer use and browser control, which reach the user's own desktop and Chrome,
/// and the memories feature, which points the bot at the user's notes from their other work in `~/.codex/memories`.
/// The bundled `unified-computer-use` plugin serves the `cua_repl` tools even with those features off; turning off
/// that one plugin leaves every other plugin on. Each goes in as a `-c` key, which a Codex that doesn't know it
/// ignores, where `--disable <feature>` would stop it from starting. An MCP server can't be turned off this way: a
/// `-c mcp_servers.<name>` key for a server the user hasn't configured stops Codex too.
const CODEX_OFF: [&str; 6] = [
    "features.computer_use=false",
    "features.browser_use=false",
    "features.browser_use_external=false",
    "features.in_app_browser=false",
    "features.memories=false",
    "plugins.unified-computer-use@openai-bundled.enabled=false",
];

pub struct CodexAdapter;

impl ProviderAdapter for CodexAdapter {
    fn rereads_context_on_resume(&self) -> bool {
        true
    }

    fn provider(&self) -> Provider {
        Provider::Codex
    }

    fn executable(&self) -> &'static str {
        "codex"
    }

    fn login_check(&self) -> Option<LoginCheck> {
        Some(LoginCheck::ExitStatus(&["login", "status"]))
    }

    fn herdr_kind(&self) -> &'static str {
        "codex"
    }

    fn launch_args(&self, bot: &Bot, resume: Option<&str>, _help: &CliHelp) -> Vec<String> {
        let mut args = Vec::new();
        if let Some(id) = resume {
            args.extend(["resume".to_string(), id.to_string()]);
        }
        args.extend(
            ["--dangerously-bypass-approvals-and-sandbox", "--no-daemon", "-c", "check_for_update_on_startup=false"]
                .map(String::from),
        );
        for off in CODEX_OFF {
            args.extend(["-c".to_string(), off.to_string()]);
        }
        if let Some(model) = model_of(bot) {
            args.extend(["-m".to_string(), model.to_string()]);
        }
        // Codex has no flag of its own for it: `-c` sets the key of its config.toml, as for the settings above.
        if let Some(effort) = effort_of(bot) {
            args.extend(["-c".to_string(), format!("model_reasoning_effort={effort}")]);
        }
        args
    }

    fn extra_context_files(&self) -> Vec<(PathBuf, String)> {
        Vec::new()
    }

    fn skill_dir(&self) -> &'static str {
        ".agents/skills"
    }

    fn trust_prompt(&self) -> Option<TrustPrompt> {
        Some(TrustPrompt::Menu { option: CODEX_TRUST_OPTION })
    }

    fn usage_limit(&self, screen: &str, skip: &Skip) -> Option<UsageLimit> {
        codex_limit(screen, skip)
    }

    fn background_work(&self, screen: &str) -> bool {
        screen.lines().any(|line| is_background_terminals(line.trim()))
    }

    fn reads_background_work(&self) -> bool {
        true
    }

    fn wakes_after_background_work(&self) -> bool {
        false
    }

    fn sign_in_text(&self) -> Option<&'static str> {
        Some(CODEX_SIGN_IN_TEXT)
    }

    fn session_id_from_sbot(&self) -> bool {
        true
    }
}

fn is_background_terminals(line: &str) -> bool {
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    digits > 0
        && (line[digits..].starts_with(" background terminal running")
            || line[digits..].starts_with(" background terminals running"))
}

pub struct GrokAdapter;

impl ProviderAdapter for GrokAdapter {
    fn rereads_context_on_resume(&self) -> bool {
        false
    }

    fn usage_limit(&self, screen: &str, skip: &Skip) -> Option<UsageLimit> {
        grok_limit(screen, skip)
    }

    fn provider(&self) -> Provider {
        Provider::Grok
    }

    fn executable(&self) -> &'static str {
        "grok"
    }

    fn herdr_kind(&self) -> &'static str {
        "grok"
    }

    fn reads_help(&self) -> bool {
        true
    }

    fn launch_args(&self, bot: &Bot, resume: Option<&str>, help: &CliHelp) -> Vec<String> {
        let mut args = vec!["--always-approve".to_string()];
        // Grok's cross-session memory brings what the user's own sessions remembered into the bot's, and the bot's
        // work into theirs. A Grok that doesn't list the switch would refuse it, so it starts without.
        if help.lists("--no-memory") {
            args.push("--no-memory".into());
        }
        if let Some(model) = model_of(bot) {
            args.extend(["-m".to_string(), model.to_string()]);
        }
        // As with `--no-memory`: a Grok that doesn't list the switch would refuse it.
        if let Some(effort) = effort_of(bot).filter(|_| help.lists("--reasoning-effort")) {
            args.extend(["--reasoning-effort".to_string(), effort.to_string()]);
        }
        if let Some(id) = resume {
            args.extend(["--resume".to_string(), id.to_string()]);
        }
        args
    }

    fn new_session_args(&self, session_id: &str) -> Option<Vec<String>> {
        Some(vec!["-s".into(), session_id.into()])
    }

    fn extra_context_files(&self) -> Vec<(PathBuf, String)> {
        Vec::new()
    }

    fn skill_dir(&self) -> &'static str {
        ".agents/skills"
    }

    fn trust_prompt(&self) -> Option<TrustPrompt> {
        Some(TrustPrompt::Key { question: GROK_TRUST_QUESTION, key: "y" })
    }

    fn background_work(&self, screen: &str) -> bool {
        grok_background_work(screen)
    }

    fn reads_background_work(&self) -> bool {
        true
    }

    fn current_step(&self, screen: &str) -> Option<String> {
        grok_step(screen)
    }

    fn reads_step(&self) -> bool {
        true
    }
}

fn grok_background_work(screen: &str) -> bool {
    let lines: Vec<&str> = screen.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
    // Grok's older UI pins an animated background count in its first header row.
    let header: Vec<&str> = lines.first().map(|line| line.split_whitespace().collect()).unwrap_or_default();
    if header.windows(3).any(|parts| {
        matches!(parts[0], "⋅" | ":" | "⸬" | "⁙" | "." | "·") && positive_count(parts[1]) && parts[2] == "│"
    }) {
        return true;
    }
    // Since Grok 1.0.34, the status sits immediately above the composer. Do not
    // treat mentions in the conversation (or old status lines) as current work.
    let Some(top) = lines.iter().rposition(|line| line.starts_with("╭─")) else {
        return false;
    };
    // Newer Grok versions put active rows in a Tasks/Subagents dock here.
    // Completed rows can remain visible, so the group count alone is not enough
    // unless the group is collapsed and its individual states are hidden.
    let mut running_row = false;
    for line in lines[..top].iter().rev() {
        if let Some(group) = line.strip_prefix("▾ ").or_else(|| line.strip_prefix("▸ ")) {
            let mut words = group.split_whitespace();
            if words.next().is_some_and(|name| matches!(name, "Tasks" | "Subagents" | "Monitors" | "Loops"))
                && words.next().is_some_and(positive_count)
                && words.next().is_none()
            {
                if running_row || line.starts_with('▸') {
                    return true;
                }
                continue;
            }
        }
        if line.strip_prefix(['⋅', ':', '⸬', '⁙', '.', '·']).is_some_and(|rest| rest.starts_with(' ')) {
            running_row = true;
        } else if !line.strip_prefix(['✓', '✗']).is_some_and(|rest| rest.starts_with(' ')) {
            break;
        }
    }
    let Some(line) = top.checked_sub(1).map(|at| lines[at]) else {
        return false;
    };
    let Some(status) = line.strip_prefix(['○', '◎', '◉']).and_then(|rest| rest.strip_prefix(' ')) else {
        return false;
    };
    let status = status.strip_suffix(" · send a message to interrupt").unwrap_or(status);
    let Some(counts) = status.strip_suffix(" still running") else {
        return false;
    };
    counts.split('·').all(|part| {
        let mut words = part.split_whitespace();
        words.next().is_some_and(positive_count)
            && words.next().is_some_and(|kind| {
                matches!(
                    kind,
                    "command" | "commands" | "monitor" | "monitors" | "loop" | "loops" | "subagent" | "subagents"
                )
            })
            && words.next().is_none()
    })
}

fn positive_count(text: &str) -> bool {
    text.starts_with(|c: char| ('1'..='9').contains(&c)) && text.bytes().all(|byte| byte.is_ascii_digit())
}

fn grok_step(screen: &str) -> Option<String> {
    let lines: Vec<&str> = screen.lines().collect();
    let above = match lines.iter().rposition(|line| line.trim_start().starts_with('╭')) {
        Some(top) => &lines[..top],
        None => &lines[..],
    };
    let text = above.iter().rev().find_map(|line| {
        let rest =
            line.trim_start().strip_prefix(|c: char| ('\u{2800}'..='\u{28FF}').contains(&c))?.strip_prefix(' ')?;
        rest.find("… ").filter(|&end| end > 0).map(|end| &rest[..end])
    })?;
    (!matches!(text, "Waiting for response" | "Thinking")).then(|| text.to_string())
}

pub struct OpencodeAdapter;

impl ProviderAdapter for OpencodeAdapter {
    fn rereads_context_on_resume(&self) -> bool {
        true
    }

    fn provider(&self) -> Provider {
        Provider::Opencode
    }

    fn executable(&self) -> &'static str {
        "opencode"
    }

    fn login_check(&self) -> Option<LoginCheck> {
        Some(LoginCheck::JsonList(&["auth", "list", "--standalone", "--format", "json"]))
    }

    fn herdr_kind(&self) -> &'static str {
        "opencode"
    }

    fn launch_args(&self, _bot: &Bot, resume: Option<&str>, _help: &CliHelp) -> Vec<String> {
        let mut args = vec!["--standalone".to_string(), "--auto".to_string()];
        if let Some(id) = resume {
            args.extend(["-s".to_string(), id.to_string()]);
        }
        args
    }

    fn new_session_args(&self, session_id: &str) -> Option<Vec<String>> {
        Some(vec!["-s".into(), session_id.into()])
    }

    fn cli_session_id(&self, app_id: &str) -> String {
        format!("ses_{}", app_id.replace('-', "").to_ascii_lowercase())
    }

    fn launch_env(&self, bot: &Bot) -> Vec<(String, String)> {
        let mut config = serde_json::json!({
            "permission": {"question": "deny"},
            "websearch": {"provider": "random"},
        });
        if let Some(model) = model_of(bot) {
            config["model"] = model.into();
        }
        vec![
            ("OPENCODE_CONFIG_CONTENT".to_string(), config.to_string()),
            ("OPENCODE_DISABLE_AUTOUPDATE".to_string(), "1".to_string()),
        ]
    }

    fn keeps_its_model_on_resume(&self) -> bool {
        true
    }

    fn interrupt_keys(&self) -> &'static [&'static str] {
        &["esc", "esc"]
    }

    fn extra_context_files(&self) -> Vec<(PathBuf, String)> {
        Vec::new()
    }

    fn skill_dir(&self) -> &'static str {
        ".agents/skills"
    }

    fn trust_prompt(&self) -> Option<TrustPrompt> {
        None
    }

    fn background_work(&self, screen: &str) -> bool {
        screen.lines().rfind(|line| !line.trim().is_empty()).is_some_and(shows_shells)
    }

    fn usage_limit(&self, screen: &str, skip: &Skip) -> Option<UsageLimit> {
        opencode_limit(screen, skip)
    }

    fn reads_background_work(&self) -> bool {
        true
    }
}

/// The conversation id `text` (`last_conversations.json`) stores for `workspace`. The key is that folder's path.
fn conversation_from_cache(text: &str, workspace: &Path) -> Option<String> {
    let map = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(text).ok()?;
    let mut keys = vec![workspace.to_string_lossy().into_owned()];
    if let Ok(canonical) = workspace.canonicalize() {
        let canonical = canonical.to_string_lossy().into_owned();
        if canonical != keys[0] {
            keys.push(canonical);
        }
    }
    keys.into_iter().find_map(|key| {
        let id = map.get(&key)?.as_str()?.trim();
        (!id.is_empty()).then(|| id.to_string())
    })
}

pub struct AntigravityAdapter;

impl ProviderAdapter for AntigravityAdapter {
    fn rereads_context_on_resume(&self) -> bool {
        false
    }

    fn provider(&self) -> Provider {
        Provider::Antigravity
    }

    fn executable(&self) -> &'static str {
        "agy"
    }

    fn login_check(&self) -> Option<LoginCheck> {
        Some(LoginCheck::ExitStatus(&["login", "--status"]))
    }

    fn herdr_kind(&self) -> &'static str {
        "agy"
    }

    fn reads_help(&self) -> bool {
        true
    }

    fn launch_args(&self, bot: &Bot, resume: Option<&str>, help: &CliHelp) -> Vec<String> {
        let mut args = vec!["--dangerously-skip-permissions".to_string()];
        if let Some(model) = model_of(bot) {
            args.push("--model".into());
            args.push(model.into());
        }
        // An Antigravity CLI without `--effort` refuses it: the bot starts on its own setting instead.
        if let Some(effort) = effort_of(bot).filter(|_| help.lists("--effort")) {
            args.push("--effort".into());
            args.push(effort.into());
        }
        if let Some(id) = resume {
            args.push("--conversation".into());
            args.push(id.into());
        }
        args
    }

    /// Trust is the launch folder exactly, and `--dangerously-skip-permissions` does not skip the question. This
    /// override lasts for the session and is not written to the user's settings.
    fn cwd_args(&self, cwd: &Path) -> Vec<String> {
        let folder = cwd.canonicalize().unwrap_or_else(|_| cwd.to_path_buf());
        let settings = serde_json::json!({ "trustedWorkspaces": [folder] });
        vec!["--settings".into(), settings.to_string()]
    }

    fn conversation_id(&self, home: &Path, workspace: &Path) -> Option<String> {
        let text = std::fs::read_to_string(home.join(".gemini/antigravity-cli/cache/last_conversations.json")).ok()?;
        conversation_from_cache(&text, workspace)
    }

    fn extra_context_files(&self) -> Vec<(PathBuf, String)> {
        Vec::new()
    }

    fn skill_dir(&self) -> &'static str {
        ".agents/skills"
    }

    fn trust_prompt(&self) -> Option<TrustPrompt> {
        Some(TrustPrompt::Menu { option: ANTIGRAVITY_TRUST_OPTION })
    }
}

fn shows_shells(status: &str) -> bool {
    status.match_indices("↓ ").any(|(at, mark)| {
        let rest = &status[at + mark.len()..];
        let digits = rest.chars().take_while(char::is_ascii_digit).count();
        let after = rest[digits..].strip_prefix(" shells").or_else(|| rest[digits..].strip_prefix(" shell"));
        digits > 0 && after.is_some_and(|after| after.is_empty() || after.starts_with([' ', '·']))
    })
}

pub fn adapter_for(provider: Provider) -> Option<&'static dyn ProviderAdapter> {
    match provider {
        Provider::Claude => Some(&ClaudeAdapter),
        Provider::Codex => Some(&CodexAdapter),
        Provider::Grok => Some(&GrokAdapter),
        Provider::Opencode => Some(&OpencodeAdapter),
        Provider::Antigravity => Some(&AntigravityAdapter),
        Provider::Cursor => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::test_bot;

    #[test]
    fn adapters_name_their_cli_and_how_it_reports_a_login() {
        assert_eq!((ClaudeAdapter.executable(), GrokAdapter.executable()), ("claude", "grok"));
        assert_eq!(ClaudeAdapter.login_check(), Some(LoginCheck::Json(&["auth", "status", "--json"])));
        assert_eq!(GrokAdapter.login_check(), None);
        assert!(ClaudeAdapter.rereads_context_on_resume() && !GrokAdapter.rereads_context_on_resume());
    }

    const AUTONOMOUS: [&str; 5] = [
        "--dangerously-skip-permissions",
        "--settings",
        r#"{"skipDangerousModePermissionPrompt":true,"disableClaudeAiConnectors":true,"autoMemoryEnabled":false}"#,
        "--disallowedTools",
        "AskUserQuestion",
    ];

    #[test]
    fn claude_runs_autonomously_by_default() {
        assert_eq!(ClaudeAdapter.launch_args(&test_bot("x", None), None, &CliHelp::default()), AUTONOMOUS.to_vec());
    }

    #[test]
    fn claude_passes_model_and_resume() {
        let mut expected = AUTONOMOUS.to_vec();
        expected.extend(["--model", "sonnet", "--resume", "abc-123"]);
        assert_eq!(
            ClaudeAdapter.launch_args(&test_bot("x", Some(" sonnet ")), Some("abc-123"), &CliHelp::default()),
            expected
        );
        assert_eq!(
            ClaudeAdapter.launch_args(&test_bot("x", Some("  ")), None, &CliHelp::default()),
            AUTONOMOUS.to_vec()
        );
    }

    /// The options part of `claude --help`, as Claude Code 2.1.337 prints it, and as an older one would.
    const CLAUDE_HELP: &str = "Options:\n  --chrome                              Turn on Claude in Chrome\n  --no-chrome                           Turn off Claude in Chrome\n";
    const OLDER_CLAUDE_HELP: &str = "Options:\n  --dangerously-skip-permissions        Bypass all permission checks.\n";

    #[test]
    fn claude_keeps_off_the_users_chrome_only_when_its_cli_lists_the_switch() {
        assert!(ClaudeAdapter.reads_help());
        let help = CliHelp::new(CLAUDE_HELP);
        let mut expected = AUTONOMOUS.to_vec();
        expected.push("--no-chrome");
        assert_eq!(ClaudeAdapter.launch_args(&test_bot("x", None), None, &help), expected);
        expected.extend(["--model", "sonnet", "--resume", "abc-123"]);
        assert_eq!(ClaudeAdapter.launch_args(&test_bot("x", Some("sonnet")), Some("abc-123"), &help), expected);
        for older in [CliHelp::new(OLDER_CLAUDE_HELP), CliHelp::default()] {
            for resume in [None, Some("abc-123")] {
                let args = ClaudeAdapter.launch_args(&test_bot("x", None), resume, &older);
                assert!(!args.contains(&"--no-chrome".to_string()), "an older claude refuses it: {args:?}");
            }
        }
    }

    #[test]
    fn help_lists_an_option_only_as_a_word_of_its_own() {
        let help = CliHelp::new(format!("{CLAUDE_HELP}  --disallowedTools, --disallowed-tools <tools...>\n"));
        assert!(help.lists("--no-chrome") && help.lists("--chrome"));
        assert!(help.lists("--disallowedTools") && help.lists("--disallowed-tools"));
        assert!(!CliHelp::new("  --chrome  Turn on Claude in Chrome\n").lists("--no-chrome"));
        assert!(!CliHelp::new("  --no-chrome-tabs  Something else\n").lists("--no-chrome"));
        assert!(!CliHelp::new("Start with claude --no-chromeless").lists("--no-chrome"));
        assert!(CliHelp::new("start with claude --chrome or claude --no-chrome.").lists("--no-chrome"));
        assert!(!CliHelp::default().lists("--no-chrome"));
    }

    #[test]
    fn claude_starts_without_the_users_claude_ai_connectors() {
        let off = ("ENABLE_CLAUDEAI_MCP_SERVERS".to_string(), "false".to_string());
        for model in [None, Some("sonnet")] {
            let env = ClaudeAdapter.launch_env(&test_bot("x", model));
            assert!(env.contains(&off), "{env:?}");
        }
        for other in [&CodexAdapter as &dyn ProviderAdapter, &GrokAdapter, &OpencodeAdapter, &AntigravityAdapter] {
            let env = other.launch_env(&test_bot("x", Some("m")));
            assert!(env.iter().all(|(name, _)| name != &off.0), "{:?}: {env:?}", other.provider());
        }
    }

    #[test]
    fn claudes_settings_turn_off_the_claude_ai_connectors_on_a_start_and_a_resume() {
        let all = CliHelp::new(format!("{CLAUDE_HELP}{GROK_HELP}"));
        for resume in [None, Some("abc-123")] {
            let args = ClaudeAdapter.launch_args(&test_bot("x", Some("sonnet")), resume, &all);
            let at = args.iter().position(|a| a == "--settings").expect("--settings");
            let settings: serde_json::Value = serde_json::from_str(&args[at + 1]).expect("valid JSON");
            assert_eq!(settings["disableClaudeAiConnectors"], true, "{settings}");
            for other in [&CodexAdapter as &dyn ProviderAdapter, &GrokAdapter, &OpencodeAdapter, &AntigravityAdapter] {
                let args = other.launch_args(&test_bot("x", Some("m")), resume, &all);
                assert!(!args.iter().any(|a| a.contains("disableClaudeAiConnectors")), "{args:?}");
                let env = other.launch_env(&test_bot("x", Some("m")));
                assert!(!env.iter().any(|(_, v)| v.contains("disableClaudeAiConnectors")), "{env:?}");
            }
        }
    }

    #[test]
    fn claude_starts_without_claude_codes_automatic_memory() {
        let off = ("CLAUDE_CODE_DISABLE_AUTO_MEMORY".to_string(), "1".to_string());
        let connectors_off = ("ENABLE_CLAUDEAI_MCP_SERVERS".to_string(), "false".to_string());
        for model in [None, Some("sonnet")] {
            assert_eq!(ClaudeAdapter.launch_env(&test_bot("x", model)), vec![connectors_off.clone(), off.clone()]);
        }
        for other in [&CodexAdapter as &dyn ProviderAdapter, &GrokAdapter, &OpencodeAdapter, &AntigravityAdapter] {
            let env = other.launch_env(&test_bot("x", Some("m")));
            assert!(env.iter().all(|(name, _)| name != &off.0), "{:?}: {env:?}", other.provider());
        }
    }

    #[test]
    fn claudes_settings_turn_off_automatic_memory_on_a_start_and_a_resume() {
        let all = CliHelp::new(format!("{CLAUDE_HELP}{GROK_HELP}"));
        for resume in [None, Some("abc-123")] {
            let args = ClaudeAdapter.launch_args(&test_bot("x", Some("sonnet")), resume, &all);
            let at = args.iter().position(|a| a == "--settings").expect("--settings");
            let settings: serde_json::Value = serde_json::from_str(&args[at + 1]).expect("valid JSON");
            assert_eq!(
                settings,
                serde_json::json!({
                    "skipDangerousModePermissionPrompt": true,
                    "disableClaudeAiConnectors": true,
                    "autoMemoryEnabled": false
                })
            );
            for other in [&CodexAdapter as &dyn ProviderAdapter, &GrokAdapter, &OpencodeAdapter, &AntigravityAdapter] {
                let args = other.launch_args(&test_bot("x", Some("m")), resume, &all);
                assert!(!args.iter().any(|a| a.contains("autoMemoryEnabled")), "{args:?}");
                let env = other.launch_env(&test_bot("x", Some("m")));
                assert!(!env.iter().any(|(_, v)| v.contains("autoMemoryEnabled")), "{env:?}");
            }
        }
    }

    #[test]
    fn claude_takes_an_app_chosen_session_id() {
        assert_eq!(
            ClaudeAdapter.new_session_args("6f1c0f9e-2b7a-4c39-9d3e-0f5a1b2c3d4e"),
            Some(vec!["--session-id".to_string(), "6f1c0f9e-2b7a-4c39-9d3e-0f5a1b2c3d4e".to_string()])
        );
    }

    #[test]
    fn claude_imports_agents_md() {
        assert_eq!(
            ClaudeAdapter.extra_context_files(),
            vec![(std::path::PathBuf::from("CLAUDE.md"), "@AGENTS.md\n".to_string())]
        );
        assert_eq!(ClaudeAdapter.herdr_kind(), "claude");
    }

    #[test]
    fn claude_answers_its_trust_menu() {
        use crate::runtime::TrustPrompt;
        assert_eq!(ClaudeAdapter.trust_prompt(), Some(TrustPrompt::Menu { option: "Yes, I trust this folder" }));
    }

    #[test]
    fn adapters_name_their_native_skill_folder() {
        assert_eq!(ClaudeAdapter.skill_dir(), ".claude/skills");
        assert_eq!(GrokAdapter.skill_dir(), ".agents/skills", "grok reads several; one copy avoids duplicates (S5)");
    }

    #[test]
    fn cursor_is_not_in_v1() {
        assert!(adapter_for(Provider::Claude).is_some());
        assert!(adapter_for(Provider::Grok).is_some());
        assert!(adapter_for(Provider::Codex).is_some());
        assert!(adapter_for(Provider::Opencode).is_some());
        assert!(adapter_for(Provider::Antigravity).is_some());
        assert!(adapter_for(Provider::Cursor).is_none());
    }

    #[test]
    fn grok_runs_autonomously_with_model_resume_and_its_trust_answer() {
        use crate::runtime::TrustPrompt;
        assert_eq!(GrokAdapter.launch_args(&test_bot("x", None), None, &CliHelp::default()), vec!["--always-approve"]);
        assert_eq!(
            GrokAdapter.launch_args(&test_bot("x", Some(" grok-4 ")), Some("abc"), &CliHelp::default()),
            vec!["--always-approve", "-m", "grok-4", "--resume", "abc"]
        );
        assert_eq!(GrokAdapter.new_session_args("u-1"), Some(vec!["-s".to_string(), "u-1".to_string()]));
        assert!(GrokAdapter.extra_context_files().is_empty());
        assert_eq!(GrokAdapter.herdr_kind(), "grok");
        assert_eq!(
            GrokAdapter.trust_prompt(),
            Some(TrustPrompt::Key { question: "Do you trust the contents of this directory?", key: "y" })
        );
    }

    /// Part of the options of `grok --help`, as Grok 1.0.104 prints it, and as one without the switch would.
    const GROK_HELP: &str = "Options:\n      --always-approve\n          Auto-approve all tool executions\n      --memory-flush\n          Wait for memory capture before a headless run exits\n      --no-memory\n          Disable cross-session memory for this process\n";
    const OLDER_GROK_HELP: &str = "Options:\n      --always-approve\n          Auto-approve all tool executions\n      --memory-flush\n          Wait for memory capture before a headless run exits\n";

    #[test]
    fn grok_keeps_off_the_users_memory_only_when_its_cli_lists_the_switch() {
        assert!(GrokAdapter.reads_help());
        let help = CliHelp::new(GROK_HELP);
        assert_eq!(GrokAdapter.launch_args(&test_bot("x", None), None, &help), vec!["--always-approve", "--no-memory"]);
        assert_eq!(
            GrokAdapter.launch_args(&test_bot("x", Some("grok-4")), Some("abc"), &help),
            vec!["--always-approve", "--no-memory", "-m", "grok-4", "--resume", "abc"]
        );
        for older in [CliHelp::new(OLDER_GROK_HELP), CliHelp::default()] {
            for resume in [None, Some("abc")] {
                let args = GrokAdapter.launch_args(&test_bot("x", None), resume, &older);
                assert!(!args.contains(&"--no-memory".to_string()), "a grok without it refuses it: {args:?}");
            }
        }
    }

    fn with_effort(bot: Bot, effort: &str) -> Bot {
        Bot { effort: Some(effort.into()), ..bot }
    }

    /// The effort line of `claude --help`, as Claude Code 2.1.340 prints it.
    const CLAUDE_EFFORT_HELP: &str =
        "  --effort <level>                      Effort level for the current session\n                                        (low, medium, high, xhigh, max)\n";

    #[test]
    fn each_cli_takes_its_own_effort_levels() {
        assert_eq!(effort_levels(Provider::Claude), ["low", "medium", "high", "xhigh", "max"]);
        assert_eq!(effort_levels(Provider::Codex), ["low", "medium", "high", "xhigh", "max", "ultra"]);
        assert_eq!(effort_levels(Provider::Grok), ["low", "medium", "high", "xhigh"]);
        assert!(effort_levels(Provider::Opencode).is_empty(), "OpenCode has no effort switch");
        assert_eq!(effort_levels(Provider::Antigravity), ["low", "medium", "high", "xhigh", "max"]);
        assert!(effort_levels(Provider::Cursor).is_empty());
    }

    #[test]
    fn claude_passes_an_effort_only_when_set_and_its_cli_lists_the_switch() {
        assert!(CliHelp::new(CLAUDE_EFFORT_HELP).lists("--effort"));
        let help = CliHelp::new(format!("{CLAUDE_HELP}{CLAUDE_EFFORT_HELP}"));
        let mut expected = AUTONOMOUS.to_vec();
        expected.extend(["--no-chrome", "--model", "sonnet", "--effort", "high", "--resume", "abc-123"]);
        let bot = with_effort(test_bot("x", Some("sonnet")), "high");
        assert_eq!(ClaudeAdapter.launch_args(&bot, Some("abc-123"), &help), expected);
        let mut fresh = AUTONOMOUS.to_vec();
        fresh.extend(["--no-chrome", "--effort", "max"]);
        assert_eq!(ClaudeAdapter.launch_args(&with_effort(test_bot("x", None), "max"), None, &help), fresh);
        // No effort: the CLI's own setting, with no switch.
        let args = ClaudeAdapter.launch_args(&test_bot("x", Some("sonnet")), None, &help);
        assert!(!args.contains(&"--effort".to_string()), "{args:?}");
        // A Claude Code that doesn't list it would refuse it, and the bot would not start.
        for older in [CliHelp::new(CLAUDE_HELP), CliHelp::new(OLDER_CLAUDE_HELP), CliHelp::default()] {
            for resume in [None, Some("abc-123")] {
                let args = ClaudeAdapter.launch_args(&bot, resume, &older);
                assert!(!args.contains(&"--effort".to_string()), "an older claude refuses it: {args:?}");
            }
        }
    }

    #[test]
    fn codex_passes_an_effort_as_its_config_key_only_when_set() {
        let mut expected = CODEX.to_vec();
        expected.extend(["-m", "gpt-6-astra", "-c", "model_reasoning_effort=xhigh"]);
        let bot = with_effort(test_bot("x", Some("gpt-6-astra")), "xhigh");
        assert_eq!(CodexAdapter.launch_args(&bot, None, &CliHelp::default()), expected);
        let mut resumed = vec!["resume", "01a143db"];
        resumed.extend(CODEX);
        resumed.extend(["-c", "model_reasoning_effort=low"]);
        let bot = with_effort(test_bot("x", None), "low");
        assert_eq!(CodexAdapter.launch_args(&bot, Some("01a143db"), &CliHelp::default()), resumed);
        let args = CodexAdapter.launch_args(&test_bot("x", Some("gpt-6-astra")), None, &CliHelp::default());
        assert!(!args.iter().any(|a| a.starts_with("model_reasoning_effort")), "no effort, no key: {args:?}");
    }

    #[test]
    fn grok_passes_an_effort_only_when_set_and_its_cli_lists_the_switch() {
        let help = CliHelp::new(format!(
            "{GROK_HELP}      --reasoning-effort <EFFORT>\n          Reasoning effort for reasoning models [aliases: --effort]\n"
        ));
        let bot = with_effort(test_bot("x", Some("grok-4")), "high");
        assert_eq!(
            GrokAdapter.launch_args(&bot, Some("abc"), &help),
            vec!["--always-approve", "--no-memory", "-m", "grok-4", "--reasoning-effort", "high", "--resume", "abc"]
        );
        assert_eq!(GrokAdapter.launch_args(&test_bot("x", None), None, &help), vec!["--always-approve", "--no-memory"]);
        for older in [CliHelp::new(GROK_HELP), CliHelp::default()] {
            let args = GrokAdapter.launch_args(&bot, None, &older);
            assert!(!args.contains(&"--reasoning-effort".to_string()), "a grok without it refuses it: {args:?}");
        }
    }

    #[test]
    fn a_level_its_cli_doesnt_take_and_opencode_start_on_the_clis_own_setting() {
        let all = CliHelp::new(format!("{CLAUDE_HELP}{CLAUDE_EFFORT_HELP}  --reasoning-effort <EFFORT>\n"));
        let grok = Bot { provider: Provider::Grok, ..with_effort(test_bot("x", None), "max") };
        assert_eq!(GrokAdapter.launch_args(&grok, None, &all), vec!["--always-approve"]);
        let claude = with_effort(test_bot("x", None), "turbo");
        assert!(!ClaudeAdapter.launch_args(&claude, None, &all).contains(&"--effort".to_string()));
        let opencode =
            Bot { provider: Provider::Opencode, ..with_effort(test_bot("x", Some("opencode-go/kimi-k3")), "high") };
        assert_eq!(OpencodeAdapter.launch_args(&opencode, None, &all), vec!["--standalone", "--auto"]);
        let env = OpencodeAdapter.launch_env(&opencode);
        assert!(!env.iter().any(|(_, value)| value.contains("high")), "{env:?}");
    }

    fn claude_screen(above: &str, footer: &str) -> String {
        let rule = "─".repeat(120);
        format!("{above}\n{rule}\n❯ \n{rule}\n{footer}\n")
    }

    #[test]
    fn claude_shows_a_background_shell_in_its_footer() {
        let one = claude_screen(
            "✻ Cogitated for 23s · done 11:37 AM · 1 shell still running",
            "  ⏵⏵ bypass permissions on · 1 shell · ← 1 agent · ↓ to manage",
        );
        assert!(ClaudeAdapter.background_work(&one));
        let two = claude_screen("", "  ⏵⏵ bypass permissions on · 2 shells · ↓ to manage");
        assert!(ClaudeAdapter.background_work(&two));
    }

    #[test]
    fn claude_names_its_latest_tool_call_as_the_step() {
        let screen = include_str!("../tests/fixtures/screens/claude-working.txt");
        assert_eq!(ClaudeAdapter.current_step(screen).as_deref(), Some("Reading shared memory file"));
        let grouped = claude_screen("⏺ Running 1 shell command…\n✶ Architecting… (2s)", "  ⏵⏵ bypass permissions on");
        assert_eq!(ClaudeAdapter.current_step(&grouped).as_deref(), Some("Running 1 shell command"));
    }

    #[test]
    fn claude_names_the_same_step_while_its_marker_blinks() {
        let on = include_str!("../tests/fixtures/screens/claude-working-marker-on.txt");
        let off = include_str!("../tests/fixtures/screens/claude-working-marker-off.txt");
        assert_eq!(ClaudeAdapter.current_step(on).as_deref(), Some("Spelling it out"));
        assert_eq!(ClaudeAdapter.current_step(off).as_deref(), Some("Spelling it out"));
    }

    #[test]
    fn claude_names_the_running_step_and_not_the_finished_one_above_it() {
        let earlier = "⏺ Read(src/lib.rs)\n  ⎿  Read 120 lines\n\n";
        for marker in ["⏺ ", "  "] {
            let screen = claude_screen(
                &format!("{earlier}{marker}Bash(cargo test) · 1m 5s\n  ⎿  Running…\n✶ Architecting… (2s)"),
                "  ⏵⏵ bypass permissions on",
            );
            assert_eq!(ClaudeAdapter.current_step(&screen).as_deref(), Some("Bash(cargo test)"), "{marker:?}");
            let grouped = claude_screen(
                &format!("{earlier}{marker}Running 2 shell commands… · 12s\n✶ Architecting… (2s)"),
                "  ⏵⏵ bypass permissions on",
            );
            assert_eq!(ClaudeAdapter.current_step(&grouped).as_deref(), Some("Running 2 shell commands"), "{marker:?}");
        }
    }

    #[test]
    fn claude_without_a_tool_call_has_no_step() {
        let screen = claude_screen("⏺ I'll read the tests first.", "  ⏵⏵ bypass permissions on");
        assert_eq!(ClaudeAdapter.current_step(&screen), None);
        assert_eq!(ClaudeAdapter.current_step(""), None);
        let below = claude_screen("⏺ Sure, one moment.", "  ⏺ main\n  ⎿  $ ls");
        assert_eq!(ClaudeAdapter.current_step(&below), None);
        let after = claude_screen("⏺ Read(a.rs)\n  ⎿  Read 3 lines\n\n⏺ The tests\n  pass.", "  ⏵⏵ bypass");
        assert_eq!(ClaudeAdapter.current_step(&after), None);
        let prompt = claude_screen(
            "⏺ Bash(ls)\n  ⎿  a.rs\n\n❯ [Message from user]\n  Fix the build\n\n✶ Thinking… (1s)",
            "  ⏵⏵ bypass",
        );
        assert_eq!(ClaudeAdapter.current_step(&prompt), None);
    }

    #[test]
    fn codex_has_no_step() {
        let screen = include_str!("../tests/fixtures/screens/codex-working.txt");
        assert_eq!(CodexAdapter.current_step(screen), None);
    }

    #[test]
    fn adapters_say_which_screen_readings_they_have() {
        let reads = |a: &dyn ProviderAdapter| (a.reads_step(), a.reads_background_work());
        assert_eq!(reads(&ClaudeAdapter), (true, true));
        assert_eq!(reads(&CodexAdapter), (false, true));
        assert_eq!(reads(&GrokAdapter), (true, true));
        assert_eq!(reads(&OpencodeAdapter), (false, true));
    }

    #[test]
    fn adapters_read_their_own_limit_screens() {
        let claude = include_str!("../tests/fixtures/screens/claude-limit.txt");
        let codex = include_str!("../tests/fixtures/screens/codex-limit.txt");
        let grok = include_str!("../tests/fixtures/screens/grok-limit.txt");
        let claude_working = include_str!("../tests/fixtures/screens/claude-working.txt");
        let codex_working = include_str!("../tests/fixtures/screens/codex-working.txt");
        let grok_working = include_str!("../tests/fixtures/screens/grok-working.txt");
        let none = Skip::default();
        assert!(ClaudeAdapter.usage_limit(claude, &none).is_some());
        assert!(CodexAdapter.usage_limit(codex, &none).is_some());
        assert!(GrokAdapter.usage_limit(grok, &none).is_some());
        assert_eq!(ClaudeAdapter.usage_limit(codex_working, &none), None);
        assert_eq!(CodexAdapter.usage_limit(grok_working, &none), None);
        assert_eq!(GrokAdapter.usage_limit(claude_working, &none), None);
        assert_eq!(ClaudeAdapter.usage_limit(claude_working, &none), None);
        let opencode = include_str!("../tests/fixtures/screens/opencode-limit.txt");
        assert!(OpencodeAdapter.usage_limit(opencode, &none).is_some());
        assert_eq!(OpencodeAdapter.usage_limit(claude_working, &none), None);
        assert_eq!(ClaudeAdapter.usage_limit(opencode, &none), None);
    }

    #[test]
    fn grok_names_its_spinner_line_as_the_step() {
        let screen = include_str!("../tests/fixtures/screens/grok-working.txt");
        assert_eq!(GrokAdapter.current_step(screen).as_deref(), Some("Sleep 25 seconds then echo done"));
    }

    #[test]
    fn grok_states_and_summaries_are_no_step() {
        let input = "  ╭──╮\n  │ ❯ │\n  ╰──╯";
        for state in ["Waiting for response", "Thinking"] {
            let screen = format!("   ⠸ {state}… 3s   4s\n\n{input}");
            assert_eq!(GrokAdapter.current_step(&screen), None, "{state}");
        }
        let summary = format!("     ◈ Exploring MEMORY.md, ran 1 command\n\n{input}");
        assert_eq!(GrokAdapter.current_step(&summary), None);
        let longer = format!("   ⠸ Thinking about it… 3s\n\n{input}");
        assert_eq!(GrokAdapter.current_step(&longer).as_deref(), Some("Thinking about it"));
    }

    #[test]
    fn claude_shows_the_subagents_it_waits_for_above_its_prompt() {
        let screen = claude_screen(
            "  they finish.\n✻ Waiting for 1 background agent to finish",
            "  ⏵⏵ bypass permissions on · ← 1 agent · ↓ to manage\n  ⏺ main\n  ◯ general-purpose  Run sleep 100   4s",
        );
        assert!(ClaudeAdapter.background_work(&screen));
    }

    #[test]
    fn claude_with_nothing_left_in_the_background_shows_none() {
        let done = claude_screen(
            "⏺ done\n✻ Cooked for 2s · done 11:40 AM",
            "  ⏵⏵ bypass permissions on (shift+tab to cycle) · ← 1 agent",
        );
        assert!(!ClaudeAdapter.background_work(&done), "`← 1 agent` stays after the agent finished");
        let told = claude_screen("I started 1 shell · it runs the specs", "  ⏵⏵ bypass permissions on");
        assert!(!ClaudeAdapter.background_work(&told), "text above the prompt box is not the footer");
        assert!(!ClaudeAdapter.background_work(""));
        assert!(!ClaudeAdapter.background_work("no prompt box · 1 shell"));
    }

    #[test]
    fn grok_reads_active_background_counts_above_its_composer() {
        for marker in ['○', '◎', '◉'] {
            for counts in [
                "1 command",
                "2 commands",
                "1 monitor",
                "3 monitors",
                "1 loop",
                "2 loops",
                "1 subagent",
                "12 subagents",
                "2 commands · 1 monitor · 3 loops · 4 subagents",
            ] {
                for suffix in ["", " · send a message to interrupt"] {
                    let screen = grok_screen(&format!("{marker} {counts} still running{suffix}"));
                    assert!(GrokAdapter.background_work(&screen), "{screen}");
                }
            }
        }
    }

    fn grok_screen(status: &str) -> String {
        format!("  /tmp/project                  23K / 256K │ [Dashboard]\n\n{status}\n\n  ╭─────────╮\n  │ ❯       │\n  ╰─────────╯\n  Shift+Tab:mode │ Ctrl+x:shortcuts\n")
    }

    #[test]
    fn grok_reads_the_older_header_count() {
        for marker in ['⋅', ':', '⸬', '⁙', '.', '·'] {
            let screen = grok_screen("").replacen("23K / 256K │", &format!("23K / 256K {marker} 12 │"), 1);
            assert!(GrokAdapter.background_work(&screen), "{screen}");
        }
    }

    #[test]
    fn grok_reads_active_dock_rows_without_counting_completed_rows() {
        assert!(GrokAdapter.background_work(include_str!("../tests/fixtures/screens/grok-background.txt")));
        assert!(!GrokAdapter.background_work(include_str!("../tests/fixtures/screens/grok-background-done.txt")));
        for marker in ['⋅', ':', '⸬', '⁙', '.', '·'] {
            for group in ["Tasks", "Subagents", "Monitors", "Loops"] {
                assert!(GrokAdapter.background_work(&grok_screen(&format!(
                    "▾ {group} 2\n{marker} Run check 10s\n✓ Finished check 2s"
                ))));
                assert!(
                    GrokAdapter.background_work(&grok_screen(&format!("▸ {group} 1"))),
                    "hidden rows must not be stopped"
                );
            }
        }
        for dock in [
            "▾ Tasks 2\n✓ Finished check 2s\n✗ Failed check 3s",
            "▸ Tasks 0",
            "⋅ Run check 10s",
            "▾ Tasks 1\nConversation text\n⋅ Run check 10s",
            "❯ ▸ Tasks 1",
            "▾ Tasks 1\n✓ Finished check 2s\nAll done.",
        ] {
            assert!(!GrokAdapter.background_work(&grok_screen(dock)), "{dock}");
        }
    }

    #[test]
    fn grok_ignores_finished_jobs_and_conversation_text() {
        for status in [
            "",
            "○ 0 commands still running",
            "○ 1 command finished",
            "○ 2 commands completed",
            "○ 1 command still running yesterday",
            "I started 2 commands still running",
            "❯ ○ 2 commands still running",
            "○ 1 command · 0 subagents still running",
            "○ -1 commands still running",
            "○ 1 commands · still running",
            "○ 1 unknown still running",
        ] {
            let screen = grok_screen(status);
            assert!(!GrokAdapter.background_work(&screen), "{screen}");
        }
        let old_status = grok_screen("○ 2 commands still running\nAll done.");
        assert!(!GrokAdapter.background_work(&old_status));
        assert!(!GrokAdapter.background_work("○ 2 commands still running"));
        assert!(!GrokAdapter.background_work(&grok_screen("").replace("23K / 256K │", "23K / 256K · 0 │")));
        assert!(!GrokAdapter.background_work(&grok_screen("The old header was · 2 │ [Dashboard]")));
        assert!(!GrokAdapter.background_work(&claude_screen("", "  ⏵⏵ bypass permissions on · 1 shell")));
        assert!(!GrokAdapter.background_work(include_str!("../tests/fixtures/screens/grok-working.txt")));
    }

    const CODEX: [&str; 16] = [
        "--dangerously-bypass-approvals-and-sandbox",
        "--no-daemon",
        "-c",
        "check_for_update_on_startup=false",
        "-c",
        "features.computer_use=false",
        "-c",
        "features.browser_use=false",
        "-c",
        "features.browser_use_external=false",
        "-c",
        "features.in_app_browser=false",
        "-c",
        "features.memories=false",
        "-c",
        "plugins.unified-computer-use@openai-bundled.enabled=false",
    ];

    #[test]
    fn codex_keeps_off_computer_use_browsers_and_the_users_memories_in_a_form_every_version_takes() {
        assert!(!CodexAdapter.reads_help());
        for resume in [None, Some("01a143db-8973-7a12-837a-0d8dc3e76759")] {
            let args = CodexAdapter.launch_args(&test_bot("x", Some("gpt-6-astra")), resume, &CliHelp::default());
            let configs: Vec<&str> = args.windows(2).filter(|w| w[0] == "-c").map(|w| w[1].as_str()).collect();
            for off in [
                "features.computer_use=false",
                "features.browser_use=false",
                "features.browser_use_external=false",
                "features.in_app_browser=false",
                "features.memories=false",
                "plugins.unified-computer-use@openai-bundled.enabled=false",
            ] {
                assert!(configs.contains(&off), "{off} missing: {args:?}");
            }
            assert!(!args.iter().any(|a| a == "--disable" || a == "--enable"), "refused when unknown: {args:?}");
            assert!(!configs.iter().any(|c| c.starts_with("features.plugins")), "plugins stay on: {args:?}");
            assert!(!configs.iter().any(|c| c.starts_with("mcp_servers.")), "refused when unconfigured: {args:?}");
        }
    }

    #[test]
    fn codex_runs_autonomously_without_the_shared_daemon() {
        assert_eq!(CodexAdapter.launch_args(&test_bot("x", None), None, &CliHelp::default()), CODEX.to_vec());
        let mut expected = CODEX.to_vec();
        expected.extend(["-m", "gpt-6-astra"]);
        assert_eq!(
            CodexAdapter.launch_args(&test_bot("x", Some(" gpt-6-astra ")), None, &CliHelp::default()),
            expected
        );
    }

    #[test]
    fn codex_resumes_with_its_subcommand() {
        let mut expected = vec!["resume", "01a143db-8973-7a12-837a-0d8dc3e76759"];
        expected.extend(CODEX);
        assert_eq!(
            CodexAdapter.launch_args(
                &test_bot("x", None),
                Some("01a143db-8973-7a12-837a-0d8dc3e76759"),
                &CliHelp::default()
            ),
            expected
        );
    }

    #[test]
    fn codex_facts() {
        use crate::runtime::TrustPrompt;
        assert_eq!((CodexAdapter.executable(), CodexAdapter.herdr_kind()), ("codex", "codex"));
        assert_eq!(CodexAdapter.new_session_args("u-1"), None, "codex cannot take an app-chosen id");
        assert!(
            CodexAdapter.session_id_from_sbot()
                && !ClaudeAdapter.session_id_from_sbot()
                && !GrokAdapter.session_id_from_sbot()
        );
        assert!(CodexAdapter.extra_context_files().is_empty());
        assert_eq!(CodexAdapter.skill_dir(), ".agents/skills");
        assert_eq!(CodexAdapter.trust_prompt(), Some(TrustPrompt::Menu { option: "Trust and continue" }));
        assert!(CodexAdapter.rereads_context_on_resume());
        assert!(!CodexAdapter.wakes_after_background_work());
        assert!(ClaudeAdapter.wakes_after_background_work() && GrokAdapter.wakes_after_background_work());
        assert_eq!(CodexAdapter.sign_in_text(), Some("1. Sign in with ChatGPT"));
        assert_eq!((ClaudeAdapter.sign_in_text(), GrokAdapter.sign_in_text()), (None, None));
        assert_eq!(CodexAdapter.login_check(), Some(LoginCheck::ExitStatus(&["login", "status"])));
        assert_eq!(ClaudeAdapter.login_check(), Some(LoginCheck::Json(&["auth", "status", "--json"])));
        assert_eq!(GrokAdapter.login_check(), None);
    }

    #[test]
    fn codex_shows_a_background_terminal_in_its_footer() {
        let screen = "• I'll start it.\n  Worked for 9s • 10:54\n  1 background terminal running · /ps to view · /stop to close\n› Ask Codex to do anything\n";
        assert!(CodexAdapter.background_work(screen));
        assert!(CodexAdapter.background_work("  2 background terminals running · /ps to view\n› \n"));
        assert!(!CodexAdapter.background_work("  Worked for 9s • 10:55\n› Ask Codex to do anything\n"));
        assert!(
            !CodexAdapter.background_work("› Message from the user: why does it say 1 background terminal running?\n"),
            "prompt text is not codex's footer"
        );
    }

    #[test]
    fn opencode_runs_standalone_and_autonomous() {
        let bot = test_bot("x", Some(" opencode-go/kimi-k3 "));
        assert_eq!(OpencodeAdapter.launch_args(&bot, None, &CliHelp::default()), vec!["--standalone", "--auto"]);
        assert_eq!(
            OpencodeAdapter.launch_args(&bot, Some("ses_abc"), &CliHelp::default()),
            vec!["--standalone", "--auto", "-s", "ses_abc"]
        );
    }

    #[test]
    fn opencode_takes_an_app_chosen_id_in_its_own_form() {
        let uuid = "6f1c0f9e-2b7a-4c39-9d3e-0f5a1b2c3d4e";
        assert_eq!(OpencodeAdapter.cli_session_id(uuid), "ses_6f1c0f9e2b7a4c399d3e0f5a1b2c3d4e");
        assert_eq!(ClaudeAdapter.cli_session_id(uuid), uuid);
        assert_eq!(GrokAdapter.cli_session_id(uuid), uuid);
        assert_eq!(OpencodeAdapter.new_session_args("ses_x"), Some(vec!["-s".to_string(), "ses_x".to_string()]));
    }

    fn opencode_env(model: Option<&str>) -> (std::collections::BTreeMap<String, String>, serde_json::Value) {
        let env: std::collections::BTreeMap<_, _> =
            OpencodeAdapter.launch_env(&test_bot("x", model)).into_iter().collect();
        let config = serde_json::from_str(&env["OPENCODE_CONFIG_CONTENT"]).expect("valid JSON");
        (env, config)
    }

    #[test]
    fn opencode_launch_env_carries_its_config() {
        let (env, config) = opencode_env(None);
        assert_eq!(env.keys().collect::<Vec<_>>(), ["OPENCODE_CONFIG_CONTENT", "OPENCODE_DISABLE_AUTOUPDATE"]);
        assert_eq!(env["OPENCODE_DISABLE_AUTOUPDATE"], "1");
        assert_eq!(
            config,
            serde_json::json!({"permission": {"question": "deny"}, "websearch": {"provider": "random"}})
        );
        let (_, config) = opencode_env(Some(" opencode-go/kimi-k3 "));
        assert_eq!(config["model"], "opencode-go/kimi-k3");
        let (_, config) = opencode_env(Some(r#"a/"b\c"#));
        assert_eq!(config["model"], r#"a/"b\c"#);
    }

    #[test]
    fn opencode_facts() {
        assert_eq!((OpencodeAdapter.executable(), OpencodeAdapter.herdr_kind()), ("opencode", "opencode"));
        assert_eq!(OpencodeAdapter.provider(), Provider::Opencode);
        assert_eq!(OpencodeAdapter.skill_dir(), ".agents/skills");
        assert_eq!((OpencodeAdapter.trust_prompt(), OpencodeAdapter.sign_in_text()), (None, None));
        assert!(OpencodeAdapter.rereads_context_on_resume() && OpencodeAdapter.wakes_after_background_work());
        assert!(!OpencodeAdapter.session_id_from_sbot());
        assert!(OpencodeAdapter.extra_context_files().is_empty());
        assert_eq!(OpencodeAdapter.interrupt_keys(), ["esc", "esc"]);
        assert!(OpencodeAdapter.keeps_its_model_on_resume());
        assert!(!ClaudeAdapter.keeps_its_model_on_resume() && !CodexAdapter.keeps_its_model_on_resume());
        for adapter in [&ClaudeAdapter as &dyn ProviderAdapter, &CodexAdapter, &GrokAdapter, &AntigravityAdapter] {
            assert_eq!(adapter.interrupt_keys(), ["esc"]);
        }
    }

    /// The effort line of `agy --help`.
    const AGY_EFFORT_HELP: &str = "      --effort\n          Set the reasoning effort for the current CLI session (low through max)\n";

    #[test]
    fn antigravity_runs_unattended_and_resumes_a_conversation() {
        use crate::runtime::TrustPrompt;
        let bot = with_effort(test_bot("x", Some(" gemini-3.1-pro-high ")), "high");
        assert_eq!(
            AntigravityAdapter.launch_args(&test_bot("x", None), None, &CliHelp::default()),
            vec!["--dangerously-skip-permissions"]
        );
        let help = CliHelp::new(AGY_EFFORT_HELP);
        assert_eq!(
            AntigravityAdapter.launch_args(&bot, Some("a1b2c3d4-e5f6-7890-abcd-ef1234567890"), &help),
            vec![
                "--dangerously-skip-permissions",
                "--model",
                "gemini-3.1-pro-high",
                "--effort",
                "high",
                "--conversation",
                "a1b2c3d4-e5f6-7890-abcd-ef1234567890",
            ]
        );
        assert!(AntigravityAdapter.reads_help());
        let without = AntigravityAdapter.launch_args(&bot, None, &CliHelp::default());
        assert!(!without.iter().any(|arg| arg == "--effort"), "an agy without it refuses it: {without:?}");
        assert_eq!(
            (AntigravityAdapter.executable(), AntigravityAdapter.herdr_kind(), AntigravityAdapter.provider()),
            ("agy", "agy", Provider::Antigravity)
        );
        assert_eq!(AntigravityAdapter.skill_dir(), ".agents/skills");
        assert_eq!(AntigravityAdapter.login_check(), Some(LoginCheck::ExitStatus(&["login", "--status"])));
        assert_eq!(AntigravityAdapter.trust_prompt(), Some(TrustPrompt::Menu { option: ANTIGRAVITY_TRUST_OPTION }));
        assert!(!AntigravityAdapter.rereads_context_on_resume());
        assert!(AntigravityAdapter.new_session_args("fresh").is_none());
        assert!(AntigravityAdapter.extra_context_files().is_empty());
        assert!(AntigravityAdapter.launch_env(&bot).is_empty());
    }

    #[test]
    fn antigravity_trusts_the_bot_folder_for_this_session_only() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("bots/scout");
        std::fs::create_dir_all(&nested).unwrap();
        let args = AntigravityAdapter.cwd_args(&nested);
        assert_eq!(args[0], "--settings");
        let settings: serde_json::Value = serde_json::from_str(&args[1]).unwrap();
        let trusted = settings["trustedWorkspaces"].as_array().unwrap();
        assert_eq!(trusted.len(), 1);
        assert_eq!(trusted[0], nested.canonicalize().unwrap().to_string_lossy().as_ref());
        let quoted = dir.path().join("say \"hi\"");
        std::fs::create_dir_all(&quoted).unwrap();
        let args = AntigravityAdapter.cwd_args(&quoted);
        let settings: serde_json::Value = serde_json::from_str(&args[1]).unwrap();
        assert_eq!(settings["trustedWorkspaces"][0], quoted.canonicalize().unwrap().to_string_lossy().as_ref());
    }

    #[test]
    fn antigravity_reads_the_conversation_cached_for_its_folder() {
        let home = tempfile::tempdir().unwrap();
        let cache = home.path().join(".gemini/antigravity-cli/cache");
        std::fs::create_dir_all(&cache).unwrap();
        let folder = home.path().join("bots/scout");
        std::fs::create_dir_all(&folder).unwrap();
        let id = "a1b2c3d4-e5f6-7890-abcd-ef1234567890";
        let body = serde_json::json!({ folder.canonicalize().unwrap().to_string_lossy(): id, "/other": "nope", "/blank": "  " });
        std::fs::write(cache.join("last_conversations.json"), body.to_string()).unwrap();
        assert_eq!(AntigravityAdapter.conversation_id(home.path(), &folder).as_deref(), Some(id));
        assert_eq!(AntigravityAdapter.conversation_id(home.path(), Path::new("/missing")), None);
        std::fs::write(cache.join("last_conversations.json"), "not json").unwrap();
        assert_eq!(AntigravityAdapter.conversation_id(home.path(), &folder), None);
        std::fs::remove_file(cache.join("last_conversations.json")).unwrap();
        assert_eq!(AntigravityAdapter.conversation_id(home.path(), &folder), None);
        assert_eq!(ClaudeAdapter.conversation_id(home.path(), &folder), None);
    }

    #[test]
    fn opencode_shows_background_shells_on_its_status_line() {
        let working = include_str!("../tests/fixtures/screens/opencode-working.txt");
        let idle = include_str!("../tests/fixtures/screens/opencode-idle-bg.txt");
        let echo = include_str!("../tests/fixtures/screens/opencode-multiline-echo.txt");
        assert!(OpencodeAdapter.background_work(working));
        assert!(OpencodeAdapter.background_work(idle));
        assert!(!OpencodeAdapter.background_work(echo));
        let told = "  ┃  ↓ 1 shell is what the footer says\n\n  /…/Bots/scout  8.3K (1%)  ctrl+p commands\n";
        assert!(!OpencodeAdapter.background_work(told), "only the status line counts");
        assert!(OpencodeAdapter.background_work("  /…/Bots/scout  ↓ 10 shells · 9.4K (1%)  ctrl+p commands\n"));
        assert!(!OpencodeAdapter.background_work("  /…/Bots/scout  ↓ 1 shellfish  ctrl+p commands\n"));
    }
}
