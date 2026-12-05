mod support;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Barrier};

use bridge_proto::receipt::Verdict;
use bridge_proto::{BridgeCommand, BridgeRequest, BridgeResponse};
use sha2::{Digest, Sha256};
use sonata_core::model::*;
use sonata_core::orchestration::Executor;
use sonata_core::refusal::Refusal;
use sonata_core::store::Store;
use sonata_core::work_items::{NewWorkItem, WorkItem};
use sonata_core::CoreError;
use support::*;

struct Delivery {
    h: Harness,
    repo: GitRepo,
    writer: Bot,
    reviewer: Bot,
    /// Ticked in the delivery settings: it changes code.
    code: Workflow,
    /// Not ticked.
    other: Workflow,
}

/// A project whose code is a real Git checkout on `main`, with a workflow that changes code and one that does not.
fn delivery() -> Delivery {
    delivery_with(true)
}

fn delivery_with(separate_copies: bool) -> Delivery {
    let h = harness_after(|_| {});
    let repo = git_repo();
    let writer = h.engine.create_bot(claude_bot("Writer")).unwrap();
    let reviewer = h.engine.create_bot(codex_bot("Reviewer")).unwrap();
    let code = h.engine.create_workflow(write_and_review("Build", &writer, &reviewer)).unwrap();
    let other = h.engine.create_workflow(write_and_review("Notes", &writer, &reviewer)).unwrap();
    let settings = DeliverySettingsInput {
        repository: repo.path().display().to_string(),
        base_branch: "main".into(),
        separate_copies,
        workflows: vec![code.id.clone()],
        test_command: "npm test".into(),
        test_environment: "Start Postgres first.".into(),
        browser_qa: false,
        roles: DeliveryRoles::default(),
        publication: None,
    };
    h.engine.save_delivery_settings(settings).unwrap();
    Delivery { h, repo, writer, reviewer, code, other }
}

/// Write → Review (a verdict: passed → Done, changes_needed → Write; blocked has no arrow and pauses the run).
fn write_and_review(name: &str, writer: &Bot, reviewer: &Bot) -> NewWorkflow {
    let to = |to: &str, outcome: Option<&str>| Arrow { to: to.into(), outcome: outcome.map(Into::into) };
    let write = Step {
        instructions: "Write the change.".into(),
        arrows: vec![to("review", None)],
        ..Step::bot("write", "Write", &writer.id)
    };
    let review = Step {
        instructions: "Review the change.".into(),
        arrows: vec![to(DONE, Some("passed")), to("write", Some("changes_needed"))],
        verdict: Some(VerdictRule { evidence: Evidence::None }),
        ..Step::bot("review", "Review", &reviewer.id)
    };
    NewWorkflow {
        name: name.into(),
        when_to_use: String::new(),
        def: WorkflowDef {
            version: 2,
            start: Some("write".into()),
            steps: vec![write, review],
            start_pos: None,
            done_pos: None,
        },
    }
}

fn new_task(title: &str, executor: Executor, parent: Option<&WorkItem>, manual_start: bool) -> NewWorkItem {
    NewWorkItem {
        parent_id: parent.map(|p| p.id.clone()),
        title: title.into(),
        instructions: format!("{title}, please."),
        executor,
        manual_start,
        depends_on: vec![],
        files: vec![],
    }
}

fn run_by(workflow: &Workflow) -> Executor {
    Executor::Workflow { name: workflow.name.clone() }
}

/// A root task that runs `workflow` and starts at once.
fn task(d: &Delivery, workflow: &Workflow, title: &str) -> WorkItem {
    d.h.engine.create_work_item(new_task(title, run_by(workflow), None, false)).unwrap()
}

/// A root task that runs `workflow` and waits to be started.
fn waiting_task(d: &Delivery, workflow: &Workflow, title: &str) -> WorkItem {
    d.h.engine.create_work_item(new_task(title, run_by(workflow), None, true)).unwrap()
}

