//! Exercise the desktop IPC wrappers from a thread without a Tokio runtime.
use super::*;
use serde_json::{json, Value};
use sonata_core::model::{MessageStatus, NewBot, TurnHold, TurnState};
use sonata_core::runtime::fake::FakeRuntime;
use sonata_core::store::TurnEnd;
use sonata_core::work_items::WorkItem;
use tauri::test::{mock_builder, mock_context, noop_assets, MockRuntime};

struct Harness {
    _tmp: tempfile::TempDir,
    paths: AppPaths,
    engine: Engine,
    runtime: Arc<FakeRuntime>,
    worker: Bot,
    _app: tauri::App<MockRuntime>,
    webview: tauri::WebviewWindow<MockRuntime>,
}

fn engine_at(paths: &AppPaths) -> (Engine, Arc<FakeRuntime>) {
    let runtime = FakeRuntime::new();
    let engine = Engine::new(
        Store::open(&paths.db_path()).unwrap(),
        runtime.clone(),
        EngineConfig {
            paths: paths.clone(),
            sbot_dir: paths.data_dir.join("bin"),
            fallback_lines: 200,
            turn_start_grace: None,
        },
    );
    (engine, runtime)
}

impl Harness {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(tmp.path().join("data"), tmp.path().join("bots"));
        paths.ensure().unwrap();
        let (engine, runtime) = engine_at(&paths);
        let worker = engine
            .create_bot(NewBot {
                display_name: "Worker".into(),
                color: "#456789".into(),
                provider: Provider::Claude,
                model: None,
                effort: None,
                instructions: "Test worker".into(),
                skill_ids: vec![],
            })
            .unwrap();
        let app = mock_builder()
            .manage(engine.clone())
            .invoke_handler(tauri::generate_handler![
                create_work_item,
                start_work_item,
                control_parts,
                set_paused,
                keep_delivery_changes,
                discard_delivery_changes,
                start_new_project_branch
            ])
            .build(mock_context(noop_assets()))
            .unwrap();
        let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default()).build().unwrap();
        Self { _tmp: tmp, paths, engine, runtime, worker, _app: app, webview }
    }

    fn invoke(&self, command: &str, body: Value) -> Result<Value, Value> {
        assert!(tokio::runtime::Handle::try_current().is_err(), "IPC caller must not enter Tokio");
        let webview = self.webview.clone();
        let command = command.to_string();
        let (tx, rx) = std::sync::mpsc::channel();
        let caller = std::thread::spawn(move || {
            assert!(tokio::runtime::Handle::try_current().is_err());
            let response = tauri::test::get_ipc_response(
                &webview,
                tauri::webview::InvokeRequest {
                    cmd: command,
                    callback: tauri::ipc::CallbackFn(0),
                    error: tauri::ipc::CallbackFn(1),
                    url: "tauri://localhost".parse().unwrap(),
                    body: tauri::ipc::InvokeBody::Json(body),
                    headers: Default::default(),
                    invoke_key: tauri::test::INVOKE_KEY.to_string(),
                },
            )
            .map(|body| body.deserialize::<Value>().unwrap());
            let _ = tx.send(response);
        });
        let response =
            rx.recv_timeout(Duration::from_secs(10)).expect("desktop command must respond without panicking");
        caller.join().unwrap();
        response
    }

    fn input(&self, manual: bool) -> Value {
        json!({"instructions":"Execute the desktop task", "manual_start":manual,
            "executor":{"kind":"bot", "handle":self.worker.handle}})
    }

    fn create(&self, input: Value) -> WorkItem {
        serde_json::from_value(self.invoke("create_work_item", json!({"input":input, "projectId":"default"})).unwrap())
            .unwrap()
    }

    fn store(&self) -> Store {
        Store::open(&self.paths.db_path()).unwrap()
    }

    fn workflow(&self) -> Value {
        self.engine
            .create_workflow(
                serde_json::from_value(json!({
                    "name":"Review", "when_to_use":"Test", "def":{"version":1, "start":"review", "steps":[{
                        "id":"review", "name":"Review", "bot_id":self.worker.id, "instructions":"Review the request",
                        "arrows":[{"to":"done", "outcome":null}]
                    }]}
                }))
                .unwrap(),
            )
            .unwrap();
        json!({"kind":"workflow", "name":"Review"})
    }
}

