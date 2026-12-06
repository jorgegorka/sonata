//! The Development pack's three routes, run as Sonata ships them: installed by the built-in installer, with their
//! bots from a Delivery setup on a real Git repository, and stub bots that hand in what each step asks for.
mod support;

use std::path::{Path, PathBuf};

use bridge_proto::receipt::{Receipt, Verdict};
use bridge_proto::{BridgeCommand, BridgeResponse};
use serde_json::json;
use sonata_core::engine::{BuiltinPack, BuiltinPackOutcome, ImportMode, ImportProviders};
use sonata_core::model::*;
use sonata_core::orchestration::{Executor, Orchestration, TaskState};
use sonata_core::receipts::RecordedReceipt;
use sonata_core::store::Store;
use sonata_core::work_items::{NewWorkItem, WorkItem};
use support::*;

/// A project with the Development pack installed and a Delivery setup whose roles are the pack's helpers: the bot
/// that writes the code at OpenAI, the bots that review it and test the result at Anthropic.
struct Project {
    h: Harness,
    repo: GitRepo,
    writer: Bot,
    reviewer: Bot,
    qa: Bot,
}

async fn project() -> Project {
    let h = harness_after(|_| {});
    h.engine.finish_setup(None).unwrap();
    let (pack, providers) = (BuiltinPack::DevelopmentDelivery, ImportProviders::new());
    let preview = h.engine.preview_builtin_pack(pack, &providers).unwrap();
    let installed = h.engine.install_builtin_pack(pack, &providers, ImportMode::AddNew, &preview.preview.token);
    let BuiltinPackOutcome::Done { report, .. } = installed.unwrap() else { panic!("stale preview") };
    assert!(report.error.is_none(), "{report:?}");
    let bots: Vec<Bot> = h.engine.list_bots().await.unwrap().into_iter().map(|view| view.bot).collect();
    let bot = |handle: &str| bots.iter().find(|b| b.handle == handle).cloned().expect(handle);
    let (writer, reviewer, qa) = (bot("dev-writer"), bot("dev-reviewer"), bot("dev-qa"));
    assert_eq!(
        (writer.provider, reviewer.provider, qa.provider),
        (Provider::Codex, Provider::Claude, Provider::Claude)
    );
    let p = Project { h, repo: git_repo(), writer, reviewer, qa };
    p.h.engine.save_delivery_settings(settings(&p)).unwrap();
    p
}

/// The project's Delivery setup: the pack's helpers in the roles, and no browser testing.
fn settings(p: &Project) -> DeliverySettingsInput {
    DeliverySettingsInput {
        repository: p.repo.path().display().to_string(),
        base_branch: "main".into(),
        separate_copies: true,
        workflows: vec![],
        test_command: "npm test".into(),
        test_environment: String::new(),
        browser_qa: false,
        roles: DeliveryRoles {
            writer: Some(p.writer.id.clone()),
            reviewer: Some(p.reviewer.id.clone()),
            qa: Some(p.qa.id.clone()),
        },
        publication: None,
    }
}

/// A board task that runs `route` and starts at once.
async fn start(p: &Project, route: &str, title: &str) -> WorkItem {
    let task = NewWorkItem {
        parent_id: None,
        title: title.into(),
        instructions: format!("{title}, please."),
        executor: Executor::Workflow { name: route.into() },
        manual_start: false,
        depends_on: vec![],
        files: vec![],
    };
    let task = p.h.engine.create_work_item(task).unwrap();
    settle().await;
    task
}

fn run_of(task: &WorkItem) -> &str {
    task.workflow_run_id.as_deref().expect("a workflow task")
}

async fn item(p: &Project, id: &str) -> WorkItem {
    p.h.engine.list_work_items().await.unwrap().into_iter().find(|w| w.id == id).expect("the task")
}

/// The delivery's copy of the code, where its bots work.
fn copy_of(p: &Project, task: &WorkItem) -> PathBuf {
    let store = Store::open(&p.h.paths.db_path()).unwrap();
    let row = store.delivery_copy(&task.id).unwrap().expect("the delivery has a copy");
    assert_eq!(row.status, WorkspaceStatus::Ready);
    PathBuf::from(row.path)
}

