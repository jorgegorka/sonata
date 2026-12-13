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
            qa_guide: Default::default(),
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
        "Opened by Sonata as a draft.\n\n## Summary\n\n> Add CSV export, please.\n> \n> Keep the header row.\n\n\
         ### Review focus\nRequested behavior and regressions.\n\n### Needs you\nNone recorded.\n\n### Requirements\nNo approved requirements recorded.\n\n### Reviews\n- Review: passed, round 1, by `reviewer`, {}\n\n### Evidence\n- Review — 1/1 checks passed, 1 local evidence files\n\nCandidate commit: {}\n",
        d.head, d.head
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
            qa_guide: Default::default(),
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
            qa_guide: Default::default(),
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

// Publishing the project's branch (project-branch.md §4): one draft pull request per branch, opened and then brought
// up to date only when the PM presses the button.

const BRANCH: &str = "sonata/default";
const BRANCH_TITLE: &str = "Default: changes from Sonata";
const BRANCH_INTRO: &str = "Opened by Sonata as a draft. Sonata updates this description until you edit it.";
const TOTALS: &str = "Add a totals row.";

/// A project whose deliveries take turns on its branch, `sonata/default`, in a repository whose `origin` is the fake
/// forge, with draft pull requests allowed.
struct Project {
    h: Harness,
    repo: GitRepo,
    fixture: Fixture,
    forge: Forge,
    writer: Bot,
    reviewer: Bot,
}

impl Project {
    fn new(forge: Forge) -> Project {
        let fixture = Fixture::new();
        let h = harness_after(|_| {});
        let repo = git_repo();
        fixture.serve(&repo, ORIGIN);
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
                qa_guide: Default::default(),
                test_environment: String::new(),
                browser_qa: false,
                roles: DeliveryRoles::default(),
                publication: Some(PublicationInput { forge, remote: "origin".into(), target: "main".into() }),
                allow_no_review: false,
            })
            .unwrap();
        Project { h, repo, fixture, forge, writer, reviewer }
    }

    fn task(&self, title: &str, request: &str) -> WorkItem {
        self.h
            .engine
            .create_work_item(NewWorkItem {
                parent_id: None,
                title: title.into(),
                instructions: request.into(),
                executor: Executor::Workflow { name: "Build".into() },
                manual_start: true,
                depends_on: vec![],
                files: vec![],
                review_depth: Default::default(),
            })
            .unwrap()
    }

    /// Starts the delivery `title`, which takes its turn on the project's branch at once, and commits `file` there.
    /// Gives the task and the commit.
    async fn start(&self, title: &str, request: &str, file: &str) -> (WorkItem, String) {
        let task = self.task(title, request);
        self.h.engine.start_work_item(&task.id).unwrap();
        settle().await;
        let code = delivery_code(&self.h, &task.id).expect("the delivery holds the turn");
        assert!(code.on_branch, "{code:?}");
        let path = Path::new(&code.path);
        std::fs::write(path.join(file), format!("{title}\n")).unwrap();
        git_in(path, &["add", file]);
        git_in(path, &["commit", "-q", "-m", title]);
        (task, git_in(path, &["rev-parse", "HEAD"]))
    }

    /// The writer hands in, and the reviewer passes the branch's commit, with work no commit holds when `dirty`: the
    /// delivery succeeds, and its turn is done.
    async fn pass(&self, task: &WorkItem, dirty: bool) {
        hand_in(&self.h, &open_session(&self.h, &self.writer), WRITER_SAID, None).await;
        if dirty {
            std::fs::write(Path::new(&self.branch().path).join("notes.txt"), "Not committed.\n").unwrap();
        }
        hand_in(&self.h, &open_session(&self.h, &self.reviewer), REVIEWER_SAID, Some("passed")).await;
        settle().await;
        let done = task_of(&self.h, &task.id).await;
        assert_eq!((done.state.as_str(), done.outcome.as_deref()), ("finished", Some("succeeded")));
        let turn = turn_of(&self.h, &task.id).expect("its turn");
        assert_eq!((turn.state, turn.commits), (TurnState::Done, Some(1)), "{turn:?}");
    }

    /// A delivery that commits `file` on the branch and passes review. Gives the task and the reviewed commit.
    async fn deliver(&self, title: &str, request: &str, file: &str) -> (WorkItem, String) {
        let (task, head) = self.start(title, request, file).await;
        self.pass(&task, false).await;
        (task, head)
    }

    fn branch(&self) -> ProjectBranch {
        project_branches(&self.h).into_iter().next().expect("the project's branch")
    }

    /// Where the project's branch is in the user's repository.
    fn tip(&self) -> String {
        self.repo.git(&["rev-parse", &format!("refs/heads/{BRANCH}")])
    }

    async fn publish(&self, confirm_create: bool) -> sonata_core::Result<BranchPublication> {
        self.h.engine.publish_branch(&self.branch().id, confirm_create).await
    }

    fn row(&self) -> Option<BranchPublication> {
        Store::open(&self.h.paths.db_path()).unwrap().branch_publication(&self.branch().id).unwrap()
    }

    fn view(&self) -> BranchPublicationView {
        self.h.engine.branch_publication_view(&self.branch().id).unwrap()
    }

    fn cli(&self) -> &'static str {
        match self.forge {
            Forge::Github => "gh",
            Forge::Gitlab => "glab",
        }
    }

    /// What the forge's tool was asked to do, in gh's words or glab's for `what`: list, create or edit.
    fn words(&self, what: &str) -> String {
        match (self.forge, what) {
            (Forge::Github, what) => format!("pr {what}"),
            (Forge::Gitlab, "edit") => "mr update".into(),
            (Forge::Gitlab, what) => format!("mr {what}"),
        }
    }

    /// `words` of each of `whats`.
    fn said(&self, whats: &[&str]) -> Vec<String> {
        whats.iter().map(|what| self.words(what)).collect()
    }

    fn asked(&self) -> Vec<String> {
        self.fixture.asked(self.cli())
    }

    /// The state file that makes the edit fail, and the one that becomes the list once it edits.
    fn edit_files(&self) -> (&'static str, &'static str) {
        match self.forge {
            Forge::Github => ("edit_fails", "edited.json"),
            Forge::Gitlab => ("update_fails", "updated.json"),
        }
    }

    /// The branch's pull request, number 7, as the forge's tool lists it in `state` (gh's word: OPEN, CLOSED or
    /// MERGED), its head at `head`.
    fn request(&self, state: &str, head: &str) -> Value {
        let mut request = match self.forge {
            Forge::Github => pull(PULL, state, BRANCH, false),
            Forge::Gitlab => {
                let state = if state == "OPEN" { "opened".to_string() } else { state.to_lowercase() };
                merge_request(PULL, &state, BRANCH, false)
            }
        };
        let number = if self.forge == Forge::Github { "number" } else { "iid" };
        request[number] = json!(7);
        headed(request, head)
    }

    /// Makes the forge list `requests` from the state file `name`.
    fn lists(&self, name: &str, requests: &[Value]) {
        self.fixture.answer(name, &json!(requests).to_string());
    }

    /// The forge has nothing yet, and once the tool creates it lists the opened pull request at `head`.
    fn opens_it(&self, head: &str) {
        self.fixture.answer("created.url", PULL);
        self.lists("created.json", &[self.request("OPEN", head)]);
    }

    /// From now on Delivery setup's draft pull requests go through the remote `remote`, which the user's repository
    /// gains, pushing to `address`. The project's branch stays: the repository on disk is the same.
    fn publish_through(&self, remote: &str, address: &str) {
        self.repo.git(&["remote", "add", remote, address]);
        let settings = self.h.engine.delivery_settings().unwrap().settings.expect("Delivery setup");
        self.h
            .engine
            .save_delivery_settings(DeliverySettingsInput {
                repository: settings.repository,
                base_branch: settings.base_branch,
                separate_copies: settings.separate_copies,
                workflows: settings.workflows,
                test_command: settings.test_command,
                qa_guide: settings.qa_guide.clone(),
                test_environment: settings.test_environment,
                browser_qa: settings.browser_qa,
                roles: settings.roles,
                publication: Some(PublicationInput { forge: self.forge, remote: remote.into(), target: "main".into() }),
                allow_no_review: settings.allow_no_review,
            })
            .unwrap();
    }

    /// The forge's branch is at `sha`, as a push from someone else's checkout leaves it.
    fn push_by_hand(&self, sha: &str) {
        in_fixture(
            self.repo.path(),
            &self.fixture.bin(),
            &["push", "-q", "origin", &format!("{sha}:refs/heads/{BRANCH}")],
        );
    }

    /// `count` deliveries on the branch that ended done, with a commit each, at `day`, before any that ran: each is
    /// called and asks `what(n)`. They have no run, so their sections have no checks.
    fn ended_before(&self, count: usize, day: &str, what: impl Fn(usize) -> (String, String)) {
        let branch = self.branch();
        let db = rusqlite::Connection::open(self.h.paths.db_path()).unwrap();
        for n in 0..count {
            let (title, request) = what(n);
            let task = self.task(&title, &request);
            let at = format!("{day}T00:{:02}:{:02}.000Z", n / 60, n % 60);
            db.execute(
                "INSERT INTO delivery_turns (work_item_id, project_id, branch_id, state, start_sha, end_sha, commits, \
                 asked_at, started_at, ended_at) VALUES (?1, ?2, ?3, 'done', ?4, ?5, 1, ?6, ?6, ?6)",
                rusqlite::params![task.id, branch.project_id, branch.id, "a".repeat(40), "b".repeat(40), at],
            )
            .unwrap();
        }
    }
}

