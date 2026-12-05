mod support;

use bridge_proto::receipt::{Receipt, Verdict};
use bridge_proto::{BridgeCommand, BridgeRequest, BridgeResponse, ErrorCode};
use serde_json::json;
use sonata_core::model::*;
use sonata_core::orchestration::{Executor, Orchestration, Plan, Review, TaskSpec, TaskState, Update};
use sonata_core::refusal::Refusal;
use sonata_core::store::Store;
use sonata_core::workflow::prompts::finish_line;
use sonata_core::CoreError;
use support::*;

fn to(step: &str, outcome: Option<&str>) -> Arrow {
    Arrow { to: step.into(), outcome: outcome.map(Into::into) }
}

fn bot_step(id: &str, name: &str, bot: &Bot, arrows: Vec<Arrow>) -> Step {
    Step { instructions: format!("Do {name}."), arrows, ..Step::bot(id, name, &bot.id) }
}

fn verdict_step(id: &str, name: &str, bot: &Bot, arrows: Vec<Arrow>, evidence: Evidence) -> Step {
    Step { verdict: Some(VerdictRule { evidence }), ..bot_step(id, name, bot, arrows) }
}

fn save(h: &Harness, name: &str, steps: Vec<Step>) -> Workflow {
    let start = steps[0].id.clone();
    h.engine
        .create_workflow(NewWorkflow {
            name: name.into(),
            when_to_use: String::new(),
            def: WorkflowDef { version: 2, start: Some(start), steps, start_pos: None, done_pos: None },
        })
        .unwrap()
}

struct Team {
    writer: Bot,
    reviewer: Bot,
}

fn team(h: &Harness) -> Team {
    let writer = h.engine.create_bot(claude_bot("Writer")).unwrap();
    let reviewer = h.engine.create_bot(claude_bot("Reviewer")).unwrap();
    Team { writer, reviewer }
}

/// Write → Review (a verdict: passed → Ship, changes_needed → Write; blocked or failed stop) → Ship → Done.
fn reviewed(h: &Harness, t: &Team) -> Workflow {
    save(
        h,
        "Reviewed",
        vec![
            bot_step("write", "Write", &t.writer, vec![to("review", None)]),
            verdict_step(
                "review",
                "Review",
                &t.reviewer,
                vec![to("ship", Some("passed")), to("write", Some("changes_needed"))],
                Evidence::None,
            ),
            bot_step("ship", "Ship", &t.writer, vec![to(DONE, None)]),
        ],
    )
}

fn only_session(h: &Harness, bot: &Bot) -> Session {
    let sessions = h.engine.sessions_of(&bot.id).unwrap();
    let [session] = &sessions[..] else { panic!("@{} has {} sessions", bot.handle, sessions.len()) };
    session.clone()
}

fn run_of(h: &Harness, session: &Session) -> (WorkflowRun, Vec<Visit>) {
    let first = h.engine.session_messages(&session.id).unwrap().remove(0);
    let mark = first.workflow_mark.expect("a run session starts with a marked visit");
    let view = h.engine.get_workflow_run(&mark.run_id).unwrap();
    (view.run, view.visits)
}

fn prompt_of(h: &Harness, session: &Session) -> String {
    let pane = pane(h, session);
    h.rt.state().prompts.iter().rev().find(|(p, _)| *p == pane).map(|(_, text)| text.clone()).expect("a prompt")
}

fn result_of(pane: &str, body: &str, outcome: Option<&str>, verdict: Option<Verdict>) -> BridgeRequest {
    request(
        pane,
        BridgeCommand::Result {
            receipt: None,
            body: body.into(),
            files: vec![],
            outcome: outcome.map(Into::into),
            verdict,
        },
    )
}

async fn hand_in(h: &Harness, session: &Session, body: &str, verdict: Option<Verdict>) -> BridgeResponse {
    let pane = pane(h, session);
    let response = h.engine.handle_bridge(result_of(&pane, body, None, verdict)).await;
    finish_turn(h, &pane).await;
    response
}