async fn item(d: &Delivery, id: &str) -> WorkItem {
    d.h.engine.list_work_items().await.unwrap().into_iter().find(|w| w.id == id).expect("the task")
}

fn copy_row(d: &Delivery, id: &str) -> Option<DeliveryWorkspace> {
    Store::open(&d.h.paths.db_path()).unwrap().delivery_copy(id).unwrap()
}

/// The folder of the task's copy and its evidence: `<data>/deliveries/<project>/<task>`.
fn task_folder(d: &Delivery, item: &WorkItem) -> PathBuf {
    d.h.paths.data_dir.join("deliveries").join(&item.project_id).join(&item.id)
}

fn suffix(id: &str) -> String {
    id[id.len() - 6..].to_lowercase()
}

fn worktrees(repo: &GitRepo) -> Vec<String> {
    let list = repo.git(&["worktree", "list", "--porcelain"]);
    list.lines().filter_map(|line| line.strip_prefix("worktree ")).map(str::to_string).collect()
}

fn branches(repo: &GitRepo) -> Vec<String> {
    repo.git(&["for-each-ref", "--format=%(refname)", "refs/heads"]).lines().map(str::to_string).collect()
}

fn canonical(path: &Path) -> String {
    path.canonicalize().unwrap().display().to_string()
}

fn only_session(h: &Harness, bot: &Bot) -> Session {
    let sessions = h.engine.sessions_of(&bot.id).unwrap();
    let [session] = &sessions[..] else { panic!("@{} has {} sessions", bot.handle, sessions.len()) };
    session.clone()
}

/// The workflow requests a session got, oldest first.
fn requests(h: &Harness, session: &Session) -> Vec<String> {
    let messages = h.engine.session_messages(&session.id).unwrap();
    let request = |m: &Message| m.workflow_mark.as_ref().is_some_and(|mark| mark.role == MarkRole::Request);
    messages
        .into_iter()
        .filter(|m| request(m) && m.recipient_session.as_ref() == Some(&session.id))
        .map(|m| m.body)
        .collect()
}

/// The message that started the task: a subtask's brief, or its workflow run's first request.
async fn request_of(d: &Delivery, id: &str) -> String {
    let task = item(d, id).await.execution.expect("a task");
    let message = task.request_message_id.expect("the task started");
    Store::open(&d.h.paths.db_path()).unwrap().get_message(&message).unwrap().expect("its message").body
}

/// The messages the bots received whose text contains `needle`.
fn received(h: &Harness, bots: &[&Bot], needle: &str) -> Vec<String> {
    let sessions = bots.iter().flat_map(|bot| h.engine.sessions_of(&bot.id).unwrap());
    sessions
        .flat_map(|s| {
            let messages = h.engine.session_messages(&s.id).unwrap();
            messages.into_iter().filter(move |m| m.recipient_session.as_ref() == Some(&s.id))
        })
        .map(|m| m.body)
        .filter(|body| body.contains(needle))
        .collect()
}

/// The Code section that names the task's copy, as `d`'s settings make it.
fn copy_section(d: &Delivery, row: &DeliveryWorkspace) -> String {
    let evidence = Path::new(&row.path).parent().unwrap().join("evidence");
    format!(
        "Code:\nWork in the copy of the code at `{}`, on branch `{}` (from `main`).\n\
         Commit your changes there and do not push. Leave `{}` as it is: the user works in it.\n\
         Put logs, screenshots and other evidence in `{}`, never inside the copy.\n\
         Tests: `npm test`\nTest environment: Start Postgres first.",
        row.path,
        row.branch,
        canonical(d.repo.path()),
        evidence.display()
    )
}

fn result_of(pane: &str, body: &str, verdict: Option<Verdict>) -> BridgeRequest {
    request(
        pane,
        BridgeCommand::Result {
            receipt: None,
            body: body.into(),
            files: vec![],
            outcome: None,
            verdict,
            decision: None,
        },
    )
}

