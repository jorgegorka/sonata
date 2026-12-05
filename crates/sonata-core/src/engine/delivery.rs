//! Delivery settings: how a project delivers code, set up once per project by whoever looks after its code. And
//! each delivery's own copy of the code, which its bots work in.
use std::ffi::OsString;

use super::git::{self, GitError};
use super::*;
use crate::ids::now;
use crate::store::RootTask;
use crate::work_items::WorkItem;
use crate::workflow::gates::{vendor, vendor_name};
use crate::workflow::prompts::{CodeBrief, CodeCopy};

/// The oldest Git whose worktree commands the engine relies on.
const OLDEST_GIT: (u32, u32) = (2, 17);
/// A step bot with this skill makes its own copy of the code: the Development pack's coordinator.
const OWN_COPY_SKILL: &str = "dev-delivery";
/// `<data_dir>/deliveries/<project>/<task>/` holds the task's copy, `code`, and its bots' `evidence`.
const DELIVERIES: &str = "deliveries";
const CODE: &str = "code";
const EVIDENCE: &str = "evidence";
/// The longest part of a branch name taken from the task's title.
const SLUG_MAX: usize = 40;
/// How many numbered names a new branch tries when its name is taken.
const BRANCH_TRIES: u32 = 100;

/// What starting a task finds about its copy of the code.
pub(super) enum Workspace {
    /// Not a delivery: its bots get no Code section.
    None,
    /// Another start is making the copy; the task starts on a later pass.
    Creating,
    /// Where its bots work.
    Ready(CodeBrief),
}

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
        Ok(DeliveryView { settings, problems, copies: self.store.delivery_copies()? })
    }

    /// The copy of the code a root task in a workflow that changes code works in: made on its first start, found
    /// again on a later one. With separate copies off, its bots are told the repository and no copy is made. A
    /// copy that cannot be made is recorded as failed, with nothing of it left in Sonata's folder.
    pub(super) fn ensure_copy(&self, item: &WorkItem) -> Result<Workspace> {
        let Some(root) = self.store.root_task(&item.id)?.filter(|root| root.id == item.id) else {
            return Ok(Workspace::None);
        };
        let Some(settings) = self.store.scoped(&root.project_id).delivery_settings()?.filter(|s| delivers(&root, s))
        else {
            return Ok(Workspace::None);
        };
        if !settings.separate_copies {
            return Ok(Workspace::Ready(brief(None, &settings)));
        }
        let claim = self.copy_claim(item, &settings).map_err(|error| Refusal::DeliveryCopyFailed { error })?;
        let made = match self.store.claim_delivery_copy(&claim)? {
            None => {
                let made = self.make_copy(&claim, &item.title);
                if let Err(error) = &made {
                    tracing::warn!(task = %item.id, error = %error, "could not make the task's copy of the code");
                    self.store.delivery_copy_failed(&item.id, error)?;
                }
                made
            }
            Some(row) => match row.status {
                WorkspaceStatus::Ready => Ok(row),
                WorkspaceStatus::Creating => return Ok(Workspace::Creating),
                WorkspaceStatus::Failed | WorkspaceStatus::Removed => {
                    Err(row.error.unwrap_or_else(|| "the task's copy of the code was removed".into()))
                }
            },
        };
        match made {
            Ok(row) => Ok(Workspace::Ready(brief(Some(&row), &settings))),
            Err(error) => Err(Refusal::DeliveryCopyFailed { error }.into()),
        }
    }

    /// Where the bots of the run `run_id` work on the code: in the copy of the delivery it belongs to.
    pub(super) fn run_brief(&self, run_id: &str) -> Result<Option<CodeBrief>> {
        self.root_brief(self.store.root_task_of_run(run_id)?)
    }

    /// Where the bots of the work a chat belongs to work on the code.
    pub(super) fn session_brief(&self, session: &str) -> Result<Option<CodeBrief>> {
        self.root_brief(self.store.root_task_of_session(session)?)
    }

    /// Where the bots of a run that is not stored yet work on the code: in the delivery of the chat that started it.
    pub(super) fn opener_brief(&self, run: &WorkflowRun) -> Result<Option<CodeBrief>> {
        run.opener_session.as_deref().map(|session| self.session_brief(session)).transpose().map(Option::flatten)
    }

    /// The root's copy while it is ready, or the repository when the root is a delivery without separate copies.
    fn root_brief(&self, root: Option<RootTask>) -> Result<Option<CodeBrief>> {
        let Some(root) = root else { return Ok(None) };
        let store = self.store.scoped(&root.project_id);
        let Some(settings) = store.delivery_settings()? else { return Ok(None) };
        Ok(match store.delivery_copy(&root.id)? {
            Some(row) => (row.status == WorkspaceStatus::Ready).then(|| brief(Some(&row), &settings)),
            None => (!settings.separate_copies && delivers(&root, &settings)).then(|| brief(None, &settings)),
        })
    }

    fn deliveries_root(&self) -> PathBuf {
        self.inner.cfg.paths.data_dir.join(DELIVERIES)
    }

    /// The row that claims the task's copy: where it goes, and the repository and base it comes from.
    fn copy_claim(
        &self,
        item: &WorkItem,
        settings: &DeliverySettings,
    ) -> std::result::Result<DeliveryWorkspace, String> {
        let project = self.deliveries_root().join(&item.project_id);
        let project = std::fs::create_dir_all(&project)
            .and_then(|()| project.canonicalize())
            .map_err(|e| format!("could not make {}: {e}", project.display()))?;
        let code = project.join(&item.id).join(CODE);
        let path = code.to_str().ok_or_else(|| format!("Git can't use the folder {}", code.display()))?;
        Ok(DeliveryWorkspace {
            work_item_id: item.id.clone(),
            project_id: item.project_id.clone(),
            repository: settings.repository.clone(),
            path: path.to_string(),
            branch: String::new(),
            base_branch: settings.base_branch.clone(),
            base_sha: String::new(),
            status: WorkspaceStatus::Creating,
            leftovers: None,
            error: None,
            created_at: now(),
            removed_at: None,
        })
    }

    /// Makes the claimed copy in a task folder of its own. If that fails, it removes what it made.
    fn make_copy(&self, claim: &DeliveryWorkspace, title: &str) -> std::result::Result<DeliveryWorkspace, String> {
        let code = Path::new(&claim.path);
        let folder = code.parent().ok_or_else(|| format!("{} has no folder", claim.path))?;
        new_folder(folder)?;
        let made = self.check_out_copy(claim, title);
        match &made {
            Ok(row) => {
                tracing::info!(task = %row.work_item_id, branch = %row.branch, "made the task's copy of the code")
            }
            Err(_) => self.undo_copy(claim, folder),
        }
        made
    }

    /// A worktree on a new branch from the base commit, and the evidence folder beside it. The base commit, not
    /// the branch, pins what the copy starts from.
    fn check_out_copy(&self, claim: &DeliveryWorkspace, title: &str) -> std::result::Result<DeliveryWorkspace, String> {
        let repository = Path::new(&claim.repository);
        if !repository.is_dir() {
            return Err(format!("the repository is no longer at {}", claim.repository));
        }
        let base_sha = self.base_commit(repository, &claim.base_branch)?;
        let branch = self.free_branch(repository, &branch_name(title, &claim.work_item_id))?;
        let id = &claim.work_item_id;
        self.store.name_delivery_copy(id, &branch, &base_sha).map_err(|e| e.to_string())?;
        let add = ["worktree", "add", "-b", &branch, &claim.path, &base_sha];
        let command = git::command(self.command_path().as_deref(), Some(repository), &add);
        git::run(command, git::CHECKOUT_TIMEOUT).map_err(|e| e.to_string())?;
        let code = Path::new(&claim.path);
        let canonical = code.canonicalize().map_err(|e| format!("could not find {}: {e}", claim.path))?;
        let path = canonical.to_str().ok_or_else(|| format!("Git can't use the folder {}", canonical.display()))?;
        new_folder(&code.with_file_name(EVIDENCE))?;
        self.store.delivery_copy_ready(id, path).map_err(|e| e.to_string())?;
        Ok(DeliveryWorkspace {
            path: path.to_string(),
            branch,
            base_sha,
            status: WorkspaceStatus::Ready,
            ..claim.clone()
        })
    }

    fn base_commit(&self, repository: &Path, base: &str) -> std::result::Result<String, String> {
        let commit = format!("refs/heads/{base}^{{commit}}");
        match self.git(repository, &["rev-parse", "--verify", "--quiet", &commit]) {
            Ok(sha) => Ok(sha.trim().to_string()),
            Err(GitError::Failed { .. }) => Err(Refusal::DeliveryBaseBranchUnknown { branch: base.into() }.to_string()),
            Err(error) => Err(error.to_string()),
        }
    }

    /// `name`, or `name-2`, `name-3`…: the first valid branch name the repository does not have yet.
    fn free_branch(&self, repository: &Path, name: &str) -> std::result::Result<String, String> {
        for n in 1..=BRANCH_TRIES {
            let candidate = if n == 1 { name.to_string() } else { format!("{name}-{n}") };
            self.git(repository, &["check-ref-format", "--branch", &candidate]).map_err(|e| e.to_string())?;
            let taken = self.git(repository, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{candidate}")]);
            if taken.is_err() {
                return Ok(candidate);
            }
        }
        Err(format!("the branches {name} to {name}-{BRANCH_TRIES} are all taken"))
    }

    /// Removes a copy that could not be made: Git's record of it, only if Git registered it, and the task's
    /// folder, only inside Sonata's deliveries folder. Never prunes: that would drop the user's own worktrees too.
    fn undo_copy(&self, claim: &DeliveryWorkspace, folder: &Path) {
        let repository = Path::new(&claim.repository);
        if self.registered(repository, Path::new(&claim.path)) {
            if let Err(error) = self.git(repository, &["worktree", "remove", "--force", &claim.path]) {
                tracing::warn!(copy = %claim.path, error = %error, "could not unregister a failed copy of the code");
            }
        }
        if folder_inside(folder, &self.deliveries_root()) {
            if let Err(error) = std::fs::remove_dir_all(folder) {
                tracing::warn!(folder = %folder.display(), error = %error, "could not remove a failed copy of the code");
            }
        }
    }

    /// Git lists `code` among the repository's worktrees.
    fn registered(&self, repository: &Path, code: &Path) -> bool {
        let Ok(list) = self.git(repository, &["worktree", "list", "--porcelain"]) else { return false };
        let same = |listed: &Path| {
            listed == code || listed.canonicalize().is_ok_and(|p| code.canonicalize().is_ok_and(|c| p == c))
        };
        list.lines().filter_map(|line| line.strip_prefix("worktree ")).any(|listed| same(Path::new(listed)))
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

    /// The canonical top folder of the checkout at `path`, neither inside Sonata's own folders nor holding them.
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
        let mut roots = sonata.iter().filter_map(|root| root.canonicalize().ok());
        if roots.any(|root| folder.starts_with(&root) || root.starts_with(&folder)) {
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

/// The root task runs a workflow that the settings tick as changing code.
fn delivers(root: &RootTask, settings: &DeliverySettings) -> bool {
    root.workflow_id.as_ref().is_some_and(|id| settings.workflows.contains(id))
}

/// What a delivery's bots are told: the task's `copy` when it has one, else the settings' repository.
fn brief(copy: Option<&DeliveryWorkspace>, settings: &DeliverySettings) -> CodeBrief {
    let (repository, base_branch) = match copy {
        Some(row) => (row.repository.clone(), row.base_branch.clone()),
        None => (settings.repository.clone(), settings.base_branch.clone()),
    };
    CodeBrief {
        repository,
        base_branch,
        copy: copy.map(|row| CodeCopy {
            path: row.path.clone(),
            branch: row.branch.clone(),
            evidence: Path::new(&row.path).with_file_name(EVIDENCE).display().to_string(),
        }),
        test_command: settings.test_command.clone(),
        test_environment: settings.test_environment.clone(),
    }
}

/// `sonata/<slug>-<suffix>`: the title's words in lowercase ASCII joined by `-`, at most 40 characters, else
/// `task`; and the last 6 characters of the task's id. Lowercase names can't clash on a case-insensitive disk.
fn branch_name(title: &str, id: &str) -> String {
    let folded = deunicode::deunicode(title).to_lowercase();
    let words: Vec<&str> = folded.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let joined = words.join("-");
    let slug = joined[..joined.len().min(SLUG_MAX)].trim_end_matches('-');
    let slug = if slug.is_empty() { "task" } else { slug };
    let suffix = id.get(id.len().saturating_sub(6)..).unwrap_or(id).to_lowercase();
    format!("sonata/{slug}-{suffix}")
}

/// Makes the folder `path`, which must not exist yet: a copy never takes over a folder it did not make.
fn new_folder(path: &Path) -> std::result::Result<(), String> {
    std::fs::create_dir(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => format!("{} already exists", path.display()),
        _ => format!("could not make {}: {e}", path.display()),
    })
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
