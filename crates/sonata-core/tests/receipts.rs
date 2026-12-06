mod support;
use bridge_proto::{
    receipt::{Candidate, Receipt},
    BridgeCommand, BridgeRequest,
};
use serde_json::json;
use sonata_core::receipts::{RecordedReceipt, Stamp};
use sonata_core::work_items::{NewWorkItem, WorkItem};
use sonata_core::{model::*, orchestration::*, store::Store};
use support::*;

fn receipt(spec: &str, evidence: &str) -> Receipt {
    serde_json::from_value(json!({
        "version": 1, "stage": "review_change", "verdict": "passed",
        "scope_key": "batch:task:original", "review_round": 1,
        "candidate": { "repository": "/repo", "worktree": "/repo/worktree", "branch": "feature",
            "base_sha": "a".repeat(40), "head_sha": "b".repeat(40), "dirty": false },
        "specs": [{"id": "notes", "file": spec}],
        "checks": [{"name": "Tests", "command": "npm test", "exit_code": 0, "status": "passed", "evidence": [evidence]}],
        "coverage": [{"spec_id": "notes", "requirement_id": "R1", "status": "passed", "evidence": [evidence]}],
        "limitations": []
    })).unwrap()
}
fn task(bot: &Bot) -> TaskSpec {
    TaskSpec {
        key: "child".into(),
        title: "Child".into(),
        instructions: "Verify".into(),
        acceptance_criteria: vec!["Verified".into()],
        executor: Executor::Bot { handle: bot.handle.clone() },
        depends_on: vec![],
        files: vec![],
        manual_start: false,
    }
}
async fn root(h: &Harness, bot: &Bot) -> Session {
    let item = h
        .engine
        .create_work_item(NewWorkItem {
            parent_id: None,
            title: "Review".into(),
            instructions: "Review change".into(),
            executor: Executor::Bot { handle: bot.handle.clone() },
            manual_start: false,
            depends_on: vec![],
            files: vec![],
            review_depth: Default::default(),
        })
        .unwrap();
    let session = h.engine.find_session_view(item.primary_session_id.as_deref().unwrap()).await.unwrap().session;
    h.engine.pump_session(&session.id).await;
    session
}

#[tokio::test]
async fn receipt_results_retry_by_content_and_refuse_changed_evidence_or_reports() {
    for orchestration in [false, true] {
        let h = harness_after(|_| {});
        let bot = h.engine.create_bot(claude_bot("Coordinator")).unwrap();
        let parent = root(&h, &bot).await;
        let run = if orchestration {
            let message =
                h.engine.session_messages(&parent.id).unwrap().into_iter().find(|m| m.sender == USER).unwrap();
            let mut child = task(&bot);
            child.manual_start = true;
            let run = h
                .engine
                .start_orchestration(
                    &parent.id,
                    &message.id,
                    "retry",
                    Plan { title: "Retry batch".into(), goal: message.body, tasks: vec![child] },
                )
                .unwrap();
            h.engine.cancel_orchestration(&run.id, Some("child")).await.unwrap();
            Some(h.engine.orchestration_view(&run.id).unwrap().run)
        } else {
            None
        };
        let spec = h.paths.data_dir.join("spec.md");
        let log = h.paths.data_dir.join("check.log");
        std::fs::write(&spec, "R1: Verified").unwrap();
        std::fs::write(&log, "Passed").unwrap();
        let files = vec![spec.display().to_string(), log.display().to_string()];
        let report = receipt(&files[0], &files[1]);
        let command = |report| match &run {
            Some(run) => BridgeCommand::OrchestrationFinish {
                id: run.id.clone(),
                revision: run.revision,
                body: "Complete".into(),
                files: files.clone(),
                receipt: Some(report),
            },
            None => BridgeCommand::Result {
                body: "Complete".into(),
                files: files.clone(),
                outcome: None,
                verdict: None,
                decision: None,
                receipt: Some(report),
                lesson: None,
            },
        };
        let first = h.engine.handle_bridge(request(&pane(&h, &parent), command(report.clone()))).await;
        assert!(first.ok, "{first:?}");
        let repeated = h.engine.handle_bridge(request(&pane(&h, &parent), command(report.clone()))).await;
        assert!(repeated.ok, "{repeated:?}");
        assert_eq!(repeated.message_id, first.message_id);
        assert_eq!(
            std::fs::read_dir(h.paths.data_dir.join("result-evidence")).unwrap().count(),
            1,
            "retry must remove its unused snapshot"
        );
        let mut changed = report.clone();
        changed.verdict = bridge_proto::receipt::Verdict::ChangesNeeded;
        assert!(!h.engine.handle_bridge(request(&pane(&h, &parent), command(changed))).await.ok);
        std::fs::write(&log, "Different evidence").unwrap();
        assert!(!h.engine.handle_bridge(request(&pane(&h, &parent), command(report))).await.ok);
        let stored = h
            .engine
            .session_messages(&parent.id)
            .unwrap()
            .into_iter()
            .find(|m| Some(&m.id) == first.message_id.as_ref())
            .unwrap();
        assert_eq!(std::fs::read_to_string(&stored.receipts[0].artifacts[1].attachment.path).unwrap(), "Passed");
    }
}

#[tokio::test]
async fn receipt_commands_require_protocol_two_and_attachment_errors_keep_their_codes() {
    let h = harness();
    let bot = h.engine.create_bot(claude_bot("Reviewer")).unwrap();
    let parent = root(&h, &bot).await;
    let command = BridgeCommand::Result {
        body: "Done".into(),
        files: vec![],
        outcome: None,
        verdict: None,
        decision: None,
        receipt: Some(receipt("/missing", "/missing")),
        lesson: None,
    };
    let mut old = request(&pane(&h, &parent), command);
    old.v = 1;
    assert_eq!(h.engine.handle_bridge(old).await.error.unwrap().code, bridge_proto::ErrorCode::UnsupportedVersion);
    for (path, code) in [
        (h.paths.data_dir.join("missing"), bridge_proto::ErrorCode::FileNotFound),
        (h.paths.data_dir.join("large"), bridge_proto::ErrorCode::FileTooLarge),
    ] {
        if path.ends_with("large") {
            std::fs::File::create(&path).unwrap().set_len(101 * 1024 * 1024).unwrap();
        }
        let result = h
            .engine
            .handle_bridge(request(
                &pane(&h, &parent),
                BridgeCommand::Result {
                    body: "Done".into(),
                    files: vec![path.display().to_string()],
                    outcome: None,
                    verdict: None,
                    decision: None,
                    receipt: None,
                    lesson: None,
                },
            ))
            .await;
        assert_eq!(result.error.unwrap().code, code);
    }
}

