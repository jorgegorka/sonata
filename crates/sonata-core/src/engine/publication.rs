//! Publication: a finished delivery's branch pushed to the remote's checked address and opened as a draft pull
//! request, from the PM's button (compounding.md §2.5), and the project's branch opened as one draft pull request and
//! brought up to date as more deliveries finish on it, each time from the PM's button
//! (`docs/development/project-branch.md` §4). Git runs through `git.rs`, the push alone with the repository's hooks
//! on, never with force; the forge only through its own tool, `gh` or `glab`, from an empty folder of Sonata's.
//! Sonata stores and passes no credentials: Git uses the user's credential helper or SSH agent, the tools their own
//! sign-in. What Git and the tools say reaches the answer, the record and the log only without the credentials an
//! address in it may carry (`redact`).
use std::collections::HashMap;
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

#[derive(Default)]
struct ReviewFacts {
    checks: Vec<String>,
    focus: BTreeSet<String>,
    needs: BTreeSet<String>,
    rows: Vec<String>,
    evidence: Vec<String>,
}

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
/// The most characters of a branch's pull request description; GitHub takes 65,536.
const BODY_MAX: usize = 60_000;
/// The most characters of a delivery's request the branch's description quotes.
const REQUEST_MAX: usize = 2_000;
/// How a branch's description begins.
const BRANCH_INTRO: &str = "Opened by Sonata as a draft. Sonata updates this description until you edit it.";
/// The outcome of a root task that succeeded.
const SUCCEEDED: &str = "succeeded";

/// A delivery Sonata may publish, with what it needs for it.
struct Publishable {
    item: WorkItem,
    settings: DeliverySettings,
    publication: Publication,
    copy: DeliveryWorkspace,
    run: WorkflowRun,
}

/// The project's branch Sonata may publish, with Delivery setup as saved now.
struct BranchTarget {
    branch: ProjectBranch,
    settings: DeliverySettings,
    publication: Publication,
}

/// The commit Sonata pushes for a project's branch: the reviewed head of the newest delivery on it that succeeded and
/// has one (§4.2), with that delivery's turn.
struct BranchPin {
    head: String,
    turn: DeliveryTurn,
}

/// What the deliveries on a project's branch give to publish.
enum PinOf {
    /// No delivery on the branch succeeded.
    NoDelivery,
    /// Deliveries succeeded, and no passed check of theirs saw a clean commit.
    Unreviewed,
    Pin(Box<BranchPin>),
}

/// One delivery of a branch's description: its heading, its request, quoted, which goes first when the description
/// is too long, and its other blocks.
struct Section {
    heading: String,
    request: Option<String>,
    rest: Vec<String>,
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
    /// The last attempt was uncertain, or knew a pull request, and the forge lists no pull request for the branch:
    /// the PM confirms first.
    AskFirst,
    /// It recorded the row, and refuses with why: the branch's pull request was merged or closed, or its description
    /// could not be rewritten after the push.
    Refused(Refusal),
}

/// What the forge lists for the branch into its target, from the forge's own repository only.
enum Look {
    Nothing,
    /// The open pull request's address, its head commit when the forge names one, and its number when the forge's
    /// tool was asked for it.
    Open {
        body_hash: Option<String>,
        url: String,
        head: Option<String>,
        number: Option<String>,
    },
    /// Closed or merged, and none open.
    Closed {
        url: String,
        merged: bool,
        number: Option<String>,
    },
    Many,
}

/// A pull request as the forge's tool lists it.
struct Listed {
    body_hash: Option<String>,
    open: bool,
    merged: bool,
    url: String,
    head: Option<String>,
    number: Option<String>,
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

/// A publication under way for a delivery, by its task's id, or for a project's branch, as `branch:<id>`; dropping it
/// ends it.
struct Attempt<'a> {
    publishing: &'a std::sync::Mutex<HashSet<String>>,
    key: String,
}

