//! Publication: a finished delivery's branch pushed to the remote's checked address and opened as a draft pull
//! request, from the PM's button (compounding.md §2.5). Git runs through `git.rs`, the push alone with the
//! repository's hooks on; the forge only through its own tool, `gh` or `glab`, from an empty folder of Sonata's.
//! Sonata stores and passes no credentials: Git uses the user's credential helper or SSH agent, the tools their own
//! sign-in. What Git and the tools say reaches the answer, the record and the log only without the credentials an
//! address in it may carry (`redact`).
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use bridge_proto::receipt::Verdict;
use sha2::{Digest, Sha256};

use super::delivery::{problem, remote_identity, BRANCHES};
use super::git::{self, GitError, Stopped};
use super::*;
use crate::envelope::{flat, inline_quoted};
use crate::ids::now;
use crate::receipts::RecordedReceipt;
use crate::work_items::WorkItem;
use crate::workflow::{gates, prompts};

/// Finds a forge's command-line tool, `gh` or `glab`, by name. The engine's own looks on its command PATH; a test gives
/// one that finds only its fakes.
pub type ForgeResolver = Arc<dyn Fn(&str) -> Option<PathBuf> + Send + Sync>;

/// How long the forge's tool may take to list pull requests or to tell its sign-in.
const LOOK_TIMEOUT: Duration = Duration::from_secs(60);
/// How long it may take to open one.
const CREATE_TIMEOUT: Duration = Duration::from_secs(120);
/// Sonata's folder, in its data folder, where each run of a forge tool gets an empty folder of its own.
const SCRATCH: &str = "publication";
/// The most characters of Git's or a tool's words an attempt keeps.
const SAID_MAX: usize = 2000;
/// The most characters of them the reason quotes.
const QUOTED_MAX: usize = 200;

/// A delivery Sonata may publish, with what it needs for it.
struct Publishable {
    item: WorkItem,
    settings: DeliverySettings,
    publication: Publication,
    copy: DeliveryWorkspace,
    run: WorkflowRun,
}

/// Why an attempt stopped: a rule, Git's or the tool's words among them, or the store.
enum Stop {
    Rule(Refusal),
    Store(CoreError),
}

impl From<Refusal> for Stop {
    fn from(rule: Refusal) -> Stop {
        Stop::Rule(rule)
    }
}

impl From<CoreError> for Stop {
    fn from(error: CoreError) -> Stop {
        match error {
            CoreError::Refused(rule) => Stop::Rule(rule),
            other => Stop::Store(other),
        }
    }
}

/// How an attempt that did not stop ended.
enum Ended {
    /// It recorded the row.
    Recorded,
    /// The last attempt was uncertain and the forge lists no pull request for the branch: the PM confirms first.
    AskFirst,
}

/// What the forge lists for the delivery's branch into its target, from the forge's own repository only.
enum Look {
    Nothing,
    /// The open pull request's address, and its head commit when the forge names one.
    Open {
        url: String,
        head: Option<String>,
    },
    /// Closed or merged.
    Closed(String),
    Many,
}

/// The remote's settings that Git uses when it is given the remote's name but drops when it is given its address,
/// which the push and the check after it get back. No `Debug`: the proxy's address may carry a password.
#[derive(Default)]
struct RemoteExtras {
    /// `remote.<name>.proxy`, kept when it is set to nothing: then the remote goes through no proxy, whatever
    /// `http.proxy` says.
    proxy: Option<String>,
    /// `remote.<name>.proxyAuthMethod`.
    proxy_auth_method: Option<String>,
    /// `remote.<name>.receivepack`, for the push.
    receive_pack: Option<String>,
    /// `remote.<name>.uploadpack`, for the check.
    upload_pack: Option<String>,
}

impl RemoteExtras {
    /// The settings every Git command that reaches the address is given, each as `-c <key>=<value>`: the remote's
    /// proxy as `http.proxy`, an empty one as `http.proxy=`, which turns the proxy off, and how to sign in to it.
    fn config(&self) -> Vec<(&'static str, &str)> {
        let proxy = self.proxy.as_deref().map(|proxy| ("http.proxy", proxy));
        let method = self.proxy_auth_method.as_deref().map(|method| ("http.proxyAuthMethod", method));
        proxy.into_iter().chain(method).collect()
    }
}

/// What the forge's tool says about its sign-in to the forge's host.
pub(super) enum SignIn {
    In,
    Problem(Refusal),
    /// It could not tell: its words.
    Unknown(String),
}

/// A publication under way for a delivery; dropping it ends it.
struct Attempt<'a> {
    publishing: &'a std::sync::Mutex<HashSet<String>>,
    task: String,
}

impl Drop for Attempt<'_> {
    fn drop(&mut self) {
        self.publishing.lock().unwrap().remove(&self.task);
    }
}