#[tokio::test]
async fn held_receipt_preserves_copied_bytes_and_submitter_across_restart_and_archive() {
    let h = harness_after(|_| {});
    let bot = h.engine.create_bot(claude_bot("Reviewer")).unwrap();
    let parent = root(&h, &bot).await;
    let request_id = h.engine.session_messages(&parent.id).unwrap().into_iter().find(|m| m.sender == USER).unwrap().id;
    let run = h
        .engine
        .start_orchestration(
            &parent.id,
            &request_id,
            "children",
            Plan { title: "Verification".into(), goal: "Check evidence".into(), tasks: vec![task(&bot)] },
        )
        .unwrap();
    let spec = h.paths.data_dir.join("spec.md");
    let evidence = h.paths.data_dir.join("test.log");
    std::fs::write(&spec, "R1: Create a note").unwrap();
    std::fs::write(&evidence, "All tests passed").unwrap();
    let files = vec![spec.to_string_lossy().into_owned(), evidence.to_string_lossy().into_owned()];
    let response = h
        .engine
        .handle_bridge(request(
            &pane(&h, &parent),
            BridgeCommand::Result {
                body: "Reviewed candidate".into(),
                files: files.clone(),
                outcome: None,
                verdict: None,
                decision: None,
                receipt: Some(receipt(&files[0], &files[1])),
                lesson: None,
            },
        ))
        .await;
    assert!(response.ok, "{response:?}");
    let store = Store::open(&h.paths.db_path()).unwrap();
    assert!(store.has_pending_task_result(&parent.id).unwrap());
    std::fs::write(&spec, "CHANGED REQUIREMENTS").unwrap();
    std::fs::remove_file(&evidence).unwrap();
    let next = relaunch(&h);
    let child = next.engine.find_session_view(run.tasks[0].session_id.as_deref().unwrap()).await.unwrap().session;
    next.engine.pump_session(&child.id).await;
    assert!(next.engine.handle_bridge(result(&pane(&next, &child), "Child verified")).await.ok);
    let loaded = next.engine.orchestration_view(&run.id).unwrap().run;
    next.engine
        .update_orchestration(
            &run.id,
            loaded.revision,
            "accept",
            Update {
                reviews: vec![Review { task: "child".into(), succeeded: true, explanation: "Checked".into() }],
                ..Update::default()
            },
            None,
        )
        .unwrap();
    assert!(!store.has_pending_task_result(&parent.id).unwrap());
    let saved =
        next.engine.session_messages(&parent.id).unwrap().into_iter().find(|m| m.body == "Reviewed candidate").unwrap();
    assert_eq!(saved.receipts.len(), 1);
    let recorded = &saved.receipts[0];
    assert_eq!(recorded.bot_id, bot.id);
    assert_eq!(recorded.session_id, parent.id);
    assert_eq!(recorded.report.review_round, Some(1));
    assert_eq!(std::fs::read_to_string(&recorded.artifacts[0].attachment.path).unwrap(), "R1: Create a note");
    assert_eq!(std::fs::read_to_string(&recorded.artifacts[1].attachment.path).unwrap(), "All tests passed");
    for a in &saved.attachments {
        assert_eq!(
            a.sha256.as_ref().unwrap(),
            &sonata_core::attachments::hash_file(std::path::Path::new(&a.path)).unwrap()
        );
    }
    let item = next
        .engine
        .list_work_items()
        .await
        .unwrap()
        .into_iter()
        .find(|w| w.primary_session_id.as_deref() == Some(&parent.id))
        .unwrap();
    next.engine.archive_work_item(&item.id, true).unwrap();
    next.engine.archive_work_item(&item.id, false).unwrap();
    let restored = relaunch(&next);
    assert_eq!(
        restored.engine.session_messages(&parent.id).unwrap().into_iter().find(|m| m.id == saved.id).unwrap().receipts,
        saved.receipts
    );
}

#[tokio::test]
async fn unattached_evidence_and_invalid_receipts_leave_no_result_or_copies() {
    let h = harness();
    let bot = h.engine.create_bot(claude_bot("Reviewer")).unwrap();
    let session = root(&h, &bot).await;
    let spec = h.paths.data_dir.join("spec.md");
    let evidence = h.paths.data_dir.join("test.log");
    std::fs::write(&spec, "R1: Test").unwrap();
    std::fs::write(&evidence, "pass").unwrap();
    let spec = spec.to_string_lossy().into_owned();
    let evidence = evidence.to_string_lossy().into_owned();
    for variant in ["unattached", "version", "round", "contradictory", "missing_reason"] {
        let mut report = receipt(&spec, &evidence);
        match variant {
            "version" => report.version = 99,
            "round" => report.review_round = None,
            "contradictory" => report.checks[0].exit_code = Some(1),
            "missing_reason" => report.checks[0].status = bridge_proto::receipt::CheckStatus::Blocked,
            _ => {}
        }
        let files = if variant == "unattached" { vec![spec.clone()] } else { vec![spec.clone(), evidence.clone()] };
        let response = h
            .engine
            .handle_bridge(request(
                &pane(&h, &session),
                BridgeCommand::Result {
                    body: "Invalid".into(),
                    files,
                    outcome: None,
                    verdict: None,
                    decision: None,
                    receipt: Some(report),
                    lesson: None,
                },
            ))
            .await;
        assert!(!response.ok, "{variant}");
        assert!(!h.engine.session_messages(&session.id).unwrap().iter().any(|m| m.body == "Invalid"));
    }
    let directory = h.paths.data_dir.join("result-evidence");
    assert!(!directory.exists() || std::fs::read_dir(directory).unwrap().next().is_none());
    let response = h
        .engine
        .handle_bridge(request(
            &pane(&h, &session),
            BridgeCommand::Result {
                body: "Valid".into(),
                files: vec![spec.clone(), evidence.clone()],
                outcome: None,
                verdict: None,
                decision: None,
                receipt: Some(receipt(&spec, &evidence)),
                lesson: None,
            },
        ))
        .await;
    assert!(response.ok, "{response:?}");
    let saved = h.engine.session_messages(&session.id).unwrap().into_iter().find(|m| m.body == "Valid").unwrap();
    assert_eq!(saved.receipts.len(), 1);
}

