//! Delivery settings: how a project delivers code, set up once per project by whoever looks after its code. And
//! the copies of the code deliveries work in: the project's branch, which they take turns on, and the setup check's
//! own copy, as each delivery had before the project's branch.
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::Component;
use std::time::Duration;

use bridge_proto::receipt::{Candidate, CheckStatus as Reported, Stage};
use sha2::{Digest, Sha256};

use super::board::preview;
use super::git::{self, GitError};
use super::processes::{self, ProcessTable};
use super::publication::SignIn;
use super::tasks::stamp;
use super::*;
use crate::envelope::flat;
use crate::ids::now;
use crate::orchestration::Executor;
use crate::receipts::RecordedReceipt;
use crate::store::{BranchClaim, RootTask, Taken};
use crate::user_mcp::{user_mcp_servers, McpConfigs};
use crate::work_items::{NewWorkItem, WorkItem};
use crate::workflow::gates::{role_company_advice, vendor, vendor_name, SetupRecord};
use crate::workflow::prompts::{self, AlreadyFailing, BrowserCheck, CodeBrief, CodeCopy, LeftRunning};

mod branch;

/// The oldest Git whose worktree commands the engine relies on.
const OLDEST_GIT: (u32, u32) = (2, 17);
/// A step bot with this skill makes its own copy of the code while the skill still has `OWN_COPY_SCRIPT`: the
/// Development pack's coordinator, up to 1.0.17.
const OWN_COPY_SKILL: &str = "dev-delivery";
/// The 1.0.17 coordinator, in the skill's library folder. The pack's update replaces the skill without it.
const OWN_COPY_SCRIPT: &str = "scripts/coordinator.py";
/// `<data_dir>/deliveries/<project>/<task>/` holds the delivery's bots' `evidence`, and the task's own copy, `code`,
/// when it has one. `<data_dir>/deliveries/<project>/branch-<id>/code` is the project's branch.
const DELIVERIES: &str = "deliveries";
const CODE: &str = "code";
const EVIDENCE: &str = "evidence";
const BRANCH_FOLDER: &str = "branch-";
/// The longest part of a branch name taken from the task's title or the project's name.
const SLUG_MAX: usize = 40;
/// How many names a new branch looks up in the repository before it gives up. Names taken before are not looked up.
const BRANCH_TRIES: u32 = 100;
/// Every copy's branch is under it; the engine deletes no other branch.
pub(super) const BRANCHES: &str = "sonata/";
/// `<LEFTOVERS>/<task>` holds the uncommitted work a copy had when it was removed.
const LEFTOVERS: &str = "refs/sonata/leftovers";
/// The scratch index that saving the leftovers uses, in the task's folder, so the copy's own index stays as it is.
const SCRATCH_INDEX: &str = "leftovers.index";
/// Where saving the leftovers copies the copy's own index, in the task's folder, to write its staged work as a tree:
/// `write-tree` may rewrite the index it reads, and the copy's own stays as it is.
const STAGED_INDEX: &str = "staged.index";
/// A setup check's throwaway copy of the code: `<deliveries>/<project>/check-<ulid>`.
const CHECK_COPY: &str = "check-";
/// What the setup check looks at, in the order the UI shows it. The engine checks the first four itself.
const REPOSITORY: &str = "repository";
const COPY: &str = "copy";
const ROLES: &str = "roles";
const PUBLICATION: &str = "publication";
const FORGE: &str = "forge";
/// A bot checks these, in the check task.
const TESTS: &str = "tests";
const BROWSER: &str = "browser";
const ITEMS: [&str; 7] = [REPOSITORY, COPY, ROLES, PUBLICATION, FORGE, TESTS, BROWSER];
/// How much of the setup check's reason for the tests that already fail a delivery's bots are told: enough to name
/// the failing tests, not a whole test report.
const ALREADY_FAILING_MAX: usize = 300;
/// The state of a task that is over: Done, failed or cancelled.
const FINISHED: &str = "finished";
/// `git rev-list` of a commit a repository holds that no remote-tracking ref leads to, nor the commits given after
/// it: on HEAD, a branch or any other ref but a tag, a stash among them. Tags don't count: a fresh clone may have tags
/// on commits no branch has. A commit given that the repository doesn't have is let go, so nothing is looked past for
/// it.
const UNPUSHED: [&str; 8] = [
    "rev-list",
    "--max-count=1",
    "--ignore-missing",
    "--exclude=refs/remotes/*",
    "--exclude=refs/tags/*",
    "--all",
    "--not",
    "--remotes",
];
/// After the first failed removal of a copy, the next pass waits this many minutes; each failure in a row doubles
/// the wait, up to `RETRY_MAX_MINUTES`.
const RETRY_FIRST_MINUTES: i64 = 1;
const RETRY_MAX_MINUTES: i64 = 60;
/// Who saved the leftovers: so a machine with no Git identity can save them too.
const IDENTITY: [(&str, &str); 4] = [
    ("GIT_AUTHOR_NAME", "Sonata"),
    ("GIT_AUTHOR_EMAIL", "sonata@localhost"),
    ("GIT_COMMITTER_NAME", "Sonata"),
    ("GIT_COMMITTER_EMAIL", "sonata@localhost"),
];

/// A project's setup check under way; dropping it ends it.
struct Underway<'a> {
    checking: &'a std::sync::Mutex<HashSet<String>>,
    project: String,
}

impl Drop for Underway<'_> {
    fn drop(&mut self) {
        self.checking.lock().unwrap().remove(&self.project);
    }
}

/// Keeps the copy of the code of its sessions' tasks from every pass while it lives (`Engine::keep_copies`).
pub(super) struct CopyHold<'a> {
    kept: &'a std::sync::Mutex<Vec<String>>,
    sessions: Vec<String>,
}

impl Drop for CopyHold<'_> {
    fn drop(&mut self) {
        let mut kept = self.kept.lock().unwrap();
        for session in &self.sessions {
            if let Some(at) = kept.iter().position(|kept| kept == session) {
                kept.swap_remove(at);
            }
        }
    }
}

/// What became of the setup check's task.
enum CheckTask {
    /// It is not finished yet.
    Running,
    /// It is finished, or gone, with the latest `qa_probe` receipt its result carries, if it has one.
    Over(Option<Box<RecordedReceipt>>),
}

/// What starting a task finds about its copy of the code.
pub(super) enum Workspace {
    /// Not a delivery: its bots get no Code section.
    None,
    /// Another start is making the copy; the task starts on a later pass.
    Creating,
    /// The delivery waits for its turn on the project's branch; it starts on a later pass.
    Waiting,
    /// Where its bots work.
    Ready(CodeBrief),
}

/// Where the bots of a delivery work on the code (`code_of`).
enum Code {
    /// The delivery's own copy: the setup check's, or a delivery's that started before the project's branch.
    Own(DeliveryWorkspace),
    /// The project's branch, while the delivery `task` holds the turn on it, from the commit it started at.
    Branch { branch: ProjectBranch, task: String, start: Option<String> },
    /// The user's repository: the delivery works with separate copies off.
    Repository,
}

/// A copy of the code the engine reads for a delivery, once its folders are shown to be Sonata's own.
struct ReadCopy {
    /// The delivery's root task.
    task: String,
    repository: String,
    branch: String,
    /// What the delivery's change is measured from: its own copy's base, or its start on the project's branch.
    base_sha: String,
    folders: CopyFolders,
}

impl Engine {
    /// The PATH of the engine's Git commands: the login shell's, once it is read. Until then, the inherited one.
    pub fn set_command_path(&self, path: String) {
        *self.inner.command_path.write().unwrap() = Some(path.into());
    }

    pub(super) fn command_path(&self) -> Option<OsString> {
        self.inner.command_path.read().unwrap().clone()
    }

    /// Where the user's own CLIs keep their MCP servers, which the setup check names. Until it is set, it names none.
    pub fn set_mcp_configs(&self, configs: McpConfigs) {
        *self.inner.mcp_configs.write().unwrap() = Some(configs);
    }

    /// Git in `dir`, with the engine's settings and PATH.
    pub(super) fn git(&self, dir: &Path, args: &[&str]) -> std::result::Result<String, GitError> {
        self.git_with(dir, args, &[], git::TIMEOUT)
    }

    /// Git in `dir` with the variables `env` too, within `timeout`.
    pub(super) fn git_with(
        &self,
        dir: &Path,
        args: &[&str],
        env: &[(&str, &str)],
        timeout: Duration,
    ) -> std::result::Result<String, GitError> {
        git::run(git::command_with(self.command_path().as_deref(), Some(dir), args, env), timeout)
    }

    /// The saved settings, the rules a bot or workflow edit broke since, and the last setup check. Runs no Git.
    pub fn delivery_settings(&self) -> Result<DeliveryView> {
        let settings = self.store.delivery_settings()?;
        let (problems, check) = match &settings {
            Some(saved) => {
                let problems = self.broken_rules(&saved.workflows, &saved.roles)?.iter().map(problem).collect();
                (problems, self.setup_check(saved)?)
            }
            None => (Vec::new(), SetupCheck::default()),
        };
        Ok(DeliveryView { settings, problems, check, copies: self.store.delivery_copies()? })
    }

    /// Checks the saved setup. The engine checks Git, the repository, a throwaway copy of the code, the bots'
    /// companies and where pull requests would go, at once, and names the MCP servers of the user's own setup that
    /// the delivery bots' CLIs start with. A bot checks the tests and the browser, as the settings ask, in a task of
    /// its own titled `task_title`, whose result the view reads. The check gates nothing.
    pub fn check_delivery_setup(&self, task_title: &str) -> Result<DeliveryView> {
        self.store.require_active()?;
        let settings = self.store.delivery_settings()?.ok_or(Refusal::DeliveryNotSet)?;
        let _underway = self.check_underway()?;
        if let Some(task) = self.store.delivery_probe()?.and_then(|probe| probe.task_id) {
            if self.store.work_item_result(&task)?.is_some_and(|(state, _)| state != FINISHED) {
                return Err(Refusal::DeliveryCheckRunning.into());
            }
        }
        let asked = bot_checks(&settings);
        let tester = (!asked.is_empty()).then(|| self.check_bot(&settings.roles)).transpose()?;
        let started_at = now();
        if let Err(error) = self.sweep_check_copies(Path::new(&settings.repository), false) {
            tracing::warn!(%error, "could not clean up after an earlier setup check");
        }
        let mut engine = self.engine_checks(&settings)?;
        engine.extend([TESTS, BROWSER].into_iter().filter(|name| !asked.contains(name)).map(skipped));
        let mcp_servers = self.delivery_mcp_servers(&settings)?;
        let task_id = tester.map(|bot| self.new_check_task(&bot, task_title, &settings)).transpose()?;
        let probe = DeliveryProbe {
            guide_checks: settings.qa_guide.keys().cloned().collect(),
            settings_hash: settings_hash(&settings)?,
            started_at,
            engine,
            task_id,
            mcp_servers,
        };
        if let Err(error) = self.store.save_delivery_probe(&probe) {
            if let Some(task) = &probe.task_id {
                self.store.cancel_pending_work_item(task)?;
            }
            return Err(error);
        }
        if let Some(task) = &probe.task_id {
            self.start_check_task(task)?;
        }
        self.delivery_settings()
    }