/// A folder of Sonata's for one use of a forge tool, removed when dropped: `run`, empty, where the tool runs, so it
/// reads no repository of the user's, and the body file beside it.
struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(data_dir: &Path) -> std::result::Result<Scratch, String> {
        let dir = data_dir.join(SCRATCH).join(ulid::Ulid::new().to_string());
        let made = std::fs::create_dir_all(dir.join("run")).and_then(|()| dir.canonicalize());
        made.map(|dir| Scratch { dir })
            .map_err(|error| format!("could not make a folder for the forge's tool: {error}"))
    }

    fn run(&self) -> PathBuf {
        self.dir.join("run")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The forge's tool, found, with what it is asked about.
struct ForgeTool<'a> {
    engine: &'a Engine,
    forge: Forge,
    tool: PathBuf,
    scratch: Scratch,
    /// `host/owner/repo`, the host with its port when it names one. `gh` takes it as it is; `glab` as an https
    /// address, which keeps the port. (`gh` would drop the port from an address.)
    repository: &'a str,
    branch: &'a str,
    target: &'a str,
}

impl Engine {
    /// How the engine finds `gh` and `glab` from now on.
    pub fn set_forge_resolver(&self, resolver: ForgeResolver) {
        *self.inner.forge_resolver.write().unwrap() = Some(resolver);
    }

    /// Opens the delivery `task`'s draft pull request, one attempt per delivery at a time (compounding.md §2.5). A
    /// delivery already published answers with its pull request and runs nothing. An attempt that stops before Sonata
    /// opens anything records `failed` and refuses with why; one that stops later records `uncertain`. After an
    /// `uncertain` attempt Sonata looks first, and when the forge lists nothing it opens one only with
    /// `confirm_create`: without it, the answer is the record as it was, with `confirm_create` set. A publication
    /// never changes the delivery's own outcome.
    pub async fn publish_delivery(&self, task: &str, confirm_create: bool) -> Result<DeliveryPublication> {
        let engine = self.clone();
        let task = task.to_string();
        tokio::task::spawn_blocking(move || engine.publish(&task, confirm_create))
            .await
            .map_err(|error| CoreError::Internal(format!("publishing stopped: {error}")))?
    }

    /// What Sonata's last attempt to open the delivery `task`'s pull request did; None when it never tried.
    pub fn delivery_publication(&self, task: &str) -> Result<Option<DeliveryPublication>> {
        self.store.delivery_publication(task)
    }

    /// Whether the task `task` may offer to open its draft pull request, and what Sonata's last attempt did: the task
    /// view's reading of what the Overview's card shows. A task that is no delivery may not, and has none.
    pub fn publication_view(&self, task: &str) -> Result<PublicationView> {
        let item = self.store.list_work_items()?.into_iter().find(|item| item.id == task);
        let Some(item) = item else { return Ok(PublicationView { publishable: false, publication: None }) };
        let engine = self.for_project(&item.project_id)?;
        let publication = engine.store.delivery_publication(&item.id)?;
        let publishable = engine.publishable_delivery(item)?.is_some();
        Ok(PublicationView { publishable, publication })
    }

    /// At startup: an attempt an earlier run left `pushing` opened nothing, so it failed; one left `creating` may have
    /// opened the pull request, so it is uncertain. The folders the forge's tools ran in go.
    pub(super) fn recover_publications(&self) -> Result<()> {
        let _ = std::fs::remove_dir_all(self.inner.cfg.paths.data_dir.join(SCRATCH));
        let stopped = Refusal::PublicationFailed { error: "Sonata stopped while it pushed the branch.".into() };
        let changed = self.store.recover_delivery_publications(&self.started_at()?, &problem(&stopped))?;
        if changed > 0 {
            tracing::info!(changed, "recorded the publications an earlier run left under way");
        }
        Ok(())
    }

    /// Whether the forge's tool is there and signed in to the forge's host: the setup check's `forge` item. The host
    /// is the recorded repository's, with its port when it names one (`gitlab.example:8443`), so the tool is asked
    /// about the server that publishing goes to.
    pub(super) fn forge_sign_in(&self, publication: &Publication) -> SignIn {
        let cli = cli(publication.forge);
        let Some(tool) = self.forge_tool(cli) else {
            return SignIn::Problem(Refusal::DeliveryForgeMissing { cli: cli.into() });
        };
        let host = publication.repository.split('/').next().unwrap_or_default().to_string();
        let scratch = match Scratch::new(&self.inner.cfg.paths.data_dir) {
            Ok(scratch) => scratch,
            Err(error) => return SignIn::Unknown(error),
        };
        let args = ["auth".to_string(), "status".into(), format!("--hostname={host}")];
        match git::bounded(self.forge_command(publication.forge, &tool, &scratch.run(), &args), LOOK_TIMEOUT, true) {
            Ok(ran) if ran.status.success() => SignIn::In,
            Ok(_) => SignIn::Problem(Refusal::DeliveryForgeSignedOut { cli: cli.into(), host }),
            Err(Stopped::Missing) => SignIn::Problem(Refusal::DeliveryForgeMissing { cli: cli.into() }),
            Err(stopped) => SignIn::Unknown(stopped_words(cli, &args, stopped, LOOK_TIMEOUT)),
        }
    }

    fn publish(&self, task: &str, confirm_create: bool) -> Result<DeliveryPublication> {
        self.store.require_active()?;
        let item = self.store.list_work_items()?.into_iter().find(|item| item.id == task);
        let Some(item) = item else { return Err(Refusal::PublicationNotAllowed.into()) };
        self.for_project(&item.project_id)?.publish_task(item, confirm_create)
    }

