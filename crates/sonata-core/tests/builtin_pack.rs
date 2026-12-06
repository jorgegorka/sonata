mod support;
use std::path::Path;

use serde_json::json;
use sonata_core::engine::{
    BuiltinPack, BuiltinPackOutcome, BuiltinPackPreview, Engine, ImportMode, ImportOutcome, ImportProvider,
    ImportProviders, ItemKind, ItemStatus,
};
use sonata_core::model::*;
use sonata_core::orchestration::{Assignment, Executor};
use sonata_core::work_items::{NewWorkItem, WorkItem};
use sonata_core::CoreError;
use support::*;

const PACK: BuiltinPack = BuiltinPack::DevelopmentDelivery;
/// The Development pack as Sonata 1.0.17 installed it: a coordinator, its script and eight stage workflows.
const OLD_PACK: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/development-1.0.17.sonata.yaml");
/// The workflows of the 1.0.17 pack, which the pack no longer has.
const RETIRED: [&str; 8] = [
    "Dev: Break down spec",
    "Dev: Define spec",
    "Dev: Deliver batch",
    "Dev: Implement change",
    "Dev: Prepare PR",
    "Dev: Review change",
    "Dev: Review spec",
    "Dev: Verify completion",
];
const ROUTES: [&str; 4] = ["Dev: Feature", "Dev: Fix a defect", "Dev: Large feature", "Dev: Quick fix"];

/// Every helper, skill and workflow of the pack is installed as the pack has it.
fn complete(preview: &BuiltinPackPreview) -> bool {
    let p = &preview.preview;
    p.bots.iter().chain(&p.skills).chain(&p.workflows).all(|i| i.status == ItemStatus::Unchanged)
}

fn install(engine: &Engine) {
    let providers = ImportProviders::new();
    let preview = engine.preview_builtin_pack(PACK, &providers).unwrap();
    let BuiltinPackOutcome::Done { report, preview } =
        engine.install_builtin_pack(PACK, &providers, ImportMode::AddNew, &preview.preview.token).unwrap()
    else {
        panic!("unexpected stale preview")
    };
    assert!(report.error.is_none(), "{report:?}");
    assert!(complete(&preview), "{preview:?}");
    let feature = engine.list_workflows().unwrap().into_iter().find(|w| w.name == "Dev: Feature").unwrap();
    assert_eq!(preview.workflow_id, Some(feature.id), "Start a development task opens Dev: Feature");
}

/// The providers 1.0.17's installer suggested for its helpers.
fn old_providers() -> ImportProviders {
    let pick = |provider| ImportProvider { provider, model: None };
    ImportProviders::from([
        ("dev-writer".into(), pick(Provider::Codex)),
        ("dev-reviewer".into(), pick(Provider::Claude)),
        ("dev-qa".into(), pick(Provider::Claude)),
        ("dev-coordinator".into(), pick(Provider::Codex)),
    ])
}

/// Installs the Development pack in `engine`'s project as 1.0.17 had it.
fn install_old_pack(engine: &Engine) {
    let path = Path::new(OLD_PACK);
    let preview = engine.preview_config_import_with_providers(path, &old_providers()).unwrap();
    let ImportOutcome::Done { report } =
        engine.import_config_with_providers(path, ImportMode::AddNew, &preview.token, &old_providers()).unwrap()
    else {
        panic!("unexpected stale preview")
    };
    assert!(report.error.is_none(), "{report:?}");
}

/// A root task that runs the workflow `name`; one that is not `started` waits to be started.
fn task_running(engine: &Engine, name: &str, title: &str, started: bool) -> WorkItem {
    engine
        .create_work_item(NewWorkItem {
            parent_id: None,
            title: title.into(),
            instructions: format!("{title}, please."),
            executor: Executor::Workflow { name: name.into() },
            manual_start: !started,
            depends_on: vec![],
            files: vec![],
            review_depth: Default::default(),
        })
        .unwrap()
}

fn workflow_names(engine: &Engine) -> Vec<String> {
    sorted(engine.list_workflows().unwrap().into_iter().map(|w| w.name).collect())
}

async fn handles(engine: &Engine) -> Vec<String> {
    sorted(engine.list_bots().await.unwrap().into_iter().map(|b| b.bot.handle).collect())
}