/// The step the run has open, which must be `step_id` with `bot`: its conversation, ready for the result.
async fn at(p: &Project, run_id: &str, step_id: &str, bot: &Bot) -> Session {
    let view = p.h.engine.get_workflow_run(run_id).unwrap();
    let Some(visit) = view.visits.iter().rev().find(|v| v.ended_at.is_none()) else {
        panic!("no step is open at {step_id}: {:?} {:?}", view.run.status, view.run.pause)
    };
    assert_eq!(visit.step_id, step_id);
    let session = p.h.engine.find_session_view(visit.session_id.as_deref().unwrap()).await.unwrap().session;
    assert_eq!(session.bot_id, bot.id, "{step_id} takes its bot from its Delivery role");
    p.h.engine.pump_session(&session.id).await;
    session
}

/// What the step's bot was last asked in `session`.
fn asked(p: &Project, session: &Session) -> String {
    let request = |m: &Message| m.workflow_mark.as_ref().is_some_and(|mark| mark.role == MarkRole::Request);
    let messages = p.h.engine.session_messages(&session.id).unwrap();
    messages.into_iter().rev().find(request).expect("the step's request").body
}

/// The instructions the pack gives the step `step_id` of `route`, as installed.
fn instructions(p: &Project, route: &str, step_id: &str) -> String {
    let flow = p.h.engine.list_workflows().unwrap().into_iter().find(|w| w.name == route).expect(route);
    flow.def.steps.into_iter().find(|s| s.id == step_id).expect(step_id).instructions
}

/// The step ids the run visited, in order.
fn path(p: &Project, run_id: &str) -> Vec<String> {
    p.h.engine.get_workflow_run(run_id).unwrap().visits.into_iter().map(|v| v.step_id).collect()
}

fn result(body: &str, files: &[&Path], receipt: Option<Receipt>, verdict: Option<Verdict>) -> BridgeCommand {
    let files = files.iter().map(|f| f.display().to_string()).collect();
    BridgeCommand::Result { receipt, body: body.into(), files, outcome: None, verdict, decision: None }
}

/// Sends `command` from `session` within its turn, as a bot that fixes a refusal before it ends its turn.
async fn submit(p: &Project, session: &Session, command: BridgeCommand) -> BridgeResponse {
    p.h.engine.handle_bridge(request(&pane(&p.h, session), command)).await
}

/// Sends `command` from `session`, then ends its turn.
async fn hand_in(p: &Project, session: &Session, command: BridgeCommand) -> BridgeResponse {
    let response = submit(p, session, command).await;
    finish_turn(&p.h, &pane(&p.h, session)).await;
    response
}

/// The writer writes `text` at `place` in the copy and commits it there.
fn commit(copy: &Path, place: &str, text: &str) -> PathBuf {
    let file = copy.join(place);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, text).unwrap();
    git_in(copy, &["add", place]);
    git_in(copy, &["commit", "-q", "-m", &format!("Change {place}")]);
    file
}

/// A file of evidence in the delivery's evidence folder, beside the copy.
fn evidence(copy: &Path, name: &str, text: &str) -> PathBuf {
    let folder = copy.parent().unwrap().join("evidence");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(name), text).unwrap();
    folder.join(name)
}

/// A version 2 receipt at `stage` with `verdict`, citing `specs` and one check shown by `shown`, and covering the
/// requirements `covered` of the first spec as passed.
fn receipt(stage: &str, verdict: &str, specs: &[(&str, &Path)], shown: &Path, covered: &[&str]) -> Receipt {
    let status = if verdict == "passed" { "passed" } else { "failed" };
    let coverage: Vec<_> = covered
        .iter()
        .map(|id| json!({"spec_id": specs[0].0, "requirement_id": id, "status": "passed", "evidence": [shown]}))
        .collect();
    serde_json::from_value(json!({
        "version": 2, "stage": stage, "verdict": verdict,
        "specs": specs.iter().map(|(id, file)| json!({"id": id, "file": file})).collect::<Vec<_>>(),
        "checks": [{"name": "review", "status": status, "evidence": [shown]}],
        "coverage": coverage,
        "limitations": [],
    }))
    .unwrap()
}