/// The run waits for Review's first result.
async fn at_review(h: &Harness, t: &Team, wf: &Workflow) -> (Session, Session) {
    let root = h.engine.start_workflow(&wf.id, "Write the release notes.", &[]).unwrap();
    settle().await;
    assert!(hand_in(h, &root, "The notes.", None).await.ok);
    (root, only_session(h, &t.reviewer))
}

fn refused(response: BridgeResponse) -> (ErrorCode, String) {
    let e = response.error.expect("a refusal");
    (e.code, e.message)
}

fn refusal(e: CoreError) -> Refusal {
    match e {
        CoreError::Refused(r) => r,
        other => panic!("expected a refusal, got {other}"),
    }
}

/// Files for a receipt: a check log the receipt cites as its evidence.
fn evidence(h: &Harness, name: &str) -> String {
    let log = h.paths.data_dir.join(format!("{name}.log"));
    std::fs::write(&log, "All tests passed").unwrap();
    log.to_string_lossy().into_owned()
}

fn receipt(verdict: &str, log: &str) -> Receipt {
    serde_json::from_value(json!({
        "version": 1, "stage": "implement_change", "verdict": verdict,
        "candidate": { "repository": "/repo", "worktree": "/repo/worktree", "branch": "feature",
            "base_sha": "a".repeat(40), "head_sha": "b".repeat(40), "dirty": false },
        "specs": [],
        "checks": [{"name": "Tests", "command": "cargo test", "exit_code": 0, "status": "passed", "evidence": [log]}],
        "coverage": []
    }))
    .unwrap()
}

fn with_receipt(pane: &str, body: &str, log: &str, report: Receipt, verdict: Option<Verdict>) -> BridgeRequest {
    request(
        pane,
        BridgeCommand::Result {
            receipt: Some(report),
            body: body.into(),
            files: vec![log.into()],
            outcome: None,
            verdict,
        },
    )
}

fn unmoved(h: &Harness, session: &Session, visits: usize, body: &str) {
    let (run, now) = run_of(h, session);
    assert_eq!((run.status, run.pause, now.len()), (RunStatus::Running, None, visits));
    let open = now.last().unwrap();
    assert_eq!((open.ended_at.as_deref(), open.result_message.as_deref(), open.verdict), (None, None, None));
    assert!(h.engine.session_messages(&session.id).unwrap().iter().all(|m| m.body != body), "{body} was recorded");
}

#[tokio::test]
async fn each_refusal_leaves_the_run_where_it_was() {
    let h = harness_after(|_| {});
    let t = team(&h);
    let wf = reviewed(&h, &t);
    let (root, review) = at_review(&h, &t, &wf).await;
    let review_pane = pane(&h, &review);

    let outcome = h.engine.handle_bridge(result_of(&review_pane, "LGTM", Some("passed"), None)).await;
    assert_eq!(
        refused(outcome),
        (
            ErrorCode::BadRequest,
            "Step \"Review\" reports a verdict, not an outcome. Use --verdict passed, changes_needed, blocked or \
             failed."
                .into()
        )
    );
    let none = h.engine.handle_bridge(result_of(&review_pane, "LGTM", None, None)).await;
    assert_eq!(
        refused(none),
        (
            ErrorCode::BadRequest,
            "Step \"Review\" needs a verdict. Add --verdict with one of: passed, changes_needed, blocked, failed."
                .into()
        )
    );
    unmoved(&h, &review, 2, "LGTM");
    assert!(h.engine.sessions_of(&t.writer.id).unwrap().len() == 1, "no step opened");

    let accepted = h.engine.handle_bridge(result_of(&review_pane, "LGTM", None, Some(Verdict::Passed))).await;
    assert!(accepted.ok, "the bot fixes the refusal in its turn: {accepted:?}");
    finish_turn(&h, &review_pane).await;

    let ship_pane = pane(&h, &root);
    let flagged = h.engine.handle_bridge(result_of(&ship_pane, "Shipped", None, Some(Verdict::Passed))).await;
    assert_eq!(
        refused(flagged),
        (ErrorCode::BadRequest, format!("Step \"Ship\" does not report a verdict. {}", finish_line(&[])),)
    );
    unmoved(&h, &root, 3, "Shipped");
}