    fn publish_task(&self, item: WorkItem, confirm_create: bool) -> Result<DeliveryPublication> {
        let _attempt = self.attempt(&item.id)?;
        let before = self.store.delivery_publication(&item.id)?;
        if let Some(published) = before.as_ref().filter(|p| published(p.state)) {
            return Ok(published.clone());
        }
        let Some(delivery) = self.publishable_delivery(item)? else {
            return Err(Refusal::PublicationNotAllowed.into());
        };
        let uncertain = before.as_ref().filter(|p| p.state == PublicationState::Uncertain);
        let mut row = first_row(&delivery, before.as_ref());
        let mut looked = false;
        match self.steps(&delivery, &mut row, uncertain.is_some() && !confirm_create, &mut looked) {
            Ok(Ended::Recorded) => Ok(row),
            Ok(Ended::AskFirst) => {
                let asked = uncertain.cloned().ok_or_else(|| CoreError::Internal("no uncertain attempt".into()))?;
                Ok(DeliveryPublication { confirm_create: true, ..asked })
            }
            Err(Stop::Store(error)) => Err(error),
            Err(Stop::Rule(rule)) => {
                tracing::warn!(task = %row.work_item_id, code = rule.code(), reason = %rule, "the draft pull request was not opened");
                // Until the forge was asked again, an uncertain attempt stays uncertain: the PM must still check.
                if uncertain.is_none() || looked {
                    row.state = PublicationState::Failed;
                    row.url = match &rule {
                        Refusal::PublicationClosed { url } => Some(url.clone()),
                        _ => None,
                    };
                    row.error = Some(problem(&rule));
                    self.record(&mut row)?;
                }
                Err(rule.into())
            }
        }
    }

    /// Steps (2) to (8) of compounding.md §2.5. `ask_first`: the last attempt was uncertain and the PM did not
    /// confirm; `looked` turns true once the forge was asked.
    fn steps(
        &self,
        delivery: &Publishable,
        row: &mut DeliveryPublication,
        ask_first: bool,
        looked: &mut bool,
    ) -> std::result::Result<Ended, Stop> {
        let repository = Path::new(&delivery.settings.repository);
        let publication = &delivery.publication;
        let branch = delivery.copy.branch.as_str();
        // (2) The commit the last passed check saw, where the branch still is.
        let visits = self.store.run_visits(&delivery.run.id)?;
        let head = self.reviewed_head(delivery, &visits)?.ok_or(Refusal::PublicationUnreviewed)?;
        row.head_sha = Some(head.clone());
        self.branch_at(repository, branch, &head)?;
        // (3) The remote still pushes where Delivery setup recorded, and nothing rewrites that address.
        let extras = self.checked_remote(repository, publication)?;
        // (4) Look first.
        let cli = cli(publication.forge);
        let tool = self.forge_tool(cli).ok_or_else(|| Refusal::DeliveryForgeMissing { cli: cli.into() })?;
        let scratch = Scratch::new(&self.inner.cfg.paths.data_dir).map_err(failed)?;
        let forge = ForgeTool {
            engine: self,
            forge: publication.forge,
            tool,
            scratch,
            repository: &publication.repository,
            branch,
            target: &publication.target,
        };
        let first = forge.look()?;
        *looked = true;
        match first {
            Look::Open { url, head: open } => {
                row.state = PublicationState::Found;
                row.url = Some(url);
                row.error = None;
                // Sonata pushes nothing to a pull request it found: one without the reviewed commit is said to lack
                // the reviewed changes. A head the forge doesn't name is not called behind.
                row.behind = open.is_some_and(|open| self.lacks(repository, &head, &open));
                self.record(row)?;
                return Ok(Ended::Recorded);
            }
            Look::Closed(url) => return Err(Refusal::PublicationClosed { url }.into()),
            Look::Many => return Err(Refusal::PublicationAmbiguous.into()),
            Look::Nothing if ask_first => return Ok(Ended::AskFirst),
            Look::Nothing => {}
        }
        // (5) Push the reviewed commit to the address.
        let title = flat(&delivery.item.title).trim().to_string();
        let body = self.body(&delivery.item, &delivery.run, &visits, &head)?;
        row.title = Some(title.clone());
        row.body_sha256 = Some(format!("{:x}", Sha256::digest(body.as_bytes())));
        row.state = PublicationState::Pushing;
        (row.url, row.error) = (None, None);
        self.record(row)?;
        self.push(repository, publication, &extras, &head, branch)?;
        // (6) The forge has it.
        self.pushed(repository, publication, &extras, &head, branch)?;
        // (7) Open the draft.
        row.state = PublicationState::Creating;
        self.record(row)?;
        let created = forge.create(&title, &body);
        // (8) Look again.
        match (forge.look(), created) {
            (Ok(Look::Open { url, .. }), _) => {
                row.state = PublicationState::Created;
                (row.url, row.error) = (Some(url), None);
            }
            (again, created) => {
                let reason = created.err().or_else(|| again.err());
                let said = reason.as_ref().map_or_else(|| "the forge doesn't list it".to_string(), ToString::to_string);
                tracing::warn!(task = %row.work_item_id, reason = %said, "Sonata can't tell whether the draft pull request was opened");
                row.state = PublicationState::Uncertain;
                row.url = None;
                row.error = reason.map(|rule| problem(&rule));
            }
        }
        self.record(row)?;
        Ok(Ended::Recorded)
    }