#[test]
fn receipt_upgrade_backs_up_and_refuses_to_migrate_without_a_backup() {
    for blocked in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("sonata.db");
        drop(Store::open(&path).unwrap());
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch("DROP TABLE project_deliveries; ALTER TABLE messages DROP COLUMN receipts; ALTER TABLE work_item_pending_results DROP COLUMN receipts; PRAGMA user_version=16;").unwrap();
        drop(db);
        let backup = tmp.path().join("sonata.db.receipts.bak");
        if blocked {
            std::fs::create_dir(&backup).unwrap();
        }
        assert_eq!(Store::open(&path).is_err(), blocked);
        let db = rusqlite::Connection::open(&path).unwrap();
        assert_eq!(
            db.query_row("PRAGMA user_version", [], |r| r.get::<_, i32>(0)).unwrap(),
            if blocked { 16 } else { 26 }
        );
        if !blocked {
            let old = rusqlite::Connection::open(&backup).unwrap();
            assert_eq!(old.query_row("PRAGMA user_version", [], |r| r.get::<_, i32>(0)).unwrap(), 16);
        }
    }
}

#[tokio::test]
async fn a_single_review_stage_exposes_its_receipt_to_the_parent_review() {
    let h = harness();
    let coordinator = h.engine.create_bot(claude_bot("Coordinator")).unwrap();
    let reviewer = h.engine.create_bot(claude_bot("Reviewer")).unwrap();
    let workflow = h
        .engine
        .create_workflow(NewWorkflow {
            name: "Dev: Review change".into(),
            when_to_use: "Review a candidate".into(),
            def: WorkflowDef {
                version: 1,
                start: Some("review".into()),
                start_pos: None,
                done_pos: None,
                steps: vec![Step {
                    instructions: "Report findings in the receipt".into(),
                    arrows: vec![Arrow { to: DONE.into(), outcome: None }],
                    ..Step::bot("review", "Review", &reviewer.id)
                }],
            },
        })
        .unwrap();
    let parent = root(&h, &coordinator).await;
    let message = h.engine.session_messages(&parent.id).unwrap().into_iter().find(|m| m.sender == USER).unwrap();
    let mut child = task(&reviewer);
    child.executor = Executor::Workflow { name: workflow.name };
    let run = h
        .engine
        .start_orchestration(
            &parent.id,
            &message.id,
            "review",
            Plan { title: "Review".into(), goal: "Review candidate".into(), tasks: vec![child] },
        )
        .unwrap();
    let session = h.engine.find_session_view(run.tasks[0].session_id.as_deref().unwrap()).await.unwrap().session;
    h.engine.pump_session(&session.id).await;
    let spec = h.paths.data_dir.join("spec.md");
    let evidence = h.paths.data_dir.join("findings.txt");
    std::fs::write(&spec, "R1: Notes").unwrap();
    std::fs::write(&evidence, "Missing case").unwrap();
    let files = vec![spec.to_string_lossy().into_owned(), evidence.to_string_lossy().into_owned()];
    let mut report = receipt(&files[0], &files[1]);
    report.verdict = bridge_proto::receipt::Verdict::ChangesNeeded;
    report.coverage[0].status = bridge_proto::receipt::CheckStatus::Failed;
    let response = h
        .engine
        .handle_bridge(request(
            &pane(&h, &session),
            BridgeCommand::Result {
                body: "Changes needed".into(),
                files,
                outcome: None,
                verdict: None,
                decision: None,
                receipt: Some(report),
                lesson: None,
            },
        ))
        .await;
    assert!(response.ok, "{response:?}");
    let loaded = h.engine.orchestration_view(&run.id).unwrap().run;
    assert_eq!(loaded.tasks[0].state, TaskState::AwaitingReview);
    assert_eq!(loaded.tasks[0].receipts.len(), 1);
    assert_eq!(loaded.tasks[0].receipts[0].session_id, session.id);
    assert_eq!(loaded.tasks[0].receipts[0].report.verdict, bridge_proto::receipt::Verdict::ChangesNeeded);
    assert_eq!(
        h.engine.get_workflow_run(loaded.tasks[0].workflow_run_id.as_deref().unwrap()).unwrap().run.status,
        RunStatus::Finished
    );
}

fn evidence(h: &Harness, label: &str) -> (Vec<String>, Receipt) {
    let spec = h.paths.data_dir.join(format!("{label}.md"));
    let log = h.paths.data_dir.join(format!("{label}.log"));
    std::fs::write(&spec, "R1: Notes").unwrap();
    std::fs::write(&log, format!("Evidence {label}")).unwrap();
    let files = vec![spec.display().to_string(), log.display().to_string()];
    let report = receipt(&files[0], &files[1]);
    (files, report)
}
async fn submit(
    h: &Harness,
    session: &Session,
    label: &str,
    files: &[String],
    report: &Receipt,
) -> bridge_proto::BridgeResponse {
    h.engine
        .handle_bridge(request(
            &pane(h, session),
            BridgeCommand::Result {
                body: label.into(),
                files: files.to_vec(),
                outcome: None,
                verdict: None,
                decision: None,
                receipt: Some(report.clone()),
                lesson: None,
            },
        ))
        .await
}
fn accept(h: &Harness, run: &str, key: &str) {
    let loaded = h.engine.orchestration_view(run).unwrap().run;
    h.engine
        .update_orchestration(
            run,
            loaded.revision,
            &format!("accept-{key}"),
            Update {
                reviews: vec![Review {
                    task: key.into(),
                    succeeded: true,
                    explanation: "Evidence checked; execution accepted".into(),
                }],
                ..Update::default()
            },
            None,
        )
        .unwrap();
}
fn workflow(h: &Harness, bot: &Bot) -> Workflow {
    h.engine
        .create_workflow(NewWorkflow {
            name: "Receipt handoff".into(),
            when_to_use: "Test receipts".into(),
            def: WorkflowDef {
                version: 1,
                start: Some("one".into()),
                start_pos: None,
                done_pos: None,
                steps: vec![
                    Step {
                        instructions: "Review".into(),
                        arrows: vec![Arrow { to: "two".into(), outcome: None }],
                        ..Step::bot("one", "First", &bot.id)
                    },
                    Step {
                        instructions: "Verify".into(),
                        arrows: vec![Arrow { to: DONE.into(), outcome: None }],
                        ..Step::bot("two", "Second", &bot.id)
                    },
                ],
            },
        })
        .unwrap()
}