fn another_project(engine: &Engine, name: &str) -> (Engine, tempfile::TempDir) {
    let directory = tempfile::tempdir().unwrap();
    let project = engine
        .create_project(ProjectInput {
            name: name.into(),
            default_directory: Some(directory.path().display().to_string()),
            default_provider: Provider::Codex,
        })
        .unwrap();
    (engine.for_project(&project.id).unwrap(), directory)
}

#[tokio::test]
async fn fresh_install_is_complete_without_a_file_and_reinstall_is_a_noop() {
    let h = harness();
    h.engine.finish_setup(None).unwrap();
    let master = h.engine.master_bot().unwrap();
    let preview = h.engine.preview_builtin_pack(PACK, &ImportProviders::new()).unwrap();
    assert_eq!((preview.preview.bots.len(), preview.preview.workflows.len(), preview.preview.skills.len()), (3, 4, 1));
    assert!(preview.changes.is_empty() && preview.workflow_id.is_none());
    for helper in &preview.preview.providers {
        assert_eq!(helper.provider.as_deref(), Some(if helper.handle == "dev-writer" { "codex" } else { "claude" }));
    }
    // Previewing/cancelling does not install anything.
    assert_eq!(h.engine.list_bots().await.unwrap().len(), 1);
    assert!(h.engine.list_workflows().unwrap().is_empty());
    install(&h.engine);
    assert_eq!(h.engine.master_bot().unwrap(), master);
    assert_eq!(h.engine.list_bots().await.unwrap().len(), 4);
    for name in ["SKILL.md", "assets/spec.md", "references/receipts.md", "NOTICE", "FLOW-NEXT-LICENSE"] {
        assert!(h.paths.skills_dir().join("dev-delivery").join(name).is_file());
    }
    assert!(!h.paths.skills_dir().join("dev-delivery/scripts").exists());
    let preview = h.engine.preview_builtin_pack(PACK, &ImportProviders::new()).unwrap();
    let BuiltinPackOutcome::Done { report, .. } = h
        .engine
        .install_builtin_pack(PACK, &ImportProviders::new(), ImportMode::AddNew, &preview.preview.token)
        .unwrap()
    else {
        panic!()
    };
    assert!(report.written.is_empty() && report.backup.is_none());
    assert_eq!(h.engine.list_bots().await.unwrap().len(), 4);
}

#[tokio::test]
async fn provider_choices_survive_reopening_and_changed_choices_need_a_new_preview() {
    let h = harness();
    let providers = ImportProviders::from([(
        "dev-writer".into(),
        ImportProvider { provider: Provider::Opencode, model: Some("openai/gpt-custom".into()) },
    )]);
    let stale = h.engine.preview_builtin_pack(PACK, &ImportProviders::new()).unwrap();
    assert!(matches!(
        h.engine.install_builtin_pack(PACK, &providers, ImportMode::AddNew, &stale.preview.token).unwrap(),
        BuiltinPackOutcome::Changed { .. }
    ));
    let preview = h.engine.preview_builtin_pack(PACK, &providers).unwrap();
    let result = h.engine.install_builtin_pack(PACK, &providers, ImportMode::AddNew, &preview.preview.token).unwrap();
    assert!(matches!(result, BuiltinPackOutcome::Done { preview, .. } if complete(&preview)));
    let reopened = h.engine.preview_builtin_pack(PACK, &ImportProviders::new()).unwrap();
    let writer = reopened.preview.providers.iter().find(|p| p.handle == "dev-writer").unwrap();
    assert_eq!(writer.provider.as_deref(), Some("opencode"));
    assert_eq!(writer.model.as_deref(), Some("openai/gpt-custom"));
    assert!(complete(&reopened));
}