    fn attempt(&self, task: &str) -> Result<Attempt<'_>> {
        let publishing = &self.inner.publishing;
        if !publishing.lock().unwrap().insert(task.to_string()) {
            return Err(Refusal::PublicationUnderway.into());
        }
        Ok(Attempt { publishing, task: task.to_string() })
    }

    /// (1) The task, with Delivery setup as saved now, when Sonata may publish it (`publishable`).
    fn publishable_delivery(&self, item: WorkItem) -> Result<Option<Publishable>> {
        let Some(settings) = self.store.delivery_settings()? else { return Ok(None) };
        let run = item.workflow_run_id.as_deref().map(|id| self.store.get_run(id)).transpose()?.flatten();
        let copy = self.store.delivery_copy(&item.id)?;
        if !publishable(&settings, &item, run.as_ref(), copy.as_ref()) {
            return Ok(None);
        }
        let (Some(publication), Some(run), Some(copy)) = (settings.publication.clone(), run, copy) else {
            return Ok(None);
        };
        Ok(Some(Publishable { item, settings, publication, copy, run }))
    }

    fn record(&self, row: &mut DeliveryPublication) -> Result<()> {
        row.updated_at = now();
        self.store.save_delivery_publication(row)?;
        self.emit_work_items();
        Ok(())
    }

    /// The commit the run's last passed verdict was handed in on, as Sonata stamped it on the bot's own receipt: in
    /// the delivery's copy, on its branch, with nothing uncommitted. None when there is no such commit.
    fn reviewed_head(&self, delivery: &Publishable, visits: &[Visit]) -> Result<Option<String>> {
        let last = visits.iter().rev().find(|v| v.verdict == Some(Verdict::Passed) && v.result_message.is_some());
        let Some(visit) = last else { return Ok(None) };
        let stamp = self.own_receipt(visit)?.and_then(|receipt| receipt.stamp);
        let candidate = stamp.filter(|stamp| stamp.run_id == delivery.run.id).and_then(|stamp| stamp.candidate);
        Ok(candidate
            .filter(|c| !c.dirty && c.branch == delivery.copy.branch && c.repository == delivery.copy.repository)
            .map(|c| c.head_sha)
            .filter(|head| commit_id(head)))
    }

    /// The receipt the step's own bot handed in with its result.
    fn own_receipt(&self, visit: &Visit) -> Result<Option<RecordedReceipt>> {
        let Some(id) = visit.result_message.as_deref() else { return Ok(None) };
        let receipts = self.store.get_message(id)?.map(|message| message.receipts).unwrap_or_default();
        Ok(receipts.into_iter().rev().find(|receipt| visit.session_id.as_ref() == Some(&receipt.session_id)))
    }

    /// The delivery's branch in the repository is still at `head`.
    fn branch_at(&self, repository: &Path, branch: &str, head: &str) -> std::result::Result<(), Stop> {
        let reference = format!("refs/heads/{branch}^{{commit}}");
        match self.git(repository, &["rev-parse", "--verify", "--quiet", &reference]) {
            Ok(at) if at.trim() == head => Ok(()),
            Ok(_) | Err(GitError::Failed { code: Some(1), .. }) => Err(Refusal::PublicationBranchMoved.into()),
            Err(error) => Err(git_failed(&error)),
        }
    }

    /// Whether an open pull request whose head is `open` lacks the reviewed commit `head`. When the repository has
    /// `open`, it lacks it unless `head` is one of its ancestors; when it hasn't, or Git can't tell, unless it is `head`.
    /// Git runs with hooks off, as always.
    fn lacks(&self, repository: &Path, head: &str, open: &str) -> bool {
        if open == head {
            return false;
        }
        let known = format!("{open}^{{commit}}");
        match self.git(repository, &["rev-parse", "--verify", "--quiet", &known]) {
            Ok(_) => {}
            Err(GitError::Failed { code: Some(1), .. }) => return true,
            Err(error) => {
                tracing::warn!(reason = %redact(&error.to_string()), "Sonata can't tell whether the open pull request has the reviewed commit");
                return true;
            }
        }
        match self.git(repository, &["merge-base", "--is-ancestor", head, open]) {
            Ok(_) => false,
            Err(GitError::Failed { code: Some(1), .. }) => true,
            Err(error) => {
                tracing::warn!(reason = %redact(&error.to_string()), "Sonata can't tell whether the open pull request has the reviewed commit");
                true
            }
        }
    }

    /// (3) The remote pushes to exactly the address Delivery setup recorded, which names the recorded repository, it
    /// goes through no remote helper, and no `insteadOf` or `pushInsteadOf` rule rewrites the address again. Gives the
    /// remote's settings a Git command given the address would drop.
    fn checked_remote(&self, repository: &Path, publication: &Publication) -> std::result::Result<RemoteExtras, Stop> {
        let remote = publication.remote.as_str();
        let url = publication.remote_url.as_str();
        let changed = || Stop::Rule(Refusal::PublicationRemoteChanged { remote: remote.to_string() });
        let pushes = self.git(repository, &["remote", "get-url", "--push", "--all", remote]).map_err(|_| changed())?;
        let named = remote_identity(url).is_some_and(|identity| identity == publication.repository);
        if pushes.lines().collect::<Vec<_>>() != [url] || !named {
            return Err(changed());
        }
        // A `vcs` set to nothing names no helper, so there is none the push to the address would skip.
        let helper = self.config_value(repository, &format!("remote.{remote}.vcs"))?;
        if let Some(helper) = helper.filter(|helper| !helper.is_empty()) {
            let error =
                format!("remote {remote} goes through the remote helper “{helper}”, which Sonata doesn't push through");
            return Err(failed(error));
        }
        let read = self.git(repository, &["ls-remote", "--get-url", "--", url]).map_err(|e| git_failed(&e))?;
        if read.trim_end_matches('\n') != url || self.push_rewritten(repository, url)? {
            return Err(changed());
        }
        self.remote_extras(repository, remote)
    }

    /// The remote's settings that Git drops when it is given the remote's address. A proxy set to nothing is kept, as
    /// it turns the proxy off; a `receivepack` or `uploadpack` set to nothing, with which Git would run no program at
    /// all, counts as unset, so Git runs its own.
    fn remote_extras(&self, repository: &Path, remote: &str) -> std::result::Result<RemoteExtras, Stop> {
        let value = |key: &str| self.config_value(repository, &format!("remote.{remote}.{key}"));
        let program = |key: &str| value(key).map(|program| program.filter(|program| !program.is_empty()));
        Ok(RemoteExtras {
            proxy: value("proxy")?,
            proxy_auth_method: value("proxyAuthMethod")?,
            receive_pack: program("receivepack")?,
            upload_pack: program("uploadpack")?,
        })
    }

    /// The last value of the repository's setting `key`, if it is set: empty when it is set to nothing.
    fn config_value(&self, repository: &Path, key: &str) -> std::result::Result<Option<String>, Stop> {
        match self.git(repository, &["config", "--get", key]) {
            Ok(value) => Ok(Some(value.trim_end_matches('\n').to_string())),
            Err(GitError::Failed { code: Some(1), .. }) => Ok(None),
            Err(error) => Err(git_failed(&error)),
        }
    }

    /// A `pushInsteadOf` rule would send a push to `url` elsewhere.
    fn push_rewritten(&self, repository: &Path, url: &str) -> std::result::Result<bool, Stop> {
        let rules = match self.git(repository, &["config", "-z", "--get-regexp", r"^url\..*\.pushinsteadof$"]) {
            Ok(rules) => rules,
            Err(GitError::Failed { code: Some(1), .. }) => return Ok(false),
            Err(error) => return Err(git_failed(&error)),
        };
        let prefixes = rules.split('\0').filter_map(|entry| entry.split_once('\n')).map(|(_, prefix)| prefix);
        Ok(prefixes.filter(|prefix| !prefix.is_empty()).any(|prefix| url.starts_with(prefix)))
    }

    /// (5) `head` to the forge's `branch` at the recorded address: no force, no tags, no submodules, no other remote,
    /// and no remote-tracking ref written. The repository's `pre-push` hook runs.
    fn push(
        &self,
        repository: &Path,
        publication: &Publication,
        extras: &RemoteExtras,
        head: &str,
        branch: &str,
    ) -> std::result::Result<(), Stop> {
        let receive_pack = extras.receive_pack.as_ref().map(|program| format!("--receive-pack={program}"));
        let refspec = format!("{head}:refs/heads/{branch}");
        let mut args = vec!["--porcelain", "--no-follow-tags", "--no-recurse-submodules"];
        args.extend(receive_pack.as_deref());
        args.extend(["--", publication.remote_url.as_str(), refspec.as_str()]);
        let command = git::push(self.command_path().as_deref(), repository, &extras.config(), &args);
        git::run_push(command, git::PUSH_TIMEOUT).map(drop).map_err(|error| git_failed(&error))
    }

    /// (6) The forge's `branch`, read at the address as a fetch reads it, is at `head`: a rule that sent the push
    /// elsewhere fails here. It is read through the remote's own proxy, as the push went, and its own `upload-pack`.
    fn pushed(
        &self,
        repository: &Path,
        publication: &Publication,
        extras: &RemoteExtras,
        head: &str,
        branch: &str,
    ) -> std::result::Result<(), Stop> {
        let reference = format!("refs/heads/{branch}");
        let upload_pack = extras.upload_pack.as_ref().map(|program| format!("--upload-pack={program}"));
        let mut args = vec!["ls-remote", "--heads"];
        args.extend(upload_pack.as_deref());
        args.extend(["--", publication.remote_url.as_str(), reference.as_str()]);
        let command = git::configured(self.command_path().as_deref(), repository, &extras.config(), &args);
        let listed = git::run(command, git::NETWORK_TIMEOUT).map_err(|e| git_failed(&e))?;
        if listed.lines().any(|line| line.split_once('\t') == Some((head, reference.as_str()))) {
            return Ok(());
        }
        Err(failed(format!("after the push, the remote's branch {branch} is not at {head}")))
    }

    /// The pull request's body: the engine's facts and the PM's request, never a bot's result text.
    fn body(&self, item: &WorkItem, run: &WorkflowRun, visits: &[Visit], head: &str) -> Result<String> {
        let mut sections = vec!["Opened by Sonata as a draft.".to_string()];
        let request = item.instructions.trim();
        if !request.is_empty() {
            sections.push(format!("Request:\n\n{}", prompts::quote(request)));
        }
        let mut checks = Vec::new();
        for step in run.def.steps.iter().filter(|step| gates::reports_verdict(step)) {
            let latest = visits.iter().rev().find(|v| v.step_id == step.id && v.result_message.is_some());
            let Some((visit, verdict)) = latest.and_then(|v| v.verdict.map(|verdict| (v, verdict))) else { continue };
            let round = self.own_receipt(visit)?.and_then(|r| r.stamp).and_then(|stamp| stamp.review_round);
            let round = round.map(|round| format!(", round {round}")).unwrap_or_default();
            checks.push(format!("- {}: {}{round}", flat(&step.name).trim(), verdict_words(verdict)));
        }
        if !checks.is_empty() {
            sections.push(format!("Checks:\n{}", checks.join("\n")));
        }
        if let Some(verified) = self.verified_of(run, visits)? {
            sections.push(format!("Verified: {}/{} requirements", verified.passed, verified.total));
        }
        for failing in self.failed_before_of(&run.def, visits)? {
            // A check's name is the bot's: as code, so that it can't mention anyone or format the body.
            let names: Vec<String> =
                failing.checks.iter().map(|name| format!("`{}`", name.replace('`', "'"))).collect();
            sections.push(format!("{} passed. Already failing before this change: {}", failing.step, names.join(", ")));
        }
        sections.push(format!("Reviewed commit: {head}"));
        Ok(format!("{}\n", sections.join("\n\n")))
    }

    /// Where the forge's `cli` is: as the resolver finds it, else on the engine's command PATH.
    fn forge_tool(&self, cli: &str) -> Option<PathBuf> {
        if let Some(resolver) = self.inner.forge_resolver.read().unwrap().clone() {
            return resolver(cli);
        }
        let path = self.command_path().or_else(|| std::env::var_os("PATH"))?;
        std::env::split_paths(&path)
            .filter(|folder| folder.is_absolute())
            .map(|folder| folder.join(cli))
            .find(|tool| executable(tool))
    }

    /// The forge's `tool` with `args`, in `dir`, on the engine's command PATH, asking nothing and checking for no
    /// update.
    fn forge_command(&self, forge: Forge, tool: &Path, dir: &Path, args: &[String]) -> Command {
        let mut command = Command::new(tool);
        command.args(args).current_dir(dir).env("PWD", dir).env("NO_COLOR", "1").env("GIT_TERMINAL_PROMPT", "0");
        for variable in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR"] {
            command.env_remove(variable);
        }
        let quiet: &[(&str, &str)] = match forge {
            Forge::Github => &[
                ("GH_PROMPT_DISABLED", "1"),
                ("GH_NO_UPDATE_NOTIFIER", "1"),
                ("GH_NO_EXTENSION_UPDATE_NOTIFIER", "1"),
                ("GH_SPINNER_DISABLED", "1"),
            ],
            Forge::Gitlab => &[("NO_PROMPT", "1"), ("GLAB_NO_PROMPT", "1"), ("GLAB_CHECK_UPDATE", "false")],
        };
        command.envs(quiet.iter().copied());
        if let Some(path) = self.command_path() {
            command.env("PATH", path);
        }
        command
    }
}