impl Drop for Attempt<'_> {
    fn drop(&mut self) {
        self.publishing.lock().unwrap().remove(&self.key);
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
    /// For a project's branch: the list names each pull request's number, and only open ones count as many.
    per_branch: bool,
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

    /// Opens the draft pull request of the project's branch `branch_id`, or brings it up to date, one attempt per
    /// branch at a time (`docs/development/project-branch.md` §4.3), off the async workers. Only ever from the PM's
    /// button. Sonata pushes the newest reviewed commit on the branch (§4.2), never with force, and rewrites the
    /// description only of a pull request it opened itself. A pull request the forge lists as merged or closed gets
    /// nothing: the attempt records it and refuses, pointing to Start a new branch. After an `uncertain` attempt, or
    /// once it knew a pull request the forge no longer lists, Sonata opens one only with `confirm_create`: without
    /// it, the answer is the record as it was, with `confirm_create` set. What Sonata knew of a pull request holds
    /// only in the forge repository it learned it in: once Delivery setup names another, the attempt starts there as
    /// if Sonata knew none.
    pub async fn publish_branch(&self, branch_id: &str, confirm_create: bool) -> Result<BranchPublication> {
        let engine = self.clone();
        let branch = branch_id.to_string();
        tokio::task::spawn_blocking(move || engine.publish_branch_now(&branch, confirm_create))
            .await
            .map_err(|error| CoreError::Internal(format!("publishing stopped: {error}")))?
    }

    /// Whether the project's branch `branch_id` may offer to open or update its draft pull request, and what Sonata's
    /// last attempt did, with the deliveries it lacks counted: what the Overview's branch panel shows. Runs no Git.
    pub fn branch_publication_view(&self, branch_id: &str) -> Result<BranchPublicationView> {
        let Some(branch) = self.store.project_branch(branch_id)? else {
            return Ok(BranchPublicationView { publishable: false, publication: None });
        };
        let engine = self.for_project(&branch.project_id)?;
        let settings = engine.store.delivery_settings()?;
        let allowed = settings.as_ref().is_some_and(|settings| branch_allowed(settings, &branch));
        let turns = engine.branch_turns(&branch.id)?;
        let pin = engine.branch_pin(&branch, &turns, &engine.items()?)?;
        let mut publication = engine.store.branch_publication(&branch.id)?;
        if let (Some(publication), PinOf::Pin(pin)) = (publication.as_mut(), &pin) {
            publication.unpublished = unpublished(&turns, &pin.turn, publication.head_turn.as_deref());
        }
        Ok(BranchPublicationView { publishable: allowed && matches!(pin, PinOf::Pin(_)), publication })
    }

    /// At startup: an attempt an earlier run left `pushing` opened nothing, so it failed; one left `creating` may have
    /// opened the pull request, so it is uncertain; a branch's left `editing` had pushed, and failed to rewrite the
    /// description. The folders the forge's tools ran in go.
    pub(super) fn recover_publications(&self) -> Result<()> {
        let _ = std::fs::remove_dir_all(self.inner.cfg.paths.data_dir.join(SCRATCH));
        let pushing = "Sonata stopped while it pushed the branch.";
        let stopped = Refusal::PublicationFailed { error: pushing.into() };
        let started = self.started_at()?;
        let changed = self.store.recover_delivery_publications(&started, &problem(&stopped))?;
        let updating = Refusal::PublicationUpdateFailed { error: pushing.into() };
        let editing = Refusal::PublicationUpdateFailed {
            error: "Sonata stopped while it rewrote the pull request's description.".into(),
        };
        let branches = self.store.recover_branch_publications(
            &started,
            &problem(&stopped),
            &problem(&updating),
            &problem(&editing),
        )?;
        if changed + branches > 0 {
            tracing::info!(changed, branches, "recorded the publications an earlier run left under way");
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
        let _attempt = self.attempt(&item.id, Refusal::PublicationUnderway)?;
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
            Ok(Ended::Refused(rule)) => Err(rule.into()),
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
        let (copy, run) = (&delivery.copy, &delivery.run.id);
        let head = self.reviewed_head(run, &visits, &copy.branch, &copy.repository)?;
        let head = head.ok_or(Refusal::PublicationUnreviewed)?;
        row.head_sha = Some(head.clone());
        self.branch_at(repository, branch, &head)?;
        // (3) The remote still pushes where Delivery setup recorded, and nothing rewrites that address.
        let extras = self.checked_remote(repository, publication)?;
        // (4) Look first.
        let forge = self.forge_for(publication, branch, false)?;
        let first = forge.look()?;
        *looked = true;
        match first {
            Look::Open { url, head: open, .. } => {
                row.state = PublicationState::Found;
                row.url = Some(url);
                row.error = None;
                // Sonata pushes nothing to a pull request it found: one without the reviewed commit is said to lack
                // the reviewed changes. A head the forge doesn't name is not called behind.
                row.behind = open.is_some_and(|open| self.lacks(repository, &head, &open));
                self.record(row)?;
                return Ok(Ended::Recorded);
            }
            Look::Closed { url, .. } => return Err(Refusal::PublicationClosed { url }.into()),
            Look::Many => return Err(Refusal::PublicationAmbiguous.into()),
            Look::Nothing if ask_first => return Ok(Ended::AskFirst),
            Look::Nothing => {}
        }
        // (5) Push the reviewed commit to the address.
        let title = public_text(flat(&delivery.item.title).trim());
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

    fn publish_branch_now(&self, branch_id: &str, confirm_create: bool) -> Result<BranchPublication> {
        self.store.require_active()?;
        let Some(branch) = self.store.project_branch(branch_id)? else {
            return Err(Refusal::PublicationBranchNotAllowed.into());
        };
        self.for_project(&branch.project_id)?.publish_project_branch(&branch.id, confirm_create)
    }

    fn publish_project_branch(&self, branch_id: &str, confirm_create: bool) -> Result<BranchPublication> {
        let _attempt = self.attempt(&format!("branch:{branch_id}"), Refusal::PublicationBranchUnderway)?;
        // Read once the attempt holds the branch: Start a new branch is refused from now on.
        let branch = self.store.project_branch(branch_id)?.ok_or(Refusal::PublicationBranchNotAllowed)?;
        let Some(settings) = self.store.delivery_settings()? else {
            return Err(Refusal::PublicationBranchNotAllowed.into());
        };
        let publication = settings.publication.clone().filter(|_| branch_allowed(&settings, &branch));
        let Some(publication) = publication else { return Err(Refusal::PublicationBranchNotAllowed.into()) };
        let turns = self.branch_turns(&branch.id)?;
        let items = self.items()?;
        let pin = match self.branch_pin(&branch, &turns, &items)? {
            PinOf::NoDelivery => return Err(Refusal::PublicationBranchNotAllowed.into()),
            PinOf::Unreviewed => None,
            PinOf::Pin(pin) => Some(*pin),
        };
        let before = self.store.branch_publication(&branch.id)?;
        let uncertain = before.as_ref().filter(|p| p.state == PublicationState::Uncertain);
        let target = BranchTarget { branch, settings, publication };
        let mut row = first_branch_row(&target, before.as_ref());
        let known = known(&target.publication, before.as_ref());
        let mut looked = false;
        let ended = match &pin {
            Some(pin) => {
                let sections = self.branch_sections(&turns, &items, pin)?;
                self.branch_steps(&target, pin, &sections, &mut row, known, confirm_create, &mut looked)
            }
            None => Err(Refusal::PublicationBranchUnreviewed.into()),
        };
        let counted = |row: BranchPublication| match &pin {
            Some(pin) => {
                BranchPublication { unpublished: unpublished(&turns, &pin.turn, row.head_turn.as_deref()), ..row }
            }
            None => row,
        };
        let branch = target.branch.id.as_str();
        match ended {
            Ok(Ended::Recorded) => Ok(counted(row)),
            Ok(Ended::AskFirst) => {
                let asked = before.ok_or_else(|| CoreError::Internal("no earlier attempt".into()))?;
                Ok(counted(BranchPublication { confirm_create: true, ..asked }))
            }
            Ok(Ended::Refused(rule)) => {
                tracing::warn!(branch, code = rule.code(), reason = %rule, "the branch's pull request was not brought up to date");
                Err(rule.into())
            }
            Err(Stop::Store(error)) => Err(error),
            Err(Stop::Rule(rule)) => {
                tracing::warn!(branch, code = rule.code(), reason = %rule, "the branch's pull request was not opened or updated");
                // Until the forge was asked again, an uncertain attempt stays uncertain: the PM must still check.
                if uncertain.is_none() || looked {
                    row.state = PublicationState::Failed;
                    row.error = Some(problem(&rule));
                    self.record_branch(&mut row)?;
                }
                Err(rule.into())
            }
        }
    }

    /// §4.3 for the project's branch, once the pin is known. `known` is the last attempt, when it was for the forge
    /// repository Delivery setup names now (`known`). `looked` turns true once the forge was asked.
    #[allow(clippy::too_many_arguments)]
    fn branch_steps(
        &self,
        target: &BranchTarget,
        pin: &BranchPin,
        sections: &[Section],
        row: &mut BranchPublication,
        known: Option<&BranchPublication>,
        confirm_create: bool,
        looked: &mut bool,
    ) -> std::result::Result<Ended, Stop> {
        let repository = Path::new(&target.settings.repository);
        let publication = &target.publication;
        let branch = target.branch.branch.as_str();
        // (1) The pin is on the branch: its tip, or below it.
        self.pin_on_branch(repository, branch, &pin.head)?;
        // (2) The remote still pushes where Delivery setup recorded, and nothing rewrites that address.
        let extras = self.checked_remote(repository, publication)?;
        // (3) Look first.
        let forge = self.forge_for(publication, branch, true)?;
        let first = forge.look()?;
        *looked = true;
        let body = branch_body(sections, &pin.head);
        let body_sha256 = format!("{:x}", Sha256::digest(body.as_bytes()));
        let reviewed = |row: &mut BranchPublication| {
            row.head_sha = Some(pin.head.clone());
            row.head_turn = Some(pin.turn.work_item_id.clone());
        };
        match first {
            Look::Many => Err(Refusal::PublicationAmbiguous.into()),
            // (4) Merged or closed: nothing is pushed to it.
            Look::Closed { url, merged, number } => {
                row.state = if merged { PublicationState::Merged } else { PublicationState::Closed };
                (row.url, row.error, row.behind) = (Some(url.clone()), None, false);
                row.number = number.or(row.number.take());
                self.record_branch(row)?;
                Ok(Ended::Refused(match merged {
                    true => Refusal::PublicationBranchMerged { url },
                    false => Refusal::PublicationBranchClosed { url },
                }))
            }
            // (5) Nothing: open one, unless the PM must confirm first.
            Look::Nothing => {
                let knew = known.is_some_and(|b| b.state == PublicationState::Uncertain || b.number.is_some());
                if knew && !confirm_create {
                    return Ok(Ended::AskFirst);
                }
                let title = format!(
                    "{}: changes from Sonata",
                    public_text(flat(&self.store.get_project(&target.branch.project_id)?.name).trim())
                );
                row.title = Some(title.clone());
                row.body_sha256 = Some(body_sha256);
                (row.number, row.opened, row.head_sha, row.head_turn) = (None, false, None, None);
                (row.url, row.error, row.behind) = (None, None, false);
                row.state = PublicationState::Pushing;
                self.record_branch(row)?;
                self.push_branch(repository, publication, &extras, &pin.head, branch)?;
                self.pushed(repository, publication, &extras, &pin.head, branch)?;
                row.state = PublicationState::Creating;
                self.record_branch(row)?;
                let created = forge.create(&title, &body);
                match (forge.look(), created) {
                    // Only a create that succeeded opened the pull request the look lists. After one that failed, it
                    // may be one someone opened since the first look, which made the forge refuse Sonata's, or one
                    // the failed create opened anyway: Sonata can't tell them apart, so it is found, as in (6), and
                    // keeps its description. Either way it follows the branch, where Sonata pushed the pin.
                    (Ok(Look::Open { url, head, number, .. }), created) => {
                        let opened = created.is_ok();
                        if let Err(rule) = created {
                            tracing::warn!(branch, reason = %rule, "the branch's pull request is open, but Sonata's create failed: it is recorded as found");
                        }
                        row.state = if opened { PublicationState::Created } else { PublicationState::Found };
                        (row.url, row.number, row.opened, row.error) = (Some(url), number, opened, None);
                        row.behind = head.is_some_and(|head| self.lacks(repository, &pin.head, &head));
                        reviewed(row);
                    }
                    (again, created) => {
                        let reason = created.err().or_else(|| again.err());
                        let said = reason
                            .as_ref()
                            .map_or_else(|| "the forge doesn't list it".to_string(), ToString::to_string);
                        tracing::warn!(branch, reason = %said, "Sonata can't tell whether the branch's draft pull request was opened");
                        row.state = PublicationState::Uncertain;
                        row.error = reason.map(|rule| problem(&rule));
                    }
                }
                self.record_branch(row)?;
                Ok(Ended::Recorded)
            }
            // (7) Open, and the one Sonata knew: an update.
            Look::Open { url, head, number: Some(number), body_hash }
                if row.number.as_deref() == Some(number.as_str()) =>
            {
                row.url = Some(url);
                let push = head.as_deref() != Some(pin.head.as_str());
                if push {
                    row.state = PublicationState::Pushing;
                    row.error = None;
                    self.record_branch(row)?;
                    self.push_branch(repository, publication, &extras, &pin.head, branch)?;
                    self.pushed(repository, publication, &extras, &pin.head, branch)?;
                }
                reviewed(row);
                row.behind = false;
                let mut stopped = None;
                // Only the description of a pull request Sonata opened, and only when it changed.
                let edit = row.opened
                    && body_hash.is_some()
                    && body_hash == row.body_sha256
                    && row.body_sha256.as_deref() != Some(body_sha256.as_str());
                // A push may take minutes. Re-read the same request before replacing its description.
                let current = edit
                    && (!push
                        || matches!(forge.look(),Ok(Look::Open{number:Some(ref n),body_hash:Some(ref hash),..}) if *n==number && Some(hash)==row.body_sha256.as_ref()));
                if current {
                    row.state = PublicationState::Editing;
                    row.error = None;
                    self.record_branch(row)?;
                    match forge.edit(&number, &body) {
                        Ok(()) => row.body_sha256 = Some(body_sha256),
                        Err(rule) => stopped = Some(rule),
                    }
                }
                // The look refreshes the link only. The forge may list the old head for a moment after the push, and
                // `pushed` already read the pin on the forge's branch, which the pull request follows: it isn't behind.
                match forge.look() {
                    Ok(Look::Open { url, number: listed, .. }) if listed.as_deref() == Some(number.as_str()) => {
                        row.url = Some(url);
                    }
                    Ok(_) => tracing::warn!(
                        branch,
                        "after the update, the forge no longer lists the branch's pull request as open"
                    ),
                    Err(error) => {
                        tracing::warn!(branch, reason = %error, "could not look at the branch's pull request after the update")
                    }
                }
                match stopped {
                    Some(rule) => {
                        row.state = PublicationState::Failed;
                        row.error = Some(problem(&rule));
                        self.record_branch(row)?;
                        Ok(Ended::Refused(rule))
                    }
                    None if push || edit => {
                        row.state = PublicationState::Updated;
                        row.error = None;
                        self.record_branch(row)?;
                        Ok(Ended::Recorded)
                    }
                    // Nothing new: the pull request keeps what the last attempt that changed it said, opened, found or
                    // updated, and else reads as found open, as it is. The answer says the attempt changed nothing.
                    None => {
                        if !matches!(
                            row.state,
                            PublicationState::Created | PublicationState::Found | PublicationState::Updated
                        ) {
                            row.state = PublicationState::Found;
                        }
                        row.error = None;
                        self.record_branch(row)?;
                        row.unchanged = true;
                        Ok(Ended::Recorded)
                    }
                }
            }
            // (6) Open, and not one Sonata knew: someone opened it. It is recorded as found, and nothing is pushed.
            Look::Open { url, head, number, .. } => {
                row.state = PublicationState::Found;
                (row.url, row.number, row.opened, row.error) = (Some(url), number, false, None);
                row.behind = head.as_ref().is_some_and(|head| self.lacks(repository, &pin.head, head));
                (row.head_sha, row.head_turn) = (head.clone(), None);
                if head.is_some() && !row.behind {
                    row.head_turn = Some(pin.turn.work_item_id.clone());
                }
                self.record_branch(row)?;
                Ok(Ended::Recorded)
            }
        }
    }

    /// The project's branch `branch` is still at the pin `pin`, or the pin is below its tip: a later delivery may have
    /// added commits since, which Sonata doesn't push. A pin a rewrite left off the branch is not published.
    fn pin_on_branch(&self, repository: &Path, branch: &str, pin: &str) -> std::result::Result<(), Stop> {
        let reference = format!("refs/heads/{branch}^{{commit}}");
        let tip = match self.git(repository, &["rev-parse", "--verify", "--quiet", &reference]) {
            Ok(tip) if !tip.trim().is_empty() => tip.trim().to_string(),
            Ok(_) | Err(GitError::Failed { code: Some(1), .. }) => return Err(Refusal::PublicationBranchMoved.into()),
            Err(error) => return Err(git_failed(&error)),
        };
        if tip == pin {
            return Ok(());
        }
        match git::is_ancestor(self.command_path().as_deref(), repository, &[], pin, &tip) {
            Ok(true) => Ok(()),
            Ok(false) => Err(Refusal::PublicationBranchMoved.into()),
            Err(error) => Err(git_failed(&error)),
        }
    }

    /// `push`, for the project's branch: Git's rejection of a push that is not a fast-forward, as the forge's branch
    /// has commits Sonata's lacks, says so in Sonata's words. Git's own are logged.
    fn push_branch(
        &self,
        repository: &Path,
        publication: &Publication,
        extras: &RemoteExtras,
        head: &str,
        branch: &str,
    ) -> std::result::Result<(), Stop> {
        match self.push(repository, publication, extras, head, branch) {
            Err(Stop::Rule(Refusal::PublicationProgramFailed { error, .. })) if not_fast_forward(&error) => {
                tracing::warn!(branch, said = %error, "the forge's branch has commits Sonata's lacks; Sonata pushed nothing");
                Err(Refusal::PublicationNotFastForward.into())
            }
            other => other,
        }
    }

    /// The turns of the deliveries on the project's branch `branch`, in the order they ended, the ones that have not
    /// ended last.
    fn branch_turns(&self, branch: &str) -> Result<Vec<DeliveryTurn>> {
        let mut turns: Vec<DeliveryTurn> =
            self.store.delivery_turns()?.into_iter().filter(|turn| turn.branch_id.as_deref() == Some(branch)).collect();
        turns.sort_by(|a, b| ended(a).cmp(&ended(b)));
        Ok(turns)
    }

    /// The project's tasks, by id.
    fn items(&self) -> Result<HashMap<String, WorkItem>> {
        Ok(self.store.list_work_items()?.into_iter().map(|item| (item.id.clone(), item)).collect())
    }

    /// The pin of the project's `branch` (§4.2): the reviewed head of the newest `done` turn on it, by when it ended,
    /// whose delivery succeeded and whose run's last passed check saw a clean commit of the branch. Runs no Git.
    fn branch_pin(
        &self,
        branch: &ProjectBranch,
        turns: &[DeliveryTurn],
        items: &HashMap<String, WorkItem>,
    ) -> Result<PinOf> {
        let mut succeeded = false;
        for turn in turns.iter().rev().filter(|turn| turn.state == TurnState::Done) {
            let Some(item) = items.get(&turn.work_item_id) else { continue };
            if item.outcome.as_deref() != Some(SUCCEEDED) {
                continue;
            }
            succeeded = true;
            let Some(run) = item.workflow_run_id.as_deref() else { continue };
            let visits = self.store.run_visits(run)?;
            if let Some(head) = self.reviewed_head(run, &visits, &branch.branch, &branch.repository)? {
                return Ok(PinOf::Pin(Box::new(BranchPin { head, turn: turn.clone() })));
            }
        }
        Ok(if succeeded { PinOf::Unreviewed } else { PinOf::NoDelivery })
    }

    /// The sections of the branch's description (§4.4): one per delivery, done or kept, with commits on the branch,
    /// in the order they ended, up to the pin's. The engine's facts and the PMs' requests, never a bot's result text.
    fn branch_sections(
        &self,
        turns: &[DeliveryTurn],
        items: &HashMap<String, WorkItem>,
        pin: &BranchPin,
    ) -> Result<Vec<Section>> {
        let mut sections = Vec::new();
        for turn in listed(turns, &pin.turn) {
            let item = items.get(&turn.work_item_id);
            let title = item.map_or_else(|| turn.work_item_id.clone(), |item| public_text(flat(&item.title).trim()));
            let heading = format!("## {title}");
            let commits = match (turn.start_sha.as_deref(), turn.end_sha.as_deref()) {
                (Some(start), Some(end)) => Some(format!("Commits: {}..{}", short(start), short(end))),
                _ => None,
            };
            if turn.state == TurnState::Kept {
                let outcome = item.and_then(|item| item.outcome.as_deref()).unwrap_or("unfinished");
                let kept = format!(
                    "### Needs you\nKept after it stopped ({outcome}). Its changes were not reviewed as a whole."
                );
                let rest = std::iter::once(kept).chain(commits).collect::<Vec<_>>().join("\n");
                sections.push(Section { heading, request: None, rest: vec![rest] });
                continue;
            }
            let request = item.map(|item| item.instructions.trim()).filter(|request| !request.is_empty());
            let request = request.map(|request| prompts::quote(&cut(&public_text(request), REQUEST_MAX)));
            let mut rest = Vec::new();
            let mut lines = Vec::new();
            let run = item.and_then(|item| item.workflow_run_id.as_deref());
            if let Some(run) = run.map(|run| self.store.get_run(run)).transpose()?.flatten() {
                let visits = self.store.run_visits(&run.id)?;
                rest.push(self.review_facts(&run, &visits)?);
            }
            lines.extend(commits);
            if !lines.is_empty() {
                rest.push(lines.join("\n"));
            }
            sections.push(Section { heading, request, rest });
        }
        Ok(sections)
    }

    fn record_branch(&self, row: &mut BranchPublication) -> Result<()> {
        row.updated_at = now();
        self.store.save_branch_publication(row)?;
        self.emit_work_items();
        Ok(())
    }

    /// One attempt at a time per `key`: a delivery's task id, or `branch:<id>`, which Start a new branch checks too.
    /// A second is refused with `underway`.
    fn attempt(&self, key: &str, underway: Refusal) -> Result<Attempt<'_>> {
        let publishing = &self.inner.publishing;
        if !publishing.lock().unwrap().insert(key.to_string()) {
            return Err(underway.into());
        }
        Ok(Attempt { publishing, key: key.to_string() })
    }

    /// The forge's tool, found, for the pull requests of `branch` into Delivery setup's target.
    fn forge_for<'a>(
        &'a self,
        publication: &'a Publication,
        branch: &'a str,
        per_branch: bool,
    ) -> std::result::Result<ForgeTool<'a>, Stop> {
        let cli = cli(publication.forge);
        let tool = self.forge_tool(cli).ok_or_else(|| Refusal::DeliveryForgeMissing { cli: cli.into() })?;
        let scratch = Scratch::new(&self.inner.cfg.paths.data_dir).map_err(failed)?;
        Ok(ForgeTool {
            engine: self,
            forge: publication.forge,
            tool,
            scratch,
            repository: &publication.repository,
            branch,
            target: &publication.target,
            per_branch,
        })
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

    /// The commit the last passed verdict of the run `run` was handed in on, as Sonata stamped it on the bot's own
    /// receipt: in the repository `repository`, on `branch`, with nothing uncommitted. None when there is no such
    /// commit.
    fn reviewed_head(&self, run: &str, visits: &[Visit], branch: &str, repository: &str) -> Result<Option<String>> {
        let last = visits.iter().rev().find(|v| v.verdict == Some(Verdict::Passed) && v.result_message.is_some());
        let Some(visit) = last else { return Ok(None) };
        let stamp = self.own_receipt(visit)?.and_then(|receipt| receipt.stamp);
        let candidate = stamp.filter(|stamp| stamp.run_id == run).and_then(|stamp| stamp.candidate);
        Ok(candidate
            .filter(|c| !c.dirty && c.branch == branch && c.repository == repository)
            .map(|c| c.head_sha)
            .filter(|head| commit_id(head)))
    }

    /// The receipt the step's own bot handed in with its result.
    pub(super) fn own_receipt(&self, visit: &Visit) -> Result<Option<RecordedReceipt>> {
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
        let url = publication.remote_url.as_str();
        args.extend(["--", url, refspec.as_str()]);
        // Git 2.56 and later take an address for the one remote that has it, and write that remote's tracking ref. An
        // address that is a remote of its own, with nothing to fetch, is taken for no other. The user's remotes stay
        // as they are for the `pre-push` hook, which gets these settings too. `-c` ends a setting's name at the first
        // `=`, so an address with one is given as it is.
        let own_remote = format!("remote.{url}.url");
        let mut config = Vec::new();
        if !url.contains('=') {
            config.push((own_remote.as_str(), url));
        }
        config.extend(extras.config());
        let command = git::push(self.command_path().as_deref(), repository, &config, &args);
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

    #[cfg(feature = "test-util")]
    pub fn draft_reviews(&self, id: &str) -> Result<String> {
        let view = self.get_workflow_run(id)?;
        self.review_facts(&view.run, &view.visits)
    }

    /// The pull request's body: the engine's facts and the PM's request, never a bot's result text.
    fn body(&self, item: &WorkItem, run: &WorkflowRun, visits: &[Visit], head: &str) -> Result<String> {
        let mut sections = vec!["Opened by Sonata as a draft.".to_string()];
        let request = item.instructions.trim();
        if !request.is_empty() {
            sections.push(format!("## Summary\n\n{}", prompts::quote(&cut(&public_text(request), REQUEST_MAX))));
        }
        sections.push(self.review_facts(run, visits)?);
        sections.push(format!("Candidate commit: {head}"));
        let body = format!("{}\n", sections.join("\n\n"));
        if body.chars().count() > BODY_MAX {
            return Ok(format!("Opened by Sonata as a draft.\n\n## Needs you\nReview the full delivery record in Sonata. Description exceeded the length limit.\n\nCandidate commit: {head}\n"));
        }
        Ok(body)
    }

    /// Only include independent reviews here. Plan submissions are writer work.
    fn review_facts(&self, run: &WorkflowRun, visits: &[Visit]) -> Result<String> {
        let mut facts = ReviewFacts::default();
        self.collect_facts(run, visits, "", &mut facts)?;
        if run.def.steps.iter().any(|s| s.plan_review.is_some()) {
            let mut n = 0;
            for plan in self.store.list_orchestrations()? {
                let Some(review) =
                    plan.control.as_ref().and_then(|c| c.plan_review.as_ref()).filter(|r| r.workflow_run == run.id)
                else {
                    continue;
                };
                for round in &review.history {
                    let Some(result) = &round.result else { continue };
                    let who = public_text(&self.handle_of(&round.bot_id));
                    let head = result
                        .receipt
                        .stamp
                        .as_ref()
                        .and_then(|s| s.candidate.as_ref())
                        .filter(|c| !c.dirty && commit_id(&c.head_sha))
                        .map(|c| c.head_sha.as_str())
                        .unwrap_or("commit unverified");
                    facts.checks.push(format!(
                        "- Task plan review: {}, round {}, by {} on {}",
                        verdict_words(result.receipt.report.verdict),
                        round.number,
                        who,
                        head
                    ));
                    if !result.receipt.report.limitations.is_empty() {
                        facts
                            .needs
                            .insert(format!("Plan review round {} reported limitations. See Sonata.", round.number));
                    }
                }
                for task in plan.tasks {
                    n += 1;
                    if let Some(child) =
                        task.workflow_run_id.as_deref().map(|id| self.store.get_run(id)).transpose()?.flatten()
                    {
                        self.collect_facts(
                            &child,
                            &self.store.run_visits(&child.id)?,
                            &format!("Part {n} · "),
                            &mut facts,
                        )?;
                    } else if task.state == crate::orchestration::TaskState::Succeeded {
                        facts.needs.insert(format!("Part {n} has no recorded workflow review."));
                    }
                }
            }
        }
        let ReviewFacts { checks, focus, needs, rows, evidence } = facts;
        let list =
            |lines: Vec<String>, empty: &str| if lines.is_empty() { empty.to_string() } else { lines.join("\n") };
        let sections = format!(
            "### Review focus\n{}\n\n### Needs you\n{}\n\n### Requirements\n{}\n\n### Reviews\n{}\n\n### Evidence\n{}",
            list(focus.into_iter().collect(), "Requested behavior and regressions."),
            list(needs.into_iter().collect(), "None recorded."),
            list(rows, "No approved requirements recorded."),
            list(checks, "No reviews recorded."),
            list(evidence, "No evidence recorded.")
        );
        Ok(sections)
    }

    fn collect_facts(&self, run: &WorkflowRun, visits: &[Visit], prefix: &str, facts: &mut ReviewFacts) -> Result<()> {
        let ReviewFacts { checks, focus, needs, rows, evidence } = facts;
        let overrides = self.store.run_overridden_visits(&run.id)?;
        for (index, visit) in visits.iter().enumerate() {
            let Some(step) = run.def.steps.iter().find(|s| s.id == visit.step_id && gates::reports_verdict(s)) else {
                continue;
            };
            if step.plan_review.is_some() || step.role == Some(DeliveryRole::Writer) {
                continue;
            }
            let Some(verdict) = visit.verdict else { continue };
            let Some(id) = visit.result_message.as_deref() else { continue };
            let who =
                self.store.get_message(id)?.map(|m| self.handle_of(&m.sender)).unwrap_or_else(|| "unknown".into());
            let who = public_text(&who);
            let receipt = if gates::skipped(visit) {
                visits
                    .iter()
                    .find(|v| v.result_message.as_deref() == Some(id) && !gates::skipped(v))
                    .map(|writer| self.own_receipt(writer))
                    .transpose()?
                    .flatten()
            } else {
                self.own_receipt(visit)?
            };
            let stamp = receipt.and_then(|r| r.stamp).filter(|s| s.run_id == run.id);
            let round = stamp
                .as_ref()
                .and_then(|s| s.review_round)
                .or_else(|| gates::round(run, &visits[..index], step).map(|r| r.round))
                .unwrap_or(visit.n);
            let head = stamp
                .and_then(|s| s.candidate)
                .filter(|c| !c.dirty && commit_id(&c.head_sha))
                .map(|c| c.head_sha)
                .unwrap_or_else(|| "commit unverified".into());
            let status = if gates::skipped(visit) {
                format!("skipped, round {round}, writer tests by `{who}` substituted for independent review")
            } else {
                let decision = if overrides.contains(&visit.id) { " (user override)" } else { "" };
                format!("{}{decision}, round {round}, by `{who}`", verdict_words(verdict))
            };
            checks.push(format!("- {prefix}{}: {status}, {head}", public_text(flat(&step.name).trim())));
        }
        let mut latest = HashMap::new();
        for v in visits.iter().filter(|v| v.result_message.is_some()) {
            if gates::skipped(v) {
                needs.insert(format!("{prefix}Independent review skipped. Inspect the writer’s changes."));
                continue;
            }
            if overrides.contains(&v.id) {
                needs.insert(format!("{prefix}A user override needs review."));
            }
            if let Some(r) = self.own_receipt(v)? {
                latest.insert(&v.step_id, r);
            }
        }
        let mut qa = None;
        for step in &run.def.steps {
            let Some(r) = latest.get(&step.id) else { continue };
            let label = format!("{prefix}{}", public_text(flat(&step.name).trim()));
            if step.verdict.as_ref().is_some_and(|v| v.covers_approved) && r.report.verdict == Verdict::Passed {
                qa = Some(r);
            }
            if r.report.checks.iter().any(|c| c.status == bridge_proto::receipt::CheckStatus::Failed)
                || r.report.coverage.iter().any(|c| c.status != bridge_proto::receipt::CheckStatus::Passed)
            {
                needs.insert(format!("{label} has failed checks or unverified requirements."));
            }
            if !r.report.limitations.is_empty() {
                needs.insert(format!("{label} reported {} limitation(s). See Sonata.", r.report.limitations.len()));
            }
            if r.report.checks.iter().any(|c| c.status == bridge_proto::receipt::CheckStatus::FailedBefore) {
                needs.insert(format!("{label} recorded pre-existing test failures."));
            }
            if r.report.checks.iter().any(|c| {
                matches!(
                    c.status,
                    bridge_proto::receipt::CheckStatus::Blocked | bridge_proto::receipt::CheckStatus::Skipped
                )
            }) {
                needs.insert(format!("{label} has incomplete checks."));
            }
            if let Some(q) = &r.report.quality {
                if let Some(risk) = &q.risk {
                    focus.insert(format!("{:?} changes", risk.category));
                }
                for scenario in &q.scenarios {
                    focus.insert(format!("{:?} behavior", scenario.surface));
                    if scenario.status == bridge_proto::receipt::CheckStatus::Blocked
                        && !latest.values().any(|other| {
                            other.report.stage.is_review()
                                && other.report.verdict == Verdict::Passed
                                && other
                                    .stamp
                                    .as_ref()
                                    .and_then(|s| s.candidate.as_ref())
                                    .is_some_and(|c| Some(c) == r.stamp.as_ref().and_then(|s| s.candidate.as_ref()))
                                && other.report.quality.as_ref().is_some_and(|q| {
                                    q.scenarios.iter().any(|s| {
                                        s.id == scenario.id
                                            && s.surface == scenario.surface
                                            && s.expected == scenario.expected
                                            && s.status == bridge_proto::receipt::CheckStatus::Passed
                                    })
                                })
                        })
                    {
                        needs.insert(format!("Missing {:?} verification.", scenario.surface));
                    }
                }
                if q.findings.iter().any(|f| f.blocking()) {
                    needs.insert(format!("Outstanding findings in {label}."));
                }
            }
            let passed =
                r.report.checks.iter().filter(|c| c.status == bridge_proto::receipt::CheckStatus::Passed).count();
            evidence.push(format!(
                "- {label} — {passed}/{} checks passed, {} local evidence files",
                r.report.checks.len(),
                r.artifacts.len()
            ));
        }
        let approved = self.approved_files(run)?;
        let requirements = gates::requirements(&approved, qa).unwrap_or_default();
        for (key, ok) in requirements {
            let id = key.rsplit(':').next().unwrap_or("Requirement");
            if !ok {
                needs.insert(format!("{id} needs verification."));
            }
            rows.push(format!("- {id} — {}", if ok { "Verified" } else { "Unverified" }));
        }
        if !approved.is_empty() && rows.is_empty() {
            needs.insert("Requirement coverage unavailable.".into());
        }
        if self.store.run_decisions(&run.id)?.iter().any(|d| d.status == DecisionStatus::Open) {
            needs.insert("Pending product decision.".into());
        }
        Ok(())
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

    /// The pull requests from the forge's own repository for the branch into the target, in any state. For a
    /// delivery's own branch, one pull request is open or closed, and two are many. For a project's branch, two open
    /// ones are many, one open one is it, whatever else is closed, and with none open a merged one is it, else a
    /// closed one.
    fn look(&self) -> std::result::Result<Look, Refusal> {
        let mut found = self.list()?;
        if !self.per_branch {
            return Ok(match found.len() {
                0 => Look::Nothing,
                1 => match found.pop() {
                    Some(Listed { open: true, url, head, number, body_hash, .. }) => {
                        Look::Open { url, head, number, body_hash }
                    }
                    Some(Listed { url, merged, number, .. }) => Look::Closed { url, merged, number },
                    None => Look::Nothing,
                },
                _ => Look::Many,
            });
        }
        let open: Vec<usize> = (0..found.len()).filter(|&at| found[at].open).collect();
        let pick = match open[..] {
            [] => found.iter().position(|listed| listed.merged).or((!found.is_empty()).then_some(0)),
            [one] => Some(one),
            _ => return Ok(Look::Many),
        };
        Ok(match pick.map(|at| found.swap_remove(at)) {
            None => Look::Nothing,
            Some(Listed { open: true, url, head, number, body_hash, .. }) => {
                Look::Open { url, head, number, body_hash }
            }
            Some(Listed { url, merged, number, .. }) => Look::Closed { url, merged, number },
        })
    }

    /// The pull requests from the forge's own repository for the branch into the target, in any state, as the
    /// forge's tool lists them.
    fn list(&self) -> std::result::Result<Vec<Listed>, Refusal> {
        let (branch, target) = (self.branch, self.target);
        let fields = match self.per_branch {
            true => "url,state,headRefName,baseRefName,isCrossRepository,headRefOid,number,body",
            false => "url,state,headRefName,baseRefName,isCrossRepository,headRefOid",
        };
        let args: Vec<String> = match self.forge {
            Forge::Github => vec![
                "pr".into(),
                "list".into(),
                format!("--repo={}", self.repository),
                "--state=all".into(),
                format!("--head={branch}"),
                format!("--base={target}"),
                format!("--json={fields}"),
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
            // gh says OPEN, CLOSED or MERGED; glab opened, closed, merged or locked, which is neither open nor
            // merged yet.
            let (ours, state, url, head, number) = match self.forge {
                Forge::Github => (
                    text(request, "headRefName").as_deref() == Some(branch)
                        && text(request, "baseRefName").as_deref() == Some(target)
                        && request.get("isCrossRepository") == Some(&Value::Bool(false)),
                    text(request, "state").map(|state| state.to_lowercase()),
                    text(request, "url"),
                    text(request, "headRefOid"),
                    request.get("number"),
                ),
                Forge::Gitlab => (
                    text(request, "source_branch").as_deref() == Some(branch)
                        && text(request, "target_branch").as_deref() == Some(target)
                        && request.get("source_project_id").is_some_and(|id| !id.is_null())
                        && request.get("source_project_id") == request.get("target_project_id"),
                    text(request, "state").map(|state| if state == "opened" { "open".into() } else { state }),
                    text(request, "web_url"),
                    text(request, "sha"),
                    request.get("iid"),
                ),
            };
            if ours {
                found.push(Listed {
                    body_hash: text(request, if self.forge == Forge::Github { "body" } else { "description" })
                        .map(|body| format!("{:x}", Sha256::digest(body.as_bytes()))),
                    open: state.as_deref() == Some("open"),
                    merged: state.as_deref() == Some("merged"),
                    url: redact(&url.ok_or_else(unreadable)?),
                    head: head.filter(|head| commit_id(head)),
                    number: number.and_then(request_number),
                });
            }
        }
        Ok(found)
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

    /// Rewrites the description of the pull request `number`, which Sonata opened, from a file beside the empty
    /// folder the tool runs in. By its number, so that it can't land on another pull request of the branch. Gives why
    /// when it fails, as an update's refusal.
    fn edit(&self, number: &str, body: &str) -> std::result::Result<(), Refusal> {
        let file = self.scratch.dir.join("body.md");
        std::fs::write(&file, body).map_err(|error| Refusal::PublicationUpdateFailed {
            error: format!("could not write the pull request's description: {error}"),
        })?;
        let file = file.display();
        let args: Vec<String> = match self.forge {
            Forge::Github => vec![
                "pr".into(),
                "edit".into(),
                number.into(),
                format!("--repo={}", self.repository),
                format!("--body-file={file}"),
            ],
            Forge::Gitlab => vec![
                "mr".into(),
                "update".into(),
                number.into(),
                format!("--repo=https://{}", self.repository),
                format!("--description-file={file}"),
                "--yes".into(),
            ],
        };
        self.run(&args, CREATE_TIMEOUT).map(drop).map_err(updating)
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

/// A pull request's number as the forge's tool lists it, gh's `number` or glab's `iid`, as text: digits only, so that
/// it can only ever be read as a number where Sonata passes it to the tool.
fn request_number(value: &Value) -> Option<String> {
    let number = match value {
        Value::Number(number) => number.as_u64().map(|number| number.to_string()),
        Value::String(text) => Some(text.clone()),
        _ => None,
    };
    number.filter(|number| !number.is_empty() && number.len() <= 20 && number.bytes().all(|b| b.is_ascii_digit()))
}

/// An update's refusal for why the forge's tool could not open a pull request: the same words, saying "update".
fn updating(rule: Refusal) -> Refusal {
    match rule {
        Refusal::PublicationFailed { error } => Refusal::PublicationUpdateFailed { error },
        Refusal::PublicationProgramFailed { program, said, error } => {
            Refusal::PublicationUpdateProgramFailed { program, said, error }
        }
        other => other,
    }
}

/// The pull request is open: Sonata opened it, or found it open.
fn published(state: PublicationState) -> bool {
    matches!(state, PublicationState::Created | PublicationState::Found)
}

/// Delivery setup allows draft pull requests, and `branch` is the project's ready branch, in the repository Delivery
/// setup names now.
fn branch_allowed(settings: &DeliverySettings, branch: &ProjectBranch) -> bool {
    settings.publication.is_some()
        && branch.status == BranchStatus::Ready
        && branch.repository == settings.repository
        && !branch.branch.is_empty()
}

/// The last attempt `before`, when it was for the forge repository Delivery setup's `publication` names now: the same
/// forge and `host/owner/repo`, which is where the forge's tool looks, opens and edits. What Sonata knew of a pull
/// request holds only there: another repository may list a pull request of the same number for the same branch that
/// someone else opened. Another remote, or another address of the same repository, changes neither.
fn known<'a>(publication: &Publication, before: Option<&'a BranchPublication>) -> Option<&'a BranchPublication> {
    before.filter(|before| before.forge == publication.forge && before.repository == publication.repository)
}

/// The row a branch's attempt starts from: what the last attempt knew of the pull request is kept when it was for the
/// same forge repository (`known`), else the attempt starts as if Sonata knew none there. The start is kept either way.
fn first_branch_row(target: &BranchTarget, before: Option<&BranchPublication>) -> BranchPublication {
    let at = now();
    let publication = &target.publication;
    let known = known(publication, before);
    let kept = |field: fn(&BranchPublication) -> Option<String>| known.and_then(field);
    BranchPublication {
        branch_id: target.branch.id.clone(),
        project_id: target.branch.project_id.clone(),
        forge: publication.forge,
        repository: publication.repository.clone(),
        remote: publication.remote.clone(),
        remote_url: publication.remote_url.clone(),
        branch: target.branch.branch.clone(),
        target: publication.target.clone(),
        number: kept(|b| b.number.clone()),
        opened: known.is_some_and(|b| b.opened),
        head_sha: kept(|b| b.head_sha.clone()),
        head_turn: kept(|b| b.head_turn.clone()),
        title: kept(|b| b.title.clone()),
        body_sha256: kept(|b| b.body_sha256.clone()),
        state: known.map_or(PublicationState::Failed, |b| b.state),
        url: kept(|b| b.url.clone()),
        error: None,
        behind: known.is_some_and(|b| b.behind),
        created_at: before.map_or_else(|| at.clone(), |before| before.created_at.clone()),
        updated_at: at,
        unpublished: 0,
        confirm_create: false,
        unchanged: false,
    }
}

/// When `turn` ended, for the order of a branch's deliveries: then by when it asked for its turn.
fn ended(turn: &DeliveryTurn) -> (bool, Option<&str>, &str, &str) {
    (turn.ended_at.is_none(), turn.ended_at.as_deref(), turn.asked_at.as_str(), turn.work_item_id.as_str())
}

/// The deliveries a branch's pull request lists once `pin` is pushed (§4.4): of `turns`, in the order they ended, the
/// done and kept ones with commits that ended no later than the pin's.
fn listed<'a>(turns: &'a [DeliveryTurn], pin: &'a DeliveryTurn) -> impl Iterator<Item = &'a DeliveryTurn> {
    turns.iter().filter(move |turn| {
        matches!(turn.state, TurnState::Done | TurnState::Kept)
            && turn.commits.is_some_and(|commits| commits > 0)
            && turn.ended_at.is_some()
            && ended(turn) <= ended(pin)
    })
}

/// How many deliveries the pull request lacks (§4.2): of those it lists once `pin` is pushed, the ones that ended
/// after `head_turn`, the delivery whose reviewed head it has; all of them when it has none Sonata knows.
fn unpublished(turns: &[DeliveryTurn], pin: &DeliveryTurn, head_turn: Option<&str>) -> u32 {
    let head =
        head_turn.and_then(|id| turns.iter().find(|turn| turn.work_item_id == id)).filter(|t| t.ended_at.is_some());
    let count = listed(turns, pin).filter(|turn| head.is_none_or(|head| ended(turn) > ended(head))).count();
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// The description of a branch's pull request (§4.4): the sections, then the pin. Over `BODY_MAX` characters, the
/// oldest sections lose their requests first, then become one line that counts them, until it fits.
fn branch_body(sections: &[Section], pin: &str) -> String {
    let mut requests: Vec<bool> = sections.iter().map(|section| section.request.is_some()).collect();
    let mut earlier = 0;
    let mut body = render_body(sections, &requests, earlier, pin);
    let mut next = 0;
    while body.chars().count() > BODY_MAX && next < sections.len() {
        if std::mem::replace(&mut requests[next], false) {
            body = render_body(sections, &requests, earlier, pin);
        }
        next += 1;
    }
    while body.chars().count() > BODY_MAX && earlier < sections.len() {
        earlier += 1;
        body = render_body(sections, &requests, earlier, pin);
    }
    body
}

// Do not transmit local paths, credentials, bot prose or raw evidence references.
#[test]
fn draft_redacts_unlabelled_keys() {
    for s in ["use xoxb-000-111-test", "use eyJtest.eyJtest.example"] {
        assert_eq!(public_text(s), "Details retained in Sonata.");
    }
}

fn public_text(value: &str) -> String {
    let lower = value.to_lowercase();
    if super::delivery::contains_key_material(value)
        || value.contains(['=', '/', char::from(92), '@', '<', '>', '[', ']', '`'])
        || [
            "pwd",
            "cookie",
            "session=",
            "github_pat_",
            "password",
            "passwd",
            "token",
            "secret",
            "credential",
            "api key",
            "api_key",
            "apikey",
            "api-key",
            "authorization",
            "bearer",
            "private key",
            "ghp_",
            "glpat-",
            "sk-",
            "contraseña",
            "passwort",
            "mot de passe",
        ]
        .iter()
        .any(|s| lower.contains(s))
    {
        return "Details retained in Sonata.".into();
    }
    value.to_string()
}

/// The description with the `earlier` oldest sections counted on one line, and requests only where `requests` says.
fn render_body(sections: &[Section], requests: &[bool], earlier: usize, pin: &str) -> String {
    let mut parts = vec![BRANCH_INTRO.to_string()];
    if earlier > 0 {
        parts.push(format!("Earlier deliveries: {earlier}"));
    }
    for (section, request) in sections.iter().zip(requests).skip(earlier) {
        parts.push(section.heading.clone());
        if let Some(quoted) = section.request.as_ref().filter(|_| *request) {
            parts.push(format!("### Summary\n\n{quoted}"));
        }
        parts.extend(section.rest.iter().cloned());
    }
    parts.push(format!("Candidate commit: {pin}"));
    format!("{}\n", parts.join("\n\n"))
}

/// `text`, cut to `max` characters, with `…` where it was cut.
fn cut(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_string(),
    }
}

/// The first 12 characters of a commit id.
fn short(sha: &str) -> &str {
    sha.get(..12).unwrap_or(sha)
}

/// Git's words about a push name a ref the remote rejected as not a fast-forward: `--porcelain` prints
/// `!<TAB><from>:<to><TAB>[rejected] (non-fast-forward)`, or `(fetch first)` when Sonata lacks the remote's commits.
fn not_fast_forward(said: &str) -> bool {
    said.lines().any(|line| {
        line.starts_with('!')
            && (line.contains("[rejected] (non-fast-forward)") || line.contains("[rejected] (fetch first)"))
    })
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
