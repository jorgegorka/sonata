mod support;
use bridge_proto::{receipt::Receipt, BridgeCommand};
use sonata_core::{model::*, orchestration::Executor, work_items::NewWorkItem};
use support::*;

#[tokio::test]
async fn receipt_artifact_actions_resolve_only_recorded_files_in_the_message_project() {
    let h = harness_after(|_| {});
    let bot = h.engine.create_bot(claude_bot("Reviewer")).unwrap();
    let task = h
        .engine
        .create_work_item(NewWorkItem {
            parent_id: None,
            title: "Check".into(),
            instructions: "Check evidence".into(),
            executor: Executor::Bot { handle: bot.handle },
            manual_start: false,
            depends_on: vec![],
            files: vec![],
            review_depth: Default::default(),
        })
        .unwrap();
    let session = h.engine.find_session_view(task.primary_session_id.as_deref().unwrap()).await.unwrap().session;
    h.engine.pump_session(&session.id).await;
    let log = h.paths.data_dir.join("source.log");
    std::fs::write(&log, "original evidence").unwrap();
    let log = log.to_string_lossy().into_owned();
    let report:Receipt=serde_json::from_value(serde_json::json!({"version":1,"stage":"implement_change","verdict":"passed","candidate":{"repository":"/repo","worktree":"/repo/worktree","branch":"feature","base_sha":"a".repeat(40),"head_sha":"b".repeat(40),"dirty":false},"specs":[],"checks":[{"name":"Actual check","command":"test","exit_code":0,"status":"passed","evidence":[log]}],"coverage":[]})).unwrap();
    let response = h
        .engine
        .handle_bridge(request(
            &pane(&h, &session),
            BridgeCommand::Result {
                body: "Evidence".into(),
                files: vec![log.clone()],
                receipt: Some(report),
                outcome: None,
                verdict: None,
                decision: None,
                lesson: None,
            },
        ))
        .await;
    assert!(response.ok, "{response:?}");
    let id = response.message_id.unwrap();
    let states = h.engine.receipt_artifacts(&id).unwrap();
    assert_eq!(states.len(), 1);
    assert!(states[0].available);
    let path = h.engine.receipt_artifact_path(&id, &states[0].receipt_id, 0).unwrap();
    assert_ne!(path, std::path::Path::new(&log));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "original evidence");
    assert!(h.engine.receipt_artifact_path(&id, "not-in-this-message", 0).is_err());
    assert!(h.engine.receipt_artifact_path(&id, &states[0].receipt_id, 1).is_err());
    std::fs::remove_file(path).unwrap();
    assert!(!h.engine.receipt_artifacts(&id).unwrap()[0].available);
    let other = h
        .engine
        .create_project(ProjectInput {
            name: "Other".into(),
            default_directory: Some(h.paths.data_dir.display().to_string()),
            default_provider: Provider::Codex,
        })
        .unwrap();
    assert!(h.engine.request_project(Some(&other.id), &[("messages", &id)]).is_err());
    let other = h.engine.for_project(&other.id).unwrap();
    assert!(other.receipt_artifacts(&id).is_err());
    assert!(other.receipt_records(&id).is_err());
    assert!(other.receipt_artifact_path(&id, &states[0].receipt_id, 0).is_err());
}
