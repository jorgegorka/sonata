mod support;
use bridge_proto::{
    receipt::{Receipt, Stage},
    BridgeCommand,
};
use serde_json::json;
use sha2::{Digest, Sha256};
use sonata_core::{
    development::DeliveryLink,
    model::*,
    orchestration::{Executor, Plan, TaskSpec},
    store::Store,
};
use std::path::Path;
use support::*;

fn workflow(h: &Harness, bot: &Bot, name: &str) -> Workflow {
    h.engine
        .create_workflow(NewWorkflow {
            name: name.into(),
            when_to_use: String::new(),
            def: WorkflowDef {
                version: 1,
                start: Some("first".into()),
                start_pos: None,
                done_pos: None,
                steps: vec![Step {
                    automatic_child_review: false,
                    id: "first".into(),
                    name: "Work".into(),
                    bot_id: bot.id.clone(),
                    instructions: "Do the requested work".into(),
                    arrows: vec![Arrow { to: DONE.into(), outcome: None }],
                    pos: None,
                }],
            },
        })
        .unwrap()
}
fn git(path: &Path, args: &[&str]) -> String {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(path)
        .args(args)
        .env("GIT_AUTHOR_NAME", "Overview test")
        .env("GIT_AUTHOR_EMAIL", "overview@example.test")
        .env("GIT_COMMITTER_NAME", "Overview test")
        .env("GIT_COMMITTER_EMAIL", "overview@example.test")
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

#[tokio::test]
async fn discovers_saved_stage_runs_and_keeps_each_delivery_separate_after_archiving() {
    let h = harness();
    let bot = h.engine.create_bot(claude_bot("Writer")).unwrap();
    let flow = workflow(&h, &bot, "Dev: Define spec");
    for name in ["Notes", "Search"] {
        let session = h.engine.start_workflow(&flow.id, name, &[]).unwrap();
        h.engine.pump_session(&session.id).await;
        let report: Receipt = serde_json::from_value(json!({"version":1,"stage":"define_spec","verdict":"passed",
            "candidate":{"repository":"/repo","worktree":"/tree","branch":"feature","base_sha":"a".repeat(40),"head_sha":"b".repeat(40),"dirty":false},
            "specs":[],"checks":[],"coverage":[],"limitations":[]})).unwrap();
        let result = h
            .engine
            .handle_bridge(request(
                &pane(&h, &session),
                BridgeCommand::Result {
                    body: "Draft complete".into(),
                    files: vec![],
                    outcome: None,
                    receipt: Some(report),
                },
            ))
            .await;
        assert!(result.ok, "{result:?}");
    }
    let overview = h.engine.project_overview().await.unwrap();
    assert_eq!(overview.deliveries.len(), 2);
    assert!(overview.tasks.iter().all(|t| t.stage == Some(Stage::DefineSpec) && t.receipts.len() == 1));
    let first = &overview.deliveries[0];
    h.engine.archive_work_item(&first.link.root_task_id, true).unwrap();
    assert_eq!(h.engine.project_overview().await.unwrap().deliveries.len(), 2);
    h.engine
        .connect_delivery(DeliveryLink {
            root_task_id: first.link.root_task_id.clone(),
            title: "Combined feature".into(),
            task_ids: overview.items.iter().map(|w| w.id.clone()).collect(),
            state_path: None,
        })
        .unwrap();
    let combined = h.engine.project_overview().await.unwrap();
    assert_eq!(combined.deliveries.len(), 1);
    assert_eq!(combined.deliveries[0].link.task_ids.len(), 2);
    assert_eq!(combined.tasks.iter().map(|t| t.receipts.len()).sum::<usize>(), 2);
}

#[tokio::test]
async fn coordinator_registration_survives_restart_and_checks_live_spec_and_candidate_identity() {
    let h = harness_after(|_| {});
    let (bot, message) = bot_with_delivered(&h, "Deliver notes").await;
    let session = h.engine.sessions_of(&bot.id).unwrap().remove(0);
    let run = h
        .engine
        .start_orchestration(
            &session.id,
            &message.id,
            "notes",
            Plan {
                title: "Notes".into(),
                goal: "Deliver notes".into(),
                tasks: vec![TaskSpec {
                    key: "draft".into(),
                    title: "Define notes".into(),
                    instructions: "Draft notes".into(),
                    acceptance_criteria: vec!["Specification".into()],
                    executor: Executor::Bot { handle: bot.handle.clone() },
                    depends_on: vec![],
                    files: vec![],
                    manual_start: true,
                }],
            },
        )
        .unwrap();
    let tree = h.paths.data_dir.join("tree");
    std::fs::create_dir_all(tree.join(".sonata/specs")).unwrap();
    let spec = tree.join(".sonata/specs/notes.md");
    std::fs::write(&spec, "# Notes\nApproved specification").unwrap();
    git(&tree, &["init", "-b", "feature"]);
    git(&tree, &["add", "."]);
    git(&tree, &["-c", "commit.gpgsign=false", "commit", "-m", "Spec"]);
    let head = git(&tree, &["rev-parse", "HEAD"]);
    let state_path = h.paths.data_dir.join("state.json");
    let state = json!({"version":1,"config":{"title":"Notes","branch":"feature","publication":null},"worktree":tree,"head_sha":head,"orchestration_id":run.id,
        "approvals":{"notes":{"sha256":format!("{:x}",Sha256::digest(std::fs::read(&spec).unwrap())),"reference":"User approved this snapshot"}},"contexts":{"draft":{"stage":"qa_probe","root_key":"probe"}}});
    std::fs::write(&state_path, serde_json::to_vec(&state).unwrap()).unwrap();
    let command = BridgeCommand::OrchestrationTrack { state_path: state_path.display().to_string() };
    let tracked = h.engine.handle_bridge(request(&pane(&h, &session), command.clone())).await;
    assert!(tracked.ok, "{tracked:?}");
    let tracked_again = h.engine.handle_bridge(request(&pane(&h, &session), command)).await;
    assert!(tracked_again.ok);
    let view = h.engine.project_overview().await.unwrap();
    assert_eq!(view.deliveries.len(), 1);
    let task = view.items.iter().find(|w| w.execution.as_ref().is_some_and(|e| e.spec.key == "draft")).unwrap();
    assert_eq!(view.tasks.iter().find(|t| t.task_id == task.id).unwrap().stage, Some(Stage::QaProbe));
    assert!(view.deliveries[0].contexts.contains_key(&task.id));
    assert!(!view.deliveries[0].contexts.contains_key("draft"));
    assert!(view.deliveries[0].specs[0].approved);
    assert!(view.deliveries[0].candidate_current);
    assert_eq!(view.deliveries[0].owner_session_id.as_deref(), Some(session.id.as_str()));
    let resumed = relaunch(&h);
    assert!(resumed.engine.project_overview().await.unwrap().deliveries[0].specs[0].approved);
    std::fs::write(&spec, "Changed specification").unwrap();
    let changed = resumed.engine.project_overview().await.unwrap();
    assert!(!changed.deliveries[0].specs[0].approved);
    assert!(!changed.deliveries[0].specs[0].current);
    assert!(!changed.deliveries[0].candidate_current);
    std::fs::remove_file(state_path).unwrap();
    let missing = resumed.engine.project_overview().await.unwrap();
    assert_eq!(missing.deliveries[0].source_error.as_deref(), Some("unavailable"));
    assert!(missing.deliveries[0].specs.is_empty());
    // The dashboard never changes the saved approval or the task graph.
    assert_eq!(Store::open(&h.paths.db_path()).unwrap().get_orchestration(&run.id).unwrap().revision, run.revision);
}

#[tokio::test]
async fn connections_cannot_cross_projects_or_steal_another_coordinators_state() {
    let h = harness_after(|_| {});
    let (bot, message) = bot_with_delivered(&h, "Owner").await;
    let session = h.engine.sessions_of(&bot.id).unwrap().remove(0);
    let tree = tempfile::tempdir().unwrap();
    let other = h
        .engine
        .create_project(ProjectInput {
            name: "Other".into(),
            default_directory: Some(tree.path().display().to_string()),
            default_provider: Provider::Claude,
        })
        .unwrap();
    let second = h.engine.for_project(&other.id).unwrap();
    let master = second.master_bot().unwrap().unwrap();
    second.queue_user_message(&master.id, "Other task").unwrap();
    let foreign = second.list_work_items().await.unwrap().remove(0);
    let root = h
        .engine
        .list_work_items()
        .await
        .unwrap()
        .into_iter()
        .find(|w| w.primary_session_id.as_deref() == Some(&session.id))
        .unwrap();
    let link = DeliveryLink {
        root_task_id: root.id.clone(),
        title: "Owner".into(),
        task_ids: vec![foreign.id],
        state_path: None,
    };
    assert!(h.engine.connect_delivery(link).is_err());
    assert!(second.project_overview().await.unwrap().deliveries.is_empty());
    let run = h
        .engine
        .start_orchestration(
            &session.id,
            &message.id,
            "owner",
            Plan {
                title: "Owner".into(),
                goal: "Owner".into(),
                tasks: vec![TaskSpec {
                    key: "held".into(),
                    title: "Held".into(),
                    instructions: "Wait".into(),
                    acceptance_criteria: vec!["Done".into()],
                    executor: Executor::Bot { handle: bot.handle.clone() },
                    depends_on: vec![],
                    files: vec![],
                    manual_start: true,
                }],
            },
        )
        .unwrap();
    let path = h.paths.data_dir.join("state.json");
    std::fs::write(&path,serde_json::to_vec(&json!({"version":1,"config":{"title":"Owner","branch":"feature"},"worktree":tree.path(),"head_sha":"a".repeat(40),"orchestration_id":run.id})).unwrap()).unwrap();
    let outsider = h.engine.create_bot(claude_bot("Outsider")).unwrap();
    h.engine.queue_user_message(&outsider.id, "Separate delivery").unwrap();
    h.engine.pump(&outsider.id).await;
    let outsider_session = h.engine.sessions_of(&outsider.id).unwrap().remove(0);
    let response = h
        .engine
        .handle_bridge(request(
            &pane(&h, &outsider_session),
            BridgeCommand::OrchestrationTrack { state_path: path.display().to_string() },
        ))
        .await;
    assert!(!response.ok);
}

#[tokio::test]
async fn nested_deliveries_keep_their_own_tasks_without_double_counting_the_parent() {
    use sonata_core::work_items::NewWorkItem;
    let h = harness_after(|_| {});
    let bot = h.engine.create_bot(claude_bot("Coordinator")).unwrap();
    let make = |parent_id, title: &str| {
        h.engine
            .create_work_item(NewWorkItem {
                parent_id,
                title: title.into(),
                instructions: title.into(),
                executor: Executor::Bot { handle: bot.handle.clone() },
                manual_start: true,
                depends_on: vec![],
                files: vec![],
            })
            .unwrap()
    };
    let parent = make(None, "Parent delivery");
    let child = make(Some(parent.id.clone()), "Nested delivery");
    let step = make(Some(child.id.clone()), "Nested step");
    let store = Store::open(&h.paths.db_path()).unwrap();
    // Coordinator registration can own a task at any depth.
    for item in [&parent, &child] {
        store
            .save_delivery_link(&DeliveryLink {
                root_task_id: item.id.clone(),
                title: item.title.clone(),
                task_ids: vec![item.id.clone()],
                state_path: None,
            })
            .unwrap();
    }
    let overview = h.engine.project_overview().await.unwrap();
    let parent_view = overview.deliveries.iter().find(|d| d.link.root_task_id == parent.id).unwrap();
    let child_view = overview.deliveries.iter().find(|d| d.link.root_task_id == child.id).unwrap();
    assert_eq!(parent_view.link.task_ids, vec![parent.id]);
    assert_eq!(child_view.link.task_ids.len(), 2);
    assert!(child_view.link.task_ids.contains(&child.id));
    assert!(child_view.link.task_ids.contains(&step.id));
    let mut link = child_view.link.clone();
    link.task_ids = vec![child.id];
    h.engine.connect_delivery(link).unwrap();
}
