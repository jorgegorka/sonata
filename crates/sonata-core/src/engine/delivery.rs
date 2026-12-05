//! Delivery settings: how a project delivers code, set up once per project by whoever looks after its code.
use std::ffi::OsString;

use super::git::{self, GitError};
use super::*;
use crate::ids::now;
use crate::workflow::gates::{vendor, vendor_name};

/// The oldest Git whose worktree commands the engine relies on.
const OLDEST_GIT: (u32, u32) = (2, 17);
/// A step bot with this skill makes its own copy of the code: the Development pack's coordinator.
const OWN_COPY_SKILL: &str = "dev-delivery";

impl Engine {
    /// The PATH of the engine's Git commands: the login shell's, once it is read. Until then, the inherited one.
    pub fn set_command_path(&self, path: String) {
        *self.inner.command_path.write().unwrap() = Some(path.into());
    }

    fn command_path(&self) -> Option<OsString> {
        self.inner.command_path.read().unwrap().clone()
    }

    /// Git in `dir`, with the engine's settings and PATH.
    pub(super) fn git(&self, dir: &Path, args: &[&str]) -> std::result::Result<String, GitError> {
        git::run(git::command(self.command_path().as_deref(), Some(dir), args), git::TIMEOUT)
    }

    /// The saved settings, and the rules a bot or workflow edit broke since. Runs no Git.
    pub fn delivery_settings(&self) -> Result<DeliveryView> {
        let settings = self.store.delivery_settings()?;
        let problems = match &settings {
            Some(saved) => self.broken_rules(&saved.workflows, &saved.roles)?.iter().map(problem).collect(),
            None => Vec::new(),
        };
        Ok(DeliveryView { settings, problems })
    }

    pub fn save_delivery_settings(&self, input: DeliverySettingsInput) -> Result<DeliveryView> {
        self.store.require_active()?;
        let settings = self.checked_delivery(tidy(input))?;
        self.store.save_delivery_settings(&settings)?;
        self.delivery_settings()
    }

    fn checked_delivery(&self, input: DeliverySettingsInput) -> Result<DeliverySettings> {
        self.require_git()?;
        let repository = self.checkout_root(&input.repository)?;
        if !self.local_branch(&repository, &input.base_branch) {
            return Err(Refusal::DeliveryBaseBranchUnknown { branch: input.base_branch }.into());
        }
        if input.test_command.contains(['\n', '\r']) {
            return Err(Refusal::DeliveryTestCommandLines.into());
        }
        if let Some(broken) = self.broken_rules(&input.workflows, &input.roles)?.into_iter().next() {
            return Err(broken.into());
        }
        let publication = input.publication.map(|p| self.checked_publication(&repository, p)).transpose()?;
        Ok(DeliverySettings {
            repository: repository.to_string_lossy().into_owned(),
            base_branch: input.base_branch,
            separate_copies: input.separate_copies,
            workflows: input.workflows,
            test_command: input.test_command,
            test_environment: input.test_environment,
            browser_qa: input.browser_qa,
            roles: input.roles,
            publication,
        })
    }

    fn require_git(&self) -> Result<()> {
        let version = git::run(git::command(self.command_path().as_deref(), None, &["--version"]), git::TIMEOUT);
        match version.ok().as_deref().and_then(git_version) {
            Some(found) if found >= OLDEST_GIT => Ok(()),
            _ => Err(Refusal::DeliveryGitMissing.into()),
        }
    }

    /// The canonical top folder of the checkout at `path`, outside Sonata's own folders.
    fn checkout_root(&self, path: &str) -> Result<PathBuf> {
        let not_git = || Refusal::DeliveryRepositoryNotGit { path: path.to_string() };
        let folder = Some(Path::new(path))
            .filter(|p| p.is_absolute())
            .and_then(|p| p.canonicalize().ok())
            .filter(|p| p.is_dir() && p.to_str().is_some())
            .ok_or_else(not_git)?;
        let top = self.git(&folder, &["rev-parse", "--show-toplevel"]).ok();
        if top.and_then(|top| Path::new(top.trim_end_matches('\n')).canonicalize().ok()) != Some(folder.clone()) {
            return Err(not_git().into());
        }
        let sonata = [self.inner.cfg.paths.data_dir.clone(), self.bots_root()];
        if sonata.iter().filter_map(|root| root.canonicalize().ok()).any(|root| folder.starts_with(root)) {
            return Err(Refusal::DeliveryRepositoryInsideSonata.into());
        }
        Ok(folder)
    }