/// Implement (a verdict with evidence: passed → Check; blocked or failed stop) → Check → Done.
fn evidenced(h: &Harness, t: &Team) -> Workflow {
    save(
        h,
        "Evidenced",
        vec![
            verdict_step("implement", "Implement", &t.writer, vec![to("check", Some("passed"))], Evidence::Receipt),
            bot_step("check", "Check", &t.reviewer, vec![to(DONE, None)]),
        ],
    )
}

#[tokio::test]
async fn an_evidence_step_refuses_a_verdict_without_its_receipt_or_against_it() {
    let h = harness_after(|_| {});
    let t = team(&h);
    let wf = evidenced(&h, &t);
    let root = h.engine.start_workflow(&wf.id, "Implement the export.", &[]).unwrap();
    settle().await;
    let root_pane = pane(&h, &root);

    let bare = h.engine.handle_bridge(result_of(&root_pane, "Built", None, Some(Verdict::Passed))).await;
    assert_eq!(
        refused(bare),
        (
            ErrorCode::BadRequest,
            "Step \"Implement\" moves on only with an evidence receipt. Attach it with --receipt <file> and its --file \
             attachments; its verdict is the step's verdict."
                .into()
        )
    );
    let log = evidence(&h, "tests");
    let against = h
        .engine
        .handle_bridge(with_receipt(&root_pane, "Built", &log, receipt("passed", &log), Some(Verdict::ChangesNeeded)))
        .await;
    assert_eq!(
        refused(against),
        (
            ErrorCode::BadRequest,
            "--verdict changes_needed differs from the receipt's verdict passed. Send one verdict.".into()
        )
    );
    unmoved(&h, &root, 1, "Built");
    assert!(h.engine.sessions_of(&t.reviewer.id).unwrap().is_empty(), "no step opened");
}

#[tokio::test]
async fn an_evidence_step_moves_on_with_a_valid_receipt() {
    let h = harness_after(|_| {});
    let t = team(&h);
    let wf = evidenced(&h, &t);
    let root = h.engine.start_workflow(&wf.id, "Implement the export.", &[]).unwrap();
    settle().await;
    let root_pane = pane(&h, &root);
    let log = evidence(&h, "tests");
    let response = h.engine.handle_bridge(with_receipt(&root_pane, "Built", &log, receipt("passed", &log), None)).await;
    assert!(response.ok, "{response:?}");
    assert_eq!(
        response.output.as_deref(),
        Some(
            "Result recorded for step \"Implement\" (verdict \"passed\"). The workflow moves on to step \"Check\" \
             (@reviewer). End your turn."
        )
    );
    let (_, visits) = run_of(&h, &root);
    assert_eq!((visits[0].verdict, visits[0].outcome.as_deref()), (Some(Verdict::Passed), Some("passed")));
    let same = h.engine.handle_bridge(with_receipt(&root_pane, "Again", &log, receipt("passed", &log), None)).await;
    assert!(!same.ok, "the visit is closed");
}