/// The receipt the step handed in at its visit number `n`.
fn receipt_at(p: &Project, run_id: &str, step_id: &str, n: u32) -> RecordedReceipt {
    let visits = p.h.engine.get_workflow_run(run_id).unwrap().visits;
    let visit = visits.iter().find(|v| v.step_id == step_id && v.n == n).expect("the visit");
    let store = Store::open(&p.h.paths.db_path()).unwrap();
    let message = store.get_message(visit.result_message.as_deref().unwrap()).unwrap().unwrap();
    message.receipts.into_iter().next().expect("a receipt")
}

async fn assert_done(p: &Project, task: &WorkItem) {
    assert_eq!(p.h.engine.get_workflow_run(run_of(task)).unwrap().run.status, RunStatus::Finished);
    let done = item(p, &task.id).await;
    assert_eq!((done.state.as_str(), done.outcome.as_deref()), ("finished", Some("succeeded")));
}

/// The writer makes a change in the copy and hands it in with its test output.
async fn make_change(p: &Project, run_id: &str, copy: &Path, place: &str, text: &str) {
    let change = at(p, run_id, "change", &p.writer).await;
    commit(copy, place, text);
    let tests = evidence(copy, &format!("tests-{}.log", place.replace('/', "-")), "3 passing");
    let made = hand_in(p, &change, result("Made the change; the tests pass.", &[&tests], None, None)).await;
    assert!(made.ok, "{made:?}");
}

/// The reviewer reviews the change in the copy and hands in a receipt with `verdict`.
async fn review_change(p: &Project, run_id: &str, copy: &Path, verdict: &str) {
    let review = at(p, run_id, "review", &p.reviewer).await;
    let notes = evidence(copy, "review.md", &format!("Review: {verdict}."));
    let report = receipt("review_change", verdict, &[], &notes, &[]);
    let reviewed = hand_in(p, &review, result(&format!("Review: {verdict}."), &[&notes], Some(report), None)).await;
    assert!(reviewed.ok, "{reviewed:?}");
}

#[tokio::test]
async fn a_quick_fix_takes_one_correction_round_and_is_done_once_its_review_passes() {
    let p = project().await;
    let task = start(&p, "Dev: Quick fix", "Fix the export button label").await;
    let (run, copy) = (run_of(&task), copy_of(&p, &task));

    make_change(&p, run, &copy, "src/export.js", "label = 'Exprot';\n").await;
    review_change(&p, run, &copy, "changes_needed").await;
    make_change(&p, run, &copy, "src/export.js", "label = 'Export';\n").await;
    let fixed = git_in(&copy, &["rev-parse", "HEAD"]);
    review_change(&p, run, &copy, "passed").await;

    assert_done(&p, &task).await;
    assert_eq!(path(&p, run), ["change", "review", "change", "review"]);
    let rounds = [1, 2].map(|n| receipt_at(&p, run, "review", n).stamp.and_then(|s| s.review_round));
    assert_eq!(rounds, [Some(1), Some(2)], "Sonata records the review round, not the bot");
    let checked = receipt_at(&p, run, "review", 2).stamp.and_then(|s| s.candidate).expect("the code Sonata read");
    assert_eq!((checked.head_sha, checked.dirty), (fixed, false), "the review saw the fixed commit");
}

const SPEC: &str = "# Export notes as CSV\n\n## Goal & Context\n\nPMs want their notes in a spreadsheet.\n\n\
                    ## Acceptance Criteria\n\n- **R1:** The notes page has an Export CSV button.\n\
                    - **R2:** The file has one row per note.\n";