#[test]
fn edited_files_require_explicit_replacement_and_exact_content_confirmation() {
    let h = harness();
    install(&h.engine);
    let path = h.paths.skills_dir().join("dev-delivery/references/receipts.md");
    std::fs::write(&path, "First local edit").unwrap();
    let first = h.engine.preview_builtin_pack(PACK, &ImportProviders::new()).unwrap();
    assert!(!first.preview.can_add_new && first.preview.can_replace);
    assert_eq!(first.changes[0].changed_files, ["references/receipts.md"]);
    assert!(h
        .engine
        .install_builtin_pack(PACK, &ImportProviders::new(), ImportMode::AddNew, &first.preview.token)
        .is_err());
    std::fs::write(&path, "Second local edit").unwrap();
    let BuiltinPackOutcome::Changed { preview } = h
        .engine
        .install_builtin_pack(PACK, &ImportProviders::new(), ImportMode::AddAndReplace, &first.preview.token)
        .unwrap()
    else {
        panic!("stale replacement was applied")
    };
    assert_ne!(preview.preview.token, first.preview.token);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "Second local edit");
    let BuiltinPackOutcome::Done { report, preview } = h
        .engine
        .install_builtin_pack(PACK, &ImportProviders::new(), ImportMode::AddAndReplace, &preview.preview.token)
        .unwrap()
    else {
        panic!()
    };
    let backup = report.backup.unwrap().kept_at.unwrap();
    let file = sonata_core::config_file::read_file(std::path::Path::new(&backup)).unwrap().0;
    assert_eq!(
        file.skills[0].files.iter().find(|f| f.path == "references/receipts.md").unwrap().text.as_deref(),
        Some("Second local edit")
    );
    assert!(complete(&preview));
}

#[tokio::test]
async fn shared_skill_impact_and_project_identity_are_part_of_the_confirmation() {
    let h = harness();
    h.engine.finish_setup(None).unwrap();
    install(&h.engine);
    let path = h.paths.skills_dir().join("dev-delivery/references/receipts.md");
    std::fs::write(&path, "Local change").unwrap();
    let before = h.engine.preview_builtin_pack(PACK, &ImportProviders::new()).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let project = h
        .engine
        .create_project(ProjectInput {
            name: "Another project".into(),
            default_directory: Some(directory.path().display().to_string()),
            default_provider: Provider::Codex,
        })
        .unwrap();
    let other = h.engine.for_project(&project.id).unwrap();
    let skill = h.engine.list_skills().unwrap().into_iter().find(|s| s.skill.slug == "dev-delivery").unwrap().skill;
    other.create_bot(NewBot { skill_ids: vec![skill.id], ..claude_bot("Reader") }).unwrap();
    let BuiltinPackOutcome::Changed { preview } = h
        .engine
        .install_builtin_pack(PACK, &ImportProviders::new(), ImportMode::AddAndReplace, &before.preview.token)
        .unwrap()
    else {
        panic!()
    };
    assert!(preview.changes[0].affected_projects.contains(&"Another project".to_string()));
    assert!(matches!(
        other
            .install_builtin_pack(PACK, &ImportProviders::new(), ImportMode::AddAndReplace, &preview.preview.token)
            .unwrap(),
        BuiltinPackOutcome::Changed { .. }
    ));
    assert!(other.list_workflows().unwrap().is_empty());
    assert_eq!(other.list_bots().await.unwrap().len(), 2);
}

#[test]
fn missing_route_is_repaired_and_changed_workflow_is_previewed() {
    let h = harness();
    install(&h.engine);
    let workflow = h.engine.list_workflows().unwrap().into_iter().find(|w| w.name == "Dev: Quick fix").unwrap();
    h.engine.delete_workflow(&workflow.id).unwrap();
    assert!(!complete(&h.engine.preview_builtin_pack(PACK, &ImportProviders::new()).unwrap()));
    install(&h.engine);
    let workflow = h.engine.list_workflows().unwrap().remove(0);
    let mut def = workflow.def;
    def.steps[0].instructions.push_str("\nCustom instruction");
    h.engine
        .update_workflow(
            &workflow.id,
            NewWorkflow { name: workflow.name.clone(), when_to_use: workflow.when_to_use, def },
        )
        .unwrap();
    let preview = h.engine.preview_builtin_pack(PACK, &ImportProviders::new()).unwrap();
    assert!(preview
        .changes
        .iter()
        .any(|c| c.kind == ItemKind::Workflow && c.name == workflow.name && c.changed_fields == ["def"]));
}

