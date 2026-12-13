mod support;
use bridge_proto::{
    receipt::{Candidate, Receipt},
    BridgeCommand, BridgeRequest, BridgeResponse,
};
use serde_json::json;
use sonata_core::receipts::{ProofStamp, RecordedReceipt, Stamp};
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
        retry_of: None,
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
            db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(),
            if blocked { 16 } else { LATEST }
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
    let build =
        h.engine.create_workflow(NewWorkflow { name: "Build".into(), when_to_use: String::new(), def }).unwrap();
    h.engine
        .save_delivery_settings(DeliverySettingsInput {
            repository: repo.path().display().to_string(),
            base_branch: "main".into(),
            separate_copies,
            workflows: vec![build.id],
            test_command: "npm test".into(),
            qa_guide: Default::default(),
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

/// Where the task's bots work on the code: the project's branch, from the commit the task started at.
fn copy_of(d: &Delivery, task: &WorkItem) -> DeliveryCode {
    delivery_code(&d.h, &task.id).expect("the task's copy")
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

fn candidate(copy: &DeliveryCode, head: &str, dirty: bool) -> Option<Candidate> {
    Some(Candidate {
        repository: copy.repository.clone(),
        worktree: copy.path.clone(),
        branch: copy.branch.clone(),
        base_sha: copy.start.clone(),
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
    for v in [bridge_proto::GATES_PROTOCOL_VERSION, bridge_proto::RECEIPT_V3_PROTOCOL_VERSION + 1] {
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
    assert_ne!(first, copy.start);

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
            proof: None,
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
            proof: None,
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
            candidate: None,
            proof: None,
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
            proof: None,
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
            candidate: None,
            proof: None,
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

// Proof of a defect (compounding.md §2.4): a committed test fails first, then passes after the fix.

/// The command of the new test the writer commits.
const NEW_TEST: &str = "npm test -- price.test.js";

/// A project whose code is a real Git checkout, delivered by "Fix": Reproduce, whose test fails first → Check, which
/// confirms it (a loop of Reproduce, 2 rounds, its test failing first too) → Fix → Review, whose test passes after the
/// fix (a loop of Fix, 3 rounds) → Done. The writer, a Claude bot, also runs the project's setup check.
fn defect() -> Delivery {
    let h = harness_after(|_| {});
    let repo = git_repo();
    let writer = h.engine.create_bot(claude_bot("Writer")).unwrap();
    let reviewer = h.engine.create_bot(codex_bot("Reviewer")).unwrap();
    let to = |to: &str, outcome: Option<&str>| Arrow { to: to.into(), outcome: outcome.map(Into::into) };
    let proving =
        |proof| Some(VerdictRule { evidence: Evidence::Receipt, covers_approved: false, proves: Some(proof) });
    let reviews =
        |maker: &str, max_rounds| Some(ReviewLoop { maker: maker.into(), max_rounds, lessons: false, scaled: false });
    let steps = vec![
        Step {
            instructions: "Write a test that fails because of the defect, and commit it alone.".into(),
            arrows: vec![to("check", None)],
            verdict: proving(Proof::FailsFirst),
            ..Step::bot("reproduce", "Reproduce", &writer.id)
        },
        Step {
            instructions: "Run the test at its commit.".into(),
            arrows: vec![to("fix", Some("passed")), to("reproduce", Some("changes_needed"))],
            verdict: proving(Proof::FailsFirst),
            review: reviews("reproduce", 2),
            ..Step::bot("check", "Check", &reviewer.id)
        },
        Step {
            instructions: "Fix the defect.".into(),
            arrows: vec![to("review", None)],
            ..Step::bot("fix", "Fix", &writer.id)
        },
        Step {
            instructions: "Review the fix.".into(),
            arrows: vec![to(DONE, Some("passed")), to("fix", Some("changes_needed"))],
            verdict: proving(Proof::PassesAfter),
            review: reviews("fix", 3),
            ..Step::bot("review", "Review", &reviewer.id)
        },
    ];
    let def = WorkflowDef { version: 2, start: Some("reproduce".into()), steps, start_pos: None, done_pos: None };
    let fix = h.engine.create_workflow(NewWorkflow { name: "Fix".into(), when_to_use: String::new(), def }).unwrap();
    h.engine
        .save_delivery_settings(DeliverySettingsInput {
            repository: repo.path().display().to_string(),
            base_branch: "main".into(),
            separate_copies: true,
            workflows: vec![fix.id],
            test_command: "npm test".into(),
            qa_guide: Default::default(),
            test_environment: String::new(),
            browser_qa: false,
            roles: DeliveryRoles { writer: Some(writer.id.clone()), reviewer: Some(reviewer.id.clone()), qa: None },
            publication: None,
            allow_no_review: false,
        })
        .unwrap();
    Delivery { h, repo, writer, reviewer }
}

/// Starts a task that runs Fix; Reproduce's step opens. Returns the task and its copy of the code.
async fn defect_task(d: &Delivery) -> (WorkItem, std::path::PathBuf) {
    let task =
        d.h.engine
            .create_work_item(NewWorkItem {
                parent_id: None,
                title: "Keep the zero in small cents".into(),
                instructions: "Prices under a euro lose their last zero.".into(),
                executor: Executor::Workflow { name: "Fix".into() },
                manual_start: false,
                depends_on: vec![],
                files: vec![],
                review_depth: Default::default(),
            })
            .unwrap();
    settle().await;
    let code = std::path::PathBuf::from(copy_of(d, &task).path);
    (task, code)
}

/// Writes `text` to `file` in the copy `code` and commits it. Returns the new commit.
fn commit_in(code: &std::path::Path, file: &str, text: &str, message: &str) -> String {
    let path = code.join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
    git_in(code, &["add", file]);
    git_in(code, &["commit", "-q", "-m", message]);
    git_in(code, &["rev-parse", "HEAD"])
}

/// The new test's check, run with `command`: failing as expected, with a reason, or passing.
fn new_test(command: &str, shows_defect: bool) -> serde_json::Value {
    match shows_defect {
        true => json!({"name": "new test", "command": command, "exit_code": 1, "status": "failed_as_expected",
                       "reason": "Shows 1.5 instead of 1.50."}),
        false => json!({"name": "new test", "command": command, "exit_code": 0, "status": "passed"}),
    }
}

/// `session` hands in a passed receipt at `stage` with `checks`, each shown by a log of its own, and ends its turn
/// when Sonata takes it.
async fn hand_in_checks(h: &Harness, session: &Session, stage: &str, checks: Vec<serde_json::Value>) -> BridgeResponse {
    static HANDED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let mut files = Vec::new();
    let checks: Vec<serde_json::Value> = checks
        .into_iter()
        .map(|mut check| {
            let n = HANDED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let log = h.paths.data_dir.join(format!("{stage}-{n}.log"));
            std::fs::write(&log, "1 failing: keeps the zero in small cents").unwrap();
            check["evidence"] = json!([log]);
            files.push(log.display().to_string());
            check
        })
        .collect();
    let receipt = serde_json::from_value(json!({
        "version": 2, "stage": stage, "verdict": "passed", "specs": [], "checks": checks, "coverage": []
    }))
    .unwrap();
    let command = BridgeCommand::Result {
        receipt: Some(receipt),
        body: format!("{stage}: passed."),
        files,
        outcome: None,
        verdict: None,
        decision: None,
        lesson: None,
    };
    let pane = pane(h, session);
    let response = h.engine.handle_bridge(request(&pane, command)).await;
    if response.ok {
        finish_turn(h, &pane).await;
    }
    response
}

/// The refusal Sonata gave, or None when it took the result.
fn refusal(response: &BridgeResponse) -> Option<String> {
    response.error.as_ref().map(|e| e.message.clone())
}

/// What Sonata recorded of the proof of the result `response` names.
fn proof_of(h: &Harness, response: &BridgeResponse) -> Option<ProofStamp> {
    let id = response.message_id.as_deref().expect("the result's message");
    let message = Store::open(&h.paths.db_path()).unwrap().get_message(id).unwrap().expect("the result");
    let [receipt] = &message.receipts[..] else { panic!("one receipt") };
    receipt.stamp.as_ref().expect("a stamp").proof.clone()
}

/// The steps the run of `task` visited, in order.
fn path(d: &Delivery, task: &WorkItem) -> Vec<String> {
    let run = d.h.engine.get_workflow_run(task.workflow_run_id.as_deref().unwrap()).unwrap();
    run.visits.into_iter().map(|v| v.step_id).collect()
}

/// What the step of `session` that is open now asks its bot.
fn asked(h: &Harness, session: &Session) -> String {
    let request = |m: &Message| m.workflow_mark.as_ref().is_some_and(|mark| mark.role == MarkRole::Request);
    h.engine.session_messages(&session.id).unwrap().into_iter().rev().find(request).expect("the step's request").body
}

/// Reproduce commits the test and hands in its failing run; Check confirms it. Returns the test's commit.
async fn reproduced(d: &Delivery, code: &std::path::Path) -> String {
    let tested = commit_in(code, "test/price.test.js", "expect(cents(150)).toBe('1.50');\n", "Test the cents");
    let reproduce = open_session(&d.h, &d.writer);
    let shown = hand_in_checks(&d.h, &reproduce, "implement_change", vec![new_test(NEW_TEST, true)]).await;
    assert_eq!(refusal(&shown), None);
    let check = open_session(&d.h, &d.reviewer);
    let confirmed = hand_in_checks(&d.h, &check, "review_change", vec![new_test(NEW_TEST, true)]).await;
    assert_eq!(refusal(&confirmed), None);
    tested
}

/// Fix commits `file` with `text` and hands in. Returns the fix's commit.
async fn fixed(d: &Delivery, code: &std::path::Path, file: &str, text: &str) -> String {
    let head = commit_in(code, file, text, "Fix the cents");
    let pane = pane(&d.h, &open_session(&d.h, &d.writer));
    let response = d.h.engine.handle_bridge(result(&pane, "Fixed the cents.")).await;
    assert!(response.ok, "{response:?}");
    finish_turn(&d.h, &pane).await;
    head
}

#[tokio::test]
async fn a_defect_is_proved_by_a_test_that_fails_first_and_passes_after_the_fix_and_sonata_records_each_proof() {
    let d = defect();
    let (task, code) = defect_task(&d).await;
    let tested = commit_in(&code, "test/price.test.js", "expect(cents(150)).toBe('1.50');\n", "Test the cents");
    let shown =
        hand_in_checks(&d.h, &open_session(&d.h, &d.writer), "implement_change", vec![new_test(NEW_TEST, true)]).await;
    let failed_first = ProofStamp {
        proves: Proof::FailsFirst,
        command: NEW_TEST.into(),
        failed_at: tested.clone(),
        passes_at: None,
        changed_again: vec![],
    };
    assert_eq!(proof_of(&d.h, &shown), Some(failed_first.clone()));
    let confirmed =
        hand_in_checks(&d.h, &open_session(&d.h, &d.reviewer), "review_change", vec![new_test(NEW_TEST, true)]).await;
    assert_eq!(proof_of(&d.h, &confirmed), Some(failed_first), "the checker's own proof, the same");

    let head = fixed(&d, &code, "src/price.js", "export const cents = (n) => (n / 100).toFixed(2);\n").await;
    let review = open_session(&d.h, &d.reviewer);
    let step = asked(&d.h, &review);
    assert!(
        step.contains(
            "Your step:\nReview the fix.\nRun `npm test -- price.test.js`, the test that failed before the fix."
        ),
        "the engine names the test: {step}"
    );
    let passed = hand_in_checks(&d.h, &review, "review_change", vec![new_test(NEW_TEST, false)]).await;
    assert_eq!(
        proof_of(&d.h, &passed),
        Some(ProofStamp {
            proves: Proof::PassesAfter,
            command: NEW_TEST.into(),
            failed_at: tested,
            passes_at: Some(head),
            changed_again: vec![],
        })
    );
    assert_eq!(path(&d, &task), ["reproduce", "check", "fix", "review"]);
    let run = d.h.engine.get_workflow_run(task.workflow_run_id.as_deref().unwrap()).unwrap();
    assert_eq!(run.run.status, RunStatus::Finished);
}

#[tokio::test]
async fn a_fix_that_also_changes_the_test_is_recorded_not_refused() {
    let d = defect();
    let (_task, code) = defect_task(&d).await;
    let tested = reproduced(&d, &code).await;
    let head = fixed(&d, &code, "test/price.test.js", "expect(cents(150)).toBe('1.5');\n").await;
    let passed =
        hand_in_checks(&d.h, &open_session(&d.h, &d.reviewer), "review_change", vec![new_test(NEW_TEST, false)]).await;
    let proof = proof_of(&d.h, &passed).expect("the proof");
    assert_eq!((proof.failed_at, proof.passes_at), (tested, Some(head)));
    assert_eq!(proof.changed_again, ["test/price.test.js"], "the PM and the review are told");
}

/// A Claude bot's board task that is no workflow step hands in `checks`.
async fn outside_a_step(checks: Vec<serde_json::Value>) -> BridgeResponse {
    let h = harness_after(|_| {});
    let bot = h.engine.create_bot(claude_bot("Writer")).unwrap();
    let session = root(&h, &bot).await;
    hand_in_checks(&h, &session, "implement_change", checks).await
}

#[tokio::test]
async fn a_check_that_fails_as_expected_is_refused_where_no_step_proves_a_defect() {
    let again = "Record a check that fails as failed, or as failed_before if the setup check saw it fail, and hand in \
                 again.";
    let at = |step: &str| {
        format!(
            "A failed_as_expected check shows a defect, so only a step that proves one with a failing test takes it, \
             and step \"{step}\" doesn't. {again}"
        )
    };
    let showing = || vec![new_test(NEW_TEST, true), new_test("npm test", false)];
    assert_eq!(
        refusal(&outside_a_step(showing()).await),
        Some(format!(
            "A failed_as_expected check shows a defect, so only a step that proves one with a failing test takes it, \
             and this conversation has no open step. {again}"
        ))
    );

    let build = delivery(true);
    build_task(&build).await;
    let write = open_session(&build.h, &build.writer);
    assert_eq!(refusal(&hand_in_checks(&build.h, &write, "implement_change", showing()).await), Some(at("Write")));

    let d = defect();
    let (task, code) = defect_task(&d).await;
    reproduced(&d, &code).await;
    commit_in(&code, "src/price.js", "export const cents = (n) => (n / 100).toFixed(2);\n", "Fix the cents");
    let fix = open_session(&d.h, &d.writer);
    assert_eq!(refusal(&hand_in_checks(&d.h, &fix, "implement_change", showing()).await), Some(at("Fix")));
    assert_eq!(refusal(&hand_in_checks(&d.h, &fix, "implement_change", vec![new_test(NEW_TEST, false)]).await), None);
    let review = open_session(&d.h, &d.reviewer);
    assert_eq!(refusal(&hand_in_checks(&d.h, &review, "review_change", showing()).await), Some(at("Review")));
    assert_eq!(path(&d, &task), ["reproduce", "check", "fix", "review"], "the refused results moved nothing");
}

#[tokio::test]
async fn a_test_that_no_clean_commit_after_the_start_holds_does_not_fail_first() {
    let d = defect();
    let (task, code) = defect_task(&d).await;
    let reproduce = open_session(&d.h, &d.writer);
    let shown = || hand_in_checks(&d.h, &reproduce, "implement_change", vec![new_test(NEW_TEST, true)]);
    assert_eq!(
        refusal(&shown().await).as_deref(),
        Some(
            "The copy of the code is still at the commit this work started from, so the test isn't committed. Commit \
             the test alone, without a fix, then hand in again."
        )
    );
    std::fs::create_dir_all(code.join("test")).unwrap();
    std::fs::write(code.join("test/price.test.js"), "expect(cents(150)).toBe('1.50');\n").unwrap();
    git_in(&code, &["add", "test/price.test.js"]);
    git_in(&code, &["commit", "-q", "-m", "Test the cents"]);
    std::fs::write(code.join("notes.txt"), "left over\n").unwrap();
    assert_eq!(
        refusal(&shown().await).as_deref(),
        Some(
            "The copy of the code has changes that no commit holds, so its commit doesn't show what failed. Commit the \
             test, or remove what your run left, then hand in again."
        )
    );
    assert_eq!(path(&d, &task), ["reproduce"], "the run waits for Reproduce");
    std::fs::remove_file(code.join("notes.txt")).unwrap();
    assert_eq!(refusal(&shown().await), None);
    assert_eq!(path(&d, &task), ["reproduce", "check"]);
}

#[tokio::test]
async fn a_proof_on_the_project_branch_reads_from_the_delivery_start() {
    let d = defect();
    let (earlier, code) = defect_task(&d).await;
    // An earlier delivery of the project leaves a commit on its branch; cancelled, it waits for the PM, who keeps it.
    commit_in(&code, "src/vat.js", "export const vat = 21;\n", "Add the VAT rate");
    d.h.engine.cancel_work_item(&earlier.id).await.unwrap();
    d.h.engine.keep_delivery_changes(&earlier.id).unwrap();
    let (task, code) = defect_task(&d).await;
    let start = copy_of(&d, &task).start;
    assert_eq!(start, git_in(&code, &["rev-parse", "HEAD"]), "it starts where the earlier delivery ended");
    assert_ne!(start, d.repo.git(&["rev-parse", "main"]));

    // The earlier delivery's commit is not this one's test.
    let reproduce = open_session(&d.h, &d.writer);
    let shown = || hand_in_checks(&d.h, &reproduce, "implement_change", vec![new_test(NEW_TEST, true)]);
    assert_eq!(
        refusal(&shown().await).as_deref(),
        Some(
            "The copy of the code is still at the commit this work started from, so the test isn't committed. Commit \
             the test alone, without a fix, then hand in again."
        )
    );
    let tested = commit_in(&code, "test/price.test.js", "expect(cents(150)).toBe('1.50');\n", "Test the cents");
    let shown = shown().await;
    assert_eq!(refusal(&shown), None);
    assert_eq!(proof_of(&d.h, &shown).map(|proof| proof.failed_at), Some(tested));
    assert_eq!(path(&d, &task), ["reproduce", "check"]);
}

/// On the project's branch an earlier delivery's commits lie between the base and the commit this delivery started
/// from. The test's files are what this delivery committed since its start, so a fix that changes a file only the
/// earlier delivery changed leaves the test alone.
#[tokio::test]
async fn changed_again_is_measured_from_the_delivery_start() {
    let d = defect();
    let (earlier, code) = defect_task(&d).await;
    let price = |text: &str| format!("export const cents = (n) => {text};\n");
    commit_in(&code, "src/price.js", &price("n / 100"), "Show prices in cents");
    d.h.engine.cancel_work_item(&earlier.id).await.unwrap();
    d.h.engine.keep_delivery_changes(&earlier.id).unwrap();
    let (task, code) = defect_task(&d).await;
    assert_ne!(copy_of(&d, &task).start, d.repo.git(&["rev-parse", "main"]), "it starts after the earlier delivery");

    let tested = reproduced(&d, &code).await;
    let head = fixed(&d, &code, "src/price.js", &price("(n / 100).toFixed(2)")).await;
    let review = open_session(&d.h, &d.reviewer);
    let step = asked(&d.h, &review);
    assert!(!step.contains("The fix also changed the test"), "the review is told nothing of it: {step}");
    let passed = hand_in_checks(&d.h, &review, "review_change", vec![new_test(NEW_TEST, false)]).await;
    let proof = proof_of(&d.h, &passed).expect("the proof");
    assert_eq!((proof.failed_at, proof.passes_at), (tested, Some(head)));
    assert_eq!(proof.changed_again, Vec::<String>::new(), "the earlier delivery's file is not the test's");
}

/// The writer, which runs the setup check, hands in that `command` ran and some tests failed.
async fn setup_check_saw_fail(d: &Delivery, command: &str) {
    let id = d.h.engine.check_delivery_setup("Check delivery setup").unwrap().check.task_id.expect("a check task");
    settle().await;
    let task = d.h.engine.list_work_items().await.unwrap().into_iter().find(|w| w.id == id).expect("the check task");
    let session = d.h.engine.find_session_view(task.primary_session_id.as_deref().unwrap()).await.unwrap().session;
    d.h.engine.pump_session(&session.id).await;
    let log = d.h.paths.data_dir.join("setup-tests.log");
    std::fs::write(&log, "3 passing, 1 failing").unwrap();
    let receipt = serde_json::from_value(json!({
        "version": 2, "stage": "qa_probe", "verdict": "failed", "specs": [], "coverage": [],
        "checks": [{"name": "tests", "command": command, "exit_code": 1, "status": "failed",
                    "reason": "1 of 4 fails: keeps the zero in small cents.", "evidence": [log]}]
    }))
    .unwrap();
    let command = BridgeCommand::Result {
        receipt: Some(receipt),
        body: "Checked the setup.".into(),
        files: vec![log.display().to_string()],
        outcome: None,
        verdict: None,
        decision: None,
        lesson: None,
    };
    let pane = pane(&d.h, &session);
    let response = d.h.engine.handle_bridge(request(&pane, command)).await;
    assert!(response.ok, "{response:?}");
    finish_turn(&d.h, &pane).await;
}

#[tokio::test]
async fn a_command_the_setup_check_saw_fail_shows_no_defect() {
    let d = defect();
    setup_check_saw_fail(&d, "npm test").await;
    let (task, code) = defect_task(&d).await;
    commit_in(&code, "test/price.test.js", "expect(cents(150)).toBe('1.50');\n", "Test the cents");
    let reproduce = open_session(&d.h, &d.writer);
    let suite = hand_in_checks(&d.h, &reproduce, "implement_change", vec![new_test("npm  test", true)]).await;
    assert_eq!(
        refusal(&suite).as_deref(),
        Some(
            "`npm  test` already failed before this change, so its failure doesn't show the defect. Run only the new \
             test and record that command."
        )
    );
    assert_eq!(path(&d, &task), ["reproduce"]);
    let only = hand_in_checks(&d.h, &reproduce, "implement_change", vec![new_test(NEW_TEST, true)]).await;
    assert_eq!(refusal(&only), None);
}

#[tokio::test]
async fn the_check_reruns_the_reproductions_command_at_its_commit() {
    let d = defect();
    let (task, code) = defect_task(&d).await;
    let tested = commit_in(&code, "test/price.test.js", "expect(cents(150)).toBe('1.50');\n", "Test the cents");
    let shown =
        hand_in_checks(&d.h, &open_session(&d.h, &d.writer), "implement_change", vec![new_test(NEW_TEST, true)]).await;
    assert_eq!(refusal(&shown), None);
    let check = open_session(&d.h, &d.reviewer);
    let rerun = |command: &'static str| hand_in_checks(&d.h, &check, "review_change", vec![new_test(command, true)]);
    assert_eq!(
        refusal(&rerun("npm test -- cents.test.js").await).as_deref(),
        Some(
            "Step \"Check\" confirms the test step \"Reproduce\" saw fail: run its command, `npm test -- price.test.js`, \
             and record that command."
        )
    );
    let moved = commit_in(&code, "src/price.js", "export const cents = (n) => (n / 100).toFixed(2);\n", "Fix too");
    assert_eq!(
        refusal(&rerun(NEW_TEST).await),
        Some(format!(
            "Step \"Check\" confirms the test at the commit where step \"Reproduce\" saw it fail, {}, but the copy of \
             the code is at {}. A check changes no commits: hand in blocked and say why.",
            &tested[..12],
            &moved[..12]
        ))
    );
    git_in(&code, &["reset", "-q", "--hard", &tested]);
    assert_eq!(refusal(&rerun("npm test --  price.test.js").await), None, "spacing aside");
    assert_eq!(path(&d, &task), ["reproduce", "check", "fix"]);
}

#[tokio::test]
async fn each_way_the_fix_does_not_show_the_test_passing_is_refused() {
    let d = defect();
    let (task, code) = defect_task(&d).await;
    let tested = reproduced(&d, &code).await;
    let pane = pane(&d.h, &open_session(&d.h, &d.writer));
    assert!(d.h.engine.handle_bridge(result(&pane, "Nothing to fix.")).await.ok);
    finish_turn(&d.h, &pane).await;
    let review = open_session(&d.h, &d.reviewer);
    let checked = |checks| hand_in_checks(&d.h, &review, "review_change", checks);
    assert_eq!(
        refusal(&checked(vec![new_test("npm test", false)]).await).as_deref(),
        Some(
            "A passed verdict here needs a passed check of `npm test -- price.test.js`, the test that failed before \
             the fix, with its output attached. Run it and record that command."
        )
    );
    assert_eq!(
        refusal(&checked(vec![new_test(NEW_TEST, false)]).await),
        Some(format!(
            "The copy of the code is still at the commit where the test failed, {}, so no fix is committed. Hand in \
             changes_needed and say so.",
            &tested[..12]
        ))
    );
    std::fs::write(code.join("src-price.js"), "export const cents = (n) => (n / 100).toFixed(2);\n").unwrap();
    assert_eq!(
        refusal(&checked(vec![new_test(NEW_TEST, false)]).await).as_deref(),
        Some(
            "The copy of the code has changes that no commit holds, so its commit doesn't show what passes. If the fix \
             isn't committed, hand in changes_needed; if your run left files, remove them and hand in again."
        )
    );
    std::fs::remove_file(code.join("src-price.js")).unwrap();
    let base = git_in(&code, &["rev-parse", "HEAD~1"]);
    git_in(&code, &["reset", "-q", "--hard", &base]);
    let rewritten = commit_in(&code, "src/price.js", "export const cents = (n) => (n / 100).toFixed(2);\n", "Fix");
    assert_eq!(
        refusal(&checked(vec![new_test(NEW_TEST, false)]).await),
        Some(format!(
            "The commit where the test failed, {}, is not in the history of the copy's commit {}: the test's commit \
             was changed or dropped. Hand in blocked and say so.",
            &tested[..12],
            &rewritten[..12]
        ))
    );
    assert_eq!(path(&d, &task), ["reproduce", "check", "fix", "review"], "the run waits for Review");
}
