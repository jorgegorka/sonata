#![allow(dead_code)]
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bridge_proto::{BridgeCommand, BridgeRequest};
use sha2::Digest;
use sonata_core::engine::processes::FakeProcesses;
use sonata_core::engine::{Engine, EngineConfig, UiEvent};
use sonata_core::model::*;
use sonata_core::paths::{resolve_bots_root, AppPaths};
use sonata_core::runtime::fake::FakeRuntime;
use sonata_core::runtime::{AgentState, RuntimeEvent};
use sonata_core::store::Store;

pub struct Harness {
    pub engine: Engine,
    pub rt: Arc<FakeRuntime>,
    pub paths: AppPaths,
    _tmp: tempfile::TempDir,
}

pub fn harness() -> Harness {
    build_harness(|_| Store::open_in_memory().unwrap(), None)
}

pub fn harness_with_grace(grace: Duration) -> Harness {
    build_harness(|_| Store::open_in_memory().unwrap(), Some(grace))
}

pub fn harness_after(previous_run: impl FnOnce(&Store)) -> Harness {
    build_harness(
        |paths| {
            previous_run(&Store::open(&paths.db_path()).unwrap());
            Store::open(&paths.db_path()).unwrap()
        },
        None,
    )
}

/// The database version this build migrates to.
pub const LATEST: i64 = 31;

pub fn relaunch(previous: &Harness) -> Harness {
    let tmp = tempfile::tempdir().unwrap();
    let rt = FakeRuntime::new();
    let store = Store::open(&previous.paths.db_path()).unwrap();
    let bots_root = resolve_bots_root(None, store.get_setting("bots_root").unwrap(), previous.paths.bots_root.clone());
    let paths = AppPaths { bots_root, ..previous.paths.clone() };
    let engine = Engine::new(
        store,
        rt.clone(),
        EngineConfig {
            paths: paths.clone(),
            sbot_dir: tmp.path().join("bin"),
            fallback_lines: 200,
            turn_start_grace: None,
        },
    );
    engine.set_process_table(FakeProcesses::new());
    engine.set_forge_resolver(no_forge());
    Harness { engine, rt, paths, _tmp: tmp }
}

/// Finds no `gh` or `glab`, so that no test runs the user's own, signed in to their account. A test of publication
/// gives the engine its fakes instead.
pub fn no_forge() -> sonata_core::engine::ForgeResolver {
    Arc::new(|_| None)
}

fn build_harness(store: impl FnOnce(&AppPaths) -> Store, turn_start_grace: Option<Duration>) -> Harness {
    let tmp = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(tmp.path().join("data"), tmp.path().join("bots"));
    paths.ensure().unwrap();
    let rt = FakeRuntime::new();
    let engine = Engine::new(
        store(&paths),
        rt.clone(),
        EngineConfig { paths: paths.clone(), sbot_dir: tmp.path().join("bin"), fallback_lines: 200, turn_start_grace },
    );
    // No test looks at the machine's processes, or runs the user's own `gh` or `glab`, unless it says so.
    engine.set_process_table(FakeProcesses::new());
    engine.set_forge_resolver(no_forge());
    Harness { engine, rt, paths, _tmp: tmp }
}

pub fn claude_bot(name: &str) -> NewBot {
    NewBot {
        display_name: name.into(),
        color: "#3b82f6".into(),
        provider: Provider::Claude,
        model: None,
        effort: None,
        instructions: "Be helpful.".into(),
        skill_ids: vec![],
    }
}

pub fn codex_bot(name: &str) -> NewBot {
    NewBot { provider: Provider::Codex, ..claude_bot(name) }
}

/// Write → Check (another AI company, a verdict with evidence, up to 2 rounds) → Approve by the user → Done.
pub fn gated_workflow(writer: &Bot, checker: &Bot) -> NewWorkflow {
    let to = |to: &str, outcome: &str| Arrow { to: to.into(), outcome: Some(outcome.into()) };
    let write = Step {
        instructions: "Write the spec.".into(),
        arrows: vec![Arrow { to: "check".into(), outcome: None }],
        ..Step::bot("write", "Write", &writer.id)
    };
    let check = Step {
        instructions: "Check the spec.".into(),
        arrows: vec![to("approve", "passed"), to("write", "changes_needed")],
        verdict: Some(VerdictRule { evidence: Evidence::Receipt, covers_approved: false, proves: None }),
        review: Some(ReviewLoop { maker: "write".into(), max_rounds: 2, lessons: false, scaled: false }),
        independent_of: vec!["write".into()],
        ..Step::bot("check", "Check", &checker.id)
    };
    let approve = Step {
        kind: StepKind::Approval,
        instructions: "Check the scope.".into(),
        arrows: vec![to(DONE, APPROVED), to("write", CHANGES_REQUESTED)],
        ..Step::bot("approve", "Approve", "")
    };
    NewWorkflow {
        name: "Gated".into(),
        when_to_use: "A spec to write, check and approve.".into(),
        def: WorkflowDef {
            version: 2,
            start: Some("write".into()),
            steps: vec![write, check, approve],
            start_pos: None,
            done_pos: None,
        },
    }
}