/// The writer writes the spec in the copy and commits it, the reviewer passes it, and the user approves the spec
/// through the approval the run asks for. Returns the spec in the copy.
async fn spec_approved(p: &Project, task: &WorkItem, copy: &Path) -> PathBuf {
    let run = run_of(task);
    let writing = at(p, run, "spec", &p.writer).await;
    let spec = commit(copy, ".sonata/specs/csv-export.md", SPEC);
    assert!(hand_in(p, &writing, result("The spec has two requirements.", &[&spec], None, None)).await.ok);

    let review = at(p, run, "spec_review", &p.reviewer).await;
    let notes = evidence(copy, "spec-review.md", "Both requirements can be tested.");
    let report = receipt("review_spec", "passed", &[("csv-export", &spec)], &notes, &[]);
    let reviewed = hand_in(p, &review, result("The spec is ready.", &[&spec, &notes], Some(report), None)).await;
    assert!(reviewed.ok, "{reviewed:?}");

    let asked = item(p, &task.id).await.waiting.and_then(|w| w.approval).expect("the spec waits for the user");
    assert_eq!(asked.step, "Approve the spec");
    let approved = ApprovedFile { name: "csv-export.md".into(), sha256: hash(SPEC.as_bytes()) };
    assert_eq!(asked.artifacts, [approved], "the user approves the spec the review named, not the review's notes");
    p.h.engine.answer_approval(run, &asked.approval_id, ApprovalAnswer::Approved, None).unwrap();
    settle().await;
    spec
}

#[tokio::test]
async fn a_feature_goes_from_an_approved_spec_to_a_change_checked_against_every_approved_requirement() {
    let p = project().await;
    let task = start(&p, "Dev: Feature", "Export notes as CSV").await;
    let (run, copy) = (run_of(&task), copy_of(&p, &task));
    let spec = spec_approved(&p, &task, &copy).await;

    make_change(&p, run, &copy, "src/export.js", "export function csv(notes) {}\n").await;
    review_change(&p, run, &copy, "passed").await;

    let check = at(&p, run, "check", &p.qa).await;
    let message = asked(&p, &check);
    assert!(message.contains(&instructions(&p, "Dev: Feature", "check")), "{message}");
    let approved = format!("the user approved \"csv-export.md\" (sha256 {}", &hash(SPEC.as_bytes())[..12]);
    assert!(message.contains(&approved), "the tester learns which spec the user approved: {message}");
    assert!(message.contains("\nDo not change files in the copy."), "{message}");
    let shown = evidence(&copy, "check.log", "Exported 3 notes from the notes page; the file has 3 rows.");
    let checked = |covered: &[&str]| {
        let report = receipt("verify_completion", "passed", &[("csv-export", &spec)], &shown, covered);
        result("Every requirement works.", &[&spec, &shown], Some(report), None)
    };
    let partly = submit(&p, &check, checked(&["R1"])).await;
    assert_eq!(
        partly.error.map(|e| e.message).as_deref(),
        Some("A passed verdict here must cover every requirement the user approved. Missing: csv-export:R2."),
        "a check that leaves an approved requirement out is refused"
    );
    let all = hand_in(&p, &check, checked(&["R1", "R2"])).await;
    assert!(all.ok, "{all:?}");

    assert_done(&p, &task).await;
    assert_eq!(path(&p, run), ["spec", "spec_review", "approve", "change", "review", "check"]);
    let receipt = receipt_at(&p, run, "check", 1);
    assert_eq!(p.h.engine.verified(run, &receipt).unwrap(), Some(Verified { passed: 2, total: 2 }));
}

/// Each part of the plan `parts`: its key and its state.
fn part_states(p: &Project, parts: &Orchestration) -> Vec<(String, TaskState)> {
    let run = p.h.engine.orchestration_view(&parts.id).unwrap().run;
    run.tasks.into_iter().map(|t| (t.spec.key, t.state)).collect()
}