#[tokio::test]
async fn a_verdict_follows_its_arrow_and_is_stored_on_the_visit() {
    let h = harness_after(|_| {});
    let t = team(&h);
    let wf = reviewed(&h, &t);
    let (root, review) = at_review(&h, &t, &wf).await;

    let response = hand_in(&h, &review, "Fix the dates.", Some(Verdict::ChangesNeeded)).await;
    assert_eq!(
        response.output.as_deref(),
        Some(
            "Result recorded for step \"Review\" (verdict \"changes_needed\"). The workflow moves on to step \"Write\" \
             (@writer). End your turn."
        )
    );
    let (run, visits) = run_of(&h, &root);
    assert_eq!(run.status, RunStatus::Running);
    let steps: Vec<(&str, u32)> = visits.iter().map(|v| (v.step_id.as_str(), v.n)).collect();
    assert_eq!(steps, vec![("write", 1), ("review", 1), ("write", 2)]);
    assert_eq!(
        (visits[1].verdict, visits[1].outcome.as_deref()),
        (Some(Verdict::ChangesNeeded), Some("changes_needed"))
    );
    assert_eq!((visits[0].verdict, visits[0].outcome.as_deref()), (None, None));
    let result =
        h.engine.session_messages(&review.id).unwrap().into_iter().find(|m| m.body == "Fix the dates.").unwrap();
    let mark = result.workflow_mark.unwrap();
    assert_eq!((mark.outcome.as_deref(), mark.verdict), (Some("changes_needed"), Some(Verdict::ChangesNeeded)));
    assert!(
        prompt_of(&h, &root)
            .contains("--- Step \"Review\" (@reviewer), visit 1, outcome \"changes_needed\":\nFix the dates."),
        "{}",
        prompt_of(&h, &root)
    );

    assert!(hand_in(&h, &root, "Dates fixed.", None).await.ok);
    let prompt = prompt_of(&h, &review);
    assert!(
        prompt.contains(
            "passed moves on to Ship; changes_needed sends the work back to Write; blocked or failed stops the run for \
             the user."
        ),
        "{prompt}"
    );
    assert!(hand_in(&h, &review, "Good now.", Some(Verdict::Passed)).await.ok);
    let (_, visits) = run_of(&h, &root);
    assert_eq!(visits.last().map(|v| (v.step_id.as_str(), v.n)), Some(("ship", 1)));
}

#[tokio::test]
async fn blocked_without_an_arrow_pauses_and_retry_opens_the_next_visit_with_the_note() {
    let h = harness_after(|_| {});
    let t = team(&h);
    let wf = reviewed(&h, &t);
    let (root, review) = at_review(&h, &t, &wf).await;

    let response = hand_in(&h, &review, "The staging database is down.", Some(Verdict::Blocked)).await;
    assert_eq!(
        response.output.as_deref(),
        Some("Result recorded for step \"Review\" (verdict \"blocked\"). The workflow is paused for the user. End your turn.")
    );
    let (run, visits) = run_of(&h, &root);
    assert_eq!(run.status, RunStatus::Paused);
    assert_eq!(run.pause, Some(PauseReason::Verdict { step_id: "review".into(), verdict: Verdict::Blocked }));
    assert_eq!((visits[1].verdict, visits[1].outcome.as_deref()), (Some(Verdict::Blocked), None));
    assert!(visits[1].ended_at.is_some());
    let glance = h.engine.session_activity(std::slice::from_ref(&review.id)).await.unwrap().remove(0).workflow.unwrap();
    assert_eq!((glance.step.as_deref(), glance.gated), (Some("Review"), true));
    assert_eq!(glance.holder.as_deref(), Some(review.id.as_str()));

    h.engine.retry_step(&run.id, Some("The database is back; try again.".into())).unwrap();
    settle().await;
    let (run, visits) = run_of(&h, &root);
    assert_eq!((run.status, run.pause), (RunStatus::Running, None));
    assert_eq!(run.extra_visits.get("review"), Some(&1));
    assert_eq!(visits.last().map(|v| (v.step_id.as_str(), v.n, v.ended_at.is_none())), Some(("review", 2, true)));
    assert_eq!(only_session(&h, &t.reviewer).id, review.id, "the same conversation");
    let prompt = prompt_of(&h, &review);
    assert!(prompt.contains("· step \"Review\" · visit 2 ·"), "{prompt}");
    assert!(
        prompt.contains("Results so far:\n--- Step \"Review\" (@user), visit 1:\nThe database is back; try again."),
        "{prompt}"
    );
    assert_eq!(
        refusal(h.engine.retry_step(&run.id, None).unwrap_err()),
        Refusal::WorkflowRunNotPaused,
        "a running run has nothing to retry"
    );
    assert!(hand_in(&h, &review, "Good.", Some(Verdict::Passed)).await.ok);
    assert_eq!(run_of(&h, &root).1.last().map(|v| v.step_id.clone()), Some("ship".into()));
}