/// `start..end` of the turn, each commit cut to 12 characters, as a section of the branch's description says it.
fn commits(turn: &DeliveryTurn) -> String {
    let short = |sha: &Option<String>| sha.as_deref().expect("a commit")[..12].to_string();
    format!("{}..{}", short(&turn.start_sha), short(&turn.end_sha))
}

/// The section of the delivery `task` in the branch's description: it passed review in round 1.
fn done_section(h: &Harness, task: &WorkItem, quoted: &str) -> String {
    let turn = turn_of(h, &task.id).unwrap();
    format!(
        "## {}\n\n### Summary\n\n{quoted}\n\n### Review focus\nRequested behavior and regressions.\n\n### Needs you\nNone recorded.\n\n### Requirements\nNo approved requirements recorded.\n\n### Reviews\n- Review: passed, round 1, by `reviewer`, {}\n\n### Evidence\n- Review — 1/1 checks passed, 1 local evidence files\n\nCommits: {}",
        task.title,
        turn.end_sha.as_ref().unwrap(),
        commits(&turn)
    )
}

const QUOTED: &str = "> Add CSV export, please.\n> \n> Keep the header row.";

#[tokio::test]
async fn the_branch_publishes_the_newest_reviewed_delivery() {
    let p = Project::new(Forge::Github);
    let (first, _) = p.deliver(TITLE, REQUEST, "export.csv").await;
    let (second, head) = p.deliver("Add totals", TOTALS, "totals.csv").await;
    p.opens_it(&head);
    let upstream = Fixture::refs(&p.fixture.upstream());
    assert_eq!(p.view(), BranchPublicationView { publishable: true, publication: None });
    let card = p.h.engine.publication_view(&second.id).unwrap();
    assert!(!card.publishable, "a delivery on the project's branch offers nothing on its card");

    let published = p.publish(false).await.unwrap();

    let branch = p.branch();
    assert_eq!(
        (published.state, published.url.as_deref(), published.number.as_deref(), published.opened),
        (PublicationState::Created, Some(PULL), Some("7"), true)
    );
    assert_eq!(
        (published.head_sha.as_deref(), published.head_turn.as_deref(), published.unpublished, published.behind),
        (Some(head.as_str()), Some(second.id.as_str()), 0, false)
    );
    assert_eq!(
        (published.branch_id.as_str(), published.branch.as_str(), published.target.as_str()),
        (branch.id.as_str(), BRANCH, "main")
    );
    assert_eq!((published.remote_url.as_str(), published.repository.as_str()), (ORIGIN, "forge.test/acme/app"));
    assert_eq!((published.title.as_deref(), published.error.as_ref()), (Some(BRANCH_TITLE), None));
    assert_eq!(p.fixture.remote_branch(BRANCH), Some(head.clone()), "the forge has the newest reviewed commit");
    assert_eq!(Fixture::refs(&p.fixture.upstream()), upstream, "no other remote is touched");
    let [push] = &p.fixture.pushes()[..] else { panic!("one push: {:?}", p.fixture.pushes()) };
    assert!(
        push.ends_with(&format!(
            "push --porcelain --no-follow-tags --no-recurse-submodules -- {ORIGIN} {head}:refs/heads/{BRANCH}"
        )),
        "the pin to the branch at the checked address, no force: {push}"
    );
    let gh = p.fixture.calls("gh");
    let list: Vec<String> = [
        "pr",
        "list",
        "--repo=forge.test/acme/app",
        "--state=all",
        &format!("--head={BRANCH}"),
        "--base=main",
        "--json=url,state,headRefName,baseRefName,isCrossRepository,headRefOid,number,body",
    ]
    .iter()
    .map(|a| a.to_string())
    .collect();
    assert_eq!(gh.len(), 3, "{gh:?}");
    assert_eq!(gh[0].args, list, "it looks first, for the number too");
    let body_file = gh[1].args.last().unwrap().strip_prefix("--body-file=").expect("the body in a file").to_string();
    assert_eq!(
        gh[1].args,
        [
            "pr".to_string(),
            "create".into(),
            "--repo=forge.test/acme/app".into(),
            format!("--head={BRANCH}"),
            "--base=main".into(),
            "--draft".into(),
            format!("--title={BRANCH_TITLE}"),
            format!("--body-file={body_file}"),
        ]
    );
    assert_eq!(gh[2].args, list, "it looks again");
    assert!(gh.iter().all(|call| call.entries == 0), "gh runs in an empty folder: {gh:?}");
    let body = std::fs::read_to_string(p.fixture.state("body.md")).unwrap();
    let expected = format!(
        "{BRANCH_INTRO}\n\n{}\n\n{}\n\nCandidate commit: {head}\n",
        done_section(&p.h, &first, QUOTED),
        done_section(&p.h, &second, &format!("> {TOTALS}"))
    );
    assert_eq!(body, expected);
    assert!(!body.contains(WRITER_SAID) && !body.contains(REVIEWER_SAID), "no bot's words");
    let row = p.row().unwrap();
    assert_eq!(row, published);
    assert_eq!(row.body_sha256.as_deref(), Some(hash(body.as_bytes()).as_str()));
    assert_eq!(p.view(), BranchPublicationView { publishable: true, publication: Some(row) });
}

#[tokio::test]
async fn a_branch_without_a_reviewed_delivery_is_not_published() {
    let p = Project::new(Forge::Github);
    let (working, _) = p.start(TITLE, REQUEST, "export.csv").await;
    assert_eq!(p.view(), BranchPublicationView { publishable: false, publication: None });

    assert_eq!(refused(p.publish(false).await), ("publicationBranchNotAllowed".into(), json!({})));
    assert_eq!(p.row(), None, "nothing to record before a delivery succeeded");

    p.pass(&working, true).await;
    assert!(!p.view().publishable, "the check saw work no commit held");
    assert_eq!(refused(p.publish(false).await), ("publicationBranchUnreviewed".into(), json!({})));
    let row = p.row().expect("the attempt is recorded");
    assert_eq!(row.state, PublicationState::Failed);
    assert_eq!(row.error.map(|e| e.code), Some("publicationBranchUnreviewed".into()));
    assert!(p.fixture.calls("gh").is_empty() && p.fixture.pushes().is_empty(), "nothing ran");
}