impl ForgeTool<'_> {
    fn cli(&self) -> &'static str {
        cli(self.forge)
    }

    /// The pull requests from the forge's own repository for the branch into the target, in any state.
    fn look(&self) -> std::result::Result<Look, Refusal> {
        let (branch, target) = (self.branch, self.target);
        let args: Vec<String> = match self.forge {
            Forge::Github => vec![
                "pr".into(),
                "list".into(),
                format!("--repo={}", self.repository),
                "--state=all".into(),
                format!("--head={branch}"),
                format!("--base={target}"),
                "--json=url,state,headRefName,baseRefName,isCrossRepository,headRefOid".into(),
            ],
            Forge::Gitlab => vec![
                "mr".into(),
                "list".into(),
                format!("--repo=https://{}", self.repository),
                "--all".into(),
                format!("--source-branch={branch}"),
                format!("--target-branch={target}"),
                "--output=json".into(),
            ],
        };
        let listed = self.run(&args, LOOK_TIMEOUT)?;
        let unreadable =
            || Refusal::PublicationFailed { error: format!("{} printed a list Sonata can't read", self.cli()) };
        let requests: Vec<Value> = serde_json::from_str(listed.trim()).map_err(|_| unreadable())?;
        let text = |request: &Value, key: &str| request.get(key).and_then(Value::as_str).map(str::to_string);
        let mut found = Vec::new();
        for request in &requests {
            let (ours, open, url, head) = match self.forge {
                Forge::Github => (
                    text(request, "headRefName").as_deref() == Some(branch)
                        && text(request, "baseRefName").as_deref() == Some(target)
                        && request.get("isCrossRepository") == Some(&Value::Bool(false)),
                    text(request, "state").as_deref() == Some("OPEN"),
                    text(request, "url"),
                    text(request, "headRefOid"),
                ),
                Forge::Gitlab => (
                    text(request, "source_branch").as_deref() == Some(branch)
                        && text(request, "target_branch").as_deref() == Some(target)
                        && request.get("source_project_id").is_some_and(|id| !id.is_null())
                        && request.get("source_project_id") == request.get("target_project_id"),
                    text(request, "state").as_deref() == Some("opened"),
                    text(request, "web_url"),
                    text(request, "sha"),
                ),
            };
            if ours {
                found.push((open, redact(&url.ok_or_else(unreadable)?), head.filter(|head| commit_id(head))));
            }
        }
        Ok(match found.len() {
            0 => Look::Nothing,
            1 => match found.pop() {
                Some((true, url, head)) => Look::Open { url, head },
                Some((false, url, _)) => Look::Closed(url),
                None => Look::Nothing,
            },
            _ => Look::Many,
        })
    }

    /// Opens the draft, its body in a file beside the empty folder the tool runs in. Gives why when it fails.
    fn create(&self, title: &str, body: &str) -> std::result::Result<(), Refusal> {
        let file = self.scratch.dir.join("body.md");
        std::fs::write(&file, body).map_err(|error| Refusal::PublicationFailed {
            error: format!("could not write the pull request's body: {error}"),
        })?;
        let file = file.display();
        let args: Vec<String> = match self.forge {
            Forge::Github => vec![
                "pr".into(),
                "create".into(),
                format!("--repo={}", self.repository),
                format!("--head={}", self.branch),
                format!("--base={}", self.target),
                "--draft".into(),
                format!("--title={title}"),
                format!("--body-file={file}"),
            ],
            Forge::Gitlab => vec![
                "mr".into(),
                "create".into(),
                format!("--repo=https://{}", self.repository),
                format!("--source-branch={}", self.branch),
                format!("--target-branch={}", self.target),
                "--draft".into(),
                format!("--title={title}"),
                format!("--description-file={file}"),
                "--yes".into(),
            ],
        };
        self.run(&args, CREATE_TIMEOUT).map(drop)
    }

    /// Runs the tool in its empty folder. Gives what it printed, or why it failed: its own words, quoted as its own,
    /// else Sonata's. Without credentials.
    fn run(&self, args: &[String], timeout: Duration) -> std::result::Result<String, Refusal> {
        let command = self.engine.forge_command(self.forge, &self.tool, &self.scratch.run(), args);
        match git::bounded(command, timeout, true) {
            Ok(ran) if ran.status.success() => Ok(ran.stdout),
            Ok(ran) => {
                let words = [ran.stderr.trim(), ran.stdout.trim()].into_iter().find(|words| !words.is_empty());
                let what = format!("{} {}", self.cli(), args[..2].join(" "));
                Err(match words {
                    Some(words) => program_said(self.cli(), words, &format!("{what}: {words}")),
                    None => Refusal::PublicationFailed {
                        error: format!("{what} failed with exit code {}", ran.status.code().unwrap_or(-1)),
                    },
                })
            }
            Err(stopped) => {
                Err(Refusal::PublicationFailed { error: stopped_words(self.cli(), args, stopped, timeout) })
            }
        }
    }
}