async fn hand_in(h: &Harness, session: &Session, body: &str, verdict: Option<Verdict>) -> BridgeResponse {
    let pane = pane(h, session);
    let response = h.engine.handle_bridge(result_of(&pane, body, verdict)).await;
    finish_turn(h, &pane).await;
    response
}

fn copy_failed(error: CoreError) -> String {
    match error {
        CoreError::Refused(Refusal::DeliveryCopyFailed { error }) => error,
        other => panic!("expected deliveryCopyFailed, got {other:?}"),
    }
}

/// The task failed before it started, with the text of `deliveryCopyFailed`.
async fn assert_failed_without_a_copy(d: &Delivery, id: &str, error: &str) {
    let failed = item(d, id).await;
    assert_eq!((failed.state.as_str(), failed.outcome.as_deref()), ("finished", Some("failed")));
    let review = failed.execution.and_then(|task| task.review);
    assert_eq!(
        review.as_deref(),
        Some(format!("Sonata could not prepare a copy of the code for this task: {error}").as_str())
    );
    assert!(failed.session_ids.is_empty(), "no bot was asked");
    assert_eq!(worktrees(&d.repo).len(), 1, "no copy is registered: {:?}", worktrees(&d.repo));
    let row = copy_row(d, id).expect("the failed copy is on record");
    assert_eq!((row.status, row.error.as_deref()), (WorkspaceStatus::Failed, Some(error)));
}

fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// What the user's own checkout is: where HEAD is, the status, the index, the configuration and every file.
#[derive(Debug, PartialEq)]
struct Checkout {
    head: String,
    branch: String,
    status: String,
    index: String,
    config: String,
    files: BTreeMap<String, String>,
}

fn checkout(repo: &GitRepo) -> Checkout {
    let git_file = |name: &str| hash(&std::fs::read(repo.path().join(".git").join(name)).unwrap());
    let (index, config) = (git_file("index"), git_file("config"));
    Checkout {
        head: repo.git(&["rev-parse", "HEAD"]),
        branch: repo.git(&["symbolic-ref", "HEAD"]),
        status: repo.git(&["--no-optional-locks", "status", "--porcelain=v2", "--branch", "--untracked-files=all"]),
        index,
        config,
        files: files(repo.path()),
    }
}

/// Every file under `root` but Git's own folder, with its hash.
fn files(root: &Path) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path == root.join(".git") {
                continue;
            }
            if path.is_dir() {
                folders.push(path);
            } else {
                let name = path.strip_prefix(root).unwrap().display().to_string();
                found.insert(name, hash(&std::fs::read(&path).unwrap()));
            }
        }
    }
    found
}