#[tokio::test]
async fn publishing_while_a_later_delivery_works_pushes_the_pin_not_the_tip() {
    let p = Project::new(Forge::Github);
    let (first, pin) = p.deliver(TITLE, REQUEST, "export.csv").await;
    let (second, tip) = p.start("Add totals", TOTALS, "totals.csv").await;
    p.opens_it(&pin);
    assert_eq!(p.tip(), tip);

    let published = p.publish(false).await.unwrap();

    assert_eq!(
        (published.state, published.head_sha.as_deref(), published.head_turn.as_deref()),
        (PublicationState::Created, Some(pin.as_str()), Some(first.id.as_str()))
    );
    assert_eq!(p.fixture.remote_branch(BRANCH), Some(pin.clone()), "the pin, not the tip");
    let [push] = &p.fixture.pushes()[..] else { panic!("one push: {:?}", p.fixture.pushes()) };
    assert!(push.ends_with(&format!(" {pin}:refs/heads/{BRANCH}")), "{push}");
    assert_eq!(p.tip(), tip, "the later delivery's work is where it was");
    assert_eq!(turn_of(&p.h, &second.id).unwrap().state, TurnState::Holding);
    let body = std::fs::read_to_string(p.fixture.state("body.md")).unwrap();
    assert!(!body.contains("Add totals") && body.ends_with(&format!("Candidate commit: {pin}\n")), "{body}");

    p.pass(&second, false).await;
    let view = p.view();
    assert!(view.publishable);
    assert_eq!(view.publication.map(|row| row.unpublished), Some(1), "the pull request lacks one delivery");
}

/// The first delivery's pull request is open, and a second delivery passed: an update pushes its commit, a
/// fast-forward, and rewrites the description of the pull request by its number.
async fn an_update(forge: Forge) {
    let p = Project::new(forge);
    let (_, first) = p.deliver(TITLE, REQUEST, "export.csv").await;
    p.opens_it(&first);
    let opened = p.publish(false).await.unwrap();
    let (second, head) = p.deliver("Add totals", TOTALS, "totals.csv").await;
    assert_eq!(p.view().publication.map(|row| row.unpublished), Some(1));
    p.lists(p.edit_files().1, &[p.request("OPEN", &head)]);

    let updated = p.publish(false).await.unwrap();

    assert_eq!(
        (updated.state, updated.url.as_deref(), updated.number.as_deref(), updated.opened, updated.error.as_ref()),
        (PublicationState::Updated, Some(PULL), Some("7"), true, None)
    );
    assert_eq!(
        (updated.head_sha.as_deref(), updated.head_turn.as_deref(), updated.unpublished, updated.behind),
        (Some(head.as_str()), Some(second.id.as_str()), 0, false)
    );
    assert_eq!(
        (updated.title.as_deref(), updated.created_at.as_str()),
        (Some(BRANCH_TITLE), opened.created_at.as_str())
    );
    assert_eq!(p.fixture.remote_branch(BRANCH), Some(head.clone()));
    let pushes = p.fixture.pushes();
    assert_eq!(pushes.len(), 2, "{pushes:?}");
    assert!(
        pushes[1].ends_with(&format!(
            "push --porcelain --no-follow-tags --no-recurse-submodules -- {ORIGIN} {head}:refs/heads/{BRANCH}"
        )),
        "a fast-forward, no force: {}",
        pushes[1]
    );
    assert_eq!(p.asked(), p.said(&["list", "create", "list", "list", "list", "edit", "list"]));
    let edit = &p.fixture.calls(p.cli())[5];
    let flag = if forge == Forge::Github { "--body-file=" } else { "--description-file=" };
    let file = edit.args.iter().find_map(|arg| arg.strip_prefix(flag)).expect("the description in a file").to_string();
    let expected: Vec<String> = match forge {
        Forge::Github => {
            vec!["pr".into(), "edit".into(), "7".into(), "--repo=forge.test/acme/app".into(), format!("{flag}{file}")]
        }
        Forge::Gitlab => vec![
            "mr".into(),
            "update".into(),
            "7".into(),
            "--repo=https://forge.test/acme/app".into(),
            format!("{flag}{file}"),
            "--yes".into(),
        ],
    };
    assert_eq!(edit.args, expected, "by the pull request's number");
    assert_eq!(edit.entries, 0, "in an empty folder");
    let edited = std::fs::read_to_string(p.fixture.state("edited.md")).unwrap();
    assert!(edited.starts_with(BRANCH_INTRO) && edited.contains(&format!("## {TITLE}\n")), "{edited}");
    assert!(edited.contains("## Add totals\n") && edited.ends_with(&format!("Candidate commit: {head}\n")), "{edited}");
    assert_eq!(updated.body_sha256.as_deref(), Some(hash(edited.as_bytes()).as_str()));
    assert_eq!(p.row().unwrap(), updated);
}

#[tokio::test]
async fn update_pushes_fast_forward_and_rewrites_the_body() {
    an_update(Forge::Github).await;
}

#[tokio::test]
async fn a_gitlab_update_pushes_fast_forward_and_rewrites_the_description() {
    an_update(Forge::Gitlab).await;
}

#[tokio::test]
async fn update_with_the_head_already_there_only_edits_the_body() {
    let p = Project::new(Forge::Github);
    let (_, first) = p.deliver(TITLE, REQUEST, "export.csv").await;
    p.opens_it(&first);
    p.publish(false).await.unwrap();
    let (second, head) = p.deliver("Add totals", TOTALS, "totals.csv").await;
    p.push_by_hand(&head);
    p.lists("list.json", &[p.request("OPEN", &head)]);

    let updated = p.publish(false).await.unwrap();

    assert_eq!(
        (updated.state, updated.head_sha.as_deref(), updated.head_turn.as_deref()),
        (PublicationState::Updated, Some(head.as_str()), Some(second.id.as_str()))
    );
    assert_eq!(p.fixture.pushes().len(), 1, "the forge has the pin: nothing is pushed");
    assert_eq!(p.asked(), p.said(&["list", "create", "list", "list", "edit", "list"]));
    let edited = std::fs::read_to_string(p.fixture.state("edited.md")).unwrap();
    assert_eq!(updated.body_sha256.as_deref(), Some(hash(edited.as_bytes()).as_str()));

    let again = p.publish(false).await.unwrap();

    assert_eq!(p.asked().len(), 8, "with nothing new, it only looks: {:?}", p.asked());
    assert_eq!(p.fixture.pushes().len(), 1);
    assert_eq!(again, BranchPublication { updated_at: again.updated_at.clone(), unchanged: true, ..updated.clone() });
    assert_eq!(p.row().unwrap(), BranchPublication { unchanged: false, ..again }, "the answer's word, not stored");
}

#[tokio::test]
async fn a_click_with_nothing_new_keeps_what_the_pull_request_was_and_says_it_changed_nothing() {
    let p = Project::new(Forge::Github);
    let (_, first) = p.deliver(TITLE, REQUEST, "export.csv").await;
    p.opens_it(&first);
    let opened = p.publish(false).await.unwrap();
    assert_eq!((opened.state, opened.unchanged), (PublicationState::Created, false));

    let again = p.publish(false).await.unwrap();

    assert_eq!(p.asked(), p.said(&["list", "create", "list", "list", "list"]), "it only looked");
    assert_eq!(p.fixture.pushes().len(), 1, "nothing pushed");
    assert_eq!(
        again,
        BranchPublication { updated_at: again.updated_at.clone(), unchanged: true, ..opened.clone() },
        "still opened, never updated"
    );
    let row = p.row().unwrap();
    assert_eq!((row.state, row.unchanged), (PublicationState::Created, false));
    let view = p.view().publication.expect("its pull request");
    assert_eq!((view.state, view.unpublished, view.unchanged), (PublicationState::Created, 0, false));

    // Closed on the forge, then reopened with nothing new: the next click finds it open as it is, and says so.
    p.lists("list.json", &[p.request("CLOSED", &first)]);
    assert!(p.publish(false).await.is_err(), "a closed pull request is refused");
    p.lists("list.json", &[p.request("OPEN", &first)]);
    let reopened = p.publish(false).await.unwrap();
    assert_eq!(
        (reopened.state, reopened.unchanged, reopened.error.as_ref(), reopened.url.as_deref()),
        (PublicationState::Found, true, None, Some(PULL))
    );
    assert_eq!(p.fixture.pushes().len(), 1, "still nothing pushed");
    assert_eq!(p.row().unwrap().state, PublicationState::Found);
}