#[test]
fn partial_write_failure_reports_progress_and_retries_without_duplicates() {
    let h = harness_after(|_| {});
    let conn = rusqlite::Connection::open(h.paths.db_path()).unwrap();
    conn.execute_batch("CREATE TRIGGER reject_workflows BEFORE INSERT ON workflows BEGIN SELECT RAISE(ABORT, 'simulated failure'); END;").unwrap();
    let preview = h.engine.preview_builtin_pack(PACK, &ImportProviders::new()).unwrap();
    let BuiltinPackOutcome::Done { report, preview } = h
        .engine
        .install_builtin_pack(PACK, &ImportProviders::new(), ImportMode::AddNew, &preview.preview.token)
        .unwrap()
    else {
        panic!()
    };
    assert!(report.error.is_some());
    assert_eq!(report.written.len(), 4); // Skill and three helpers persisted before the failed workflow.
    assert!(!complete(&preview));
    conn.execute_batch("DROP TRIGGER reject_workflows;").unwrap();
    install(&h.engine);
    let file = h.engine.export_config().unwrap();
    assert_eq!((file.bots.len(), file.workflows.len()), (3, 4));
}

#[tokio::test]
async fn a_master_handle_collision_keeps_its_identity_and_reuses_the_mapped_helper() {
    let h = harness_after(|store| {
        let bot = store.insert_bot(&claude_bot("Dev Writer"), "dev-writer").unwrap();
        store.set_setting("sonata_master", &bot.id).unwrap();
    });
    let master = h.engine.master_bot().unwrap();
    install(&h.engine);
    let helper = h.engine.list_bots().await.unwrap().into_iter().find(|b| b.bot.handle == "dev-writer-2").unwrap();
    install(&h.engine);
    assert_eq!(h.engine.master_bot().unwrap(), master);
    assert_eq!(handles(&h.engine).await, ["dev-qa", "dev-reviewer", "dev-writer", "dev-writer-2"]);
    // The routes' steps name no bot, so the reinstall knows the helper from what the install recorded.
    let preview = h.engine.preview_builtin_pack(PACK, &ImportProviders::new()).unwrap();
    let writer = preview.preview.bots.iter().find(|b| b.target == "dev-writer-2").unwrap();
    assert_eq!(writer.status, ItemStatus::Unchanged);
    let same = h.engine.list_bots().await.unwrap().into_iter().find(|b| b.bot.handle == "dev-writer-2").unwrap();
    assert_eq!(same.bot.id, helper.bot.id);
}

#[tokio::test]
async fn a_helper_1_0_17_renamed_around_master_is_updated_in_place_and_stays_the_helper() {
    let h = harness_after(|store| {
        let bot = store.insert_bot(&claude_bot("Dev Writer"), "dev-writer").unwrap();
        store.set_setting("sonata_master", &bot.id).unwrap();
    });
    install_old_pack(&h.engine);
    let helper = h.engine.list_bots().await.unwrap().into_iter().find(|b| b.bot.handle == "dev-writer-2").unwrap();
    let preview = h.engine.preview_builtin_pack(PACK, &ImportProviders::new()).unwrap();
    let writer = preview.preview.bots.iter().find(|b| b.target == "dev-writer-2").unwrap();
    assert_eq!(writer.status, ItemStatus::Different, "the stage workflows 1.0.17 installed name the helper");
    let BuiltinPackOutcome::Done { report, .. } = h
        .engine
        .install_builtin_pack(PACK, &ImportProviders::new(), ImportMode::AddAndReplace, &preview.preview.token)
        .unwrap()
    else {
        panic!()
    };
    assert!(report.error.is_none(), "{report:?}");
    install(&h.engine);
    assert_eq!(
        handles(&h.engine).await,
        ["dev-coordinator", "dev-qa", "dev-reviewer", "dev-writer", "dev-writer-2"],
        "no second writer"
    );
    let updated = h.engine.list_bots().await.unwrap().into_iter().find(|b| b.bot.id == helper.bot.id).unwrap();
    assert_ne!(updated.bot.instructions, helper.bot.instructions);
}

