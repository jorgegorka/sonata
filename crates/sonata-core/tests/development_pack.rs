mod support;
use bridge_proto::{receipt::Receipt, BridgeCommand};
use sonata_core::{
    config_file,
    engine::{ImportMode, ImportOutcome, ImportProvider, ImportProviders},
    model::*,
    store::Store,
};
use std::path::Path;
use support::*;

#[tokio::test]
async fn development_stages_import_with_complete_skills_and_report_blockers_without_outcomes() {
    let h = harness_after(|_| {});
    h.engine.finish_setup(None).unwrap();
    let master = h.engine.master_id().unwrap().unwrap();
    let before = h.engine.list_bots().await.unwrap().into_iter().find(|b| b.bot.id == master).unwrap().bot;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bundle = h.paths.data_dir.join("development.yaml");
    let generated = std::process::Command::new("python3")
        .arg(root.join("workflow-packs/development/build.py"))
        .arg("--output")
        .arg(&bundle)
        .output()
        .expect("Python 3 is required to build the portable development pack");
    assert!(generated.status.success(), "{}", String::from_utf8_lossy(&generated.stderr));
    assert_eq!(
        std::fs::read(&bundle).unwrap(),
        include_bytes!("../../../workflow-packs/development/development.sonata.yaml"),
        "regenerate the bundled development pack after changing its source files"
    );
    let file = config_file::read_file(&bundle).unwrap().0;
    assert_eq!(file.version, 2);
    for skill in &file.skills {
        config_file::decode_skill(skill).unwrap();
    }
    let providers: ImportProviders = file
        .bots
        .iter()
        .map(|b| {
            assert!(!b.master && b.handle.starts_with("dev-") && b.provider.is_none());
            (
                b.handle.clone(),
                ImportProvider {
                    provider: if b.handle == "dev-writer" { Provider::Codex } else { Provider::Claude },
                    model: None,
                },
            )
        })
        .collect();
    let preview = h.engine.preview_config_import_with_providers(&bundle, &providers).unwrap();
    assert!(preview.can_add_new, "{preview:?}");
    let ImportOutcome::Done { report } =
        h.engine.import_config_with_providers(&bundle, ImportMode::AddNew, &preview.token, &providers).unwrap()
    else {
        panic!("changed")
    };
    assert!(report.error.is_none(), "{report:?}");
    assert_eq!(h.engine.list_bots().await.unwrap().into_iter().find(|b| b.bot.id == master).unwrap().bot, before);
    let concrete = h.engine.export_config().unwrap();
    assert_eq!(concrete.version, 1);
    assert!(concrete.bots.iter().all(|b| b.provider.is_some()));
    assert_eq!(concrete.workflows.len(), 8);
    let store = Store::open(&h.paths.db_path()).unwrap();
    let flows = h.engine.list_workflows().unwrap();
    assert_eq!(flows.len(), 8);
    let names = flows.iter().map(|f| f.name.as_str()).collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        names,
        [
            "Dev: Define spec",
            "Dev: Review spec",
            "Dev: Break down spec",
            "Dev: Implement change",
            "Dev: Review change",
            "Dev: Verify completion",
            "Dev: Prepare PR",
            "Dev: Deliver batch"
        ]
        .into_iter()
        .collect()
    );
    for flow in flows {
        assert_eq!(flow.def.steps.len(), 1);
        let step = &flow.def.steps[0];
        assert!(!step.automatic_child_review);
        let original = file.workflows.iter().find(|f| f.name == flow.name).unwrap();
        assert_eq!(step.instructions, original.definition.steps[0].instructions);
        let imported_bot =
            h.engine.list_bots().await.unwrap().into_iter().find(|b| b.bot.id == step.bot_id).unwrap().bot;
        assert_eq!(Some(&imported_bot.handle), original.definition.steps[0].bot.as_ref());
        let source_bot = file.bots.iter().find(|b| b.handle == imported_bot.handle).unwrap();
        assert!(imported_bot.instructions.contains(&source_bot.instructions));
        let skill_ids = h
            .engine
            .list_skills()
            .unwrap()
            .into_iter()
            .filter(|s| s.skill.slug == "dev-delivery")
            .map(|s| s.skill.id)
            .collect::<Vec<_>>();
        assert_eq!(imported_bot.skill_ids, skill_ids);
        assert_eq!(step.arrows, vec![Arrow { to: DONE.into(), outcome: None }]);
        let session = h
            .engine
            .start_workflow(&flow.id, "Synthetic engine fixture: report an unavailable capability as blocked", &[])
            .unwrap();
        h.engine.pump_session(&session.id).await;
        let stage: bridge_proto::receipt::Stage = serde_json::from_value(serde_json::json!(step.id)).unwrap();
        let report:Receipt=serde_json::from_value(serde_json::json!({"version":1,"stage":stage,"verdict":"blocked", "candidate":{"repository":"/repo","worktree":"/repo/worktree","branch":"feature","base_sha":"a".repeat(40),"head_sha":"b".repeat(40),"dirty":false},"specs":[],"checks":[{"name":"Required capability","status":"blocked","reason":"Synthetic unavailable tool","evidence":[]}],"coverage":[],"scope_key": if stage.is_review(){Some("test:scope")}else{None},"review_round": if stage.is_review(){Some(1)}else{None}})).unwrap();
        let response = h
            .engine
            .handle_bridge(request(
                &pane(&h, &session),
                BridgeCommand::Result {
                    body: "Blocked: unavailable tool".into(),
                    files: vec![],
                    outcome: None,
                    verdict: None,
                    decision: None,
                    receipt: Some(report),
                },
            ))
            .await;
        assert!(response.ok, "{response:?}");
        let item = h
            .engine
            .list_work_items()
            .await
            .unwrap()
            .into_iter()
            .find(|w| w.primary_session_id.as_deref() == Some(&session.id))
            .unwrap();
        let final_message = store.get_message(item.result_message_id.as_deref().unwrap()).unwrap().unwrap();
        assert_eq!(final_message.receipts.len(), 1);
        assert_eq!(final_message.receipts[0].report.verdict, bridge_proto::receipt::Verdict::Blocked);
        assert_eq!(item.outcome.as_deref(), Some("blocked"), "{}", flow.name);
        assert_eq!(
            h.engine.get_workflow_run(item.workflow_run_id.as_deref().unwrap()).unwrap().run.status,
            RunStatus::Finished
        );
    }
    let skill = h.paths.skills_dir().join("dev-delivery");
    assert_eq!(
        std::fs::read_to_string(skill.join("references/receipts.md")).unwrap(),
        std::fs::read_to_string(root.join("docs/development/receipt-contract.md")).unwrap()
    );
    for name in [
        "SKILL.md",
        "references/stages.md",
        "references/coordinator.md",
        "references/context.md",
        "assets/spec.md",
        "scripts/coordinator.py",
        "scripts/publication.py",
        "NOTICE",
        "FLOW-NEXT-LICENSE",
    ] {
        assert!(skill.join(name).is_file(), "missing skill resource: {name}");
    }
}