#[tokio::test]
async fn a_task_in_a_code_workflow_works_in_its_own_copy_on_a_new_branch_from_the_base() {
    let d = delivery();
    let base = d.repo.git(&["rev-parse", "main"]);
    d.repo.git(&["checkout", "-q", "-b", "wip"]);
    std::fs::write(d.repo.path().join("wip.txt"), "the user's own work\n").unwrap();
    d.repo.git(&["add", "wip.txt"]);
    d.repo.git(&["commit", "-q", "-m", "Work in progress"]);

    let started = task(&d, &d.code, "Add CSV export");
    settle().await;

    let row = copy_row(&d, &started.id).expect("the task has a copy");
    let folder = task_folder(&d, &started);
    let branch = format!("sonata/add-csv-export-{}", suffix(&started.id));
    assert_eq!(row.status, WorkspaceStatus::Ready);
    assert_eq!(row.path, canonical(&folder.join("code")));
    assert_eq!(
        (row.branch.as_str(), row.base_branch.as_str(), row.base_sha.as_str()),
        (branch.as_str(), "main", base.as_str())
    );
    assert_eq!(row.repository, canonical(d.repo.path()));
    assert_eq!((row.project_id.as_str(), row.error.as_deref()), (started.project_id.as_str(), None));
    let copy = Path::new(&row.path);
    assert_eq!(git_in(copy, &["rev-parse", "HEAD"]), base, "the copy starts from the base commit");
    assert_eq!(git_in(copy, &["symbolic-ref", "HEAD"]), format!("refs/heads/{branch}"));
    assert_eq!(std::fs::read_to_string(copy.join("README.md")).unwrap(), "# Shop\n");
    assert!(!copy.join("wip.txt").exists(), "the user's branch is not in the copy");
    assert!(folder.join("evidence").is_dir());
    assert_eq!(worktrees(&d.repo), vec![canonical(d.repo.path()), row.path.clone()]);

    let writer = only_session(&d.h, &d.writer);
    let [request] = &requests(&d.h, &writer)[..] else { panic!("one request") };
    let expected =
        format!("Request:\nAdd CSV export, please.\n\n{}\n\nYour step:\nWrite the change.", copy_section(&d, &row));
    assert!(request.starts_with(&expected), "{request}");
    assert_eq!(request.matches("Code:").count(), 1, "{request}");
    assert_eq!(d.h.engine.delivery_settings().unwrap().copies, 1);
}

#[tokio::test]
async fn a_task_in_a_workflow_that_does_not_change_code_gets_no_copy_and_no_code_section() {
    let d = delivery();
    let plain = task(&d, &d.other, "Write release notes");
    let direct = d
        .h
        .engine
        .create_work_item(new_task("Ask the writer", Executor::Bot { handle: d.reviewer.handle.clone() }, None, false))
        .unwrap();
    settle().await;

    for started in [&plain, &direct] {
        assert_eq!(item(&d, &started.id).await.state, "working");
        assert_eq!(copy_row(&d, &started.id), None);
        assert!(!task_folder(&d, started).exists());
    }
    assert_eq!(worktrees(&d.repo).len(), 1);
    let [request] = &requests(&d.h, &only_session(&d.h, &d.writer))[..] else { panic!("one request") };
    assert!(!request.contains("Code:"), "{request}");
    let [asked] = &received(&d.h, &[&d.reviewer], "Ask the writer, please.")[..] else { panic!("one message") };
    assert_eq!(asked, "Ask the writer, please.");
    assert_eq!(d.h.engine.delivery_settings().unwrap().copies, 0);
}

#[tokio::test]
async fn a_subtask_and_a_child_workflow_run_name_the_roots_copy_once_each() {
    let d = delivery();
    let root = task(&d, &d.code, "Add CSV export");
    settle().await;
    let by_bot = new_task("Write the tests", Executor::Bot { handle: d.reviewer.handle.clone() }, Some(&root), false);
    let by_workflow = new_task("Check the wording", run_by(&d.other), Some(&root), false);
    let tests = d.h.engine.create_work_item(by_bot).unwrap();
    let wording = d.h.engine.create_work_item(by_workflow).unwrap();
    settle().await;

    let row = copy_row(&d, &root.id).expect("the root's copy");
    let section = copy_section(&d, &row);
    let brief = request_of(&d, &tests.id).await;
    assert!(brief.contains("Task: Write the tests"), "{brief}");
    assert!(brief.contains(&section), "{brief}");
    assert_eq!(brief.matches("Code:").count(), 1, "{brief}");
    let request = request_of(&d, &wording.id).await;
    assert!(request.starts_with("Request:\nOverall goal:") && request.contains("Task: Check the wording"), "{request}");
    assert!(request.contains(&format!("\n\n{section}\n\nYour step:\nWrite the change.")), "{request}");
    assert_eq!(request.matches("Code:").count(), 1, "{request}");
    for child in [&tests, &wording] {
        assert_eq!(copy_row(&d, &child.id), None, "a subtask has no copy of its own");
    }
    assert_eq!(worktrees(&d.repo).len(), 2, "one copy for the whole delivery");
}

