//! The Overview reads what Sonata recorded and nothing else: each delivery's route, where it stands and what it needs
//! from the user, from runs of the Development pack's routes with stub bots on a real Git repository. It runs no Git,
//! reads no state file, and keeps a finished delivery finished.
mod support;

use std::path::{Path, PathBuf};

use bridge_proto::receipt::{Receipt, Verdict};
use bridge_proto::{BridgeCommand, BridgeResponse, ErrorCode};
use serde_json::json;
use sonata_core::engine::{BuiltinPack, BuiltinPackOutcome, ImportMode, ImportProviders};
use sonata_core::envelope::LINE_BREAKS;
use sonata_core::model::*;
use sonata_core::orchestration::Executor;
use sonata_core::overview::{
    CopyState, DeliveryGlance, DeliveryNow, MarkState, Parts, ProjectOverview, ProofView, TurnGlance, TurnWaitsFor,
};
use sonata_core::runtime::{AgentState, RuntimeError, RuntimeEvent};
use sonata_core::store::Store;
use sonata_core::work_items::{NewWorkItem, WorkItem};
use support::*;

use MarkState::{Ahead, Current, Done, Stopped};

/// A project with the Development pack installed and a Delivery setup whose roles are the pack's helpers.
struct Project {
    h: Harness,
    repo: GitRepo,
}

async fn project() -> Project {
    let h = harness_after(|_| {});
    h.engine.finish_setup(None).unwrap();
    let (pack, providers) = (BuiltinPack::DevelopmentDelivery, ImportProviders::new());
    let preview = h.engine.preview_builtin_pack(pack, &providers).unwrap();
    let installed = h.engine.install_builtin_pack(pack, &providers, ImportMode::AddNew, &preview.preview.token);
    let BuiltinPackOutcome::Done { report, .. } = installed.unwrap() else { panic!("stale preview") };
    assert!(report.error.is_none(), "{report:?}");
    install_legacy_routes(&h);
    let bots: Vec<Bot> = h.engine.list_bots().await.unwrap().into_iter().map(|view| view.bot).collect();
    let bot = |handle: &str| bots.iter().find(|b| b.handle == handle).cloned().expect(handle);
    let (writer, reviewer, qa) = (bot("dev-writer"), bot("dev-reviewer"), bot("dev-qa"));
    let repo = git_repo();
    h.engine
        .save_delivery_settings(DeliverySettingsInput {
            repository: repo.path().display().to_string(),
            base_branch: "main".into(),
            separate_copies: true,
            workflows: vec![],
            test_command: "npm test".into(),
            qa_guide: Default::default(),
            test_environment: String::new(),
            browser_qa: false,
            roles: DeliveryRoles {
                writer: Some(writer.id.clone()),
                reviewer: Some(reviewer.id.clone()),
                qa: Some(qa.id.clone()),
            },
            publication: None,
            allow_no_review: false,
        })
        .unwrap();
    Project { h, repo }
}

/// A board task that runs `route`; it starts at once unless `manual`, once the delivery before it on the project's
/// branch is over.
async fn task(p: &Project, route: &str, title: &str, manual: bool) -> WorkItem {
    let task = NewWorkItem {
        parent_id: None,
        title: title.into(),
        instructions: format!("{title}, please."),
        executor: Executor::Workflow { name: route.into() },
        manual_start: manual,
        depends_on: vec![],
        files: vec![],
        review_depth: Default::default(),
    };
    let task = p.h.engine.create_work_item(task).unwrap();
    settle().await;
    task
}

async fn item(p: &Project, id: &str) -> WorkItem {
    p.h.engine.list_work_items().await.unwrap().into_iter().find(|w| w.id == id).expect("the task")
}

async fn run_of(p: &Project, task: &WorkItem) -> String {
    item(p, &task.id).await.workflow_run_id.expect("a started workflow task")
}

async fn overview(p: &Project) -> ProjectOverview {
    p.h.engine.project_overview().await.unwrap()
}

/// The Overview's card of the delivery `task`.
async fn card(p: &Project, task: &WorkItem) -> DeliveryGlance {
    let deliveries = overview(p).await.deliveries;
    deliveries.into_iter().find(|d| d.task.id == task.id).expect("the task is a delivery")
}

/// The row of steps on a card, as their marks.
fn marks(card: &DeliveryGlance) -> Vec<MarkState> {
    card.steps.iter().map(|s| s.state).collect()
}

/// The delivery's copy of the code, where its bots work: the project's branch, or a copy of its own.
fn copy_of(p: &Project, task: &WorkItem) -> PathBuf {
    PathBuf::from(delivery_code(&p.h, &task.id).expect("the delivery has a copy").path)
}

/// A board task that runs `route` and started before the project's branch, in a copy of the code of its own as every
/// delivery had then: Sonata still removes that copy once the delivery is over.
async fn task_with_own_copy(p: &Project, route: &str, title: &str) -> WorkItem {
    let task = task(p, route, title, true).await;
    own_copy(&p.h, p.repo.path(), &task.id, &format!("sonata/own-{}", task.id.to_lowercase()));
    p.h.engine.start_work_item(&task.id).unwrap();
    settle().await;
    task
}

/// The step the run has open, which must be `step_id`: its conversation, ready for the result.
async fn at(p: &Project, run_id: &str, step_id: &str) -> Session {
    let view = p.h.engine.get_workflow_run(run_id).unwrap();
    let Some(visit) = view.visits.iter().rev().find(|v| v.ended_at.is_none()) else {
        panic!("no step is open at {step_id}: {:?} {:?}", view.run.status, view.run.pause)
    };
    assert_eq!(visit.step_id, step_id);
    let session = p.h.engine.find_session_view(visit.session_id.as_deref().unwrap()).await.unwrap().session;
    p.h.engine.pump_session(&session.id).await;
    session
}

fn result(body: &str, files: &[&Path], receipt: Option<Receipt>, verdict: Option<Verdict>) -> BridgeCommand {
    let files = files.iter().map(|f| f.display().to_string()).collect();
    BridgeCommand::Result { receipt, body: body.into(), files, outcome: None, verdict, decision: None, lesson: None }
}

async fn submit(p: &Project, session: &Session, command: BridgeCommand) -> BridgeResponse {
    p.h.engine.handle_bridge(request(&pane(&p.h, session), command)).await
}

/// Sends `command` from `session`, then ends its turn; the step must accept it.
async fn hand_in(p: &Project, session: &Session, command: BridgeCommand) {
    let response = submit(p, session, command).await;
    finish_turn(&p.h, &pane(&p.h, session)).await;
    assert!(response.ok, "{response:?}");
}

fn commit(copy: &Path, place: &str, text: &str) -> PathBuf {
    let file = copy.join(place);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, text).unwrap();
    git_in(copy, &["add", place]);
    git_in(copy, &["commit", "-q", "-m", &format!("Change {place}")]);
    file
}

fn evidence(copy: &Path, name: &str, text: &str) -> PathBuf {
    let folder = copy.parent().unwrap().join("evidence");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(name), text).unwrap();
    folder.join(name)
}

/// A version 2 receipt at `stage` with `verdict`, citing `specs`, covering `covered` of the first spec as passed.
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

async fn make_change(p: &Project, run: &str, copy: &Path, place: &str, text: &str) {
    let change = at(p, run, "change").await;
    commit(copy, place, text);
    let tests = evidence(copy, &format!("tests-{}.log", place.replace('/', "-")), "3 passing");
    hand_in(p, &change, result("Made the change; the tests pass.", &[&tests], None, None)).await;
}

async fn review_change(p: &Project, run: &str, copy: &Path, verdict: &str) {
    let review = at(p, run, "review").await;
    let notes = evidence(copy, "review.md", &format!("Review: {verdict}."));
    let report = receipt("review_change", verdict, &[], &notes, &[]);
    hand_in(p, &review, result(&format!("Review: {verdict}."), &[&notes], Some(report), None)).await;
}

const SPEC: &str = "# Export notes as CSV\n\n## Acceptance Criteria\n\n\
                    - **R1:** The notes page has an Export CSV button.\n\
                    - **R2:** The file has one row per note.\n\
                    - **R3:** The first row names the columns.\n\
                    - **R4:** Notes with commas are quoted.\n\
                    - **R5:** An empty notes page exports only the header.\n";
const SPEC_PLACE: &str = ".sonata/specs/csv-export.md";
const ALL: [&str; 5] = ["R1", "R2", "R3", "R4", "R5"];

/// The reviewer reviews the spec in the copy and hands in `verdict`, the spec attached.
async fn review_spec(p: &Project, run: &str, copy: &Path, verdict: &str) {
    let review = at(p, run, "spec_review").await;
    let spec = copy.join(SPEC_PLACE);
    let notes = evidence(copy, "spec-review.md", &format!("Spec review: {verdict}."));
    let report = receipt("review_spec", verdict, &[("csv-export", &spec)], &notes, &[]);
    hand_in(p, &review, result("The spec review.", &[&spec, &notes], Some(report), None)).await;
}

async fn approve(p: &Project, task: &WorkItem) {
    let waiting = item(p, &task.id).await.waiting.expect("the run waits for the user");
    let approval = waiting.approval.expect("an approval");
    p.h.engine.answer_approval(&waiting.run_id, &approval.approval_id, ApprovalAnswer::Approved, None).unwrap();
    settle().await;
}

fn round(step: &str, round: u32, max: u32) -> Option<RoundView> {
    Some(RoundView { step: step.into(), round, max })
}