#[tokio::test]
async fn the_body_lists_every_delivery_and_marks_kept_ones() {
    let p = Project::new(Forge::Github);
    let (first, _) = p.deliver(TITLE, REQUEST, "export.csv").await;
    let (kept, _) = p.start("Import orders", "Import the orders.", "orders.csv").await;
    move_on(&p.h).await;
    assert_eq!(turn_of(&p.h, &kept.id).unwrap().state, TurnState::Kept);
    let (dropped, _) = p.start("Drop the archive", "Drop the archive.", "archive.txt").await;
    p.h.engine.cancel_work_item(&dropped.id).await.unwrap();
    settle().await;
    p.h.engine.discard_delivery_changes(&dropped.id).await.unwrap();
    assert_eq!(turn_of(&p.h, &dropped.id).unwrap().state, TurnState::Discarded);
    let (last, pin) = p.deliver("Add totals", TOTALS, "totals.csv").await;
    p.opens_it(&pin);

    p.publish(false).await.unwrap();

    let body = std::fs::read_to_string(p.fixture.state("body.md")).unwrap();
    let outcome = task_of(&p.h, &kept.id).await.outcome.expect("how it stopped");
    let expected = format!(
        "{BRANCH_INTRO}\n\n{}\n\n## Import orders\n\n### Needs you\nKept after it stopped ({outcome}). Its changes were not reviewed as \
         a whole.\nCommits: {}\n\n{}\n\nCandidate commit: {pin}\n",
        done_section(&p.h, &first, QUOTED),
        commits(&turn_of(&p.h, &kept.id).unwrap()),
        done_section(&p.h, &last, &format!("> {TOTALS}"))
    );
    assert_eq!(body, expected);
    assert!(!body.contains("Drop the archive"), "a discarded delivery is left out");
}

#[tokio::test]
async fn a_long_branch_body_is_shortened_from_the_oldest_delivery() {
    let p = Project::new(Forge::Github);
    let (_, pin) = p.deliver(TITLE, REQUEST, "export.csv").await;
    // 32 earlier deliveries, each asking 2,500 characters, which the description cuts to 2,000: over 60,000 in all.
    p.ended_before(32, "2000-01-02", |n| (format!("Earlier delivery {n:02}"), "r".repeat(2_500)));
    p.opens_it(&pin);

    p.publish(false).await.unwrap();

    let body = std::fs::read_to_string(p.fixture.state("body.md")).unwrap();
    let length = body.chars().count();
    assert!(length <= 60_000, "{length}");
    assert!(!body.contains("Earlier deliveries:"), "dropping requests was enough");
    let sections: Vec<&str> = body.split("\n\n## ").skip(1).collect();
    let titles: Vec<&str> = sections.iter().map(|section| section.lines().next().unwrap()).collect();
    let mut all: Vec<String> = (0..32).map(|n| format!("Earlier delivery {n:02}")).collect();
    all.push(TITLE.into());
    assert_eq!(titles, all, "every delivery, oldest first");
    let asked: Vec<bool> = sections.iter().map(|section| section.contains("\n\n### Summary\n\n")).collect();
    let dropped = asked.iter().take_while(|asked| !**asked).count();
    assert!(dropped > 0 && asked[dropped..].iter().all(|asked| *asked), "the oldest lose their requests: {asked:?}");
    let request = format!("### Summary\n\n> {}…", "r".repeat(2_000));
    assert!(sections[dropped].contains(&format!("{request}\n\nCommits: ")), "a request is cut to 2,000 characters");
    assert!(length + request.chars().count() + 2 > 60_000, "no more requests than it must lose");

    // 30 more, older still, with titles of 2,500 characters: dropping every request is not enough.
    let long = |n: usize| format!("Older delivery {n:02} {}", "t".repeat(2_500));
    p.ended_before(30, "2000-01-01", |n| (long(n), "Something older.".into()));
    p.lists("edited.json", &[p.request("OPEN", &pin)]);
    let updated = p.publish(false).await.unwrap();

    assert_eq!(updated.state, PublicationState::Updated);
    let edited = std::fs::read_to_string(p.fixture.state("edited.md")).unwrap();
    assert!(edited.chars().count() <= 60_000, "{}", edited.chars().count());
    assert!(!edited.contains("\n\n### Summary\n\n"), "every request goes first");
    let earlier =
        edited.lines().find_map(|line| line.strip_prefix("Earlier deliveries: ")).expect("the oldest, folded");
    let folded: usize = earlier.parse().unwrap();
    let titles: Vec<&str> = edited.split("\n\n## ").skip(1).map(|section| section.lines().next().unwrap()).collect();
    let mut all: Vec<String> = (0..30).map(long).collect();
    all.extend((0..32).map(|n| format!("Earlier delivery {n:02}")));
    all.push(TITLE.into());
    assert!(folded > 0 && folded < 30, "{folded}");
    assert_eq!(titles, all[folded..], "the oldest are folded into one line");
    assert!(edited.starts_with(&format!("{BRANCH_INTRO}\n\nEarlier deliveries: {folded}\n\n## Older delivery")));
    assert!(edited.ends_with(&format!("Candidate commit: {pin}\n")));
}

/// The pull request Sonata opened was merged on the forge: a later delivery is not pushed to it, and the PM is told
/// to start a new branch.
async fn merged(forge: Forge) {
    let p = Project::new(forge);
    let (_, first) = p.deliver(TITLE, REQUEST, "export.csv").await;
    p.opens_it(&first);
    p.publish(false).await.unwrap();
    p.deliver("Add totals", TOTALS, "totals.csv").await;
    p.lists("list.json", &[p.request("MERGED", &first)]);
    p.lists(p.edit_files().1, &[p.request("OPEN", &first)]);

    let result = p.publish(false).await;

    let message = match &result {
        Err(CoreError::Refused(refusal)) => refusal.to_string(),
        other => panic!("expected a refusal, got {other:?}"),
    };
    assert!(message.contains("Start a new branch"), "{message}");
    assert_eq!(refused(result), ("publicationBranchMerged".into(), json!({ "url": PULL })));
    let row = p.row().unwrap();
    assert_eq!(
        (row.state, row.url.as_deref(), row.number.as_deref(), row.error.as_ref()),
        (PublicationState::Merged, Some(PULL), Some("7"), None)
    );
    assert_eq!(row.head_sha.as_deref(), Some(first.as_str()), "the pull request holds what it held");
    assert_eq!(p.fixture.remote_branch(BRANCH), Some(first), "nothing is pushed to a merged pull request's branch");
    assert_eq!(p.fixture.pushes().len(), 1);
    assert_eq!(p.asked(), p.said(&["list", "create", "list", "list"]), "it looked, and changed nothing");
}

#[tokio::test]
async fn a_merged_pull_request_is_refused_with_a_pointer_to_start_a_new_branch() {
    merged(Forge::Github).await;
}

#[tokio::test]
async fn a_merged_gitlab_merge_request_is_refused_with_a_pointer_to_start_a_new_branch() {
    merged(Forge::Gitlab).await;
}