    /// Marks the project's setup check as under way, or refuses while another one is.
    fn check_underway(&self) -> Result<Underway<'_>> {
        let project = self.store.project_key().to_string();
        if !self.inner.checking.lock().unwrap().insert(project.clone()) {
            return Err(Refusal::DeliveryCheckRunning.into());
        }
        Ok(Underway { checking: &self.inner.checking, project })
    }

    /// The bot that checks the tests and the browser: the tester, else the writer.
    fn check_bot(&self, roles: &DeliveryRoles) -> Result<Bot> {
        for id in [&roles.qa, &roles.writer].into_iter().flatten() {
            if let Some(bot) = self.store.get_bot(id)?.filter(|b| b.project_id == self.store.project_key()) {
                return Ok(bot);
            }
        }
        Err(Refusal::DeliveryCheckNoBot.into())
    }

    /// The check task, made waiting: it starts once the check records it, so that it starts as a delivery.
    fn new_check_task(&self, bot: &Bot, title: &str, settings: &DeliverySettings) -> Result<String> {
        let task = self.create_work_item(NewWorkItem {
            parent_id: None,
            title: title.into(),
            instructions: prompts::setup_check_instructions(settings),
            executor: Executor::Bot { handle: bot.handle.clone() },
            manual_start: true,
            depends_on: vec![],
            files: vec![],
            review_depth: Default::default(),
        })?;
        Ok(task.id)
    }

    /// Starts the check task. If it can't start, it fails with the reason, as on a later pass, and the check shows
    /// the bot's checks as not reported.
    fn start_check_task(&self, task: &str) -> Result<()> {
        match self.start_work_item(task) {
            Ok(()) => Ok(()),
            Err(e @ (CoreError::Db(_) | CoreError::Json(_))) => Err(e),
            Err(e) => self.store.fail_pending_work_item(task, &e.to_string()),
        }
    }

    /// What the engine checks itself. The copy is tried only when the repository and its base branch are there.
    fn engine_checks(&self, settings: &DeliverySettings) -> Result<Vec<CheckItem>> {
        let checkout = self.require_git().and_then(|()| self.saved_checkout(&settings.repository));
        let based = checkout.as_ref().is_ok_and(|root| self.local_branch(root, &settings.base_branch));
        let repository = match &checkout {
            Err(error) => failed_on(REPOSITORY, error),
            Ok(_) if !based => {
                broke(REPOSITORY, &[Refusal::DeliveryBaseBranchUnknown { branch: settings.base_branch.clone() }])
            }
            Ok(_) => passed(REPOSITORY),
        };
        let root = checkout.ok();
        let copy = match &root {
            Some(root) if based && settings.separate_copies => self.check_copy(root, &settings.base_branch),
            _ => skipped(COPY),
        };
        let publication = self.check_publication(root.as_deref(), settings.publication.as_ref());
        let forge = self.check_forge(settings.publication.as_ref());
        Ok(vec![repository, copy, self.check_roles(&settings.roles)?, publication, forge])
    }

    /// The MCP servers the user added to their own setup of the CLIs the delivery bots run on: the bots of the roles
    /// and of the ticked workflows' steps. Names only; a configuration that can't be read names none.
    fn delivery_mcp_servers(&self, settings: &DeliverySettings) -> Result<Vec<McpServer>> {
        let Some(configs) = self.inner.mcp_configs.read().unwrap().clone() else { return Ok(Vec::new()) };
        let project = self.store.project_key();
        let mut bots: Vec<String> = [&settings.roles.writer, &settings.roles.reviewer, &settings.roles.qa]
            .into_iter()
            .flatten()
            .cloned()
            .collect();
        for id in &settings.workflows {
            if let Some(workflow) = self.store.get_workflow(id)?.filter(|w| w.project_id == project) {
                let steps = workflow.def.steps.iter().filter(|s| s.kind.is_bot() && !s.bot_id.is_empty());
                bots.extend(steps.map(|step| step.bot_id.clone()));
            }
        }
        let mut providers = Vec::new();
        for id in bots {
            if let Some(bot) = self.store.get_bot(&id)?.filter(|b| b.project_id == project) {
                providers.push(bot.provider);
            }
        }
        Ok(user_mcp_servers(&configs, &providers))
    }

    /// The saved repository, still the top folder of its checkout.
    fn saved_checkout(&self, repository: &str) -> Result<PathBuf> {
        let root = self.checkout_root(repository)?;
        match root.to_str() == Some(repository) {
            true => Ok(root),
            false => Err(Refusal::DeliveryRepositoryNotGit { path: repository.into() }.into()),
        }
    }

    /// Makes a throwaway copy of the base commit and removes it again.
    fn check_copy(&self, repository: &Path, base: &str) -> CheckItem {
        match self.throwaway_copy(repository, base) {
            Ok(()) => passed(COPY),
            Err(detail) => CheckItem { detail: Some(detail), ..failed(COPY) },
        }
    }

    /// `<deliveries>/<project>/check-<ulid>`, detached so that it makes no branch, then removed.
    fn throwaway_copy(&self, repository: &Path, base: &str) -> std::result::Result<(), String> {
        let folder = self.deliveries_root().join(self.store.project_key());
        std::fs::create_dir_all(&folder).map_err(|e| format!("could not make {}: {e}", folder.display()))?;
        let project = self.project_deliveries()?.ok_or_else(|| format!("could not make {}", folder.display()))?;
        let copy = project.join(format!("{CHECK_COPY}{}", crate::ids::new_id()));
        let base_sha = self.base_commit(repository, base)?;
        let add = ["worktree", "add", "--detach", text(&copy)?, &base_sha];
        let made = self.git_with(repository, &add, &[], git::CHECKOUT_TIMEOUT).map(drop).map_err(|e| e.to_string());
        let removed = self.remove_check_copy(repository, &copy);
        made.and(removed)
    }

    /// `<deliveries>/<project>`, canonical, if it is there: a real folder inside Sonata's deliveries folder.
    fn project_deliveries(&self) -> std::result::Result<Option<PathBuf>, String> {
        let project = self.store.project_key();
        let deliveries = self.deliveries_root();
        if !plain(project) {
            return Err(format!("{project} is not a project's folder"));
        }
        if missing(&deliveries.join(project)) {
            return Ok(None);
        }
        let root = deliveries.canonicalize().map_err(|e| format!("could not find {}: {e}", deliveries.display()))?;
        let folder = root.join(project);
        match real(&folder) && folder_inside(&folder, &root) {
            true => Ok(Some(folder)),
            false => Err(format!("{} is not Sonata's folder", folder.display())),
        }
    }

    /// Removes a check's throwaway copy in the project's folder: Git's record, only if Git lists it, then the
    /// folder. A link is never followed or removed.
    fn remove_check_copy(&self, repository: &Path, copy: &Path) -> std::result::Result<(), String> {
        if !(missing(copy) || real(copy)) {
            return Err(format!("{} is not a copy of the code Sonata made", copy.display()));
        }
        if self.registered(repository, copy) {
            self.unregister(repository, text(copy)?)?;
        }
        remove_folder(copy)
    }

    /// Removes what earlier setup checks left of their throwaway copies in the project's folder: folders named
    /// `check-<ulid>` exactly as the engine names them, and their records that Git still lists. At startup only
    /// folders made before this engine started count, and Git runs only for them. Links are left alone.
    fn sweep_check_copies(&self, repository: &Path, at_startup: bool) -> std::result::Result<(), String> {
        let Some(project) = self.project_deliveries()? else { return Ok(()) };
        let started = self.instance().map_err(|e| e.to_string())?;
        let ours = |name: &str| check_copy_id(name).is_some_and(|id| !at_startup || id < started);
        let mut copies = BTreeSet::new();
        let entries = std::fs::read_dir(&project).map_err(|e| format!("could not read {}: {e}", project.display()))?;
        for entry in entries.flatten() {
            let folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
            if folder && entry.file_name().to_str().is_some_and(ours) {
                copies.insert(entry.path());
            }
        }
        if !at_startup {
            for (listed, _) in self.worktrees(repository).unwrap_or_default() {
                let name = listed.file_name().and_then(|name| name.to_str()).is_some_and(ours);
                if name && listed.parent() == Some(project.as_path()) {
                    copies.insert(listed);
                }
            }
        }
        for copy in copies {
            match self.remove_check_copy(repository, &copy) {
                Ok(()) => {
                    tracing::info!(copy = %copy.display(), "removed a copy of the code an earlier setup check left")
                }
                Err(error) => {
                    tracing::warn!(copy = %copy.display(), %error, "could not remove a copy of the code an earlier setup check left")
                }
            }
        }
        Ok(())
    }

    /// The bots the Delivery setup chose: a role whose bot left the project fails the check, and the AI company rules
    /// they break only warn.
    fn check_roles(&self, roles: &DeliveryRoles) -> Result<CheckItem> {
        if [&roles.writer, &roles.reviewer, &roles.qa].iter().all(|role| role.is_none()) {
            return Ok(skipped(ROLES));
        }
        let broken = once(self.role_rules(roles)?);
        Ok(if broken.is_empty() {
            passed(ROLES)
        } else if broken.iter().any(blocks_save) {
            broke(ROLES, &broken)
        } else {
            advised(ROLES, &broken)
        })
    }

    /// The remote still pushes to the one address recorded when draft pull requests were allowed, and that address
    /// still names the recorded repository, as publishing checks. A repository recorded by an earlier rule, such as an
    /// https address's host without its port, fails with the address as its detail, so Delivery setup is saved again.
    fn check_publication(&self, repository: Option<&Path>, publication: Option<&Publication>) -> CheckItem {
        let (Some(repository), Some(publication)) = (repository, publication) else { return skipped(PUBLICATION) };
        let remote = publication.remote.clone();
        let Ok(pushes) = self.git(repository, &["remote", "get-url", "--push", "--all", &remote]) else {
            return broke(PUBLICATION, &[Refusal::DeliveryRemoteUnknown { remote }]);
        };
        let recorded = |url: &str| {
            url == publication.remote_url && remote_identity(url).is_some_and(|name| name == publication.repository)
        };
        match pushes.lines().collect::<Vec<_>>()[..] {
            [url] if recorded(url) => passed(PUBLICATION),
            [url] if remote_identity(url).is_some() => CheckItem { detail: Some(url.into()), ..failed(PUBLICATION) },
            _ => broke(PUBLICATION, &[Refusal::DeliveryRemoteUnsupported { remote }]),
        }
    }

    /// The forge's tool, `gh` or `glab`, is there and signed in to the host of the forge's repository. Asks the
    /// tool only, never the forge itself.
    fn check_forge(&self, publication: Option<&Publication>) -> CheckItem {
        let Some(publication) = publication else { return skipped(FORGE) };
        match self.forge_sign_in(publication) {
            SignIn::In => passed(FORGE),
            SignIn::Problem(rule) => broke(FORGE, &[rule]),
            SignIn::Unknown(error) => CheckItem { detail: Some(error), ..failed(FORGE) },
        }
    }

    /// The last setup check as it stands: the bot's checks come from its task once the task is over.
    fn setup_check(&self, settings: &DeliverySettings) -> Result<SetupCheck> {
        Ok(self.last_setup_check(settings)?.0)
    }

    /// `setup_check`, and the bot that handed in the receipt its bot's checks come from, as Sonata recorded it. The
    /// check names that bot by its handle while the bot is there.
    fn last_setup_check(&self, settings: &DeliverySettings) -> Result<(SetupCheck, Option<String>)> {
        let Some(probe) = self.store.delivery_probe()? else { return Ok((SetupCheck::default(), None)) };
        let mut items = probe.engine;
        let task = match &probe.task_id {
            Some(task) => self.check_task(task)?,
            None => CheckTask::Over(None),
        };
        let mut checker = None;
        if let CheckTask::Over(receipt) = &task {
            let asked: Vec<&str> =
                [TESTS, BROWSER].into_iter().filter(|name| !items.iter().any(|i| i.name == *name)).collect();
            items.extend(asked.into_iter().map(|name| reported(name, receipt.as_deref())));
            for name in &probe.guide_checks {
                items.push(reported(name, receipt.as_deref()));
            }
            checker = receipt.as_ref().map(|receipt| receipt.bot_id.clone());
        }
        items.sort_by_key(|item| ITEMS.iter().position(|name| *name == item.name));
        let status = if matches!(task, CheckTask::Running) {
            SetupStatus::Checking
        } else if settings_hash(settings)? != probe.settings_hash {
            SetupStatus::Outdated
        } else if items.iter().all(|item| item.result != CheckResult::Failed) {
            SetupStatus::Passed
        } else {
            SetupStatus::Problems
        };
        let reported_by =
            checker.as_deref().map(|id| self.store.get_bot(id)).transpose()?.flatten().map(|bot| bot.handle);
        let check = SetupCheck {
            status,
            checked_at: Some(probe.started_at),
            items,
            task_id: probe.task_id,
            mcp_servers: probe.mcp_servers,
            reported_by,
        };
        Ok((check, checker))
    }

    /// The latest setup check's task, once it is over, when Delivery setup reads none of the check's items as a
    /// problem, whatever its bot's receipt says: tests that ran with some failing are `failed` in the receipt and
    /// already failing, a notice, in Delivery setup (`reported`).
    pub(super) fn check_task_passed(&self) -> Result<Option<String>> {
        let Some(settings) = self.store.delivery_settings()? else { return Ok(None) };
        let (check, _) = self.last_setup_check(&settings)?;
        let problem = check.items.iter().any(|item| item.result == CheckResult::Failed);
        Ok(check.task_id.filter(|_| check.status != SetupStatus::Checking && !problem))
    }

    /// What the last setup check of the project `project` found about browser testing, for its deliveries' bots, and
    /// the bot that checked it: only once the check is over, for the settings saved now, and when its browser check
    /// passed or failed. Nothing when the check never ran, still runs or is outdated, when it skipped the browser or
    /// got no word on it, or when the bot that checked it is gone. A new bot in a role outdates the check, as any
    /// change of the settings does.
    fn browser_check(&self, project: &str, settings: &DeliverySettings) -> Result<Option<BrowserCheck>> {
        let (check, checker) = self.for_project(project)?.last_setup_check(settings)?;
        if !matches!(check.status, SetupStatus::Passed | SetupStatus::Problems) {
            return Ok(None);
        }
        let Some(browser) = check.items.iter().find(|item| item.name == BROWSER && !item.missing) else {
            return Ok(None);
        };
        let works = match browser.result {
            CheckResult::Passed | CheckResult::Warning => true,
            CheckResult::Failed | CheckResult::AlreadyFailing => false,
            CheckResult::Skipped => return Ok(None),
        };
        let Some(bot) = checker.map(|id| self.store.get_bot(&id)).transpose()?.flatten() else { return Ok(None) };
        let Some(checked_on) = check.checked_at.as_deref().and_then(local_day) else { return Ok(None) };
        Ok(Some(BrowserCheck { works, checked_on, bot_id: bot.id }))
    }

    /// What the project's latest setup check recorded of its bot's checks, which a receipt's `failed_before` checks are
    /// held against (`gates::failed_before`): only once the check is over, and for the Delivery setup saved now, as
    /// `last_setup_check` reads it.
    pub(super) fn setup_record(&self) -> Result<SetupRecord> {
        Ok(match self.setup_receipt()? {
            Ok(receipt) => SetupRecord::Checked(receipt.map(|r| r.report.checks).unwrap_or_default()),
            Err(why) => SetupRecord::Missing(why),
        })
    }

    /// The `qa_probe` receipt of the project's latest setup check, if its bot handed one in, as `setup_record` reads
    /// it: once the check is over and for the Delivery setup saved now. Else why Sonata has no such record.
    fn setup_receipt(&self) -> Result<std::result::Result<Option<Box<RecordedReceipt>>, &'static str>> {
        let Some(settings) = self.store.delivery_settings()? else {
            return Ok(Err("this project has no Delivery setup"));
        };
        let hash = settings_hash(&settings)?;
        let Some(probe) = self.store.delivery_probe()?.filter(|probe| probe.settings_hash == hash) else {
            return Ok(Err("no setup check has run for the current Delivery setup"));
        };
        let task = match &probe.task_id {
            Some(task) => self.check_task(task)?,
            None => CheckTask::Over(None),
        };
        Ok(match task {
            CheckTask::Running => Err("the setup check is still running"),
            CheckTask::Over(receipt) => Ok(receipt),
        })
    }

    /// What the latest setup check of the project `project` said of the tests it saw fail, for its deliveries' bots:
    /// the reason its bot gave for a `tests` check it reported `failed`, on one line and cut short, and that bot.
    /// Read from the same record that a `failed_before` check is held against (`setup_record`), so only once the
    /// check is over and for the Delivery setup saved now. Nothing when the tests passed or could not run, or the bot
    /// gave no reason.
    fn already_failing(&self, project: &str) -> Result<Option<AlreadyFailing>> {
        let Ok(Some(receipt)) = self.for_project(project)?.setup_receipt()? else { return Ok(None) };
        let tests = receipt.report.checks.iter().rev().find(|check| check.name.trim().eq_ignore_ascii_case(TESTS));
        let reason = tests.filter(|check| check.status == Reported::Failed).and_then(|check| check.reason.as_deref());
        let Some(reason) = reason.map(|reason| preview(&flat(reason), ALREADY_FAILING_MAX)).filter(|r| !r.is_empty())
        else {
            return Ok(None);
        };
        let handle = self.store.get_bot(&receipt.bot_id)?.map(|bot| bot.handle).unwrap_or_default();
        Ok(Some(AlreadyFailing { reason, handle }))
    }

    fn check_task(&self, task: &str) -> Result<CheckTask> {
        let message = match self.store.work_item_result(task)? {
            Some((state, _)) if state != FINISHED => return Ok(CheckTask::Running),
            Some((_, message)) => message,
            None => None,
        };
        let message = message.map(|id| self.store.get_message(&id)).transpose()?.flatten();
        let receipts = message.map(|m| m.receipts).unwrap_or_default();
        let qa_probe = receipts.into_iter().rev().find(|receipt| receipt.report.stage == Stage::QaProbe);
        Ok(CheckTask::Over(qa_probe.map(Box::new)))
    }

    /// The code a root task in a workflow that changes code works on. A delivery that has its own ready copy works
    /// in it: the setup check after its first start, and a delivery that started before the project's branch. The
    /// setup check makes its own copy on its first start, found again on a later one while the task still waits, or
    /// works in the repository with separate copies off; it never waits for the turn. Every other delivery takes its
    /// turn on the project's branch (`take_branch`). A copy or branch that cannot be made is recorded as failed, with
    /// nothing of it left in Sonata's folder.
    pub(super) fn ensure_copy(&self, item: &WorkItem) -> Result<Workspace> {
        let Some(root) = self.store.root_task(&item.id)?.filter(|root| root.id == item.id) else {
            return Ok(Workspace::None);
        };
        let Some(settings) = self.store.scoped(&root.project_id).delivery_settings()? else {
            return Ok(Workspace::None);
        };
        if !self.delivers(&root, &settings)? {
            return Ok(Workspace::None);
        }
        let check = self.is_setup_check(&root)?;
        if let Some(row) = self.store.delivery_copy(&root.id)?.filter(|row| row.status == WorkspaceStatus::Ready) {
            return self.ready(&root, &settings, Code::Own(row));
        }
        if !check {
            return self.take_branch(&root, &settings);
        }
        if !settings.separate_copies {
            return self.ready(&root, &settings, Code::Repository);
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
            Ok(row) => self.ready(&root, &settings, Code::Own(row)),
            Err(error) => Err(Refusal::DeliveryCopyFailed { error }.into()),
        }
    }

    /// `Workspace::Ready` with what the bots of the delivery `root` are told of `code`.
    fn ready(&self, root: &RootTask, settings: &DeliverySettings, code: Code) -> Result<Workspace> {
        let browser = self.browser_check(&root.project_id, settings)?;
        let failing = self.already_failing(&root.project_id)?;
        Ok(Workspace::Ready(brief(&code, settings, !self.is_setup_check(root)?, browser, failing)))
    }

    /// Asks for the turn of the delivery `root` on its project's branch, and takes it when it is the delivery's turn
    /// (`Store::take_turn`): the deliveries of a project add their commits to one branch, one at a time, in the order
    /// they asked. The first makes the branch (`make_branch`); a branch that can't be made fails the delivery. A
    /// ready branch is checked, and put back if its folder is gone (`use_branch`); one that can't be used now makes
    /// the line wait (`branch_unusable`), and the delivery keeps its place. The delivery starts from the branch's tip
    /// as it takes the turn, kept across restarts, and gets a folder of its own for its bots' evidence. With separate
    /// copies off, the turn comes with no branch and its bots are told the repository.
    fn take_branch(&self, root: &RootTask, settings: &DeliverySettings) -> Result<Workspace> {
        let now = stamp(self.now_utc());
        self.store.ask_turn(&root.id, &now)?;
        let claim = match settings.separate_copies {
            true => Some(
                self.branch_claim(&root.project_id, settings).map_err(|error| Refusal::DeliveryCopyFailed { error })?,
            ),
            false => None,
        };
        let branch = match self.store.take_turn(&root.id, claim.as_ref(), &now)? {
            Taken::Waits(wait) => {
                tracing::debug!(task = %root.id, ?wait, "the delivery waits for its turn on the project's branch");
                return Ok(Workspace::Waiting);
            }
            Taken::Holding { branch: None, .. } => return self.ready(root, settings, Code::Repository),
            Taken::Holding { branch: Some(claimed), claimed: true } => match self.make_branch(&claimed, &root.id) {
                Ok(made) => made,
                Err(error) => {
                    tracing::warn!(task = %root.id, branch = %claimed.id, %error, "could not make the project's branch");
                    self.store.branch_failed(&claimed.id, &error)?;
                    self.store.turn_failed(&root.id, &error)?;
                    return Err(Refusal::DeliveryCopyFailed { error }.into());
                }
            },
            Taken::Holding { branch: Some(row), .. } if row.status == BranchStatus::Creating => {
                return Ok(Workspace::Creating)
            }
            Taken::Holding { branch: Some(row), .. } if row.status != BranchStatus::Ready => {
                let error = row.error.unwrap_or_else(|| "the project's branch is no longer in use".into());
                self.store.turn_failed(&root.id, &error)?;
                return Err(Refusal::DeliveryCopyFailed { error }.into());
            }
            Taken::Holding { branch: Some(row), .. } => row,
        };
        let start = self.store.delivery_turn(&root.id)?.and_then(|turn| turn.start_sha);
        let usable = self.use_branch(&branch, &root.id).and_then(|folders| match start {
            Some(start) => Ok((folders, start, false)),
            None => self.branch_tip(&branch.branch, &folders).map(|tip| (folders, tip, true)),
        });
        let (folders, start, first) = match usable {
            Ok(usable) => usable,
            Err(error) => {
                let attempts = branch.attempts + 1;
                let retry_at = stamp(self.now_utc() + retry_delay(attempts));
                tracing::warn!(task = %root.id, branch = %branch.branch, %error, attempts, %retry_at, "can't use the project's branch now; its deliveries wait until retry_at");
                self.store.branch_unusable(&branch.id, &error, &retry_at)?;
                self.store.give_back_turn(&root.id)?;
                return Ok(Workspace::Waiting);
            }
        };
        if branch.attempts != 0 || branch.error.is_some() {
            self.store.branch_usable(&branch.id)?;
        }
        if first {
            self.store.turn_started(&root.id, &start, &now)?;
        }
        if let Err(error) = delivery_folder(&folders) {
            tracing::warn!(task = %root.id, %error, "could not make the delivery's folder");
            self.store.turn_failed(&root.id, &error)?;
            return Err(Refusal::DeliveryCopyFailed { error }.into());
        }
        let start = self.store.delivery_turn(&root.id)?.and_then(|turn| turn.start_sha).or(Some(start));
        self.ready(root, settings, Code::Branch { branch, task: root.id.clone(), start })
    }

    /// The project's branch a delivery claims when the project has none it can use: a new id, the canonical
    /// `<deliveries>/<project>/branch-<id>/code`, and Delivery setup's repository and base branch.
    fn branch_claim(&self, project: &str, settings: &DeliverySettings) -> std::result::Result<BranchClaim, String> {
        let folder = self.deliveries_root().join(project);
        let folder = std::fs::create_dir_all(&folder)
            .and_then(|()| folder.canonicalize())
            .map_err(|e| format!("could not make {}: {e}", folder.display()))?;
        let id = crate::ids::new_id();
        let code = folder.join(format!("{BRANCH_FOLDER}{id}")).join(CODE);
        let path = code.to_str().ok_or_else(|| format!("Git can't use the folder {}", code.display()))?;
        Ok(BranchClaim {
            id,
            repository: settings.repository.clone(),
            path: path.to_string(),
            base_branch: settings.base_branch.clone(),
        })
    }

    /// Where the bots of the run `run_id` work on the code: in the copy of the delivery it belongs to, from the commit
    /// its part started at, if it is a part, and the commit its delivery started at on the project's branch.
    pub(super) fn run_brief(&self, run_id: &str) -> Result<Option<CodeBrief>> {
        let Some(brief) = self.root_brief(self.store.root_task_of_run(run_id)?)? else { return Ok(None) };
        Ok(Some(CodeBrief { part_start: self.store.part_started_from(run_id)?, ..brief }))
    }

    /// The commit the branch of the delivery the chat `session` belongs to is at, read in the copy the delivery works
    /// in, when a part of the delivery starts (`CodeBrief::part_start`). None without such a copy, as for a delivery
    /// with separate copies off: Sonata runs no Git in the user's own checkout for this. None too when Git fails, which
    /// is logged; the part's steps then name where the delivery started, as before.
    pub(super) fn part_start(&self, session: &str) -> Result<Option<String>> {
        let Some(copy) = self.ready_folders(self.store.root_task_of_session(session)?)? else { return Ok(None) };
        match self.branch_tip(&copy.branch, &copy.folders) {
            Ok(head) => Ok(Some(head)),
            Err(error) => {
                tracing::warn!(task = %copy.task, branch = %copy.branch, %error, "could not read where the delivery's branch is; the part starts without it");
                Ok(None)
            }
        }
    }

    /// The commit `branch` is at, read in the copy `folders` names, where Git looks for no repository around it.
    fn branch_tip(&self, branch: &str, folders: &CopyFolders) -> std::result::Result<String, String> {
        let ceiling = [("GIT_CEILING_DIRECTORIES", text(&folders.ceiling)?)];
        let reference = format!("refs/heads/{branch}^{{commit}}");
        let tip = self
            .git_with(&folders.code, &["rev-parse", "--verify", "--quiet", &reference], &ceiling, git::TIMEOUT)
            .map_err(|e| e.to_string())?;
        match tip.trim() {
            "" => Err(format!("the branch {branch} has no commit")),
            tip => Ok(tip.to_string()),
        }
    }

    /// Where the bots of the work a chat belongs to work on the code.
    pub(super) fn session_brief(&self, session: &str) -> Result<Option<CodeBrief>> {
        self.root_brief(self.store.root_task_of_session(session)?)
    }

    /// The root task of the delivery the work a chat belongs to is part of, while its bots work on the delivery's
    /// code (`root_brief`). The parts of a delivery share that code, so they run one at a time.
    pub(super) fn delivery_of_session(&self, session: &str) -> Result<Option<String>> {
        let root = self.store.root_task_of_session(session)?;
        let id = root.as_ref().map(|root| root.id.clone());
        Ok(self.root_brief(root)?.and(id))
    }

    /// Where the bots of a run that is not stored yet work on the code: in the delivery of the chat that started it.
    pub(super) fn opener_brief(&self, run: &WorkflowRun) -> Result<Option<CodeBrief>> {
        run.opener_session.as_deref().map(|session| self.session_brief(session)).transpose().map(Option::flatten)
    }

    /// The copy of the code the bots of the run `run_id` work in, while the engine may read it (`ready_folders`).
    pub(super) fn run_copy(&self, run_id: &str) -> Result<Option<PathBuf>> {
        Ok(self.ready_folders(self.store.root_task_of_run(run_id)?)?.map(|copy| copy.folders.code))
    }

    /// The copy of the code of the run `run_id` while the engine may read it (`ready_folders`), with the folder Git
    /// stops looking for a repository at (`GIT_CEILING_DIRECTORIES`), as `read_candidate` runs Git there: in the copy
    /// only, never in a folder around Sonata's.
    pub(super) fn run_copy_git(&self, run_id: &str) -> Result<Option<(PathBuf, String)>> {
        let Some(copy) = self.ready_folders(self.store.root_task_of_run(run_id)?)? else { return Ok(None) };
        Ok(text(&copy.folders.ceiling).ok().map(|ceiling| (copy.folders.code.clone(), ceiling.to_string())))
    }

    /// The copy of the code the bots of the work the chat `session` belongs to work in, while the engine may read it.
    pub(super) fn session_copy(&self, session: &str) -> Result<Option<PathBuf>> {
        Ok(self.ready_folders(self.store.root_task_of_session(session)?)?.map(|copy| copy.folders.code))
    }

    /// The copy of the code of the delivery `root`, while the engine may read files in it: its own ready copy, or the
    /// project's branch while the delivery holds the turn on it (`code_of`), once its folders are shown to be Sonata's
    /// own (`copy_folders`, `branch_folders`) and the copy's folder is there. None otherwise, so a removed copy, or a
    /// branch whose turn passed to another delivery, never makes an approved file count as removed. Separate copies
    /// don't matter here: turning them off only keeps new deliveries off the branch, and a delivery that has a copy is
    /// still read there until it is over.
    fn ready_folders(&self, root: Option<RootTask>) -> Result<Option<ReadCopy>> {
        let Some(root) = root else { return Ok(None) };
        let copy = match self.code_of(&root)? {
            Some(Code::Own(row)) => self.copy_folders(&row).ok().map(|folders| ReadCopy {
                task: row.work_item_id,
                repository: row.repository,
                branch: row.branch,
                base_sha: row.base_sha,
                folders,
            }),
            Some(Code::Branch { branch, task, start }) => {
                self.branch_folders(&branch, &task).ok().map(|folders| ReadCopy {
                    task,
                    repository: branch.repository,
                    base_sha: start.unwrap_or(branch.base_sha),
                    branch: branch.branch,
                    folders,
                })
            }
            Some(Code::Repository) | None => None,
        };
        Ok(copy.filter(|copy| real(&copy.folders.code) && copy.folders.code.is_dir()))
    }

    /// Where the bots of the delivery `root` work on the code, in this order: its own ready copy; the project's branch,
    /// while the delivery holds the turn on it and the branch is ready; the repository, while it holds the turn with
    /// separate copies off or was running when the project's branch came, and for a delivery with no turn and no copy,
    /// which started with separate copies off before the project's branch came. None otherwise: its own copy is being
    /// made or was removed, it waits for its turn, its branch is being made, or its turn is over.
    fn code_of(&self, root: &RootTask) -> Result<Option<Code>> {
        let store = self.store.scoped(&root.project_id);
        match store.delivery_copy(&root.id)? {
            Some(row) if row.status == WorkspaceStatus::Ready => return Ok(Some(Code::Own(row))),
            Some(_) => return Ok(None),
            None => {}
        }
        Ok(match store.delivery_turn(&root.id)? {
            Some(turn) if turn.state == TurnState::Holding => match &turn.branch_id {
                Some(id) => store
                    .project_branch(id)?
                    .filter(|branch| branch.status == BranchStatus::Ready)
                    .map(|branch| Code::Branch { branch, task: root.id.clone(), start: turn.start_sha.clone() }),
                None => Some(Code::Repository),
            },
            Some(turn) if turn.state == TurnState::Adopted => Some(Code::Repository),
            Some(_) => None,
            None => match store.delivery_settings()? {
                Some(settings) if self.delivers(root, &settings)? => Some(Code::Repository),
                _ => None,
            },
        })
    }

    /// The code a receipt handed in at a step of the run `run_id` is about, as Sonata reads it in the copy the run's
    /// delivery works in (`ready_folders`): the repository and branch of the copy, the commit the delivery's change is
    /// measured from, and the copy's HEAD and whether it has changes no commit holds. None without such a copy, as for
    /// a delivery with separate copies off: Sonata runs no Git in the user's own checkout for this. None too when Git
    /// fails, which is logged; the bot's result stands without it.
    pub(super) fn run_candidate(&self, run_id: &str) -> Result<Option<Candidate>> {
        let Some(copy) = self.ready_folders(self.store.root_task_of_run(run_id)?)? else { return Ok(None) };
        match self.read_candidate(&copy) {
            Ok(candidate) => Ok(Some(candidate)),
            Err(error) => {
                tracing::warn!(task = %copy.task, %error, "could not read the copy of the code for a receipt; recorded it without the candidate");
                Ok(None)
            }
        }
    }

    /// Reads the copy's HEAD and status, without taking Git's optional locks. Git looks for the repository in the
    /// copy only, never in a folder around Sonata's. Its base is the copy's base for a delivery's own copy, and the
    /// commit the delivery started from on the project's branch.
    fn read_candidate(&self, copy: &ReadCopy) -> std::result::Result<Candidate, String> {
        let folders = &copy.folders;
        let ceiling = [("GIT_CEILING_DIRECTORIES", text(&folders.ceiling)?)];
        let git = |args: &[&str]| self.git_with(&folders.code, args, &ceiling, git::TIMEOUT).map_err(|e| e.to_string());
        let head = git(&["rev-parse", "--verify", "HEAD"])?.trim().to_string();
        let dirty = !git(&["--no-optional-locks", "status", "--porcelain"])?.trim().is_empty();
        Ok(Candidate {
            repository: copy.repository.clone(),
            worktree: text(&folders.code)?.to_string(),
            branch: copy.branch.clone(),
            base_sha: copy.base_sha.clone(),
            head_sha: head,
            dirty,
        })
    }

    /// What the bots of the delivery `root` are told of where they work (`code_of`): its own ready copy, the project's
    /// branch while it holds the turn, or the repository with separate copies off. Separate copies decide only when a
    /// delivery takes its turn, so a delivery that started without a copy is told the repository until it is over,
    /// even once copies are turned on. None while the copy or branch is being made, while the delivery waits for its
    /// turn, once its copy was removed or its turn is over, and for a root that is no delivery.
    fn root_brief(&self, root: Option<RootTask>) -> Result<Option<CodeBrief>> {
        let Some(root) = root else { return Ok(None) };
        let Some(settings) = self.store.scoped(&root.project_id).delivery_settings()? else { return Ok(None) };
        let Some(code) = self.code_of(&root)? else { return Ok(None) };
        let browser = self.browser_check(&root.project_id, &settings)?;
        let failing = self.already_failing(&root.project_id)?;
        Ok(Some(brief(&code, &settings, !self.is_setup_check(&root)?, browser, failing)))
    }

    /// Removes the copies of deliveries that are over: the task is finished or gone, nothing below it still works,
    /// and no session of theirs is kept (`keep_copies`). A copy's uncommitted work, staged work included, is saved
    /// first, under `refs/sonata/leftovers/<task>`, and a branch with nothing on it goes too. A copy that can't be
    /// removed, such as one in which a submodule or another repository holds work Sonata can't save, stays ready, with
    /// the error, and no pass tries it again before a wait that doubles with each failure in a row (`retry_delay`).
    /// Then it ends the turns of the deliveries that are over on their project's branch (`end_turns`), forgets the
    /// waiting turns of deliveries that will not start, and retires the branches the PM left (`retire_branches`).
    /// Whether a turn ended or a branch was retired, so that the next delivery may start. Runs no Git when nothing
    /// is due, and one pass at a time.
    pub fn tidy_copies(&self) -> Result<bool> {
        let _pass = self.inner.tidying.lock().unwrap();
        let kept = self.inner.kept_copies.lock().unwrap().clone();
        for (row, title) in self.store.delivery_copies_to_tidy(&stamp(self.now_utc()), &kept)? {
            match self.remove_copy(&row, &title) {
                Ok(()) => {
                    self.store.delivery_copy_removed(&row.work_item_id)?;
                    tracing::info!(task = %row.work_item_id, branch = %row.branch, "removed the task's copy of the code");
                }
                Err(error) => {
                    let attempts = row.attempts + 1;
                    let retry_at = stamp(self.now_utc() + retry_delay(attempts));
                    tracing::warn!(task = %row.work_item_id, error = %error, attempts, %retry_at, "could not remove the task's copy of the code; a pass tries again after retry_at");
                    self.store.delivery_copy_error(&row.work_item_id, &error, &retry_at)?;
                }
            }
        }
        let ended = self.end_turns(&kept)?;
        let forgotten = self.store.forget_stale_waiting()?;
        if forgotten != 0 {
            tracing::info!(forgotten, "forgot the turns of deliveries that ended before their turn came");
        }
        let retired = self.retire_branches()?;
        Ok(ended || retired)
    }

    /// `tidy_copies` after a task's change that stands whatever becomes of its copy. When a turn ended or a branch
    /// was retired, the deliveries that wait start at once (`reconcile_work_items`), in every project.
    pub(super) fn tidy_copies_after(&self, change: &str) {
        match self.tidy_copies() {
            Ok(false) => {}
            Ok(true) => {
                let all = Engine { store: self.store.unscoped(), inner: self.inner.clone() };
                if let Err(error) = all.reconcile_work_items() {
                    tracing::error!(%error, change, "could not start the deliveries that wait for their turn");
                }
            }
            Err(error) => tracing::error!(%error, change, "could not look for copies of the code to remove"),
        }
    }

    /// Keeps the copy of the code of the `sessions`' tasks from every pass until the hold is dropped: a bot may be
    /// about to work in it. A pass that comes meanwhile leaves the copy for the next one.
    pub(super) fn keep_copies(&self, sessions: Vec<String>) -> CopyHold<'_> {
        self.inner.kept_copies.lock().unwrap().extend(sessions.iter().cloned());
        CopyHold { kept: &self.inner.kept_copies, sessions }
    }

    /// After a CLI of `session` is done starting, however it went. While it started, its task's copy was kept. If the
    /// task was cancelled meanwhile, `start` has closed the CLI and no other change of the task may come to remove
    /// the copy, so this pass does, unless the Cancel still stops the task's sessions: then the Cancel's own pass does.
    pub(super) fn tidy_copies_after_start(&self, session: &str) {
        match self.store.work_item_cancelled_session(session) {
            Ok(true) => {
                self.tidy_copies_after("a cancelled task's session started");
                self.emit_work_items();
            }
            Ok(false) => {}
            Err(error) => {
                tracing::error!(%error, "could not read whether the started session's task was cancelled; its copy of the code waits for a later pass")
            }
        }
    }

    /// At startup: undoes each copy that an earlier run claimed and did not finish making, so its task, still
    /// pending, gets a new one at its next start, and removes what a setup check left of its throwaway copy. A copy
    /// this run is making is left alone. A copy an earlier run could not remove is tried again at once.
    pub(super) fn recover_copies(&self) -> Result<()> {
        self.store.retry_delivery_copies_now()?;
        for project in self.store.list_projects()? {
            let engine = self.for_project(&project.id)?;
            let Some(settings) = engine.store.delivery_settings()? else { continue };
            if let Err(error) = engine.sweep_check_copies(Path::new(&settings.repository), true) {
                tracing::warn!(project = %project.id, %error, "could not clean up after an earlier setup check");
            }
        }
        let started = self.started_at()?;
        for row in self.store.delivery_copies_creating()?.into_iter().filter(|row| row.created_at < started) {
            match self.undo_claim(&row) {
                Ok(()) => {
                    self.store.forget_delivery_copy(&row.work_item_id)?;
                    tracing::info!(task = %row.work_item_id, "removed a copy of the code that a crash left half made");
                }
                Err(error) => {
                    tracing::warn!(task = %row.work_item_id, error = %error, "could not remove a copy of the code that a crash left half made");
                    self.store.delivery_copy_failed(&row.work_item_id, &error)?;
                }
            }
        }
        Ok(())
    }

    /// When this engine started, written as the store writes times.
    pub(super) fn started_at(&self) -> Result<String> {
        let id = self.instance()?;
        Ok(chrono::DateTime::<chrono::Utc>::from(id.datetime()).to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
    }

    /// This engine's id: a ULID, so it tells when the engine started.
    fn instance(&self) -> Result<ulid::Ulid> {
        ulid::Ulid::from_string(&self.inner.instance_id)
            .map_err(|_| CoreError::Internal("the engine instance is not a ULID".into()))
    }

    /// The root task is a delivery: it runs a workflow that the settings tick as changing code or that takes a
    /// step's bot from a Delivery role, or it is the setup check's task.
    fn delivers(&self, root: &RootTask, settings: &DeliverySettings) -> Result<bool> {
        if root.roles || root.workflow_id.as_ref().is_some_and(|id| settings.workflows.contains(id)) {
            return Ok(true);
        }
        self.is_setup_check(root)
    }

    /// A workflow with a step that takes its bot from a Delivery role starts only from the chat `opener` of a task
    /// inside a delivery, whose copy of the code its bots work in. Refused in English, for the bot that asked.
    pub(super) fn check_runs_in_delivery(&self, name: &str, def: &WorkflowDef, opener: Option<&str>) -> Result<()> {
        if def.steps.iter().all(|s| s.role.is_none()) || self.in_delivery(opener)? {
            return Ok(());
        }
        Err(crate::orchestration::invalid(format!(
            "\"{}\" works on the project's code, so it runs as a task on the board. Suggest it to the user with \
             `sbot board propose`.",
            crate::envelope::flat(name)
        )))
    }

    /// A workflow with a step that proves a defect (`VerdictRule.proves`) proves it with the commits Sonata reads in its
    /// delivery's copy of the code (`gates::fails_first`, `gates::passes_after`): Sonata runs no Git in the user's
    /// own checkout. So a run of it starts only where it has such a copy: the delivery `root` has a ready one of its
    /// own or holds the turn on the project's branch, or, for a delivery that has not started yet (`fresh`), Delivery
    /// setup has separate copies on. Separate copies decide only when a delivery takes its turn: one on the branch
    /// keeps it after they are turned off, and one that took its turn without a branch gets none after they are
    /// turned on, so it is refused whatever they are set to now, with its own refusal: only a new task can run the
    /// workflow. Refused before anything is made, so no bot works on a defect it can't prove.
    pub(super) fn check_proof_copy(
        &self,
        workflow: &str,
        def: &WorkflowDef,
        root: Option<&str>,
        fresh: bool,
    ) -> Result<()> {
        if def.steps.iter().all(|step| crate::workflow::gates::proves(step).is_none()) {
            return Ok(());
        }
        let workflow = workflow.to_string();
        if let Some(root) = root {
            let own = self.store.delivery_copy(root)?;
            if own.as_ref().is_some_and(|row| row.status == WorkspaceStatus::Ready) {
                return Ok(());
            }
            match self.store.delivery_turn(root)? {
                Some(turn) if matches!(turn.state, TurnState::Holding | TurnState::Adopted) => {
                    return match turn.branch_id {
                        Some(_) => Ok(()),
                        None => Err(Refusal::DeliveryProofStartedWithoutCopy { workflow }.into()),
                    };
                }
                None if !fresh && own.is_none() => {
                    return Err(Refusal::DeliveryProofStartedWithoutCopy { workflow }.into())
                }
                _ => {}
            }
        }
        if fresh && self.store.delivery_settings()?.is_some_and(|settings| settings.separate_copies) {
            return Ok(());
        }
        Err(Refusal::DeliveryProofNeedsCopies { workflow }.into())
    }

    /// The chat `session` belongs to a task inside a delivery.
    fn in_delivery(&self, session: Option<&str>) -> Result<bool> {
        let Some(root) = session.map(|s| self.store.root_task_of_session(s)).transpose()?.flatten() else {
            return Ok(false);
        };
        match self.store.scoped(&root.project_id).delivery_settings()? {
            Some(settings) => self.delivers(&root, &settings),
            None => Ok(false),
        }
    }

    /// The root task is the setup check's task, whose bot changes no code and commits nothing.
    fn is_setup_check(&self, root: &RootTask) -> Result<bool> {
        let check = self.store.scoped(&root.project_id).delivery_probe()?.and_then(|probe| probe.task_id);
        Ok(check.as_deref() == Some(root.id.as_str()))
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
            attempts: 0,
            retry_at: None,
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
        let branch = self.free_branch(repository, &branch_name(title, &claim.work_item_id), &|_| Ok(false))?;
        let id = &claim.work_item_id;
        self.store.name_delivery_copy(id, &branch, &base_sha).map_err(|e| e.to_string())?;
        let add = ["worktree", "add", "-b", &branch, &claim.path, &base_sha];
        self.git_with(repository, &add, &[], git::CHECKOUT_TIMEOUT).map_err(|e| e.to_string())?;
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

    /// `name`, or `name-2`, `name-3`…: the first valid branch name the repository does not have yet, nor `used`. A
    /// name `used` holds is passed over without looking it up in the repository, so `used` must hold finitely many;
    /// after `BRANCH_TRIES` names the repository has, it gives up.
    fn free_branch(
        &self,
        repository: &Path,
        name: &str,
        used: &dyn Fn(&str) -> std::result::Result<bool, String>,
    ) -> std::result::Result<String, String> {
        let (mut n, mut looked_up) = (0u64, 0);
        loop {
            n += 1;
            let candidate = if n == 1 { name.to_string() } else { format!("{name}-{n}") };
            if used(&candidate)? {
                continue;
            }
            self.git(repository, &["check-ref-format", "--branch", &candidate]).map_err(|e| e.to_string())?;
            let taken = self.git(repository, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{candidate}")]);
            if taken.is_err() {
                return Ok(candidate);
            }
            looked_up += 1;
            if looked_up == BRANCH_TRIES {
                return Err(format!("the branches {name} to {candidate} are all taken"));
            }
        }
    }

    /// Makes the project's branch the delivery `task` claimed as it took the first turn on it, in a folder of its own
    /// that must not exist yet. If that fails, it removes what it made.
    fn make_branch(&self, claim: &ProjectBranch, task: &str) -> std::result::Result<ProjectBranch, String> {
        let folders = self.branch_folders(claim, task)?;
        new_folder(&folders.ceiling)?;
        let made = self.check_out_branch(claim);
        match &made {
            Ok(row) => tracing::info!(project = %row.project_id, branch = %row.branch, "made the project's branch"),
            Err(_) => self.undo_branch(claim, &folders),
        }
        made
    }

    /// A worktree on a new branch from the base commit, named after the project: `sonata/<project>`, or the first of
    /// `-2`, `-3`… that neither the repository has nor an earlier project's branch had, so a forge never shows an
    /// earlier branch's pull request for it. The base commit, not the base branch, pins where the branch starts.
    fn check_out_branch(&self, claim: &ProjectBranch) -> std::result::Result<ProjectBranch, String> {
        let repository = Path::new(&claim.repository);
        if !repository.is_dir() {
            return Err(format!("the repository is no longer at {}", claim.repository));
        }
        let base_sha = self.base_commit(repository, &claim.base_branch)?;
        let project = self.store.get_project(&claim.project_id).map_err(|e| e.to_string())?;
        let used = |name: &str| self.store.branch_name_used(name).map_err(|e| e.to_string());
        let branch = self.free_branch(repository, &project_branch_name(&project.name), &used)?;
        self.store.name_branch(&claim.id, &branch, &base_sha).map_err(|e| e.to_string())?;
        let add = ["worktree", "add", "-b", &branch, &claim.path, &base_sha];
        self.git_with(repository, &add, &[], git::CHECKOUT_TIMEOUT).map_err(|e| e.to_string())?;
        self.store.branch_ready(&claim.id, &branch, &base_sha).map_err(|e| e.to_string())?;
        Ok(ProjectBranch { branch, base_sha, status: BranchStatus::Ready, ..claim.clone() })
    }

    /// Removes a project's branch that could not be made: Git's record of it, only if Git registered it, its folder,
    /// and the branch, which `git worktree add -b` makes before it checks out, if nothing is on it. Never prunes.
    fn undo_branch(&self, claim: &ProjectBranch, folders: &CopyFolders) {
        let repository = Path::new(&claim.repository);
        if self.registered(repository, &folders.code) {
            if let Err(error) = self.unregister(repository, &claim.path) {
                tracing::warn!(branch = %claim.path, %error, "could not unregister a failed project's branch");
            }
        }
        if let Err(error) = remove_folder(&folders.ceiling) {
            tracing::warn!(branch = %claim.path, %error, "could not remove a failed project's branch");
        }
        let dropped = match self.store.project_branch(&claim.id) {
            Ok(Some(named)) => self.drop_at_base(repository, &named.branch, &named.base_sha, &folders.code),
            Ok(None) => Ok(()),
            Err(error) => Err(error.to_string()),
        };
        if let Err(error) = dropped {
            tracing::warn!(branch = %claim.path, %error, "could not delete a failed project's branch");
        }
    }

    /// Checks that the ready project's branch can be used for the turn of the delivery `task`: its folders are
    /// Sonata's own (`branch_folders`) and Git lists its worktree on the branch. A worktree whose folder is gone is put
    /// back, on the branch as it is, unless the branch is gone or another worktree has it checked out. Never prunes:
    /// that would drop the user's own worktrees too.
    fn use_branch(&self, branch: &ProjectBranch, task: &str) -> std::result::Result<CopyFolders, String> {
        let folders = self.branch_folders(branch, task)?;
        let repository = Path::new(&branch.repository);
        if !repository.is_dir() {
            return Err(format!("the repository is no longer at {}", branch.repository));
        }
        let reference = format!("refs/heads/{}", branch.branch);
        let worktrees = self.worktrees(repository).map_err(|e| e.to_string())?;
        let listed = worktrees.iter().find(|(listed, _)| same_folder(listed, &folders.code));
        if !missing(&folders.code) {
            return match listed {
                Some((_, Some(on))) if *on == reference => Ok(folders),
                Some(_) => Err(format!("{} is no longer on the branch {}", branch.path, branch.branch)),
                None => Err(format!("Git no longer lists {} as a worktree of {}", branch.path, branch.repository)),
            };
        }
        let mut elsewhere = worktrees.iter().filter(|(listed, _)| !same_folder(listed, &folders.code));
        if elsewhere.any(|(_, on)| on.as_deref() == Some(reference.as_str())) {
            return Err(format!(
                "{} is gone, and another worktree has the branch {} checked out",
                branch.path, branch.branch
            ));
        }
        let commit = format!("{reference}^{{commit}}");
        if self.git(repository, &["rev-parse", "--verify", "--quiet", &commit]).is_err() {
            return Err(format!("the branch {} is no longer in {}", branch.branch, branch.repository));
        }
        if missing(&folders.ceiling) {
            new_folder(&folders.ceiling)?;
        }
        // `--force` reuses Git's record of the worktree whose folder is gone, which still names the branch.
        let mut add = vec!["worktree", "add"];
        add.extend(listed.map(|_| "--force"));
        add.extend([branch.path.as_str(), branch.branch.as_str()]);
        self.git_with(repository, &add, &[], git::CHECKOUT_TIMEOUT).map_err(|e| e.to_string())?;
        tracing::info!(branch = %branch.branch, path = %branch.path, "put back the folder of the project's branch");
        Ok(folders)
    }

    /// Removes a copy that could not be made: Git's record of it, only if Git registered it, the task's folder,
    /// only inside Sonata's deliveries folder, and the branch, which `git worktree add -b` makes before it checks
    /// out, if nothing is on it. Never prunes: that would drop the user's own worktrees too.
    fn undo_copy(&self, claim: &DeliveryWorkspace, folder: &Path) {
        let (repository, code) = (Path::new(&claim.repository), Path::new(&claim.path));
        if self.registered(repository, code) {
            if let Err(error) = self.unregister(repository, &claim.path) {
                tracing::warn!(copy = %claim.path, error = %error, "could not unregister a failed copy of the code");
            }
        }
        if folder_inside(folder, &self.deliveries_root()) {
            if let Err(error) = std::fs::remove_dir_all(folder) {
                tracing::warn!(folder = %folder.display(), error = %error, "could not remove a failed copy of the code");
            }
        }
        let dropped = match self.store.delivery_copy(&claim.work_item_id) {
            Ok(Some(named)) => self.drop_empty_branch(repository, &named, code),
            Ok(None) => Ok(()),
            Err(error) => Err(error.to_string()),
        };
        if let Err(error) = dropped {
            tracing::warn!(copy = %claim.path, error = %error, "could not delete the branch of a failed copy of the code");
        }
    }

    /// Undoes a copy that a crash left half made, once its row is shown to name Sonata's own: Git's record, only
    /// if Git lists it, the task's folder, and the branch, if nothing is on it.
    fn undo_claim(&self, row: &DeliveryWorkspace) -> std::result::Result<(), String> {
        let folders = self.copy_folders(row)?;
        let repository = Path::new(&row.repository);
        if self.registered(repository, &folders.code) {
            self.unregister(repository, &row.path)?;
        }
        remove_folder(&folders.task)?;
        self.drop_empty_branch(repository, row, &folders.code)
    }

    /// Stops the programs the bots left running in the copy, saves the copy's uncommitted work, removes the copy and
    /// its task's folder, and deletes its branch if nothing is on it. Nothing runs before the row is shown to name
    /// Sonata's own copy. A copy whose work Sonata can't save stays, with nothing stopped or removed: Git no longer
    /// knows it, or a submodule or another repository in it holds work (`repositories_with_work`). So does a copy
    /// whose work fails to save.
    fn remove_copy(&self, row: &DeliveryWorkspace, title: &str) -> std::result::Result<(), String> {
        let folders = self.copy_folders(row)?;
        let repository = Path::new(&row.repository);
        if !repository.is_dir() {
            return Err(format!("the repository is no longer at {}", row.repository));
        }
        let worktrees = self.worktrees(repository).map_err(|e| e.to_string())?;
        let listed = worktrees.iter().any(|(listed, _)| same_folder(listed, &folders.code));
        let gone = missing(&folders.code);
        if !listed && !gone {
            return Err(format!("Git no longer lists {} as a worktree of {}", row.path, row.repository));
        }
        if listed && !gone {
            let held = self.repositories_with_work(&row.base_sha, &folders)?;
            if !held.is_empty() {
                return Err(format!(
                    "the copy is kept because a submodule or a repository inside it holds work that Sonata can't \
                     save: {}",
                    held.join(", ")
                ));
            }
        }
        self.stop_programs(&row.project_id, Some(&row.work_item_id), &[&folders.task]);
        let mut leftovers = row.leftovers.clone();
        match (listed, gone) {
            (true, false) => {
                leftovers = self.save_leftovers(row, &folders, title)?.or(leftovers);
                self.unregister(repository, &row.path)?;
            }
            (true, true) => {
                tracing::warn!(copy = %row.path, "the copy's folder is gone; Git keeps its record until its own clean-up")
            }
            (false, _) => {}
        }
        remove_folder(&folders.task)?;
        match leftovers {
            Some(_) => Ok(()),
            None => self.drop_empty_branch(repository, row, &folders.code),
        }
    }

    /// Stops the programs the bots left running in `folders` of the project `project` before Sonata tidies them
    /// (`processes`): a task's folder, with its own copy and its evidence, or the project's branch folder and the
    /// delivery's own. Tells the chat of the delivery `task`, if there is one, which it stopped and which, not a
    /// bot's, it left running there.
    fn stop_programs(&self, project: &str, task: Option<&str>, folders: &[&Path]) {
        let mut done = processes::Stopped::default();
        for folder in folders.iter().filter(|folder| !missing(folder)) {
            let found = self.with_processes(|table, sonata| {
                processes::stop_bot_programs(table, folder, sonata, processes::STOP_WAIT)
            });
            done.stopped.extend(found.stopped);
            done.left.extend(found.left);
        }
        if done.stopped.is_empty() && done.left.is_empty() {
            return;
        }
        tracing::info!(project, task = ?task, stopped = ?done.stopped, left = ?done.left, "looked for the programs running in Sonata's copy of the code before tidying it");
        let Some(task) = task else { return };
        let chat = self.for_project(project).and_then(|engine| Ok((engine.store.delivery_chat(task)?, engine)));
        let (chat, engine) = match chat {
            Ok((Some(chat), engine)) => (chat, engine),
            Ok((None, _)) => return,
            Err(error) => {
                tracing::warn!(task, %error, "could not find the task's chat to tell it of the programs in its copy");
                return;
            }
        };
        if !done.stopped.is_empty() {
            let names = processes::quoted_names(&done.stopped);
            engine.notice(&chat, COPY_PROGRAMS_STOPPED, json!({"count": done.stopped.len(), "names": names}));
        }
        if !done.left.is_empty() {
            engine.notice(&chat, COPY_PROGRAMS_LEFT, json!({"names": processes::quoted_names(&done.left)}));
        }
    }

    /// The programs the bot of the chat `session`, whose handle is `handle`, left running in the copy of the run
    /// `run_id`'s delivery as its step ends, by the panes its CLI ran in (`processes::bot_programs`): in its own copy's
    /// task folder, or in the project's branch folder and the delivery's own folder. None is signalled. None without a
    /// copy, as for a delivery with separate copies off: its bots work in the user's own checkout, where Sonata does
    /// not look.
    pub(super) fn programs_left(&self, run_id: &str, session: &str, handle: &str) -> Result<Option<LeftRunning>> {
        let panes: Vec<String> = {
            let panes = self.inner.panes.lock().unwrap();
            panes.iter().filter(|(_, of)| of.as_str() == session).map(|(pane, _)| pane.clone()).collect()
        };
        if panes.is_empty() {
            return Ok(None);
        }
        let Some(copy) = self.ready_folders(self.store.root_task_of_run(run_id)?)? else { return Ok(None) };
        let folders = copy.folders;
        let mut names = Vec::new();
        for folder in folders.watched() {
            let found = self.with_processes(|table, sonata| processes::bot_programs(table, folder, sonata, &panes));
            names.extend(found.into_iter().filter(|name| !names.contains(name)).collect::<Vec<_>>());
        }
        Ok((!names.is_empty()).then(|| LeftRunning { handle: handle.to_string(), names }))
    }

    /// Runs `look` on the process table, with who this app is to the processes (`processes::Sonata`): the socket its
    /// bots' terminals carry, as `start` gives it, its own process, and its bots' folder.
    fn with_processes<T>(&self, look: impl FnOnce(&dyn ProcessTable, &processes::Sonata) -> T) -> T {
        let socket = self.inner.cfg.paths.bridge_socket().to_string_lossy().into_owned();
        let bots = self.bots_root();
        let bots = bots.canonicalize().unwrap_or(bots);
        let sonata = processes::Sonata { socket: &socket, own: std::process::id(), bots_root: &bots };
        look(self.process_table().as_ref(), &sonata)
    }

    /// The folders of the copy `row` names, if it is Sonata's own: plain project and task ids, and the exact
    /// canonical path `<deliveries>/<project>/<task>/code`, with no link on the way to the task's folder or the
    /// copy. Nothing runs and nothing is removed for a row that is not: it could name one of the user's worktrees.
    fn copy_folders(&self, row: &DeliveryWorkspace) -> std::result::Result<CopyFolders, String> {
        let deliveries = self.deliveries_root();
        let root = deliveries.canonicalize().map_err(|e| format!("could not find {}: {e}", deliveries.display()))?;
        let not_ours = || format!("{} is not Sonata's copy of the task's code", row.path);
        if !plain(&row.project_id) || !plain(&row.work_item_id) {
            return Err(not_ours());
        }
        let task = root.join(&row.project_id).join(&row.work_item_id);
        let code = task.join(CODE);
        let exact = code.to_str() == Some(row.path.as_str());
        let inside = missing(&task) || (folder_inside(&task, &root) && real(&task));
        if !(exact && inside && (missing(&code) || real(&code))) {
            return Err(not_ours());
        }
        Ok(CopyFolders { ceiling: task.clone(), task, code })
    }

    /// The folders of the project's branch `branch` and of the delivery `task` on it, if they are Sonata's own: plain
    /// project, branch and task ids, the exact canonical path `<deliveries>/<project>/branch-<id>/code`, and the
    /// delivery's folder `<deliveries>/<project>/<task>`, with no link on the way to any of them. Nothing writes,
    /// cleans, stops programs or removes folders in them before this passes: a row could name one of the user's
    /// worktrees.
    fn branch_folders(&self, branch: &ProjectBranch, task: &str) -> std::result::Result<CopyFolders, String> {
        let deliveries = self.deliveries_root();
        let root = deliveries.canonicalize().map_err(|e| format!("could not find {}: {e}", deliveries.display()))?;
        let not_ours = || format!("{} is not Sonata's copy of the project's branch", branch.path);
        if !plain(&branch.project_id) || !plain(&branch.id) || !plain(task) {
            return Err(not_ours());
        }
        let project = root.join(&branch.project_id);
        let ceiling = project.join(format!("{BRANCH_FOLDER}{}", branch.id));
        let code = ceiling.join(CODE);
        let task = project.join(task);
        let ours = |folder: &Path| missing(folder) || (folder_inside(folder, &root) && real(folder));
        let exact = code.to_str() == Some(branch.path.as_str());
        if !(exact && ours(&project) && ours(&ceiling) && ours(&code) && ours(&task)) {
            return Err(not_ours());
        }
        Ok(CopyFolders { task, code, ceiling })
    }

    /// The submodules and other repositories in the copy, by their place in it, whose work removing the copy would
    /// delete, as Sonata can't save it under the repository's refs: Git keeps a copy's submodules inside its record of
    /// the copy, and `git add -A` saves another repository as the commit it has checked out, without its files or
    /// history. A submodule that is checked out holds such work when it has changed, staged or untracked files, or a
    /// commit other than the one the copy's HEAD records, in it or in a submodule of its own (`held_submodules`), or
    /// commits no remote has (`submodules_with_commits`). One that is not checked out holds none. Another repository
    /// holds such work when it has changed, staged or untracked files, or commits no remote has; one in a folder the
    /// copy ignores holds none, as Sonata saves no ignored file. `base` is the commit the work is measured from: the
    /// own copy's base, the commit a delivery started from on the project's branch, or the branch's base. Reads only,
    /// so the copy, its index and the repositories in it stay as they are, and reaches no remote.
    fn repositories_with_work(&self, base: &str, folders: &CopyFolders) -> std::result::Result<Vec<String>, String> {
        // Every untracked file, so that a repository in an untracked folder shows too, as its own folder.
        let status = ["status", "--porcelain=v2", "-z", "--ignore-submodules=none", "--untracked-files=all"];
        let status = self.git_in_copy(folders, "", &status)?;
        let mut held = held_submodules(&status, &folders.code);
        let base = commit_id(base).then_some(base);
        self.submodules_with_commits(folders, "", base, &mut held)?;
        for place in inner_repositories(&status, &folders.code) {
            let status = ["status", "--porcelain", "--ignore-submodules=none", "--untracked-files=all"];
            let changed = !self.git_in_copy(folders, &place, &status)?.trim().is_empty();
            if changed || !self.git_in_copy(folders, &place, &UNPUSHED)?.trim().is_empty() {
                held.push(place);
            }
        }
        held.sort();
        held.dedup();
        Ok(held)
    }

    /// Adds to `held` each submodule checked out in the repository at `place` in the copy, the copy itself when it is
    /// empty, with commits that no remote-tracking ref of its own leads to, nor the commit that `base`, a commit of
    /// that repository, records for it, such as a commit made in the submodule and then committed on the copy's
    /// branch, or one on a branch of the submodule's own. It looks in the submodules of each one it does not add the
    /// same way. Without `base`, or for a submodule `base` does not have, nothing is looked past but the remotes, so
    /// more counts, never less.
    fn submodules_with_commits(
        &self,
        folders: &CopyFolders,
        place: &str,
        base: Option<&str>,
        held: &mut Vec<String>,
    ) -> std::result::Result<(), String> {
        let folder = if place.is_empty() { folders.code.clone() } else { folders.code.join(place) };
        let modules =
            checked_out_submodules(&self.git_in_copy(folders, place, &["ls-files", "--stage", "-z"])?, &folder);
        if modules.is_empty() {
            return Ok(());
        }
        let recorded = match base {
            Some(base) => {
                let mut args = vec!["--literal-pathspecs", "ls-tree", "-z", base, "--"];
                args.extend(modules.iter().map(String::as_str));
                // A base this repository can't read is no base: nothing is looked past for it.
                self.git_in_copy(folders, place, &args).map(|listed| recorded_commits(&listed)).unwrap_or_default()
            }
            None => Vec::new(),
        };
        for module in &modules {
            let path = if place.is_empty() { module.clone() } else { format!("{place}/{module}") };
            if held.contains(&path) {
                continue;
            }
            let at_base = recorded.iter().find(|(at, _)| at == module).map(|(_, commit)| commit.as_str());
            let mut args = UNPUSHED.to_vec();
            args.extend(at_base);
            if !self.git_in_copy(folders, &path, &args)?.trim().is_empty() {
                held.push(path);
                continue;
            }
            self.submodules_with_commits(folders, &path, at_base, held)?;
        }
        Ok(())
    }

    /// Git, reading only, in the repository at `place` in the copy, the copy itself when it is empty. Git looks for
    /// that repository in its own folder only: for the copy, never in a folder around Sonata's, and for a repository
    /// in the copy, never in the copy around it.
    fn git_in_copy(&self, folders: &CopyFolders, place: &str, args: &[&str]) -> std::result::Result<String, String> {
        let (folder, ceiling) = match place {
            "" => (folders.code.clone(), &folders.ceiling),
            _ => (folders.code.join(place), &folders.code),
        };
        let mut read = vec!["--no-optional-locks"];
        read.extend_from_slice(args);
        let ceiling = [("GIT_CEILING_DIRECTORIES", text(ceiling)?)];
        self.git_with(&folder, &read, &ceiling, git::TIMEOUT).map_err(|e| e.to_string())
    }

    /// Saves the uncommitted work of the own copy `row` (`write_leftovers`) as `refs/sonata/leftovers/<task>`, and
    /// records it on the row.
    fn save_leftovers(
        &self,
        row: &DeliveryWorkspace,
        folders: &CopyFolders,
        title: &str,
    ) -> std::result::Result<Option<String>, String> {
        let reference = format!("{LEFTOVERS}/{}", row.work_item_id);
        if !self.write_leftovers(folders, &reference, title)? {
            return Ok(None);
        }
        self.store.delivery_copy_leftovers(&row.work_item_id, &reference).map_err(|e| e.to_string())?;
        tracing::info!(task = %row.work_item_id, leftovers = %reference, "saved the uncommitted work of the task's copy");
        Ok(Some(reference))
    }

    /// Saves what the copy has that no commit holds as a commit on top of its HEAD, named `reference`
    /// (`point_leftovers`). Whether it had any. Its tree is the copy's files: a scratch index in `folders.task` leaves the copy's own as it is; seeded
    /// from HEAD, it keeps tracked files that match `.gitignore`. Ignored files are not saved. When the copy's index
    /// holds what neither HEAD nor the files do, such as a file staged and then changed again, the index is saved too,
    /// as `git stash` keeps it: a commit on top of HEAD that is the leftovers' second parent. An index that can't be
    /// written, with unmerged files, is an error, and the copy stays as it is.
    fn write_leftovers(
        &self,
        folders: &CopyFolders,
        reference: &str,
        title: &str,
    ) -> std::result::Result<bool, String> {
        let index = folders.task.join(SCRATCH_INDEX);
        // Git looks for the repository in the copy only, never in a folder around Sonata's.
        let ceiling = ("GIT_CEILING_DIRECTORIES", text(&folders.ceiling)?);
        let scratch = [ceiling, ("GIT_INDEX_FILE", text(&index)?)];
        let mut signed = vec![ceiling];
        signed.extend(IDENTITY);
        let git = |args: &[&str], env: &[(&str, &str)], timeout: Duration| {
            self.git_with(&folders.code, args, env, timeout).map_err(|e| e.to_string())
        };
        let status = ["--no-optional-locks", "status", "--porcelain", "--untracked-files=all"];
        if git(&status, &[ceiling], git::TIMEOUT)?.trim().is_empty() {
            return Ok(false);
        }
        git(&["read-tree", "HEAD"], &scratch, git::TIMEOUT)?;
        git(&["add", "-A"], &scratch, git::CHECKOUT_TIMEOUT)?;
        let tree = git(&["write-tree"], &scratch, git::TIMEOUT)?;
        let head = git(&["rev-parse", "HEAD^{tree}"], &[ceiling], git::TIMEOUT)?;
        let staged = match self.index_tree(folders, ceiling)? {
            Some(own) if own != head.trim() && own != tree.trim() => {
                let message = format!("Sonata: staged work of {title}");
                Some(git(&["commit-tree", "-p", "HEAD", "-m", &message, &own], &signed, git::TIMEOUT)?)
            }
            _ => None,
        };
        let message = format!("Sonata: uncommitted work of {title}");
        let mut commit_tree = vec!["commit-tree", "-p", "HEAD"];
        if let Some(staged) = &staged {
            commit_tree.extend(["-p", staged.trim()]);
        }
        commit_tree.extend(["-m", &message, tree.trim()]);
        let commit = git(&commit_tree, &signed, git::TIMEOUT)?;
        self.point_leftovers(folders, reference, commit.trim(), title)?;
        Ok(true)
    }

    /// Points `reference`, which names what a copy left, at `commit`, never losing what an earlier pass that failed
    /// later saved under it: a ref that holds `commit` already stays, one that `commit` holds moves to it, and any
    /// other moves to a commit with `commit`'s files whose parents are `commit` and the earlier one. Git moves the ref
    /// only from the commit read here.
    fn point_leftovers(
        &self,
        folders: &CopyFolders,
        reference: &str,
        commit: &str,
        title: &str,
    ) -> std::result::Result<(), String> {
        let ceiling = ("GIT_CEILING_DIRECTORIES", text(&folders.ceiling)?);
        let mut signed = vec![ceiling];
        signed.extend(IDENTITY);
        let git = |args: &[&str], env: &[(&str, &str)]| self.git_with(&folders.code, args, env, git::TIMEOUT);
        let holds = |commit: &str, ancestor: &str| {
            git::is_ancestor(self.command_path().as_deref(), &folders.code, &[ceiling], ancestor, commit)
                .map_err(|e| e.to_string())
        };
        let earlier = match git(&["rev-parse", "--verify", "--quiet", &format!("{reference}^{{commit}}")], &[ceiling]) {
            Ok(earlier) => Some(earlier.trim().to_string()),
            Err(GitError::Failed { code: Some(1), .. }) => None,
            Err(error) => return Err(error.to_string()),
        };
        let target = match &earlier {
            None => commit.to_string(),
            Some(earlier) if holds(commit, earlier)? => commit.to_string(),
            Some(earlier) if holds(earlier, commit)? => return Ok(()),
            Some(earlier) => {
                let message = format!("Sonata: work of {title}, with what was saved of it before");
                let tree = format!("{commit}^{{tree}}");
                let both = ["commit-tree", "-p", commit, "-p", earlier, "-m", &message, &tree];
                git(&both, &signed).map_err(|e| e.to_string())?.trim().to_string()
            }
        };
        let old = earlier.unwrap_or_else(|| "0".repeat(commit.len()));
        git(&["update-ref", reference, &target, &old], &[ceiling]).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// The tree the copy's own index holds, written from a copy of it in the task's folder, so the copy's own stays
    /// as it is. None when the copy has no index. An index with unmerged files can't be written: that is an error.
    fn index_tree(&self, folders: &CopyFolders, ceiling: (&str, &str)) -> std::result::Result<Option<String>, String> {
        let git = |args: &[&str], env: &[(&str, &str)]| {
            self.git_with(&folders.code, args, env, git::TIMEOUT).map_err(|e| e.to_string())
        };
        let own = folders.code.join(git(&["rev-parse", "--git-path", "index"], &[ceiling])?.trim());
        let copied = folders.task.join(STAGED_INDEX);
        match std::fs::copy(&own, &copied) {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("could not copy {} to {}: {e}", own.display(), copied.display())),
        }
        let tree = git(&["write-tree"], &[ceiling, ("GIT_INDEX_FILE", text(&copied)?)])?;
        Ok(Some(tree.trim().to_string()))
    }

    /// Deletes the copy's `sonata/` branch if it still points at the base, so nothing was committed on it, and no
    /// worktree but the copy at `code` has it checked out: the user may be looking at it. Compare-and-delete, so a
    /// branch that moves meanwhile stays. Never a branch a project's branch row names, whatever its state: only its
    /// retirement deletes a project's branch (`retire_branches`).
    fn drop_empty_branch(
        &self,
        repository: &Path,
        row: &DeliveryWorkspace,
        code: &Path,
    ) -> std::result::Result<(), String> {
        if self.store.branch_name_used(&row.branch).map_err(|e| e.to_string())? {
            tracing::info!(branch = %row.branch, "kept the branch: it is a project's branch");
            return Ok(());
        }
        self.drop_at_base(repository, &row.branch, &row.base_sha, code)
    }

    /// Deletes the `sonata/` branch `branch` if it still points at `base`, so nothing was committed on it, and no
    /// worktree but the one at `code` has it checked out. Compare-and-delete, so a branch that moves meanwhile stays.
    fn drop_at_base(
        &self,
        repository: &Path,
        branch: &str,
        base: &str,
        code: &Path,
    ) -> std::result::Result<(), String> {
        if !branch.starts_with(BRANCHES) || !commit_id(base) {
            return Ok(());
        }
        let reference = format!("refs/heads/{branch}");
        let tip = match self.git(repository, &["rev-parse", "--verify", "--quiet", &reference]) {
            Ok(tip) => tip,
            Err(GitError::Failed { .. }) => return Ok(()),
            Err(error) => return Err(error.to_string()),
        };
        if tip.trim() != base {
            return Ok(());
        }
        let worktrees = self.worktrees(repository).map_err(|e| e.to_string())?;
        let mut elsewhere = worktrees.iter().filter(|(listed, _)| !same_folder(listed, code));
        if elsewhere.any(|(_, on)| on.as_deref() == Some(reference.as_str())) {
            tracing::info!(%branch, "kept the copy's branch: another worktree has it checked out");
            return Ok(());
        }
        self.git(repository, &["update-ref", "-d", &reference, base]).map(drop).map_err(|e| e.to_string())
    }

    /// Removes the worktree at `code` and Git's record of it. Deleting a big tree may take a while.
    fn unregister(&self, repository: &Path, code: &str) -> std::result::Result<(), String> {
        let remove = ["worktree", "remove", "--force", code];
        self.git_with(repository, &remove, &[], git::CHECKOUT_TIMEOUT).map(drop).map_err(|e| e.to_string())
    }

    /// Git lists `code` among the repository's worktrees.
    fn registered(&self, repository: &Path, code: &Path) -> bool {
        self.worktrees(repository).is_ok_and(|list| list.iter().any(|(listed, _)| same_folder(listed, code)))
    }

    /// The repository's worktrees: each one's folder, and the branch it has checked out.
    fn worktrees(&self, repository: &Path) -> std::result::Result<Vec<(PathBuf, Option<String>)>, GitError> {
        let list = self.git(repository, &["worktree", "list", "--porcelain"])?;
        let mut worktrees: Vec<(PathBuf, Option<String>)> = Vec::new();
        for line in list.lines() {
            if let Some(folder) = line.strip_prefix("worktree ") {
                worktrees.push((PathBuf::from(folder), None));
            } else if let (Some(branch), Some(last)) = (line.strip_prefix("branch "), worktrees.last_mut()) {
                last.1 = Some(branch.to_string());
            }
        }
        Ok(worktrees)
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
        if input.qa_guide.iter().any(|(name, text)| !valid_guide(name, text)) {
            return Err(Refusal::DeliveryGuideInvalid.into());
        }
        // A company rule advises: the admin may save the bots they chose, including the same company or one Sonata
        // can't tell. The rule stays in `problems` and warns in the setup check; no task or workflow run stops on it.
        let broken = self.broken_rules(&input.workflows, &input.roles)?;
        if let Some(blocking) = broken.into_iter().find(|rule| blocks_save(rule)) {
            return Err(blocking.into());
        }
        let publication = input.publication.map(|p| self.checked_publication(&repository, p)).transpose()?;
        Ok(DeliverySettings {
            repository: repository.to_string_lossy().into_owned(),
            base_branch: input.base_branch,
            separate_copies: input.separate_copies,
            workflows: input.workflows,
            test_command: input.test_command,
            test_environment: input.test_environment,
            qa_guide: input.qa_guide,
            browser_qa: input.browser_qa,
            roles: input.roles,
            publication,
            allow_no_review: input.allow_no_review,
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
                None => broken.push(Refusal::DeliveryWorkflowGone),
                Some(workflow) if self.prepares_own_copy(&workflow)? => {
                    broken.push(Refusal::DeliveryWorkflowOwnCopy { workflow: workflow.name })
                }
                Some(_) => {}
            }
        }
        broken.extend(self.role_rules(roles)?);
        Ok(once(broken))
    }

    /// A step bot of `workflow` has the skill with which the Development pack makes its own copy, and the skill is
    /// the 1.0.17 one: its library folder holds the coordinator as a regular file, not a link or a folder. Skills
    /// are shared, so the answer is the same in every project. Role steps name no bot and are skipped.
    fn prepares_own_copy(&self, workflow: &Workflow) -> Result<bool> {
        for step in workflow.def.steps.iter().filter(|s| s.kind.is_bot() && !s.bot_id.is_empty()) {
            if self.store.skills_of(&step.bot_id)?.iter().any(|skill| skill.slug == OWN_COPY_SKILL) {
                let script = self.skills_dir().join(OWN_COPY_SKILL).join(OWN_COPY_SCRIPT);
                return Ok(std::fs::symlink_metadata(script).is_ok_and(|m| m.file_type().is_file()));
            }
        }
        Ok(false)
    }

    fn role_rules(&self, roles: &DeliveryRoles) -> Result<Vec<Refusal>> {
        let mut broken = Vec::new();
        let mut bot = |role: DeliveryRole, id: &Option<String>| -> Result<Option<Bot>> {
            let Some(id) = id else { return Ok(None) };
            let found = self.store.get_bot(id)?.filter(|b| b.project_id == self.store.project_key());
            if found.is_none() {
                broken.push(Refusal::DeliveryRoleMissing { role });
            }
            Ok(found)
        };
        let writer = bot(DeliveryRole::Writer, &roles.writer)?;
        let reviewer = bot(DeliveryRole::Reviewer, &roles.reviewer)?;
        let qa = bot(DeliveryRole::Qa, &roles.qa)?;
        if let Some(writer) = writer {
            let reviews = |vendor| Refusal::DeliveryReviewerSameVendor { vendor };
            let tests = |vendor| Refusal::DeliveryTesterSameVendor { vendor };
            broken.extend(reviewer.and_then(|other| pair_rule(&writer, &other, reviews)));
            broken.extend(qa.and_then(|other| pair_rule(&writer, &other, tests)));
        }
        broken.extend(self.role_workflow_rules(roles)?);
        Ok(broken)
    }

    /// For each workflow of the project with a step that takes its bot from a Delivery role, every "different AI
    /// company" rule that the bots `roles` chose break, as advice. A rule between the writer's step and the reviewer's
    /// or the tester's is the job pair `role_rules` names once for all workflows, so it is left out here: each route
    /// of the Development pack has one. Two steps of one role both work with its bot, so they are named as two steps
    /// that use its company.
    fn role_workflow_rules(&self, roles: &DeliveryRoles) -> Result<Vec<Refusal>> {
        let mut broken = Vec::new();
        for workflow in self.store.list_workflows()? {
            if workflow.def.steps.iter().all(|s| s.role.is_none()) {
                continue;
            }
            let roster = self.roster_by(&workflow.def, roles)?;
            let breaks = |step, other, vendor| Refusal::DeliveryRolesBreakWorkflow {
                workflow: workflow.name.clone(),
                step,
                other,
                vendor,
            };
            for (_, _, rule) in role_company_advice(&workflow.def, &roster, roles)
                .into_iter()
                .filter(|(step, other, _)| !job_pair(step, other))
            {
                broken.push(match rule {
                    Refusal::WorkflowSameVendor { step, other, vendor } => breaks(step, other, vendor),
                    Refusal::WorkflowVendorUnknown { bot, .. } => Refusal::DeliveryRoleVendorUnknown { bot },
                    Refusal::WorkflowSameRole { step, other, role } => {
                        let member = roles.bot(role).and_then(|id| roster.get(id));
                        match member.and_then(|m| m.vendor) {
                            Some(vendor) => breaks(step, other, vendor_name(vendor).to_string()),
                            None => Refusal::DeliveryRoleVendorUnknown {
                                bot: member.map_or_else(String::new, |m| m.handle.clone()),
                            },
                        }
                    }
                    other => other,
                });
            }
        }
        Ok(broken)
    }
}

/// Where a copy is, once its row is shown to name Sonata's own.
struct CopyFolders {
    /// `<deliveries>/<project>/<task>`: the delivery's evidence folder and the scratch indexes, and its own copy.
    task: PathBuf,
    /// The copy: `<task>/code`, or the project's branch at `<deliveries>/<project>/branch-<id>/code`.
    code: PathBuf,
    /// Where Git stops looking for a repository around the copy (`GIT_CEILING_DIRECTORIES`): the task's folder for
    /// its own copy, `branch-<id>` for the project's branch.
    ceiling: PathBuf,
}

impl CopyFolders {
    /// The folders the bots of the delivery may leave programs running in: the copy's folder, and the delivery's own.
    fn watched(&self) -> Vec<&Path> {
        let mut folders = vec![self.ceiling.as_path()];
        if self.task != self.ceiling {
            folders.push(&self.task);
        }
        folders
    }
}

/// `name` is one plain folder name: not empty, no `/`, not `.` or `..`.
fn plain(name: &str) -> bool {
    let mut parts = Path::new(name).components();
    matches!((parts.next(), parts.next()), (Some(Component::Normal(part)), None) if part == name)
}

/// The path inside a copy of the code that `repo_path` names: plain names joined by `/`, none of them `.git`. None for
/// anything else, such as an absolute path, `..`, `.` or an empty part, which is never read.
pub(super) fn in_copy(repo_path: &str) -> Option<PathBuf> {
    let parts: Vec<&str> = repo_path.split('/').collect();
    parts.iter().all(|part| plain(part) && !part.eq_ignore_ascii_case(".git")).then(|| parts.iter().collect())
}

/// Where `source`, a canonical path, is in the copy of the code at `code`, `/`-separated: None outside it, and in
/// Git's own folder.
pub(super) fn repo_path(code: &Path, source: &Path) -> Option<String> {
    let parts = source.strip_prefix(code).ok()?.iter().map(|part| part.to_str()).collect::<Option<Vec<_>>>()?;
    let joined = parts.join("/");
    in_copy(&joined).map(|_| joined)
}

/// Opens the regular file at `relative` inside the copy at `code`, never through a link: None when a part of the way
/// is a link, the file is missing or not a regular file, or its real path is not inside the copy. The file opened must
/// be the one checked, so a link swapped in meanwhile opens another file, which is refused.
pub(super) fn open_in_copy(code: &Path, relative: &Path) -> Option<std::fs::File> {
    use std::os::unix::fs::MetadataExt;
    let mut path = code.to_path_buf();
    let mut checked = None;
    for part in relative.iter() {
        path.push(part);
        let metadata = std::fs::symlink_metadata(&path).ok()?;
        if metadata.file_type().is_symlink() {
            return None;
        }
        checked = Some(metadata);
    }
    let checked = checked.filter(std::fs::Metadata::is_file)?;
    let file = std::fs::File::open(&path).ok()?;
    let opened = file.metadata().ok()?;
    let same = opened.is_file() && opened.dev() == checked.dev() && opened.ino() == checked.ino();
    (same && folder_inside(&path, code)).then_some(file)
}

/// Nothing is at `path`, not even a link.
fn missing(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
}

/// `path` exists and is where it says: no link on the way to it.
fn real(path: &Path) -> bool {
    path.canonicalize().is_ok_and(|real| real == path)
}

/// `listed` and `code` are the same folder.
fn same_folder(listed: &Path, code: &Path) -> bool {
    listed == code || listed.canonicalize().is_ok_and(|p| code.canonicalize().is_ok_and(|c| p == c))
}

/// The submodules in `status`, the `git status --porcelain=v2 -z --ignore-submodules=none` of the copy at `code`,
/// that hold work: by their place in the copy, as Git names them. Git sums a submodule up, its own submodules
/// included, as `S<c><m><u>`: `C` when it has another commit checked out than the one the copy's index records, `M`
/// for changed or staged files, `U` for untracked ones. A commit the copy's index changed from HEAD's (`X`, the first
/// letter of `XY`, not `.`) counts only when the submodule is checked out, with a `.git` of its own: one that is not
/// holds no work.
fn held_submodules(status: &str, code: &Path) -> Vec<String> {
    let mut entries = status.split('\0');
    let mut held = Vec::new();
    while let Some(entry) = entries.next() {
        // A changed entry has 9 fields, a renamed one 10 and its old place as the next entry, an unmerged one 11.
        let fields = match entry.as_bytes().first() {
            Some(b'1') => 9,
            Some(b'2') => {
                entries.next();
                10
            }
            Some(b'u') => 11,
            _ => continue,
        };
        let parts: Vec<&str> = entry.splitn(fields, ' ').collect();
        let &[_, xy, state, .., path] = parts.as_slice() else { continue };
        if parts.len() != fields || !state.starts_with('S') {
            continue;
        }
        let checked_out = !missing(&code.join(path).join(".git"));
        if state != "S..." || (!xy.starts_with('.') && checked_out) {
            held.push(path.to_string());
        }
    }
    held
}

/// The submodules in `listed`, the `git ls-files --stage -z` of the repository at `folder`, that are checked out
/// (`checked_out`): by their place in it, once each, as an unmerged one is listed once for each side.
fn checked_out_submodules(listed: &str, folder: &Path) -> Vec<String> {
    let mut modules: Vec<String> = listed
        .split('\0')
        .filter_map(|entry| entry.strip_prefix("160000 ")?.split_once('\t'))
        .map(|(_, path)| path.to_string())
        .filter(|path| checked_out(&folder.join(path)))
        .collect();
    modules.dedup();
    modules
}

/// The commit each submodule in `listed`, the `git ls-tree -z` of a commit, records, by the submodule's place.
fn recorded_commits(listed: &str) -> Vec<(String, String)> {
    let recorded = listed.split('\0').filter_map(|entry| {
        let (about, path) = entry.split_once('\t')?;
        Some((path.to_string(), about.strip_prefix("160000 commit ")?.to_string()))
    });
    recorded.collect()
}

/// The repositories in `status`, the `git status --porcelain=v2 -z --untracked-files=all` of the copy at `code`,
/// that are not among its submodules, by their place in the copy: Git lists each as an untracked folder, ending in
/// `/`, and does not look inside it. One in a folder the copy ignores is not listed.
fn inner_repositories(status: &str, code: &Path) -> Vec<String> {
    let listed = status.split('\0').filter_map(|entry| entry.strip_prefix("? ")?.strip_suffix('/'));
    listed.filter(|place| checked_out(&code.join(place))).map(str::to_string).collect()
}

/// `folder` is a repository's own: a folder, with no link on the way to it, that has a `.git`.
fn checked_out(folder: &Path) -> bool {
    real(folder) && !missing(&folder.join(".git"))
}

/// `text` can be a commit's id: hexadecimal digits, at least one, so Git never reads it as an option.
fn commit_id(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Removes a task's folder that `copy_folders` checked, if it is still there.
fn remove_folder(folder: &Path) -> std::result::Result<(), String> {
    match std::fs::remove_dir_all(folder) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("could not remove {}: {e}", folder.display()))
        }
        _ => Ok(()),
    }
}