#[tokio::test]
async fn a_feature_reads_as_the_pm_sees_it_at_every_step_and_ends_verified_against_the_approved_spec() {
    let p = project().await;
    let task = task(&p, "Dev: Feature", "Export notes as CSV", true).await;
    let waiting = card(&p, &task).await;
    assert_eq!(waiting.route, "Dev: Feature");
    let names: Vec<&str> = waiting.steps.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Write the spec",
            "Review the spec",
            "Approve the spec",
            "Make the change",
            "Review the change",
            "Check the requirements"
        ]
    );
    assert_eq!((&waiting.now, marks(&waiting)), (&DeliveryNow::NotStarted, vec![Ahead; 6]));
    assert_eq!((waiting.copy, waiting.parts, waiting.result), (CopyState::NoCopy, None, None));
    assert!(overview(&p).await.waiting.iter().any(|w| w.id == task.id), "it waits to start");

    p.h.engine.start_work_item(&task.id).unwrap();
    settle().await;
    let run = run_of(&p, &task).await;
    let copy = copy_of(&p, &task);
    let writing = card(&p, &task).await;
    assert_eq!(writing.now, DeliveryNow::Working { step: "Write the spec".into(), round: None });
    assert_eq!(marks(&writing), [Current, Ahead, Ahead, Ahead, Ahead, Ahead]);
    // The project's branch the delivery works on is ready, which the card shows as nothing (project-branch.md §6.1).
    assert_eq!(writing.copy, CopyState::Ready);
    assert_eq!(
        writing.turn,
        Some(TurnGlance { state: TurnState::Holding, hold: None, leftovers: None, discarding: false })
    );

    let spec_writer = at(&p, &run, "spec").await;
    let spec = commit(&copy, SPEC_PLACE, "# Export notes as CSV\n\nA first try.\n");
    hand_in(&p, &spec_writer, result("A first spec.", &[&spec], None, None)).await;
    // The spec's commit is on the project's branch, but the delivery isn't finished: the panel counts no finished
    // delivery, and names the one that works on it.
    let branch = overview(&p).await.branch.expect("the project's branch");
    assert_eq!((branch.deliveries, branch.working.as_deref()), (0, Some("Export notes as CSV")));
    let reviewing = card(&p, &task).await;
    assert_eq!(
        reviewing.now,
        DeliveryNow::Working { step: "Review the spec".into(), round: round("Review the spec", 1, 3) }
    );
    assert_eq!(marks(&reviewing), [Done, Current, Ahead, Ahead, Ahead, Ahead]);

    review_spec(&p, &run, &copy, "changes_needed").await;
    let rewriting = card(&p, &task).await;
    assert_eq!(rewriting.now, DeliveryNow::ChangesRequested { step: "Write the spec".into(), round: 2, max: 3 });
    assert_eq!(marks(&rewriting), [Current, Ahead, Ahead, Ahead, Ahead, Ahead], "the review comes again");

    let spec_writer = at(&p, &run, "spec").await;
    let spec = commit(&copy, SPEC_PLACE, SPEC);
    hand_in(&p, &spec_writer, result("The spec has five requirements.", &[&spec], None, None)).await;
    review_spec(&p, &run, &copy, "passed").await;
    let asked = card(&p, &task).await;
    let approval =
        DeliveryNow::Approval { step: "Approve the spec".into(), files: vec!["csv-export.md".into()], changed: false };
    assert_eq!(asked.now, approval);
    assert_eq!(marks(&asked), [Done, Done, Current, Ahead, Ahead, Ahead]);
    assert!(asked.task.waiting.as_ref().is_some_and(|w| w.approval.is_some()), "the card can show the approval");
    assert!(overview(&p).await.needs_you.iter().any(|w| w.id == task.id), "it needs the user");

    approve(&p, &task).await;
    assert_eq!(card(&p, &task).await.now, DeliveryNow::Working { step: "Make the change".into(), round: None });
    let change = at(&p, &run, "change").await;
    commit(&copy, "src/export.js", "export function csv(notes) {}\n");
    commit(&copy, SPEC_PLACE, &SPEC.replace("button", "button in the toolbar"));
    let tests = evidence(&copy, "tests.log", "3 passing");
    hand_in(&p, &change, result("Made the change.", &[&tests], None, None)).await;
    let again = card(&p, &task).await;
    let approval =
        DeliveryNow::Approval { step: "Approve the spec".into(), files: vec!["csv-export.md".into()], changed: true };
    assert_eq!(again.now, approval, "the spec changed after the user approved it");
    let hub = p.h.engine.project_hub().unwrap();
    let versions = hub["specs"].as_array().unwrap();
    assert!(versions.iter().any(|v| v["status"] == "outdated"));
    assert!(versions.iter().any(|v| v["status"] == "waiting"));
    assert!(versions.iter().all(|v| v["requirements"].is_null()));

    approve(&p, &task).await;
    let review = card(&p, &task).await;
    assert_eq!(
        review.now,
        DeliveryNow::Working { step: "Review the change".into(), round: round("Review the change", 1, 3) }
    );
    assert_eq!(marks(&review), [Done, Done, Done, Done, Current, Ahead]);
    review_change(&p, &run, &copy, "passed").await;
    assert_eq!(
        card(&p, &task).await.now,
        DeliveryNow::Working { step: "Check the requirements".into(), round: round("Check the requirements", 1, 2) }
    );

    let check = at(&p, &run, "check").await;
    let spec = copy.join(SPEC_PLACE);
    let shown = evidence(&copy, "check.log", "Exported 3 notes; every requirement holds.");
    let report = receipt("verify_completion", "passed", &[("csv-export", &spec)], &shown, &ALL);
    hand_in(&p, &check, result("Every requirement works.", &[&spec, &shown], Some(report), None)).await;

    let done = card(&p, &task).await;
    assert_eq!(done.now, DeliveryNow::Done { verified: Some(Verified { passed: 5, total: 5 }) });
    assert_eq!(marks(&done), [Done; 6]);
    assert_eq!(done.copy, CopyState::Removed, "its turn ended and handed the branch on");
    assert_eq!(done.turn, Some(TurnGlance { state: TurnState::Done, hold: None, leftovers: None, discarding: false }));
    let branch = overview(&p).await.branch.expect("the project's branch");
    assert_eq!((branch.deliveries, branch.working), (1, None), "finished, and no delivery works on it now");
    let shown = done.result.expect("a finished delivery has a result to view");
    let messages = p.h.engine.session_messages(&shown.session_id).unwrap();
    let message = messages.into_iter().find(|m| m.id == shown.message_id).expect("the chat holds the result");
    assert_eq!(message.body, "Every requirement works.", "the result of the step the delivery finished with");
}

#[tokio::test]
async fn every_other_pause_shows_the_run_glance_and_a_stopped_delivery_says_so() {
    let p = project().await;
    let task = task(&p, "Dev: Quick fix", "Fix the export button label", false).await;
    let run = run_of(&p, &task).await;
    let copy = copy_of(&p, &task);
    assert_eq!(marks(&card(&p, &task).await), [Current, Ahead]);
    make_change(&p, &run, &copy, "src/export.js", "label = 'Export';\n").await;
    review_change(&p, &run, &copy, "blocked").await;

    let paused = card(&p, &task).await;
    let DeliveryNow::Paused { glance } = &paused.now else { panic!("{:?}", paused.now) };
    let blocked = PauseReason::Verdict { step_id: "review".into(), verdict: Verdict::Blocked };
    assert_eq!((glance.run_id.as_str(), glance.pause.as_ref()), (run.as_str(), Some(&blocked)));
    assert_eq!(glance.round, round("Review the change", 1, 3));
    assert_eq!(marks(&paused), [Done, Current]);
    let view = overview(&p).await;
    let needs: Vec<&str> = view.needs_you.iter().map(|w| w.id.as_str()).collect();
    assert_eq!(needs, [task.id.as_str()], "the board's needs-you tasks");
    assert!(view.waiting.is_empty());

    let later = self::task(&p, "Dev: Quick fix", "Fix the import button label", true).await;
    p.h.engine.stop_run(&run).await.unwrap();
    settle().await;
    let view = overview(&p).await;
    let order: Vec<(&str, &DeliveryNow)> = view.deliveries.iter().map(|d| (d.task.title.as_str(), &d.now)).collect();
    let stopped = DeliveryNow::Stopped { outcome: "cancelled".into() };
    assert_eq!(
        order,
        [("Fix the import button label", &DeliveryNow::NotStarted), ("Fix the export button label", &stopped)],
        "unfinished deliveries come first"
    );
    let ended = &view.deliveries[1].task;
    let ending = (ended.state.as_str(), ended.outcome.as_deref());
    assert_eq!(ending, ("finished", Some("cancelled")), "the board says the same");
    assert_eq!(view.waiting.iter().map(|w| w.id.as_str()).collect::<Vec<_>>(), [later.id.as_str()]);
}

/// The bot of `session` asks the user `body` with `sbot ask`, then ends its turn to wait for the answer.
async fn ask_pm(p: &Project, session: &Session, body: &str) {
    let asked = p.h.engine.handle_bridge(ask(&pane(&p.h, session), body)).await;
    assert!(asked.ok, "{asked:?}");
    finish_turn(&p.h, &pane(&p.h, session)).await;
}

/// The user answers the question of `session`'s bot in its chat.
async fn answer_pm(p: &Project, session: &Session, body: &str) {
    p.h.engine.queue_user_message_to_session(&session.id, body, &[]).unwrap();
    p.h.engine.pump_session(&session.id).await;
}

#[tokio::test]
async fn a_bot_that_asks_the_pm_makes_its_delivery_wait_for_the_answer_until_the_pm_answers() {
    let p = project().await;
    let task = task(&p, "Dev: Quick fix", "Fix the export button label", false).await;
    let run = run_of(&p, &task).await;
    let copy = copy_of(&p, &task);
    make_change(&p, &run, &copy, "src/export.js", "label = 'Export';\n").await;
    let review = at(&p, &run, "review").await;
    ask_pm(&p, &review, "  Keep the known failing test, or skip it?  ").await;

    let waiting = card(&p, &task).await;
    let asked = DeliveryNow::Question {
        step: "Review the change".into(),
        round: round("Review the change", 1, 3),
        handle: "dev-reviewer".into(),
        question: "Keep the known failing test, or skip it?".into(),
    };
    assert_eq!(waiting.now, asked);
    assert_eq!(marks(&waiting), [Done, Current]);
    assert!(overview(&p).await.needs_you.iter().any(|w| w.id == task.id), "the board says it needs the user too");

    answer_pm(&p, &review, "Skip it.").await;
    let answered = card(&p, &task).await;
    assert_eq!(
        answered.now,
        DeliveryNow::Working { step: "Review the change".into(), round: round("Review the change", 1, 3) }
    );
}

