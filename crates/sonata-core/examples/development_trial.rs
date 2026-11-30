//! Opt-in live receipt trial. Never uses the normal Sonata database or a remote.
use sonata_core::{
    engine::{Engine, EngineConfig},
    model::*,
    orchestration::*,
    paths::AppPaths,
    runtime::herdr::HerdrRuntime,
    store::Store,
};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

fn git(worktree: &Path, args: &[&str]) -> String {
    let output = std::process::Command::new("git").args(args).current_dir(worktree).output().expect("git");
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap().trim().into()
}
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let worktree = std::fs::canonicalize(std::env::args().nth(1).expect("worktree argument"))?;
    let paths = AppPaths::from_env_or_default();
    assert!(
        paths.data_dir.starts_with("/private/tmp/sonata-flow-qa/")
            && paths.bots_root.starts_with("/private/tmp/sonata-flow-qa/"),
        "Set isolated SONATA_DATA_DIR and SONATA_BOTS_ROOT"
    );
    assert!(!paths.db_path().exists(), "Use a fresh run directory");
    for path in [&paths.data_dir, &paths.bots_root] {
        assert!(
            path.components().all(|c| !matches!(c, std::path::Component::ParentDir)),
            "No parent traversal in isolated paths"
        );
        assert!(!path.exists() || path.read_dir()?.next().is_none(), "Use empty isolated directories");
    }
    paths.ensure()?;
    let isolation_root = std::fs::canonicalize("/private/tmp/sonata-flow-qa")?;
    for path in [&paths.data_dir, &paths.bots_root] {
        assert!(path.canonicalize()?.starts_with(&isolation_root), "No symlinks outside isolation root");
    }
    let _lock = paths.lock()?;
    let branch = git(&worktree, &["branch", "--show-current"]);
    assert!(branch.starts_with("qa/flow-delivery-"), "Use an authorized local QA branch");
    let head = git(&worktree, &["rev-parse", "HEAD"]);
    let original = std::fs::canonicalize(worktree.join(git(&worktree, &["rev-parse", "--git-common-dir"])))?
        .parent()
        .unwrap()
        .to_path_buf();
    let sbot = PathBuf::from(std::env::var("SONATA_TRIAL_SBOT_DIR")?);
    let runtime = HerdrRuntime::new(PathBuf::from(std::env::var("SONATA_HERDR_BIN")?), paths.herdr_session());
    let engine = Engine::new(
        Store::open(&paths.db_path())?,
        runtime,
        EngineConfig {
            paths: paths.clone(),
            sbot_dir: sbot,
            fallback_lines: 200,
            turn_start_grace: Some(Duration::from_secs(10)),
        },
    );
    let events = engine.run_event_loop();
    let watchdog = engine.run_watchdog(Duration::from_secs(5));
    let result = async {
    sonata_core::bridge::serve(&paths.bridge_socket(), engine.clone())?;
    let project = engine.create_project(ProjectInput {
        name: "Delivery Notes early trial".into(),
        default_directory: Some(worktree.display().to_string()),
        default_provider: Provider::Codex,
    })?;
    let engine = engine.for_project(&project.id)?;
    let evidence = paths.data_dir.parent().unwrap().join("evidence");
    std::fs::create_dir(&evidence)?;
    let spec = worktree.join(".sonata/specs/delivery-notes.md");
    let spec_hash = sonata_core::attachments::hash_file(&spec)?;
    let context = format!("Original repository: {}\nWorking worktree: {}\nBranch: {branch}\nBase/head before trial: {head}\nEvidence directory: {}\nSpec: {}\nLaunch spec SHA-256: {spec_hash}\nWork only in the named worktree; preserve the main checkout. This is a local-only test. Never push, create a remote, open a PR/MR, or merge.", original.display(), worktree.display(), evidence.display(), spec.display());
    let reviewer = engine.create_bot(NewBot {display_name: "Impl reviewer".into(), color: "#834bbf".into(), provider: Provider::Claude, model: None, skill_ids: vec![], instructions: format!("Independent reviewer. {context}\nRead the receipt contract in docs/development/receipt-contract.md. Do not change implementation files. Run the fixture's test command, record actual exit code and output, and submit a JSON review_change receipt using sbot result --receipt PATH --file SPEC --file LOG. Use scope_key early:delivery-notes and review_round 1. Report findings honestly; changes_needed is a valid completed review. Include notes:R1 coverage. Never claim browser QA; it is outside this early trial.")})?;
    let workflow = engine.create_workflow(NewWorkflow {name: "Dev: Review change".into(), when_to_use: "Review the local Delivery Notes candidate".into(), def: WorkflowDef {version: 1, start: Some("review".into()), start_pos: None, done_pos: None, steps: vec![Step {id: "review".into(), name: "Review".into(), bot_id: reviewer.id, instructions: format!("{context}\nReview fixtures/delivery-notes and run node --test fixtures/delivery-notes/notes.test.js. Save log and receipt in the evidence directory. Report the actual tracked and dirty state of the candidate. Attach the spec and test log when submitting your receipt."), pos: None, automatic_child_review: false, arrows: vec![Arrow {to: DONE.into(), outcome: None}]}]}})?;
    let master = engine.master_id()?.unwrap();
    let prompt = format!("{context}\nYou are the Codex parent in an explicitly authorized local integration trial. A single Review-change child is created by the harness. Do not create duplicate tasks. On its completion use sbot orchestration show, inspect the engine-recorded receipt and copied artifacts, verify their hashes and candidate paths/branch/head, and submit an existing orchestration reviews decision with a concrete explanation. Accept a correctly evidenced review execution even if it reports changes_needed; distinguish this from approving code. Reject malformed/mismatched evidence. Then finish the orchestration with a concise trial report. No implementation, publishing, user question, or new approval is needed for this already authorized test.");
    let (parent, message) = engine.start_session_with_message(&master, &prompt, &[])?;
    let run = engine.start_orchestration(
        &parent.id,
        &message.id,
        "early-review",
        Plan {
            title: "Early receipt trial".into(),
            goal: prompt,
            tasks: vec![TaskSpec {
                key: "review_early_r1".into(),
                title: "Review Delivery Notes".into(),
                instructions: context,
                acceptance_criteria: vec![
                    "notes:R1 has actual test evidence and an engine-recorded receipt bound to this candidate".into(),
                ],
                executor: Executor::Workflow { name: workflow.name },
                depends_on: vec![],
                files: vec![spec.display().to_string()],
                manual_start: false,
            }],
        },
    )?;
    println!("run={} project={} data={}", run.id, project.id, paths.data_dir.display());
    let deadline = tokio::time::Instant::now() + Duration::from_secs(900);
    loop {
        tokio::time::sleep(Duration::from_secs(5)).await;
        let view = engine.orchestration_view(&run.id)?;
        std::fs::write(paths.data_dir.join("trial-state.json"), serde_json::to_vec_pretty(&view)?)?;
        if view.run.status != Status::Active {
            println!(
                "status={:?} children={:?}",
                view.run.status,
                view.run.tasks.iter().map(|t| t.state).collect::<Vec<_>>()
            );
            let passed = view.run.status == Status::Completed
                && view.run.tasks.len() == 1
                && view.run.tasks.iter().all(|t| t.state == TaskState::Succeeded && t.review.is_some()
                    && t.receipts.len() == 1 && t.receipts.iter().all(|r| {
                        let c = &r.report.candidate;
                        c.repository == original.display().to_string() && c.worktree == worktree.display().to_string()
                            && c.branch == branch && c.base_sha == head && c.head_sha == head
                            && r.report.stage == bridge_proto::receipt::Stage::ReviewChange
                            && r.report.scope_key.as_deref() == Some("early:delivery-notes")
                            && r.report.review_round == Some(1)
                    }));
            if !passed {
                return Err::<(), Box<dyn std::error::Error>>("Trial did not produce an accepted receipt".into());
            }
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("Trial timed out; inspect isolated database and logs".into());
        }
    }
    }.await;
    engine.shutdown().await;
    events.abort();
    watchdog.abort();
    result
}