fn eventually(mut check: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !check() {
        assert!(std::time::Instant::now() < deadline, "task did not reach the runtime");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn desktop_immediate_bot_and_workflow_tasks_deliver_the_request_and_attachment() {
    for workflow in [false, true] {
        let h = Harness::new();
        let file = h.paths.data_dir.join("report.txt");
        std::fs::write(&file, "Attached report").unwrap();
        let mut input = h.input(false);
        input["files"] = json!([file]);
        if workflow {
            input["executor"] = h.workflow();
        }
        let item = h.create(input);
        eventually(|| h.runtime.state().prompts.len() == 1);
        assert_eq!(item.state, "working");
        assert_eq!(item.workflow_run_id.is_some(), workflow);
        let messages = h.engine.session_messages(item.primary_session_id.as_ref().unwrap()).unwrap();
        assert_eq!(messages[0].status, MessageStatus::Delivered);
        assert_eq!(std::fs::read_to_string(&messages[0].attachments[0].path).unwrap(), "Attached report");
        assert!(h.runtime.state().prompts[0].1.contains("Execute the desktop task"));
    }
}

#[test]
fn desktop_manual_start_delivers_once_even_when_start_is_repeated() {
    for workflow in [false, true] {
        let h = Harness::new();
        let mut input = h.input(true);
        if workflow {
            input["executor"] = h.workflow();
        }
        let item = h.create(input);
        assert_eq!(item.state, "pending");
        assert!(h.runtime.state().starts.is_empty());
        for _ in 0..3 {
            h.invoke("start_work_item", json!({"taskId":item.id, "projectId":"default"})).unwrap();
        }
        eventually(|| h.runtime.state().prompts.len() == 1);
        assert_eq!(h.runtime.state().starts.len(), 1);
        assert_eq!(h.store().list_work_items().unwrap().len(), 1);
        assert_eq!(h.engine.sessions_of(&h.worker.id).unwrap().len(), 1);
    }
}

#[test]
fn desktop_subtask_of_active_parent_reaches_its_executor() {
    let h = Harness::new();
    let parent = h.create(h.input(false));
    eventually(|| h.runtime.state().prompts.len() == 1);
    let mut input = h.input(false);
    input["parent_id"] = json!(parent.id);
    input["instructions"] = json!("Execute the child task");
    let child = h.create(input);
    eventually(|| h.runtime.state().prompts.len() == 2);
    assert_eq!(child.parent_id, Some(parent.id));
    assert!(child.orchestration_id.is_some());
    assert!(h.runtime.state().prompts.iter().any(|(_, text)| text.contains("Execute the child task")));
}

#[test]
fn desktop_paused_tasks_wait_until_resumed() {
    let h = Harness::new();
    h.invoke("set_paused", json!({"paused":true})).unwrap();
    let item = h.create(h.input(false));
    assert_eq!(item.state, "pending");
    assert!(h.runtime.state().starts.is_empty());
    h.invoke("set_paused", json!({"paused":false})).unwrap();
    eventually(|| h.runtime.state().prompts.len() == 1);
    assert_eq!(h.store().list_work_items().unwrap()[0].id, item.id);
}

#[test]
fn desktop_invalid_requests_return_errors_and_allow_the_next_task() {
    let h = Harness::new();
    for project in ["default", "missing-project"] {
        let mut input = h.input(false);
        input["instructions"] = json!("");
        assert!(h.invoke("create_work_item", json!({"input":input, "projectId":project})).is_err());
    }
    let mut input = h.input(false);
    input["files"] = json!([h.paths.data_dir.join("missing.txt")]);
    assert!(h.invoke("create_work_item", json!({"input":input})).is_err());
    assert!(h.store().list_work_items().unwrap().is_empty());
    h.create(h.input(false));
    eventually(|| h.runtime.state().prompts.len() == 1);
}

#[test]
fn desktop_crash_queue_recovers_once_with_the_original_task_session_and_message() {
    let h = Harness::new();
    let item = h.create(h.input(true));
    // This is the committed state immediately before the crashing tokio::spawn.
    let routed =
        h.store().start_pending_work_item(&item.id, Some(&h.worker.id), None, &[], None, None).unwrap().unwrap();
    assert_eq!(routed.message.status, MessageStatus::Queued);
    let (restarted, runtime) = engine_at(&h.paths);
    tauri::async_runtime::block_on(restarted.recover()).unwrap();
    tauri::async_runtime::block_on(restarted.recover()).unwrap();
    let stored = h.store().list_work_items().unwrap();
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].id, item.id);
    assert_eq!(stored[0].primary_session_id.as_deref(), Some(routed.session.id.as_str()));
    let messages = restarted.session_messages(&routed.session.id).unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].id, routed.message.id);
    assert_eq!(messages[0].status, MessageStatus::Delivered);
    assert_eq!(runtime.state().prompts.len(), 1);
    assert_eq!(runtime.state().starts.len(), 1);
}