#[tokio::test]
async fn a_workflow_the_master_starts_for_a_subtask_is_told_the_roots_copy_from_its_first_step() {
    let d = delivery();
    setup_team(&d.h, None);
    let bots = d.h.engine.list_bots().await.unwrap();
    let master = bots.into_iter().map(|view| view.bot).find(|bot| bot.handle == "master").expect("a master");
    let root = task(&d, &d.code, "Add CSV export");
    settle().await;
    let planning = new_task("Plan the export", Executor::Bot { handle: master.handle.clone() }, Some(&root), false);
    let planning = d.h.engine.create_work_item(planning).unwrap();
    settle().await;
    let session_id = item(&d, &planning.id).await.execution.and_then(|task| task.session_id).expect("dispatched");
    let session = d.h.engine.sessions_of(&master.id).unwrap().into_iter().find(|s| s.id == session_id).unwrap();
    d.h.engine.pump_session(&session.id).await;

    let run =
        BridgeCommand::WorkflowRun { name: d.other.name.clone(), body: "Check the wording.".into(), files: vec![] };
    let response = d.h.engine.handle_bridge(request(&pane(&d.h, &session), run)).await;
    assert!(response.ok, "{response:?}");
    let section = copy_section(&d, &copy_row(&d, &root.id).unwrap());
    let sessions = d.h.engine.sessions_of(&d.writer.id).unwrap();
    let first: Vec<String> = sessions
        .iter()
        .flat_map(|s| requests(&d.h, s))
        .filter(|r| r.starts_with("Request:\nCheck the wording."))
        .collect();
    let [first] = &first[..] else { panic!("one first request: {first:?}") };
    assert!(first.contains(&format!("\n\n{section}\n\nYour step:")), "{first}");
    assert_eq!(worktrees(&d.repo).len(), 2);
}

#[tokio::test]
async fn a_later_step_and_try_again_reuse_the_copy() {
    let d = delivery();
    let started = task(&d, &d.code, "Add CSV export");
    settle().await;
    let row = copy_row(&d, &started.id).unwrap();
    let section = copy_section(&d, &row);

    assert!(hand_in(&d.h, &only_session(&d.h, &d.writer), "Wrote it.", None).await.ok);
    let review = only_session(&d.h, &d.reviewer);
    let [first] = &requests(&d.h, &review)[..] else { panic!("one request") };
    assert!(first.contains(&section), "{first}");
    assert_eq!(first.matches("Code:").count(), 1);

    assert!(hand_in(&d.h, &review, "The database is down.", Some(Verdict::Blocked)).await.ok);
    let run = d.h.engine.get_workflow_run(started.workflow_run_id.as_deref().unwrap()).unwrap().run;
    assert_eq!(run.status, RunStatus::Paused);
    d.h.engine.retry_step(&run.id, None).unwrap();
    settle().await;
    let [_, again] = &requests(&d.h, &review)[..] else { panic!("a second request") };
    assert!(again.contains(&section), "{again}");
    assert_eq!(again.matches("Code:").count(), 1);

    assert_eq!(copy_row(&d, &started.id), Some(row), "the same copy");
    assert_eq!(worktrees(&d.repo).len(), 2, "no second copy");
}