fn text(path: &Path) -> std::result::Result<&str, String> {
    path.to_str().ok_or_else(|| format!("Git can't use the folder {}", path.display()))
}

/// A company rule names the bots the admin chose. It is advice: it does not stop the save, and the setup check's
/// roles item only warns on it.
fn blocks_save(rule: &Refusal) -> bool {
    !matches!(
        rule,
        Refusal::DeliveryRoleVendorUnknown { .. }
            | Refusal::DeliveryReviewerSameVendor { .. }
            | Refusal::DeliveryTesterSameVendor { .. }
            | Refusal::DeliveryRolesBreakWorkflow { .. }
            | Refusal::WorkflowSameVendor { .. }
            | Refusal::WorkflowVendorUnknown { .. }
            | Refusal::WorkflowSameRole { .. }
    )
}

/// `s` and `other` take their bots from Delivery roles, one the writer's and the other the reviewer's or the
/// tester's: the job pair whose AI companies `role_rules` names itself.
fn job_pair(s: &Step, other: &Step) -> bool {
    let role = |s: &Step| s.role.filter(|_| s.bot_id.is_empty());
    let writes = |role: Option<DeliveryRole>| role == Some(DeliveryRole::Writer);
    let checks = |role: Option<DeliveryRole>| matches!(role, Some(DeliveryRole::Reviewer | DeliveryRole::Qa));
    (writes(role(s)) && checks(role(other))) || (checks(role(s)) && writes(role(other)))
}

