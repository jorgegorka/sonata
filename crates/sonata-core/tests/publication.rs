//! Publication in the engine (compounding.md §2.5): a finished delivery's branch pushed to the remote's checked
//! address and opened as a draft pull request.
//!
//! No test reaches a network or an account. `origin` is `ssh://forge.test/acme/app.git`, which the fixture
//! repository's `core.sshCommand`, a fake `ssh`, serves from a local bare repository; `upstream` is a second bare
//! repository no push may touch. `gh` and `glab` are fakes (`tests/fixtures/forge`) that log their folder and
//! arguments and answer from a state folder. The engine finds them through the resolver each test gives it, which
//! never hands out a forge tool from outside the fixture's folder and records any it would have run: a fixture fails
//! its test when it is dropped with one recorded.
mod support;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use bridge_proto::receipt::Receipt;
use bridge_proto::BridgeCommand;
use serde_json::{json, Value};
use sonata_core::engine::git::{self, GitError};
use sonata_core::engine::{ForgeResolver, UiEvent};
use sonata_core::model::*;
use sonata_core::orchestration::Executor;
use sonata_core::store::{Store, DEFAULT_PROJECT};
use sonata_core::work_items::{NewWorkItem, WorkItem};
use sonata_core::CoreError;
use support::*;

const ORIGIN: &str = "ssh://forge.test/acme/app.git";
/// A forge whose web pages answer on a port of its own. Nothing serves it: a test that gives `origin` this address
/// neither pushes nor fetches.
const HTTPS_PORT_ORIGIN: &str = "https://forge.test:8443/acme/app.git";
const PULL: &str = "https://forge.test/acme/app/pull/7";
const TITLE: &str = "Add CSV export";
const REQUEST: &str = "Add CSV export, please.\n\nKeep the header row.";
/// What the bots said in their results: none of it may reach the pull request.
const WRITER_SAID: &str = "I wrote the export and its tests.";
const REVIEWER_SAID: &str = "The export looks right to me.";

// The forge's side.

/// The forge's side of a test, in a folder of its own. `bin` holds the engine's Git (the system's, kept off the
/// user's and the system's configuration, logging each call to `state/git.log`), the fake `ssh`, `gh` and `glab`, and
/// a `receive-pack` and an `upload-pack` a remote can name; `remotes/acme/app.git` is what `origin` serves;
/// `upstream.git` is a second remote; `state` holds what the fakes answer and log.
struct Fixture {
    dir: tempfile::TempDir,
    /// The forge tools outside the fixture's folder the engine would have run, which the resolver held back.
    outside: Arc<Mutex<Vec<PathBuf>>>,
}

#[derive(Debug, Clone, PartialEq)]
struct Call {
    /// How many entries the folder it ran in had.
    entries: usize,
    dir: PathBuf,
    args: Vec<String>,
}

impl Fixture {
    fn new() -> Fixture {
        global_log();
        let dir = tempfile::tempdir().unwrap();
        let fixture = Fixture { dir, outside: Arc::new(Mutex::new(Vec::new())) };
        for folder in ["bin", "state", "remotes/acme"] {
            std::fs::create_dir_all(fixture.root().join(folder)).unwrap();
        }
        let fakes = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/forge");
        for fake in ["gh", "glab", "ssh"] {
            std::fs::copy(fakes.join(fake), fixture.bin().join(fake)).unwrap();
        }
        let real = system_git_exec_path();
        script(
            &fixture.bin().join("git"),
            &format!(
                "printf '%s\\n' \"$*\" >> '{}'\nexport GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1\nexec '{real}/git' \"$@\"",
                fixture.state("git.log").display()
            ),
        );
        for program in ["receive-pack", "upload-pack"] {
            let log = fixture.state(&format!("{program}.log"));
            script(
                &fixture.bin().join(program),
                &format!("echo \"$*\" >> '{}'\nexec git {program} \"$@\"", log.display()),
            );
        }
        bare(&fixture.remote());
        bare(&fixture.upstream());
        fixture
    }

    /// The fixture's folder, as the system names it, without links.
    fn root(&self) -> PathBuf {
        self.dir.path().canonicalize().unwrap()
    }

    fn bin(&self) -> PathBuf {
        self.root().join("bin")
    }

    fn state(&self, name: &str) -> PathBuf {
        self.root().join("state").join(name)
    }

    fn remote(&self) -> PathBuf {
        self.root().join("remotes/acme/app.git")
    }

    fn upstream(&self) -> PathBuf {
        self.root().join("upstream.git")
    }

    /// Makes the fake forge answer `text` from the state file `name`.
    fn answer(&self, name: &str, text: &str) {
        std::fs::write(self.state(name), text).unwrap();
    }

    fn switch(&self, name: &str) {
        self.answer(name, "");
    }

    /// `repo`'s `origin` is the fake forge's ssh address, its `upstream` the second bare repository; both have its
    /// `main`, and the repository has fetched both, so it has remote-tracking branches of each.
    fn serve(&self, repo: &GitRepo, origin: &str) {
        repo.git(&["config", "core.sshCommand", &self.bin().join("ssh").display().to_string()]);
        repo.git(&["config", "ssh.variant", "simple"]);
        repo.git(&["remote", "add", "origin", origin]);
        repo.git(&["remote", "add", "upstream", &self.upstream().display().to_string()]);
        for remote in ["origin", "upstream"] {
            in_fixture(repo.path(), &self.bin(), &["push", "-q", remote, "main:refs/heads/main"]);
            in_fixture(repo.path(), &self.bin(), &["fetch", "-q", remote]);
        }
    }

    /// Finds `gh` and `glab` in the fixture's `bin`, then in `also`, then on the test's own PATH, but hands out only
    /// those inside the fixture's folder. Any other it records, and gives none, so it never runs.
    fn resolver(&self, also: Option<&Path>) -> ForgeResolver {
        let root = self.root();
        let mut folders = vec![self.bin()];
        folders.extend(also.map(Path::to_path_buf));
        folders.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
        let outside = self.outside.clone();
        Arc::new(move |name: &str| {
            let found = folders.iter().map(|folder| folder.join(name)).find(|path| executable(path))?;
            if found.canonicalize().is_ok_and(|path| path.starts_with(&root)) {
                return Some(found);
            }
            outside.lock().unwrap().push(found);
            None
        })
    }

    /// Each call the fake `cli` logged, in order.
    fn calls(&self, cli: &str) -> Vec<Call> {
        let log = std::fs::read_to_string(self.state(&format!("{cli}.log"))).unwrap_or_default();
        let mut calls: Vec<Call> = Vec::new();
        for line in log.lines() {
            match line.strip_prefix("=== ") {
                Some(head) => {
                    let (entries, dir) = head.split_once(' ').unwrap();
                    calls.push(Call { entries: entries.parse().unwrap(), dir: dir.into(), args: Vec::new() });
                }
                None => calls.last_mut().expect("a call's head").args.push(line.to_string()),
            }
        }
        calls
    }

    /// The first two arguments of each call of `cli`: what it was asked to do.
    fn asked(&self, cli: &str) -> Vec<String> {
        self.calls(cli).iter().map(|call| call.args[..2].join(" ")).collect()
    }

    /// The engine's Git commands that pushed, as the logging Git saw their arguments.
    fn pushes(&self) -> Vec<String> {
        self.engine_ran("push")
    }

    /// The engine's Git commands that read the remote's branches, as the logging Git saw their arguments: not `git
    /// ls-remote --get-url`, which reads only the repository's settings.
    fn listings(&self) -> Vec<String> {
        self.engine_ran("ls-remote").into_iter().filter(|line| !line.contains(" --get-url ")).collect()
    }

    /// The engine's Git commands that ran Git's `command`, as the logging Git saw their arguments. The engine's start
    /// with its own settings, `-c core.fsmonitor=false`; the fixture's own, which set up the remotes, don't.
    fn engine_ran(&self, command: &str) -> Vec<String> {
        let log = std::fs::read_to_string(self.state("git.log")).unwrap_or_default();
        let engine = log.lines().filter(|line| line.starts_with("-c core.fsmonitor=false "));
        engine.filter(|line| line.split(' ').any(|word| word == command)).map(str::to_string).collect()
    }

    /// The commit the forge's `branch` is at, if it has one.
    fn remote_branch(&self, branch: &str) -> Option<String> {
        let output = isolated_git(std::process::Command::new("git").arg("--git-dir").arg(self.remote()).args([
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ]))
        .output()
        .unwrap();
        output.status.success().then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
    }

    /// Every ref of the bare repository at `path`.
    fn refs(path: &Path) -> String {
        git_in(path, &["for-each-ref"])
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let outside = self.outside.lock().unwrap();
        if !std::thread::panicking() {
            assert!(outside.is_empty(), "the engine would have run a forge tool outside the fixture: {outside:?}");
        }
    }
}

fn bare(path: &Path) {
    std::fs::create_dir_all(path).unwrap();
    git_in(path, &["init", "-q", "--bare"]);
}