#[tokio::test]
async fn with_separate_copies_off_bots_are_told_the_repository_and_no_copy_is_made() {
    let d = delivery_with(false);
    let started = task(&d, &d.code, "Add CSV export");
    settle().await;

    assert_eq!(copy_row(&d, &started.id), None);
    assert!(!task_folder(&d, &started).exists());
    assert_eq!(worktrees(&d.repo).len(), 1);
    let section = format!(
        "Code:\nThe code is in `{}`.\nNew work starts from branch `main`.\nTests: `npm test`\n\
         Test environment: Start Postgres first.",
        canonical(d.repo.path())
    );
    let [request] = &requests(&d.h, &only_session(&d.h, &d.writer))[..] else { panic!("one request") };
    assert!(request.contains(&format!("\n\n{section}\n\n")), "{request}");
    assert!(hand_in(&d.h, &only_session(&d.h, &d.writer), "Wrote it.", None).await.ok);
    let [review] = &requests(&d.h, &only_session(&d.h, &d.reviewer))[..] else { panic!("one request") };
    assert!(review.contains(&section), "a later step is told too: {review}");
    assert_eq!(d.h.engine.delivery_settings().unwrap().copies, 0);
}

#[tokio::test]
async fn branch_names_are_lowercase_words_of_the_title_and_never_clash() {
    let d = delivery();
    let cases = [
        ("Añadir exportación CSV", Some("anadir-exportacion-csv")),
        (
            "Make the orders page export every single column to a CSV file",
            Some("make-the-orders-page-export-every-single"),
        ),
        ("Make the orders page export every colum to CSV", Some("make-the-orders-page-export-every-colum")),
        ("¿¡…!?", Some("task")),
        ("日本語のタスク", None),
        ("🚀 Ship it", None),
    ];
    let mut names = Vec::new();
    for (title, slug) in cases {
        let started = task(&d, &d.code, title);
        let branch = copy_row(&d, &started.id).expect("a copy").branch;
        let rest = branch.strip_prefix("sonata/").unwrap_or_else(|| panic!("{branch}"));
        let stem = rest.strip_suffix(&format!("-{}", suffix(&started.id))).unwrap_or_else(|| panic!("{branch}"));
        if let Some(slug) = slug {
            assert_eq!(stem, slug, "{title}");
        }
        assert!(!stem.is_empty() && stem.len() <= 40, "{branch}");
        assert!(stem.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'), "{branch}");
        assert!(!stem.starts_with('-') && !stem.ends_with('-') && !stem.contains("--"), "{branch}");
        assert_eq!(d.repo.git(&["check-ref-format", "--branch", &branch]), branch);
        names.push(branch);
    }

    let waiting = waiting_task(&d, &d.code, "Add CSV export");
    let taken = format!("sonata/add-csv-export-{}", suffix(&waiting.id));
    d.repo.git(&["branch", &taken, "main"]);
    d.repo.git(&["branch", &format!("{taken}-2"), "main"]);
    d.h.engine.start_work_item(&waiting.id).unwrap();
    let branch = copy_row(&d, &waiting.id).unwrap().branch;
    assert_eq!(branch, format!("{taken}-3"));
    names.push(branch);

    let count = names.len();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), count, "every task has its own branch");
}

#[tokio::test]
async fn a_missing_base_branch_fails_the_task_and_leaves_no_folder_or_copy() {
    let d = delivery();
    d.repo.git(&["branch", "-m", "main", "trunk"]);
    let before = branches(&d.repo);

    let error =
        copy_failed(d.h.engine.create_work_item(new_task("Add CSV export", run_by(&d.code), None, false)).unwrap_err());
    assert_eq!(error, "the repository has no branch main");
    let [failed] = &d.h.engine.list_work_items().await.unwrap()[..] else { panic!("one task") };
    assert_failed_without_a_copy(&d, &failed.id, &error).await;
    assert!(!task_folder(&d, failed).exists());
    assert_eq!(branches(&d.repo), before);
    assert!(d.h.engine.sessions_of(&d.writer.id).unwrap().is_empty());
}