#[tokio::test]
async fn a_closed_pull_request_for_the_branch_points_to_start_a_new_branch() {
    let p = Project::new(Forge::Github);
    let (_, first) = p.deliver(TITLE, REQUEST, "export.csv").await;
    p.opens_it(&first);
    p.publish(false).await.unwrap();
    let (second, head) = p.deliver("Add totals", TOTALS, "totals.csv").await;
    p.lists("list.json", &[p.request("CLOSED", &first)]);

    let result = p.publish(false).await;

    let message = match &result {
        Err(CoreError::Refused(refusal)) => refusal.to_string(),
        other => panic!("expected a refusal, got {other:?}"),
    };
    assert!(message.contains("Reopen it, or start a new branch"), "{message}");
    assert_eq!(refused(result), ("publicationBranchClosed".into(), json!({ "url": PULL })));
    let row = p.row().unwrap();
    assert_eq!((row.state, row.number.as_deref(), row.error), (PublicationState::Closed, Some("7"), None));
    assert_eq!(p.fixture.remote_branch(BRANCH), Some(first.clone()), "nothing is pushed to a closed one's branch");
    assert_eq!(p.asked(), ["pr list", "pr create", "pr list", "pr list"]);

    // Reopened on the forge, beside an older one that stays closed: an open one is the branch's, and the next press
    // brings it up to date as usual.
    let older = json!({ "url": "https://forge.test/acme/app/pull/3", "state": "CLOSED", "headRefName": BRANCH,
        "baseRefName": "main", "isCrossRepository": false, "number": 3 });
    p.lists("list.json", &[older.clone(), p.request("OPEN", &first)]);
    p.lists("edited.json", &[older, p.request("OPEN", &head)]);
    let updated = p.publish(false).await.unwrap();

    assert_eq!(
        (updated.state, updated.number.as_deref(), updated.url.as_deref(), updated.head_turn.as_deref()),
        (PublicationState::Updated, Some("7"), Some(PULL), Some(second.id.as_str()))
    );
    assert_eq!(p.fixture.remote_branch(BRANCH), Some(head));
    assert_eq!(p.asked()[4..], ["pr list", "pr list", "pr edit", "pr list"]);
}

#[tokio::test]
async fn a_rejected_push_says_not_fast_forward() {
    let p = Project::new(Forge::Github);
    let (_, first) = p.deliver(TITLE, REQUEST, "export.csv").await;
    p.opens_it(&first);
    p.publish(false).await.unwrap();
    let theirs = p.repo.git(&["commit-tree", &format!("{first}^{{tree}}"), "-p", &first, "-m", "By hand"]);
    p.push_by_hand(&theirs);
    let (_, head) = p.deliver("Add totals", TOTALS, "totals.csv").await;

    assert_eq!(refused(p.publish(false).await), ("publicationNotFastForward".into(), json!({})));

    assert_eq!(p.fixture.remote_branch(BRANCH), Some(theirs), "the forge's branch is as it was");
    let row = p.row().unwrap();
    assert_eq!(row.state, PublicationState::Failed);
    assert_eq!(row.error.map(|e| e.code), Some("publicationNotFastForward".into()));
    assert_eq!(row.head_sha.as_deref(), Some(first.as_str()), "the pull request holds what it held");
    assert!(!p.asked().contains(&"pr edit".to_string()), "the description is left alone");
    assert!(global_log().text().contains("[rejected]"), "Git's words are logged");
    assert_ne!(p.fixture.remote_branch(BRANCH), Some(head));
}

/// The update pushed, then the forge's tool failed to rewrite the description: the push is recorded and the PM is told
/// why. Trying again only rewrites the description.
async fn an_edit_that_fails(forge: Forge) {
    let p = Project::new(forge);
    let (_, first) = p.deliver(TITLE, REQUEST, "export.csv").await;
    p.opens_it(&first);
    let opened = p.publish(false).await.unwrap();
    let (second, head) = p.deliver("Add totals", TOTALS, "totals.csv").await;
    p.fixture.answer(p.edit_files().0, "HTTP 502: the forge could not save the description");

    let (code, params) = refused(p.publish(false).await);

    assert_eq!((code.as_str(), params["program"].as_str()), ("publicationUpdateProgramFailed", Some(p.cli())));
    assert!(params["said"].as_str().unwrap().contains("HTTP 502"), "{params}");
    let row = p.row().unwrap();
    assert_eq!(row.state, PublicationState::Failed);
    assert_eq!(row.error.as_ref().map(|e| e.code.as_str()), Some("publicationUpdateProgramFailed"));
    assert_eq!(
        (row.head_sha.as_deref(), row.head_turn.as_deref()),
        (Some(head.as_str()), Some(second.id.as_str())),
        "the push happened"
    );
    assert_eq!((row.body_sha256, row.url.as_deref()), (opened.body_sha256, Some(PULL)), "the description is unchanged");
    assert_eq!(p.fixture.remote_branch(BRANCH), Some(head.clone()));

    std::fs::remove_file(p.fixture.state(p.edit_files().0)).unwrap();
    p.lists("list.json", &[p.request("OPEN", &head)]);
    let updated = p.publish(false).await.unwrap();

    assert_eq!((updated.state, updated.error), (PublicationState::Updated, None));
    assert_eq!(p.fixture.pushes().len(), 2, "pushed once for the update");
    let edited = std::fs::read_to_string(p.fixture.state("edited.md")).unwrap();
    assert_eq!(updated.body_sha256.as_deref(), Some(hash(edited.as_bytes()).as_str()));
}

#[tokio::test]
async fn an_update_whose_edit_fails_records_the_push_and_says_why() {
    an_edit_that_fails(Forge::Github).await;
}

#[tokio::test]
async fn a_gitlab_update_whose_edit_fails_records_the_push_and_says_why() {
    an_edit_that_fails(Forge::Gitlab).await;
}

#[tokio::test]
async fn a_found_pull_request_keeps_its_description_on_update() {
    let p = Project::new(Forge::Github);
    let (first, head) = p.deliver(TITLE, REQUEST, "export.csv").await;
    p.push_by_hand(&head);
    p.lists("list.json", &[p.request("OPEN", &head)]);

    let found = p.publish(false).await.unwrap();

    assert_eq!(
        (found.state, found.number.as_deref(), found.opened, found.behind),
        (PublicationState::Found, Some("7"), false, false)
    );
    assert_eq!(
        (found.head_sha.as_deref(), found.head_turn.as_deref(), found.title.as_ref()),
        (Some(head.as_str()), Some(first.id.as_str()), None)
    );
    assert!(p.fixture.pushes().is_empty(), "nothing is pushed");

    let (second, later) = p.deliver("Add totals", TOTALS, "totals.csv").await;
    let updated = p.publish(false).await.unwrap();

    assert_eq!(
        (updated.state, updated.head_sha.as_deref(), updated.head_turn.as_deref(), updated.opened),
        (PublicationState::Updated, Some(later.as_str()), Some(second.id.as_str()), false)
    );
    assert_eq!(p.fixture.remote_branch(BRANCH), Some(later), "the update is pushed");
    assert_eq!(p.asked(), ["pr list", "pr list", "pr list"], "its description is never rewritten");
    assert!(!p.fixture.state("edited.md").exists());
}