/// Delivery setup allows draft pull requests, and the task is a delivery that succeeded on a branch of its own in the
/// repository Delivery setup names: a root task, not archived, finished as succeeded by its workflow run, whose copy
/// of the code, ready or removed since, has a `sonata/` branch. The Overview offers to publish it.
pub(super) fn publishable(
    settings: &DeliverySettings,
    task: &WorkItem,
    run: Option<&WorkflowRun>,
    copy: Option<&DeliveryWorkspace>,
) -> bool {
    let own_branch = copy.is_some_and(|copy| {
        matches!(copy.status, WorkspaceStatus::Ready | WorkspaceStatus::Removed)
            && copy.branch.starts_with(BRANCHES)
            && copy.repository == settings.repository
    });
    settings.publication.is_some()
        && task.parent_id.is_none()
        && task.archived_at.is_none()
        && task.state == "finished"
        && task.outcome.as_deref() == Some("succeeded")
        && run.is_some_and(|run| run.status == RunStatus::Finished && task.workflow_run_id.as_deref() == Some(&run.id))
        && own_branch
}

/// The pull request is open: Sonata opened it, or found it open.
fn published(state: PublicationState) -> bool {
    matches!(state, PublicationState::Created | PublicationState::Found)
}

/// The row an attempt starts from: the last attempt's start is kept.
fn first_row(delivery: &Publishable, before: Option<&DeliveryPublication>) -> DeliveryPublication {
    let at = now();
    let publication = &delivery.publication;
    DeliveryPublication {
        work_item_id: delivery.item.id.clone(),
        project_id: delivery.item.project_id.clone(),
        forge: publication.forge,
        repository: publication.repository.clone(),
        remote: publication.remote.clone(),
        remote_url: publication.remote_url.clone(),
        branch: delivery.copy.branch.clone(),
        target: publication.target.clone(),
        head_sha: None,
        title: None,
        body_sha256: None,
        state: PublicationState::Failed,
        url: None,
        error: None,
        behind: false,
        created_at: before.map_or_else(|| at.clone(), |before| before.created_at.clone()),
        updated_at: at,
        confirm_create: false,
    }
}