#[tokio::test]
async fn an_occupied_folder_fails_the_task_and_is_left_as_it_was() {
    let d = delivery();
    let waiting = waiting_task(&d, &d.code, "Add CSV export");
    let occupied = task_folder(&d, &waiting).join("code");
    std::fs::create_dir_all(&occupied).unwrap();
    std::fs::write(occupied.join("keep.txt"), "not Sonata's\n").unwrap();
    let before = branches(&d.repo);

    let error = copy_failed(d.h.engine.start_work_item(&waiting.id).unwrap_err());
    assert!(error.contains("already exists"), "{error}");
    assert_failed_without_a_copy(&d, &waiting.id, &error).await;
    assert_eq!(std::fs::read_to_string(occupied.join("keep.txt")).unwrap(), "not Sonata's\n");
    assert_eq!(branches(&d.repo), before);
}

#[tokio::test]
async fn a_checkout_that_git_cannot_finish_fails_the_task_and_leaves_no_folder() {
    let d = delivery();
    std::fs::write(d.repo.path().join(".gitattributes"), "*.txt filter=broken\n").unwrap();
    std::fs::write(d.repo.path().join("orders.txt"), "orders\n").unwrap();
    d.repo.git(&["add", ".gitattributes", "orders.txt"]);
    d.repo.git(&["commit", "-q", "-m", "Orders"]);
    d.repo.git(&["config", "filter.broken.smudge", "false"]);
    d.repo.git(&["config", "filter.broken.required", "true"]);

    let error =
        copy_failed(d.h.engine.create_work_item(new_task("Add CSV export", run_by(&d.code), None, false)).unwrap_err());
    assert!(error.contains("smudge filter broken failed"), "Git's own words: {error}");
    let [failed] = &d.h.engine.list_work_items().await.unwrap()[..] else { panic!("one task") };
    assert_failed_without_a_copy(&d, &failed.id, &error).await;
    assert!(!task_folder(&d, failed).exists());
}

#[tokio::test]
async fn a_copy_that_fails_after_git_registered_it_is_unregistered_and_removed() {
    let d = delivery();
    std::fs::write(d.repo.path().join(".gitattributes"), "*.txt filter=mark\n").unwrap();
    std::fs::write(d.repo.path().join("orders.txt"), "orders\n").unwrap();
    d.repo.git(&["add", ".gitattributes", "orders.txt"]);
    d.repo.git(&["commit", "-q", "-m", "Orders"]);
    // The filter runs in the new copy and takes the evidence folder's name, so the copy fails after Git made it.
    d.repo.git(&["config", "filter.mark.smudge", "sh -c 'touch ../evidence; cat'"]);

    let error =
        copy_failed(d.h.engine.create_work_item(new_task("Add CSV export", run_by(&d.code), None, false)).unwrap_err());
    let [failed] = &d.h.engine.list_work_items().await.unwrap()[..] else { panic!("one task") };
    assert!(error.contains("evidence"), "{error}");
    assert_failed_without_a_copy(&d, &failed.id, &error).await;
    assert!(!task_folder(&d, failed).exists());
    let metadata = d.repo.path().join(".git/worktrees");
    assert!(!metadata.exists() || std::fs::read_dir(&metadata).unwrap().next().is_none(), "Git's record is gone");
}

#[tokio::test]
async fn a_failing_post_checkout_hook_does_not_block_the_copy() {
    let d = delivery();
    let ran = d.h.paths.data_dir.join("hook-ran");
    script(&d.repo.path().join(".git/hooks/post-checkout"), &format!("touch '{}'\nexit 1", ran.display()));

    let started = task(&d, &d.code, "Add CSV export");
    assert_eq!(item(&d, &started.id).await.state, "working");
    assert_eq!(copy_row(&d, &started.id).map(|row| row.status), Some(WorkspaceStatus::Ready));
    assert!(!ran.exists(), "the engine ran the repository's hook");
}

