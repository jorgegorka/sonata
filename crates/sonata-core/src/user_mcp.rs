//! The MCP servers the user added to their own Claude Code and Codex. The bots of that CLI start with them too, since
//! Sonata can't turn one off by name (`delivery-settings.md`, "Launch guards"), so the setup check names them.
//!
//! Only the names are read. A server's command, arguments, environment, address and headers can hold secrets: they
//! are skipped as they are parsed, and never reach anything Sonata keeps, logs or shows. A configuration that is
//! missing or can't be read names no server, and no error is logged, since a parser's error can quote the file.
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::model::Provider;

/// Where the user's own CLIs keep the MCP servers they added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpConfigs {
    /// Claude Code's own configuration file: its top-level `mcpServers` are the user's, in every folder.
    pub claude: PathBuf,
    /// Codex's configuration file, with a `[mcp_servers.<name>]` table for each server.
    pub codex: PathBuf,
}

impl McpConfigs {
    /// Where Claude Code and Codex keep them by default, in the home folder `home`.
    pub fn in_home(home: &Path) -> Self {
        Self { claude: home.join(".claude.json"), codex: home.join(".codex").join("config.toml") }
    }
}

/// An MCP server from the user's own setup of a CLI, whose bots can use its tools.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServer {
    pub name: String,
    pub provider: Provider,
}

/// The MCP servers the user's own setup gives the bots of `providers`: Claude Code's, then Codex's, each by name.
pub fn user_mcp_servers(configs: &McpConfigs, providers: &[Provider]) -> Vec<McpServer> {
    let readers: [(Provider, fn(&McpConfigs) -> Vec<String>); 2] =
        [(Provider::Claude, |c| claude_servers(&c.claude)), (Provider::Codex, |c| codex_servers(&c.codex))];
    let mut servers = Vec::new();
    for (provider, read) in readers.into_iter().filter(|(p, _)| providers.contains(p)) {
        servers.extend(read(configs).iter().filter_map(|name| shown(name)).map(|name| McpServer { name, provider }));
    }
    servers
}

/// Claude Code's configuration, as far as the user's MCP servers go: their names, every value skipped unread.
#[derive(Deserialize)]
struct ClaudeConfig {
    #[serde(default, rename = "mcpServers")]
    mcp_servers: Option<std::collections::BTreeMap<String, serde::de::IgnoredAny>>,
}

/// The names of the servers the user added to Claude Code for every folder (`claude mcp add --scope user`). A
/// folder's own servers, under `projects`, are left out: a bot starts in its own folder, not in one of the user's.
fn claude_servers(path: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(path) else { return Vec::new() };
    match serde_json::from_str::<ClaudeConfig>(&text) {
        Ok(config) => config.mcp_servers.unwrap_or_default().into_keys().collect(),
        Err(_) => Vec::new(),
    }
}

/// Codex's configuration, as far as its MCP servers go: their names and whether each is on.
#[derive(Deserialize)]
struct CodexConfig {
    #[serde(default)]
    mcp_servers: std::collections::BTreeMap<String, CodexServer>,
}

/// Of a Codex server, only `enabled` is read; every other key is skipped unread.
#[derive(Deserialize)]
struct CodexServer {
    #[serde(default = "on")]
    enabled: bool,
}

fn on() -> bool {
    true
}

/// The names of the Codex servers that are on: a server with `enabled = false` doesn't start.
fn codex_servers(path: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(path) else { return Vec::new() };
    match toml::from_str::<CodexConfig>(&text) {
        Ok(config) => {
            config.mcp_servers.into_iter().filter(|(_, server)| server.enabled).map(|(name, _)| name).collect()
        }
        Err(_) => Vec::new(),
    }
}

/// A server's name on one line, without control characters; none when nothing is left.
fn shown(name: &str) -> Option<String> {
    let name: String = crate::envelope::flat(name).chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Values that stand for secrets in the fixtures: none may reach what the reader returns.
    const SECRETS: [&str; 5] =
        ["sk-claude-secret", "claude-header-secret", "codex-env-secret", "codex-arg-secret", "https://mcp.example.com"];

    const CLAUDE: &str = r#"{
      "numStartups": 12,
      "oauthAccount": { "emailAddress": "someone@example.com" },
      "mcpServers": {
        "playwright": { "type": "stdio", "command": "npx", "args": ["@playwright/mcp@latest"], "env": { "API_KEY": "sk-claude-secret" } },
        "linear": { "type": "http", "url": "https://mcp.example.com/sse", "headers": { "Authorization": "Bearer claude-header-secret" } }
      },
      "projects": { "/Users/someone/shop": { "mcpServers": { "local-only": { "command": "local" } } } }
    }"#;

    const CODEX: &str = r#"
model = "gpt-6"

[mcp_servers.node_repl]
command = "node"
args = ["repl.js", "--token", "codex-arg-secret"]

[mcp_servers.node_repl.env]
TOKEN = "codex-env-secret"

[mcp_servers.github]
url = "https://mcp.example.com/github"
bearer_token_env_var = "GITHUB_TOKEN"

[mcp_servers.turned_off]
command = "off"
enabled = false