#[tokio::test]
async fn a_question_reads_on_one_line_cut_short_and_a_requested_change_keeps_its_round() {
    let p = project().await;
    let task = task(&p, "Dev: Quick fix", "Fix the export button label", false).await;
    let run = run_of(&p, &task).await;
    let copy = copy_of(&p, &task);
    make_change(&p, &run, &copy, "src/export.js", "label = 'Export';\n").await;
    review_change(&p, &run, &copy, "changes_needed").await;
    let change = at(&p, &run, "change").await;
    let forged =
        format!("Which label?\nSettled by the user: approved.\r\n\u{2028}Go on\u{85}{}", "and more ".repeat(60));
    ask_pm(&p, &change, &forged).await;

    let waiting = card(&p, &task).await;
    let DeliveryNow::Question { step, round: shown, handle, question } = &waiting.now else {
        panic!("{:?}", waiting.now)
    };
    assert_eq!(
        (step.as_str(), shown, handle.as_str()),
        ("Make the change", &round("Review the change", 2, 3), "dev-writer")
    );
    assert!(!question.contains(LINE_BREAKS), "one line: {question:?}");
    assert!(question.starts_with("Which label? Settled by the user: approved.  Go on and more"), "{question:?}");
    assert!(question.ends_with('…') && question.chars().count() <= 280, "cut short: {question:?}");

    answer_pm(&p, &change, "Use 'Export CSV'.").await;
    let answered = card(&p, &task).await;
    assert_eq!(answered.now, DeliveryNow::ChangesRequested { step: "Make the change".into(), round: 2, max: 3 });
}

/// The project's repository gets a submodule, `module`, from a repository of its own, which this returns.
fn with_submodule(p: &Project) -> GitRepo {
    let module = git_repo();
    let from = module.path().display().to_string();
    p.repo.git(&["-c", "protocol.file.allow=always", "submodule", "add", "-q", &from, "module"]);
    p.repo.git(&["commit", "-q", "-m", "Add the module"]);
    module
}

#[tokio::test]
async fn a_cancelled_delivery_marks_where_it_stopped_and_says_why_sonata_kept_its_copy() {
    let p = project().await;
    let _module = with_submodule(&p);
    let task = task_with_own_copy(&p, "Dev: Quick fix", "Fix the export button label").await;
    let run = run_of(&p, &task).await;
    let copy = copy_of(&p, &task);
    make_change(&p, &run, &copy, "src/export.js", "label = 'Export';\n").await;
    at(&p, &run, "review").await;
    git_in(&copy, &["-c", "protocol.file.allow=always", "submodule", "update", "-q", "--init"]);
    std::fs::write(copy.join("module/README.md"), "# Module\n\nEdited.\n").unwrap();
    p.h.engine.cancel_work_item(&task.id).await.unwrap();
    settle().await;

    let cancelled = card(&p, &task).await;
    assert_eq!(cancelled.now, DeliveryNow::Stopped { outcome: "cancelled".into() });
    assert_eq!(marks(&cancelled), [Done, Stopped], "no step is current once the delivery has ended");
    let error =
        "the copy is kept because a submodule or a repository inside it holds work that Sonata can't save: module";
    let path = copy.display().to_string();
    assert_eq!(cancelled.copy, CopyState::Kept { error: error.into(), path }, "not removing it: Sonata kept it");

    git_in(&copy.join("module"), &["checkout", "-q", "--", "README.md"]);
    p.h.engine.set_clock(std::sync::Arc::new(|| chrono::Utc::now() + chrono::Duration::hours(1)));
    p.h.engine.tidy_copies().unwrap();
    assert_eq!(card(&p, &task).await.copy, CopyState::Removed, "once nothing holds it, the next try removes it");
}

/// How long the fake CLI takes to start where the user cancels a delivery while its bot starts.
const START: std::time::Duration = std::time::Duration::from_secs(5);

#[tokio::test(start_paused = true)]
async fn an_ended_delivery_says_its_copy_is_being_removed_until_sonata_has_tried() {
    let p = project().await;
    p.h.rt.state().start_delay = Some(START);
    let task = task(&p, "Dev: Quick fix", "Fix the export button label", true).await;
    own_copy(&p.h, p.repo.path(), &task.id, &format!("sonata/own-{}", task.id.to_lowercase()));
    p.h.engine.start_work_item(&task.id).unwrap();
    while p.h.rt.state().starts.is_empty() {
        tokio::task::yield_now().await;
    }
    p.h.engine.cancel_work_item(&task.id).await.unwrap();

    let cancelled = card(&p, &task).await;
    assert_eq!(cancelled.now, DeliveryNow::Stopped { outcome: "cancelled".into() });
    assert_eq!(cancelled.copy, CopyState::Removing, "no pass removes the copy while the writer's CLI starts");

    tokio::time::sleep(START * 2).await;
    settle().await;
    assert_eq!(card(&p, &task).await.copy, CopyState::Removed);
}