#[test]
fn desktop_keep_and_discard_answer_and_keep_starts_the_next_task() {
    let h = Harness::new();
    let held = h.create(h.input(true));
    let next = h.create(h.input(true));
    // A delivery whose changes wait for the PM, with no branch, and a task released to start once the line is free.
    let store = h.store();
    let now = "2026-12-08T00:00:00.000Z";
    store.ask_turn(&held.id, now).unwrap();
    store.take_turn(&held.id, None, now).unwrap();
    let end = TurnEnd { hold: Some(TurnHold::Unfinished), end_sha: None, commits: None, leftovers: None };
    store.turn_ended(&held.id, &end, now).unwrap();
    store.release_pending_work_item(&next.id).unwrap();
    let task = json!({"taskId": held.id, "projectId": "default"});

    let refused = h.invoke("discard_delivery_changes", task.clone()).unwrap_err();
    assert_eq!(refused["code"], "deliveryDiscardFailed", "{refused}");
    let refused =
        h.invoke("start_new_project_branch", json!({"branchId": "none", "projectId": "default"})).unwrap_err();
    assert_eq!(refused["code"], "projectBranchNone", "{refused}");
    h.invoke("keep_delivery_changes", task.clone()).unwrap();

    eventually(|| h.runtime.state().prompts.len() == 1);
    assert_eq!(h.store().delivery_turn(&held.id).unwrap().map(|turn| turn.state), Some(TurnState::Kept));
    let refused = h.invoke("keep_delivery_changes", task).unwrap_err();
    assert_eq!(refused["code"], "deliveryTurnNotHeld", "{refused}");
}

#[test]
fn desktop_parts_approval_does_not_start_and_one_start_reaches_the_runtime() {
    use sonata_core::orchestration::{Assignment, Executor, Orchestration, PartsControl, Status, Task, TaskSpec};
    let h = Harness::new();
    let parent = h.create(h.input(false));
    eventually(|| !h.runtime.state().prompts.is_empty());
    let session = parent.primary_session_id.unwrap();
    let request = h.engine.session_messages(&session).unwrap().into_iter().next().unwrap();
    let task = |key: &str| TaskSpec {
        key: key.into(),
        title: key.into(),
        instructions: "Do this part".into(),
        acceptance_criteria: vec!["Checked".into()],
        executor: Executor::Bot { handle: h.worker.handle.clone() },
        depends_on: vec![],
        files: vec![],
        manual_start: true,
        retry_of: None,
    };
    let plan = Orchestration {
        id: "desktop-parts".into(),
        project_id: "default".into(),
        session_id: session,
        request_message_id: request.id,
        title: "Parts".into(),
        goal: "Two parts".into(),
        revision: 1,
        status: Status::Active,
        control: Some(PartsControl::new(false)),
        tasks: vec![
            Task::new(task("first"), Assignment::Bot { bot_id: h.worker.id.clone() }),
            Task::new(task("second"), Assignment::Bot { bot_id: h.worker.id.clone() }),
        ],
        final_message_id: None,
        final_report: None,
        final_files: vec![],
        final_receipts: vec![],
        created_at: "2026-12-10".into(),
        ended_at: None,
    };
    h.store().create_orchestration(&plan, "desktop-parts", "desktop-parts").unwrap();
    let approved = h
        .invoke(
            "control_parts",
            json!({"projectId":"default","runId":plan.id,"revision":plan.revision,"action":{"kind":"approve_plan"}}),
        )
        .unwrap();
    assert!(approved["tasks"].as_array().unwrap().iter().all(|task| task["state"] == "waiting"));
    let started = h.invoke("control_parts", json!({"projectId":"default","runId":plan.id,"revision":approved["revision"],"action":{"kind":"start","mode":"one"}})).unwrap();
    assert_eq!(started["tasks"][0]["state"], "running");
    assert_eq!(started["tasks"][1]["state"], "waiting");
    eventually(|| h.runtime.state().prompts.len() >= 2);
}