#[tokio::test]
async fn retry_without_a_note_asks_the_step_again_and_refuses_other_pauses() {
    let h = harness_after(|_| {});
    let t = team(&h);
    let wf = reviewed(&h, &t);
    let (root, review) = at_review(&h, &t, &wf).await;
    assert!(hand_in(&h, &review, "Cannot finish.", Some(Verdict::Failed)).await.ok);
    let run_id = run_of(&h, &root).0.id;
    h.engine.retry_step(&run_id, None).unwrap();
    settle().await;
    let (run, visits) = run_of(&h, &root);
    assert_eq!((run.status, visits.len()), (RunStatus::Running, 3));
    assert!(!prompt_of(&h, &review).contains("(@user)"));

    let review_pane = pane(&h, &review);
    assert!(h.engine.handle_bridge(reply(&review_pane, "Looking")).await.ok);
    finish_turn(&h, &review_pane).await;
    finish_turn(&h, &review_pane).await;
    assert_eq!(run_of(&h, &root).0.pause, Some(PauseReason::NoResult { step_id: "review".into() }));
    assert_eq!(refusal(h.engine.retry_step(&run_id, None).unwrap_err()), Refusal::WorkflowRunNotPaused);
}

#[tokio::test]
async fn the_user_cannot_pick_a_verdict_for_a_step() {
    let h = harness_after(|_| {});
    let t = team(&h);
    let wf = reviewed(&h, &t);
    let (root, review) = at_review(&h, &t, &wf).await;
    let review_pane = pane(&h, &review);
    assert!(h.engine.handle_bridge(reply(&review_pane, "Still reading")).await.ok);
    finish_turn(&h, &review_pane).await;
    finish_turn(&h, &review_pane).await;
    let (run, _) = run_of(&h, &root);
    assert_eq!(run.pause, Some(PauseReason::NoResult { step_id: "review".into() }));
    let glance = h.engine.session_activity(std::slice::from_ref(&review.id)).await.unwrap().remove(0).workflow.unwrap();
    assert!(glance.gated, "Go on is hidden");

    for outcome in [Some("passed".to_string()), None] {
        assert_eq!(refusal(h.engine.pick_outcome(&run.id, outcome).unwrap_err()), Refusal::WorkflowOwnVerdict);
    }
    let (run, visits) = run_of(&h, &root);
    assert_eq!((run.status, visits.len(), visits[1].ended_at.as_deref()), (RunStatus::Paused, 2, None));
}

#[tokio::test]
async fn a_step_without_a_verdict_is_not_gated() {
    let h = harness_after(|_| {});
    let t = team(&h);
    let wf = reviewed(&h, &t);
    let root = h.engine.start_workflow(&wf.id, "Write the release notes.", &[]).unwrap();
    settle().await;
    let glance = h.engine.session_activity(std::slice::from_ref(&root.id)).await.unwrap().remove(0).workflow.unwrap();
    assert_eq!((glance.step.as_deref(), glance.gated), (Some("Write"), false));
}

/// Review alone: a verdict whose passed and blocked arrows both go to Done.
fn closing(h: &Harness, t: &Team) -> Workflow {
    save(
        h,
        "Closing review",
        vec![verdict_step(
            "review",
            "Review",
            &t.reviewer,
            vec![to(DONE, Some("passed")), to(DONE, Some("blocked"))],
            Evidence::None,
        )],
    )
}

#[tokio::test]
async fn a_blocked_arrow_to_done_finishes_the_task_blocked() {
    for (verdict, outcome) in [(Verdict::Blocked, "blocked"), (Verdict::Passed, "succeeded")] {
        let h = harness_after(|_| {});
        let t = team(&h);
        let wf = closing(&h, &t);
        let root = h.engine.start_workflow(&wf.id, "Review the notes.", &[]).unwrap();
        settle().await;
        assert!(hand_in(&h, &root, "Reviewed.", Some(verdict)).await.ok);
        assert_eq!(run_of(&h, &root).0.status, RunStatus::Finished);
        let item = h
            .engine
            .list_work_items()
            .await
            .unwrap()
            .into_iter()
            .find(|w| w.primary_session_id.as_deref() == Some(root.id.as_str()))
            .unwrap();
        assert_eq!((item.state.as_str(), item.outcome.as_deref()), ("finished", Some(outcome)), "{verdict:?}");
    }
}