/// Each rule once, in order.
fn once(rules: Vec<Refusal>) -> Vec<Refusal> {
    let mut once = Vec::new();
    for rule in rules {
        if !once.contains(&rule) {
            once.push(rule);
        }
    }
    once
}

/// The checks a bot makes, as the settings ask: the tests when there is a test command, and the browser when tasks
/// may need browser testing.
const GUIDE: [&str; 6] = ["startup", "shutdown", "sign_in", "journeys", "diagnostics", "documentation"];
pub(super) fn contains_key_material(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    ["xoxb-", "xoxa-", "xoxp-", "xoxr-", "xoxs-", "xapp-", "sk_live_", "gho_", "ghs_", "ghu_", "ghr_"]
        .iter()
        .any(|key| lower.contains(key))
        || lower
            .split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '-' | '_' | '.'))
            .any(|part| part.starts_with("eyj") && part.matches('.').count() >= 2)
}

#[test]
fn guide_rejects_unlabelled_keys() {
    for s in ["use xoxb-000-111-test", "use eyJtest.eyJtest.example"] {
        assert!(!valid_guide("sign_in", s));
    }
}

fn valid_guide(name: &str, value: &str) -> bool {
    let lower = value.to_lowercase().replace(['"', char::from(39)], "");
    let compact = lower.split_whitespace().collect::<String>();
    GUIDE.contains(&name)
        && !contains_key_material(value)
        && value.len() <= 4000
        && ![
            "password",
            "passwd",
            "pwd",
            "token",
            "secret",
            "apikey",
            "api_key",
            "api-key",
            "contraseña",
            "passwort",
            "motdepasse",
        ]
        .iter()
        .any(|key| {
            compact.contains(&format!("{key}="))
                || compact.contains(&format!("{key}:"))
                || lower.contains(&format!("--{key}"))
        })
        && !["authorization:", "bearer", "privatekey", "ghp_", "glpat-", "github_pat_"]
            .iter()
            .any(|s| compact.contains(s))
        && !lower.split(|c: char| c.is_whitespace() || matches!(c, '=' | ':')).any(|part| part.starts_with("sk-"))
        && !value.split_whitespace().any(|s| {
            s.split_once("://").is_some_and(|(_, url)| url.split('/').next().is_some_and(|host| host.contains('@')))
        })
}