#[tokio::test]
async fn the_users_checkout_is_byte_identical_after_a_copy_is_made() {
    let d = delivery();
    d.repo.git(&["checkout", "-q", "-b", "wip"]);
    std::fs::write(d.repo.path().join("README.md"), "# Shop\n\nEdited by the user.\n").unwrap();
    std::fs::write(d.repo.path().join("staged.txt"), "staged\n").unwrap();
    d.repo.git(&["add", "staged.txt"]);
    std::fs::create_dir(d.repo.path().join("notes")).unwrap();
    std::fs::write(d.repo.path().join("notes/todo.txt"), "untracked\n").unwrap();
    let refs = |repo: &GitRepo| repo.git(&["for-each-ref", "--format=%(refname) %(objectname)"]);
    let (before, refs_before) = (checkout(&d.repo), refs(&d.repo));

    let started = task(&d, &d.code, "Add CSV export");
    settle().await;
    let row = copy_row(&d, &started.id).unwrap();
    assert_eq!(row.status, WorkspaceStatus::Ready);

    assert_eq!(checkout(&d.repo), before);
    let new_refs: Vec<String> =
        refs(&d.repo).lines().filter(|r| !refs_before.contains(*r)).map(str::to_string).collect();
    assert_eq!(new_refs, vec![format!("refs/heads/{} {}", row.branch, row.base_sha)], "the only new ref is the branch");
}

#[tokio::test]
async fn a_copy_another_start_is_making_leaves_the_task_pending() {
    let d = delivery();
    let waiting = waiting_task(&d, &d.code, "Add CSV export");
    let db = rusqlite::Connection::open(d.h.paths.db_path()).unwrap();
    db.execute(
        "INSERT INTO delivery_workspaces (work_item_id, project_id, repository, path, branch, base_branch, base_sha, \
         status, created_at) VALUES (?1, ?2, '/repo', '/elsewhere/code', '', 'main', '', 'creating', '2026-12-05')",
        [&waiting.id, &waiting.project_id],
    )
    .unwrap();

    d.h.engine.start_work_item(&waiting.id).unwrap();
    let still = item(&d, &waiting.id).await;
    assert_eq!(still.state, "pending");
    assert!(still.session_ids.is_empty());
    assert_eq!(worktrees(&d.repo).len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_starts_of_one_task_make_one_copy() {
    let d = delivery();
    let waiting = waiting_task(&d, &d.code, "Add CSV export");
    let starts = 6;
    let barrier = Arc::new(Barrier::new(starts));
    let handles: Vec<_> = (0..starts)
        .map(|_| {
            let (engine, barrier, id) = (d.h.engine.clone(), barrier.clone(), waiting.id.clone());
            tokio::task::spawn_blocking(move || {
                barrier.wait();
                engine.start_work_item(&id)
            })
        })
        .collect();
    for handle in handles {
        handle.await.unwrap().unwrap();
    }
    settle().await;

    assert_eq!(worktrees(&d.repo).len(), 2, "{:?}", worktrees(&d.repo));
    let sonata: Vec<String> = branches(&d.repo).into_iter().filter(|b| b.starts_with("refs/heads/sonata/")).collect();
    assert_eq!(sonata.len(), 1, "{sonata:?}");
    let started = item(&d, &waiting.id).await;
    assert_eq!((started.state.as_str(), started.session_ids.len()), ("working", 1));
    assert_eq!(copy_row(&d, &waiting.id).map(|row| row.status), Some(WorkspaceStatus::Ready));
}

#[tokio::test]
async fn a_bot_task_that_is_a_delivery_gets_the_code_section_after_its_instructions() {
    let d = delivery();
    let waiting = d
        .h
        .engine
        .create_work_item(new_task("Run the tests", Executor::Bot { handle: d.reviewer.handle.clone() }, None, true))
        .unwrap();
    let store = Store::open(&d.h.paths.db_path()).unwrap();
    let section = "Code:\nThe code is in `/code/shop`.\nNew work starts from branch `main`.";

    let routed = store.start_pending_work_item(&waiting.id, Some(&d.reviewer.id), None, &[], Some(section)).unwrap();
    let message = routed.expect("the task started").message;
    assert_eq!(message.body, format!("Run the tests, please.\n\n{section}"));
}