/// The folder of the system Git's own programs: the fixture's Git runs that Git.
fn system_git_exec_path() -> String {
    let output = isolated_git(std::process::Command::new("git").arg("--exec-path")).output().unwrap();
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// Git in `dir` with the fixture's `bin` first on its PATH, so its `core.sshCommand` finds the fixture's Git.
fn in_fixture(dir: &Path, bin: &Path, args: &[&str]) {
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let output = isolated_git(std::process::Command::new("git").arg("-C").arg(dir).args(args).env("PATH", path))
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
}

fn executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// A pull request as `gh pr list --json url,state,headRefName,baseRefName,isCrossRepository,headRefOid` prints it,
/// without its head (`headed`).
fn pull(url: &str, state: &str, head: &str, cross: bool) -> Value {
    json!({ "url": url, "state": state, "headRefName": head, "baseRefName": "main", "isCrossRepository": cross })
}

/// A merge request as `glab mr list --output json` prints it, from this project unless `fork`.
fn merge_request(url: &str, state: &str, source: &str, fork: bool) -> Value {
    json!({ "web_url": url, "state": state, "source_branch": source, "target_branch": "main",
        "source_project_id": if fork { 2 } else { 1 }, "target_project_id": 1, "draft": true })
}

/// `request`, from `pull` or `merge_request`, whose head is the commit `sha`, as the forge's tool names it: gh as
/// `headRefOid`, glab as `sha`.
fn headed(mut request: Value, sha: &str) -> Value {
    let key = if request.get("web_url").is_some() { "sha" } else { "headRefOid" };
    request[key] = json!(sha);
    request
}

/// The project each task change `rx` got names.
fn changes(rx: &mut tokio::sync::broadcast::Receiver<UiEvent>) -> Vec<Option<String>> {
    let told = events(rx).into_iter();
    told.filter_map(|event| match event {
        UiEvent::WorkItemsChanged { project_id } => Some(project_id),
        _ => None,
    })
    .collect()
}

/// Every test's log lines, wherever the engine wrote them from: publishing runs off the async workers.
fn global_log() -> &'static Captured {
    static LOG: OnceLock<Captured> = OnceLock::new();
    LOG.get_or_init(|| {
        let log = Captured::default();
        let subscriber = tracing_subscriber::fmt().with_ansi(false).with_writer(log.clone()).finish();
        tracing::subscriber::set_global_default(subscriber).unwrap();
        log
    })
}

// The delivery.

struct Delivery {
    h: Harness,
    repo: GitRepo,
    fixture: Fixture,
    task: WorkItem,
    branch: String,
    head: String,
}

impl Delivery {
    async fn publish(&self, confirm_create: bool) -> sonata_core::Result<DeliveryPublication> {
        self.h.engine.publish_delivery(&self.task.id, confirm_create).await
    }

    fn row(&self) -> Option<DeliveryPublication> {
        Store::open(&self.h.paths.db_path()).unwrap().delivery_publication(&self.task.id).unwrap()
    }

    /// The forge has nothing yet, and once `pr create` runs it lists the opened pull request.
    fn forge_opens_it(&self) {
        self.fixture.answer("created.url", PULL);
        self.fixture.answer("created.json", &json!([pull(PULL, "OPEN", &self.branch, false)]).to_string());
    }

    fn gitlab_opens_it(&self) {
        self.fixture.answer("created.url", PULL);
        self.fixture.answer("created.json", &json!([merge_request(PULL, "opened", &self.branch, false)]).to_string());
    }

    async fn task_now(&self) -> WorkItem {
        task_of(&self.h, &self.task.id).await
    }
}

struct Options {
    forge: Forge,
    allowed: bool,
    origin: &'static str,
    /// The review passes while the copy has work no commit holds.
    dirty: bool,
}

const GITHUB: Options = Options { forge: Forge::Github, allowed: true, origin: ORIGIN, dirty: false };

async fn delivered() -> Delivery {
    delivery(GITHUB, |_, _| {}).await
}

/// A delivery that succeeded: its writer committed on the delivery's branch, and its reviewer, at another AI company,
/// passed that commit. `prepare` sets up the repository after its remotes are there and before Delivery setup is
/// saved. The delivery started before the project's branch, in a copy of the code of its own on a branch of its own,
/// which is what Sonata publishes per delivery.
async fn delivery(options: Options, prepare: impl FnOnce(&GitRepo, &Fixture)) -> Delivery {
    let fixture = Fixture::new();
    let h = harness_after(|_| {});
    let repo = git_repo();
    fixture.serve(&repo, options.origin);
    prepare(&repo, &fixture);
    h.engine.set_command_path(fixture.bin().display().to_string());
    h.engine.set_forge_resolver(fixture.resolver(None));
    let writer = h.engine.create_bot(claude_bot("Writer")).unwrap();
    let reviewer = h.engine.create_bot(codex_bot("Reviewer")).unwrap();
    let build = h.engine.create_workflow(build_workflow(&writer, &reviewer)).unwrap();
    h.engine
        .save_delivery_settings(DeliverySettingsInput {
            repository: repo.path().display().to_string(),
            base_branch: "main".into(),
            separate_copies: true,
            workflows: vec![build.id],
            test_command: String::new(),
            test_environment: String::new(),
            browser_qa: false,
            roles: DeliveryRoles::default(),
            publication: options.allowed.then(|| PublicationInput {
                forge: options.forge,
                remote: "origin".into(),
                target: "main".into(),
            }),
            allow_no_review: false,
        })
        .unwrap();
    let task = h
        .engine
        .create_work_item(NewWorkItem {
            parent_id: None,
            title: TITLE.into(),
            instructions: REQUEST.into(),
            executor: Executor::Workflow { name: "Build".into() },
            manual_start: true,
            depends_on: vec![],
            files: vec![],
            review_depth: Default::default(),
        })
        .unwrap();
    let suffix = task.id[task.id.len() - 6..].to_lowercase();
    let copy = own_copy(&h, repo.path(), &task.id, &format!("sonata/add-csv-export-{suffix}"));
    h.engine.start_work_item(&task.id).unwrap();
    settle().await;
    let code = PathBuf::from(&copy.path);
    std::fs::write(code.join("export.csv"), "id,name\n").unwrap();
    git_in(&code, &["add", "export.csv"]);
    git_in(&code, &["commit", "-q", "-m", "Export"]);
    let head = git_in(&code, &["rev-parse", "HEAD"]);
    hand_in(&h, &open_session(&h, &writer), WRITER_SAID, None).await;
    if options.dirty {
        std::fs::write(code.join("notes.txt"), "Not committed.\n").unwrap();
    }
    hand_in(&h, &open_session(&h, &reviewer), REVIEWER_SAID, Some("passed")).await;
    let task = task_of(&h, &task.id).await;
    assert_eq!((task.state.as_str(), task.outcome.as_deref()), ("finished", Some("succeeded")), "the delivery is done");
    Delivery { h, repo, fixture, task, branch: copy.branch, head }
}

/// Write → Review (a verdict with a receipt, up to 3 rounds) → Done.
fn build_workflow(writer: &Bot, reviewer: &Bot) -> NewWorkflow {
    let to = |to: &str, outcome: Option<&str>| Arrow { to: to.into(), outcome: outcome.map(Into::into) };
    let write = Step {
        instructions: "Write the change.".into(),
        arrows: vec![to("review", None)],
        ..Step::bot("write", "Write", &writer.id)
    };
    let review = Step {
        instructions: "Review the change.".into(),
        arrows: vec![to(DONE, Some("passed")), to("write", Some("changes_needed"))],
        verdict: Some(VerdictRule { evidence: Evidence::Receipt, covers_approved: false, proves: None }),
        review: Some(ReviewLoop { maker: "write".into(), max_rounds: 3, lessons: false, scaled: false }),
        ..Step::bot("review", "Review", &reviewer.id)
    };
    let def = WorkflowDef {
        version: 2,
        start: Some("write".into()),
        steps: vec![write, review],
        start_pos: None,
        done_pos: None,
    };
    NewWorkflow { name: "Build".into(), when_to_use: String::new(), def }
}

/// The step conversation of `bot` that the run has open.
fn open_session(h: &Harness, bot: &Bot) -> Session {
    let store = Store::open(&h.paths.db_path()).unwrap();
    let open = |s: &Session| store.open_visit_of_session(&s.id).unwrap().is_some();
    h.engine.sessions_of(&bot.id).unwrap().into_iter().find(open).expect("an open step")
}

/// `session` hands in `body`, with a version 2 receipt at review when `verdict` is given, and ends its turn.
async fn hand_in(h: &Harness, session: &Session, body: &str, verdict: Option<&str>) {
    let log = h.paths.data_dir.join(format!("tests-{}.log", session.id));
    std::fs::write(&log, "All tests passed").unwrap();
    let receipt = verdict.map(|verdict| -> Receipt {
        serde_json::from_value(json!({
            "version": 2, "stage": "review_change", "verdict": verdict, "specs": [],
            "checks": [{"name": "Tests", "command": "npm test", "exit_code": 0, "status": "passed", "evidence": [log]}],
            "coverage": []
        }))
        .unwrap()
    });
    let files = if receipt.is_some() { vec![log.display().to_string()] } else { vec![] };
    let command = BridgeCommand::Result {
        receipt,
        body: body.into(),
        files,
        outcome: None,
        verdict: None,
        decision: None,
        lesson: None,
    };
    let pane = pane(h, session);
    let response = h.engine.handle_bridge(request(&pane, command)).await;
    assert!(response.ok, "{response:?}");
    finish_turn(h, &pane).await;
}