fn bot_checks(settings: &DeliverySettings) -> Vec<&'static str> {
    [(TESTS, !settings.test_command.is_empty()), (BROWSER, settings.browser_qa)]
        .into_iter()
        .filter_map(|(name, asked)| asked.then_some(name))
        .chain(GUIDE.into_iter().filter(|key| settings.qa_guide.contains_key(*key)))
        .collect()
}

/// SHA-256 of the settings' JSON, as the store saves it.
/// What the setup check checked of `settings`: whether tasks may skip a review changes nothing it checks.
fn settings_hash(settings: &DeliverySettings) -> Result<String> {
    let checked = DeliverySettings { allow_no_review: false, ..settings.clone() };
    Ok(format!("{:x}", Sha256::digest(serde_json::to_string(&checked)?)))
}

/// The ULID in the name of a setup check's throwaway copy, `check-<ulid>`, written exactly as the engine writes it.
fn check_copy_id(name: &str) -> Option<ulid::Ulid> {
    let id = name.strip_prefix(CHECK_COPY)?;
    ulid::Ulid::from_string(id).ok().filter(|ulid| ulid.to_string() == id)
}

fn item(name: &str, result: CheckResult) -> CheckItem {
    CheckItem { name: name.into(), result, detail: None, problems: vec![], evidence: vec![], missing: false }
}

