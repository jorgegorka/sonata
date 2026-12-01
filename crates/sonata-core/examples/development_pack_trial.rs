//! Opt-in local pack trial with real providers and isolated Sonata state.
//! Requires already authorized source review; never grants publication authority.
use bridge_proto::receipt::{Stage, Verdict};
use sonata_core::{
    engine::{Engine, EngineConfig, ImportMode, ImportOutcome, ImportProvider, ImportProviders},
    model::*,
    orchestration::TaskState,
    paths::AppPaths,
    runtime::herdr::HerdrRuntime,
    store::Store,
};
use std::{path::PathBuf, time::Duration};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let repository = std::fs::canonicalize(std::env::args().nth(1).expect("original repository"))?;
    let bundle = std::fs::canonicalize(std::env::args().nth(2).expect("reviewed development bundle"))?;
    let candidate = std::env::args().nth(3).expect("reviewed full commit SHA");
    assert!(candidate.len() == 40 && candidate.bytes().all(|b| b.is_ascii_hexdigit()));
    let paths = AppPaths::from_env_or_default();
    for path in [&paths.data_dir, &paths.bots_root] {
        assert!(
            path.starts_with("/private/tmp/sonata-flow-qa/")
                && path.components().all(|c| !matches!(c, std::path::Component::ParentDir))
        );
        assert!(!path.exists() || path.read_dir()?.next().is_none(), "Use fresh isolated roots");
    }
    paths.ensure()?;
    let isolation = std::fs::canonicalize("/private/tmp/sonata-flow-qa")?;
    for path in [&paths.data_dir, &paths.bots_root] {
        assert!(path.canonicalize()?.starts_with(&isolation));
    }
    let _lock = paths.lock()?;
    let root = paths.data_dir.parent().unwrap();
    let evidence = root.join("evidence");
    std::fs::create_dir(&evidence)?;
    let tree = repository.join(".worktrees/flow-delivery-final");
    assert!(!tree.exists(), "The coordinator must create the authorized new QA worktree");
    let runtime = HerdrRuntime::new(PathBuf::from(std::env::var("SONATA_HERDR_BIN")?), paths.herdr_session());
    let engine = Engine::new(
        Store::open(&paths.db_path())?,
        runtime,
        EngineConfig {
            paths: paths.clone(),
            sbot_dir: PathBuf::from(std::env::var("SONATA_TRIAL_SBOT_DIR")?),
            fallback_lines: 200,
            turn_start_grace: Some(Duration::from_secs(10)),
        },
    );
    let events = engine.run_event_loop();
    let watchdog = engine.run_watchdog(Duration::from_secs(5));
    let trial = async {
        sonata_core::bridge::serve(&paths.bridge_socket(), engine.clone())?;
        let project = engine.create_project(ProjectInput {
            name: "Development pack final trial".into(),
            default_directory: Some(repository.display().to_string()),
            default_provider: Provider::Codex,
        })?;
        let scoped = engine.for_project(&project.id)?;
        let file = sonata_core::config_file::read_file(&bundle)?.0;
        let providers: ImportProviders = file
            .bots
            .iter()
            .map(|b| {
                (
                    b.handle.clone(),
                    ImportProvider {
                        provider: if matches!(b.handle.as_str(), "dev-writer" | "dev-coordinator") {
                            Provider::Codex
                        } else {
                            Provider::Claude
                        },
                        model: None,
                    },
                )
            })
            .collect();
        let preview = scoped.preview_config_import_with_providers(&bundle, &providers)?;
        let ImportOutcome::Done { report } =
            scoped.import_config_with_providers(&bundle, ImportMode::AddNew, &preview.token, &providers)?
        else {
            return Err::<(), Box<dyn std::error::Error>>("Import changed".into());
        };
        if report.error.is_some() {
            return Err(format!("Import failed: {report:?}").into());
        }
        let state = root.join("coordinator-state.json");
        let config = root.join("batch-config.json");
        std::fs::write(
            &config,
            serde_json::to_vec_pretty(&serde_json::json!({
                "batch_id":"delivery-notes-final", "title":"Delivery Notes pack trial", "goal":"Verify the existing Delivery Notes candidate through the imported development pack",
                "repository":repository,"worktree":tree,"branch":"qa/flow-delivery-final","base_ref":candidate,
                "evidence_dir":evidence,"test_environment":"Local Delivery Notes fixture; Node domain tests. Browser checks require actual configured browser tools; report blocked if absent.",
                "output_paths":[root.join("test-output")],"commit_authorized":true,"qa_required":true,"publication":null
            }))?,
        )?;
        let prompt = format!(
            r#"Run the already-authorized local development-pack integration trial. Use the imported dev-delivery skill and its coordinator helper. Read the helper --help and references/coordinator.md.
Batch config: {config}
Durable state: {state}
Evidence directory: {evidence}
The original project folder is {repository}; helper init MUST create {tree} on qa/flow-delivery-final at {candidate}. Every child must work there. Preserve the original checkout. Never push, create remotes/repositories/PRs/MRs, merge, release, install tools, or change provider credentials/configuration.
This is a verification trial of an existing implementation, not a request for new product work. The current committed .sonata/specs/delivery-notes.md is the approved fixture spec. Record approve delivery-notes --unreviewed with this explicit authorized trial as its authority; no product decision is open.
Run a real qa_probe for Node test capability (actual node --version and domain test invocation with attached logs). This probe establishes Node capability only, not browser availability. If it fails, report the actual blocker; do not claim success.
Then dispatch one Implement change child key fixture-validation, assigned delivery-notes:R1, to inspect the existing fixture and run its tests. No code/spec changes are needed or authorized for this trial. Return an implement_change receipt with actual test evidence. Accept only verified evidence.
Dispatch Review change for scope fixture-validation, round 1, to the configured independent Claude reviewer. Inspect the code and test evidence, accept the honest review execution. If it finds changes needed, stop with the findings instead of editing the fixture or spending more review rounds.
Finally dispatch Verify completion covering delivery-notes:R1,R2,R3. The QA bot must attempt its actual configured browser capability and perform the real interactions if available. Do not install tools or substitute HTTP/unit tests for browser acceptance. Missing browser capability must produce a blocked receipt. This negative outcome is useful trial evidence; reject the blocked execution with an explanation and finish with a blocked deliver_batch receipt. A successful final report requires helper ready to pass first. Never fabricate a passed browser result. Do not retry a missing browser setup.
Every receipt uses the canonical helper context, engine-attached spec and local evidence. Keep reports/receipts outside the worktree. End after all children resolve with an orchestration finish report and deliver_batch receipt explicitly distinguishing passed engine/review checks from any unavailable browser check. No user clarification is needed for this already-defined local test. The root assistant separately validates browser and native UI; do not claim those checks as your own."#,
            config = config.display(),
            state = state.display(),
            evidence = evidence.display(),
            repository = repository.display(),
            tree = tree.display()
        );
        let flow = scoped
            .list_workflows()?
            .into_iter()
            .find(|w| w.name == "Dev: Deliver batch")
            .ok_or("Imported coordinator workflow missing")?;
        let session = scoped.start_workflow(&flow.id, &prompt, &[config.display().to_string()])?;
        scoped.pump_session(&session.id).await;
        println!("project={} session={} data={}", project.id, session.id, paths.data_dir.display());
        let timeout = std::env::var("SONATA_TRIAL_TIMEOUT_SECONDS").unwrap_or_else(|_| "3600".into()).parse::<u64>()?;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout);
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            let items = scoped.list_work_items().await?;
            let runs = scoped.list_orchestrations()?;
            std::fs::write(
                root.join("trial-state.json"),
                serde_json::to_vec_pretty(&serde_json::json!({"items":items,"runs":runs}))?,
            )?;
            let item = items.iter().find(|w| w.primary_session_id.as_deref() == Some(&session.id));
            if let Some(id) = item.and_then(|w| w.result_message_id.as_deref()) {
                let records = scoped.receipt_records(id)?;
                std::fs::write(root.join("final-receipts.json"), serde_json::to_vec_pretty(&records)?)?;
                let final_receipt =
                    records.iter().find(|r| r.report.stage == Stage::DeliverBatch).ok_or("Final receipt missing")?;
                let tasks: Vec<_> = runs.iter().flat_map(|r| &r.run.tasks).collect();
                if tasks.iter().any(|t| !t.state.terminal()) {
                    return Err("Unresolved child at final completion".into());
                }
                if tasks.iter().any(|t| {
                    t.state == TaskState::Succeeded
                        && t.receipts.iter().any(|r| matches!(r.report.verdict, Verdict::Blocked | Verdict::Failed))
                }) {
                    return Err("A blocked/failed receipt was accepted as a successful execution".into());
                }
                if !tasks.iter().any(|t| {
                    t.state == TaskState::Succeeded
                        && t.receipts
                            .iter()
                            .any(|r| r.report.stage == Stage::QaProbe && r.report.verdict == Verdict::Passed)
                }) {
                    return Err("No accepted actual capability probe".into());
                }
                if !tasks.iter().any(|t| {
                    t.state == TaskState::Succeeded
                        && t.receipts
                            .iter()
                            .any(|r| r.report.stage == Stage::ReviewChange && r.report.verdict == Verdict::Passed)
                }) {
                    return Err("No accepted independent approval of the fixture candidate".into());
                }
                let verification = tasks
                    .iter()
                    .rev()
                    .find(|t| t.receipts.iter().any(|r| r.report.stage == Stage::VerifyCompletion))
                    .ok_or("Final verification missing")?;
                let verdict = verification
                    .receipts
                    .iter()
                    .find(|r| r.report.stage == Stage::VerifyCompletion)
                    .ok_or("Verification receipt missing")?
                    .report
                    .verdict;
                match verdict {
                    Verdict::Blocked
                        if verification.state == TaskState::Failed
                            && final_receipt.report.verdict == Verdict::Blocked =>
                    {
                        ()
                    }
                    Verdict::Passed
                        if verification.state == TaskState::Succeeded
                            && final_receipt.report.verdict == Verdict::Passed =>
                    {
                        ()
                    }
                    _ => return Err("Final execution/receipt decisions disagree".into()),
                }
                let check = std::process::Command::new("python3")
                    .arg("-c")
                    .arg(
                        r#"
import json,sys
sys.path.insert(0, sys.argv[1])
from coordinator import Coordinator
co = Coordinator(sys.argv[2])
identity = co.identity()
assert identity['head_sha'] == sys.argv[3] == co.state['head_sha'], 'Trial changed the pinned candidate'
print(json.dumps({'original_checkout_unchanged': True, 'candidate': identity}, indent=2))
"#,
                    )
                    .arg(bundle.parent().ok_or("Bundle directory missing")?.join("skills/dev-delivery/scripts"))
                    .arg(&state)
                    .arg(&candidate)
                    .output()?;
                std::fs::write(root.join("candidate-verification.json"), &check.stdout)?;
                if !check.status.success() {
                    return Err(
                        format!("Candidate verification failed: {}", String::from_utf8_lossy(&check.stderr)).into()
                    );
                }
                println!("Trial assertions passed; final acceptance verdict: {verdict:?}. See final-receipts.json.");
                return Ok(());
            }
            if tokio::time::Instant::now() >= deadline {
                return Err("Trial timed out; inspect isolated logs/state".into());
            }
        }
    };
    let result = tokio::select! {
        result = trial => result,
        signal = tokio::signal::ctrl_c() => {
            Err(match signal {
                Ok(()) => "Trial interrupted; shutting down isolated agents".into(),
                Err(error) => format!("Could not listen for interruption: {error}").into(),
            })
        }
    };
    engine.shutdown().await;
    events.abort();
    watchdog.abort();
    result
}