pub fn reply(pane: &str, body: &str) -> BridgeRequest {
    BridgeRequest {
        v: 1,
        pane_id: pane.into(),
        cli_session_id: None,
        command: BridgeCommand::Reply { body: body.into(), files: vec![] },
    }
}

pub async fn status_of(h: &Harness, bot_id: &str) -> BotStatus {
    h.engine.list_bots().await.unwrap().into_iter().find(|v| v.bot.id == bot_id).unwrap().status
}

pub async fn settle() {
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
}

pub async fn saved_session(h: &Harness, bot_id: &str) -> Option<String> {
    h.engine.sessions_of(bot_id).unwrap().into_iter().next().and_then(|s| s.provider_session_id)
}

pub fn latest_session(h: &Harness, bot_id: &str) -> String {
    h.engine.sessions_of(bot_id).unwrap().into_iter().next().expect("the bot has a session").id
}

pub fn new_session(h: &Harness, bot_id: &str) -> Session {
    Store::open(&h.paths.db_path()).unwrap().create_session(bot_id, None, None).unwrap()
}

pub fn agent(session: &Session) -> String {
    format!("s{}", session.id.to_lowercase())
}

pub fn pane(h: &Harness, session: &Session) -> String {
    h.rt.state().pane_of(&agent(session)).expect("the session's CLI started")
}

pub async fn bot_with_delivered(h: &Harness, body: &str) -> (Bot, Message) {
    let bot = h.engine.create_bot(claude_bot("Researcher")).unwrap();
    let msg = h.engine.queue_user_message(&bot.id, body).unwrap();
    h.engine.pump(&bot.id).await;
    (bot, msg)
}

pub fn send(pane: &str, to: &str, body: &str) -> BridgeRequest {
    BridgeRequest {
        v: 1,
        pane_id: pane.into(),
        cli_session_id: None,
        command: BridgeCommand::Send { to: to.into(), body: body.into(), files: vec![] },
    }
}

pub fn send_files(pane: &str, to: &str, body: &str, files: &[&std::path::Path]) -> BridgeRequest {
    let files = files.iter().map(|f| f.to_string_lossy().into_owned()).collect();
    BridgeRequest {
        v: 1,
        pane_id: pane.into(),
        cli_session_id: None,
        command: BridgeCommand::Send { to: to.into(), body: body.into(), files },
    }
}

pub fn with_cli_id(mut req: BridgeRequest, id: &str) -> BridgeRequest {
    req.cli_session_id = Some(id.into());
    req
}

pub fn bots_request(pane: &str) -> BridgeRequest {
    BridgeRequest { v: 1, pane_id: pane.into(), cli_session_id: None, command: BridgeCommand::Bots }
}

pub fn request(pane: &str, command: BridgeCommand) -> BridgeRequest {
    BridgeRequest { v: command.protocol_version(), pane_id: pane.into(), cli_session_id: None, command }
}

pub fn ask(pane: &str, body: &str) -> BridgeRequest {
    request(pane, BridgeCommand::Ask { body: body.into(), files: vec![], options: vec![] })
}

pub fn ask_with(pane: &str, body: &str, options: &[&str]) -> BridgeRequest {
    request(
        pane,
        BridgeCommand::Ask {
            body: body.into(),
            files: vec![],
            options: options.iter().map(|o| o.to_string()).collect(),
        },
    )
}

pub fn result(pane: &str, body: &str) -> BridgeRequest {
    request(
        pane,
        BridgeCommand::Result {
            receipt: None,
            body: body.into(),
            files: vec![],
            outcome: None,
            verdict: None,
            decision: None,
            lesson: None,
        },
    )
}