fn passed(name: &str) -> CheckItem {
    item(name, CheckResult::Passed)
}

fn failed(name: &str) -> CheckItem {
    item(name, CheckResult::Failed)
}

fn skipped(name: &str) -> CheckItem {
    item(name, CheckResult::Skipped)
}

/// A check that found the rules `broken`.
fn broke(name: &str, broken: &[Refusal]) -> CheckItem {
    CheckItem { problems: broken.iter().map(problem).collect(), ..failed(name) }
}

/// A check that passes with the advice `rules`, which the admin may act on.
fn advised(name: &str, rules: &[Refusal]) -> CheckItem {
    CheckItem { problems: rules.iter().map(problem).collect(), ..item(name, CheckResult::Warning) }
}

/// A check that failed on `error`: a refusal's rule, else the error's own words.
fn failed_on(name: &str, error: &CoreError) -> CheckItem {
    match error {
        CoreError::Refused(rule) => broke(name, std::slice::from_ref(rule)),
        other => CheckItem { detail: Some(other.to_string()), ..failed(name) },
    }
}

/// The bot's check `name`, as its receipt reports it: passed only when the bot says so, with its reason and the
/// engine's snapshots of the files it cites. Tests the bot reports `failed` ran and some of them fail: deliveries
/// treat those as already failing, so they are a notice. Tests that couldn't run are a problem. A check the receipt
/// leaves out, or a task that ended without one, failed without a word.
fn reported(name: &str, receipt: Option<&RecordedReceipt>) -> CheckItem {
    let check = |receipt: &RecordedReceipt| {
        let mut checks = receipt.report.checks.iter().rev();
        checks.find(|check| check.name.trim().eq_ignore_ascii_case(name)).cloned()
    };
    let Some((receipt, check)) = receipt.and_then(|r| check(r).map(|c| (r, c))) else {
        return CheckItem { missing: true, ..failed(name) };
    };
    let mut evidence: Vec<Attachment> = Vec::new();
    for reference in &check.evidence {
        let bound = receipt.artifacts.iter().find(|binding| &binding.reference == reference);
        if let Some(binding) = bound.filter(|binding| !evidence.contains(&binding.attachment)) {
            evidence.push(binding.attachment.clone());
        }
    }
    if (name == BROWSER || GUIDE.contains(&name))
        && (matches!(check.status, Reported::Skipped | Reported::Blocked)
            || (check.status == Reported::Passed && evidence.is_empty()))
    {
        return CheckItem { missing: true, detail: check.reason, evidence, ..failed(name) };
    }
    let result = match check.status {
        Reported::Passed => CheckResult::Passed,
        Reported::Failed if name == TESTS => CheckResult::AlreadyFailing,
        Reported::Failed
        | Reported::Skipped
        | Reported::Blocked
        | Reported::FailedBefore
        | Reported::FailedAsExpected => CheckResult::Failed,
    };
    let detail = check.reason.filter(|reason| !reason.trim().is_empty());
    CheckItem { detail, evidence, ..item(name, result) }
}