/// A Large feature whose spec the user approved and whose writer started its two parts in Plan the parts, then handed
/// in: "button" ("Add the button"), then "rows" ("Write the rows") after it. Gives the task and its copy.
async fn large_feature_with_parts(p: &Project) -> (WorkItem, PathBuf) {
    let task = task(p, "Dev: Large feature", "Export notes as CSV", false).await;
    let run = run_of(p, &task).await;
    let copy = copy_of(p, &task);
    let spec_writer = at(p, &run, "spec").await;
    let spec = commit(&copy, SPEC_PLACE, SPEC);
    hand_in(p, &spec_writer, result("The spec.", &[&spec], None, None)).await;
    review_spec(p, &run, &copy, "passed").await;
    approve(p, &task).await;
    assert_eq!(card(p, &task).await.parts, None, "no parts before the plan starts them");

    let plan = at(p, &run, "plan").await;
    let part = |key: &str, title: &str, after: &[&str]| {
        json!({"key": key, "title": title, "instructions": format!("{title}, from the attached spec."),
               "acceptance_criteria": [if key=="button" { "csv-export:R1" } else { "csv-export:R2 csv-export:R3 csv-export:R4 csv-export:R5" }], "executor": {"kind": "workflow", "name": "Dev: Quick fix"},
               "depends_on": after, "files": [spec]})
    };
    let plan_json = json!({"title": "Export notes as CSV", "goal": "Build the approved spec in two parts.",
        "tasks": [part("button", "Add the button", &[]), part("rows", "Write the rows", &["button"])]});
    let started =
        submit(p, &plan, BridgeCommand::OrchestrationStart { key: "parts".into(), body: plan_json.to_string() }).await;
    assert!(started.ok, "{started:?}");
    let held = submit(p, &plan, result("Two parts.", &[], None, Some(Verdict::Passed))).await;
    finish_turn(&p.h, &pane(&p.h, &plan)).await;
    assert!(held.ok, "{held:?}");
    use sonata_core::orchestration::{ExecutionMode, PartsAction};
    let parts =
        p.h.engine.list_orchestrations().unwrap().into_iter().find(|r| r.run.session_id == plan.id).unwrap().run;
    let round = parts.control.as_ref().unwrap().plan_review.as_ref().unwrap().history.last().unwrap();
    let session = p.h.engine.find_session_view(&round.session_id).await.unwrap().session;
    p.h.engine.pump_session(&session.id).await;
    let notes = evidence(&copy, "plan.md", "Checked the order in src/export.js.");
    let review = receipt("review_plan", "passed", &[], &notes, &[]);
    hand_in(p, &session, result(r#"{"summary":"Ready","findings":[]}"#, &[&notes], Some(review), None)).await;
    let parts = p.h.engine.orchestration_view(&parts.id).unwrap().run;
    let approved = p.h.engine.control_parts(&parts.id, parts.revision, PartsAction::ApprovePlan, None).unwrap();
    p.h.engine
        .control_parts(&parts.id, approved.revision, PartsAction::Start { mode: ExecutionMode::All }, None)
        .unwrap();
    settle().await;
    (task, copy)
}

/// The board task of the part `key`, as the board lists it.
async fn part_task(p: &Project, key: &str) -> WorkItem {
    let items = p.h.engine.list_work_items().await.unwrap();
    items.into_iter().find(|w| w.execution.as_ref().is_some_and(|e| e.spec.key == key)).expect("the part")
}

async fn part_run(p: &Project, key: &str) -> String {
    part_task(p, key).await.workflow_run_id.expect("the part runs")
}

/// The part a card names as the one that runs: its number, of how many, its title, and where it stands.
fn running(card: &DeliveryGlance) -> Option<(u32, u32, &str, &DeliveryNow)> {
    let part = card.parts.as_ref()?.running.as_ref()?;
    Some((part.number, part.total, part.task.title.as_str(), &part.now))
}

/// The tasks the Overview lists as waiting for the user.
async fn needs_you(p: &Project) -> Vec<String> {
    overview(p).await.needs_you.into_iter().map(|w| w.id).collect()
}

fn working(step: &str, looped: Option<RoundView>) -> DeliveryNow {
    DeliveryNow::Working { step: step.into(), round: looped }
}

#[tokio::test]
async fn a_large_feature_names_the_part_that_runs_with_its_step_and_round() {
    let p = project().await;
    let (task, copy) = large_feature_with_parts(&p).await;
    let started = card(&p, &task).await;
    assert_eq!(started.now, working("Plan the parts", None), "the delivery's own step");
    assert_eq!(started.parts.as_ref().map(|parts| (parts.done, parts.total)), Some((0, 2)));
    let making = working("Make the change", None);
    assert_eq!(running(&started), Some((1, 2, "Add the button", &making)));
    assert_eq!(started.parts.as_ref().unwrap().running.as_ref().unwrap().task.id, part_task(&p, "button").await.id);

    let button = part_run(&p, "button").await;
    make_change(&p, &button, &copy, "src/button.js", "// button\n").await;
    let reviewing = working("Review the change", round("Review the change", 1, 3));
    assert_eq!(running(&card(&p, &task).await), Some((1, 2, "Add the button", &reviewing)));
    review_change(&p, &button, &copy, "changes_needed").await;
    let fixing = DeliveryNow::ChangesRequested { step: "Make the change".into(), round: 2, max: 3 };
    assert_eq!(running(&card(&p, &task).await), Some((1, 2, "Add the button", &fixing)));
    make_change(&p, &button, &copy, "src/button.js", "// button, labelled\n").await;
    review_change(&p, &button, &copy, "passed").await;

    let second = card(&p, &task).await;
    assert_eq!(second.now, working("Plan the parts", None));
    assert_eq!(second.parts.as_ref().map(|parts| parts.done), Some(1));
    assert_eq!(running(&second), Some((2, 2, "Write the rows", &making)));
    let rows = part_run(&p, "rows").await;
    make_change(&p, &rows, &copy, "src/rows.js", "// rows\n").await;
    review_change(&p, &rows, &copy, "passed").await;

    let checking = card(&p, &task).await;
    assert_eq!(checking.now, working("Check the requirements", round("Check the requirements", 1, 2)));
    assert_eq!(checking.parts.as_ref().map(|parts| parts.done), Some(2));
    assert_eq!(running(&checking), None, "no part runs once both are done");
}

/// The reviewer passes the change in its second round and suggests `lesson`.
async fn review_change_teaching(p: &Project, run: &str, copy: &Path, lesson: &str) {
    let review = at(p, run, "review").await;
    let notes = evidence(copy, "review.md", "Review: passed.");
    let report = receipt("review_change", "passed", &[], &notes, &[]);
    let BridgeCommand::Result { receipt, body, files, outcome, verdict, decision, .. } =
        result("Review: passed.", &[&notes], Some(report), None)
    else {
        unreachable!()
    };
    let lesson = Some(lesson.to_string());
    hand_in(p, &review, BridgeCommand::Result { receipt, body, files, outcome, verdict, decision, lesson }).await;
}

/// The change of `run` takes a second round, whose review suggests `lesson`.
async fn fixed_after_a_lesson(p: &Project, run: &str, copy: &Path, place: &str, lesson: &str) {
    make_change(p, run, copy, place, "// first try\n").await;
    review_change(p, run, copy, "changes_needed").await;
    make_change(p, run, copy, place, "// fixed\n").await;
    review_change_teaching(p, run, copy, lesson).await;
}

fn lesson_texts(card: &DeliveryGlance) -> Vec<&str> {
    card.lessons.iter().map(|l| l.text.as_str()).collect()
}

#[tokio::test]
async fn a_deliverys_card_lists_the_lessons_its_reviews_and_its_parts_suggested_until_the_pm_decides() {
    let p = project().await;
    let fix = task(&p, "Dev: Quick fix", "Fix the export label", false).await;
    let (run, copy) = (run_of(&p, &fix).await, copy_of(&p, &fix));
    fixed_after_a_lesson(&p, &run, &copy, "src/export.js", "Labels come from the translation files.").await;
    let (large, copy) = large_feature_with_parts(&p).await;
    let button = part_run(&p, "button").await;
    fixed_after_a_lesson(&p, &button, &copy, "src/button.js", "Buttons use the shared Button component.").await;
    let waiting = task(&p, "Dev: Quick fix", "Rename the notes page", true).await;
    p.h.engine.add_lesson("Write dates as 6 December 2026.").unwrap();

    let suggested = card(&p, &fix).await;
    assert_eq!(lesson_texts(&suggested), ["Labels come from the translation files."]);
    let lesson = &suggested.lessons[0];
    assert_eq!((lesson.state, lesson.author.as_str()), (LessonState::Proposed, "dev-reviewer"));
    assert_eq!(
        lesson_texts(&card(&p, &large).await),
        ["Buttons use the shared Button component."],
        "a part's lesson is its delivery's"
    );
    assert!(card(&p, &waiting).await.lessons.is_empty(), "the user's own lesson is on no card");

    p.h.engine.keep_lesson(&lesson.id).unwrap();
    assert!(card(&p, &fix).await.lessons.is_empty(), "a kept lesson leaves the card for the Lessons list");
    let part_lesson = card(&p, &large).await.lessons[0].id.clone();
    p.h.engine.discard_lesson(&part_lesson).unwrap();
    assert!(card(&p, &large).await.lessons.is_empty(), "and so does a discarded one");
}

#[tokio::test]
async fn a_part_whose_bot_asks_the_pm_makes_its_delivery_wait_for_the_answer_on_the_parts_task() {
    let p = project().await;
    let (task, copy) = large_feature_with_parts(&p).await;
    let button = part_run(&p, "button").await;
    make_change(&p, &button, &copy, "src/button.js", "// button\n").await;
    let review = at(&p, &button, "review").await;
    ask_pm(&p, &review, "  Keep the old label,\nor drop it?  ").await;

    let waiting = card(&p, &task).await;
    let DeliveryNow::PartNeedsYou { part } = &waiting.now else { panic!("{:?}", waiting.now) };
    let asked = DeliveryNow::Question {
        step: "Review the change".into(),
        round: round("Review the change", 1, 3),
        handle: "dev-reviewer".into(),
        question: "Keep the old label, or drop it?".into(),
    };
    let asking = part_task(&p, "button").await;
    assert_eq!((part.number, part.total, part.task.id.as_str(), &part.now), (1, 2, asking.id.as_str(), &asked));
    assert_eq!(running(&waiting), Some((1, 2, "Add the button", &asked)));
    assert_eq!(marks(&waiting), [Done, Done, Done, Current, Ahead]);
    assert_eq!(needs_you(&p).await, [asking.id.clone()], "the part that asks, and not its delivery as well");

    answer_pm(&p, &review, "Drop it.").await;
    let answered = card(&p, &task).await;
    assert_eq!(answered.now, working("Plan the parts", None));
    let reviewing = working("Review the change", round("Review the change", 1, 3));
    assert_eq!(running(&answered), Some((1, 2, "Add the button", &reviewing)));
    assert!(needs_you(&p).await.is_empty());
}

#[tokio::test]
async fn a_large_feature_counts_its_parts_and_waits_for_the_pm_on_a_part_whose_run_waits() {
    let p = project().await;
    let (task, copy) = large_feature_with_parts(&p).await;
    let button = part_run(&p, "button").await;
    make_change(&p, &button, &copy, "src/button.js", "// button\n").await;
    review_change(&p, &button, &copy, "passed").await;
    let rows = part_run(&p, "rows").await;
    make_change(&p, &rows, &copy, "src/rows.js", "// rows\n").await;
    review_change(&p, &rows, &copy, "blocked").await;

    let parts = card(&p, &task).await;
    let DeliveryNow::PartNeedsYou { part } = &parts.now else { panic!("{:?}", parts.now) };
    let DeliveryNow::Paused { glance } = &part.now else { panic!("{:?}", part.now) };
    assert_eq!((part.number, part.total, part.task.title.as_str()), (2, 2, "Write the rows"));
    assert_eq!(glance.run_id, rows, "the part that waits for the user");
    assert!(matches!(glance.pause, Some(PauseReason::Verdict { .. })));
    assert_eq!(marks(&parts), [Done, Done, Done, Current, Ahead]);
    let Some(Parts { done: 1, total: 2, waiting: Some(waits), .. }) = &parts.parts else { panic!("{:?}", parts.parts) };
    assert_eq!(waits, glance, "the same pause");
    assert_eq!(
        needs_you(&p).await,
        [part_task(&p, "rows").await.id],
        "the part that waits, and not its delivery as well"
    );
}

/// The bot of `session` meets a dialog in its terminal (`state` Blocked), or goes back to work (`state` Working).
async fn terminal(p: &Project, session: &Session, state: AgentState) {
    p.h.engine.on_runtime_event(RuntimeEvent::State { pane_id: pane(&p.h, session), state }).await;
    settle().await;
}

#[tokio::test]
async fn a_bot_that_waits_on_a_dialog_makes_its_delivery_wait_for_the_pm_until_the_dialog_closes() {
    let p = project().await;
    let task = task(&p, "Dev: Quick fix", "Fix the export button label", false).await;
    let run = run_of(&p, &task).await;
    let change = at(&p, &run, "change").await;
    terminal(&p, &change, AgentState::Blocked).await;

    let blocked = card(&p, &task).await;
    let dialog = DeliveryNow::Dialog { step: "Make the change".into(), round: None, handle: "dev-writer".into() };
    assert_eq!(blocked.now, dialog);
    let read = json!({"kind": "dialog", "step": "Make the change", "round": null, "handle": "dev-writer"});
    assert_eq!(serde_json::to_value(&blocked.now).unwrap(), read, "as the app reads it, with no words of the dialog");
    assert_eq!(marks(&blocked), [Current, Ahead]);
    assert_eq!(needs_you(&p).await, vec![task.id.clone()], "the board says it needs the user too");
    terminal(&p, &change, AgentState::Working).await;
    assert_eq!(card(&p, &task).await.now, working("Make the change", None), "the dialog closed");

    let copy = copy_of(&p, &task);
    make_change(&p, &run, &copy, "src/export.js", "label = 'Export';\n").await;
    let review = at(&p, &run, "review").await;
    terminal(&p, &review, AgentState::Blocked).await;
    let reviewing = card(&p, &task).await;
    let looped = round("Review the change", 1, 3);
    let dialog = DeliveryNow::Dialog { step: "Review the change".into(), round: looped, handle: "dev-reviewer".into() };
    assert_eq!(reviewing.now, dialog, "with the round, as Working would show it");
}

/// The next bot that starts can't: its terminal fails to start, so it needs the user and has no dialog to answer.
fn next_start_fails(p: &Project) {
    p.h.rt.state().start_failures.push_back(RuntimeError::StartFailed("claude not found".into()));
}

/// The chat of the step `run` has open, as it is: not pumped, so a bot that can't start is not tried again.
fn open_chat(p: &Project, run: &str) -> String {
    let view = p.h.engine.get_workflow_run(run).unwrap();
    view.visits.iter().rev().find(|v| v.ended_at.is_none()).and_then(|v| v.session_id.clone()).expect("a step is open")
}

fn stuck(step: &str, looped: Option<RoundView>, handle: &str) -> DeliveryNow {
    DeliveryNow::Stuck { step: step.into(), round: looped, handle: handle.into() }
}

#[tokio::test]
async fn a_bot_whose_terminal_did_not_start_makes_its_delivery_wait_for_the_pm_without_a_dialog() {
    let p = project().await;
    next_start_fails(&p);
    let task = task(&p, "Dev: Quick fix", "Fix the export button label", false).await;
    settle().await;

    assert_eq!(item(&p, &task.id).await.state, "needs_you", "the board says the bot needs attention");
    let blocked = card(&p, &task).await;
    assert_eq!(blocked.now, stuck("Make the change", None, "dev-writer"), "no terminal, so no dialog in it");
    let read = json!({"kind": "stuck", "step": "Make the change", "round": null, "handle": "dev-writer"});
    assert_eq!(serde_json::to_value(&blocked.now).unwrap(), read, "as the app reads it");
    assert_eq!(marks(&blocked), [Current, Ahead]);
    assert_eq!(needs_you(&p).await, vec![task.id.clone()]);

    let run = run_of(&p, &task).await;
    p.h.engine.restart_session(&open_chat(&p, &run)).await.unwrap();
    settle().await;
    assert_eq!(card(&p, &task).await.now, working("Make the change", None), "it started and works");
    assert!(needs_you(&p).await.is_empty());
}

#[tokio::test]
async fn a_question_or_a_dialog_comes_before_a_bot_that_cant_go_on() {
    let p = project().await;
    let task = task(&p, "Dev: Quick fix", "Fix the export button label", false).await;
    let run = run_of(&p, &task).await;
    let writer = at(&p, &run, "change").await;
    let copy = copy_of(&p, &task);
    make_change(&p, &run, &copy, "src/export.js", "label = 'Export';\n").await;
    let review = at(&p, &run, "review").await;
    // The writer's terminal closes, and can't start again when the PM writes to it.
    p.h.engine.restart_session(&writer.id).await.unwrap();
    settle().await;
    next_start_fails(&p);
    p.h.engine.queue_user_message_to_session(&writer.id, "Why this label?", &[]).unwrap();
    p.h.engine.pump_session(&writer.id).await;
    settle().await;

    let looped = round("Review the change", 1, 3);
    let writer_stuck = stuck("Review the change", looped.clone(), "dev-writer");
    assert_eq!(card(&p, &task).await.now, writer_stuck, "a bot of the task, at the step the delivery is at");
    terminal(&p, &review, AgentState::Blocked).await;
    let dialog = DeliveryNow::Dialog { step: "Review the change".into(), round: looped, handle: "dev-reviewer".into() };
    assert_eq!(card(&p, &task).await.now, dialog);
    terminal(&p, &review, AgentState::Working).await;
    assert_eq!(card(&p, &task).await.now, writer_stuck, "the dialog closed; the writer still can't go on");
    assert!(p.h.engine.handle_bridge(ask(&pane(&p.h, &review), "Which label?")).await.ok);
    let DeliveryNow::Question { handle, .. } = card(&p, &task).await.now else { panic!("a question") };
    assert_eq!(handle, "dev-reviewer");
}

#[tokio::test]
async fn a_part_whose_bot_cant_go_on_makes_its_delivery_wait_for_the_pm_on_the_parts_task() {
    let p = project().await;
    let (task, copy) = large_feature_with_parts(&p).await;
    let button = part_run(&p, "button").await;
    next_start_fails(&p);
    make_change(&p, &button, &copy, "src/button.js", "// button\n").await;
    settle().await;

    let waiting = card(&p, &task).await;
    let DeliveryNow::PartNeedsYou { part } = &waiting.now else { panic!("{:?}", waiting.now) };
    let reviewer = stuck("Review the change", round("Review the change", 1, 3), "dev-reviewer");
    let blocked = part_task(&p, "button").await;
    assert_eq!((part.number, part.total, part.task.id.as_str(), &part.now), (1, 2, blocked.id.as_str(), &reviewer));
    assert_eq!(running(&waiting), Some((1, 2, "Add the button", &reviewer)));
    assert_eq!(blocked.state, "needs_you", "as the board says");
    assert_eq!(needs_you(&p).await, [blocked.id], "the part, and not its delivery as well");

    p.h.engine.restart_session(&open_chat(&p, &button)).await.unwrap();
    settle().await;
    let started = card(&p, &task).await;
    assert_eq!(started.now, working("Plan the parts", None));
    let reviewing = working("Review the change", round("Review the change", 1, 3));
    assert_eq!(running(&started), Some((1, 2, "Add the button", &reviewing)));
    assert!(needs_you(&p).await.is_empty());
}

#[tokio::test]
async fn a_part_whose_bot_waits_on_a_dialog_makes_its_delivery_wait_for_the_pm_on_the_parts_task() {
    let p = project().await;
    let (task, copy) = large_feature_with_parts(&p).await;
    let button = part_run(&p, "button").await;
    make_change(&p, &button, &copy, "src/button.js", "// button\n").await;
    let review = at(&p, &button, "review").await;
    terminal(&p, &review, AgentState::Blocked).await;

    let waiting = card(&p, &task).await;
    let DeliveryNow::PartNeedsYou { part } = &waiting.now else { panic!("{:?}", waiting.now) };
    let dialog = DeliveryNow::Dialog {
        step: "Review the change".into(),
        round: round("Review the change", 1, 3),
        handle: "dev-reviewer".into(),
    };
    let blocked = part_task(&p, "button").await;
    assert_eq!((part.number, part.total, part.task.id.as_str(), &part.now), (1, 2, blocked.id.as_str(), &dialog));
    assert_eq!(running(&waiting), Some((1, 2, "Add the button", &dialog)));
    assert_eq!(blocked.state, "needs_you", "as the board says");
    assert_eq!(needs_you(&p).await, [blocked.id], "the part, and not its delivery as well");

    terminal(&p, &review, AgentState::Working).await;
    let answered = card(&p, &task).await;
    assert_eq!(answered.now, working("Plan the parts", None));
    let reviewing = working("Review the change", round("Review the change", 1, 3));
    assert_eq!(running(&answered), Some((1, 2, "Add the button", &reviewing)));
    assert!(needs_you(&p).await.is_empty());
}

#[tokio::test]
async fn a_workflow_ticked_in_delivery_setup_makes_a_delivery_and_the_setup_check_does_not() {
    let p = project().await;
    let builder = p.h.engine.create_bot(codex_bot("Builder")).unwrap();
    let step = Step {
        instructions: "Build it.".into(),
        arrows: vec![Arrow { to: DONE.into(), outcome: None }],
        ..Step::bot("build", "Build", &builder.id)
    };
    let def =
        WorkflowDef { version: 1, start: Some("build".into()), start_pos: None, done_pos: None, steps: vec![step] };
    let flow =
        p.h.engine.create_workflow(NewWorkflow { name: "Ship".into(), when_to_use: String::new(), def }).unwrap();
    let tick = |separate_copies: bool| {
        let saved = p.h.engine.delivery_settings().unwrap().settings.unwrap();
        p.h.engine
            .save_delivery_settings(DeliverySettingsInput {
                repository: saved.repository,
                base_branch: saved.base_branch,
                separate_copies,
                workflows: vec![flow.id.clone()],
                test_command: saved.test_command,
                qa_guide: saved.qa_guide.clone(),
                test_environment: saved.test_environment,
                browser_qa: false,
                roles: saved.roles,
                publication: None,
                allow_no_review: false,
            })
            .unwrap();
    };
    tick(true);
    let check = p.h.engine.check_delivery_setup("Check delivery setup").unwrap().check.task_id.expect("a check task");
    settle().await;
    let store = Store::open(&p.h.paths.db_path()).unwrap();
    assert!(store.delivery_copy(&check).unwrap().is_some(), "the setup check works in a copy too");

    tick(false);
    let shipped = task(&p, "Ship", "Ship the notes page", false).await;
    let view = overview(&p).await;
    let deliveries: Vec<&str> = view.deliveries.iter().map(|d| d.task.id.as_str()).collect();
    assert_eq!(deliveries, [shipped.id.as_str()]);
    assert_eq!(view.deliveries[0].copy, CopyState::NoCopy, "its bots work in the repository itself");
    assert_eq!(view.deliveries[0].now, DeliveryNow::Working { step: "Build".into(), round: None });
}

/// The engine's Git becomes a script at `<bin>/git` that writes each command to `<bin>/calls` and fails.
fn watched_git(p: &Project) -> tempfile::TempDir {
    let bin = tempfile::tempdir().unwrap();
    script(&bin.path().join("git"), &format!("echo \"$PWD $*\" >> '{}'\nexit 1", bin.path().join("calls").display()));
    p.h.engine.set_command_path(bin.path().display().to_string());
    bin
}

#[tokio::test]
async fn a_finished_delivery_stays_done_once_its_copy_is_removed_and_the_overview_runs_no_git() {
    let p = project().await;
    let task = task_with_own_copy(&p, "Dev: Quick fix", "Fix the export button label").await;
    let run = run_of(&p, &task).await;
    let copy = copy_of(&p, &task);
    make_change(&p, &run, &copy, "src/export.js", "label = 'Export';\n").await;
    review_change(&p, &run, &copy, "passed").await;
    p.h.engine.tidy_copies().unwrap();
    let store = Store::open(&p.h.paths.db_path()).unwrap();
    assert_eq!(store.delivery_copy(&task.id).unwrap().unwrap().status, WorkspaceStatus::Removed);

    let git = watched_git(&p);
    std::fs::remove_dir_all(p.repo.path()).unwrap();
    let done = card(&p, &task).await;
    assert_eq!(done.now, DeliveryNow::Done { verified: None }, "Quick fix checks no approved requirements");
    assert_eq!((marks(&done), done.copy), (vec![Done, Done], CopyState::Removed));
    assert_eq!(std::fs::read_to_string(git.path().join("calls")).unwrap_or_default(), "", "no Git ran");
}

/// The new test's check of a defect, run with `command` and shown by `log`: failing as expected, or passing.
fn new_test(command: &str, shows_defect: bool, log: &Path) -> serde_json::Value {
    match shows_defect {
        true => json!({"name": "new test", "command": command, "exit_code": 1, "status": "failed_as_expected",
                       "reason": "Prices under a euro show 1.5 instead of 1.50.", "evidence": [log]}),
        false => json!({"name": "new test", "command": command, "exit_code": 0, "status": "passed", "evidence": [log]}),
    }
}

/// A passed version 2 receipt at `stage` with the one check `check`.
fn passed_with(stage: &str, check: serde_json::Value) -> Receipt {
    serde_json::from_value(json!({"version": 2, "stage": stage, "verdict": "passed", "specs": [], "checks": [check],
                                  "coverage": [], "limitations": []}))
    .unwrap()
}

/// A Fix a defect delivery says that its test failed first and passes after only once the review of the fix proved it,
/// from what Sonata recorded beside the receipt: the command as the bot ran it, its quote marks kept, so that the PM
/// can run it too (the card shows it as code), and the test's files the fix changed again. It reads no Git for it. In
/// the fifth live trial the card dropped the quote marks, and the command it showed split the test's name at its
/// spaces.
#[tokio::test]
async fn a_fixed_defect_says_its_test_failed_first_and_passes_after_from_the_recorded_proof() {
    let p = project().await;
    let task = task(&p, "Dev: Fix a defect", "Keep the zero in small cents", false).await;
    let run = run_of(&p, &task).await;
    let copy = copy_of(&p, &task);
    let command = "npm test -- --test-name-pattern='^keeps the zero$' -t \"small cents\"";

    let reproduce = at(&p, &run, "reproduce").await;
    commit(&copy, "test/price.test.js", "expect(cents(150)).toBe('1.50');\n");
    let tested = git_in(&copy, &["rev-parse", "HEAD"]);
    let log = evidence(&copy, "new-test.log", "1 failing");
    let shown = passed_with("implement_change", new_test(command, true, &log));
    hand_in(&p, &reproduce, result("The test fails.", &[&log], Some(shown), None)).await;
    let confirm = at(&p, &run, "confirm").await;
    assert_eq!(card(&p, &task).await.proof, None, "nothing passes after a fix yet");
    let rerun = evidence(&copy, "rerun.log", "1 failing");
    let confirmed = passed_with("review_change", new_test(command, true, &rerun));
    hand_in(&p, &confirm, result("It fails as reported.", &[&rerun], Some(confirmed), None)).await;

    let fix = at(&p, &run, "fix").await;
    commit(&copy, "src/price.js", "export const cents = (n) => (n / 100).toFixed(2);\n");
    commit(&copy, "test/price.test.js", "expect(cents(150)).toBe('1.5');\n");
    let fixed = git_in(&copy, &["rev-parse", "HEAD"]);
    hand_in(&p, &fix, result("Prices keep their cents.", &[], None, None)).await;
    let review = at(&p, &run, "review").await;
    assert_eq!(card(&p, &task).await.proof, None, "the review has not seen the test pass");
    let after = evidence(&copy, "after.log", "1 passing");
    let passed = passed_with("review_change", new_test(command, false, &after));
    hand_in(&p, &review, result("The fix is ready.", &[&after], Some(passed), None)).await;

    p.h.engine.tidy_copies().unwrap();
    let git = watched_git(&p);
    let done = card(&p, &task).await;
    assert_eq!(done.now, DeliveryNow::Done { verified: None });
    assert_eq!(
        done.proof,
        Some(ProofView {
            command: command.into(),
            failed_at: tested,
            passes_at: fixed,
            changed_test: vec!["test/price.test.js".into()],
        })
    );
    assert_eq!(std::fs::read_to_string(git.path().join("calls")).unwrap_or_default(), "", "no Git ran");
}

/// A workflow saved under `name`, as 1.0.17's Development pack saved its stage workflows: one step with its own bot.
fn old_workflow(h: &Harness, bot: &Bot, name: &str) -> Workflow {
    let step = Step {
        instructions: "Do the stage's work".into(),
        arrows: vec![Arrow { to: DONE.into(), outcome: None }],
        ..Step::bot("work", "Work", &bot.id)
    };
    let def =
        WorkflowDef { version: 1, start: Some("work".into()), start_pos: None, done_pos: None, steps: vec![step] };
    h.engine.create_workflow(NewWorkflow { name: name.into(), when_to_use: String::new(), def }).unwrap()
}

fn board_task(h: &Harness, parent: Option<&WorkItem>, title: &str, executor: Executor) -> WorkItem {
    let input = NewWorkItem {
        parent_id: parent.map(|w| w.id.clone()),
        title: title.into(),
        instructions: format!("{title}."),
        executor,
        manual_start: true,
        depends_on: vec![],
        files: vec![],
        review_depth: Default::default(),
    };
    h.engine.create_work_item(input).unwrap()
}

#[tokio::test]
async fn earlier_deliveries_list_old_dev_tasks_and_connected_work_from_a_1_0_17_project() {
    let h = harness_after(|_| {});
    let (coordinator, _) = bot_with_delivered(&h, "Deliver the notes feature").await;
    let chat = h.engine.list_work_items().await.unwrap().remove(0);
    for name in ["Dev: Deliver batch", "Dev: Define spec"] {
        old_workflow(&h, &coordinator, name);
    }
    let own = old_workflow(&h, &coordinator, "Weekly report");
    let workflow = |name: &str| Executor::Workflow { name: name.into() };
    let connected = board_task(&h, Some(&chat), "Write the notes spec", workflow("Dev: Define spec"));
    let batch = board_task(&h, None, "Search notes", workflow("Dev: Deliver batch"));
    let stage = board_task(&h, Some(&batch), "Define the search spec", workflow("Dev: Define spec"));
    board_task(&h, None, "Report", workflow(&own.name));
    // The row 1.0.17 wrote when the user connected the chat's work to a delivery; Sonata no longer writes any.
    let link = json!({
        "root_task_id": chat.id, "title": "Notes feature", "task_ids": [chat.id], "state_path": "/gone/state.json"
    });
    let db = rusqlite::Connection::open(h.paths.db_path()).unwrap();
    db.execute(
        "INSERT INTO project_deliveries SELECT id, project_id, ?2 FROM work_items WHERE id=?1",
        [chat.id.clone(), link.to_string()],
    )
    .unwrap();
    drop(db);

    let reopened = relaunch(&h);
    let view = reopened.engine.project_overview().await.unwrap();
    assert!(view.deliveries.is_empty(), "Sonata no longer tracks them: {:?}", view.deliveries);
    let earlier: Vec<(&str, &str, Vec<(&str, &str)>)> = view
        .earlier
        .iter()
        .map(|e| {
            let tasks = e.tasks.iter().map(|w| (w.title.as_str(), w.state.as_str())).collect();
            (e.title.as_str(), e.root_task_id.as_str(), tasks)
        })
        .collect();
    assert_eq!(
        earlier,
        [
            ("Search notes", batch.id.as_str(), vec![("Search notes", "pending"), (stage.title.as_str(), "pending")]),
            (
                "Notes feature",
                chat.id.as_str(),
                vec![(chat.title.as_str(), chat.state.as_str()), (connected.title.as_str(), "pending")]
            ),
        ],
        "newest first, each with its tasks"
    );
}

/// What the engine answers an earlier pack's coordinator that asks it to track its batch (design §4.4).
const TRACKING_RETIRED: &str = "Sonata no longer tracks coordinator state. Dev: Deliver batch is retired; \
                                ask the user to start the work as Dev: Quick fix, Dev: Fix a defect, Dev: Feature or \
                                Dev: Large feature.";

#[tokio::test]
async fn an_old_coordinator_asking_to_track_its_batch_is_refused_and_nothing_is_recorded() {
    let h = harness_after(|_| {});
    let (coordinator, _) = bot_with_delivered(&h, "Deliver the notes feature").await;
    let state = h.paths.data_dir.join("batch.json");
    let batch = json!({
        "version": 1, "config": {"title": "Notes delivery", "branch": "feature/notes"},
        "worktree": h.paths.data_dir, "head_sha": "a".repeat(40), "orchestration_id": null
    });
    std::fs::write(&state, serde_json::to_vec(&batch).unwrap()).unwrap();
    let coordinator_pane = pane(&h, &h.engine.sessions_of(&coordinator.id).unwrap().remove(0));

    let track = BridgeCommand::OrchestrationTrack { state_path: state.display().to_string() };
    let answer = h.engine.handle_bridge(request(&coordinator_pane, track)).await;
    assert!(!answer.ok, "{answer:?}");
    let error = answer.error.expect("a refusal");
    assert_eq!((error.code, error.message.as_str()), (ErrorCode::BadRequest, TRACKING_RETIRED));
    let db = rusqlite::Connection::open(h.paths.db_path()).unwrap();
    let rows: i64 = db.query_row("SELECT COUNT(*) FROM project_deliveries", [], |r| r.get(0)).unwrap();
    assert_eq!(rows, 0, "no delivery recorded");
    assert!(h.engine.project_overview().await.unwrap().earlier.is_empty());
}

// One branch per project: the Overview says which delivery a waiting one waits for and why, asks for Keep or Discard,
// and shows the project's branch (project-branch.md §6).

/// Whom the delivery of `card` waits for on the project's branch, why, and how many deliveries wait before it.
fn waits_for(card: &DeliveryGlance) -> (Option<&str>, TurnWaitsFor, u32) {
    let DeliveryNow::WaitsTurn { holder, waits_for, ahead } = &card.now else { panic!("{:?}", card.now) };
    (holder.as_ref().map(|holder| holder.title.as_str()), *waits_for, *ahead)
}

const FIRST: &str = "Fix the export button label";
const SECOND: &str = "Fix the import button label";
const THIRD: &str = "Fix the print button label";

/// Three Quick fixes started one after the other: the first takes the turn on the project's branch, and the others
/// wait for it, in the order they were started. Gives them, and the first's run and copy of the code.
async fn three_in_line(p: &Project) -> ([WorkItem; 3], String, PathBuf) {
    let first = task(p, "Dev: Quick fix", FIRST, false).await;
    let second = task(p, "Dev: Quick fix", SECOND, false).await;
    let third = task(p, "Dev: Quick fix", THIRD, false).await;
    let run = run_of(p, &first).await;
    let copy = copy_of(p, &first);
    ([first, second, third], run, copy)
}

#[tokio::test]
async fn overview_waits_turn_names_the_holder_and_why() {
    let p = project().await;
    let ([first, second, third], run, copy) = three_in_line(&p).await;
    let waiting = card(&p, &second).await;
    assert_eq!(waits_for(&waiting), (Some(FIRST), TurnWaitsFor::Working, 0));
    assert_eq!(
        waiting.turn,
        Some(TurnGlance { state: TurnState::Waiting, hold: None, leftovers: None, discarding: false })
    );
    assert_eq!((&waiting.copy, marks(&waiting)), (&CopyState::NoCopy, vec![Ahead, Ahead]));
    assert_eq!(waits_for(&card(&p, &third).await), (Some(FIRST), TurnWaitsFor::Working, 1), "the second asked first");
    let view = overview(&p).await;
    let titles = |items: &[WorkItem]| items.iter().map(|w| w.title.clone()).collect::<Vec<_>>();
    assert_eq!(titles(&view.waiting), [SECOND, THIRD], "both wait to start");
    assert!(view.waiting.iter().all(|w| w.waiting_turn), "the board says why");
    assert!(view.needs_you.is_empty());
    let unfinished = view.deliveries.iter().filter(|d| !matches!(d.now, DeliveryNow::Done { .. })).count();
    assert_eq!(unfinished, 3, "a delivery that waits for its turn is under way");

    // The first's bot asks the PM: the line waits for the PM's answer.
    let change = at(&p, &run, "change").await;
    ask_pm(&p, &change, "Which label?").await;
    assert_eq!(waits_for(&card(&p, &second).await), (Some(FIRST), TurnWaitsFor::NeedsYou, 0));
    answer_pm(&p, &change, "Export CSV.").await;
    assert_eq!(waits_for(&card(&p, &second).await), (Some(FIRST), TurnWaitsFor::Working, 0));

    // With no delivery on it, the line waits while Sonata can't use the project's branch.
    let db = rusqlite::Connection::open(p.h.paths.db_path()).unwrap();
    db.execute(
        "UPDATE project_branches SET error = 'its folder is gone', retry_at = '2999-01-01T00:00:00.000Z' \
         WHERE status = 'ready'",
        [],
    )
    .unwrap();
    p.h.engine.cancel_work_item(&first.id).await.unwrap();
    settle().await;
    assert_eq!(turn_of(&p.h, &first.id).map(|turn| turn.state), Some(TurnState::Done), "it changed nothing");
    assert_eq!(waits_for(&card(&p, &second).await), (None, TurnWaitsFor::Branch, 0));
    assert_eq!(waits_for(&card(&p, &third).await), (None, TurnWaitsFor::Branch, 1));
    let branch = overview(&p).await.branch.expect("the project's branch");
    assert_eq!((branch.problem.as_deref(), branch.busy), (Some("its folder is gone"), false));

    // Once it can be used again, the second takes the turn and the third waits for it.
    db.execute("UPDATE project_branches SET error = NULL, retry_at = NULL WHERE status = 'ready'", []).unwrap();
    p.h.engine.set_paused(false).await.unwrap();
    settle().await;
    let started = card(&p, &second).await;
    assert!(matches!(started.now, DeliveryNow::Working { .. }), "{:?}", started.now);
    assert_eq!(waits_for(&card(&p, &third).await), (Some(SECOND), TurnWaitsFor::Working, 0));
    assert_eq!(copy, PathBuf::from(&branch.path), "the first worked on the project's branch");
}

#[tokio::test]
async fn a_held_delivery_is_in_needs_you() {
    let p = project().await;
    let ([first, second, third], run, copy) = three_in_line(&p).await;
    at(&p, &run, "change").await;
    commit(&copy, "src/export.js", "label = 'Export';\n");
    p.h.engine.cancel_work_item(&first.id).await.unwrap();
    settle().await;

    let view = overview(&p).await;
    let needs: Vec<&str> = view.needs_you.iter().map(|w| w.title.as_str()).collect();
    assert_eq!(needs, [FIRST], "its changes wait for the PM, and hold up the others");
    assert!(view.needs_you[0].turn_held);
    assert!(item(&p, &first.id).await.turn_held, "the board says so too");
    let held = card(&p, &first).await;
    assert_eq!(held.now, DeliveryNow::Stopped { outcome: "cancelled".into() });
    assert_eq!(
        held.turn,
        Some(TurnGlance {
            state: TurnState::Held,
            hold: Some(TurnHold::Unfinished),
            leftovers: None,
            discarding: false
        }),
        "it left nothing uncommitted"
    );
    assert_eq!(held.copy, CopyState::Removed, "nothing to say of the branch beyond Keep or Discard");
    assert_eq!(waits_for(&card(&p, &second).await), (Some(FIRST), TurnWaitsFor::KeepOrDiscard, 0));
    assert_eq!(waits_for(&card(&p, &third).await), (Some(FIRST), TurnWaitsFor::KeepOrDiscard, 1));
    let branch = view.branch.expect("the project's branch");
    assert_eq!((branch.deliveries, branch.busy), (0, true), "Start a new branch waits for Keep or Discard");
    assert_eq!(branch.working, None, "the held delivery doesn't work on it");

    p.h.engine.keep_delivery_changes(&first.id).unwrap();
    settle().await;
    let view = overview(&p).await;
    assert!(view.needs_you.is_empty(), "{:?}", view.needs_you);
    assert!(!item(&p, &first.id).await.turn_held);
    assert_eq!(
        card(&p, &first).await.turn,
        Some(TurnGlance {
            state: TurnState::Kept,
            hold: Some(TurnHold::Unfinished),
            leftovers: None,
            discarding: false
        })
    );
    assert!(matches!(card(&p, &second).await.now, DeliveryNow::Working { .. }), "the second starts at once");
    assert_eq!(waits_for(&card(&p, &third).await), (Some(SECOND), TurnWaitsFor::Working, 0));
    let branch = view.branch.expect("the project's branch");
    assert_eq!((branch.deliveries, branch.busy), (1, true), "the kept changes are on the branch");
    assert_eq!(branch.working.as_deref(), Some(SECOND), "the second works on it");
}

#[tokio::test]
async fn a_held_delivery_whose_discard_did_not_finish_says_so_until_discard_finishes_it() {
    let p = project().await;
    let ([first, second, _], run, copy) = three_in_line(&p).await;
    at(&p, &run, "change").await;
    commit(&copy, "src/export.js", "label = 'Export';\n");
    p.h.engine.cancel_work_item(&first.id).await.unwrap();
    settle().await;
    // Git won't put the branch's files back: the Discard moves the branch back and stops.
    let bin = tempfile::tempdir().unwrap();
    let real = p.repo.git(&["--exec-path"]);
    let refuse = "for arg in \"$@\"; do [ \"$arg\" = reset ] && exit 1; done";
    script(&bin.path().join("git"), &format!("{refuse}\nexec '{real}/git' \"$@\""));
    p.h.engine.set_command_path(bin.path().display().to_string());
    p.h.engine.discard_delivery_changes(&first.id).await.unwrap_err();
    p.h.engine.set_command_path(std::env::var("PATH").unwrap());
    settle().await;

    let view = overview(&p).await;
    let needs: Vec<&str> = view.needs_you.iter().map(|w| w.title.as_str()).collect();
    assert_eq!(needs, [FIRST], "its changes still wait for the PM");
    assert_eq!(
        card(&p, &first).await.turn,
        Some(TurnGlance {
            state: TurnState::Held,
            hold: Some(TurnHold::Unfinished),
            leftovers: None,
            discarding: true
        }),
        "the card asks for Discard alone"
    );
    assert_eq!(waits_for(&card(&p, &second).await), (Some(FIRST), TurnWaitsFor::KeepOrDiscard, 0));

    p.h.engine.discard_delivery_changes(&first.id).await.unwrap();
    settle().await;
    assert_eq!(
        card(&p, &first).await.turn,
        Some(TurnGlance {
            state: TurnState::Discarded,
            hold: Some(TurnHold::Unfinished),
            leftovers: None,
            discarding: false
        })
    );
    assert!(matches!(card(&p, &second).await.now, DeliveryNow::Working { .. }), "the second starts");
}

#[tokio::test]
async fn a_turn_end_that_fails_says_so_and_the_next_delivery_waits_for_sonata_to_tidy_up() {
    let p = project().await;
    let _module = with_submodule(&p);
    let ([first, second, _], run, copy) = three_in_line(&p).await;
    at(&p, &run, "change").await;
    git_in(&copy, &["-c", "protocol.file.allow=always", "submodule", "update", "-q", "--init"]);
    std::fs::write(copy.join("module/README.md"), "# Module\n\nEdited.\n").unwrap();
    p.h.engine.cancel_work_item(&first.id).await.unwrap();
    settle().await;

    let stuck = card(&p, &first).await;
    let CopyState::HandOnFailed { error, path } = &stuck.copy else { panic!("{:?}", stuck.copy) };
    assert!(error.ends_with("holds work that Sonata can't save: module"), "{error}");
    assert_eq!(PathBuf::from(path), copy, "the branch's folder, for whoever set up the project");
    assert_eq!(waits_for(&card(&p, &second).await), (Some(FIRST), TurnWaitsFor::Tidying, 0));

    git_in(&copy.join("module"), &["checkout", "-q", "--", "README.md"]);
    p.h.engine.set_clock(std::sync::Arc::new(|| chrono::Utc::now() + chrono::Duration::hours(1)));
    p.h.engine.tidy_copies().unwrap();
    assert_eq!(card(&p, &first).await.copy, CopyState::Removed, "the next try hands the branch on");
    p.h.engine.set_paused(false).await.unwrap();
    settle().await;
    assert!(matches!(card(&p, &second).await.now, DeliveryNow::Working { .. }));
}

#[tokio::test]
async fn the_overview_shows_the_projects_branch_and_earlier_ones_with_a_pull_request() {
    let p = project().await;
    assert_eq!((overview(&p).await.branch, overview(&p).await.earlier_branches), (None, vec![]), "none yet");
    let task = task(&p, "Dev: Quick fix", FIRST, false).await;
    let run = run_of(&p, &task).await;
    let copy = copy_of(&p, &task);
    let working = overview(&p).await.branch.expect("the project's branch");
    assert_eq!((working.deliveries, working.busy, working.publishable), (0, true, false));
    assert_eq!(working.working.as_deref(), Some(FIRST));
    make_change(&p, &run, &copy, "src/export.js", "label = 'Export';\n").await;
    review_change(&p, &run, &copy, "passed").await;

    let made = project_branches(&p.h).remove(0);
    let branch = overview(&p).await.branch.expect("the project's branch");
    assert_eq!(
        (branch.id.as_str(), branch.branch.as_str(), branch.base_branch.as_str(), branch.path.as_str()),
        (made.id.as_str(), made.branch.as_str(), "main", made.path.as_str())
    );
    assert_eq!((branch.status, branch.problem, branch.deliveries, branch.busy), (BranchStatus::Ready, None, 1, false));
    assert_eq!((branch.publishable, branch.publication), (false, None), "Delivery setup allows no pull request");

    let url = "https://github.com/acme/shop/pull/7";
    let publication = BranchPublication {
        branch_id: made.id.clone(),
        project_id: made.project_id.clone(),
        forge: Forge::Github,
        repository: "github.com/acme/shop".into(),
        remote: "origin".into(),
        remote_url: "git@github.com:acme/shop.git".into(),
        branch: made.branch.clone(),
        target: "main".into(),
        number: Some("7".into()),
        opened: true,
        head_sha: None,
        head_turn: Some(task.id.clone()),
        title: None,
        body_sha256: None,
        state: PublicationState::Merged,
        url: Some(url.into()),
        error: None,
        behind: false,
        created_at: "2026-12-08T10:00:00.000Z".into(),
        updated_at: "2026-12-08T10:00:00.000Z".into(),
        unpublished: 0,
        confirm_create: false,
        unchanged: false,
    };
    Store::open(&p.h.paths.db_path()).unwrap().save_branch_publication(&publication).unwrap();
    let shown = overview(&p).await.branch.and_then(|branch| branch.publication).expect("its pull request");
    assert_eq!((shown.state, shown.url.as_deref()), (PublicationState::Merged, Some(url)));

    p.h.engine.start_new_branch(&made.id).unwrap();
    settle().await;
    let view = overview(&p).await;
    assert_eq!(view.branch, None, "the next delivery starts a new one");
    let earlier: Vec<(&str, u32, Option<&str>)> = view
        .earlier_branches
        .iter()
        .map(|e| (e.id.as_str(), e.deliveries, e.publication.as_ref().and_then(|p| p.url.as_deref())))
        .collect();
    assert_eq!(earlier, [(made.id.as_str(), 1, Some(url))]);
    assert!(view.earlier_branches[0].retired_at.is_some());
}

#[tokio::test]
async fn an_earlier_branch_with_finished_deliveries_and_no_pull_request_stays_listed() {
    let p = project().await;
    let first = task(&p, "Dev: Quick fix", FIRST, false).await;
    let run = run_of(&p, &first).await;
    let copy = copy_of(&p, &first);
    make_change(&p, &run, &copy, "src/export.js", "label = 'Export';\n").await;
    review_change(&p, &run, &copy, "passed").await;
    let old = project_branches(&p.h).remove(0);
    assert_eq!(overview(&p).await.branch.map(|b| b.deliveries), Some(1));

    p.h.engine.start_new_branch(&old.id).unwrap();
    settle().await;
    let view = overview(&p).await;
    assert_eq!(view.branch, None, "the next delivery starts a new one");
    let [left] = &view.earlier_branches[..] else { panic!("{:?}", view.earlier_branches) };
    assert_eq!(
        (left.id.as_str(), left.branch.as_str(), left.deliveries, &left.publication),
        (old.id.as_str(), old.branch.as_str(), 1, &None),
        "its finished delivery stays in sight, though it has no pull request"
    );
    assert!(left.retired_at.is_some());

    // A branch that holds no finished delivery and has no pull request holds nothing to look for: it isn't listed.
    let second = task(&p, "Dev: Quick fix", SECOND, false).await;
    run_of(&p, &second).await;
    let empty = overview(&p).await.branch.expect("a new branch for the second");
    assert_ne!(empty.id, old.id);
    p.h.engine.cancel_work_item(&second.id).await.unwrap();
    settle().await;
    assert_eq!(turn_of(&p.h, &second.id).map(|turn| (turn.state, turn.commits)), Some((TurnState::Done, Some(0))));
    p.h.engine.start_new_branch(&empty.id).unwrap();
    settle().await;
    let listed: Vec<(String, u32)> =
        overview(&p).await.earlier_branches.into_iter().map(|e| (e.id, e.deliveries)).collect();
    assert_eq!(listed, [(old.id.clone(), 1)], "the empty branch is left out");
}

#[tokio::test]
async fn a_held_delivery_names_the_work_sonata_saved_aside() {
    let p = project().await;
    let first = task(&p, "Dev: Quick fix", FIRST, false).await;
    let run = run_of(&p, &first).await;
    let copy = copy_of(&p, &first);
    at(&p, &run, "change").await;
    commit(&copy, "test/export.test.js", "test('label', () => {});\n");
    std::fs::write(copy.join("src-export.js"), "label = 'Export';\n").unwrap();
    p.h.engine.cancel_work_item(&first.id).await.unwrap();
    settle().await;

    let saved = format!("refs/sonata/leftovers/{}", first.id);
    let held = card(&p, &first).await;
    assert_eq!(
        held.turn,
        Some(TurnGlance {
            state: TurnState::Held,
            hold: Some(TurnHold::Unfinished),
            leftovers: Some(saved.clone()),
            discarding: false
        }),
        "the card tells the PM that Keep keeps only what was committed"
    );
    assert_eq!(turn_of(&p.h, &first.id).and_then(|turn| turn.leftovers), Some(saved.clone()));
    let branch = overview(&p).await.branch.expect("the project's branch");
    assert_eq!((branch.deliveries, branch.working, branch.busy), (0, None, true));

    // Information only: Keep keeps the commit and leaves the saved work where it is.
    p.h.engine.keep_delivery_changes(&first.id).unwrap();
    settle().await;
    let kept = card(&p, &first).await;
    assert_eq!(kept.turn.map(|turn| (turn.state, turn.leftovers)), Some((TurnState::Kept, Some(saved.clone()))));
    assert!(!copy.join("src-export.js").exists(), "the uncommitted work isn't on the branch");
    git_in(p.repo.path(), &["rev-parse", "--verify", "--quiet", &saved]);
    assert_eq!(overview(&p).await.branch.map(|b| b.deliveries), Some(1), "the kept commit counts");
}

#[tokio::test]
async fn roadmap_and_pending_work_are_atomic_and_moving_never_dispatches() {
    use sonata_core::store::roadmap::Change;
    let p = project().await;
    let e = &p.h.engine;
    let input = NewWorkItem {
        parent_id: None,
        title: "Export".into(),
        instructions: "Export".into(),
        executor: Executor::Workflow { name: "Dev: Feature".into() },
        manual_start: true,
        files: vec![],
        depends_on: vec![],
        review_depth: Default::default(),
    };
    assert!(e.create_delivery(input.clone(), Some("missing")).is_err());
    assert!(e.list_work_items().await.unwrap().is_empty());
    let feature = e
        .change_roadmap(Change::Feature {
            id: None,
            title: "Export".into(),
            description: String::new(),
            priority: 1,
            position: "later".into(),
            starts: None,
            target: None,
            milestone: None,
            dependencies: vec![],
        })
        .unwrap();
    let pending = e.create_work_item(input.clone()).unwrap();
    let task = e.create_delivery(input, Some(&feature)).unwrap();
    let map = e.roadmap().unwrap();
    assert!(map.deliveries.iter().any(|d| d.id == pending.id && d.feature.is_none()));
    e.change_roadmap(Change::Move { id: feature.clone(), position: "now".into(), before: None }).unwrap();
    e.change_roadmap(Change::Complete { id: feature.clone(), value: true }).unwrap();
    e.change_roadmap(Change::Complete { id: feature.clone(), value: false }).unwrap();
    e.change_roadmap(Change::Archive { id: feature.clone(), value: true }).unwrap();
    let next = relaunch(&p.h);
    let roadmap = next.engine.roadmap().unwrap();
    assert_eq!(roadmap.features[0].position, "now");
    assert!(roadmap.features[0].archived_at.is_some());
    assert!(roadmap.features[0].completed_at.is_none());
    assert_eq!(roadmap.deliveries.iter().find(|d| d.id == task.id).unwrap().feature.as_ref(), Some(&feature));
    assert_eq!(item(&p, &task.id).await.state, "pending");
    assert!(e.workflow_history(&Default::default()).unwrap().is_empty());
}