    /// `name` is a valid branch name.
    fn branch_name(&self, repository: &Path, name: &str) -> bool {
        self.git(repository, &["check-ref-format", &format!("refs/heads/{name}")]).is_ok()
    }

    /// `name` is a local branch of `repository` that points at a commit.
    fn local_branch(&self, repository: &Path, name: &str) -> bool {
        self.branch_name(repository, name)
            && self
                .git(repository, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{name}^{{commit}}")])
                .is_ok()
    }

    /// Where draft pull requests would go: the remote's one https or ssh push address, and the forge repository
    /// it names.
    fn checked_publication(&self, repository: &Path, input: PublicationInput) -> Result<Publication> {
        let remote = input.remote;
        if remote.is_empty() || remote.starts_with('-') {
            return Err(Refusal::DeliveryRemoteUnknown { remote }.into());
        }
        let pushes = match self.git(repository, &["remote", "get-url", "--push", "--all", &remote]) {
            Ok(pushes) => pushes,
            Err(_) => return Err(Refusal::DeliveryRemoteUnknown { remote }.into()),
        };
        let found = match pushes.lines().collect::<Vec<_>>()[..] {
            [url] => remote_identity(url).map(|identity| (url.to_string(), identity)),
            _ => None,
        };
        let Some((remote_url, identity)) = found else {
            return Err(Refusal::DeliveryRemoteUnsupported { remote }.into());
        };
        if input.target.is_empty() || !self.branch_name(repository, &input.target) {
            return Err(Refusal::DeliveryTargetRequired.into());
        }
        Ok(Publication {
            forge: input.forge,
            remote,
            target: input.target,
            remote_url,
            repository: identity,
            allowed_at: now(),
        })
    }

    /// The rules that need no Git and that the settings break now, each once: what a later bot or workflow edit
    /// can break.
    fn broken_rules(&self, workflows: &[String], roles: &DeliveryRoles) -> Result<Vec<Refusal>> {
        let mut broken = Vec::new();
        for id in workflows {
            match self.store.get_workflow(id)?.filter(|w| w.project_id == self.store.project_key()) {
                None => broken.push(Refusal::WorkflowNotFound(id.clone())),
                Some(workflow) if self.prepares_own_copy(&workflow)? => {
                    broken.push(Refusal::DeliveryWorkflowOwnCopy { workflow: workflow.name })
                }
                Some(_) => {}
            }
        }
        broken.extend(self.role_rules(roles)?);
        let mut once = Vec::new();
        for rule in broken {
            if !once.contains(&rule) {
                once.push(rule);
            }
        }
        Ok(once)
    }

    /// A step bot of `workflow` has the skill with which the Development pack makes its own copy.
    fn prepares_own_copy(&self, workflow: &Workflow) -> Result<bool> {
        for step in workflow.def.steps.iter().filter(|s| s.kind.is_bot() && !s.bot_id.is_empty()) {
            if self.store.skills_of(&step.bot_id)?.iter().any(|skill| skill.slug == OWN_COPY_SKILL) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn role_rules(&self, roles: &DeliveryRoles) -> Result<Vec<Refusal>> {
        let mut broken = Vec::new();
        let mut bot = |id: &Option<String>| -> Result<Option<Bot>> {
            let Some(id) = id else { return Ok(None) };
            let found = self.store.get_bot(id)?.filter(|b| b.project_id == self.store.project_key());
            if found.is_none() {
                broken.push(Refusal::DeliveryRoleMissing);
            }
            Ok(found)
        };
        let (writer, reviewer, qa) = (bot(&roles.writer)?, bot(&roles.reviewer)?, bot(&roles.qa)?);
        if let Some(writer) = writer {
            let reviews = |vendor| Refusal::DeliveryReviewerSameVendor { vendor };
            let tests = |vendor| Refusal::DeliveryTesterSameVendor { vendor };
            broken.extend(reviewer.and_then(|other| pair_rule(&writer, &other, reviews)));
            broken.extend(qa.and_then(|other| pair_rule(&writer, &other, tests)));
        }
        Ok(broken)
    }
}

fn problem(rule: &Refusal) -> Problem {
    Problem { code: rule.code().to_string(), params: rule.params() }
}

/// Trims what the admin typed, drops a workflow ticked twice and a role left empty.
fn tidy(input: DeliverySettingsInput) -> DeliverySettingsInput {
    let mut workflows: Vec<String> = Vec::new();
    for id in input.workflows {
        if !workflows.contains(&id) {
            workflows.push(id);
        }
    }
    let role = |id: Option<String>| id.map(|id| id.trim().to_string()).filter(|id| !id.is_empty());
    let roles = input.roles;
    DeliverySettingsInput {
        base_branch: input.base_branch.trim().to_string(),
        workflows,
        test_command: input.test_command.trim().to_string(),
        test_environment: input.test_environment.trim().to_string(),
        roles: DeliveryRoles { writer: role(roles.writer), reviewer: role(roles.reviewer), qa: role(roles.qa) },
        publication: input.publication.map(|p| PublicationInput {
            remote: p.remote.trim().to_string(),
            target: p.target.trim().to_string(),
            ..p
        }),
        ..input
    }
}

/// The writer and `other` work for known AI companies, and not the same one; `same` names the company they share.
fn pair_rule(writer: &Bot, other: &Bot, same: impl Fn(String) -> Refusal) -> Option<Refusal> {
    let company = |bot: &Bot| {
        vendor(bot.provider, bot.model.as_deref())
            .ok_or_else(|| Refusal::DeliveryRoleVendorUnknown { bot: bot.handle.clone() })
    };
    match (company(writer), company(other)) {
        (Err(unknown), _) | (_, Err(unknown)) => Some(unknown),
        (Ok(mine), Ok(theirs)) => (mine == theirs).then(|| same(vendor_name(mine).to_string())),
    }
}

/// `git version 2.39.3 (Apple Git-145)` → (2, 39).
fn git_version(text: &str) -> Option<(u32, u32)> {
    let mut numbers = text.trim().strip_prefix("git version ")?.split(['.', ' ']);
    Some((numbers.next()?.parse().ok()?, numbers.next()?.parse().ok()?))
}

/// The forge's `host/owner/repo` that a push address names, read as the Development pack's `publication.py` reads
/// it. None unless it is an https or ssh address without a password.
fn remote_identity(url: &str) -> Option<String> {
    let (host, path) = scp_address(url).or_else(|| web_address(url))?;
    let path = path.strip_suffix(".git").unwrap_or(path).trim_end_matches('/');
    (!host.is_empty() && !path.is_empty()).then(|| format!("{}/{path}", host.to_lowercase()))
}

/// `user@host:path`.
fn scp_address(url: &str) -> Option<(&str, &str)> {
    let (user, rest) = url.split_once('@')?;
    let (host, path) = rest.split_once(':')?;
    let plain = !user.is_empty() && !user.contains(['/', ':']) && !host.is_empty() && !host.contains('/');
    plain.then_some((host, path))
}

/// `https://…` or `ssh://…`: the host without user or port, and the path.
fn web_address(url: &str) -> Option<(&str, &str)> {
    let (scheme, rest) = url.split_once("://")?;
    if !matches!(scheme.to_ascii_lowercase().as_str(), "https" | "ssh") {
        return None;
    }
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let (user, host) = authority.rsplit_once('@').map_or(("", authority), |(user, host)| (user, host));
    if user.split_once(':').is_some_and(|(_, password)| !password.is_empty()) {
        return None;
    }
    Some((host.split(':').next().unwrap_or_default(), path.trim_start_matches('/')))
}