/// What a delivery's bots are told: where `code` is, the commit the delivery started from on the project's branch,
/// to commit their work when it `commits`, what the setup check found about browser testing, and the tests it saw
/// `failing`. The evidence folder is beside a delivery's own copy, and in the delivery's own folder on the project's
/// branch, so one delivery's evidence never reaches the next.
fn brief(
    code: &Code,
    settings: &DeliverySettings,
    commits: bool,
    browser: Option<BrowserCheck>,
    failing: Option<AlreadyFailing>,
) -> CodeBrief {
    let (repository, base_branch, copy, delivery_start) = match code {
        Code::Own(row) => {
            let evidence = Path::new(&row.path).with_file_name(EVIDENCE);
            let copy = CodeCopy { path: row.path.clone(), branch: row.branch.clone(), evidence: shown(&evidence) };
            (row.repository.clone(), row.base_branch.clone(), Some(copy), None)
        }
        Code::Branch { branch, task, start } => {
            let project = Path::new(&branch.path).parent().and_then(Path::parent).unwrap_or(Path::new(""));
            let evidence = project.join(task).join(EVIDENCE);
            let copy =
                CodeCopy { path: branch.path.clone(), branch: branch.branch.clone(), evidence: shown(&evidence) };
            (branch.repository.clone(), branch.base_branch.clone(), Some(copy), start.clone())
        }
        Code::Repository => (settings.repository.clone(), settings.base_branch.clone(), None, None),
    };
    CodeBrief {
        repository,
        base_branch,
        copy,
        commits,
        read_only: false,
        test_command: settings.test_command.clone(),
        test_environment: {
            let mut environment = settings.test_environment.clone();
            for (name, value) in &settings.qa_guide {
                environment.push_str(&format!("\nProject QA guide — {name}: {value}"));
            }
            environment
        },
        browser,
        already_failing: failing,
        part_start: None,
        delivery_start,
        left_running: None,
    }
}

