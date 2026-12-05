mod support;
use sonata_core::engine::{
    BuiltinPack, BuiltinPackOutcome, Engine, ImportMode, ImportProvider, ImportProviders, ItemKind, ItemStatus,
};
use sonata_core::model::*;
use support::*;

const PACK: BuiltinPack = BuiltinPack::DevelopmentDelivery;

fn install(engine: &Engine) {
    let providers = ImportProviders::new();
    let preview = engine.preview_builtin_pack(PACK, &providers).unwrap();
    let BuiltinPackOutcome::Done { report, preview } =
        engine.install_builtin_pack(PACK, &providers, ImportMode::AddNew, &preview.preview.token).unwrap()
    else {
        panic!("unexpected stale preview")
    };
    assert!(report.error.is_none(), "{report:?}");
    assert!(preview.workflow_id.is_some(), "{preview:?}");
}

#[tokio::test]
async fn fresh_install_is_complete_without_a_file_and_reinstall_is_a_noop() {
    let h = harness();
    h.engine.finish_setup(None).unwrap();
    let master = h.engine.master_bot().unwrap();
    let preview = h.engine.preview_builtin_pack(PACK, &ImportProviders::new()).unwrap();
    assert_eq!((preview.preview.bots.len(), preview.preview.workflows.len(), preview.preview.skills.len()), (4, 8, 1));
    assert!(preview.changes.is_empty() && preview.workflow_id.is_none());
    for helper in &preview.preview.providers {
        assert_eq!(
            helper.provider.as_deref(),
            Some(if ["dev-writer", "dev-coordinator"].contains(&helper.handle.as_str()) { "codex" } else { "claude" })
        );
    }
    // Previewing/cancelling does not install anything.
    assert_eq!(h.engine.list_bots().await.unwrap().len(), 1);
    assert!(h.engine.list_workflows().unwrap().is_empty());
    install(&h.engine);
    assert_eq!(h.engine.master_bot().unwrap(), master);
    assert_eq!(h.engine.list_bots().await.unwrap().len(), 5);
    for name in
        ["SKILL.md", "scripts/coordinator.py", "scripts/publication.py", "references/context.md", "FLOW-NEXT-LICENSE"]
    {
        assert!(h.paths.skills_dir().join("dev-delivery").join(name).is_file());
    }
    let preview = h.engine.preview_builtin_pack(PACK, &ImportProviders::new()).unwrap();
    let BuiltinPackOutcome::Done { report, .. } = h
        .engine
        .install_builtin_pack(PACK, &ImportProviders::new(), ImportMode::AddNew, &preview.preview.token)
        .unwrap()
    else {
        panic!()
    };
    assert!(report.written.is_empty() && report.backup.is_none());
    assert_eq!(h.engine.list_bots().await.unwrap().len(), 5);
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
    assert!(matches!(result, BuiltinPackOutcome::Done { preview, .. } if preview.workflow_id.is_some()));
    let reopened = h.engine.preview_builtin_pack(PACK, &ImportProviders::new()).unwrap();
    let writer = reopened.preview.providers.iter().find(|p| p.handle == "dev-writer").unwrap();
    assert_eq!(writer.provider.as_deref(), Some("opencode"));
    assert_eq!(writer.model.as_deref(), Some("openai/gpt-custom"));
    assert!(reopened.workflow_id.is_some());
}

#[test]
fn edited_files_require_explicit_replacement_and_exact_content_confirmation() {
    let h = harness();
    install(&h.engine);
    let path = h.paths.skills_dir().join("dev-delivery/references/context.md");
    std::fs::write(&path, "First local edit").unwrap();
    let first = h.engine.preview_builtin_pack(PACK, &ImportProviders::new()).unwrap();
    assert!(!first.preview.can_add_new && first.preview.can_replace);
    assert_eq!(first.changes[0].changed_files, ["references/context.md"]);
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
        file.skills[0].files.iter().find(|f| f.path == "references/context.md").unwrap().text.as_deref(),
        Some("Second local edit")
    );
    assert!(preview.workflow_id.is_some());
}

#[tokio::test]
async fn shared_skill_impact_and_project_identity_are_part_of_the_confirmation() {
    let h = harness();
    h.engine.finish_setup(None).unwrap();
    install(&h.engine);
    let path = h.paths.skills_dir().join("dev-delivery/references/context.md");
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
fn missing_stage_is_repaired_and_changed_workflow_is_previewed() {
    let h = harness();
    install(&h.engine);
    let workflow = h.engine.list_workflows().unwrap().into_iter().find(|w| w.name == "Dev: Review change").unwrap();
    h.engine.delete_workflow(&workflow.id).unwrap();
    assert!(h.engine.preview_builtin_pack(PACK, &ImportProviders::new()).unwrap().workflow_id.is_none());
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
    assert_eq!(report.written.len(), 5); // Skill and four helpers persisted before the failed workflow.
    assert!(preview.workflow_id.is_none());
    conn.execute_batch("DROP TRIGGER reject_workflows;").unwrap();
    install(&h.engine);
    let file = h.engine.export_config().unwrap();
    assert_eq!((file.bots.len(), file.workflows.len()), (4, 8));
}

#[tokio::test]
async fn a_master_handle_collision_keeps_its_identity_and_reuses_the_mapped_helper() {
    let h = harness_after(|store| {
        let bot = store.insert_bot(&claude_bot("Dev Writer"), "dev-writer").unwrap();
        store.set_setting("sonata_master", &bot.id).unwrap();
    });
    let master = h.engine.master_bot().unwrap();
    install(&h.engine);
    install(&h.engine);
    assert_eq!(h.engine.master_bot().unwrap(), master);
    assert_eq!(h.engine.list_bots().await.unwrap().len(), 5);
}

#[tokio::test]
async fn the_pack_plans_every_item_new_and_installs_without_gates() {
    let h = harness();
    h.engine.finish_setup(None).unwrap();
    let preview = h.engine.preview_builtin_pack(PACK, &ImportProviders::new()).unwrap().preview;
    assert!(preview.can_add_new && preview.can_replace);
    for item in preview.bots.iter().chain(&preview.skills).chain(&preview.workflows) {
        assert_eq!((item.target.as_str(), &item.status), (item.name.as_str(), &ItemStatus::New));
    }
    install(&h.engine);
    let file = h.engine.export_config().unwrap();
    assert_eq!(file.version, 1);
    for workflow in &file.workflows {
        assert_eq!(workflow.definition.version, 1, "{}", workflow.name);
        for step in &workflow.definition.steps {
            assert!(step.bot.is_some() && step.kind == StepKind::Bot, "{}", step.name);
            assert!(step.verdict.is_none() && step.review.is_none() && step.independent_of.is_empty());
        }
    }
}