/// Someone opened a pull request for the branch after Sonata's first look: Sonata's create fails, as the forge's tool
/// refuses a second one for the branch, and the look after it lists theirs. It has the pin, which Sonata pushed, but
/// it is recorded as found, and an update pushes to it without rewriting its description.
async fn opened_by_someone_before_the_create(forge: Forge) {
    let p = Project::new(forge);
    let (first, pin) = p.deliver(TITLE, REQUEST, "export.csv").await;
    p.lists("taken.json", &[p.request("OPEN", &pin)]);

    let found = p.publish(false).await.unwrap();

    assert_eq!(p.asked(), p.said(&["list", "create", "list"]));
    assert_eq!(
        (found.state, found.url.as_deref(), found.number.as_deref(), found.opened, found.error.as_ref()),
        (PublicationState::Found, Some(PULL), Some("7"), false, None)
    );
    assert_eq!(
        (found.head_sha.as_deref(), found.head_turn.as_deref(), found.behind),
        (Some(pin.as_str()), Some(first.id.as_str()), false),
        "the pin was pushed, and the pull request follows the branch"
    );
    assert_eq!(p.row().unwrap(), found);

    let (second, head) = p.deliver("Add totals", TOTALS, "totals.csv").await;
    let updated = p.publish(false).await.unwrap();

    assert_eq!(
        (updated.state, updated.opened, updated.head_sha.as_deref(), updated.head_turn.as_deref()),
        (PublicationState::Updated, false, Some(head.as_str()), Some(second.id.as_str()))
    );
    assert_eq!(p.fixture.remote_branch(BRANCH), Some(head), "the update is pushed");
    assert_eq!(p.asked(), p.said(&["list", "create", "list", "list", "list"]), "its description is never rewritten");
    assert!(!p.fixture.state("edited.md").exists());
}

#[tokio::test]
async fn a_pull_request_someone_opened_before_the_create_is_found_and_keeps_its_description() {
    opened_by_someone_before_the_create(Forge::Github).await;
}

#[tokio::test]
async fn a_merge_request_someone_opened_before_the_create_is_found_and_keeps_its_description() {
    opened_by_someone_before_the_create(Forge::Gitlab).await;
}

#[tokio::test]
async fn a_pull_request_listed_after_a_create_that_failed_is_found_even_when_the_create_opened_it() {
    let p = Project::new(Forge::Github);
    let (_, pin) = p.deliver(TITLE, REQUEST, "export.csv").await;
    // `pr create` opens it and then fails: Sonata can't tell it from one someone else opened.
    p.opens_it(&pin);
    p.fixture.switch("fail_after");

    let found = p.publish(false).await.unwrap();

    assert_eq!(
        (found.state, found.url.as_deref(), found.number.as_deref(), found.opened, found.error.as_ref()),
        (PublicationState::Found, Some(PULL), Some("7"), false, None)
    );
    assert_eq!(p.asked(), ["pr list", "pr create", "pr list"], "opened once");
}

/// Another forge repository, `someone/app` on the same forge, which the fake `ssh` serves from
/// `remotes/someone/app.git`.
const FORK: &str = "ssh://forge.test/someone/app.git";

/// `request`, as the forge lists it at `url` with the number `number`.
fn numbered(mut request: Value, url: &str, number: u64) -> Value {
    request["url"] = json!(url);
    request["number"] = json!(number);
    request
}

#[tokio::test]
async fn a_pull_request_of_the_same_number_in_another_repository_is_found_and_keeps_its_description() {
    let p = Project::new(Forge::Github);
    let (_, head) = p.deliver(TITLE, REQUEST, "export.csv").await;
    p.opens_it(&head);
    let opened = p.publish(false).await.unwrap();
    assert_eq!((opened.number.as_deref(), opened.opened), (Some("7"), true));
    // Delivery setup now publishes to another repository, where someone else opened a pull request for the same
    // branch, which has the same number.
    bare(&p.fixture.root().join("remotes/someone/app.git"));
    p.publish_through("fork", FORK);
    in_fixture(p.repo.path(), &p.fixture.bin(), &["push", "-q", "fork", &format!("{head}:refs/heads/{BRANCH}")]);
    let theirs = "https://forge.test/someone/app/pull/7";
    p.lists("list.json", &[numbered(p.request("OPEN", &head), theirs, 7)]);
    // A later delivery, so that an update would push it and rewrite the description.
    p.deliver("Add totals", TOTALS, "totals.csv").await;

    let found = p.publish(false).await.unwrap();

    assert_eq!(p.asked(), ["pr list", "pr create", "pr list", "pr list"], "its description is never rewritten");
    assert!(!p.fixture.state("edited.md").exists());
    assert_eq!(p.fixture.calls("gh")[3].args[2], "--repo=forge.test/someone/app", "it looked in the new repository");
    assert_eq!(p.fixture.pushes().len(), 1, "nothing is pushed to it");
    assert_eq!(git_in(&p.fixture.root().join("remotes/someone/app.git"), &["rev-parse", BRANCH]), head);
    assert_eq!(
        (found.state, found.url.as_deref(), found.number.as_deref(), found.opened, found.behind),
        (PublicationState::Found, Some(theirs), Some("7"), false, true)
    );
    assert_eq!(
        (found.repository.as_str(), found.remote.as_str(), found.remote_url.as_str()),
        ("forge.test/someone/app", "fork", FORK)
    );
    assert_eq!(
        (found.head_sha.as_deref(), found.head_turn.as_ref(), found.title.as_ref(), found.body_sha256.as_ref()),
        (Some(head.as_str()), None, None, None),
        "nothing Sonata knew of the first repository's pull request"
    );
    assert_eq!(found.unpublished, 2, "it has neither delivery from Sonata");
    assert_eq!(found.created_at, opened.created_at);
    assert_eq!(p.row().unwrap(), BranchPublication { unpublished: 0, ..found });
}

#[tokio::test]
async fn a_pull_request_sonata_knew_in_another_repository_needs_no_confirmation_to_open_one() {
    let p = Project::new(Forge::Github);
    let (_, head) = p.deliver(TITLE, REQUEST, "export.csv").await;
    p.opens_it(&head);
    p.publish(false).await.unwrap();
    bare(&p.fixture.root().join("remotes/someone/app.git"));
    p.publish_through("fork", FORK);
    let theirs = "https://forge.test/someone/app/pull/3";
    p.fixture.answer("list.json", "[]");
    p.fixture.answer("created.url", theirs);
    p.lists("created.json", &[numbered(p.request("OPEN", &head), theirs, 3)]);

    let published = p.publish(false).await.unwrap();

    assert_eq!(
        (published.confirm_create, published.state, published.url.as_deref(), published.number.as_deref()),
        (false, PublicationState::Created, Some(theirs), Some("3"))
    );
    assert!(published.opened);
    assert_eq!(p.asked(), ["pr list", "pr create", "pr list", "pr list", "pr create", "pr list"]);
    assert_eq!(p.fixture.calls("gh")[4].args[2], "--repo=forge.test/someone/app");
    assert_eq!(git_in(&p.fixture.root().join("remotes/someone/app.git"), &["rev-parse", BRANCH]), head);
}

#[tokio::test]
async fn another_remote_for_the_same_repository_keeps_the_pull_request_sonata_opened() {
    let p = Project::new(Forge::Github);
    let (_, first) = p.deliver(TITLE, REQUEST, "export.csv").await;
    p.opens_it(&first);
    p.publish(false).await.unwrap();
    // The same forge repository, through another remote and another address.
    p.publish_through("mirror", "git@forge.test:acme/app.git");
    let (second, head) = p.deliver("Add totals", TOTALS, "totals.csv").await;
    p.lists(p.edit_files().1, &[p.request("OPEN", &head)]);

    let updated = p.publish(false).await.unwrap();

    assert_eq!(
        (updated.state, updated.number.as_deref(), updated.opened, updated.head_turn.as_deref()),
        (PublicationState::Updated, Some("7"), true, Some(second.id.as_str()))
    );
    assert_eq!(
        (updated.repository.as_str(), updated.remote.as_str(), updated.remote_url.as_str()),
        ("forge.test/acme/app", "mirror", "git@forge.test:acme/app.git")
    );
    assert_eq!(
        p.asked(),
        p.said(&["list", "create", "list", "list", "list", "edit", "list"]),
        "it rewrote its description"
    );
    assert_eq!(p.fixture.remote_branch(BRANCH), Some(head));
}