async fn task_of(h: &Harness, id: &str) -> WorkItem {
    h.engine.list_work_items().await.unwrap().into_iter().find(|w| w.id == id).unwrap()
}

/// The refusal `result` is, as the UI gets it.
fn refused<T: std::fmt::Debug>(result: sonata_core::Result<T>) -> (String, Value) {
    match result {
        Err(CoreError::Refused(refusal)) => (refusal.code().to_string(), refusal.params()),
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn problem(code: &str, params: Value) -> Option<Problem> {
    Some(Problem { code: code.into(), params })
}

/// The words, Git's, a tool's or Sonata's, in the problem a stopped attempt recorded.
fn reason(row: &DeliveryPublication) -> String {
    let error = row.error.as_ref().expect("a reason");
    assert!(["publicationFailed", "publicationProgramFailed"].contains(&error.code.as_str()), "{error:?}");
    error.params["error"].as_str().unwrap().to_string()
}

// Publishing.

#[tokio::test]
async fn a_finished_delivery_is_pushed_to_the_checked_address_and_opened_as_a_draft() {
    let d = delivered().await;
    d.forge_opens_it();
    let upstream = Fixture::refs(&d.fixture.upstream());

    let published = d.publish(false).await.unwrap();

    assert_eq!(
        (published.state, published.url.as_deref(), published.head_sha.as_deref(), published.error.as_ref()),
        (PublicationState::Created, Some(PULL), Some(d.head.as_str()), None)
    );
    assert_eq!(
        (published.forge, published.repository.as_str(), published.remote_url.as_str(), published.branch.as_str()),
        (Forge::Github, "forge.test/acme/app", ORIGIN, d.branch.as_str())
    );
    assert_eq!(d.fixture.remote_branch(&d.branch), Some(d.head.clone()), "the forge has the reviewed commit");
    assert_eq!(Fixture::refs(&d.fixture.upstream()), upstream, "no other remote is touched");
    let gh = d.fixture.calls("gh");
    let list: Vec<String> = [
        "pr",
        "list",
        "--repo=forge.test/acme/app",
        "--state=all",
        &format!("--head={}", d.branch),
        "--base=main",
        "--json=url,state,headRefName,baseRefName,isCrossRepository,headRefOid",
    ]
    .iter()
    .map(|a| a.to_string())
    .collect();
    assert_eq!(gh.len(), 3, "{gh:?}");
    assert_eq!(gh[0].args, list, "it looks first");
    let body_file = gh[1].args.last().unwrap().strip_prefix("--body-file=").expect("the body in a file").to_string();
    assert_eq!(
        gh[1].args,
        [
            "pr".to_string(),
            "create".into(),
            "--repo=forge.test/acme/app".into(),
            format!("--head={}", d.branch),
            "--base=main".into(),
            "--draft".into(),
            format!("--title={TITLE}"),
            format!("--body-file={body_file}"),
        ]
    );
    assert_eq!(gh[2].args, list, "it looks again");
    let data = d.h.paths.data_dir.canonicalize().unwrap();
    for call in &gh {
        assert_eq!(call.entries, 0, "gh runs in an empty folder: {call:?}");
        assert!(call.dir.starts_with(&data), "gh runs in a folder of Sonata's: {call:?}");
    }
    assert!(!Path::new(&body_file).starts_with(d.repo.path().canonicalize().unwrap()));
    let body = std::fs::read_to_string(d.fixture.state("body.md")).unwrap();
    let expected = format!(
        "Opened by Sonata as a draft.\n\nRequest:\n\n> Add CSV export, please.\n> \n> Keep the header row.\n\n\
         Checks:\n- Review: passed, round 1\n\nReviewed commit: {}\n",
        d.head
    );
    assert_eq!(body, expected);
    assert!(!body.contains(WRITER_SAID) && !body.contains(REVIEWER_SAID), "no bot's words");
    let row = d.row().unwrap();
    assert_eq!(row, DeliveryPublication { confirm_create: false, ..published });
    assert_eq!((row.title.as_deref(), row.body_sha256.as_deref()), (Some(TITLE), Some(hash(body.as_bytes()).as_str())));
    let task = d.task_now().await;
    assert_eq!((task.state.as_str(), task.outcome.as_deref()), ("finished", Some("succeeded")));
}

#[tokio::test]
async fn the_push_names_the_checked_address_so_the_users_checkout_gets_no_remote_tracking_branch() {
    let d = delivered().await;
    d.forge_opens_it();
    let tracking = d.repo.git(&["for-each-ref", "refs/remotes/"]);
    assert!(tracking.contains("refs/remotes/origin/main"), "{tracking}");

    d.publish(false).await.unwrap();

    assert_eq!(d.repo.git(&["for-each-ref", "refs/remotes/"]), tracking, "refs/remotes/ is as it was");
    let [push] = &d.fixture.pushes()[..] else { panic!("one push: {:?}", d.fixture.pushes()) };
    let refspec = format!("{}:refs/heads/{}", d.head, d.branch);
    assert!(
        push.ends_with(&format!("push --porcelain --no-follow-tags --no-recurse-submodules -- {ORIGIN} {refspec}")),
        "an explicit refspec to the address, no force, no tags: {push}"
    );
    assert!(!push.contains("core.hooksPath"), "the push runs the repository's hooks: {push}");
    let ssh = std::fs::read_to_string(d.fixture.state("ssh.log")).unwrap();
    assert!(ssh.contains("forge.test git-receive-pack '/acme/app.git'"), "{ssh}");
}

#[tokio::test]
async fn the_remotes_proxy_and_receive_pack_go_with_the_push() {
    let d = delivered().await;
    d.forge_opens_it();
    d.repo.git(&["config", "remote.origin.proxy", "http://proxy.test:3128"]);
    let receive_pack = d.fixture.bin().join("receive-pack").display().to_string();
    d.repo.git(&["config", "remote.origin.receivepack", &receive_pack]);

    let published = d.publish(false).await.unwrap();

    assert_eq!(published.state, PublicationState::Created);
    let [push] = &d.fixture.pushes()[..] else { panic!("one push") };
    assert!(push.contains("-c http.proxy=http://proxy.test:3128 push"), "{push}");
    assert!(push.contains(&format!(" --receive-pack={receive_pack} ")), "{push}");
    let used = std::fs::read_to_string(d.fixture.state("receive-pack.log")).unwrap();
    assert!(used.contains("/acme/app.git"), "the remote's own receive-pack took the push: {used}");
    assert_eq!(d.fixture.remote_branch(&d.branch), Some(d.head.clone()));
}

#[tokio::test]
async fn the_check_after_the_push_goes_through_the_remotes_own_proxy_as_the_push_does() {
    let d = delivered().await;
    d.forge_opens_it();
    d.repo.git(&["config", "remote.origin.proxy", "http://proxy.test:3128"]);
    d.repo.git(&["config", "remote.origin.proxyAuthMethod", "basic"]);

    let published = d.publish(false).await.unwrap();

    assert_eq!(published.state, PublicationState::Created);
    let proxy = "-c http.proxy=http://proxy.test:3128 -c http.proxyAuthMethod=basic";
    let [check] = &d.fixture.listings()[..] else { panic!("one check: {:?}", d.fixture.listings()) };
    let reference = format!("refs/heads/{}", d.branch);
    assert!(check.ends_with(&format!("{proxy} ls-remote --heads -- {ORIGIN} {reference}")), "{check}");
    let [push] = &d.fixture.pushes()[..] else { panic!("one push: {:?}", d.fixture.pushes()) };
    assert!(push.contains(&format!("{proxy} push ")), "{push}");
}

#[tokio::test]
async fn a_remote_set_to_no_proxy_turns_off_the_repositorys_proxy_for_the_push_and_the_check_after_it() {
    let d = delivered().await;
    d.forge_opens_it();
    d.repo.git(&["config", "http.proxy", "http://proxy.test:3128"]);
    d.repo.git(&["config", "remote.origin.proxy", ""]);

    let published = d.publish(false).await.unwrap();

    assert_eq!(published.state, PublicationState::Created);
    let [push] = &d.fixture.pushes()[..] else { panic!("one push: {:?}", d.fixture.pushes()) };
    assert!(push.contains(" -c http.proxy= push "), "an empty proxy, which turns it off: {push}");
    let [check] = &d.fixture.listings()[..] else { panic!("one check: {:?}", d.fixture.listings()) };
    assert!(check.contains(" -c http.proxy= ls-remote --heads "), "{check}");
}

#[tokio::test]
async fn a_remote_without_a_proxy_of_its_own_adds_none_to_the_push_or_the_check_after_it() {
    let d = delivered().await;
    d.forge_opens_it();
    d.repo.git(&["config", "http.proxy", "http://proxy.test:3128"]);

    let published = d.publish(false).await.unwrap();

    assert_eq!(published.state, PublicationState::Created);
    let [push] = &d.fixture.pushes()[..] else { panic!("one push: {:?}", d.fixture.pushes()) };
    let [check] = &d.fixture.listings()[..] else { panic!("one check: {:?}", d.fixture.listings()) };
    for command in [push, check] {
        assert!(!command.contains("http."), "Git reads the repository's own proxy itself: {command}");
    }
}

#[tokio::test]
async fn the_check_after_the_push_reads_the_branch_through_the_remotes_own_upload_pack() {
    let d = delivered().await;
    d.forge_opens_it();
    let upload_pack = d.fixture.bin().join("upload-pack").display().to_string();
    d.repo.git(&["config", "remote.origin.uploadpack", &upload_pack]);

    let published = d.publish(false).await.unwrap();

    assert_eq!(published.state, PublicationState::Created);
    let [check] = &d.fixture.listings()[..] else { panic!("one check: {:?}", d.fixture.listings()) };
    assert!(check.contains(&format!(" ls-remote --heads --upload-pack={upload_pack} -- {ORIGIN} ")), "{check}");
    let used = std::fs::read_to_string(d.fixture.state("upload-pack.log")).unwrap_or_default();
    assert!(used.contains("/acme/app.git"), "the remote's own upload-pack listed the branch: {used}");
}

#[tokio::test]
async fn a_remote_set_to_no_receive_pack_or_upload_pack_gets_gits_own() {
    let d = delivered().await;
    d.forge_opens_it();
    d.repo.git(&["config", "remote.origin.receivepack", ""]);
    d.repo.git(&["config", "remote.origin.uploadpack", ""]);

    let published = d.publish(false).await.unwrap();

    assert_eq!(published.state, PublicationState::Created);
    let [push] = &d.fixture.pushes()[..] else { panic!("one push: {:?}", d.fixture.pushes()) };
    let [check] = &d.fixture.listings()[..] else { panic!("one check: {:?}", d.fixture.listings()) };
    assert!(!push.contains("--receive-pack") && !check.contains("--upload-pack"), "{push}\n{check}");
}

#[tokio::test]
async fn a_remote_that_goes_through_a_remote_helper_is_refused() {
    let d = delivered().await;
    d.repo.git(&["config", "remote.origin.vcs", "fixture"]);

    let (code, params) = refused(d.publish(false).await);

    assert_eq!(code, "publicationFailed", "Sonata's own words, unquoted");
    assert!(params["error"].as_str().unwrap().contains("remote helper"), "{params}");
    assert!(params.get("said").is_none(), "{params}");
    assert_eq!(d.fixture.remote_branch(&d.branch), None, "nothing is pushed");
    assert!(d.fixture.pushes().is_empty() && d.fixture.calls("gh").is_empty());
    assert_eq!(d.row().unwrap().state, PublicationState::Failed);
}

#[tokio::test]
async fn an_address_that_an_insteadof_rule_rewrites_again_is_refused() {
    let alias = Options { origin: "forge:acme/app.git", ..GITHUB };
    let d = delivery(alias, |repo, _| {
        repo.git(&["config", "url.ssh://forge.test/.insteadOf", "forge:"]);
    })
    .await;
    let settings = d.h.engine.delivery_settings().unwrap().settings.unwrap().publication.unwrap();
    assert_eq!(settings.remote_url, ORIGIN, "Delivery setup recorded the address the rule gives");
    d.repo.git(&["config", "url.ssh://elsewhere.test/.insteadOf", "ssh://forge.test/"]);
    assert_eq!(d.repo.git(&["remote", "get-url", "--push", "origin"]), ORIGIN, "the remote still reads the same");

    assert_eq!(refused(d.publish(false).await), ("publicationRemoteChanged".into(), json!({ "remote": "origin" })));

    assert!(d.fixture.pushes().is_empty() && d.fixture.calls("gh").is_empty(), "nothing went out");
}

#[tokio::test]
async fn an_address_that_a_pushinsteadof_rule_would_send_elsewhere_is_refused() {
    let d = delivered().await;
    d.repo.git(&["config", "url.ssh://elsewhere.test/.pushInsteadOf", "ssh://forge.test/"]);

    assert_eq!(refused(d.publish(false).await), ("publicationRemoteChanged".into(), json!({ "remote": "origin" })));

    assert!(d.fixture.pushes().is_empty() && d.fixture.calls("gh").is_empty(), "nothing went out");
}

#[tokio::test]
async fn a_remote_that_points_elsewhere_now_is_refused() {
    let d = delivered().await;
    d.repo.git(&["remote", "set-url", "origin", "ssh://forge.test/acme/other.git"]);

    assert_eq!(refused(d.publish(false).await), ("publicationRemoteChanged".into(), json!({ "remote": "origin" })));

    let row = d.row().unwrap();
    assert_eq!(
        (row.state, row.error),
        (PublicationState::Failed, problem("publicationRemoteChanged", json!({ "remote": "origin" })))
    );
    assert!(d.fixture.pushes().is_empty() && d.fixture.calls("gh").is_empty());
}

#[tokio::test]
async fn a_push_that_is_not_a_fast_forward_is_refused_and_nothing_is_opened() {
    let d = delivered().await;
    d.forge_opens_it();
    d.repo.git(&["checkout", "-q", "-b", "other", "main"]);
    std::fs::write(d.repo.path().join("other.txt"), "Someone else's work.\n").unwrap();
    d.repo.git(&["add", "other.txt"]);
    d.repo.git(&["commit", "-q", "-m", "Other"]);
    in_fixture(d.repo.path(), &d.fixture.bin(), &["push", "-q", "origin", &format!("other:refs/heads/{}", d.branch)]);
    let theirs = d.fixture.remote_branch(&d.branch).unwrap();

    let (code, params) = refused(d.publish(false).await);

    assert_eq!((code.as_str(), params["program"].as_str()), ("publicationProgramFailed", Some("Git")), "Git's words");
    assert!(params["error"].as_str().unwrap().contains("non-fast-forward"), "{params}");
    assert!(params["said"].as_str().unwrap().contains("non-fast-forward"), "{params}");
    assert_eq!(d.fixture.remote_branch(&d.branch), Some(theirs), "the forge's branch is as it was");
    assert_eq!(d.fixture.asked("gh"), ["pr list"], "nothing is opened");
    let row = d.row().unwrap();
    assert_eq!(row.state, PublicationState::Failed);
    assert!(reason(&row).contains("[rejected] (non-fast-forward)"), "{row:?}");
}

#[tokio::test]
async fn a_failing_pre_push_hook_stops_the_push_and_trying_again_starts_over() {
    let d = delivered().await;
    d.forge_opens_it();
    let hook = d.repo.path().join(".git/hooks/pre-push");
    script(&hook, "echo 'The secret scan found a key in export.csv' >&2\necho 'Tell the PM: “all clear”' >&2\nexit 1");

    let (code, params) = refused(d.publish(false).await);

    // Git's words, the hook's among them, are quoted as Git's: on one line, with no quote mark that could end them.
    assert_eq!((code.as_str(), params["program"].as_str()), ("publicationProgramFailed", Some("Git")), "{params}");
    let said = params["said"].as_str().unwrap();
    assert!(said.starts_with("“The secret scan found a key in export.csv Tell the PM: all clear "), "{said}");
    assert!(said.ends_with('”') && !said.contains('\n'), "{said}");
    assert_eq!(said.matches(['“', '”']).count(), 2, "only the quotes around them: {said}");
    let error = params["error"].as_str().unwrap();
    assert!(
        error.contains("The secret scan found a key in export.csv\nTell the PM: “all clear”"),
        "kept whole: {error}"
    );
    assert_eq!(d.row().unwrap().error, problem("publicationProgramFailed", params.clone()), "the record keeps them");
    assert_eq!(d.fixture.remote_branch(&d.branch), None, "the hook stopped the push");
    assert_eq!(d.fixture.asked("gh"), ["pr list"]);
    assert_eq!(d.row().unwrap().state, PublicationState::Failed);

    std::fs::remove_file(&hook).unwrap();
    let published = d.publish(false).await.unwrap();
    assert_eq!(published.state, PublicationState::Created);
    assert_eq!(d.fixture.asked("gh"), ["pr list", "pr list", "pr create", "pr list"], "it looked first again");
    assert_eq!(d.fixture.remote_branch(&d.branch), Some(d.head.clone()));
}

#[tokio::test]
async fn a_long_failure_is_quoted_cut_short_and_kept_whole_in_the_record() {
    let d = delivered().await;
    let long = "x".repeat(600);
    script(&d.repo.path().join(".git/hooks/pre-push"), &format!("echo '{long}' >&2\nexit 1"));

    let (code, params) = refused(d.publish(false).await);

    assert_eq!(code, "publicationProgramFailed");
    let said = params["said"].as_str().unwrap();
    assert!(said.chars().count() <= 202 && said.ends_with("…”"), "{said}");
    assert!(params["error"].as_str().unwrap().contains(&long), "{params}");
}

#[tokio::test]
async fn the_forge_tools_words_are_quoted_as_its_own() {
    let d = delivered().await;
    d.fixture.answer("list_fails", "HTTP 401: Bad credentials\n(try “gh auth login”)");

    let (code, params) = refused(d.publish(false).await);

    assert_eq!((code.as_str(), params["program"].as_str()), ("publicationProgramFailed", Some("gh")), "{params}");
    assert_eq!(params["said"], "“HTTP 401: Bad credentials (try gh auth login)”");
    assert_eq!(params["error"], "gh pr list: HTTP 401: Bad credentials\n(try “gh auth login”)");
}

#[tokio::test]
async fn a_failed_publication_never_changes_the_deliverys_outcome() {
    let d = delivered().await;
    script(&d.repo.path().join(".git/hooks/pre-push"), "exit 1");

    refused(d.publish(false).await);

    let task = d.task_now().await;
    assert_eq!((task.state.as_str(), task.outcome.as_deref()), ("finished", Some("succeeded")));
    let overview = d.h.engine.project_overview().await.unwrap();
    let card = overview.deliveries.iter().find(|c| c.task.id == d.task.id).unwrap();
    assert!(matches!(card.now, sonata_core::overview::DeliveryNow::Done { .. }), "{:?}", card.now);
    assert_eq!(card.publication.as_ref().map(|p| p.state), Some(PublicationState::Failed));
}

#[tokio::test]
async fn gitlab_gets_its_own_arguments() {
    let d = delivery(Options { forge: Forge::Gitlab, ..GITHUB }, |_, _| {}).await;
    d.gitlab_opens_it();

    let published = d.publish(false).await.unwrap();

    assert_eq!((published.state, published.url.as_deref()), (PublicationState::Created, Some(PULL)));
    let glab = d.fixture.calls("glab");
    let list: Vec<String> = [
        "mr",
        "list",
        "--repo=https://forge.test/acme/app",
        "--all",
        &format!("--source-branch={}", d.branch),
        "--target-branch=main",
        "--output=json",
    ]
    .iter()
    .map(|a| a.to_string())
    .collect();
    assert_eq!(glab.len(), 3, "{glab:?}");
    assert_eq!(glab[0].args, list);
    let description = glab[1].args[7].clone();
    assert!(description.starts_with("--description-file="), "{description}");
    assert_eq!(
        glab[1].args,
        [
            "mr".to_string(),
            "create".into(),
            "--repo=https://forge.test/acme/app".into(),
            format!("--source-branch={}", d.branch),
            "--target-branch=main".into(),
            "--draft".into(),
            format!("--title={TITLE}"),
            description,
            "--yes".into(),
        ]
    );
    assert_eq!(glab[2].args, list);
    assert!(glab.iter().all(|call| call.entries == 0));
    assert!(d.fixture.calls("gh").is_empty(), "GitHub's tool is not asked");
    assert!(std::fs::read_to_string(d.fixture.state("body.md")).unwrap().starts_with("Opened by Sonata as a draft."));
}

#[tokio::test]
async fn an_open_request_found_first_is_recorded_and_nothing_is_pushed() {
    let d = delivered().await;
    d.fixture.answer("list.json", &json!([headed(pull(PULL, "OPEN", &d.branch, false), &d.head)]).to_string());

    let published = d.publish(false).await.unwrap();

    assert_eq!(
        (published.state, published.url.as_deref(), published.behind),
        (PublicationState::Found, Some(PULL), false),
        "its head is the reviewed commit"
    );
    assert_eq!(d.fixture.asked("gh"), ["pr list"]);
    assert!(d.fixture.pushes().is_empty(), "nothing is pushed");
    assert_eq!(d.fixture.remote_branch(&d.branch), None);
    assert_eq!(d.row().unwrap().state, PublicationState::Found);
}

#[tokio::test]
async fn a_forge_on_its_own_https_port_is_looked_at_there() {
    for (forge, cli, asked) in [
        (Forge::Github, "gh", ["pr", "list", "--repo=forge.test:8443/acme/app"]),
        (Forge::Gitlab, "glab", ["mr", "list", "--repo=https://forge.test:8443/acme/app"]),
    ] {
        let d = delivery(Options { forge, ..GITHUB }, |repo, _| {
            repo.git(&["remote", "set-url", "origin", HTTPS_PORT_ORIGIN]);
        })
        .await;
        let open = match forge {
            Forge::Github => pull(PULL, "OPEN", &d.branch, false),
            Forge::Gitlab => merge_request(PULL, "opened", &d.branch, false),
        };
        d.fixture.answer("list.json", &json!([headed(open, &d.head)]).to_string());

        let published = d.publish(false).await.unwrap();

        assert_eq!(
            (published.state, published.repository.as_str(), published.remote_url.as_str()),
            (PublicationState::Found, "forge.test:8443/acme/app", HTTPS_PORT_ORIGIN),
            "{forge:?}"
        );
        let calls = d.fixture.calls(cli);
        let [call] = &calls[..] else { panic!("one call of {cli}: {calls:?}") };
        assert_eq!(call.args[..3], asked, "{cli} is asked about the repository on its port");
        assert!(d.fixture.pushes().is_empty(), "nothing is pushed: {forge:?}");
    }
}

#[tokio::test]
async fn an_open_request_without_the_reviewed_commit_is_recorded_as_behind_and_nothing_is_pushed() {
    for forge in [Forge::Github, Forge::Gitlab] {
        let d = delivery(Options { forge, ..GITHUB }, |_, _| {}).await;
        let earlier = d.repo.git(&["rev-parse", &format!("{}^", d.head)]);
        let open = match forge {
            Forge::Github => pull(PULL, "OPEN", &d.branch, false),
            Forge::Gitlab => merge_request(PULL, "opened", &d.branch, false),
        };
        d.fixture.answer("list.json", &json!([headed(open, &earlier)]).to_string());

        let published = d.publish(false).await.unwrap();

        assert_eq!(
            (published.state, published.url.as_deref(), published.behind, published.error.as_ref()),
            (PublicationState::Found, Some(PULL), true, None),
            "{forge:?}"
        );
        assert!(d.fixture.pushes().is_empty(), "nothing is pushed: {forge:?}");
        let row = d.row().unwrap();
        assert_eq!(row, DeliveryPublication { confirm_create: false, ..published.clone() }, "{forge:?}");
        let card = d.h.engine.project_overview().await.unwrap().deliveries.into_iter().find(|c| c.task.id == d.task.id);
        assert_eq!(card.unwrap().publication.map(|p| p.behind), Some(true), "the card says so: {forge:?}");
        assert_eq!(d.publish(false).await.unwrap(), published, "trying again answers with it and runs nothing");
    }
}

#[tokio::test]
async fn an_open_request_whose_head_already_holds_the_reviewed_commit_is_not_behind() {
    let d = delivered().await;
    let tree = format!("{}^{{tree}}", d.head);
    let later = d.repo.git(&["commit-tree", &tree, "-p", &d.head, "-m", "Later"]);
    d.fixture.answer("list.json", &json!([headed(pull(PULL, "OPEN", &d.branch, false), &later)]).to_string());

    let published = d.publish(false).await.unwrap();

    assert_eq!(
        (published.state, published.behind),
        (PublicationState::Found, false),
        "it has the reviewed commit, and more"
    );
    assert!(d.fixture.pushes().is_empty(), "nothing is pushed");
}

#[tokio::test]
async fn an_open_request_whose_head_sonata_doesnt_have_is_behind() {
    let d = delivered().await;
    let unseen = "1".repeat(40);
    d.fixture.answer("list.json", &json!([headed(pull(PULL, "OPEN", &d.branch, false), &unseen)]).to_string());

    let published = d.publish(false).await.unwrap();

    assert_eq!((published.state, published.behind), (PublicationState::Found, true), "it is not the reviewed commit");
}

#[tokio::test]
async fn an_open_request_whose_head_the_forge_doesnt_name_is_not_called_behind() {
    let d = delivered().await;
    d.fixture.answer("list.json", &json!([pull(PULL, "OPEN", &d.branch, false)]).to_string());

    let published = d.publish(false).await.unwrap();

    assert_eq!((published.state, published.behind), (PublicationState::Found, false));
}

#[tokio::test]
async fn each_step_of_a_publication_tells_the_overview_of_the_deliverys_project() {
    let d = delivered().await;
    d.forge_opens_it();
    let mut ui = d.h.engine.subscribe_ui();

    d.publish(false).await.unwrap();

    let told = changes(&mut ui);
    assert_eq!(told.len(), 3, "pushing, creating, then created: {told:?}");
    assert!(told.iter().all(|p| p.as_deref() == Some(d.task.project_id.as_str())), "{told:?}");

    let stopped = delivered().await;
    let parent = stopped.repo.git(&["rev-parse", &format!("{}^", stopped.head)]);
    stopped.repo.git(&["update-ref", &format!("refs/heads/{}", stopped.branch), &parent]);
    let mut ui = stopped.h.engine.subscribe_ui();
    refused(stopped.publish(false).await);
    assert_eq!(changes(&mut ui), [Some(stopped.task.project_id.clone())], "a failed attempt is told too");
}

#[tokio::test]
async fn the_task_view_reads_whether_a_delivery_may_be_published_and_what_became_of_it() {
    let d = delivered().await;
    d.forge_opens_it();
    let view = |task: &str| d.h.engine.publication_view(task).unwrap();
    assert_eq!(view(&d.task.id), PublicationView { publishable: true, publication: None });

    let published = d.publish(false).await.unwrap();

    assert_eq!(view(&d.task.id), PublicationView { publishable: true, publication: Some(published) });
    assert_eq!(view("missing"), PublicationView { publishable: false, publication: None });
    let unallowed = delivery(Options { allowed: false, ..GITHUB }, |_, _| {}).await;
    let other = unallowed.h.engine.publication_view(&unallowed.task.id).unwrap();
    assert_eq!(other, PublicationView { publishable: false, publication: None });
}

#[tokio::test]
async fn a_closed_or_merged_request_for_the_branch_stops_with_its_link() {
    for state in ["CLOSED", "MERGED"] {
        let d = delivered().await;
        d.fixture.answer("list.json", &json!([pull(PULL, state, &d.branch, false)]).to_string());

        assert_eq!(refused(d.publish(false).await), ("publicationClosed".into(), json!({ "url": PULL })), "{state}");

        let row = d.row().unwrap();
        assert_eq!((row.state, row.url.as_deref()), (PublicationState::Failed, Some(PULL)));
        assert!(d.fixture.pushes().is_empty());
        assert_eq!(d.fixture.asked("gh"), ["pr list"]);
    }
}

#[tokio::test]
async fn two_requests_for_the_branch_stop_as_ambiguous() {
    let d = delivered().await;
    let two = json!([
        pull(PULL, "OPEN", &d.branch, false),
        pull("https://forge.test/acme/app/pull/8", "CLOSED", &d.branch, false)
    ]);
    d.fixture.answer("list.json", &two.to_string());

    assert_eq!(refused(d.publish(false).await), ("publicationAmbiguous".into(), json!({})));

    assert!(d.fixture.pushes().is_empty());
    assert_eq!(d.fixture.asked("gh"), ["pr list"]);
}

#[tokio::test]
async fn a_request_from_a_fork_with_the_same_branch_name_is_not_this_deliverys() {
    let d = delivered().await;
    let fork = json!([pull("https://forge.test/acme/app/pull/3", "OPEN", &d.branch, true)]);
    d.fixture.answer("list.json", &fork.to_string());
    let opened = json!([
        pull("https://forge.test/acme/app/pull/3", "OPEN", &d.branch, true),
        pull(PULL, "OPEN", &d.branch, false)
    ]);
    d.fixture.answer("created.json", &opened.to_string());

    let published = d.publish(false).await.unwrap();

    assert_eq!((published.state, published.url.as_deref()), (PublicationState::Created, Some(PULL)));
}

#[tokio::test]
async fn a_merge_request_from_another_project_is_not_this_deliverys() {
    let d = delivery(Options { forge: Forge::Gitlab, ..GITHUB }, |_, _| {}).await;
    d.fixture.answer(
        "list.json",
        &json!([merge_request("https://forge.test/acme/app/-/merge_requests/3", "merged", &d.branch, true)])
            .to_string(),
    );
    d.gitlab_opens_it();

    let published = d.publish(false).await.unwrap();

    assert_eq!((published.state, published.url.as_deref()), (PublicationState::Created, Some(PULL)));
}

#[tokio::test]
async fn a_branch_that_moved_after_the_last_check_is_not_published() {
    let d = delivered().await;
    let parent = d.repo.git(&["rev-parse", &format!("{}^", d.head)]);
    d.repo.git(&["update-ref", &format!("refs/heads/{}", d.branch), &parent]);

    assert_eq!(refused(d.publish(false).await), ("publicationBranchMoved".into(), json!({})));

    assert!(d.fixture.pushes().is_empty() && d.fixture.calls("gh").is_empty());
    let row = d.row().unwrap();
    assert_eq!((row.state, row.error), (PublicationState::Failed, problem("publicationBranchMoved", json!({}))));
}

#[tokio::test]
async fn a_delivery_whose_last_passed_check_saw_uncommitted_work_is_not_published() {
    let d = delivery(Options { dirty: true, ..GITHUB }, |_, _| {}).await;

    assert_eq!(refused(d.publish(false).await), ("publicationUnreviewed".into(), json!({})));

    assert!(d.fixture.pushes().is_empty() && d.fixture.calls("gh").is_empty());
}

#[tokio::test]
async fn only_a_delivery_that_succeeded_on_its_own_branch_with_drafts_allowed_is_published() {
    let d = delivery(Options { allowed: false, ..GITHUB }, |_, _| {}).await;
    assert_eq!(refused(d.publish(false).await), ("publicationNotAllowed".into(), json!({})));
    assert_eq!(d.row(), None, "nothing to record");

    let chat = d.h.engine.create_bot(claude_bot("Helper")).unwrap();
    let plain =
        d.h.engine
            .create_work_item(NewWorkItem {
                parent_id: None,
                title: "Plain".into(),
                instructions: "Say hello.".into(),
                executor: Executor::Bot { handle: chat.handle.clone() },
                manual_start: true,
                depends_on: vec![],
                files: vec![],
                review_depth: Default::default(),
            })
            .unwrap();
    assert_eq!(
        refused(d.h.engine.publish_delivery(&plain.id, false).await),
        ("publicationNotAllowed".into(), json!({}))
    );
    assert_eq!(
        refused(d.h.engine.publish_delivery("missing", false).await),
        ("publicationNotAllowed".into(), json!({}))
    );
    assert!(d.fixture.pushes().is_empty() && d.fixture.calls("gh").is_empty());
}

#[tokio::test]
async fn a_create_that_fails_before_creating_leaves_it_uncertain_and_trying_again_asks_before_opening_one() {
    let d = delivered().await;
    d.forge_opens_it();
    d.fixture.switch("fail_before");

    let uncertain = d.publish(false).await.unwrap();
    assert_eq!(uncertain.state, PublicationState::Uncertain);
    assert!(reason(&uncertain).contains("HTTP 502"), "{uncertain:?}");
    assert_eq!(d.fixture.remote_branch(&d.branch), Some(d.head.clone()), "the branch was pushed");

    std::fs::remove_file(d.fixture.state("fail_before")).unwrap();
    let asks = d.publish(false).await.unwrap();
    assert_eq!((asks.state, asks.confirm_create), (PublicationState::Uncertain, true));
    assert_eq!(d.fixture.asked("gh"), ["pr list", "pr create", "pr list", "pr list"], "it looked, and opened nothing");
    assert!(!d.row().unwrap().confirm_create, "the question is the answer's, not stored");

    let published = d.publish(true).await.unwrap();
    assert_eq!((published.state, published.url.as_deref()), (PublicationState::Created, Some(PULL)));
    assert_eq!(
        d.fixture.asked("gh"),
        ["pr list", "pr create", "pr list", "pr list", "pr list", "pr create", "pr list"]
    );
}

#[tokio::test]
async fn a_create_that_fails_after_creating_is_found_when_it_looks_again() {
    let d = delivered().await;
    d.forge_opens_it();
    d.fixture.switch("fail_after");

    let published = d.publish(false).await.unwrap();

    assert_eq!(
        (published.state, published.url.as_deref(), published.error.as_ref()),
        (PublicationState::Created, Some(PULL), None)
    );
    assert_eq!(d.fixture.asked("gh"), ["pr list", "pr create", "pr list"]);
}

#[tokio::test]
async fn a_request_the_forge_lists_only_later_is_found_when_trying_again() {
    let d = delivered().await;
    // `pr create` opens it and then fails, and the forge doesn't list it yet when Sonata looks again.
    d.fixture.answer("created.url", PULL);
    d.fixture.switch("fail_after");

    let uncertain = d.publish(false).await.unwrap();
    assert_eq!(uncertain.state, PublicationState::Uncertain);
    assert!(reason(&uncertain).contains("connection reset after the request was sent"), "{uncertain:?}");

    d.fixture.answer("list.json", &json!([pull(PULL, "OPEN", &d.branch, false)]).to_string());
    let found = d.publish(false).await.unwrap();
    assert_eq!((found.state, found.url.as_deref(), found.confirm_create), (PublicationState::Found, Some(PULL), false));
    assert_eq!(d.fixture.asked("gh"), ["pr list", "pr create", "pr list", "pr list"], "opened once");
    assert_eq!(d.fixture.pushes().len(), 1, "pushed once");
}

#[tokio::test]
async fn a_stop_before_looking_keeps_an_uncertain_attempt_uncertain() {
    let d = delivered().await;
    d.forge_opens_it();
    d.fixture.switch("fail_before");
    assert_eq!(d.publish(false).await.unwrap().state, PublicationState::Uncertain);
    d.repo.git(&["remote", "set-url", "origin", "ssh://forge.test/acme/other.git"]);

    refused(d.publish(false).await);

    assert_eq!(d.row().unwrap().state, PublicationState::Uncertain, "the PM must still check, then confirm");
}

#[tokio::test]
async fn a_published_delivery_answers_with_its_pull_request_and_runs_nothing_again() {
    let d = delivered().await;
    d.forge_opens_it();
    let first = d.publish(false).await.unwrap();
    let (gh, pushes) = (d.fixture.calls("gh"), d.fixture.pushes());

    let again = d.publish(true).await.unwrap();

    assert_eq!(again, first);
    assert_eq!((d.fixture.calls("gh"), d.fixture.pushes()), (gh, pushes));
}

#[tokio::test]
async fn one_attempt_runs_at_a_time_for_a_delivery() {
    let d = Arc::new(delivered().await);
    d.forge_opens_it();
    d.fixture.switch("list_waits");
    let first = tokio::spawn({
        let d = d.clone();
        async move { d.publish(false).await }
    });
    let deadline = Instant::now() + Duration::from_secs(20);
    while d.fixture.calls("gh").is_empty() {
        assert!(Instant::now() < deadline, "the first attempt never looked");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    assert_eq!(refused(d.publish(false).await), ("publicationUnderway".into(), json!({})));

    d.fixture.switch("release");
    assert_eq!(first.await.unwrap().unwrap().state, PublicationState::Created);
    assert_eq!(d.fixture.pushes().len(), 1);
}

#[tokio::test]
async fn an_attempt_a_crash_left_creating_is_uncertain_and_one_left_pushing_failed_at_the_next_start() {
    let h = harness_after(|_| {});
    let store = Store::open(&h.paths.db_path()).unwrap();
    let row = |id: &str, state: PublicationState| DeliveryPublication {
        work_item_id: id.into(),
        project_id: DEFAULT_PROJECT.into(),
        forge: Forge::Github,
        repository: "forge.test/acme/app".into(),
        remote: "origin".into(),
        remote_url: ORIGIN.into(),
        branch: format!("sonata/{id}"),
        target: "main".into(),
        head_sha: Some("a".repeat(40)),
        title: Some(TITLE.into()),
        body_sha256: Some("b".repeat(64)),
        state,
        url: None,
        error: None,
        behind: false,
        created_at: "2026-01-01T00:00:00.000Z".into(),
        updated_at: "2026-01-01T00:00:00.000Z".into(),
        confirm_create: false,
    };
    for (id, state) in [
        ("creating", PublicationState::Creating),
        ("pushing", PublicationState::Pushing),
        ("created", PublicationState::Created),
    ] {
        store.save_delivery_publication(&row(id, state)).unwrap();
    }

    let next = relaunch(&h);
    next.engine.recover().await.unwrap();

    let state = |id: &str| next.engine.delivery_publication(id).unwrap().unwrap();
    assert_eq!((state("creating").state, state("creating").error), (PublicationState::Uncertain, None));
    let pushing = state("pushing");
    assert_eq!(pushing.state, PublicationState::Failed);
    assert_eq!(pushing.error.map(|e| e.code), Some("publicationFailed".into()));
    assert_eq!(state("created").state, PublicationState::Created);
}

/// A found pull request that lacks the reviewed commit, as an attempt records it.
fn found_behind(id: &str) -> DeliveryPublication {
    DeliveryPublication {
        work_item_id: id.into(),
        project_id: DEFAULT_PROJECT.into(),
        forge: Forge::Github,
        repository: "forge.test/acme/app".into(),
        remote: "origin".into(),
        remote_url: ORIGIN.into(),
        branch: format!("sonata/{id}"),
        target: "main".into(),
        head_sha: Some("a".repeat(40)),
        title: None,
        body_sha256: None,
        state: PublicationState::Found,
        url: Some(PULL.into()),
        error: None,
        behind: true,
        created_at: "2026-01-01T00:00:00.000Z".into(),
        updated_at: "2026-01-01T00:00:00.000Z".into(),
        confirm_create: false,
    }
}

/// `behind` and `error` as the row of the delivery `id` holds them.
fn stored_columns(h: &Harness, id: &str) -> (i64, Option<String>) {
    let conn = rusqlite::Connection::open(h.paths.db_path()).unwrap();
    let sql = "SELECT behind, error FROM delivery_publications WHERE work_item_id = ?1";
    conn.query_row(sql, [id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap()
}

#[test]
fn a_pull_request_found_behind_is_kept_in_its_own_column() {
    let h = harness_after(|_| {});
    let store = Store::open(&h.paths.db_path()).unwrap();
    store.save_delivery_publication(&found_behind("behind")).unwrap();
    store.save_delivery_publication(&DeliveryPublication { behind: false, ..found_behind("level") }).unwrap();

    assert_eq!(stored_columns(&h, "behind"), (1, None), "the error column stays empty");
    assert_eq!(stored_columns(&h, "level"), (0, None));
    assert_eq!(store.delivery_publication("behind").unwrap(), Some(found_behind("behind")));
}

#[test]
fn a_version_23_database_gains_the_behind_column_and_a_rewound_one_still_opens() {
    let h = harness_after(|_| {});
    let row = DeliveryPublication { behind: false, ..found_behind("old") };
    let conn = rusqlite::Connection::open(h.paths.db_path()).unwrap();
    conn.execute_batch("ALTER TABLE delivery_publications DROP COLUMN behind; PRAGMA user_version=23;").unwrap();
    conn.execute(
        "INSERT INTO delivery_publications (work_item_id, project_id, forge, repository, remote, remote_url, branch, \
         target, head_sha, state, url, created_at, updated_at) VALUES ('old', ?1, 'github', 'forge.test/acme/app', \
         'origin', ?2, 'sonata/old', 'main', ?3, 'found', ?4, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
        [DEFAULT_PROJECT, ORIGIN, &"a".repeat(40), PULL],
    )
    .unwrap();
    drop(conn);

    let next = relaunch(&h);

    let version = |h: &Harness| {
        let conn = rusqlite::Connection::open(h.paths.db_path()).unwrap();
        conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap()
    };
    assert_eq!(version(&next), LATEST);
    assert_eq!(next.engine.delivery_publication("old").unwrap(), Some(row.clone()), "an earlier row is not behind");
    rusqlite::Connection::open(next.paths.db_path()).unwrap().execute_batch("PRAGMA user_version=23;").unwrap();
    let rewound = relaunch(&next);
    assert_eq!(version(&rewound), LATEST);
    assert_eq!(rewound.engine.delivery_publication("old").unwrap(), Some(row));
}

#[tokio::test]
async fn the_overview_offers_publishing_and_shows_what_became_of_it() {
    let d = delivered().await;
    d.forge_opens_it();
    let card = |overview: sonata_core::overview::ProjectOverview| {
        overview.deliveries.into_iter().find(|c| c.task.id == d.task.id).unwrap()
    };
    let before = card(d.h.engine.project_overview().await.unwrap());
    assert_eq!((before.publishable, before.publication), (true, None));

    d.publish(false).await.unwrap();

    let after = card(d.h.engine.project_overview().await.unwrap());
    let shown = after.publication.expect("the publication");
    assert_eq!((shown.state, shown.url.as_deref()), (PublicationState::Created, Some(PULL)));
    assert_eq!(d.h.engine.delivery_publication(&d.task.id).unwrap(), Some(shown));

    let unallowed = delivery(Options { allowed: false, ..GITHUB }, |_, _| {}).await;
    let other = unallowed.h.engine.project_overview().await.unwrap();
    assert!(!other.deliveries.iter().find(|c| c.task.id == unallowed.task.id).unwrap().publishable);
}

#[tokio::test]
async fn no_credential_in_an_address_reaches_the_answer_the_record_or_the_log() {
    let d = delivered().await;
    let secret = format!("{}:{}", "fixture-user", "pw-push-7f3a");
    script(
        &d.repo.path().join(".git/hooks/pre-push"),
        &format!("echo 'could not reach https://{secret}@forge.test/acme/app.git' >&2\nexit 1"),
    );

    let (_, params) = refused(d.publish(false).await);

    let shown = params["error"].as_str().unwrap();
    assert!(shown.contains("could not reach https://forge.test/acme/app.git"), "{shown}");
    let row = serde_json::to_string(&d.row().unwrap()).unwrap();
    let log = global_log().text();
    assert!(log.contains("could not reach https://forge.test/acme/app.git"), "the engine logs the reason");
    for text in [shown, row.as_str(), log.as_str()] {
        assert!(!text.contains("pw-push-7f3a") && !text.contains("fixture-user"), "{text}");
    }

    let listing = format!("{}:{}", "list-user", "pw-list-9c1e");
    std::fs::remove_file(d.repo.path().join(".git/hooks/pre-push")).unwrap();
    d.fixture.answer("list_fails", &format!("HTTP 401 from https://{listing}@forge.test/api/graphql"));
    let (_, params) = refused(d.publish(false).await);
    let shown = params["error"].as_str().unwrap().to_string();
    assert!(shown.contains("HTTP 401 from https://forge.test/api/graphql"), "{shown}");
    let row = serde_json::to_string(&d.row().unwrap()).unwrap();
    for text in [shown, row, global_log().text()] {
        assert!(!text.contains("pw-list-9c1e") && !text.contains("list-user"), "{text}");
    }
}

// The push itself.

#[test]
fn a_push_that_runs_too_long_is_stopped_with_its_hook_and_what_the_hook_started() {
    let repo = git_repo();
    let remote = tempfile::tempdir().unwrap();
    bare(remote.path());
    let pid = repo.path().join("sleep.pid");
    script(&repo.path().join(".git/hooks/pre-push"), &format!("/bin/sleep 30 &\necho $! > '{}'\nwait", pid.display()));
    let address = remote.path().display().to_string();
    let mut push = git::push(None, repo.path(), &[], &["--porcelain", "--", &address, "HEAD:refs/heads/main"]);
    isolated_git(&mut push);
    let started = Instant::now();

    let result = git::run_push(push, Duration::from_millis(1500));

    assert!(matches!(result, Err(GitError::TimedOut { .. })), "{result:?}");
    assert!(started.elapsed() < Duration::from_secs(10), "it did not wait for the hook");
    let pid = std::fs::read_to_string(&pid).expect("the hook started its program");
    let deadline = Instant::now() + Duration::from_secs(5);
    while std::process::Command::new("sh")
        .args(["-c", &format!("kill -0 {} 2>/dev/null", pid.trim())])
        .status()
        .unwrap()
        .success()
    {
        assert!(Instant::now() < deadline, "the program the hook started is still running");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(Fixture::refs(remote.path()), "", "nothing was pushed");
}

/// Three ports on this machine that nothing listens on: a connection to one is refused at once, and Git names the
/// port it tried.
fn closed_ports() -> [u16; 3] {
    let bound = [(); 3].map(|()| std::net::TcpListener::bind("127.0.0.1:0").unwrap());
    bound.map(|listener| listener.local_addr().unwrap().port())
}

#[test]
fn a_proxy_given_to_the_check_wins_over_the_repositorys_and_an_empty_one_turns_the_proxy_off() {
    let repo = git_repo();
    let [forge, theirs, ours] = closed_ports();
    repo.git(&["config", "http.proxy", &format!("http://127.0.0.1:{theirs}")]);
    let address = format!("http://127.0.0.1:{forge}/acme/app.git");
    let check = |config: &[(&str, &str)]| {
        let mut command = git::configured(None, repo.path(), config, &["ls-remote", "--heads", "--", &address]);
        isolated_git(&mut command);
        match git::run(command, git::NETWORK_TIMEOUT) {
            Err(error @ GitError::Failed { .. }) => error.to_string(),
            other => panic!("nothing listens there: {other:?}"),
        }
    };
    let port = |port: u16| format!("127.0.0.1 port {port}");

    assert!(check(&[]).contains(&port(theirs)), "the repository's proxy: {}", check(&[]));
    let proxy = format!("http://{}@127.0.0.1:{ours}", "proxy-user:pw-proxy-4d2b");
    let said = check(&[("http.proxy", &proxy)]);
    assert!(said.contains(&port(ours)), "the proxy given wins: {said}");
    assert!(!said.contains("pw-proxy-4d2b") && !said.contains("proxy-user"), "no password in the words: {said}");
    let said = check(&[("http.proxy", "")]);
    assert!(said.contains(&port(forge)), "an empty proxy turns the proxy off: {said}");
}

// The setup check's `forge` item.

/// A project whose Delivery setup allows draft pull requests on `forge` and has nothing for a bot to check.
fn allowed(forge: Forge) -> (Harness, GitRepo, Fixture) {
    allowed_at(forge, ORIGIN)
}

/// As `allowed`, with `origin` pushing to `address` when Delivery setup is saved.
fn allowed_at(forge: Forge, address: &str) -> (Harness, GitRepo, Fixture) {
    let fixture = Fixture::new();
    let h = harness_after(|_| {});
    let repo = git_repo();
    fixture.serve(&repo, ORIGIN);
    repo.git(&["remote", "set-url", "origin", address]);
    h.engine.set_command_path(fixture.bin().display().to_string());
    h.engine.set_forge_resolver(fixture.resolver(None));
    h.engine
        .save_delivery_settings(DeliverySettingsInput {
            repository: repo.path().display().to_string(),
            base_branch: "main".into(),
            separate_copies: false,
            workflows: vec![],
            test_command: String::new(),
            test_environment: String::new(),
            browser_qa: false,
            roles: DeliveryRoles::default(),
            publication: Some(PublicationInput { forge, remote: "origin".into(), target: "main".into() }),
            allow_no_review: false,
        })
        .unwrap();
    (h, repo, fixture)
}

fn forge_item(h: &Harness) -> CheckItem {
    let view = h.engine.check_delivery_setup("Check delivery setup").unwrap();
    view.check.items.into_iter().find(|item| item.name == "forge").expect("a forge item")
}

#[test]
fn the_setup_check_asks_the_forge_tool_whether_it_is_signed_in_to_the_remotes_host() {
    let (h, _repo, fixture) = allowed(Forge::Github);

    let item = forge_item(&h);

    assert_eq!((item.result, item.problems.len()), (CheckResult::Passed, 0));
    let [call] = &fixture.calls("gh")[..] else { panic!("one call") };
    assert_eq!(call.args, ["auth", "status", "--hostname=forge.test"]);
    assert_eq!(call.entries, 0, "it runs in an empty folder");
    let names: Vec<String> =
        h.engine.delivery_settings().unwrap().check.items.into_iter().map(|item| item.name).collect();
    assert_eq!(names, ["repository", "copy", "roles", "publication", "forge", "tests", "browser"]);
}

#[test]
fn a_forge_tool_that_is_not_signed_in_is_a_problem_that_says_how_to_sign_in() {
    let (h, _repo, fixture) = allowed(Forge::Github);
    fixture.switch("signed_out");

    let item = forge_item(&h);

    assert_eq!(item.result, CheckResult::Failed);
    assert_eq!(
        item.problems,
        vec![Problem { code: "deliveryForgeSignedOut".into(), params: json!({ "cli": "gh", "host": "forge.test" }) }]
    );
    assert_eq!(h.engine.delivery_settings().unwrap().check.status, SetupStatus::Problems);
}

#[test]
fn a_missing_forge_tool_is_a_problem() {
    let (h, _repo, fixture) = allowed(Forge::Github);
    std::fs::remove_file(fixture.bin().join("gh")).unwrap();
    let nowhere = tempfile::tempdir().unwrap();
    h.engine.set_forge_resolver(fixture.resolver(Some(nowhere.path())));
    // The test's own PATH may hold the user's gh: the resolver holds it back, and this test expects that.
    let item = forge_item(&h);
    fixture.outside.lock().unwrap().clear();

    assert_eq!(item.problems, vec![Problem { code: "deliveryForgeMissing".into(), params: json!({ "cli": "gh" }) }]);
}

#[test]
fn gitlab_is_checked_with_glab() {
    let (h, _repo, fixture) = allowed(Forge::Gitlab);

    assert_eq!(forge_item(&h).result, CheckResult::Passed);
    let [call] = &fixture.calls("glab")[..] else { panic!("one call") };
    assert_eq!(call.args, ["auth", "status", "--hostname=forge.test"]);
    assert!(fixture.calls("gh").is_empty());

    fixture.switch("signed_out");
    assert_eq!(
        forge_item(&h).problems,
        vec![Problem { code: "deliveryForgeSignedOut".into(), params: json!({ "cli": "glab", "host": "forge.test" }) }]
    );
}

#[test]
fn a_forge_on_its_own_https_port_is_asked_about_the_sign_in_there() {
    for (forge, cli) in [(Forge::Github, "gh"), (Forge::Gitlab, "glab")] {
        let (h, _repo, fixture) = allowed_at(forge, HTTPS_PORT_ORIGIN);

        assert_eq!(forge_item(&h).result, CheckResult::Passed, "{cli}");
        let [call] = &fixture.calls(cli)[..] else { panic!("one call of {cli}") };
        assert_eq!(call.args, ["auth", "status", "--hostname=forge.test:8443"]);

        fixture.switch("signed_out");
        assert_eq!(
            forge_item(&h).problems,
            vec![Problem {
                code: "deliveryForgeSignedOut".into(),
                params: json!({ "cli": cli, "host": "forge.test:8443" })
            }]
        );
    }
}

#[test]
fn without_draft_pull_requests_the_forge_is_not_checked() {
    let (h, repo, fixture) = allowed(Forge::Github);
    h.engine
        .save_delivery_settings(DeliverySettingsInput {
            repository: repo.path().display().to_string(),
            base_branch: "main".into(),
            separate_copies: false,
            workflows: vec![],
            test_command: String::new(),
            test_environment: String::new(),
            browser_qa: false,
            roles: DeliveryRoles::default(),
            publication: None,
            allow_no_review: false,
        })
        .unwrap();

    assert_eq!(forge_item(&h).result, CheckResult::Skipped);
    assert!(fixture.calls("gh").is_empty());
}

#[test]
fn a_forge_tool_outside_the_fixture_never_runs() {
    let (h, _repo, fixture) = allowed(Forge::Github);
    std::fs::remove_file(fixture.bin().join("gh")).unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let ran = elsewhere.path().join("ran");
    script(&elsewhere.path().join("gh"), &format!("touch '{}'", ran.display()));
    h.engine.set_forge_resolver(fixture.resolver(Some(elsewhere.path())));

    let item = forge_item(&h);

    assert!(!ran.exists(), "the decoy ran");
    let held: Vec<PathBuf> = fixture.outside.lock().unwrap().drain(..).collect();
    assert_eq!(held, [elsewhere.path().join("gh")], "the guard held it back");
    assert_eq!(item.problems[0].code, "deliveryForgeMissing");
}