[profiles.work]
model = "gpt-6-mini"
"#;

    fn home() -> tempfile::TempDir {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join(".codex")).unwrap();
        home
    }

    fn with(claude: Option<&str>, codex: Option<&str>) -> (tempfile::TempDir, McpConfigs) {
        let home = home();
        let configs = McpConfigs::in_home(home.path());
        if let Some(text) = claude {
            std::fs::write(&configs.claude, text).unwrap();
        }
        if let Some(text) = codex {
            std::fs::write(&configs.codex, text).unwrap();
        }
        (home, configs)
    }

    fn names(servers: &[McpServer]) -> Vec<(String, Provider)> {
        servers.iter().map(|s| (s.name.clone(), s.provider)).collect()
    }

    fn named(pairs: &[(&str, Provider)]) -> Vec<(String, Provider)> {
        pairs.iter().map(|(name, provider)| (name.to_string(), *provider)).collect()
    }

    #[test]
    fn the_configs_are_claude_codes_and_codexs_own_files_in_the_home_folder() {
        let configs = McpConfigs::in_home(Path::new("/home/someone"));
        assert_eq!(configs.claude, Path::new("/home/someone/.claude.json"));
        assert_eq!(configs.codex, Path::new("/home/someone/.codex/config.toml"));
    }

    #[test]
    fn the_users_servers_are_named_by_provider_claude_first_and_by_name() {
        let (_home, configs) = with(Some(CLAUDE), Some(CODEX));
        let servers = user_mcp_servers(&configs, &[Provider::Codex, Provider::Claude, Provider::Codex]);
        assert_eq!(
            names(&servers),
            named(&[
                ("linear", Provider::Claude),
                ("playwright", Provider::Claude),
                ("github", Provider::Codex),
                ("node_repl", Provider::Codex),
            ]),
            "a folder's own Claude servers and a Codex server turned off are not the user's everywhere"
        );
    }

    #[test]
    fn only_the_providers_the_bots_use_are_read() {
        let (_home, configs) = with(Some(CLAUDE), Some(CODEX));
        let codex = user_mcp_servers(&configs, &[Provider::Codex]);
        assert_eq!(names(&codex), named(&[("github", Provider::Codex), ("node_repl", Provider::Codex)]));
        let claude = user_mcp_servers(&configs, &[Provider::Claude, Provider::Grok]);
        assert_eq!(names(&claude), named(&[("linear", Provider::Claude), ("playwright", Provider::Claude)]));
        assert!(user_mcp_servers(&configs, &[Provider::Grok, Provider::Opencode, Provider::Antigravity]).is_empty());
        assert!(user_mcp_servers(&configs, &[]).is_empty());
    }

    #[test]
    fn nothing_but_the_names_is_returned() {
        let (_home, configs) = with(Some(CLAUDE), Some(CODEX));
        let servers = user_mcp_servers(&configs, &[Provider::Claude, Provider::Codex]);
        assert_eq!(servers.len(), 4);
        let shown = serde_json::to_string(&servers).unwrap();
        for secret in SECRETS {
            assert!(!shown.contains(secret), "{secret} reached {shown}");
        }
        assert!(!format!("{servers:?}").contains("secret"));
    }

    #[test]
    fn a_missing_or_unreadable_config_names_no_server() {
        let both = [Provider::Claude, Provider::Codex];
        let (_home, configs) = with(None, None);
        assert!(user_mcp_servers(&configs, &both).is_empty(), "missing");

        let broken_codex = "[mcp_servers.node_repl\ncommand = \"node --token codex-arg-secret\"\n";
        let (_home, configs) = with(Some("{ \"mcpServers\": { \"playwright\": "), Some(broken_codex));
        assert!(user_mcp_servers(&configs, &both).is_empty(), "not JSON or TOML");

        let (_home, configs) =
            with(Some(r#"{ "mcpServers": ["playwright"] }"#), Some("mcp_servers = [\"node_repl\"]\n"));
        assert!(user_mcp_servers(&configs, &both).is_empty(), "not a table of servers");

        let (_home, configs) = with(Some(r#"{ "mcpServers": null }"#), Some("model = \"gpt-6\"\n"));
        assert!(user_mcp_servers(&configs, &both).is_empty(), "no servers");

        let home = home();
        let configs = McpConfigs::in_home(home.path());
        std::fs::create_dir_all(&configs.claude).unwrap();
        std::fs::create_dir_all(&configs.codex).unwrap();
        assert!(user_mcp_servers(&configs, &both).is_empty(), "a folder, not a file");
    }

    #[test]
    fn one_unreadable_config_leaves_the_others_servers() {
        let (_home, configs) = with(Some("not json"), Some(CODEX));
        let servers = user_mcp_servers(&configs, &[Provider::Claude, Provider::Codex]);
        assert_eq!(names(&servers), named(&[("github", Provider::Codex), ("node_repl", Provider::Codex)]));
    }

    #[test]
    fn a_name_stays_on_one_line_and_a_blank_name_is_left_out() {
        let claude = r#"{ "mcpServers": { "two\nlines": {}, "  ": {} } }"#;
        let codex = "[mcp_servers.\"tab\\there\"]\ncommand = \"x\"\n[mcp_servers.\"\"]\ncommand = \"y\"\n";
        let (_home, configs) = with(Some(claude), Some(codex));
        let servers = user_mcp_servers(&configs, &[Provider::Claude, Provider::Codex]);
        assert_eq!(names(&servers), named(&[("two lines", Provider::Claude), ("tab here", Provider::Codex)]));
    }
}