/// A part of `parts` runs as a quick fix: the writer makes it in the delivery's copy, the reviewer passes it.
async fn quick_fix_part(p: &Project, parts: &Orchestration, key: &str, copy: &Path, place: &str) {
    let task = p.h.engine.orchestration_view(&parts.id).unwrap().run.tasks.into_iter().find(|t| t.spec.key == key);
    let run = task.and_then(|t| t.workflow_run_id).expect("the part runs a workflow");
    let part = p.h.engine.get_workflow_run(&run).unwrap().run;
    assert_eq!(part.name, "Dev: Quick fix");
    assert!(part.request_files.iter().any(|f| f.ends_with("csv-export.md")), "the spec goes with the part");
    make_change(p, &run, copy, place, &format!("// {key}\n")).await;
    review_change(p, &run, copy, "passed").await;
}

#[tokio::test]
async fn a_large_feature_runs_its_planned_parts_as_quick_fixes_in_order_then_checks_the_requirements() {
    use TaskState::{Running, Succeeded, Waiting};
    let p = project().await;
    let task = start(&p, "Dev: Large feature", "Export notes as CSV").await;
    let (run, copy) = (run_of(&task), copy_of(&p, &task));
    let spec = spec_approved(&p, &task, &copy).await;

    let plan = at(&p, run, "plan", &p.writer).await;
    assert!(asked(&p, &plan).contains(&instructions(&p, "Dev: Large feature", "plan")));
    let part = |key: &str, title: &str, requirement: &str, after: &[&str]| {
        json!({"key": key, "title": title, "instructions": format!("Build {requirement} of the attached spec."),
               "acceptance_criteria": [format!("csv-export:{requirement}")],
               "executor": {"kind": "workflow", "name": "Dev: Quick fix"}, "depends_on": after, "files": [spec]})
    };
    let plan_json = json!({"title": "Export notes as CSV", "goal": "Build the approved spec in two parts.",
        "tasks": [part("button", "Add the button", "R1", &[]), part("rows", "Write the rows", "R2", &["button"])]});
    let start_parts = BridgeCommand::OrchestrationStart { key: "parts".into(), body: plan_json.to_string() };
    let started = submit(&p, &plan, start_parts).await;
    assert!(started.ok, "{started:?}");
    let held =
        hand_in(&p, &plan, result("Two parts: the button, then the rows.", &[], None, Some(Verdict::Passed))).await;
    assert_eq!(
        held.output.as_deref(),
        Some("Final result saved. Waiting for subtasks and required reviews. End your turn.")
    );
    let [parts] = &p.h.engine.list_orchestrations().unwrap()[..] else { panic!("one plan") };
    let parts = parts.run.clone();
    assert_eq!(part_states(&p, &parts), [("button".into(), Running), ("rows".into(), Waiting)]);

    quick_fix_part(&p, &parts, "button", &copy, "src/button.js").await;
    assert_eq!(part_states(&p, &parts), [("button".into(), Succeeded), ("rows".into(), Running)]);
    assert_eq!(path(&p, run), ["spec", "spec_review", "approve", "plan"], "the plan waits for its parts");
    quick_fix_part(&p, &parts, "rows", &copy, "src/rows.js").await;
    assert_eq!(part_states(&p, &parts), [("button".into(), Succeeded), ("rows".into(), Succeeded)]);

    let check = at(&p, run, "check", &p.qa).await;
    let shown = evidence(&copy, "check.log", "Exported 3 notes from the notes page; the file has 3 rows.");
    let report = receipt("verify_completion", "passed", &[("csv-export", &spec)], &shown, &["R1", "R2"]);
    let checked = hand_in(&p, &check, result("Every requirement works.", &[&spec, &shown], Some(report), None)).await;
    assert!(checked.ok, "{checked:?}");

    assert_done(&p, &task).await;
    assert_eq!(path(&p, run), ["spec", "spec_review", "approve", "plan", "check"]);
}