fn cli(forge: Forge) -> &'static str {
    match forge {
        Forge::Github => "gh",
        Forge::Gitlab => "glab",
    }
}

fn verdict_words(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Passed => "passed",
        Verdict::ChangesNeeded => "changes needed",
        Verdict::Blocked => "blocked",
        Verdict::Failed => "failed",
    }
}

/// A full commit id, SHA-1 or SHA-256.
fn commit_id(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata().is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

/// A stop on Git's or a tool's `words`, without credentials.
fn failed(words: String) -> Stop {
    Stop::Rule(Refusal::PublicationFailed { error: clip(&redact(&words)) })
}

/// A stop on Git's failure: its own words, quoted as Git's; else what became of it, in Sonata's.
fn git_failed(error: &GitError) -> Stop {
    match error {
        GitError::Failed { message, .. } if !message.trim().is_empty() => {
            Stop::Rule(program_said("Git", message.trim(), message.trim()))
        }
        other => failed(other.to_string()),
    }
}

/// `program` failed saying `words`: quoted, on one line and cut to `QUOTED_MAX` characters, as the program's own, and
/// `record` kept as it is, both without credentials.
fn program_said(program: &str, words: &str, record: &str) -> Refusal {
    let line = flat(&redact(words)).split_whitespace().collect::<Vec<_>>().join(" ");
    let cut = match line.char_indices().nth(QUOTED_MAX - 1) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line,
    };
    Refusal::PublicationProgramFailed {
        program: program.into(),
        said: inline_quoted(&cut),
        error: clip(&redact(record)),
    }
}