#[tokio::test]
async fn source_receipts_survive_prerequisites_workflow_steps_aggregate_retry_and_restore() {
    for nested_child_batch in [false, true] {
        let h = harness_after(|_| {});
        let bot = h.engine.create_bot(claude_bot("Reviewer")).unwrap();
        let flow = workflow(&h, &bot);
        let parent = root(&h, &bot).await;
        let msg = h.engine.session_messages(&parent.id).unwrap().into_iter().find(|m| m.sender == USER).unwrap();
        let first = task(&bot);
        let mut second = task(&bot);
        second.key = "workflow".into();
        second.depends_on = vec!["child".into()];
        second.executor = Executor::Workflow { name: flow.name };
        let mut third = task(&bot);
        third.key = "last".into();
        third.depends_on = vec!["workflow".into()];
        let run = h
            .engine
            .start_orchestration(
                &parent.id,
                &msg.id,
                "handoffs",
                Plan { title: "Handoffs".into(), goal: "Check".into(), tasks: vec![first, second, third] },
            )
            .unwrap();
        let child = h.engine.find_session_view(run.tasks[0].session_id.as_deref().unwrap()).await.unwrap().session;
        h.engine.pump_session(&child.id).await;
        let (files, mut report) = evidence(&h, "child");
        report.verdict = bridge_proto::receipt::Verdict::ChangesNeeded;
        report.coverage[0].status = bridge_proto::receipt::CheckStatus::Failed;
        assert!(submit(&h, &child, "Needs work", &files, &report).await.ok);
        let source = h.engine.orchestration_view(&run.id).unwrap().run.tasks[0].receipts[0].clone();
        accept(&h, &run.id, "child");
        let running = h.engine.orchestration_view(&run.id).unwrap().run;
        let session =
            h.engine.find_session_view(running.tasks[1].session_id.as_deref().unwrap()).await.unwrap().session;
        let input = h
            .engine
            .session_messages(&session.id)
            .unwrap()
            .into_iter()
            .find(|m| m.workflow_mark.as_ref().is_some())
            .unwrap();
        assert_eq!(input.receipts, vec![source.clone()]);
        std::fs::remove_file(&files[1]).unwrap();
        assert_eq!(std::fs::read_to_string(&source.artifacts[1].attachment.path).unwrap(), "Evidence child");
        let next = relaunch(&h);
        next.engine.pump_session(&session.id).await;
        let (files, report) = evidence(&next, "step-one");
        assert!(submit(&next, &session, "First step", &files, &report).await.ok);
        let view = next.engine.get_workflow_run(running.tasks[1].workflow_run_id.as_deref().unwrap()).unwrap();
        let second_id = view.visits.last().unwrap().session_id.as_ref().unwrap();
        let second = next.engine.find_session_view(second_id).await.unwrap().session;
        let input = next
            .engine
            .session_messages(&second.id)
            .unwrap()
            .into_iter()
            .find(|m| m.id == view.visits.last().unwrap().request_message)
            .unwrap();
        assert_eq!(input.receipts.len(), 2);
        assert_eq!(input.receipts[0], source);
        finish_turn(&next, &pane(&next, &session)).await;
        next.engine.pump_session(&second.id).await;
        let (files, report) = evidence(&next, "step-two");
        let result = submit(&next, &second, "Second step", &files, &report).await;
        assert!(result.ok, "{result:?}");
        let after = next.engine.orchestration_view(&run.id).unwrap().run;
        assert_eq!(after.tasks[1].state, TaskState::AwaitingReview);
        assert_eq!(after.tasks[1].receipts.len(), 3);
        accept(&next, &run.id, "workflow");
        let after = next.engine.orchestration_view(&run.id).unwrap().run;
        let last = next.engine.find_session_view(after.tasks[2].session_id.as_deref().unwrap()).await.unwrap().session;
        let input = Store::open(&next.paths.db_path())
            .unwrap()
            .get_message(after.tasks[2].request_message_id.as_deref().unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(input.receipts.len(), 3);
        next.engine.pump_session(&last.id).await;
        finish_turn(&next, &pane(&next, &last)).await;
        // The parent's follow-up is the immediate answer target, but the original
        // dispatch request remains the source of prerequisite receipts.
        let clarification = Store::open(&next.paths.db_path())
            .unwrap()
            .insert_message(&NewMessage {
                receipts: vec![],
                sender: parent.bot_id.clone(),
                recipient: last.bot_id.clone(),
                sender_session: Some(parent.id.clone()),
                recipient_session: Some(last.id.clone()),
                kind: MessageKind::Text,
                body: "Clarification from the parent".into(),
                attachments: vec![],
                system_code: None,
                system_params: None,
                status: MessageStatus::Queued,
                chain_id: "clarification".into(),
                hop: 1,
                in_reply_to: None,
            })
            .unwrap();
        next.engine.pump_session(&last.id).await;
        if nested_child_batch {
            let mut nested_child = task(&bot);
            nested_child.manual_start = true;
            let nested = next
                .engine
                .start_orchestration(
                    &last.id,
                    &clarification.id,
                    "nested-after-clarification",
                    Plan {
                        title: "Nested check".into(),
                        goal: "Preserve original handoff".into(),
                        tasks: vec![nested_child],
                    },
                )
                .unwrap();
            next.engine.cancel_orchestration(&nested.id, Some("child")).await.unwrap();
        }
        let (files, report) = evidence(&next, "last");
        assert!(submit(&next, &last, "Last result", &files, &report).await.ok);
        let current = next.engine.orchestration_view(&run.id).unwrap().run;
        assert_eq!(current.tasks[2].receipts.len(), 4);
        assert_eq!(
            Store::open(&next.paths.db_path())
                .unwrap()
                .get_message(current.tasks[2].result_message_id.as_deref().unwrap())
                .unwrap()
                .unwrap()
                .in_reply_to,
            Some(clarification.id)
        );
        accept(&next, &run.id, "last");
        next.engine.pump_session(&parent.id).await;
        let (files, report) = evidence(&next, "parent");
        let finished = submit(&next, &parent, "Combined", &files, &report).await;
        assert!(finished.ok, "{finished:?}");
        let repeated = submit(&next, &parent, "Combined", &files, &report).await;
        assert!(repeated.ok, "{repeated:?}");
        assert_eq!(finished.message_id, repeated.message_id);
        let after = next.engine.orchestration_view(&run.id).unwrap().run;
        assert_eq!(after.final_receipts.len(), 5);
        assert_eq!(after.final_receipts[0], source);
        let item = next
            .engine
            .list_work_items()
            .await
            .unwrap()
            .into_iter()
            .find(|w| w.primary_session_id.as_deref() == Some(&parent.id))
            .unwrap();
        next.engine.archive_work_item(&item.id, true).unwrap();
        next.engine.archive_work_item(&item.id, false).unwrap();
        let restored = relaunch(&next);
        assert_eq!(restored.engine.orchestration_view(&run.id).unwrap().run.final_receipts, after.final_receipts);
        restored.engine.queue_user_message_to_session(&child.id, "Revise the original result", &[]).unwrap();
        let reopened = restored.engine.orchestration_view(&run.id).unwrap().run;
        assert!(reopened.tasks[0].receipts.is_empty());
        assert!(reopened.final_receipts.is_empty() && reopened.final_files.is_empty());
        let history = Store::open(&restored.paths.db_path())
            .unwrap()
            .get_message(after.tasks[0].result_message_id.as_deref().unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(history.receipts, vec![source]);
        assert_eq!(reopened.tasks[2].receipts.len(), 4, "already-released prerequisite history remains intact");
    }
}

#[tokio::test]
async fn held_results_collect_late_child_receipts_without_deleting_snapshots() {
    let h = harness_after(|_| {});
    let bot = h.engine.create_bot(claude_bot("Coordinator")).unwrap();
    let parent = root(&h, &bot).await;
    let msg = h.engine.session_messages(&parent.id).unwrap().into_iter().find(|m| m.sender == USER).unwrap();
    let run = h
        .engine
        .start_orchestration(
            &parent.id,
            &msg.id,
            "held",
            Plan { title: "Held".into(), goal: "Check".into(), tasks: vec![task(&bot)] },
        )
        .unwrap();
    let (files, report) = evidence(&h, "parent");
    assert!(submit(&h, &parent, "Obsolete", &files, &report).await.ok);
    let db = rusqlite::Connection::open(h.paths.db_path()).unwrap();
    let old: String = db
        .query_row("SELECT json_extract(files,'$[0].path') FROM work_item_pending_results", [], |r| r.get(0))
        .unwrap();
    assert!(submit(&h, &parent, "Current", &files, &report).await.ok);
    let child = h.engine.find_session_view(run.tasks[0].session_id.as_deref().unwrap()).await.unwrap().session;
    h.engine.pump_session(&child.id).await;
    let (child_files, child_report) = evidence(&h, "child");
    assert!(submit(&h, &child, "Child", &child_files, &child_report).await.ok);
    accept(&h, &run.id, "child");
    let saved = h.engine.session_messages(&parent.id).unwrap().into_iter().find(|m| m.body == "Current").unwrap();
    assert_eq!(saved.receipts.len(), 2);
    assert!(std::path::Path::new(&old).exists());
    for r in &saved.receipts {
        for a in &r.artifacts {
            assert!(std::path::Path::new(&a.attachment.path).exists());
        }
    }
}

#[tokio::test]
async fn coordinating_workflow_step_releases_held_receipts_into_later_steps() {
    let h = harness_after(|_| {});
    let bot = h.engine.create_bot(claude_bot("Coordinator")).unwrap();
    let flow = workflow(&h, &bot);
    let item = h
        .engine
        .create_work_item(NewWorkItem {
            parent_id: None,
            title: "Workflow".into(),
            instructions: "Coordinate children".into(),
            executor: Executor::Workflow { name: flow.name },
            manual_start: false,
            depends_on: vec![],
            files: vec![],
            review_depth: Default::default(),
        })
        .unwrap();
    let workflow_id = item.workflow_run_id.unwrap();
    let view = h.engine.get_workflow_run(&workflow_id).unwrap();
    let visit = &view.visits[0];
    let parent = h.engine.find_session_view(visit.session_id.as_deref().unwrap()).await.unwrap().session;
    h.engine.pump_session(&parent.id).await;
    let run = h
        .engine
        .start_orchestration(
            &parent.id,
            &visit.request_message,
            "nested",
            Plan { title: "Nested".into(), goal: "Child evidence".into(), tasks: vec![task(&bot)] },
        )
        .unwrap();
    let (files, report) = evidence(&h, "coordinator-step");
    assert!(submit(&h, &parent, "Held step", &files, &report).await.ok);
    let child = h.engine.find_session_view(run.tasks[0].session_id.as_deref().unwrap()).await.unwrap().session;
    h.engine.pump_session(&child.id).await;
    let (files, report) = evidence(&h, "nested-child");
    assert!(submit(&h, &child, "Nested evidence", &files, &report).await.ok);
    accept(&h, &run.id, "child");
    let combined = h.engine.orchestration_view(&run.id).unwrap().run.final_receipts;
    assert_eq!(combined.len(), 2);
    let view = h.engine.get_workflow_run(&workflow_id).unwrap();
    assert_eq!(view.visits.len(), 2);
    let db = Store::open(&h.paths.db_path()).unwrap();
    let request = db.get_message(&view.visits[1].request_message).unwrap().unwrap();
    assert_eq!(request.receipts, combined);
    let next = relaunch(&h);
    let last = next.engine.find_session_view(view.visits[1].session_id.as_deref().unwrap()).await.unwrap().session;
    next.engine.pump_session(&last.id).await;
    let response = next.engine.handle_bridge(result(&pane(&next, &last), "Final report without a new receipt")).await;
    assert!(response.ok, "{response:?}");
    let item = next.engine.list_work_items().await.unwrap().into_iter().find(|w| w.id == item.id).unwrap();
    let final_message = db.get_message(item.result_message_id.as_deref().unwrap()).unwrap().unwrap();
    assert_eq!(final_message.receipts, combined);
}

fn with_verdict(mut report: Receipt, verdict: &str) -> Receipt {
    use bridge_proto::receipt::{CheckStatus, Verdict};
    report.verdict = serde_json::from_value(json!(verdict)).unwrap();
    let status = match report.verdict {
        Verdict::Blocked => CheckStatus::Blocked,
        Verdict::Failed | Verdict::ChangesNeeded => CheckStatus::Failed,
        Verdict::Passed => CheckStatus::Passed,
    };
    for check in &mut report.checks {
        check.status = status;
        if status == CheckStatus::Blocked {
            check.command = None;
            check.exit_code = None;
            check.reason = Some("Synthetic unavailable tool".into());
        } else if status == CheckStatus::Failed {
            check.exit_code = Some(1);
        }
    }
    for item in &mut report.coverage {
        item.status = status;
        if status == CheckStatus::Blocked {
            item.reason = Some("Synthetic unavailable tool".into());
        }
    }
    report
}

#[tokio::test]
async fn board_tasks_finish_with_the_outcome_of_their_own_receipt_verdict() {
    for (verdict, outcome) in
        [("passed", "succeeded"), ("changes_needed", "succeeded"), ("blocked", "blocked"), ("failed", "failed")]
    {
        let h = harness_after(|_| {});
        let bot = h.engine.create_bot(claude_bot("Reviewer")).unwrap();
        let session = root(&h, &bot).await;
        let (files, report) = evidence(&h, verdict);
        let response = submit(&h, &session, verdict, &files, &with_verdict(report, verdict)).await;
        assert!(response.ok, "{verdict}: {response:?}");
        let item = h
            .engine
            .list_work_items()
            .await
            .unwrap()
            .into_iter()
            .find(|w| w.primary_session_id.as_deref() == Some(session.id.as_str()))
            .unwrap();
        assert_eq!(item.state, "finished", "{verdict}");
        assert_eq!(item.outcome.as_deref(), Some(outcome), "{verdict}");
    }
}

#[tokio::test]
async fn parents_cannot_accept_a_blocked_or_failed_child_result_as_succeeded() {
    for verdict in ["blocked", "failed"] {
        let h = harness_after(|_| {});
        let bot = h.engine.create_bot(claude_bot("Reviewer")).unwrap();
        let parent = root(&h, &bot).await;
        let msg = h.engine.session_messages(&parent.id).unwrap().into_iter().find(|m| m.sender == USER).unwrap();
        let run = h
            .engine
            .start_orchestration(
                &parent.id,
                &msg.id,
                "gate",
                Plan { title: "Gate".into(), goal: "Check".into(), tasks: vec![task(&bot)] },
            )
            .unwrap();
        let child = h.engine.find_session_view(run.tasks[0].session_id.as_deref().unwrap()).await.unwrap().session;
        h.engine.pump_session(&child.id).await;
        let (files, report) = evidence(&h, verdict);
        assert!(submit(&h, &child, verdict, &files, &with_verdict(report, verdict)).await.ok);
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
        assert!(refused.contains(verdict), "{verdict}: {refused}");
        assert_eq!(h.engine.orchestration_view(&run.id).unwrap().run.tasks[0].state, TaskState::AwaitingReview);
        review(false).unwrap();
        assert_eq!(h.engine.orchestration_view(&run.id).unwrap().run.tasks[0].state, TaskState::Failed);
    }
}

#[tokio::test]
async fn a_coordinator_outcome_ignores_receipts_reported_by_its_children() {
    let h = harness_after(|_| {});
    let bot = h.engine.create_bot(claude_bot("Reviewer")).unwrap();
    let parent = root(&h, &bot).await;
    let msg = h.engine.session_messages(&parent.id).unwrap().into_iter().find(|m| m.sender == USER).unwrap();
    let run = h
        .engine
        .start_orchestration(
            &parent.id,
            &msg.id,
            "children",
            Plan { title: "Children".into(), goal: "Check".into(), tasks: vec![task(&bot)] },
        )
        .unwrap();
    let child = h.engine.find_session_view(run.tasks[0].session_id.as_deref().unwrap()).await.unwrap().session;
    h.engine.pump_session(&child.id).await;
    let (files, report) = evidence(&h, "child");
    assert!(submit(&h, &child, "Blocked", &files, &with_verdict(report, "blocked")).await.ok);
    let loaded = h.engine.orchestration_view(&run.id).unwrap().run;
    h.engine
        .update_orchestration(
            &run.id,
            loaded.revision,
            "reject-child",
            Update {
                reviews: vec![Review { task: "child".into(), succeeded: false, explanation: "Blocked".into() }],
                ..Update::default()
            },
            None,
        )
        .unwrap();
    let loaded = h.engine.orchestration_view(&run.id).unwrap().run;
    let finished = h.engine.finish_orchestration(&run.id, loaded.revision, "Reported the blocked child.", &[], None);
    finished.unwrap();
    let item = h
        .engine
        .list_work_items()
        .await
        .unwrap()
        .into_iter()
        .find(|w| w.primary_session_id.as_deref() == Some(parent.id.as_str()))
        .unwrap();
    assert_eq!(item.state, "finished");
    assert_eq!(item.outcome.as_deref(), Some("succeeded"));
}

// Receipt version 2: the bot gives what it knows, and Sonata stamps the rest at a workflow step.

/// A project whose code is a real Git checkout, delivered by "Build": Write → Review, a review loop of Write for up to
/// 3 rounds (passed → Done, changes_needed → Write).
struct Delivery {
    h: Harness,
    repo: GitRepo,
    writer: Bot,
    reviewer: Bot,
}

fn delivery(separate_copies: bool) -> Delivery {
    let h = harness_after(|_| {});
    let repo = git_repo();
    let writer = h.engine.create_bot(claude_bot("Writer")).unwrap();
    let reviewer = h.engine.create_bot(codex_bot("Reviewer")).unwrap();
    let to = |to: &str, outcome: Option<&str>| Arrow { to: to.into(), outcome: outcome.map(Into::into) };
    let write = Step {
        instructions: "Write the change.".into(),
        arrows: vec![to("review", None)],
        ..Step::bot("write", "Write", &writer.id)
    };
    let review = Step {
        instructions: "Review the change.".into(),
        arrows: vec![to(DONE, Some("passed")), to("write", Some("changes_needed"))],
        verdict: Some(VerdictRule { evidence: Evidence::Receipt, covers_approved: false }),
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
    let build =
        h.engine.create_workflow(NewWorkflow { name: "Build".into(), when_to_use: String::new(), def }).unwrap();
    h.engine
        .save_delivery_settings(DeliverySettingsInput {
            repository: repo.path().display().to_string(),
            base_branch: "main".into(),
            separate_copies,
            workflows: vec![build.id],
            test_command: "npm test".into(),
            test_environment: "Start Postgres first.".into(),
            browser_qa: false,
            roles: DeliveryRoles::default(),
            publication: None,
            allow_no_review: false,
        })
        .unwrap();
    Delivery { h, repo, writer, reviewer }
}

/// Starts a task that runs Build; Write's step opens.
async fn build_task(d: &Delivery) -> WorkItem {
    let task =
        d.h.engine
            .create_work_item(NewWorkItem {
                parent_id: None,
                title: "Add CSV export".into(),
                instructions: "Add CSV export, please.".into(),
                executor: Executor::Workflow { name: "Build".into() },
                manual_start: false,
                depends_on: vec![],
                files: vec![],
                review_depth: Default::default(),
            })
            .unwrap();
    settle().await;
    task
}

fn copy_of(d: &Delivery, task: &WorkItem) -> DeliveryWorkspace {
    Store::open(&d.h.paths.db_path()).unwrap().delivery_copy(&task.id).unwrap().expect("the task's copy")
}

/// The step conversation of `bot` that the run has open.
fn open_session(h: &Harness, bot: &Bot) -> Session {
    let store = Store::open(&h.paths.db_path()).unwrap();
    let open = |s: &Session| store.open_visit_of_session(&s.id).unwrap().is_some();
    h.engine.sessions_of(&bot.id).unwrap().into_iter().find(open).expect("an open step")
}

/// A version 2 receipt at `stage` with `verdict`: no candidate, scope or round. Its one check cites `log`.
fn v2(stage: &str, verdict: &str, log: &std::path::Path) -> Receipt {
    serde_json::from_value(json!({
        "version": 2, "stage": stage, "verdict": verdict, "specs": [],
        "checks": [{"name": "Tests", "command": "npm test", "exit_code": 0, "status": "passed", "evidence": [log]}],
        "coverage": []
    }))
    .unwrap()
}

/// `session` hands in `report` with its log, and ends its turn. Returns the receipt Sonata recorded.
async fn hand_in_v2(h: &Harness, session: &Session, stage: &str, verdict: &str) -> RecordedReceipt {
    let log = h.paths.data_dir.join(format!("{stage}-{verdict}-{}.log", session.id));
    std::fs::write(&log, "All tests passed").unwrap();
    let command = BridgeCommand::Result {
        receipt: Some(v2(stage, verdict, &log)),
        body: format!("{stage}: {verdict}."),
        files: vec![log.display().to_string()],
        outcome: None,
        verdict: None,
        decision: None,
        lesson: None,
    };
    let pane = pane(h, session);
    let response = h.engine.handle_bridge(request(&pane, command)).await;
    assert!(response.ok, "{response:?}");
    finish_turn(h, &pane).await;
    let id = response.message_id.expect("the result's message");
    let mut message = Store::open(&h.paths.db_path()).unwrap().get_message(&id).unwrap().expect("the result");
    assert_eq!(message.receipts.len(), 1);
    message.receipts.remove(0)
}

fn candidate(copy: &DeliveryWorkspace, head: &str, dirty: bool) -> Option<Candidate> {
    Some(Candidate {
        repository: copy.repository.clone(),
        worktree: copy.path.clone(),
        branch: copy.branch.clone(),
        base_sha: copy.base_sha.clone(),
        head_sha: head.into(),
        dirty,
    })
}

#[tokio::test]
async fn a_version_2_receipt_needs_protocol_4_which_the_app_accepts() {
    let h = harness_after(|_| {});
    let bot = h.engine.create_bot(claude_bot("Reviewer")).unwrap();
    let parent = root(&h, &bot).await;
    let log = h.paths.data_dir.join("check.log");
    std::fs::write(&log, "Passed").unwrap();
    let command = BridgeCommand::Result {
        body: "Done".into(),
        files: vec![log.display().to_string()],
        outcome: None,
        verdict: None,
        decision: None,
        receipt: Some(v2("implement_change", "passed", &log)),
        lesson: None,
    };
    for v in [bridge_proto::GATES_PROTOCOL_VERSION, bridge_proto::RECEIPT_V2_PROTOCOL_VERSION + 1] {
        let refused = h.engine.handle_bridge(BridgeRequest { v, ..request(&pane(&h, &parent), command.clone()) }).await;
        assert_eq!(refused.error.map(|e| e.code), Some(bridge_proto::ErrorCode::UnsupportedVersion), "protocol {v}");
    }
    let current = request(&pane(&h, &parent), command);
    assert_eq!(current.v, 4);
    let response = h.engine.handle_bridge(current).await;
    assert!(response.ok, "{response:?}");
    let message = Store::open(&h.paths.db_path()).unwrap().get_message(&response.message_id.unwrap()).unwrap().unwrap();
    let [recorded] = &message.receipts[..] else { panic!("one receipt") };
    assert_eq!((recorded.report.version, recorded.report.candidate.as_ref()), (2, None));
    assert_eq!(recorded.stamp, None, "a task outside a workflow step gets no stamp");
}

#[tokio::test]
async fn the_stamp_carries_the_run_the_step_the_review_round_and_the_copys_head_and_dirty_state() {
    let d = delivery(true);
    let task = build_task(&d).await;
    let run_id = task.workflow_run_id.clone().expect("the task's run");
    let copy = copy_of(&d, &task);
    let code = std::path::PathBuf::from(&copy.path);
    std::fs::write(code.join("export.csv"), "id\n").unwrap();
    git_in(&code, &["add", "export.csv"]);
    git_in(&code, &["commit", "-q", "-m", "Export"]);
    let first = git_in(&code, &["rev-parse", "HEAD"]);
    assert_ne!(first, copy.base_sha);

    let written = hand_in_v2(&d.h, &open_session(&d.h, &d.writer), "implement_change", "passed").await;
    assert_eq!(written.report.candidate, None, "the bot gave none");
    assert_eq!(
        written.stamp,
        Some(Stamp {
            run_id: run_id.clone(),
            step: "Write".into(),
            scope_key: None,
            review_round: None,
            candidate: candidate(&copy, &first, false),
        })
    );

    std::fs::write(code.join("README.md"), "# Shop\n\nWork in progress.\n").unwrap();
    let round_1 = hand_in_v2(&d.h, &open_session(&d.h, &d.reviewer), "review_change", "changes_needed").await;
    let scope = Some(format!("{run_id}/review"));
    assert_eq!(
        round_1.stamp,
        Some(Stamp {
            run_id: run_id.clone(),
            step: "Review".into(),
            scope_key: scope.clone(),
            review_round: Some(1),
            candidate: candidate(&copy, &first, true),
        })
    );

    git_in(&code, &["commit", "-q", "-am", "Notes"]);
    let second = git_in(&code, &["rev-parse", "HEAD"]);
    hand_in_v2(&d.h, &open_session(&d.h, &d.writer), "implement_change", "passed").await;
    let round_2 = hand_in_v2(&d.h, &open_session(&d.h, &d.reviewer), "review_change", "passed").await;
    let stamp = round_2.stamp.expect("a stamp");
    assert_eq!((stamp.scope_key, stamp.review_round), (scope, Some(2)));
    assert_eq!(stamp.candidate, candidate(&copy, &second, false));
    assert_eq!(d.h.engine.get_workflow_run(&run_id).unwrap().run.status, RunStatus::Finished);
}

/// The engine's Git becomes a script at `<bin>/git` that writes each command to `<bin>/calls` and then `then`s.
fn watched_git(d: &Delivery, then: &str) -> tempfile::TempDir {
    let bin = tempfile::tempdir().unwrap();
    let calls = bin.path().join("calls");
    let real = d.repo.git(&["--exec-path"]);
    let then = then.replace("{real}", &real);
    script(&bin.path().join("git"), &format!("echo \"$PWD $*\" >> '{}'\n{then}", calls.display()));
    d.h.engine.set_command_path(bin.path().display().to_string());
    bin
}

fn calls(bin: &tempfile::TempDir) -> String {
    std::fs::read_to_string(bin.path().join("calls")).unwrap_or_default()
}

#[tokio::test]
async fn with_separate_copies_off_the_stamp_has_no_candidate_and_no_git_runs_in_the_users_checkout() {
    let d = delivery(false);
    let before = checkout(&d.repo);
    let git = watched_git(&d, "exec '{real}/git' \"$@\"");
    let task = build_task(&d).await;
    let run_id = task.workflow_run_id.clone().expect("the task's run");
    std::fs::write(d.repo.path().join("export.csv"), "id\n").unwrap();

    let written = hand_in_v2(&d.h, &open_session(&d.h, &d.writer), "implement_change", "passed").await;
    let reviewed = hand_in_v2(&d.h, &open_session(&d.h, &d.reviewer), "review_change", "changes_needed").await;
    assert_eq!(
        written.stamp,
        Some(Stamp {
            run_id: run_id.clone(),
            step: "Write".into(),
            scope_key: None,
            review_round: None,
            candidate: None
        })
    );
    assert_eq!(
        reviewed.stamp,
        Some(Stamp {
            run_id: run_id.clone(),
            step: "Review".into(),
            scope_key: Some(format!("{run_id}/review")),
            review_round: Some(1),
            candidate: None,
        })
    );
    assert_eq!(calls(&git), "", "Sonata ran no Git for the stamps");
    std::fs::remove_file(d.repo.path().join("export.csv")).unwrap();
    assert_eq!(checkout(&d.repo), before);
}

#[tokio::test]
async fn a_git_failure_records_no_candidate_and_keeps_the_bots_result() {
    let (log, _guard) = capture();
    let d = delivery(true);
    let task = build_task(&d).await;
    let run_id = task.workflow_run_id.clone().expect("the task's run");
    let git = watched_git(&d, "echo 'fatal: something broke' >&2\nexit 128");

    let written = hand_in_v2(&d.h, &open_session(&d.h, &d.writer), "implement_change", "passed").await;
    assert_eq!(
        written.stamp,
        Some(Stamp {
            run_id: run_id.clone(),
            step: "Write".into(),
            scope_key: None,
            review_round: None,
            candidate: None
        })
    );
    assert!(calls(&git).contains("/code rev-parse --verify HEAD"), "Git was asked in the copy: {}", calls(&git));
    assert!(log.text().contains("something broke"), "the failure is logged: {}", log.text());
    let view = d.h.engine.get_workflow_run(&run_id).unwrap();
    assert_eq!(view.visits.last().map(|v| v.step_id.as_str()), Some("review"), "the run moved on");
}

#[test]
fn a_receipt_recorded_before_stamps_reads_without_one_and_writes_none() {
    let old = json!({
        "id": "r1", "submitted_at": "2026-11-30T12:00:00Z", "bot_id": "b1", "session_id": "s1",
        "provider": "claude", "model": null,
        "report": serde_json::to_value(receipt("/evidence/spec.md", "/evidence/check.log")).unwrap(),
        "artifacts": []
    });
    let read: RecordedReceipt = serde_json::from_value(old.clone()).unwrap();
    assert_eq!(read.stamp, None);
    assert_eq!(read.report.candidate.as_ref().map(|c| c.branch.as_str()), Some("feature"));
    assert_eq!(serde_json::to_value(&read).unwrap(), old, "no stamp is written for a receipt without one");
}