fn shown(path: &Path) -> String {
    path.display().to_string()
}

/// The local day of `at`, a time as the store writes it: `YYYY-MM-DD`.
fn local_day(at: &str) -> Option<String> {
    let at = chrono::DateTime::parse_from_rfc3339(at).ok()?.with_timezone(&chrono::Utc);
    Some(crate::schedule::local_date(at, &chrono::Local).format("%Y-%m-%d").to_string())
}

/// `sonata/<slug>-<suffix>`: the title's words (`slug`), else `task`, and the last 6 characters of the task's id.
fn branch_name(title: &str, id: &str) -> String {
    let suffix = id.get(id.len().saturating_sub(6)..).unwrap_or(id).to_lowercase();
    format!("{BRANCHES}{}-{suffix}", slug(title, "task"))
}

/// `sonata/<slug>`: the project's name folded as a task's title is (`slug`), else `project`.
fn project_branch_name(project: &str) -> String {
    format!("{BRANCHES}{}", slug(project, "project"))
}

/// The words of `text` in lowercase ASCII joined by `-`, at most 40 characters, else `fallback`. Lowercase names
/// can't clash on a case-insensitive disk.
fn slug<'a>(text: &str, fallback: &'a str) -> std::borrow::Cow<'a, str> {
    let folded = deunicode::deunicode(text).to_lowercase();
    let words: Vec<&str> = folded.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let joined = words.join("-");
    match joined[..joined.len().min(SLUG_MAX)].trim_end_matches('-') {
        "" => fallback.into(),
        slug => slug.to_string().into(),
    }
}

/// Makes the delivery's own folder and its evidence folder, or finds them there as real folders.
fn delivery_folder(folders: &CopyFolders) -> std::result::Result<(), String> {
    for folder in [folders.task.clone(), folders.task.join(EVIDENCE)] {
        match std::fs::create_dir(&folder) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && real(&folder) && folder.is_dir() => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(format!("{} is not a folder Sonata made", folder.display()))
            }
            Err(e) => return Err(format!("could not make {}: {e}", folder.display())),
        }
    }
    Ok(())
}

/// Makes the folder `path`, which must not exist yet: a copy never takes over a folder it did not make.
fn new_folder(path: &Path) -> std::result::Result<(), String> {
    std::fs::create_dir(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => format!("{} already exists", path.display()),
        _ => format!("could not make {}: {e}", path.display()),
    })
}

pub(super) fn problem(rule: &Refusal) -> Problem {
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
        qa_guide: input.qa_guide.into_iter().filter(|(_, v)| !v.trim().is_empty()).collect(),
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

/// How long a pass waits to try again to remove a copy after `attempts` removals failed in a row: a minute after
/// the first, doubling with each, at most an hour.
fn retry_delay(attempts: u32) -> chrono::Duration {
    let doublings = attempts.saturating_sub(1).min(i64::BITS - 2);
    chrono::Duration::minutes((RETRY_FIRST_MINUTES << doublings).min(RETRY_MAX_MINUTES))
}

/// `git version 2.39.3 (Apple Git-145)` → (2, 39).
fn git_version(text: &str) -> Option<(u32, u32)> {
    let mut numbers = text.trim().strip_prefix("git version ")?.split(['.', ' ']);
    Some((numbers.next()?.parse().ok()?, numbers.next()?.parse().ok()?))
}

/// The forge's `host/owner/repo` that a push address names: the identity Delivery setup binds the permission to
/// open draft pull requests to, and that publishing checks again. The host is in lower case, an IPv6 one in its
/// brackets. An https address on a port other than 443 keeps it, `gitlab.example:8443/group/repo`: the forge's web
/// pages and API answer there too, so the sign-in check and `gh` or `glab` go there. An ssh address's port is only its
/// SSH server's, so it is left out. None unless it is an https or ssh address without a password.
pub(super) fn remote_identity(url: &str) -> Option<String> {
    let (host, port, path) = scp_address(url).map(|(host, path)| (host, None, path)).or_else(|| web_address(url))?;
    let path = path.trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path).trim_end_matches('/');
    let port = port.map(|port| format!(":{port}")).unwrap_or_default();
    (!host.is_empty() && !path.is_empty()).then(|| format!("{}{port}/{path}", host.to_lowercase()))
}

/// `user@host:path` or `user@[host]:path`.
fn scp_address(url: &str) -> Option<(&str, &str)> {
    let (user, rest) = url.split_once('@')?;
    let (host, Some(path)) = host_and_rest(rest)? else { return None };
    let plain = !user.is_empty() && !user.contains(['/', ':']) && !host.is_empty() && !host.contains('/');
    plain.then_some((host, path))
}

/// `https://…` or `ssh://…`: the host without user, the port of an https address unless it is 443, and the path.
/// None when an https address's port is not a number.
fn web_address(url: &str) -> Option<(&str, Option<u16>, &str)> {
    let (scheme, rest) = url.split_once("://")?;
    let https = match scheme.to_ascii_lowercase().as_str() {
        "https" => true,
        "ssh" => false,
        _ => return None,
    };
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let (user, address) = authority.rsplit_once('@').map_or(("", authority), |(user, address)| (user, address));
    if user.split_once(':').is_some_and(|(_, password)| !password.is_empty()) {
        return None;
    }
    let (host, port) = host_and_rest(address)?;
    let port = match port {
        Some(port) if https && !port.is_empty() => {
            let number: u16 = port.bytes().all(|b| b.is_ascii_digit()).then(|| port.parse().ok()).flatten()?;
            (number != 443).then_some(number)
        }
        _ => None,
    };
    Some((host, port, path.trim_start_matches('/')))
}

/// `host`, `host:rest`, `[host]` or `[host]:rest`: the host, an IPv6 one with its brackets, and what follows the colon
/// after it, if there is one. None when a bracket is left open or something other than a colon follows it.
fn host_and_rest(text: &str) -> Option<(&str, Option<&str>)> {
    let end = if text.starts_with('[') { text.find(']')? + 1 } else { text.find(':').unwrap_or(text.len()) };
    let (host, rest) = text.split_at(end);
    match rest {
        "" => Some((host, None)),
        _ => Some((host, Some(rest.strip_prefix(':')?))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_https_address_keeps_a_port_other_than_443() {
        let name = Some("gitlab.example:8443/group/repo".to_string());
        assert_eq!(remote_identity("https://gitlab.example:8443/group/repo.git"), name);
        assert_eq!(remote_identity("https://GitLab.Example:8443/group/repo"), name, "the host in lower case");
        assert_eq!(remote_identity("https://someone@gitlab.example:8443/group/repo.git"), name, "without the user");
        assert_eq!(remote_identity("https://gitlab.example:08443/group/repo.git"), name, "the port as a number");
        assert_eq!(
            remote_identity("https://gitlab.example:8443/group/subgroup/repo.git").as_deref(),
            Some("gitlab.example:8443/group/subgroup/repo")
        );
    }

    #[test]
    fn port_443_names_the_same_repository_as_no_port() {
        for url in [
            "https://gitlab.example/group/repo.git",
            "https://gitlab.example:443/group/repo.git",
            "https://gitlab.example:/group/repo.git",
            "HTTPS://gitlab.example:443/group/repo",
        ] {
            assert_eq!(remote_identity(url).as_deref(), Some("gitlab.example/group/repo"), "{url}");
        }
    }

    #[test]
    fn an_ssh_port_is_the_ssh_servers_and_is_left_out() {
        // Built with `format!`, so that the repository's secret scan doesn't read the user and host as an email.
        let without_port = format!("ssh://git@{}/group/repo.git", "gitlab.example");
        for url in [
            "ssh://git@gitlab.example:2222/group/repo.git",
            "ssh://gitlab.example:22/group/repo.git",
            without_port.as_str(),
            "git@gitlab.example:group/repo.git",
            "git@GitLab.example:group/repo",
        ] {
            assert_eq!(remote_identity(url).as_deref(), Some("gitlab.example/group/repo"), "{url}");
        }
    }

    #[test]
    fn trailing_slashes_go_before_git_is_taken_off() {
        for (url, name) in [
            ("https://gitlab.example/group/repo.git/", "gitlab.example/group/repo"),
            ("https://gitlab.example:8443/group/repo.git//", "gitlab.example:8443/group/repo"),
            ("ssh://git@gitlab.example:2222/group/repo.git/", "gitlab.example/group/repo"),
            ("git@gitlab.example:group/repo.git/", "gitlab.example/group/repo"),
            ("https://gitlab.example/group/repo/", "gitlab.example/group/repo"),
            ("https://gitlab.example/group/repo/.git", "gitlab.example/group/repo"),
        ] {
            assert_eq!(remote_identity(url).as_deref(), Some(name), "{url}");
        }
    }

    #[test]
    fn an_ipv6_host_keeps_its_brackets() {
        for (url, name) in [
            ("https://[2001:DB8::1]:8443/group/repo.git", "[2001:db8::1]:8443/group/repo"),
            ("https://[2001:db8::1]:443/group/repo.git", "[2001:db8::1]/group/repo"),
            ("https://[2001:db8::1]/group/repo.git", "[2001:db8::1]/group/repo"),
            ("ssh://git@[2001:db8::1]:2222/group/repo.git", "[2001:db8::1]/group/repo"),
            ("git@[2001:db8::1]:group/repo.git", "[2001:db8::1]/group/repo"),
        ] {
            assert_eq!(remote_identity(url).as_deref(), Some(name), "{url}");
        }
    }

    #[test]
    fn an_address_sonata_cant_publish_through_names_no_repository() {
        // Built with `format!`, so that the repository's secret scan doesn't take it for a real password.
        let with_password = format!("https://{}@gitlab.example:8443/group/repo.git", "user:token-placeholder");
        for url in [
            with_password.as_str(),
            "http://gitlab.example:8443/group/repo.git",
            "file:///srv/git/repo.git",
            "/srv/git/repo.git",
            "https://gitlab.example:https/group/repo.git",
            "https://gitlab.example:70000/group/repo.git",
            "https://gitlab.example:+8443/group/repo.git",
            "https://[2001:db8::1/group/repo.git",
            "https://[2001:db8::1]x/group/repo.git",
            "https://gitlab.example:8443/",
            "https://gitlab.example:8443/.git",
            "https://:8443/group/repo.git",
        ] {
            assert_eq!(remote_identity(url), None, "{url}");
        }
    }
}