#[tokio::test]
async fn an_update_from_1_0_17_previews_the_routes_the_removals_and_the_unfinished_old_batches() {
    let h = harness();
    h.engine.finish_setup(None).unwrap();
    install_old_pack(&h.engine);
    let running = task_running(&h.engine, "Dev: Deliver batch", "Ship the export", true);
    let waiting = task_running(&h.engine, "Dev: Review change", "Review the export", false);
    let cancelled = task_running(&h.engine, "Dev: Deliver batch", "Drop the import", false);
    h.engine.cancel_work_item(&cancelled.id).await.unwrap();
    // Skills are shared: another project that installed the old pack runs the same coordinator.
    let (other, _other_dir) = another_project(&h.engine, "Another project");
    install_old_pack(&other);
    task_running(&other, "Dev: Deliver batch", "Fix the login", false);
    // A project without the skill is not touched by the update, even with a workflow of the same name.
    let (third, _third_dir) = another_project(&h.engine, "Third project");
    let writer = third.create_bot(claude_bot("Writer")).unwrap();
    let checker = third.create_bot(codex_bot("Checker")).unwrap();
    third
        .create_workflow(NewWorkflow { name: "Dev: Deliver batch".into(), ..gated_workflow(&writer, &checker) })
        .unwrap();
    task_running(&third, "Dev: Deliver batch", "Not ours", false);

    let preview = h.engine.preview_builtin_pack(PACK, &ImportProviders::new()).unwrap();
    let skill = preview.changes.iter().find(|c| c.kind == ItemKind::Skill).unwrap();
    assert_eq!(skill.name, "dev-delivery");
    assert!(skill.changed_files.contains(&"scripts/coordinator.py".to_string()), "{skill:?}");
    assert_eq!(sorted(skill.affected_projects.clone()), ["Another project", "Default"]);
    let added: Vec<String> =
        preview.preview.workflows.iter().filter(|w| w.status == ItemStatus::New).map(|w| w.name.clone()).collect();
    assert_eq!(sorted(added), ROUTES);
    assert_eq!(sorted(preview.retired.clone()), RETIRED);
    assert_eq!(preview.unused, ["dev-coordinator"]);
    let tasks: Vec<_> = preview.old_tasks.iter().map(|t| (t.title.as_str(), t.project.as_deref())).collect();
    assert_eq!(
        tasks,
        [("Ship the export", None), ("Review the export", None), ("Fix the login", Some("Another project"))]
    );
    assert!(preview.workflow_id.is_none());
    assert!(preview.preview.can_replace, "old batches warn, they don't block the update");

    let BuiltinPackOutcome::Done { report, preview } = h
        .engine
        .install_builtin_pack(PACK, &ImportProviders::new(), ImportMode::AddAndReplace, &preview.preview.token)
        .unwrap()
    else {
        panic!()
    };
    assert!(report.error.is_none(), "{report:?}");
    assert!(complete(&preview) && preview.retired.is_empty(), "{preview:?}");
    assert_eq!(preview.old_tasks.len(), 3, "the update leaves the tasks as they are");
    let here = h.engine.for_project("default").unwrap();
    assert_eq!(workflow_names(&here), ROUTES, "exactly the 8 retired workflows went");
    let feature = here.list_workflows().unwrap().into_iter().find(|w| w.name == "Dev: Feature").unwrap();
    assert_eq!(preview.workflow_id, Some(feature.id));
    assert!(handles(&here).await.contains(&"dev-coordinator".to_string()), "its chats hold earlier deliveries");
    assert!(!h.paths.skills_dir().join("dev-delivery/scripts").exists());
    // Only this project's workflows went; the other project updates on its own.
    assert_eq!(workflow_names(&other).len(), 8);
    assert_eq!(workflow_names(&third), ["Dev: Deliver batch"]);
    // The old tasks keep what they run.
    let items = h.engine.list_work_items().await.unwrap();
    let started = items.iter().find(|w| w.id == running.id).unwrap();
    let run = h.engine.get_workflow_run(started.workflow_run_id.as_deref().unwrap()).unwrap().run;
    assert_eq!((run.name.as_str(), run.workflow_id.as_deref(), run.def.steps.len()), ("Dev: Deliver batch", None, 1));
    let pending = items.iter().find(|w| w.id == waiting.id).unwrap();
    let Assignment::Workflow { name, definition, .. } = &pending.execution.as_ref().unwrap().assignment else {
        panic!()
    };
    assert_eq!((name.as_str(), definition.steps[0].id.as_str()), ("Dev: Review change", "review_change"));
}

