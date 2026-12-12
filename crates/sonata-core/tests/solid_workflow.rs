//! Optional end-to-end handoff from scripts/ui-bench/persistence.mjs.
//! Exercise the real saved definition with a deterministic provider and no external processes.
mod support;

use sonata_core::engine::{processes::FakeProcesses, Engine, EngineConfig};
use sonata_core::model::RunStatus;
use sonata_core::paths::AppPaths;
use sonata_core::runtime::fake::FakeRuntime;
use sonata_core::store::Store;
use support::*;

#[tokio::test]
#[ignore = "requires a disposable profile seeded by the Tauri editor probe"]
async fn execute_saved_workflow() {
    let dir = std::path::PathBuf::from(std::env::var_os("SONATA_PROBE_ROOT").unwrap()).canonicalize().unwrap();
    assert_eq!(dir.parent().unwrap(), std::env::temp_dir().canonicalize().unwrap());
    assert!(dir.file_name().unwrap().to_str().unwrap().starts_with("sonata-flow-"));
    let paths = AppPaths::new(dir.join("data"), dir.join("bots"));
    assert!(paths.db_path().is_file() && dir.join("read.json").is_file());
    let rt = FakeRuntime::new();
    let engine = Engine::new(
        Store::open(&paths.db_path()).unwrap(),
        rt.clone(),
        EngineConfig { paths: paths.clone(), sbot_dir: dir.join("bin"), fallback_lines: 200, turn_start_grace: None },
    );
    engine.set_process_table(FakeProcesses::new());
    engine.set_forge_resolver(no_forge());
    let saved = engine.list_workflows().unwrap().into_iter().find(|w| w.name == "Offline migration probe").unwrap();
    assert_eq!(saved.def.steps[0].name, "Edited step");
    assert!(engine.paused().unwrap());
    engine.set_paused(false).await.unwrap();
    let session = engine.start_workflow(&saved.id, "Verify reopened definition", &[]).unwrap();
    settle().await;
    let mark = engine.session_messages(&session.id).unwrap().remove(0).workflow_mark.unwrap();
    let pane = rt.state().pane_of(&agent(&session)).unwrap();
    let response = engine.handle_bridge(result(&pane, "Isolated completion")).await;
    assert!(response.ok, "{response:?}");
    settle().await;
    engine.set_paused(true).await.unwrap();
    let store = Store::open(&paths.db_path()).unwrap();
    let run = store.get_run(&mark.run_id).unwrap().unwrap();
    assert_eq!(run.def, saved.def);
    assert_eq!(run.status, RunStatus::Finished);
    assert!(run.ended_at.is_some());
    assert_eq!(store.run_visits(&run.id).unwrap().len(), 1);
    std::fs::write(
        dir.join("execution.json"),
        serde_json::to_string(&serde_json::json!({"session":session.id,"run":run.id})).unwrap(),
    )
    .unwrap();
}