pub fn result_with(pane: &str, body: &str, outcome: &str) -> BridgeRequest {
    request(
        pane,
        BridgeCommand::Result {
            receipt: None,
            body: body.into(),
            files: vec![],
            outcome: Some(outcome.into()),
            verdict: None,
            decision: None,
            lesson: None,
        },
    )
}

pub async fn finish_turn(h: &Harness, pane: &str) {
    for state in [AgentState::Working, AgentState::Idle] {
        h.engine.on_runtime_event(RuntimeEvent::State { pane_id: pane.into(), state }).await;
    }
    settle().await;
}

pub async fn team(h: &Harness) -> (Bot, Bot, Message) {
    let writer = h
        .engine
        .create_bot(NewBot { instructions: "Writes drafts.\nKeeps them short.".into(), ..claude_bot("Writer") })
        .unwrap();
    let (researcher, hello) = bot_with_delivered(h, "hello").await;
    (researcher, writer, hello)
}

pub fn skill(name: &str, body: &str) -> NewSkill {
    NewSkill { name: name.into(), description: format!("Use for {name}."), body: body.into() }
}

pub fn skill_folder(parent: &std::path::Path, name: &str) -> std::path::PathBuf {
    let folder = parent.join(name);
    std::fs::create_dir_all(folder.join("scripts")).unwrap();
    std::fs::write(folder.join("SKILL.md"), format!("---\nname: {name}\ndescription: Does {name}.\n---\n\n# {name}\n"))
        .unwrap();
    std::fs::write(folder.join("scripts/run.sh"), "echo hi\n").unwrap();
    folder
}

pub fn events(rx: &mut tokio::sync::broadcast::Receiver<UiEvent>) -> Vec<UiEvent> {
    std::iter::from_fn(|| rx.try_recv().ok()).collect()
}

pub fn stored(h: &Harness, message: &Message) -> MessageStatus {
    h.engine.thread_messages(&message.thread_id).unwrap().into_iter().find(|m| m.id == message.id).unwrap().status
}

pub fn opened(h: &Harness, bot: &Bot, asker: &Session) -> Session {
    let sessions = h.engine.sessions_of(&bot.id).unwrap();
    sessions.into_iter().find(|s| s.opened_by.as_deref() == Some(asker.id.as_str())).expect("a session it opened")
}

pub fn sorted(mut items: Vec<String>) -> Vec<String> {
    items.sort();
    items
}

pub async fn chain(h: &Harness) -> ([Bot; 3], [Session; 3], [String; 3]) {
    let planner = h.engine.create_bot(claude_bot("Planner")).unwrap();
    let reviewer = h.engine.create_bot(claude_bot("Reviewer")).unwrap();
    let qa = h.engine.create_bot(claude_bot("QA")).unwrap();
    let (p1, _) = h.engine.start_session_with_message(&planner.id, "Plan the release.", &[]).unwrap();
    h.engine.pump_session(&p1.id).await;
    let p_pane = pane(h, &p1);
    assert!(h.engine.handle_bridge(send(&p_pane, "@reviewer", "Review the plan.")).await.ok);
    settle().await;
    let r1 = opened(h, &reviewer, &p1);
    let r_pane = pane(h, &r1);
    assert!(h.engine.handle_bridge(send(&r_pane, "@qa", "Test the plan.")).await.ok);
    settle().await;
    let q1 = opened(h, &qa, &r1);
    let q_pane = pane(h, &q1);
    ([planner, reviewer, qa], [p1, r1, q1], [p_pane, r_pane, q_pane])
}

pub const CLAUDE_SHELL_RUNNING: &str = "\
✻ Cogitated for 23s · done 11:37 AM · 1 shell still running
────────────────────────────────────────
❯
────────────────────────────────────────
  ⏵⏵ bypass permissions on · 1 shell · ← 1 agent · ↓ to manage
";

pub const CLAUDE_NOTHING_RUNNING: &str = "\
✻ Cooked for 2s · done 11:40 AM
────────────────────────────────────────
❯
────────────────────────────────────────
  ⏵⏵ bypass permissions on (shift+tab to cycle) · ← 1 agent
";

#[derive(Clone, Default)]
pub struct Captured(Arc<Mutex<Vec<u8>>>);

impl Captured {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
}