fn stopped_words(cli: &str, args: &[String], stopped: Stopped, timeout: Duration) -> String {
    let what = format!("{cli} {}", args.iter().take(2).cloned().collect::<Vec<_>>().join(" "));
    match stopped {
        Stopped::Missing => format!("{cli} is not installed"),
        Stopped::TimedOut => format!("{what} took longer than {} s and was stopped", timeout.as_secs()),
        Stopped::Io(error) => clip(&redact(&format!("could not run {what}: {error}"))),
    }
}

/// `text`, cut to `SAID_MAX` characters.
fn clip(text: &str) -> String {
    match text.char_indices().nth(SAID_MAX) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_string(),
    }
}

/// `text` without the user and password an address in it may carry: `https://user:token@host/path` reads
/// `https://host/path`. An address's authority ends at the first `/`, `?`, `#`, space or quote after `://`.
pub(super) fn redact(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        let (before, after) = rest.split_at(at + 3);
        kept.push_str(before);
        let end = after
            .find(|c: char| matches!(c, '/' | '?' | '#' | '\'' | '"' | '`' | '<' | '>') || c.is_whitespace())
            .unwrap_or(after.len());
        let authority = &after[..end];
        kept.push_str(authority.rfind('@').map_or(authority, |user| &authority[user + 1..]));
        rest = &after[end..];
    }
    kept.push_str(rest);
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    // The fake credentials are put in with `format!`, so that the repository's secret scan doesn't take them for real
    // ones.

    #[test]
    fn an_address_loses_its_user_and_password() {
        let said = format!("fatal: could not read from 'https://{}@github.com/acme/app.git/'", "ci-bot:ghp_Secret123");
        assert_eq!(redact(&said), "fatal: could not read from 'https://github.com/acme/app.git/'");
        assert_eq!(redact(&format!("http://{}@proxy.test:3128 refused", "token")), "http://proxy.test:3128 refused");
        assert_eq!(redact(&format!("ssh://{}@forge.test/acme/app.git", "git")), "ssh://forge.test/acme/app.git");
        let twice = format!("https://{}@host.test/x", "user:p@ss");
        assert_eq!(redact(&twice), "https://host.test/x", "the last @ ends the user part");
    }

    #[test]
    fn text_without_a_credential_stays_as_it_is() {
        for text in [
            "To ssh://forge.test/acme/app.git\n ! [rejected] main -> main (non-fast-forward)",
            "email someone@example.com about https://forge.test/a@b",
            "no address at all",
            "",
            "ends with a scheme://",
        ] {
            assert_eq!(redact(text), text);
        }
    }

    #[test]
    fn every_address_in_a_text_is_redacted() {
        let said = format!("https://{}@one.test and http://{}@two.test/x?y=1", "a:1", "b:2");
        assert_eq!(redact(&said), "https://one.test and http://two.test/x?y=1");
    }

    #[test]
    fn a_long_text_is_cut() {
        let long = "é".repeat(SAID_MAX + 5);
        let cut = clip(&long);
        assert_eq!(cut.chars().count(), SAID_MAX + 1);
        assert!(cut.ends_with('…'));
        assert_eq!(clip("short"), "short");
    }

    #[test]
    fn the_remotes_proxy_is_given_back_as_a_setting_and_an_empty_one_stays_empty() {
        assert_eq!(RemoteExtras::default().config(), [], "no proxy of the remote's own, no setting");
        let none = RemoteExtras { proxy: Some(String::new()), ..RemoteExtras::default() };
        assert_eq!(none.config(), [("http.proxy", "")], "set to nothing: no proxy at all");
        let proxy = format!("http://{}@proxy.test:3128", "proxy-user:pw-proxy-0c9e");
        let own = RemoteExtras {
            proxy: Some(proxy.clone()),
            proxy_auth_method: Some("basic".into()),
            receive_pack: Some("/opt/git/bin/git-receive-pack".into()),
            upload_pack: Some("/opt/git/bin/git-upload-pack".into()),
        };
        assert_eq!(own.config(), [("http.proxy", proxy.as_str()), ("http.proxyAuthMethod", "basic")]);
    }

    #[test]
    fn a_commit_id_is_full_lowercase_hex() {
        assert!(commit_id(&"a".repeat(40)) && commit_id(&"0".repeat(64)));
        assert!(!commit_id("abc123") && !commit_id(&"A".repeat(40)) && !commit_id(&"g".repeat(40)));
    }
}