#[tokio::test]
async fn one_publication_per_branch_at_a_time() {
    let p = Arc::new(Project::new(Forge::Github));
    let (_, head) = p.deliver(TITLE, REQUEST, "export.csv").await;
    p.opens_it(&head);
    p.fixture.switch("list_waits");
    let first = tokio::spawn({
        let p = p.clone();
        async move { p.publish(false).await }
    });
    let deadline = Instant::now() + Duration::from_secs(20);
    while p.fixture.calls("gh").is_empty() {
        assert!(Instant::now() < deadline, "the first attempt never looked");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    assert_eq!(refused(p.publish(false).await), ("publicationBranchUnderway".into(), json!({})));

    p.fixture.switch("release");
    assert_eq!(first.await.unwrap().unwrap().state, PublicationState::Created);
    assert_eq!(p.fixture.pushes().len(), 1);
}

#[tokio::test]
async fn start_a_new_branch_is_refused_while_its_pull_request_is_being_updated() {
    let p = Arc::new(Project::new(Forge::Github));
    let (_, first) = p.deliver(TITLE, REQUEST, "export.csv").await;
    p.opens_it(&first);
    p.publish(false).await.unwrap();
    let (_, head) = p.deliver("Add totals", TOTALS, "totals.csv").await;
    p.lists("edited.json", &[p.request("OPEN", &head)]);
    let looked = p.fixture.calls("gh").len();
    p.fixture.switch("list_waits");
    let update = tokio::spawn({
        let p = p.clone();
        async move { p.publish(false).await }
    });
    let deadline = Instant::now() + Duration::from_secs(20);
    while p.fixture.calls("gh").len() == looked {
        assert!(Instant::now() < deadline, "the update never looked");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let branch = p.branch();

    assert_eq!(refused(p.h.engine.start_new_branch(&branch.id)), ("projectBranchPublishing".into(), json!({})));

    p.fixture.switch("release");
    assert_eq!(update.await.unwrap().unwrap().state, PublicationState::Updated);
    assert_eq!(p.branch(), branch, "the branch is as it was");
}

#[tokio::test]
async fn editing_left_by_a_crash_reads_as_failed() {
    let h = harness_after(|_| {});
    let db = rusqlite::Connection::open(h.paths.db_path()).unwrap();
    for (id, status) in [("editing", "ready"), ("pushing", "retired"), ("first", "retired"), ("creating", "retired")] {
        db.execute(
            "INSERT INTO project_branches (id, project_id, repository, path, branch, base_branch, base_sha, status, \
             created_at) VALUES (?1, ?2, '/code/shop', ?3, 'sonata/default', 'main', ?4, ?5, '2026-01-01T00:00:00.000Z')",
            rusqlite::params![id, DEFAULT_PROJECT, format!("/data/branch-{id}/code"), "a".repeat(40), status],
        )
        .unwrap();
    }
    db.execute(
        "INSERT INTO project_branches (id, project_id, repository, path, branch, base_branch, base_sha, status, \
         created_at) VALUES ('updated', ?1, '/code/shop', '/data/branch-updated/code', 'sonata/default', 'main', ?2, \
         'retired', '2026-01-01T00:00:00.000Z')",
        rusqlite::params![DEFAULT_PROJECT, "a".repeat(40)],
    )
    .unwrap();
    let store = Store::open(&h.paths.db_path()).unwrap();
    let row = |id: &str, state: PublicationState, number: Option<&str>| BranchPublication {
        branch_id: id.into(),
        project_id: DEFAULT_PROJECT.into(),
        forge: Forge::Github,
        repository: "forge.test/acme/app".into(),
        remote: "origin".into(),
        remote_url: ORIGIN.into(),
        branch: BRANCH.into(),
        target: "main".into(),
        number: number.map(Into::into),
        opened: number.is_some(),
        head_sha: Some("c".repeat(40)),
        head_turn: Some("turn".into()),
        title: Some(BRANCH_TITLE.into()),
        body_sha256: Some("b".repeat(64)),
        state,
        url: number.map(|_| PULL.into()),
        error: None,
        behind: false,
        created_at: "2026-01-01T00:00:00.000Z".into(),
        updated_at: "2026-01-01T00:00:00.000Z".into(),
        unpublished: 0,
        confirm_create: false,
        unchanged: false,
    };
    let updated = row("updated", PublicationState::Updated, Some("7"));
    for saved in [
        row("editing", PublicationState::Editing, Some("7")),
        row("pushing", PublicationState::Pushing, Some("7")),
        row("first", PublicationState::Pushing, None),
        row("creating", PublicationState::Creating, None),
        updated.clone(),
    ] {
        store.save_branch_publication(&saved).unwrap();
    }

    let next = relaunch(&h);
    next.engine.recover().await.unwrap();

    let now = |id: &str| Store::open(&next.paths.db_path()).unwrap().branch_publication(id).unwrap().unwrap();
    let editing = now("editing");
    assert_eq!(
        (editing.state, editing.url.as_deref(), editing.number.as_deref(), editing.head_sha),
        (PublicationState::Failed, Some(PULL), Some("7"), Some("c".repeat(40))),
        "the push had finished"
    );
    let stopped = |error: &str| problem("publicationUpdateFailed", json!({ "error": error }));
    assert_eq!(editing.error, stopped("Sonata stopped while it rewrote the pull request's description."));
    let pushing = now("pushing");
    assert_eq!((pushing.state, pushing.url.as_deref()), (PublicationState::Failed, Some(PULL)));
    assert_eq!(pushing.error, stopped("Sonata stopped while it pushed the branch."));
    let first = now("first");
    assert_eq!(first.state, PublicationState::Failed);
    assert_eq!(first.error.map(|e| e.code), Some("publicationFailed".into()));
    let creating = now("creating");
    assert_eq!((creating.state, creating.error), (PublicationState::Uncertain, None));
    assert_eq!(now("updated"), updated);
}

#[tokio::test]
async fn legacy_delivery_publications_still_open_and_read() {
    let d = delivered().await;
    d.forge_opens_it();

    let published = d.publish(false).await.unwrap();

    assert_eq!((published.state, published.url.as_deref()), (PublicationState::Created, Some(PULL)));
    assert_eq!(d.h.engine.delivery_publication(&d.task.id).unwrap(), Some(published.clone()));
    let view = d.h.engine.publication_view(&d.task.id).unwrap();
    assert_eq!(view.publication, Some(published));
    let gh = d.fixture.calls("gh");
    assert!(gh[0].args.last().unwrap().ends_with(",headRefOid"), "the delivery's own look is as it was: {gh:?}");
    let store = Store::open(&d.h.paths.db_path()).unwrap();
    assert!(store.branch_publications().unwrap().is_empty(), "nothing moves into the branches' table");
}

/// Every row of `table`, each column as SQLite keeps it.
fn table_rows(conn: &rusqlite::Connection, table: &str) -> Vec<Vec<rusqlite::types::Value>> {
    let mut statement = conn.prepare(&format!("SELECT * FROM {table} ORDER BY rowid")).unwrap();
    let count = statement.column_count();
    let rows = statement.query_map([], |r| (0..count).map(|i| r.get(i)).collect()).unwrap();
    rows.map(Result::unwrap).collect()
}

/// The backups in the data folder.
fn backups(dir: &Path) -> Vec<String> {
    let names = std::fs::read_dir(dir).unwrap().filter_map(|e| e.ok());
    names.map(|e| e.file_name().to_string_lossy().into_owned()).filter(|name| name.ends_with(".bak")).collect()
}

#[test]
fn a_database_from_before_branch_publications_opens_with_its_publications_unchanged() {
    let h = harness_after(|_| {});
    let old = DeliveryPublication { behind: false, ..found_behind("old") };
    Store::open(&h.paths.db_path()).unwrap().save_delivery_publication(&old).unwrap();
    let conn = rusqlite::Connection::open(h.paths.db_path()).unwrap();
    let before = table_rows(&conn, "delivery_publications");
    conn.execute_batch("DROP TABLE branch_publications; PRAGMA user_version=27;").unwrap();
    drop(conn);
    let version =
        |conn: &rusqlite::Connection| conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap();

    let next = relaunch(&h);

    let conn = rusqlite::Connection::open(next.paths.db_path()).unwrap();
    assert_eq!(version(&conn), LATEST);
    assert!(backups(&next.paths.data_dir).is_empty(), "an added table needs no backup");
    assert_eq!(table_rows(&conn, "delivery_publications"), before, "the delivery's publication is as it was");
    assert_eq!(next.engine.delivery_publication("old").unwrap(), Some(old.clone()));
    assert!(Store::open(&next.paths.db_path()).unwrap().branch_publications().unwrap().is_empty());
    conn.execute(
        "INSERT INTO project_branches (id, project_id, repository, path, branch, base_branch, base_sha, status, \
         created_at) VALUES ('b1', ?1, '/code/shop', '/data/branch-b1/code', 'sonata/default', 'main', ?2, 'ready', \
         '2026-01-01T00:00:00.000Z')",
        rusqlite::params![DEFAULT_PROJECT, "a".repeat(40)],
    )
    .unwrap();
    let publication = |table: &str, key: &str, id: &str| {
        conn.execute(
            &format!(
                "INSERT INTO {table} ({key}, project_id, forge, repository, remote, remote_url, branch, target, state, \
                 created_at, updated_at) VALUES (?1, ?2, 'github', 'forge.test/acme/app', 'origin', ?3, 'sonata/x', \
                 'main', 'merged', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')"
            ),
            rusqlite::params![id, DEFAULT_PROJECT, ORIGIN],
        )
    };
    publication("branch_publications", "branch_id", "b1").unwrap();
    assert!(publication("delivery_publications", "work_item_id", "t1").is_err(), "a delivery's is never merged");
    conn.execute_batch("PRAGMA user_version=27;").unwrap();
    drop(conn);

    let rewound = relaunch(&next);

    let conn = rusqlite::Connection::open(rewound.paths.db_path()).unwrap();
    assert_eq!(version(&conn), LATEST);
    assert!(backups(&rewound.paths.data_dir).is_empty());
    assert_eq!(table_rows(&conn, "delivery_publications"), before);
    let kept = rewound.engine.branch_publication_view("b1").unwrap().publication.expect("the branch's publication");
    assert_eq!(kept.state, PublicationState::Merged);
}

#[tokio::test]
async fn a_user_edited_body_is_preserved_on_both_forges() {
    for forge in [Forge::Github, Forge::Gitlab] {
        let p = Project::new(forge);
        let (_, first) = p.deliver(TITLE, REQUEST, "export.csv").await;
        p.opens_it(&first);
        p.publish(false).await.unwrap();
        let mut request = p.request("OPEN", &first);
        request[if forge == Forge::Github { "body" } else { "description" }] = json!("My notes");
        p.lists("list.json", &[request]);
        p.deliver("Totals", TOTALS, "totals.csv").await;
        p.publish(false).await.unwrap();
        assert!(!p.fixture.state("edited.md").exists());
    }
}

#[tokio::test]
async fn drafts_keep_private_paths_and_credentials_local() {
    for forge in [Forge::Github, Forge::Gitlab] {
        let p = Project::new(forge);
        let (_, head) = p
            .deliver(
                "Cookie: session=example",
                "/Users/private/report.log pwd=example github_pat_example",
                "export.csv",
            )
            .await;
        p.opens_it(&head);
        p.publish(false).await.unwrap();
        let body = std::fs::read_to_string(p.fixture.state("body.md")).unwrap();
        assert!(!body.contains("example") && !body.contains("/Users/"), "{body}");
        for section in ["Summary", "Review focus", "Needs you", "Requirements", "Reviews", "Evidence"] {
            assert!(body.contains(section), "{body}");
        }
    }
}

#[tokio::test]
async fn both_forges_distinguish_skips_and_independent_reviews_on_one_branch() {
    for forge in [Forge::Github, Forge::Gitlab] {
        let p = Project::new(forge);
        let (_, reviewed) = p.deliver(TITLE, REQUEST, "export.csv").await;
        let engine = &p.h.engine;
        let mut quick = build_workflow(&p.writer, &p.reviewer);
        quick.name = "Docs".into();
        quick.def.steps[0].quality = Some(QualityRule::Implement);
        quick.def.steps[1].quality = Some(QualityRule::Review);
        quick.def.steps[1].review.as_mut().unwrap().scaled = true;
        let quick = engine.create_workflow(quick).unwrap();
        engine
            .save_delivery_settings(DeliverySettingsInput {
                repository: p.repo.path().display().to_string(),
                base_branch: "main".into(),
                separate_copies: true,
                workflows: engine.list_workflows().unwrap().into_iter().map(|w| w.id).collect(),
                test_command: "npm test".into(),
                qa_guide: Default::default(),
                test_environment: String::new(),
                browser_qa: false,
                roles: DeliveryRoles::default(),
                allow_no_review: true,
                publication: Some(PublicationInput { forge, remote: "origin".into(), target: "main".into() }),
            })
            .unwrap();
        let task = engine
            .create_work_item(NewWorkItem {
                parent_id: None,
                title: "Update README".into(),
                instructions: "Explain export options".into(),
                executor: Executor::Workflow { name: quick.name },
                manual_start: false,
                depends_on: vec![],
                files: vec![],
                review_depth: ReviewDepth::None,
            })
            .unwrap();
        settle().await;
        let dir = PathBuf::from(delivery_code(&p.h, &task.id).unwrap().path);
        std::fs::write(dir.join("README.md"), "Export all rows.\n").unwrap();
        git_in(&dir, &["add", "README.md"]);
        git_in(&dir, &["commit", "-qm", "Explain export options"]);
        let head = git_in(&dir, &["rev-parse", "HEAD"]);
        let log = p.h.paths.data_dir.join("run.log");
        std::fs::write(&log, "passing").unwrap();
        let receipt = serde_json::from_value(json!({
            "version":3,"stage":"implement_change","verdict":"passed","specs":[],"coverage":[],
            "checks":[{"name":"tests","command":"npm test","exit_code":0,"status":"passed","evidence":[log]}],
            "quality":{"risk":{"category":"documentation","reason":"README only"},"no_live_reason":"text only"}
        }))
        .unwrap();
        let command = BridgeCommand::Result {
            body: "Wrote the guide".into(),
            receipt: Some(receipt),
            files: vec![log.display().to_string()],
            outcome: None,
            verdict: None,
            decision: None,
            lesson: None,
        };
        let pane = pane(&p.h, &open_session(&p.h, &p.writer));
        let sent = engine.handle_bridge(request(&pane, command)).await;
        assert!(sent.ok, "{sent:?}");
        finish_turn(&p.h, &pane).await;
        settle().await;
        let done = task_of(&p.h, &task.id).await;
        assert_eq!(done.outcome.as_deref(), Some("succeeded"));
        // A skip cannot authorize publication. A later independently reviewed commit can.
        assert_eq!(
            engine
                .get_workflow_run(done.workflow_run_id.as_ref().unwrap())
                .unwrap()
                .visits
                .last()
                .unwrap()
                .outcome
                .as_deref(),
            Some("skipped")
        );
        let (_, pin) = p.deliver("Add totals", TOTALS, "totals.csv").await;
        p.opens_it(&pin);
        p.publish(false).await.unwrap();
        let body = std::fs::read_to_string(p.fixture.state("body.md")).unwrap();
        assert_eq!(body.matches("Review: passed").count(), 2, "{body}");
        assert!(body.contains(&format!("Review: passed, round 1, by `reviewer`, {reviewed}")), "{body}");
        assert!(
            body.contains(&format!(
                "Review: skipped, round 1, writer tests by `writer` substituted for independent review, {head}"
            )),
            "{body}"
        );
        assert!(body.contains("Independent review skipped."), "{body}");
    }
}