#[tokio::test]
async fn the_update_removes_only_the_retired_names_and_only_when_present() {
    let h = harness();
    let writer = h.engine.create_bot(claude_bot("Writer")).unwrap();
    let checker = h.engine.create_bot(codex_bot("Checker")).unwrap();
    for name in ["dev: deliver batch", "Dev: Deliver batch 2", "Dev: Review"] {
        h.engine.create_workflow(NewWorkflow { name: name.into(), ..gated_workflow(&writer, &checker) }).unwrap();
    }
    let preview = h.engine.preview_builtin_pack(PACK, &ImportProviders::new()).unwrap();
    assert!(preview.retired.is_empty() && preview.unused.is_empty() && preview.old_tasks.is_empty());
    install(&h.engine);
    assert_eq!(
        workflow_names(&h.engine),
        [
            "Dev: Deliver batch 2",
            "Dev: Feature",
            "Dev: Fix a defect",
            "Dev: Large feature",
            "Dev: Quick fix",
            "Dev: Review",
            "dev: deliver batch"
        ]
    );
}

#[tokio::test]
async fn after_the_update_a_workflow_with_a_pack_helper_as_its_bot_can_be_ticked_in_delivery_setup() {
    let h = harness();
    let repo = git_repo();
    install_old_pack(&h.engine);
    let bots = h.engine.list_bots().await.unwrap();
    let helper = |handle: &str| bots.iter().find(|b| b.bot.handle == handle).unwrap().bot.clone();
    let custom = h
        .engine
        .create_workflow(NewWorkflow {
            name: "Write and check".into(),
            ..gated_workflow(&helper("dev-writer"), &helper("dev-reviewer"))
        })
        .unwrap();
    let input = || DeliverySettingsInput {
        repository: repo.path().display().to_string(),
        base_branch: "main".into(),
        separate_copies: true,
        workflows: vec![custom.id.clone()],
        test_command: String::new(),
        test_environment: String::new(),
        browser_qa: false,
        roles: DeliveryRoles::default(),
        publication: None,
        allow_no_review: false,
    };
    let Err(CoreError::Refused(refusal)) = h.engine.save_delivery_settings(input()) else {
        panic!("the old skill's coordinator makes its own copy")
    };
    assert_eq!(
        json!({ "code": refusal.code(), "params": refusal.params() }),
        json!({ "code": "deliveryWorkflowOwnCopy", "params": { "workflow": "Write and check" } })
    );
    let preview = h.engine.preview_builtin_pack(PACK, &ImportProviders::new()).unwrap();
    let BuiltinPackOutcome::Done { report, .. } = h
        .engine
        .install_builtin_pack(PACK, &ImportProviders::new(), ImportMode::AddAndReplace, &preview.preview.token)
        .unwrap()
    else {
        panic!()
    };
    assert!(report.error.is_none(), "{report:?}");
    let saved = h.engine.save_delivery_settings(input()).unwrap();
    assert_eq!(saved.settings.unwrap().workflows, [custom.id.clone()]);
}

#[tokio::test]
async fn the_pack_plans_every_item_new_and_installs_with_gates_and_roles_before_delivery_setup_exists() {
    let h = harness();
    h.engine.finish_setup(None).unwrap();
    assert!(h.engine.delivery_settings().unwrap().settings.is_none());
    let preview = h.engine.preview_builtin_pack(PACK, &ImportProviders::new()).unwrap().preview;
    assert!(preview.can_add_new && preview.can_replace);
    for item in preview.bots.iter().chain(&preview.skills).chain(&preview.workflows) {
        assert_eq!((item.target.as_str(), &item.status), (item.name.as_str(), &ItemStatus::New));
    }
    install(&h.engine);
    let file = h.engine.export_config().unwrap();
    assert_eq!(file.version, 3);
    let names: Vec<&str> = file.workflows.iter().map(|w| w.name.as_str()).collect();
    assert_eq!(
        sorted(names.iter().map(|n| n.to_string()).collect()),
        ["Dev: Feature", "Dev: Fix a defect", "Dev: Large feature", "Dev: Quick fix"]
    );
    for workflow in &file.workflows {
        assert_eq!(workflow.definition.version, 2, "{}", workflow.name);
        assert!(workflow.definition.steps.iter().any(|s| s.verdict.is_some()), "{}", workflow.name);
        for step in &workflow.definition.steps {
            assert!(step.bot.is_none(), "{}: {}", workflow.name, step.name);
            assert_eq!(step.role.is_some(), step.kind == StepKind::Bot, "{}: {}", workflow.name, step.name);
        }
    }
}