/// With browser testing on, the setup check runs and its bot, the tester, hands in that the tests and a page in its
/// browser work. Returns the day of the check, as the bots are told it.
async fn browser_checked(p: &Project) -> String {
    p.h.engine.save_delivery_settings(DeliverySettingsInput { browser_qa: true, ..settings(p) }).unwrap();
    let id = p.h.engine.check_delivery_setup("Check delivery setup").unwrap().check.task_id.expect("a check task");
    settle().await;
    let task = item(p, &id).await;
    let session = task.primary_session_id.as_deref().expect("the check task started");
    let session = p.h.engine.find_session_view(session).await.unwrap().session;
    assert_eq!(session.bot_id, p.qa.id, "the tester runs the check");
    p.h.engine.pump_session(&session.id).await;
    let copy = copy_of(p, &task);
    let (tests, page) = (evidence(&copy, "tests.log", "3 passing"), evidence(&copy, "page.png", "the price list"));
    let receipt = serde_json::from_value(json!({
        "version": 2, "stage": "qa_probe", "verdict": "passed", "specs": [],
        "checks": [{"name": "tests", "command": "npm test", "exit_code": 0, "status": "passed", "evidence": [tests]},
                   {"name": "browser", "status": "passed", "evidence": [page]}],
        "coverage": [], "limitations": [],
    }))
    .unwrap();
    let handed = result("The tests and the browser work.", &[&tests, &page], Some(receipt), None);
    assert!(hand_in(p, &session, handed).await.ok);
    let view = p.h.engine.delivery_settings().unwrap();
    assert_eq!(view.check.status, SetupStatus::Passed, "{view:?}");
    let at = chrono::DateTime::parse_from_rfc3339(view.check.checked_at.as_deref().unwrap()).unwrap();
    at.with_timezone(&chrono::Local).format("%Y-%m-%d").to_string()
}

/// A Feature run up to Check the requirements, where `tester` takes the step: what the writer was asked to write the
/// spec, and what the tester is asked.
async fn feature_to_check(p: &Project, title: &str, tester: &Bot) -> (WorkItem, Session, String, String) {
    let task = start(p, "Dev: Feature", title).await;
    let (run, copy) = (run_of(&task), copy_of(p, &task));
    let writing = asked(p, &at(p, run, "spec", &p.writer).await);
    spec_approved(p, &task, &copy).await;
    make_change(p, run, &copy, "src/export.js", "export function csv(notes) {}\n").await;
    review_change(p, run, &copy, "passed").await;
    let check = at(p, run, "check", tester).await;
    let checking = asked(p, &check);
    (task, check, writing, checking)
}

#[tokio::test]
async fn only_the_bot_the_setup_check_ran_on_is_told_browser_testing_works() {
    let p = project().await;
    let day = browser_checked(&p).await;
    let (works, others) = ("Browser testing works here", "\nBrowser testing was checked only for @dev-qa. Do not open");

    let (task, check, writing, checking) = feature_to_check(&p, "Export notes as CSV", &p.qa).await;
    assert!(!writing.contains(works) && writing.contains(others), "the writer has no browser here: {writing}");
    assert_eq!(checking.matches(&format!("\n{works} (checked on {day}).\n")).count(), 1, "{checking}");
    let copy = copy_of(&p, &task);
    let (spec, shown) = (copy.join(".sonata/specs/csv-export.md"), evidence(&copy, "check.log", "3 rows."));
    let report = receipt("verify_completion", "passed", &[("csv-export", &spec)], &shown, &["R1", "R2"]);
    assert!(hand_in(&p, &check, result("Every requirement works.", &[&spec, &shown], Some(report), None)).await.ok);
    assert_done(&p, &task).await;

    let roles = DeliveryRoles { qa: Some(p.reviewer.id.clone()), ..settings(&p).roles };
    let moved = p.h.engine.save_delivery_settings(DeliverySettingsInput { browser_qa: true, roles, ..settings(&p) });
    assert_eq!(moved.unwrap().check.status, SetupStatus::Outdated);
    let (_, _, writing, checking) = feature_to_check(&p, "Import notes from CSV", &p.reviewer).await;
    assert!(!writing.contains(works), "{writing}");
    assert!(!checking.contains(works), "the check ran on another bot: {checking}");
}