fn coordinate(h: &Harness, tasks: Vec<TaskSpec>) -> Orchestration {
    h.engine.finish_setup(None).unwrap();
    let master = h.engine.master_id().unwrap().unwrap();
    let (session, message) = h.engine.start_session_with_message(&master, "Coordinate the review", &[]).unwrap();
    h.engine
        .start_orchestration(
            &session.id,
            &message.id,
            "process",
            Plan { title: "Process".into(), goal: message.body, tasks },
        )
        .unwrap()
}

fn spec(key: &str, executor: Executor) -> TaskSpec {
    TaskSpec {
        key: key.into(),
        title: format!("Task {key}"),
        instructions: format!("Do {key}"),
        manual_start: false,
        acceptance_criteria: vec!["Reviewed".into()],
        executor,
        depends_on: vec![],
        files: vec![],
    }
}

#[tokio::test]
async fn a_parent_cannot_accept_a_child_workflow_that_ended_blocked() {
    let h = harness_after(|_| {});
    let t = team(&h);
    let wf = closing(&h, &t);
    let run = coordinate(&h, vec![spec("child", Executor::Workflow { name: wf.name.clone() })]);
    let child = h.engine.orchestration_view(&run.id).unwrap().run.tasks[0].session_id.clone().unwrap();
    let child = h.engine.find_session_view(&child).await.unwrap().session;
    h.engine.pump_session(&child.id).await;
    assert!(hand_in(&h, &child, "Blocked by the missing spec.", Some(Verdict::Blocked)).await.ok);
    let loaded = h.engine.orchestration_view(&run.id).unwrap().run;
    assert_eq!(loaded.tasks[0].state, TaskState::AwaitingReview);

    let review = |succeeded: bool| {
        let loaded = h.engine.orchestration_view(&run.id).unwrap().run;
        h.engine.update_orchestration(
            &run.id,
            loaded.revision,
            &format!("review-{succeeded}"),
            Update {
                reviews: vec![Review { task: "child".into(), succeeded, explanation: "Checked".into() }],
                ..Update::default()
            },
            None,
        )
    };
    let refused = review(true).unwrap_err().to_string();
    assert!(refused.contains("blocked"), "{refused}");
    assert_eq!(h.engine.orchestration_view(&run.id).unwrap().run.tasks[0].state, TaskState::AwaitingReview);
    review(false).unwrap();
    assert_eq!(h.engine.orchestration_view(&run.id).unwrap().run.tasks[0].state, TaskState::Failed);
}

#[tokio::test]
async fn a_held_result_keeps_its_verdict_and_routes_on_release() {
    let h = harness();
    let t = team(&h);
    let worker = h.engine.create_bot(claude_bot("Worker")).unwrap();
    let plan = Step {
        automatic_child_review: true,
        ..verdict_step(
            "plan",
            "Plan",
            &t.writer,
            vec![to("check", Some("changes_needed")), to(DONE, Some("passed"))],
            Evidence::None,
        )
    };
    let wf = save(&h, "Planned", vec![plan, bot_step("check", "Check", &t.reviewer, vec![to(DONE, None)])]);
    let session = h.engine.start_workflow(&wf.id, "Plan the export", &[]).unwrap();
    h.engine.pump_session(&session.id).await;
    let request = h
        .engine
        .session_messages(&session.id)
        .unwrap()
        .into_iter()
        .find(|m| m.workflow_mark.as_ref().is_some_and(|m| m.role == MarkRole::Request))
        .unwrap();
    let run = h
        .engine
        .start_orchestration(
            &session.id,
            &request.id,
            "children",
            Plan {
                title: "Children".into(),
                goal: "Implement".into(),
                tasks: vec![spec("part", Executor::Bot { handle: worker.handle.clone() })],
            },
        )
        .unwrap();
    let held = h
        .engine
        .handle_bridge(result_of(&pane(&h, &session), "Plan needs a check", None, Some(Verdict::ChangesNeeded)))
        .await;
    assert_eq!(
        held.output.as_deref(),
        Some("Final result saved. Waiting for subtasks and required reviews. End your turn.")
    );
    assert!(h.engine.sessions_of(&t.reviewer.id).unwrap().is_empty());

    let part = h.engine.orchestration_view(&run.id).unwrap().run.tasks[0].session_id.clone().unwrap();
    let part = h.engine.find_session_view(&part).await.unwrap().session;
    h.engine.pump_session(&part.id).await;
    assert!(h.engine.handle_bridge(result(&pane(&h, &part), "Part done")).await.ok);

    assert_eq!(h.engine.sessions_of(&t.reviewer.id).unwrap().len(), 1, "the held verdict took its arrow");
    let (run, visits) = run_of(&h, &session);
    assert_eq!(run.status, RunStatus::Running);
    assert_eq!(
        (visits[0].verdict, visits[0].outcome.as_deref()),
        (Some(Verdict::ChangesNeeded), Some("changes_needed"))
    );
}