impl std::io::Write for Captured {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Captured {
    type Writer = Captured;
    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

pub fn capture() -> (Captured, tracing::subscriber::DefaultGuard) {
    let log = Captured::default();
    let subscriber = tracing_subscriber::fmt().with_ansi(false).with_writer(log.clone()).finish();
    (log.clone(), tracing::subscriber::set_default(subscriber))
}

pub fn setup_team(h: &Harness, project: Option<&std::path::Path>) {
    h.engine.finish_setup(project).unwrap();
    let find = |slug: &str| h.engine.list_skills().unwrap().into_iter().find(|v| v.skill.slug == slug).map(|v| v.skill);
    let shared =
        find("sonata").unwrap_or_else(|| h.engine.create_skill(skill("sonata", "Shared example guidance.")).unwrap());
    std::fs::write(h.paths.skills_dir().join("sonata/notes.txt"), "Synthetic sample notes.\n").unwrap();
    let mut ids = std::collections::HashMap::new();
    for (handle, name) in [
        ("research", "Research"),
        ("plan", "Plan"),
        ("feature", "Feature"),
        ("debug", "Debug"),
        ("query", "Query"),
        ("interview", "Interview"),
        ("review", "Review"),
        ("testing", "Testing"),
    ] {
        let slug = format!("sonata-{}", if handle == "testing" { "test" } else { handle });
        let role = find(&slug)
            .unwrap_or_else(|| h.engine.create_skill(skill(&slug, &format!("Example {handle} guidance."))).unwrap());
        let exists = h.paths.bot_dir(handle).exists();
        if !exists {
            let instructions = format!(
                "Example {handle} role.\n\n{}\n\n{}.",
                sonata_core::bundled::checkout_paragraph(project),
                sonata_core::bundled::NEW_ASK
            );
            let bot = h
                .engine
                .create_bot(NewBot { instructions, skill_ids: vec![shared.id.clone(), role.id], ..claude_bot(name) })
                .unwrap();
            ids.insert(handle.to_string(), bot.id);
        }
    }
    if !ids.is_empty() && !h.engine.list_workflows().unwrap().iter().any(|w| w.name == "Example review workflow") {
        let definition =
            sonata_core::workflow::text::parse_text(TICKET_WORKFLOW, |handle| ids.get(handle).cloned(), None).unwrap();
        h.engine.create_workflow(definition).unwrap();
    }
}

pub const TICKET_WORKFLOW: &str = "Workflow: Example review workflow\nWhen: A request to implement and review.\n\n\
## Plan\nBot: @plan\n-> Implement\n\nPlan the request.\n\n\
## Implement\nBot: @feature\n-> Review\n\nImplement the approved plan.\n\n\
## Review\nBot: @review\napproved -> Test\nchanges requested -> Implement\n\nReview the result.\n\n\
## Test\nBot: @testing\npassed -> Open MR\nfailed -> Implement\n\nCheck the acceptance criteria.\n\n\
## Open MR\nBot: @feature\n-> Done\n\nReport the result.\n";

/// The system `git` in `dir`, without the user's or the system's Git configuration and with a fixed identity.
/// Panics when Git fails; returns its output, trimmed.
pub fn git_in(dir: &std::path::Path, args: &[&str]) -> String {
    let output = isolated_git(std::process::Command::new("git").arg("-C").arg(dir).args(args)).output().unwrap();
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// Keeps a Git command off the user's and the system's Git configuration, and gives it a fixed identity.
pub fn isolated_git(command: &mut std::process::Command) -> &mut std::process::Command {
    command
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Delivery test")
        .env("GIT_AUTHOR_EMAIL", "delivery@example.test")
        .env("GIT_COMMITTER_NAME", "Delivery test")
        .env("GIT_COMMITTER_EMAIL", "delivery@example.test")
}

/// A real Git repository in its own temporary folder: branch `main` with one commit of `README.md`.
pub struct GitRepo {
    dir: tempfile::TempDir,
}

impl GitRepo {
    pub fn path(&self) -> &std::path::Path {
        self.dir.path()
    }

    pub fn git(&self, args: &[&str]) -> String {
        git_in(self.path(), args)
    }
}

pub fn git_repo() -> GitRepo {
    let repo = GitRepo { dir: tempfile::tempdir().unwrap() };
    repo.git(&["init", "-q"]);
    repo.git(&["symbolic-ref", "HEAD", "refs/heads/main"]);
    std::fs::write(repo.path().join("README.md"), "# Shop\n").unwrap();
    repo.git(&["add", "README.md"]);
    repo.git(&["commit", "-q", "-m", "First"]);
    repo
}

/// Where a delivery's bots work on the code: its own copy, as every delivery had before the project's branch, or the
/// project's branch while the delivery holds the turn on it.
#[derive(Debug, Clone, PartialEq)]
pub struct DeliveryCode {
    pub repository: String,
    pub path: String,
    pub branch: String,
    /// The commit the delivery's change is measured from: its own copy's base, or the commit it started from on the
    /// project's branch.
    pub start: String,
    pub evidence: std::path::PathBuf,
    /// The project's branch, not a copy of the delivery's own.
    pub on_branch: bool,
}

/// Where the delivery `task` works on the code now: its own ready copy, else the project's branch while it holds the
/// turn on it. None otherwise.
pub fn delivery_code(h: &Harness, task: &str) -> Option<DeliveryCode> {
    let store = Store::open(&h.paths.db_path()).unwrap();
    if let Some(row) = store.delivery_copy(task).unwrap().filter(|row| row.status == WorkspaceStatus::Ready) {
        let evidence = std::path::Path::new(&row.path).with_file_name("evidence");
        let (repository, path, branch, start) = (row.repository, row.path, row.branch, row.base_sha);
        return Some(DeliveryCode { repository, path, branch, start, evidence, on_branch: false });
    }
    let turn = store.delivery_turn(task).unwrap().filter(|turn| turn.state == TurnState::Holding)?;
    let branch = store.project_branch(turn.branch_id.as_deref()?).unwrap()?;
    let project = std::path::Path::new(&branch.path).parent()?.parent()?;
    let evidence = project.join(task).join("evidence");
    let (repository, path, start) = (branch.repository, branch.path, turn.start_sha?);
    Some(DeliveryCode { repository, path, branch: branch.branch, start, evidence, on_branch: true })
}

/// The project's branches, newest first.
pub fn project_branches(h: &Harness) -> Vec<ProjectBranch> {
    Store::open(&h.paths.db_path()).unwrap().project_branches().unwrap()
}

/// The turn of the delivery `task` on its project's branch.
pub fn turn_of(h: &Harness, task: &str) -> Option<DeliveryTurn> {
    Store::open(&h.paths.db_path()).unwrap().delivery_turn(task).unwrap()
}

/// Ends the delivery that holds the turn on the project's branch as a PM who moves on would: it is cancelled, and
/// the changes it leaves there are kept, so that the next delivery takes its turn at once.
pub async fn move_on(h: &Harness) {
    let store = Store::open(&h.paths.db_path()).unwrap();
    for turn in store.delivery_turns().unwrap().into_iter().filter(|turn| turn.state == TurnState::Holding) {
        h.engine.cancel_work_item(&turn.work_item_id).await.unwrap();
    }
    for turn in store.delivery_turns().unwrap().into_iter().filter(|turn| turn.state == TurnState::Held) {
        h.engine.keep_delivery_changes(&turn.work_item_id).unwrap();
    }
}

/// Gives the delivery `task`, which waits to be started, a copy of its own on `branch`, made from `base` of the
/// repository at `repository` as Sonata made one for every delivery before the project's branch: a worktree at
/// `<data>/deliveries/<project>/<task>/code`, its evidence folder beside it, and its ready row.
pub fn own_copy(h: &Harness, repository: &std::path::Path, task: &str, branch: &str) -> DeliveryWorkspace {
    let store = Store::open(&h.paths.db_path()).unwrap();
    let project = store.root_task(task).unwrap().expect("a root task").project_id;
    let folder = h.paths.data_dir.join("deliveries").join(&project).join(task);
    std::fs::create_dir_all(folder.join("evidence")).unwrap();
    let code = folder.canonicalize().unwrap().join("code").display().to_string();
    let repository = repository.canonicalize().unwrap().display().to_string();
    let base = git_in(std::path::Path::new(&repository), &["rev-parse", "main"]);
    git_in(std::path::Path::new(&repository), &["worktree", "add", "-q", "-b", branch, &code, &base]);
    let db = rusqlite::Connection::open(h.paths.db_path()).unwrap();
    db.execute(
        "INSERT INTO delivery_workspaces (work_item_id, project_id, repository, path, branch, base_branch, base_sha, \
         status, created_at) VALUES (?1, ?2, ?3, ?4, ?5, 'main', ?6, 'ready', '2026-12-05T00:00:00.000Z')",
        [task, &project, &repository, &code, branch, &base],
    )
    .unwrap();
    store.delivery_copy(task).unwrap().expect("the copy is on record")
}

pub fn hash(bytes: &[u8]) -> String {
    format!("{:x}", sha2::Sha256::digest(bytes))
}

/// What the user's own checkout is: where HEAD is, the status, the index, the configuration and every file.
#[derive(Debug, PartialEq)]
pub struct Checkout {
    pub head: String,
    pub branch: String,
    pub status: String,
    pub index: String,
    pub config: String,
    pub files: BTreeMap<String, String>,
}

pub fn checkout(repo: &GitRepo) -> Checkout {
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
pub fn files(root: &std::path::Path) -> BTreeMap<String, String> {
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

/// Writes an executable shell script at `path`.
pub fn script(path: &std::path::Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Writes one row in which only `table.column` names `path`, shaped as the engine stores that column.
/// Every column of `sonata_core::store::EVIDENCE_DOCUMENTS` has a case; the rows skip foreign keys.
pub fn name_only_in(db: &rusqlite::Connection, (table, column): (&str, &str), path: &str) {
    const FILE: &str = "json_object('name', 'spec.md', 'sha256', 'aa', 'path', ?1)";
    const RECEIPT: &str = "json_array(json_object('id', 'r', 'artifacts', json_array(json_object('reference', 'spec.md', 'attachment', json_object('name', 'spec.md', 'sha256', 'aa', 'path', ?1)))))";
    let id = "lower(hex(randomblob(8)))";
    let sql = match (table, column) {
        ("messages", "attachments") => format!("INSERT INTO messages (id, thread_id, sender, recipient, kind, body, status, chain_id, hop, created_at, attachments) VALUES ({id}, 't', 'user', 'user', 'text', '', 'delivered', 'c', 0, '2026', json_array({FILE}))"),
        ("messages", "receipts") => format!("INSERT INTO messages (id, thread_id, sender, recipient, kind, body, status, chain_id, hop, created_at, receipts) VALUES ({id}, 't', 'user', 'user', 'text', '', 'delivered', 'c', 0, '2026', {RECEIPT})"),
        ("work_item_pending_results", "files") => format!("INSERT INTO work_item_pending_results (session_id, body, files, created_at) VALUES ({id}, '', json_array({FILE}), '2026')"),
        ("work_item_pending_results", "receipts") => format!("INSERT INTO work_item_pending_results (session_id, body, files, created_at, receipts) VALUES ({id}, '', '[]', '2026', {RECEIPT})"),
        ("orchestrations", "data") => format!("INSERT INTO orchestrations (id, project_id, session_id, request_message_id, status, data) VALUES ({id}, 'default', {id}, {id}, 'completed', json_object('final_files', json_array({FILE})))"),
        ("work_items", "execution") => format!("INSERT INTO work_items (id, project_id, title, state, created_at, execution) VALUES ({id}, 'default', 'Task', 'finished', '2026', json_object('attachments', json_array({FILE})))"),
        ("workflow_runs", "request_files") => format!("INSERT INTO workflow_runs (id, name, definition, request, request_files, status, created_at) VALUES ({id}, 'Flow', '{{}}', '', json_array(?1), 'finished', '2026')"),
        ("workflow_approvals", "artifacts") => format!("INSERT INTO workflow_approvals (id, run_id, visit_id, step_id, artifacts, status, created_at) VALUES ({id}, {id}, {id}, 'approve', json_array({FILE}), 'approved', '2026')"),
        _ => panic!("no case names a snapshot in {table}.{column}; add one"),
    };
    db.execute_batch("PRAGMA foreign_keys = OFF").unwrap();
    db.execute(&sql, [path]).unwrap();
}

/// Exercise the actual format-3 routes from de25fbf with the installed helpers.
pub fn install_legacy_routes(h: &Harness) {
    use sonata_core::engine::{ImportMode, ImportOutcome};
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/development-de25fbf.sonata.yaml");
    let preview = h.engine.preview_config_import(&path).unwrap();
    let ImportOutcome::Done { report } =
        h.engine.import_config(&path, ImportMode::AddAndReplace, &preview.token).unwrap()
    else {
        panic!("stale preview")
    };
    assert!(report.error.is_none(), "{report:?}");
    let routes = h.engine.list_workflows().unwrap();
    assert_eq!(routes.len(), 4);
    assert!(routes.iter().flat_map(|w| &w.def.steps).all(|s| s.quality.is_none()));
}