#[tokio::test]
async fn a_verdict_needs_protocol_3_which_the_app_accepts() {
    let h = harness_after(|_| {});
    let t = team(&h);
    let wf = reviewed(&h, &t);
    let (_, review) = at_review(&h, &t, &wf).await;
    let review_pane = pane(&h, &review);
    let code = |r: BridgeResponse| r.error.map(|e| e.code);
    let mut old = result_of(&review_pane, "LGTM", None, Some(Verdict::Passed));
    old.v = bridge_proto::RECEIPT_PROTOCOL_VERSION;
    assert_eq!(code(h.engine.handle_bridge(old).await), Some(ErrorCode::UnsupportedVersion));
    let mut future = result_of(&review_pane, "LGTM", None, Some(Verdict::Passed));
    future.v = bridge_proto::GATES_PROTOCOL_VERSION + 1;
    assert_eq!(code(h.engine.handle_bridge(future).await), Some(ErrorCode::UnsupportedVersion));
    let current = result_of(&review_pane, "LGTM", None, Some(Verdict::Passed));
    assert_eq!(current.v, 3);
    let response = h.engine.handle_bridge(current).await;
    assert!(response.ok, "{response:?}");
}

#[tokio::test]
async fn a_verdict_outside_a_workflow_step_is_refused() {
    let h = harness();
    let (bot, _) = bot_with_delivered(&h, "Check the notes.").await;
    let session = only_session(&h, &bot);
    let response = h.engine.handle_bridge(result_of(&pane(&h, &session), "Checked", None, Some(Verdict::Passed))).await;
    assert_eq!(
        refused(response),
        (
            ErrorCode::BadRequest,
            "--verdict is only for a workflow step, and this conversation has no open step.".into()
        )
    );
}

#[tokio::test]
async fn a_version_18_database_migrates_without_a_backup() {
    let h = harness_after(|_| {});
    let t = team(&h);
    let wf = reviewed(&h, &t);
    let root = h.engine.start_workflow(&wf.id, "Write the release notes.", &[]).unwrap();
    settle().await;
    let conn = rusqlite::Connection::open(h.paths.db_path()).unwrap();
    conn.execute_batch(
        "DROP TABLE workflow_decisions; DROP TABLE workflow_approvals;
         ALTER TABLE workflow_visits DROP COLUMN verdict;
         ALTER TABLE work_item_pending_results DROP COLUMN verdict;
         ALTER TABLE work_item_pending_results DROP COLUMN decision;
         PRAGMA user_version=18;",
    )
    .unwrap();
    drop(conn);
    let next = relaunch(&h);
    let conn = rusqlite::Connection::open(next.paths.db_path()).unwrap();
    assert_eq!(conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 19);
    for table in ["workflow_approvals", "workflow_decisions"] {
        let exists: bool = conn
            .query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)", [table], |r| {
                r.get(0)
            })
            .unwrap();
        assert!(exists, "{table}");
    }
    let backups: Vec<_> = std::fs::read_dir(&next.paths.data_dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().ends_with(".bak"))
        .collect();
    assert!(backups.is_empty(), "an added column needs no backup: {backups:?}");
    let store = Store::open(&next.paths.db_path()).unwrap();
    let visits = store.run_visits(&run_of(&next, &root).0.id).unwrap();
    assert_eq!(visits.iter().map(|v| v.verdict).collect::<Vec<_>>(), vec![None]);
}
