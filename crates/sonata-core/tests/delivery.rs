mod support;

use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use sonata_core::engine::git::{self, GitError};
use sonata_core::engine::processes;
use sonata_core::engine::Engine;
use sonata_core::model::*;
use sonata_core::store::Store;
use sonata_core::user_mcp::McpConfigs;
use sonata_core::CoreError;
use support::*;

struct Setup {
    h: Harness,
    repo: GitRepo,
    writer: Bot,
    reviewer: Bot,
    qa: Bot,
    workflow: Workflow,
}

/// A project with a repository, a writer at Anthropic, a reviewer and a tester at OpenAI, and a workflow.
fn setup() -> Setup {
    let h = harness_after(|_| {});
    let repo = git_repo();
    let writer = h.engine.create_bot(claude_bot("Writer")).unwrap();
    let reviewer = h.engine.create_bot(codex_bot("Reviewer")).unwrap();
    let qa = h.engine.create_bot(codex_bot("Tester")).unwrap();
    let workflow = h.engine.create_workflow(gated_workflow(&writer, &reviewer)).unwrap();
    Setup { h, repo, writer, reviewer, qa, workflow }
}

fn valid(s: &Setup) -> DeliverySettingsInput {
    DeliverySettingsInput {
        repository: s.repo.path().display().to_string(),
        base_branch: "main".into(),
        separate_copies: true,
        workflows: vec![s.workflow.id.clone()],
        test_command: "npm test".into(),
        qa_guide: Default::default(),
        test_environment: "Start Postgres with docker compose up db first.".into(),
        browser_qa: true,
        roles: DeliveryRoles {
            writer: Some(s.writer.id.clone()),
            reviewer: Some(s.reviewer.id.clone()),
            qa: Some(s.qa.id.clone()),
        },
        publication: None,
        allow_no_review: false,
    }
}

fn drafts(remote: &str, target: &str) -> Option<PublicationInput> {
    Some(PublicationInput { forge: Forge::Github, remote: remote.into(), target: target.into() })
}

/// The refusal `result` is, as the UI gets it.
fn refused(result: sonata_core::Result<DeliveryView>) -> Value {
    match result {
        Err(CoreError::Refused(r)) => json!({ "code": r.code(), "params": r.params() }),
        Err(CoreError::Project(e)) => json!({ "code": e.code(), "params": {} }),
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn refusal(code: &str, params: Value) -> Value {
    json!({ "code": code, "params": params })
}

fn problems(engine: &Engine) -> Value {
    serde_json::to_value(engine.delivery_settings().unwrap().problems).unwrap()
}

fn canonical(path: &Path) -> String {
    path.canonicalize().unwrap().display().to_string()
}

fn second_project(s: &Setup) -> Engine {
    let input = ProjectInput {
        name: "Second".into(),
        default_directory: Some(s.repo.path().display().to_string()),
        default_provider: Provider::Codex,
    };
    let project = s.h.engine.create_project(input).unwrap();
    s.h.engine.for_project(&project.id).unwrap()
}

fn user_version(conn: &rusqlite::Connection) -> i64 {
    conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap()
}

fn has_table(conn: &rusqlite::Connection, table: &str) -> bool {
    conn.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)", [table], |r| r.get(0))
        .unwrap()
}

fn backups(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".bak"))
        .collect()
}

#[test]
fn a_project_starts_without_delivery_settings() {
    let s = setup();
    let view = s.h.engine.delivery_settings().unwrap();
    assert_eq!(view.settings, None);
    assert!(view.problems.is_empty());
}

#[test]
fn a_valid_save_round_trips_and_records_where_pull_requests_go() {
    let s = setup();
    s.repo.git(&["remote", "add", "origin", "git@git.example.com:acme/shop.git"]);
    let input = DeliverySettingsInput { publication: drafts("origin", "main"), ..valid(&s) };
    let saved = s.h.engine.save_delivery_settings(input).unwrap();
    let settings = saved.settings.clone().expect("the settings are saved");
    let publication = settings.publication.clone().expect("drafts are allowed");
    assert!(!publication.allowed_at.is_empty());
    let expected = DeliverySettings {
        repository: canonical(s.repo.path()),
        base_branch: "main".into(),
        separate_copies: true,
        workflows: vec![s.workflow.id.clone()],
        test_command: "npm test".into(),
        qa_guide: Default::default(),
        test_environment: "Start Postgres with docker compose up db first.".into(),
        browser_qa: true,
        roles: valid(&s).roles,
        publication: Some(Publication {
            forge: Forge::Github,
            remote: "origin".into(),
            target: "main".into(),
            remote_url: "git@git.example.com:acme/shop.git".into(),
            repository: "git.example.com/acme/shop".into(),
            allowed_at: publication.allowed_at.clone(),
        }),
        allow_no_review: false,
    };
    assert_eq!(settings, expected);
    assert!(saved.problems.is_empty());
    assert_eq!(s.h.engine.delivery_settings().unwrap(), saved);
    assert_eq!(relaunch(&s.h).engine.delivery_settings().unwrap(), saved, "the settings outlive a restart");
}

#[test]
fn saving_tidies_the_input() {
    let s = setup();
    let input = DeliverySettingsInput {
        base_branch: " main ".into(),
        workflows: vec![s.workflow.id.clone(), s.workflow.id.clone()],
        test_command: "  npm test\n".into(),
        roles: DeliveryRoles { writer: Some(s.writer.id.clone()), reviewer: Some(String::new()), qa: None },
        ..valid(&s)
    };
    let settings = s.h.engine.save_delivery_settings(input).unwrap().settings.unwrap();
    assert_eq!(
        (settings.base_branch.as_str(), settings.workflows, settings.test_command.as_str()),
        ("main", vec![s.workflow.id.clone()], "npm test")
    );
    assert_eq!(settings.roles, DeliveryRoles { writer: Some(s.writer.id.clone()), reviewer: None, qa: None });
}

#[test]
fn settings_saved_without_newer_fields_load_with_their_defaults() {
    let settings: DeliverySettings =
        serde_json::from_value(json!({ "repository": "/code/shop", "base_branch": "main" })).unwrap();
    assert!(settings.separate_copies, "each task gets its own copy unless the admin says otherwise");
    assert_eq!(
        (settings.workflows, settings.test_command, settings.browser_qa, settings.roles, settings.publication),
        (vec![], String::new(), false, DeliveryRoles::default(), None)
    );
}

#[test]
fn two_projects_keep_separate_settings() {
    let s = setup();
    let theirs = git_repo();
    theirs.git(&["branch", "develop"]);
    let second = second_project(&s);
    s.h.engine.save_delivery_settings(valid(&s)).unwrap();
    assert_eq!(second.delivery_settings().unwrap().settings, None);
    let input = DeliverySettingsInput {
        repository: theirs.path().display().to_string(),
        base_branch: "develop".into(),
        separate_copies: false,
        workflows: vec![],
        test_command: "cargo test".into(),
        qa_guide: Default::default(),
        test_environment: String::new(),
        browser_qa: false,
        roles: DeliveryRoles::default(),
        publication: None,
        allow_no_review: false,
    };
    second.save_delivery_settings(input).unwrap();
    let mine = s.h.engine.delivery_settings().unwrap().settings.unwrap();
    let other = second.delivery_settings().unwrap().settings.unwrap();
    assert_eq!(
        (mine.repository, mine.base_branch, mine.test_command),
        (canonical(s.repo.path()), "main".into(), "npm test".into())
    );
    assert_eq!(
        (other.repository, other.base_branch, other.test_command, other.separate_copies),
        (canonical(theirs.path()), "develop".into(), "cargo test".into(), false)
    );
}

#[test]
fn without_git_2_17_on_the_path_nothing_is_saved() {
    let s = setup();
    let bin = tempfile::tempdir().unwrap();
    s.h.engine.set_command_path(bin.path().display().to_string());
    assert_eq!(refused(s.h.engine.save_delivery_settings(valid(&s))), refusal("deliveryGitMissing", json!({})));
    script(&bin.path().join("git"), "echo 'git version 2.16.2'");
    assert_eq!(refused(s.h.engine.save_delivery_settings(valid(&s))), refusal("deliveryGitMissing", json!({})));
    assert_eq!(s.h.engine.delivery_settings().unwrap().settings, None);
    let real = git_in(s.repo.path(), &["--exec-path"]);
    script(&bin.path().join("git"), &format!("exec '{real}/git' \"$@\""));
    assert!(s.h.engine.save_delivery_settings(valid(&s)).is_ok(), "the engine's Git uses the PATH it was given");
}

#[test]
fn the_repository_is_the_top_folder_of_a_git_checkout() {
    let s = setup();
    let plain = tempfile::tempdir().unwrap();
    std::fs::create_dir(s.repo.path().join("src")).unwrap();
    let cases = [
        "shop".to_string(),
        s.repo.path().join("missing").display().to_string(),
        plain.path().display().to_string(),
        s.repo.path().join("src").display().to_string(),
    ];
    for path in cases {
        let input = DeliverySettingsInput { repository: path.clone(), ..valid(&s) };
        assert_eq!(
            refused(s.h.engine.save_delivery_settings(input)),
            refusal("deliveryRepositoryNotGit", json!({ "path": path }))
        );
    }
}

#[test]
fn the_repository_is_not_inside_sonatas_own_folders() {
    let s = setup();
    for root in [&s.h.paths.data_dir, &s.h.paths.bots_root] {
        let inside = root.join("shop");
        std::fs::create_dir_all(&inside).unwrap();
        git_in(&inside, &["init", "-q"]);
        let input = DeliverySettingsInput { repository: inside.display().to_string(), ..valid(&s) };
        assert_eq!(
            refused(s.h.engine.save_delivery_settings(input)),
            refusal("deliveryRepositoryInsideSonata", json!({})),
            "{}",
            inside.display()
        );
    }
}

#[test]
fn the_repository_does_not_contain_sonatas_own_folders() {
    let s = setup();
    // A harness whose bots folder is away from its data folder, so that each repository holds only one of them.
    let apart = harness();
    let elsewhere = tempfile::tempdir().unwrap();
    apart.engine.set_bots_root(&elsewhere.path().join("bots")).unwrap();
    let paths = apart.engine.paths();
    for root in [&paths.data_dir, &paths.bots_root] {
        let holder = root.parent().unwrap();
        git_in(holder, &["init", "-q"]);
        git_in(holder, &["symbolic-ref", "HEAD", "refs/heads/main"]);
        git_in(holder, &["commit", "-q", "--allow-empty", "-m", "First"]);
        let input = DeliverySettingsInput {
            repository: holder.display().to_string(),
            workflows: vec![],
            roles: DeliveryRoles::default(),
            ..valid(&s)
        };
        assert_eq!(
            refused(apart.engine.save_delivery_settings(input)),
            refusal("deliveryRepositoryInsideSonata", json!({})),
            "{}",
            holder.display()
        );
    }
}

#[test]
fn new_work_starts_from_a_local_branch_that_exists() {
    let s = setup();
    s.repo.git(&["tag", "develop"]);
    for branch in ["develop", "bad..name", ""] {
        let input = DeliverySettingsInput { base_branch: branch.into(), ..valid(&s) };
        assert_eq!(
            refused(s.h.engine.save_delivery_settings(input)),
            refusal("deliveryBaseBranchUnknown", json!({ "branch": branch }))
        );
    }
}

/// The Development pack's skill, as the pack has it since 2.0.0: no coordinator.
fn pack_skill(s: &Setup) -> Skill {
    let skill = s.h.engine.create_skill(skill("dev-delivery", "Write, review and test code.")).unwrap();
    assert_eq!(skill.slug, "dev-delivery");
    skill
}

/// Where the 1.0.17 pack's coordinator lives in the skill's library folder.
fn coordinator_script(s: &Setup) -> std::path::PathBuf {
    s.h.paths.skills_dir().join("dev-delivery/scripts/coordinator.py")
}

/// The Development pack's skill as 1.0.17 had it: with the coordinator, which makes its own copy of the code.
fn old_pack_skill(s: &Setup) -> Skill {
    let skill = pack_skill(s);
    let script = coordinator_script(s);
    std::fs::create_dir_all(script.parent().unwrap()).unwrap();
    std::fs::write(&script, "print('init')\n").unwrap();
    skill
}

/// A workflow whose second step's bot has `skill`, and the refusal or the settings of ticking it.
fn tick_with_skill(s: &Setup, skill: &Skill) -> sonata_core::Result<DeliveryView> {
    let helper =
        s.h.engine.create_bot(NewBot { skill_ids: vec![skill.id.clone()], ..codex_bot("Dev Writer") }).unwrap();
    let pack =
        s.h.engine
            .create_workflow(NewWorkflow { name: "Dev: Deliver batch".into(), ..gated_workflow(&s.writer, &helper) })
            .unwrap();
    s.h.engine
        .save_delivery_settings(DeliverySettingsInput { workflows: vec![s.workflow.id.clone(), pack.id], ..valid(s) })
}

#[test]
fn a_workflow_whose_bot_has_the_old_pack_skill_cannot_be_ticked() {
    let s = setup();
    let old = old_pack_skill(&s);
    assert_eq!(
        refused(tick_with_skill(&s, &old)),
        refusal("deliveryWorkflowOwnCopy", json!({ "workflow": "Dev: Deliver batch" }))
    );
}

#[test]
fn a_workflow_whose_bot_has_the_pack_skill_without_the_coordinator_can_be_ticked() {
    let s = setup();
    let skill = pack_skill(&s);
    let saved = tick_with_skill(&s, &skill).unwrap();
    assert_eq!(saved.settings.unwrap().workflows.len(), 2);
    assert_eq!(problems(&s.h.engine), json!([]));
}

#[test]
fn a_coordinator_that_is_a_link_or_a_folder_does_not_count() {
    let s = setup();
    let skill = pack_skill(&s);
    let script = coordinator_script(&s);
    std::fs::create_dir_all(&script).unwrap();
    assert!(tick_with_skill(&s, &skill).is_ok(), "a folder named coordinator.py");
    std::fs::remove_dir(&script).unwrap();
    let elsewhere = s.h.paths.data_dir.join("coordinator.py");
    std::fs::write(&elsewhere, "print('init')\n").unwrap();
    std::os::unix::fs::symlink(&elsewhere, &script).unwrap();
    assert_eq!(problems(&s.h.engine), json!([]), "a link to a coordinator elsewhere");
    std::fs::remove_file(&script).unwrap();
    std::fs::copy(&elsewhere, &script).unwrap();
    assert_eq!(
        problems(&s.h.engine),
        json!([{ "code": "deliveryWorkflowOwnCopy", "params": { "workflow": "Dev: Deliver batch" } }]),
        "the same file, in the folder"
    );
}

#[tokio::test]
async fn a_ticked_workflow_that_is_gone_is_refused_as_deleted_and_an_archived_project_reuses_its_refusal() {
    let s = setup();
    let second = second_project(&s);
    for workflows in [vec!["01JNOWORKFLOW".to_string()], vec![s.workflow.id.clone()]] {
        let input = DeliverySettingsInput { workflows, roles: DeliveryRoles::default(), ..valid(&s) };
        assert_eq!(refused(second.save_delivery_settings(input)), refusal("deliveryWorkflowGone", json!({})));
    }
    let id = second.current_project().unwrap().id;
    s.h.engine.archive_project(&id).await.unwrap();
    let input = DeliverySettingsInput { workflows: vec![], roles: DeliveryRoles::default(), ..valid(&s) };
    assert_eq!(refused(second.save_delivery_settings(input)), refusal("projectArchived", json!({})));
}

#[test]
fn the_test_command_is_one_line() {
    let s = setup();
    for command in ["npm test\nnpm run lint", "npm test\r\nnpm run lint"] {
        let input = DeliverySettingsInput { test_command: command.into(), ..valid(&s) };
        assert_eq!(refused(s.h.engine.save_delivery_settings(input)), refusal("deliveryTestCommandLines", json!({})));
    }
}

#[test]
fn a_role_names_a_bot_of_this_project_and_the_refusal_names_the_role() {
    let s = setup();
    let stranger = second_project(&s).create_bot(codex_bot("Stranger")).unwrap();
    for id in ["01JNOBOT".to_string(), stranger.id] {
        let base = valid(&s).roles;
        for (roles, role) in [
            (DeliveryRoles { writer: Some(id.clone()), ..base.clone() }, "writer"),
            (DeliveryRoles { reviewer: Some(id.clone()), ..base.clone() }, "reviewer"),
            (DeliveryRoles { qa: Some(id.clone()), ..base.clone() }, "qa"),
        ] {
            let input = DeliverySettingsInput { roles, ..valid(&s) };
            assert_eq!(
                refused(s.h.engine.save_delivery_settings(input)),
                refusal("deliveryRoleMissing", json!({ "role": role }))
            );
        }
    }
}

#[test]
fn an_unknown_ai_company_is_saved_and_named() {
    let s = setup();
    let local = s
        .h
        .engine
        .create_bot(NewBot { provider: Provider::Opencode, model: Some("ollama/llama3".into()), ..claude_bot("Local") })
        .unwrap();
    let unknown = json!([{ "code": "deliveryRoleVendorUnknown", "params": { "bot": local.handle } }]);
    let with = |roles: DeliveryRoles| DeliverySettingsInput { roles, ..valid(&s) };
    let base = valid(&s).roles;
    let reviewer = DeliveryRoles { reviewer: Some(local.id.clone()), ..base.clone() };
    let saved = s.h.engine.save_delivery_settings(with(reviewer)).unwrap();
    assert_eq!(saved.settings.unwrap().roles.reviewer.as_deref(), Some(local.id.as_str()));
    assert_eq!(problems(&s.h.engine), unknown);
    let writer = DeliveryRoles { writer: Some(local.id.clone()), ..base.clone() };
    s.h.engine.save_delivery_settings(with(writer)).unwrap();
    assert_eq!(problems(&s.h.engine), unknown);
    let alone = DeliveryRoles { writer: Some(local.id.clone()), reviewer: None, qa: None };
    s.h.engine.save_delivery_settings(with(alone)).unwrap();
    assert_eq!(problems(&s.h.engine), json!([]), "a pair is checked only when both roles are set");
}

#[test]
fn the_reviewer_and_the_tester_may_use_the_writers_company_and_the_save_names_it() {
    let s = setup();
    let critic = s.h.engine.create_bot(claude_bot("Critic")).unwrap();
    let routed =
        s.h.engine
            .create_bot(NewBot {
                provider: Provider::Opencode,
                model: Some("anthropic/claude-sonnet-4-5".into()),
                ..claude_bot("Routed")
            })
            .unwrap();
    let base = valid(&s).roles;
    let anthropic = json!({ "vendor": "Anthropic" });
    for (roles, code) in [
        (DeliveryRoles { reviewer: Some(critic.id.clone()), ..base.clone() }, "deliveryReviewerSameVendor"),
        (DeliveryRoles { reviewer: Some(routed.id.clone()), ..base.clone() }, "deliveryReviewerSameVendor"),
        (DeliveryRoles { qa: Some(critic.id.clone()), ..base.clone() }, "deliveryTesterSameVendor"),
    ] {
        let input = DeliverySettingsInput { roles, ..valid(&s) };
        s.h.engine.save_delivery_settings(input).unwrap();
        assert_eq!(problems(&s.h.engine), json!([refusal(code, anthropic.clone())]));
    }
    s.h.engine.save_delivery_settings(valid(&s)).unwrap();
    assert_eq!(problems(&s.h.engine), json!([]), "the reviewer and the tester may share a company");
}

/// Write → Check → Approve, where Write takes the bot that writes the code from the Delivery setup and Check keeps
/// `checker`, which should use another AI company.
fn written_by_role(s: &Setup, name: &str, checker: &Bot) -> NewWorkflow {
    let mut workflow = NewWorkflow { name: name.into(), ..gated_workflow(&s.writer, checker) };
    (workflow.def.steps[0].bot_id, workflow.def.steps[0].role) = (String::new(), Some(DeliveryRole::Writer));
    workflow
}

#[test]
fn a_workflow_saves_with_a_role_step_on_the_ai_company_of_the_step_it_should_differ_from_and_delivery_names_it() {
    let s = setup();
    let critic = s.h.engine.create_bot(claude_bot("Critic")).unwrap();
    s.h.engine.save_delivery_settings(valid(&s)).unwrap();
    s.h.engine.create_workflow(written_by_role(&s, "Critique", &critic)).unwrap();
    let critique = json!({ "workflow": "Critique", "step": "Check", "other": "Write", "vendor": "Anthropic" });
    assert_eq!(
        problems(&s.h.engine),
        json!([refusal("deliveryRolesBreakWorkflow", critique)]),
        "the writer is at Anthropic too: advice"
    );

    let no_writer = DeliveryRoles { writer: None, ..valid(&s).roles };
    s.h.engine.save_delivery_settings(DeliverySettingsInput { roles: no_writer, ..valid(&s) }).unwrap();
    assert_eq!(problems(&s.h.engine), json!([]), "no bot writes the code yet, so the pair waits");
}

/// Write → Review → Test → Done, each step taking its bot from its Delivery role: Review should use another AI
/// company than Write, and Test another than Review and than Write.
fn checked_twice() -> NewWorkflow {
    let step = |id: &str, name: &str, role, to: &str, differs_from: &[&str]| Step {
        instructions: format!("{name} the change."),
        arrows: vec![Arrow { to: to.into(), outcome: None }],
        role: Some(role),
        independent_of: differs_from.iter().map(|id| id.to_string()).collect(),
        ..Step::bot(id, name, "")
    };
    NewWorkflow {
        name: "Checked twice".into(),
        when_to_use: String::new(),
        def: WorkflowDef {
            version: 2,
            start: Some("write".into()),
            steps: vec![
                step("write", "Write", DeliveryRole::Writer, "review", &[]),
                step("review", "Review", DeliveryRole::Reviewer, "test", &["write"]),
                step("test", "Test", DeliveryRole::Qa, DONE, &["review", "write"]),
            ],
            start_pos: None,
            done_pos: None,
        },
    }
}

#[test]
fn problems_name_each_rule_a_role_workflow_adds_and_leave_the_writers_pairs_to_the_job_line() {
    let s = setup();
    s.h.engine.create_workflow(checked_twice()).unwrap();
    s.h.engine.save_delivery_settings(valid(&s)).unwrap();
    let test_and_review = json!({ "workflow": "Checked twice", "step": "Test", "other": "Review", "vendor": "OpenAI" });
    assert_eq!(
        problems(&s.h.engine),
        json!([refusal("deliveryRolesBreakWorkflow", test_and_review)]),
        "the reviewer and the tester may share a company, but this workflow's Test should differ from its Review"
    );
    s.h.engine.update_bot(&s.reviewer.id, claude_bot("Reviewer")).unwrap();
    assert_eq!(
        problems(&s.h.engine),
        json!([refusal("deliveryReviewerSameVendor", json!({ "vendor": "Anthropic" }))]),
        "the job line names the writer and the reviewer, not the workflow's Review and Write again"
    );
}

#[test]
fn two_steps_of_one_role_are_named_as_steps_that_use_its_bots_company() {
    let s = setup();
    let mut twice = NewWorkflow { name: "Written twice".into(), ..checked_twice() };
    twice.def.steps[1].role = Some(DeliveryRole::Writer);
    s.h.engine.create_workflow(twice).unwrap();
    s.h.engine.save_delivery_settings(valid(&s)).unwrap();
    let both = json!({ "workflow": "Written twice", "step": "Review", "other": "Write", "vendor": "Anthropic" });
    assert_eq!(problems(&s.h.engine), json!([refusal("deliveryRolesBreakWorkflow", both)]));

    let local = NewBot { provider: Provider::Opencode, model: Some("ollama/llama3".into()), ..claude_bot("Writer") };
    s.h.engine.update_bot(&s.writer.id, local).unwrap();
    assert_eq!(
        problems(&s.h.engine),
        json!([refusal("deliveryRoleVendorUnknown", json!({ "bot": s.writer.handle }))]),
        "named once with the job pairs"
    );
}

#[test]
fn a_save_keeps_bots_that_break_a_workflows_role_step_and_names_the_rule() {
    let s = setup();
    let critic = s.h.engine.create_bot(claude_bot("Critic")).unwrap();
    let local = s
        .h
        .engine
        .create_bot(NewBot { provider: Provider::Opencode, model: Some("ollama/llama3".into()), ..claude_bot("Local") })
        .unwrap();
    s.h.engine.create_workflow(written_by_role(&s, "Critique", &critic)).unwrap();
    s.h.engine.save_delivery_settings(valid(&s)).unwrap();
    assert_eq!(
        problems(&s.h.engine),
        json!([{
            "code": "deliveryRolesBreakWorkflow",
            "params": { "workflow": "Critique", "step": "Check", "other": "Write", "vendor": "Anthropic" }
        }])
    );
    let no_writer = DeliveryRoles { writer: None, ..valid(&s).roles };
    s.h.engine.save_delivery_settings(DeliverySettingsInput { roles: no_writer.clone(), ..valid(&s) }).unwrap();

    let critique = s.h.engine.list_workflows().unwrap().into_iter().find(|w| w.name == "Critique").unwrap();
    s.h.engine.delete_workflow(&critique.id).unwrap();
    s.h.engine.create_workflow(written_by_role(&s, "Local check", &local)).unwrap();
    s.h.engine.save_delivery_settings(valid(&s)).unwrap();
    assert_eq!(
        problems(&s.h.engine),
        json!([{ "code": "deliveryRoleVendorUnknown", "params": { "bot": local.handle } }])
    );
}

#[test]
fn problems_name_a_role_step_a_later_bot_edit_broke() {
    let s = setup();
    let outside = s.h.engine.create_bot(codex_bot("Outside")).unwrap();
    s.h.engine.create_workflow(written_by_role(&s, "Outside check", &outside)).unwrap();
    s.h.engine.save_delivery_settings(valid(&s)).unwrap();
    assert_eq!(problems(&s.h.engine), json!([]));
    s.h.engine.update_bot(&outside.id, claude_bot("Outside")).unwrap();
    assert_eq!(
        problems(&s.h.engine),
        json!([{
            "code": "deliveryRolesBreakWorkflow",
            "params": { "workflow": "Outside check", "step": "Check", "other": "Write", "vendor": "Anthropic" }
        }])
    );
}

#[tokio::test]
async fn a_role_workflow_does_not_start_once_the_bot_chosen_for_its_role_left() {
    let s = setup();
    s.h.engine.save_delivery_settings(valid(&s)).unwrap();
    let critique = s.h.engine.create_workflow(written_by_role(&s, "Critique", &s.reviewer)).unwrap();
    let task =
        s.h.engine
            .create_work_item(sonata_core::work_items::NewWorkItem {
                parent_id: None,
                title: "Critique".into(),
                instructions: "Write it.".into(),
                executor: sonata_core::orchestration::Executor::Workflow { name: critique.name.clone() },
                manual_start: true,
                depends_on: vec![],
                files: vec![],
                review_depth: Default::default(),
            })
            .unwrap();
    s.h.engine.delete_workflow(&s.workflow.id).unwrap();
    s.h.engine.delete_bot(&s.writer.id).await.unwrap();
    let Err(CoreError::Refused(refused)) = s.h.engine.start_work_item(&task.id) else {
        panic!("the bot that writes the code left the project")
    };
    assert_eq!(refused, sonata_core::Refusal::DeliveryRoleMissing { role: DeliveryRole::Writer });
    let waiting = s.h.engine.list_work_items().await.unwrap().into_iter().find(|w| w.id == task.id).unwrap();
    assert_eq!((waiting.state.as_str(), waiting.manual_start), ("pending", true), "the task still waits to start");
}

#[test]
fn draft_pull_requests_need_a_remote_with_one_https_or_ssh_address() {
    let s = setup();
    let save = |remote: &str| {
        s.h.engine.save_delivery_settings(DeliverySettingsInput { publication: drafts(remote, "main"), ..valid(&s) })
    };
    assert_eq!(refused(save("upstream")), refusal("deliveryRemoteUnknown", json!({ "remote": "upstream" })));
    assert_eq!(refused(save("--all")), refusal("deliveryRemoteUnknown", json!({ "remote": "--all" })));
    // An address with a password in it, built here so the secret scanner does not take the fixture for a real one.
    let with_password = format!("https://{}:{}@git.example.com/acme/shop.git", "user", "token-placeholder");
    for (name, url) in [
        ("disk", "/srv/git/shop.git"),
        ("file", "file:///srv/git/shop.git"),
        ("plain", "http://git.example.com/acme/shop.git"),
        ("secret", with_password.as_str()),
    ] {
        s.repo.git(&["remote", "add", name, url]);
        assert_eq!(refused(save(name)), refusal("deliveryRemoteUnsupported", json!({ "remote": name })), "{url}");
    }
    s.repo.git(&["remote", "add", "origin", "https://git.example.com/acme/shop.git"]);
    s.repo.git(&["remote", "set-url", "--add", "--push", "origin", "https://git.example.com/acme/shop.git"]);
    s.repo.git(&["remote", "set-url", "--add", "--push", "origin", "https://mirror.example.com/acme/shop.git"]);
    assert_eq!(refused(save("origin")), refusal("deliveryRemoteUnsupported", json!({ "remote": "origin" })));
    for (name, url) in [
        ("web", "https://Git.Example.com/acme/shop.git"),
        ("ssh", "ssh://git@git.example.com:2222/acme/shop.git"),
        ("scp", "git@git.example.com:acme/shop"),
    ] {
        s.repo.git(&["remote", "add", name, url]);
        let publication = save(name).unwrap().settings.unwrap().publication.unwrap();
        assert_eq!(
            (publication.remote_url.as_str(), publication.repository.as_str()),
            (url, "git.example.com/acme/shop")
        );
    }
}

#[test]
fn draft_pull_requests_name_the_branch_they_go_into() {
    let s = setup();
    s.repo.git(&["remote", "add", "origin", "https://git.example.com/acme/shop.git"]);
    for target in ["", "  ", "bad..name"] {
        let input = DeliverySettingsInput { publication: drafts("origin", target), ..valid(&s) };
        assert_eq!(refused(s.h.engine.save_delivery_settings(input)), refusal("deliveryTargetRequired", json!({})));
    }
}

#[test]
fn problems_appear_when_a_role_bot_moves_to_the_writers_company_and_clear_when_it_moves_back() {
    let s = setup();
    s.h.engine.save_delivery_settings(valid(&s)).unwrap();
    assert_eq!(problems(&s.h.engine), json!([]));
    s.h.engine.update_bot(&s.reviewer.id, claude_bot("Reviewer")).unwrap();
    assert_eq!(
        problems(&s.h.engine),
        json!([{ "code": "deliveryReviewerSameVendor", "params": { "vendor": "Anthropic" } }])
    );
    s.h.engine.update_bot(&s.reviewer.id, codex_bot("Reviewer")).unwrap();
    assert_eq!(problems(&s.h.engine), json!([]));
}

#[tokio::test]
async fn problems_name_what_a_later_edit_broke_once_each() {
    let s = setup();
    s.h.engine.save_delivery_settings(valid(&s)).unwrap();
    let local = NewBot { provider: Provider::Opencode, model: Some("ollama/llama3".into()), ..claude_bot("Writer") };
    s.h.engine.update_bot(&s.writer.id, local).unwrap();
    assert_eq!(
        problems(&s.h.engine),
        json!([{ "code": "deliveryRoleVendorUnknown", "params": { "bot": s.writer.handle } }]),
        "both pairs share the writer, and the problem is named once"
    );
    let own_copy = old_pack_skill(&s);
    s.h.engine.update_bot(&s.writer.id, NewBot { skill_ids: vec![own_copy.id], ..claude_bot("Writer") }).unwrap();
    assert_eq!(
        problems(&s.h.engine),
        json!([{ "code": "deliveryWorkflowOwnCopy", "params": { "workflow": "Gated" } }])
    );
    s.h.engine.delete_workflow(&s.workflow.id).unwrap();
    s.h.engine.delete_bot(&s.qa.id).await.unwrap();
    assert_eq!(
        problems(&s.h.engine),
        json!([{ "code": "deliveryRoleMissing", "params": { "role": "qa" } }]),
        "deleting the workflow unticked it"
    );
    s.h.engine.delete_bot(&s.reviewer.id).await.unwrap();
    assert_eq!(
        problems(&s.h.engine),
        json!([
            { "code": "deliveryRoleMissing", "params": { "role": "reviewer" } },
            { "code": "deliveryRoleMissing", "params": { "role": "qa" } },
        ]),
        "each role whose bot left is named"
    );
}

#[test]
fn deleting_a_ticked_workflow_unticks_it() {
    let s = setup();
    let named = |name: &str| NewWorkflow { name: name.into(), ..gated_workflow(&s.writer, &s.reviewer) };
    let other = s.h.engine.create_workflow(named("Other")).unwrap();
    let notes = s.h.engine.create_workflow(named("Notes")).unwrap();
    let both = DeliverySettingsInput { workflows: vec![s.workflow.id.clone(), other.id.clone()], ..valid(&s) };
    let saved = s.h.engine.save_delivery_settings(both).unwrap().settings.unwrap();

    s.h.engine.delete_workflow(&s.workflow.id).unwrap();

    let view = s.h.engine.delivery_settings().unwrap();
    assert_eq!(view.settings, Some(DeliverySettings { workflows: vec![other.id.clone()], ..saved }));
    assert_eq!(problems(&s.h.engine), json!([]));
    let before = view.settings;
    s.h.engine.delete_workflow(&notes.id).unwrap();
    assert_eq!(s.h.engine.delivery_settings().unwrap().settings, before, "an unticked workflow changes nothing");
}

#[test]
fn deleting_a_workflow_saves_no_delivery_setup_where_there_is_none() {
    let s = setup();
    s.h.engine.delete_workflow(&s.workflow.id).unwrap();
    assert_eq!(s.h.engine.delivery_settings().unwrap().settings, None);
}

#[test]
fn a_ticked_workflow_that_is_gone_shows_as_deleted() {
    let s = setup();
    s.h.engine.save_delivery_settings(valid(&s)).unwrap();
    // An earlier version deleted workflows without unticking them.
    let db = rusqlite::Connection::open(s.h.paths.db_path()).unwrap();
    db.execute("DELETE FROM workflows WHERE id = ?1", [&s.workflow.id]).unwrap();
    assert_eq!(problems(&s.h.engine), json!([{ "code": "deliveryWorkflowGone", "params": {} }]));
}

#[test]
fn a_version_19_database_gains_the_delivery_tables_without_a_backup() {
    let h = harness_after(|_| {});
    let conn = rusqlite::Connection::open(h.paths.db_path()).unwrap();
    conn.execute_batch(
        "DROP TABLE IF EXISTS delivery_workspaces; DROP TABLE IF EXISTS project_delivery_settings;
         PRAGMA user_version=19;",
    )
    .unwrap();
    drop(conn);
    let next = relaunch(&h);
    let conn = rusqlite::Connection::open(next.paths.db_path()).unwrap();
    assert_eq!(user_version(&conn), LATEST);
    for table in ["project_delivery_settings", "delivery_workspaces"] {
        assert!(has_table(&conn, table), "{table}");
    }
    assert!(
        backups(&next.paths.data_dir).is_empty(),
        "added tables need no backup: {:?}",
        backups(&next.paths.data_dir)
    );
    assert_eq!(next.engine.delivery_settings().unwrap().settings, None);
}

#[test]
fn a_rewound_database_that_already_has_the_delivery_tables_still_opens() {
    let s = setup();
    let saved = s.h.engine.save_delivery_settings(valid(&s)).unwrap();
    rusqlite::Connection::open(s.h.paths.db_path()).unwrap().execute_batch("PRAGMA user_version=19;").unwrap();
    let next = relaunch(&s.h);
    assert_eq!(user_version(&rusqlite::Connection::open(next.paths.db_path()).unwrap()), LATEST);
    assert_eq!(next.engine.delivery_settings().unwrap(), saved);
    assert!(backups(&next.paths.data_dir).is_empty());
}

/// What migration 21 adds: how many removals of a copy failed in a row, and when to try again.
const RETRY_COLUMNS: [&str; 2] = ["attempts", "retry_at"];

fn columns(conn: &rusqlite::Connection, table: &str) -> Vec<String> {
    let mut statement = conn.prepare("SELECT name FROM pragma_table_info(?1)").unwrap();
    let names = statement.query_map([table], |r| r.get(0)).unwrap();
    names.map(Result::unwrap).collect()
}

#[test]
fn a_new_database_records_when_to_try_removing_a_copy_again() {
    let h = harness_after(|_| {});
    let conn = rusqlite::Connection::open(h.paths.db_path()).unwrap();
    assert_eq!(user_version(&conn), LATEST);
    let columns = columns(&conn, "delivery_workspaces");
    for column in RETRY_COLUMNS {
        assert!(columns.iter().any(|c| c == column), "{column} in {columns:?}");
    }
}

#[test]
fn a_version_20_database_gains_the_copy_retry_columns_without_a_backup() {
    let h = harness_after(|_| {});
    let project = h.engine.current_project().unwrap().id;
    let conn = rusqlite::Connection::open(h.paths.db_path()).unwrap();
    conn.execute_batch(
        "ALTER TABLE delivery_workspaces DROP COLUMN attempts;
         ALTER TABLE delivery_workspaces DROP COLUMN retry_at;
         PRAGMA user_version=20;",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO delivery_workspaces (work_item_id, project_id, repository, path, branch, base_branch, base_sha, \
         status, error, created_at) VALUES ('01JTASK', ?1, '/code/shop', '/data/deliveries/p/01JTASK/code', \
         'sonata/add-csv-export-01jtas', 'main', 'abc123', 'ready', 'Git failed', '2026-01-01T00:00:00.000Z')",
        [&project],
    )
    .unwrap();
    drop(conn);

    let next = relaunch(&h);

    let conn = rusqlite::Connection::open(next.paths.db_path()).unwrap();
    assert_eq!(user_version(&conn), LATEST);
    let row: (String, Option<String>, i64, Option<String>) = conn
        .query_row(
            "SELECT status, error, attempts, retry_at FROM delivery_workspaces WHERE work_item_id = '01JTASK'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(row, ("ready".into(), Some("Git failed".into()), 0, None), "the copy is kept, with no wait");
    assert!(
        backups(&next.paths.data_dir).is_empty(),
        "added columns need no backup: {:?}",
        backups(&next.paths.data_dir)
    );
}

#[test]
fn a_rewound_database_that_already_has_the_copy_retry_columns_still_opens() {
    let h = harness_after(|_| {});
    rusqlite::Connection::open(h.paths.db_path()).unwrap().execute_batch("PRAGMA user_version=20;").unwrap();

    let next = relaunch(&h);

    let conn = rusqlite::Connection::open(next.paths.db_path()).unwrap();
    assert_eq!(user_version(&conn), LATEST);
    let columns = columns(&conn, "delivery_workspaces");
    for column in RETRY_COLUMNS {
        assert_eq!(columns.iter().filter(|c| *c == column).count(), 1, "{column} in {columns:?}");
    }
    assert!(backups(&next.paths.data_dir).is_empty());
}

/// Every row of `table`, each column as SQLite keeps it.
fn rows(conn: &rusqlite::Connection, table: &str) -> Vec<Vec<rusqlite::types::Value>> {
    let mut statement = conn.prepare(&format!("SELECT * FROM {table} ORDER BY rowid")).unwrap();
    let count = statement.column_count();
    let rows = statement.query_map([], |r| (0..count).map(|i| r.get(i)).collect()).unwrap();
    rows.map(Result::unwrap).collect()
}

fn bot_task(s: &Setup, title: &str) -> sonata_core::work_items::NewWorkItem {
    sonata_core::work_items::NewWorkItem {
        parent_id: None,
        title: title.into(),
        instructions: format!("{title}, please."),
        executor: sonata_core::orchestration::Executor::Bot { handle: s.writer.handle.clone() },
        manual_start: true,
        depends_on: vec![],
        files: vec![],
        review_depth: Default::default(),
    }
}

#[test]
fn a_database_from_before_project_branches_opens_with_its_copies_unchanged() {
    let s = setup();
    let project = s.h.engine.current_project().unwrap().id;
    let task = s.h.engine.create_work_item(bot_task(&s, "Add CSV export")).unwrap();
    let store = Store::open(&s.h.paths.db_path()).unwrap();
    let path = format!("/data/deliveries/{project}/{}/code", task.id);
    let copy = DeliveryWorkspace {
        work_item_id: task.id.clone(),
        project_id: project.clone(),
        repository: "/code/shop".into(),
        path: path.clone(),
        branch: String::new(),
        base_branch: "main".into(),
        base_sha: String::new(),
        status: WorkspaceStatus::Creating,
        leftovers: None,
        error: None,
        created_at: "2026-01-01T00:00:00.000Z".into(),
        removed_at: None,
        attempts: 0,
        retry_at: None,
    };
    assert_eq!(store.claim_delivery_copy(&copy).unwrap(), None);
    store.name_delivery_copy(&task.id, "sonata/add-csv-export", &"a".repeat(40)).unwrap();
    store.delivery_copy_ready(&task.id, &path).unwrap();
    drop(store);
    let conn = rusqlite::Connection::open(s.h.paths.db_path()).unwrap();
    let copies = rows(&conn, "delivery_workspaces");
    assert_eq!(copies.len(), 1);
    conn.execute_batch("DROP TABLE delivery_turns; DROP TABLE project_branches; PRAGMA user_version=26;").unwrap();
    drop(conn);

    let next = relaunch(&s.h);

    let conn = rusqlite::Connection::open(next.paths.db_path()).unwrap();
    assert_eq!(user_version(&conn), LATEST);
    assert!(
        backups(&next.paths.data_dir).is_empty(),
        "added tables need no backup: {:?}",
        backups(&next.paths.data_dir)
    );
    assert_eq!(rows(&conn, "delivery_workspaces"), copies, "the copy is as it was");
    let branch = |id: &str, status: &str| {
        conn.execute(
            "INSERT INTO project_branches (id, project_id, repository, path, branch, base_branch, base_sha, status, \
             created_at) VALUES (?1, ?2, '/code/shop', ?3, ?4, 'main', ?5, ?6, '2026-01-01T00:00:00.000Z')",
            rusqlite::params![
                id,
                project,
                format!("/data/deliveries/{project}/branch-{id}/code"),
                format!("sonata/shop-{id}"),
                "a".repeat(40),
                status
            ],
        )
    };
    branch("b1", "ready").unwrap();
    assert!(branch("b2", "ready").is_err(), "a second ready branch");
    assert!(branch("b3", "creating").is_err(), "a branch being made beside the ready one");
    branch("b4", "retiring").unwrap();
    let turn = |id: &str, state: &str| {
        conn.execute(
            "INSERT INTO delivery_turns (work_item_id, project_id, branch_id, state, asked_at) \
             VALUES (?1, ?2, 'b1', ?3, '2026-01-01T00:00:00.000Z')",
            rusqlite::params![id, project, state],
        )
    };
    turn("t1", "holding").unwrap();
    assert!(turn("t2", "holding").is_err(), "a second holding turn");
    assert!(turn("t3", "held").is_err(), "a held turn beside a holding one");
    turn("t4", "adopted").unwrap();
    turn("t5", "adopted").unwrap();
    turn("t6", "waiting").unwrap();
    conn.execute_batch("PRAGMA user_version=26;").unwrap();
    drop(conn);

    let rewound = relaunch(&next);

    let conn = rusqlite::Connection::open(rewound.paths.db_path()).unwrap();
    assert_eq!(user_version(&conn), LATEST);
    assert!(backups(&rewound.paths.data_dir).is_empty());
    assert_eq!(rows(&conn, "delivery_workspaces"), copies);
    assert_eq!(rows(&conn, "delivery_turns").len(), 4);
}

#[tokio::test]
async fn a_root_records_the_commit_it_started_from() {
    let s = setup();
    let on_branch = s.h.engine.create_work_item(bot_task(&s, "Add CSV export")).unwrap();
    let own_copy = s.h.engine.create_work_item(bot_task(&s, "Add PDF export")).unwrap();
    let store = Store::open(&s.h.paths.db_path()).unwrap();
    let start = "a".repeat(40);

    let started = store.start_pending_work_item(&on_branch.id, Some(&s.writer.id), None, &[], None, Some(&start));
    assert!(started.unwrap().is_some(), "it started");
    let started = store.start_pending_work_item(&own_copy.id, Some(&s.writer.id), None, &[], None, None);
    assert!(started.unwrap().is_some(), "it started");

    let items = s.h.engine.list_work_items().await.unwrap();
    let started_from = |id: &str| {
        let item = items.iter().find(|w| w.id == id).expect("the task");
        assert_eq!(item.state, "working");
        item.execution.as_ref().expect("its execution").started_from.clone()
    };
    assert_eq!(started_from(&on_branch.id), Some(start));
    assert_eq!(started_from(&own_copy.id), None);
}

#[test]
fn a_git_command_that_runs_too_long_is_killed() {
    let bin = tempfile::tempdir().unwrap();
    let pid = bin.path().join("pid");
    script(&bin.path().join("git"), &format!("echo $$ > '{}'\nexec /bin/sleep 30", pid.display()));
    let started = Instant::now();
    let result = git::run(git::command(Some(bin.path().as_os_str()), None, &["status"]), Duration::from_millis(500));
    assert!(matches!(result, Err(GitError::TimedOut { .. })), "{result:?}");
    assert_eq!(result.unwrap_err().to_string(), "git status took longer than 0.5 s and was stopped");
    assert!(started.elapsed() < Duration::from_secs(10), "it did not wait for the command");
    let pid = std::fs::read_to_string(&pid).unwrap();
    let alive = Command::new("sh").args(["-c", &format!("kill -0 {}", pid.trim())]).status().unwrap().success();
    assert!(!alive, "the timed-out git is still running");
}

#[test]
fn the_engines_git_runs_no_repository_hooks() {
    let repo = git_repo();
    let ran = repo.path().join("hook-ran");
    script(&repo.path().join(".git/hooks/pre-commit"), &format!("touch '{}'\nexit 1", ran.display()));
    let mut by_engine =
        git::command(None, Some(repo.path()), &["commit", "-q", "--allow-empty", "-m", "By the engine"]);
    isolated_git(&mut by_engine);
    git::run(by_engine, git::TIMEOUT).unwrap();
    assert!(!ran.exists(), "the engine's Git ran the repository's hook");
    let mut by_user = Command::new("git");
    by_user.arg("-C").arg(repo.path()).args(["commit", "-q", "--allow-empty", "-m", "By the user"]);
    assert!(!isolated_git(&mut by_user).status().unwrap().success());
    assert!(ran.exists(), "an ordinary commit runs the hook");
}

#[test]
fn a_missing_git_is_named_as_missing() {
    let empty = tempfile::tempdir().unwrap();
    let result = git::run(git::command(Some(empty.path().as_os_str()), None, &["--version"]), git::TIMEOUT);
    let error = result.unwrap_err();
    assert!(matches!(error, GitError::Missing), "{error:?}");
    assert_eq!(error.to_string(), "Sonata can't find Git. Install Git, or add it to your shell's PATH.");
}

#[test]
fn a_failed_git_command_returns_gits_own_words() {
    let plain = tempfile::tempdir().unwrap();
    let result = git::run(git::command(None, Some(plain.path()), &["rev-parse", "--show-toplevel"]), git::TIMEOUT);
    match result {
        Err(GitError::Failed { command, message, .. }) => {
            assert_eq!(command, "rev-parse --show-toplevel");
            assert!(message.contains("not a git repository"), "{message}");
        }
        other => panic!("expected Git's error, got {other:?}"),
    }
    let repo = git_repo();
    let inside = git::run(git::command(None, Some(repo.path()), &["rev-parse", "--is-inside-work-tree"]), git::TIMEOUT);
    assert_eq!(inside.unwrap(), "true\n");
}

// The setup check.

const CHECK_TITLE: &str = "Check delivery setup";

/// Settings that leave a bot nothing to check: no test command and no browser testing.
fn engine_only(s: &Setup) -> DeliverySettingsInput {
    DeliverySettingsInput { test_command: String::new(), browser_qa: false, ..valid(s) }
}

fn check(engine: &Engine) -> sonata_core::Result<DeliveryView> {
    engine.check_delivery_setup(CHECK_TITLE)
}

/// A value as the UI gets it: a status or a result is a word.
fn word(value: impl serde::Serialize) -> String {
    serde_json::to_value(value).unwrap().as_str().expect("a word").to_string()
}

fn status(view: &DeliveryView) -> String {
    word(view.check.status)
}

/// Each check item's name and result, in order.
fn results(view: &DeliveryView) -> Vec<(String, String)> {
    view.check.items.iter().map(|item| (item.name.clone(), word(item.result))).collect()
}

fn named(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs.iter().map(|(name, result)| (name.to_string(), result.to_string())).collect()
}

fn item<'a>(view: &'a DeliveryView, name: &str) -> &'a CheckItem {
    view.check.items.iter().find(|item| item.name == name).unwrap_or_else(|| panic!("no {name} item: {view:?}"))
}

/// An item's result and the rules it found broken, as the UI gets them.
fn failure(view: &DeliveryView, name: &str) -> (String, Value) {
    let item = item(view, name);
    (word(item.result), serde_json::to_value(&item.problems).unwrap())
}

fn project_deliveries(s: &Setup) -> std::path::PathBuf {
    s.h.paths.data_dir.join("deliveries").join(s.h.engine.current_project().unwrap().id)
}

fn worktrees(repo: &GitRepo) -> Vec<String> {
    let list = repo.git(&["worktree", "list", "--porcelain"]);
    list.lines().filter_map(|line| line.strip_prefix("worktree ")).map(str::to_string).collect()
}

fn refs(repo: &GitRepo) -> String {
    repo.git(&["for-each-ref", "--format=%(refname) %(objectname)"])
}

/// A folder name a check's throwaway copy has.
fn check_folder() -> String {
    format!("check-{}", sonata_core::ids::new_id())
}

async fn task_of(s: &Setup, id: &str) -> sonata_core::work_items::WorkItem {
    s.h.engine.list_work_items().await.unwrap().into_iter().find(|w| w.id == id).expect("the check task")
}

/// The check task's conversation, its bot's CLI started.
async fn check_session(s: &Setup, id: &str) -> Session {
    let task = task_of(s, id).await;
    let session = task.primary_session_id.expect("the check task started");
    let session = s.h.engine.find_session_view(&session).await.unwrap().session;
    s.h.engine.pump_session(&session.id).await;
    session
}

/// The first message the check task's bot got.
async fn first_message(s: &Setup, id: &str) -> Message {
    let session = check_session(s, id).await;
    let messages = s.h.engine.session_messages(&session.id).unwrap();
    messages.into_iter().find(|m| m.recipient_session.as_ref() == Some(&session.id)).expect("the task's message")
}

/// Where the check task's copy keeps its bots' evidence.
fn evidence_folder(s: &Setup, id: &str) -> std::path::PathBuf {
    let row = Store::open(&s.h.paths.db_path()).unwrap().delivery_copy(id).unwrap().expect("the task's copy");
    Path::new(&row.path).with_file_name("evidence")
}

/// The check task's folder, which holds its copy and its evidence, is still there.
fn task_folder_exists(s: &Setup, id: &str) -> bool {
    project_deliveries(s).join(id).exists()
}

/// The check task's bot writes `files` (name and text) into its evidence folder and hands in a version 2 `qa_probe`
/// receipt with `checks`, which cite them by their full paths, as the check's instructions show it: no candidate.
async fn report(s: &Setup, id: &str, verdict: &str, files: &[(&str, &str)], checks: Value) {
    let receipt = json!({ "version": 2, "stage": "qa_probe", "verdict": verdict, "specs": [], "checks": checks,
        "coverage": [], "limitations": [] });
    hand_in_receipt(s, id, files, receipt).await;
}

/// A version 1 `qa_probe` receipt with `checks`, which names the check task's copy as its candidate.
fn version_1(s: &Setup, id: &str, verdict: &str, checks: Value) -> Value {
    let sha = s.repo.git(&["rev-parse", "main"]);
    json!({
        "version": 1, "stage": "qa_probe", "verdict": verdict,
        "candidate": { "repository": canonical(s.repo.path()), "worktree": evidence_folder(s, id).with_file_name("code"),
            "branch": "sonata/check", "base_sha": sha, "head_sha": sha, "dirty": false },
        "specs": [], "checks": checks, "coverage": []
    })
}

/// The check task's bot writes `files` (name and text) into its evidence folder and hands in `receipt`, in which
/// `<evidence>` stands for that folder.
async fn hand_in_receipt(s: &Setup, id: &str, files: &[(&str, &str)], receipt: Value) {
    let session = check_session(s, id).await;
    let folder = evidence_folder(s, id);
    let mut paths = Vec::new();
    for (name, text) in files {
        std::fs::write(folder.join(name), text).unwrap();
        paths.push(folder.join(name).display().to_string());
    }
    let receipt = serde_json::to_string(&receipt).unwrap().replace("<evidence>", &folder.display().to_string());
    let receipt = serde_json::from_str(&receipt).unwrap();
    let pane = pane(&s.h, &session);
    let command = bridge_proto::BridgeCommand::Result {
        receipt: Some(receipt),
        body: "Checked the setup.".into(),
        files: paths,
        outcome: None,
        verdict: None,
        decision: None,
        lesson: None,
    };
    let response = s.h.engine.handle_bridge(request(&pane, command)).await;
    assert!(response.ok, "{response:?}");
    finish_turn(&s.h, &pane).await;
    assert_eq!(task_of(s, id).await.state, "finished");
}

fn tests_passed() -> Value {
    json!({ "name": "tests", "command": "npm test", "exit_code": 0, "status": "passed",
        "evidence": ["<evidence>/tests.log"] })
}

fn browser_passed() -> Value {
    json!({ "name": "browser", "status": "passed", "evidence": ["<evidence>/page.png"] })
}

#[tokio::test]
async fn the_engine_checks_pass_on_a_good_repository_and_no_task_is_made_with_nothing_for_a_bot_to_check() {
    let s = setup();
    s.repo.git(&["remote", "add", "origin", "https://git.example.com/acme/shop.git"]);
    let input = DeliverySettingsInput { publication: drafts("origin", "main"), ..engine_only(&s) };
    s.h.engine.save_delivery_settings(input).unwrap();
    // A fake `gh`, signed in, that logs what it is asked: the setup check asks no real one.
    let fakes = tempfile::tempdir().unwrap();
    let (gh, asked) = (fakes.path().join("gh"), fakes.path().join("gh.log"));
    script(&gh, &format!("printf '%s\\n' \"$*\" >> '{}'", asked.display()));
    s.h.engine.set_forge_resolver(std::sync::Arc::new(move |name: &str| (name == "gh").then(|| gh.clone())));
    let before = s.h.engine.delivery_settings().unwrap();
    assert_eq!((status(&before), before.check.items.len(), before.check.task_id), ("not_checked".into(), 0, None));

    let view = check(&s.h.engine).unwrap();

    assert_eq!(
        results(&view),
        named(&[
            ("repository", "passed"),
            ("copy", "passed"),
            ("roles", "passed"),
            ("publication", "passed"),
            ("forge", "passed"),
            ("tests", "skipped"),
            ("browser", "skipped"),
        ])
    );
    assert_eq!(std::fs::read_to_string(&asked).unwrap(), "auth status --hostname=git.example.com\n", "the fake gh");
    assert_eq!((status(&view), view.check.task_id.clone()), ("passed".into(), None));
    assert!(view.check.checked_at.is_some());
    assert!(view.check.items.iter().all(|i| i.problems.is_empty() && !i.missing && i.evidence.is_empty()));
    assert!(s.h.engine.list_work_items().await.unwrap().is_empty(), "no bot has anything to check");
    assert_eq!(s.h.engine.delivery_settings().unwrap(), view, "reading the settings gives the same check");
}

/// A home folder of fixtures, never the user's own: Claude Code's configuration with a server of the user's and one
/// of a folder's, and Codex's with a server that is on and one that is off. Their values stand for secrets.
fn user_home() -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(home.path().join(".codex")).unwrap();
    let claude = json!({
        "mcpServers": { "playwright": { "command": "npx", "env": { "API_KEY": "sk-claude-secret" } } },
        "projects": { "/Users/someone/shop": { "mcpServers": { "folder-only": { "command": "x" } } } }
    });
    std::fs::write(home.path().join(".claude.json"), claude.to_string()).unwrap();
    let codex = "[mcp_servers.node_repl]\ncommand = \"node\"\nargs = [\"--token\", \"codex-arg-secret\"]\n\n\
                 [mcp_servers.node_repl.env]\nTOKEN = \"codex-env-secret\"\n\n\
                 [mcp_servers.turned_off]\ncommand = \"off\"\nenabled = false\n";
    std::fs::write(home.path().join(".codex/config.toml"), codex).unwrap();
    home
}

/// The user's own MCP servers the check named, each with its provider, as the UI gets them.
fn servers(view: &DeliveryView) -> Vec<(String, String)> {
    view.check.mcp_servers.iter().map(|s| (s.name.clone(), word(s.provider))).collect()
}

#[test]
fn the_setup_check_names_the_users_own_mcp_servers_as_a_notice_not_a_problem() {
    let s = setup();
    let home = user_home();
    s.h.engine.set_mcp_configs(McpConfigs::in_home(home.path()));
    s.h.engine.save_delivery_settings(engine_only(&s)).unwrap();
    assert!(s.h.engine.delivery_settings().unwrap().check.mcp_servers.is_empty(), "read by the check, not before");

    let view = check(&s.h.engine).unwrap();

    assert_eq!(servers(&view), named(&[("playwright", "claude"), ("node_repl", "codex")]));
    assert_eq!(status(&view), "passed");
    assert!(view.check.items.iter().all(|i| i.result != CheckResult::Failed && i.problems.is_empty()));
    let shown = serde_json::to_string(&view).unwrap();
    assert!(!shown.contains("secret") && !shown.contains("npx"), "names only: {shown}");
    std::fs::remove_file(home.path().join(".claude.json")).unwrap();
    assert_eq!(s.h.engine.delivery_settings().unwrap(), view, "what the check found stays with it");
}

#[test]
fn the_setup_check_reads_the_setup_of_the_delivery_bots_providers_only() {
    let s = setup();
    let home = user_home();
    s.h.engine.set_mcp_configs(McpConfigs::in_home(home.path()));
    let codex_roles = DeliveryRoles { writer: None, ..valid(&s).roles };
    s.h.engine
        .save_delivery_settings(DeliverySettingsInput { roles: codex_roles, workflows: vec![], ..engine_only(&s) })
        .unwrap();
    assert_eq!(servers(&check(&s.h.engine).unwrap()), named(&[("node_repl", "codex")]));

    let by_workflow = DeliverySettingsInput { roles: DeliveryRoles::default(), ..engine_only(&s) };
    s.h.engine.save_delivery_settings(by_workflow).unwrap();
    let view = check(&s.h.engine).unwrap();
    assert_eq!(
        servers(&view),
        named(&[("playwright", "claude"), ("node_repl", "codex")]),
        "the bots of a ticked workflow's steps deliver too"
    );
}

#[test]
fn a_missing_or_unreadable_config_gives_no_notice_and_does_not_fail_the_check() {
    let s = setup();
    s.h.engine.save_delivery_settings(engine_only(&s)).unwrap();
    assert!(check(&s.h.engine).unwrap().check.mcp_servers.is_empty(), "no configs given: nothing is read");

    let home = tempfile::tempdir().unwrap();
    std::fs::write(home.path().join(".claude.json"), "{ \"mcpServers\": { \"playwright\": ").unwrap();
    s.h.engine.set_mcp_configs(McpConfigs::in_home(home.path()));
    let view = check(&s.h.engine).unwrap();
    assert!(view.check.mcp_servers.is_empty(), "{:?}", view.check.mcp_servers);
    assert_eq!(status(&view), "passed");
}

#[test]
fn a_setup_check_recorded_before_mcp_servers_were_read_names_none() {
    let probe: DeliveryProbe =
        serde_json::from_value(json!({ "settings_hash": "abc", "started_at": "2026-12-01T10:00:00Z", "engine": [] }))
            .unwrap();
    assert!(probe.mcp_servers.is_empty());
    assert!(!serde_json::to_string(&probe).unwrap().contains("mcp_servers"), "an empty list is left out");
}

#[test]
fn the_repository_check_names_a_base_branch_that_is_gone_and_no_copy_is_tried() {
    let s = setup();
    s.repo.git(&["branch", "develop"]);
    s.h.engine
        .save_delivery_settings(DeliverySettingsInput { base_branch: "develop".into(), ..engine_only(&s) })
        .unwrap();
    s.repo.git(&["branch", "-D", "develop"]);

    let view = check(&s.h.engine).unwrap();

    let gone = json!([{ "code": "deliveryBaseBranchUnknown", "params": { "branch": "develop" } }]);
    assert_eq!(failure(&view, "repository"), ("failed".into(), gone));
    assert_eq!(word(item(&view, "copy").result), "skipped");
    assert_eq!(status(&view), "problems");
    assert_eq!(worktrees(&s.repo).len(), 1);
}

#[test]
fn the_repository_check_names_a_repository_that_moved() {
    let s = setup();
    let holder = tempfile::tempdir().unwrap();
    let code = holder.path().join("shop");
    std::fs::create_dir(&code).unwrap();
    git_in(&code, &["init", "-q"]);
    git_in(&code, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    git_in(&code, &["commit", "-q", "--allow-empty", "-m", "First"]);
    let input = DeliverySettingsInput { repository: code.display().to_string(), ..engine_only(&s) };
    let saved = s.h.engine.save_delivery_settings(input).unwrap().settings.unwrap().repository;
    std::fs::rename(&code, holder.path().join("moved")).unwrap();

    let view = check(&s.h.engine).unwrap();

    let moved = json!([{ "code": "deliveryRepositoryNotGit", "params": { "path": saved } }]);
    assert_eq!(failure(&view, "repository"), ("failed".into(), moved));
    assert_eq!(word(item(&view, "copy").result), "skipped");
    assert_eq!(status(&view), "problems");
}

#[test]
fn the_roles_check_warns_on_the_company_rule_a_bot_edit_broke_and_the_setup_passes() {
    let s = setup();
    s.h.engine.save_delivery_settings(engine_only(&s)).unwrap();
    s.h.engine.update_bot(&s.qa.id, claude_bot("Tester")).unwrap();

    let view = check(&s.h.engine).unwrap();

    let same = json!([{ "code": "deliveryTesterSameVendor", "params": { "vendor": "Anthropic" } }]);
    assert_eq!(failure(&view, "roles"), ("warning".into(), same));
    assert_eq!(item(&view, "roles").detail, None);
    assert_eq!(word(item(&view, "repository").result), "passed");
    assert_eq!(status(&view), "passed", "advice is no problem");
}

#[tokio::test]
async fn the_roles_check_fails_on_a_role_whose_bot_left_and_names_the_advice_beside_it() {
    let s = setup();
    s.h.engine.save_delivery_settings(engine_only(&s)).unwrap();
    s.h.engine.update_bot(&s.reviewer.id, claude_bot("Reviewer")).unwrap();
    s.h.engine.delete_bot(&s.qa.id).await.unwrap();

    let view = check(&s.h.engine).unwrap();

    let broken = json!([
        { "code": "deliveryRoleMissing", "params": { "role": "qa" } },
        { "code": "deliveryReviewerSameVendor", "params": { "vendor": "Anthropic" } },
    ]);
    assert_eq!(failure(&view, "roles"), ("failed".into(), broken));
    assert_eq!(status(&view), "problems");
}

#[test]
fn the_publication_check_names_a_push_address_that_changed() {
    let s = setup();
    s.repo.git(&["remote", "add", "origin", "https://git.example.com/acme/shop.git"]);
    let input = DeliverySettingsInput { publication: drafts("origin", "main"), ..engine_only(&s) };
    s.h.engine.save_delivery_settings(input).unwrap();

    s.repo.git(&["remote", "set-url", "origin", "https://git.example.com/acme/other.git"]);
    let view = check(&s.h.engine).unwrap();
    let changed = item(&view, "publication");
    assert_eq!(
        (word(changed.result), changed.detail.as_deref(), changed.problems.len()),
        ("failed".into(), Some("https://git.example.com/acme/other.git"), 0)
    );
    assert_eq!(status(&view), "problems");

    s.repo.git(&["remote", "set-url", "--add", "--push", "origin", "https://git.example.com/acme/shop.git"]);
    s.repo.git(&["remote", "set-url", "--add", "--push", "origin", "https://mirror.example.com/acme/shop.git"]);
    let unsupported = json!([{ "code": "deliveryRemoteUnsupported", "params": { "remote": "origin" } }]);
    assert_eq!(failure(&check(&s.h.engine).unwrap(), "publication"), ("failed".into(), unsupported));

    s.repo.git(&["remote", "remove", "origin"]);
    let unknown = json!([{ "code": "deliveryRemoteUnknown", "params": { "remote": "origin" } }]);
    assert_eq!(failure(&check(&s.h.engine).unwrap(), "publication"), ("failed".into(), unknown));
}

#[test]
fn the_publication_check_fails_on_a_repository_recorded_without_its_https_port_until_setup_is_saved_again() {
    let s = setup();
    let address = "https://git.example.com:8443/acme/shop.git";
    s.repo.git(&["remote", "add", "origin", address]);
    let input = DeliverySettingsInput { publication: drafts("origin", "main"), ..engine_only(&s) };
    let saved = s.h.engine.save_delivery_settings(input.clone()).unwrap().settings.unwrap();
    assert_eq!(saved.publication.as_ref().map(|p| p.repository.as_str()), Some("git.example.com:8443/acme/shop"));
    // As a version that dropped an https address's port recorded it.
    let mut earlier = saved;
    earlier.publication.as_mut().unwrap().repository = "git.example.com/acme/shop".into();
    Store::open(&s.h.paths.db_path()).unwrap().save_delivery_settings(&earlier).unwrap();

    let view = check(&s.h.engine).unwrap();

    let stale = item(&view, "publication");
    assert_eq!(
        (word(stale.result), stale.detail.as_deref(), stale.problems.len()),
        ("failed".into(), Some(address), 0)
    );
    assert_eq!(status(&view), "problems");

    s.h.engine.save_delivery_settings(input).unwrap();
    assert_eq!(word(item(&check(&s.h.engine).unwrap(), "publication").result), "passed", "saved again");
}

#[test]
fn with_separate_copies_off_no_bots_and_no_pull_requests_those_checks_are_skipped() {
    let s = setup();
    let input = DeliverySettingsInput { separate_copies: false, roles: DeliveryRoles::default(), ..engine_only(&s) };
    s.h.engine.save_delivery_settings(input).unwrap();

    let view = check(&s.h.engine).unwrap();

    assert_eq!(
        results(&view),
        named(&[
            ("repository", "passed"),
            ("copy", "skipped"),
            ("roles", "skipped"),
            ("publication", "skipped"),
            ("forge", "skipped"),
            ("tests", "skipped"),
            ("browser", "skipped"),
        ])
    );
    assert_eq!(status(&view), "passed");
    assert!(!project_deliveries(&s).exists(), "no copy, so no folder for one");
}

#[test]
fn the_copy_check_leaves_no_worktree_ref_or_folder_behind() {
    let s = setup();
    s.repo.git(&["checkout", "-q", "-b", "wip"]);
    std::fs::write(s.repo.path().join("README.md"), "# Shop\n\nEdited by the user.\n").unwrap();
    std::fs::write(s.repo.path().join("staged.txt"), "staged\n").unwrap();
    s.repo.git(&["add", "staged.txt"]);
    std::fs::write(s.repo.path().join("notes.txt"), "untracked\n").unwrap();
    s.h.engine.save_delivery_settings(engine_only(&s)).unwrap();
    let (before, refs_before, worktrees_before) = (checkout(&s.repo), refs(&s.repo), worktrees(&s.repo));

    let view = check(&s.h.engine).unwrap();

    assert_eq!(word(item(&view, "copy").result), "passed");
    assert_eq!(checkout(&s.repo), before);
    assert_eq!(refs(&s.repo), refs_before, "a detached copy makes no branch");
    assert_eq!(worktrees(&s.repo), worktrees_before);
    let records = s.repo.path().join(".git/worktrees");
    assert!(!records.exists() || std::fs::read_dir(&records).unwrap().next().is_none(), "Git's record is gone");
    let left: Vec<_> = std::fs::read_dir(project_deliveries(&s)).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert!(left.is_empty(), "the throwaway copy's folder is gone: {left:?}");
}

#[test]
fn the_next_check_cleans_up_what_a_crashed_check_left_and_nothing_else() {
    let s = setup();
    s.h.engine.save_delivery_settings(engine_only(&s)).unwrap();
    let project = project_deliveries(&s);
    std::fs::create_dir_all(&project).unwrap();
    let project = project.canonicalize().unwrap();
    let base = s.repo.git(&["rev-parse", "main"]);
    let add = |folder: &Path| s.repo.git(&["worktree", "add", "-q", "--detach", &folder.display().to_string(), &base]);
    // A copy the crash left registered, and one whose folder is gone while Git still lists it.
    let stale = project.join(check_folder());
    add(&stale);
    let gone = project.join(check_folder());
    add(&gone);
    std::fs::remove_dir_all(&gone).unwrap();
    // Names a check never writes, and a link to the user's own worktree.
    let elsewhere = tempfile::tempdir().unwrap();
    let theirs = elsewhere.path().join("feature");
    s.repo.git(&["worktree", "add", "-q", "-b", "feature", &theirs.display().to_string(), "main"]);
    std::fs::write(theirs.join("notes.txt"), "the user's own notes\n").unwrap();
    let theirs = canonical(&theirs);
    let unlike = [project.join("check-notes"), project.join(check_folder().to_lowercase())];
    for folder in &unlike {
        std::fs::create_dir(folder).unwrap();
        std::fs::write(folder.join("keep.txt"), "keep me\n").unwrap();
    }
    let linked = project.join(check_folder());
    std::os::unix::fs::symlink(&theirs, &linked).unwrap();
    let theirs_before = files(Path::new(&theirs));

    let view = check(&s.h.engine).unwrap();

    assert_eq!(word(item(&view, "copy").result), "passed");
    assert!(!stale.exists(), "the stale copy is removed");
    assert_eq!(worktrees(&s.repo), vec![canonical(s.repo.path()), theirs.clone()], "both stale records are gone");
    for folder in &unlike {
        assert!(folder.join("keep.txt").exists(), "{} is left alone", folder.display());
    }
    assert!(std::fs::symlink_metadata(&linked).unwrap().file_type().is_symlink(), "the link is left alone");
    assert_eq!(files(Path::new(&theirs)), theirs_before, "and the user's worktree is intact");
}

#[tokio::test]
async fn a_check_copy_a_crash_left_is_cleaned_up_at_the_next_launch() {
    let s = setup();
    s.h.engine.save_delivery_settings(engine_only(&s)).unwrap();
    let project = project_deliveries(&s);
    std::fs::create_dir_all(&project).unwrap();
    let project = project.canonicalize().unwrap();
    let stale = project.join(check_folder());
    let base = s.repo.git(&["rev-parse", "main"]);
    s.repo.git(&["worktree", "add", "-q", "--detach", &stale.display().to_string(), &base]);

    let next = relaunch(&s.h);
    let fresh = project.join(check_folder());
    std::fs::create_dir(&fresh).unwrap();
    next.engine.recover().await.unwrap();

    assert!(!stale.exists(), "the stale copy is removed");
    assert_eq!(worktrees(&s.repo), vec![canonical(s.repo.path())], "and unregistered");
    assert!(fresh.exists(), "a check this run is making is left alone");
}

#[tokio::test]
async fn the_check_task_goes_to_the_tester_and_works_in_its_own_copy() {
    let s = setup();
    let settings = s.h.engine.save_delivery_settings(valid(&s)).unwrap().settings.unwrap();

    let view = check(&s.h.engine).unwrap();

    assert_eq!(status(&view), "checking");
    assert_eq!(
        results(&view),
        named(&[
            ("repository", "passed"),
            ("copy", "passed"),
            ("roles", "passed"),
            ("publication", "skipped"),
            ("forge", "skipped"),
        ]),
        "the bot's checks come once its task is finished"
    );
    let id = view.check.task_id.clone().expect("a check task");
    let task = task_of(&s, &id).await;
    assert_eq!((task.title.as_str(), task.state.as_str(), task.parent_id), (CHECK_TITLE, "working", None));
    assert_eq!(s.h.engine.sessions_of(&s.qa.id).unwrap().len(), 1, "the tester checks");
    assert!(s.h.engine.sessions_of(&s.writer.id).unwrap().is_empty());
    let code = Path::new(&canonical(&project_deliveries(&s))).join(&id).join("code").display().to_string();
    let body = first_message(&s, &id).await.body;
    let instructions = sonata_core::workflow::prompts::setup_check_instructions(&settings);
    assert!(body.starts_with(&format!("{instructions}\n\nCode:\nWork in the copy of the code at `{code}`")), "{body}");
    assert!(body.contains("`qa_probe`") && body.contains("`npm test`") && body.contains("screenshot"), "{body}");
    assert_eq!(view.copies, 1, "the check task has its own copy");
}

#[tokio::test]
async fn the_check_task_is_not_asked_to_commit_while_a_delivery_is() {
    let s = setup();
    s.h.engine.save_delivery_settings(valid(&s)).unwrap();
    let id = check(&s.h.engine).unwrap().check.task_id.expect("a check task");
    let executor = sonata_core::orchestration::Executor::Workflow { name: s.workflow.name.clone() };
    let delivery = sonata_core::work_items::NewWorkItem {
        parent_id: None,
        title: "Add CSV export".into(),
        instructions: "Add CSV export, please.".into(),
        executor,
        manual_start: false,
        depends_on: vec![],
        files: vec![],
        review_depth: Default::default(),
    };
    s.h.engine.create_work_item(delivery).unwrap();

    let body = first_message(&s, &id).await.body;
    let leave = format!("\nLeave `{}` as it is: the user works in it.\n", canonical(s.repo.path()));
    assert!(body.contains(&leave) && !body.contains("Commit your changes"), "{body}");
    assert!(
        body.contains(&format!("\n{OWN_DESKTOP}\n{OWN_PROGRAMS}\n")),
        "the check's bot stays off the user's desktop and programs too: {body}"
    );
    let [writer] = &s.h.engine.sessions_of(&s.writer.id).unwrap()[..] else { panic!("one writer session") };
    let messages = s.h.engine.session_messages(&writer.id).unwrap();
    let request = messages.iter().find(|m| m.recipient_session.as_ref() == Some(&writer.id)).expect("its request");
    assert!(
        request.body.contains(
            "\nCommit your changes there and do not push: the user decides when this branch is pushed, once the \
             deliveries on it are done. "
        ),
        "{}",
        request.body
    );
}

#[tokio::test]
async fn the_check_task_is_told_no_lessons_while_a_delivery_is() {
    let lessons = "Lessons kept by the user from earlier work in this project.";
    let s = setup();
    s.h.engine.save_delivery_settings(valid(&s)).unwrap();
    s.h.engine.add_lesson("Check the /legacy pages too.").unwrap();
    let id = check(&s.h.engine).unwrap().check.task_id.expect("a check task");
    let executor = sonata_core::orchestration::Executor::Workflow { name: s.workflow.name.clone() };
    let delivery = sonata_core::work_items::NewWorkItem {
        parent_id: None,
        title: "Add CSV export".into(),
        instructions: "Add CSV export, please.".into(),
        executor,
        manual_start: false,
        depends_on: vec![],
        files: vec![],
        review_depth: Default::default(),
    };
    s.h.engine.create_work_item(delivery).unwrap();

    let body = first_message(&s, &id).await.body;
    assert!(body.contains("\nCode:\n") && !body.contains(lessons), "{body}");
    // Work started from the check, in its copy, gets none either.
    let part = sonata_core::work_items::NewWorkItem {
        parent_id: Some(id.clone()),
        title: "Try the browser".into(),
        instructions: "Try the browser, please.".into(),
        executor: sonata_core::orchestration::Executor::Bot { handle: s.writer.handle.clone() },
        manual_start: false,
        depends_on: vec![],
        files: vec![],
        review_depth: Default::default(),
    };
    let part = s.h.engine.create_work_item(part).unwrap();
    settle().await;
    let part = task_of(&s, &part.id).await.execution.and_then(|t| t.request_message_id).expect("the part started");
    let brief = Store::open(&s.h.paths.db_path()).unwrap().get_message(&part).unwrap().expect("its brief").body;
    assert!(brief.contains("\nCode:\n") && !brief.contains(lessons), "{brief}");
    let mut requests = vec![];
    for writer in s.h.engine.sessions_of(&s.writer.id).unwrap() {
        let messages = s.h.engine.session_messages(&writer.id).unwrap();
        let received = messages.into_iter().filter(|m| m.recipient_session.as_ref() == Some(&writer.id));
        requests.extend(received.map(|m| m.body).filter(|body| body.contains("Add CSV export, please.")));
    }
    let [request] = &requests[..] else { panic!("one delivery request: {requests:?}") };
    assert!(request.contains(&format!("{lessons} They are notes")), "{request}");
}

#[tokio::test]
async fn without_a_tester_the_writer_checks() {
    let s = setup();
    let roles = DeliveryRoles { qa: None, ..valid(&s).roles };
    s.h.engine.save_delivery_settings(DeliverySettingsInput { roles, browser_qa: false, ..valid(&s) }).unwrap();

    let id = check(&s.h.engine).unwrap().check.task_id.expect("a check task");

    let task = task_of(&s, &id).await;
    let sessions = s.h.engine.sessions_of(&s.writer.id).unwrap();
    assert_eq!(
        sessions.iter().map(|session| Some(&session.id)).collect::<Vec<_>>(),
        vec![task.primary_session_id.as_ref()]
    );
    let body = first_message(&s, &id).await.body;
    let (asked, _) = body.split_once("\n\nCode:").expect("the Code section");
    assert!(asked.contains("`npm test`") && !asked.contains("browser"), "only the tests are asked: {body}");
}

#[tokio::test]
async fn without_a_tester_or_a_writer_the_bot_checks_are_refused() {
    let s = setup();
    let roles = DeliveryRoles { writer: None, reviewer: Some(s.reviewer.id.clone()), qa: None };
    s.h.engine
        .save_delivery_settings(DeliverySettingsInput { roles, test_command: String::new(), ..valid(&s) })
        .unwrap();

    assert_eq!(refused(check(&s.h.engine)), refusal("deliveryCheckNoBot", json!({})));
    assert_eq!(status(&s.h.engine.delivery_settings().unwrap()), "not_checked");
    assert!(s.h.engine.list_work_items().await.unwrap().is_empty());
}

/// The check task's card says what Delivery setup says of the check: tests that ran with one failing are a notice there,
/// though the tester's receipt calls them `failed`, so the task that found them did not fail. A check that found a
/// problem keeps the verdict its tester reported.
#[tokio::test]
async fn the_check_tasks_card_agrees_with_delivery_setup_when_tests_already_fail() {
    let s = setup();
    s.h.engine.save_delivery_settings(valid(&s)).unwrap();
    let id = check(&s.h.engine).unwrap().check.task_id.unwrap();
    let failing = json!({ "name": "tests", "command": "npm test", "exit_code": 1, "status": "failed",
            "reason": "1 of 12 tests fails: rounds the total.", "evidence": ["<evidence>/tests.log"] });
    let files = [("tests.log", "11 passing, 1 failing"), ("page.png", "a page")];
    report(&s, &id, "failed", &files, json!([failing, browser_passed()])).await;

    let view = s.h.engine.delivery_settings().unwrap();
    assert_eq!((status(&view), word(item(&view, "tests").result)), ("passed".to_string(), "already_failing".into()));
    let task = task_of(&s, &id).await;
    assert_eq!(task.outcome.as_deref(), Some("succeeded"), "Delivery setup says the setup passed its check");
    let receipts = s.h.engine.receipt_records(task.result_message_id.as_deref().unwrap()).unwrap();
    assert_eq!(word(receipts[0].report.verdict), "failed", "the tester's receipt stays as it handed it in");

    let id = check(&s.h.engine).unwrap().check.task_id.unwrap();
    let browser_failed = json!({ "name": "browser", "status": "failed", "reason": "The page did not load.",
            "evidence": ["<evidence>/page.png"] });
    report(&s, &id, "failed", &files, json!([failing, browser_failed])).await;
    assert_eq!(status(&s.h.engine.delivery_settings().unwrap()), "problems");
    assert_eq!(task_of(&s, &id).await.outcome.as_deref(), Some("failed"), "the browser did not work");
}

#[tokio::test]
async fn a_qa_probe_receipt_gives_the_tests_and_browser_results() {
    let s = setup();
    s.h.engine.save_delivery_settings(valid(&s)).unwrap();
    let id = check(&s.h.engine).unwrap().check.task_id.unwrap();
    let browser_failed = json!({ "name": "browser", "status": "failed", "reason": "No browser tool is available.",
            "evidence": ["<evidence>/page.png"] });
    let files = [("tests.log", "All 12 tests passed"), ("page.png", "no page")];

    report(&s, &id, "failed", &files, json!([tests_passed(), browser_failed])).await;

    let view = s.h.engine.delivery_settings().unwrap();
    assert_eq!(
        results(&view),
        named(&[
            ("repository", "passed"),
            ("copy", "passed"),
            ("roles", "passed"),
            ("publication", "skipped"),
            ("forge", "skipped"),
            ("tests", "passed"),
            ("browser", "failed"),
        ])
    );
    assert_eq!(status(&view), "problems");
    let (tests, browser) = (item(&view, "tests"), item(&view, "browser"));
    assert_eq!((tests.detail.as_deref(), tests.missing), (None, false));
    assert_eq!((browser.detail.as_deref(), browser.missing), (Some("No browser tool is available."), false));
    let [log] = &tests.evidence[..] else { panic!("one file: {:?}", tests.evidence) };
    assert_eq!((log.name.as_str(), log.sha256.as_deref()), ("tests.log", Some(hash(b"All 12 tests passed").as_str())));
    assert!(log.path.contains("/result-evidence/"), "the engine's own snapshot: {}", log.path);
    assert!(!task_folder_exists(&s, &id), "the copy is gone with its task");
    assert_eq!(std::fs::read_to_string(&log.path).unwrap(), "All 12 tests passed");
    assert_eq!(browser.evidence.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), vec!["page.png"]);

    let again = check(&s.h.engine).unwrap().check.task_id.unwrap();
    assert_ne!(again, id);
    let files = [("tests.log", "All 12 tests passed"), ("page.png", "a page")];
    report(&s, &again, "passed", &files, json!([tests_passed(), browser_passed()])).await;
    let view = s.h.engine.delivery_settings().unwrap();
    assert_eq!((status(&view), view.check.task_id.as_deref()), ("passed".into(), Some(again.as_str())));
}

/// The tests' and the browser's items quote the bot that checked them, so Delivery setup names it, by its handle: the
/// bot that handed in the check's receipt. No bot while the check runs, and none once that bot is gone.
#[tokio::test]
async fn the_check_names_the_bot_that_reported_the_tests_and_the_browser() {
    let s = setup();
    s.h.engine.save_delivery_settings(valid(&s)).unwrap();
    let running = check(&s.h.engine).unwrap();
    assert_eq!(running.check.reported_by, None, "no bot has reported yet");
    assert!(serde_json::to_value(&running).unwrap()["check"].get("reported_by").is_none());
    let id = running.check.task_id.unwrap();
    let failing = json!({ "name": "tests", "command": "npm test", "exit_code": 1, "status": "failed",
            "reason": "1 of 4 tests fails: keeps the zero in small cents.", "evidence": ["<evidence>/tests.log"] });
    let files = [("tests.log", "3 passing, 1 failing"), ("page.png", "a page")];
    report(&s, &id, "failed", &files, json!([failing, browser_passed()])).await;

    let view = s.h.engine.delivery_settings().unwrap();
    assert_eq!(view.check.reported_by.as_deref(), Some(s.qa.handle.as_str()));
    assert_eq!(serde_json::to_value(&view).unwrap()["check"]["reported_by"], json!(s.qa.handle));

    s.h.engine.delete_bot(&s.qa.id).await.unwrap();
    assert_eq!(s.h.engine.delivery_settings().unwrap().check.reported_by, None);
}

/// A program as the fake table lists it, working in `folder`: its command line, and the socket and pane it carries.
fn fake_program(folder: &Path, argv: &[&str], socket: Option<&Path>, pane: &str) -> processes::FakeProcess {
    let info = processes::Info {
        argv: argv.iter().map(|arg| arg.to_string()).collect(),
        executable: argv[0].into(),
        started: Some(1),
        socket: socket.map(|socket| socket.display().to_string()),
        pane: Some(pane.into()),
        ..Default::default()
    };
    processes::FakeProcess { folder: folder.into(), info, ..Default::default() }
}

/// The parameters of the notices with `code` in the chat `session`.
fn notices(s: &Setup, session: &str, code: &str) -> Vec<Value> {
    let messages = s.h.engine.session_messages(session).unwrap().into_iter();
    messages.filter(|m| m.system_code.as_deref() == Some(code)).map(|m| m.system_params.unwrap_or_default()).collect()
}

#[tokio::test]
async fn the_check_bots_server_is_stopped_before_its_copy_goes_and_the_users_program_is_named() {
    let s = setup();
    s.h.engine.save_delivery_settings(valid(&s)).unwrap();
    let id = check(&s.h.engine).unwrap().check.task_id.unwrap();
    let chat = check_session(&s, &id).await;
    let copy = evidence_folder(&s, &id).with_file_name("code");
    let socket = s.h.paths.bridge_socket();
    let table = processes::FakeProcesses::new();
    table.add(4242, fake_program(&copy, &["npm", "start"], Some(&socket), &pane(&s.h, &chat)));
    table.add(4243, fake_program(&copy, &["vim", "README.md"], None, "w9:p9"));
    s.h.engine.set_process_table(table.clone());

    let files = [("tests.log", "All 12 tests passed"), ("page.png", "a page")];
    report(&s, &id, "passed", &files, json!([tests_passed(), browser_passed()])).await;

    assert!(!task_folder_exists(&s, &id), "the copy is gone with its task");
    assert_eq!(table.signals(), [(4242, processes::Signal::Term)], "the check bot's server, not the user's program");
    assert!(table.running(4243));
    assert_eq!(notices(&s, &chat.id, COPY_PROGRAMS_STOPPED), [json!({"count": 1, "names": "“npm start”"})]);
    assert_eq!(notices(&s, &chat.id, COPY_PROGRAMS_LEFT), [json!({"names": "“vim README.md”"})]);
}

#[tokio::test]
async fn an_older_bots_version_1_qa_probe_receipt_is_still_read() {
    let s = setup();
    s.h.engine.save_delivery_settings(valid(&s)).unwrap();
    let id = check(&s.h.engine).unwrap().check.task_id.unwrap();
    let files = [("tests.log", "All 12 tests passed"), ("page.png", "a page")];

    let receipt = version_1(&s, &id, "passed", json!([tests_passed(), browser_passed()]));
    hand_in_receipt(&s, &id, &files, receipt).await;

    let view = s.h.engine.delivery_settings().unwrap();
    assert_eq!(&results(&view)[5..], &named(&[("tests", "passed"), ("browser", "passed")])[..]);
    assert_eq!(status(&view), "passed");
}

#[tokio::test]
async fn a_check_the_bot_did_not_report_failed_as_not_reported() {
    let s = setup();
    s.h.engine.save_delivery_settings(valid(&s)).unwrap();
    let id = check(&s.h.engine).unwrap().check.task_id.unwrap();

    report(&s, &id, "passed", &[("tests.log", "All 12 tests passed")], json!([tests_passed()])).await;

    let view = s.h.engine.delivery_settings().unwrap();
    let browser = item(&view, "browser");
    assert_eq!((word(browser.result), browser.missing, browser.detail.as_deref()), ("failed".into(), true, None));
    assert_eq!(serde_json::to_value(browser).unwrap()["missing"], json!(true));
    assert_eq!(serde_json::to_value(item(&view, "tests")).unwrap().get("missing"), None, "left out when false");
    assert_eq!(status(&view), "problems");
}

#[tokio::test]
async fn a_check_task_that_ended_without_a_result_or_is_gone_reports_nothing() {
    let s = setup();
    s.h.engine.save_delivery_settings(valid(&s)).unwrap();
    let id = check(&s.h.engine).unwrap().check.task_id.unwrap();

    s.h.engine.cancel_work_item(&id).await.unwrap();

    let not_reported = |view: &DeliveryView| {
        ["tests", "browser"].map(|name| (word(item(view, name).result), item(view, name).missing))
    };
    let view = s.h.engine.delivery_settings().unwrap();
    assert_eq!(not_reported(&view), [("failed".to_string(), true), ("failed".to_string(), true)]);
    assert_eq!(status(&view), "problems");
    let db = rusqlite::Connection::open(s.h.paths.db_path()).unwrap();
    db.execute_batch("PRAGMA foreign_keys = OFF").unwrap();
    db.execute("DELETE FROM work_items WHERE id = ?1", [&id]).unwrap();
    let view = s.h.engine.delivery_settings().unwrap();
    assert_eq!(not_reported(&view), [("failed".to_string(), true), ("failed".to_string(), true)]);
    assert_eq!(view.check.task_id.as_deref(), Some(id.as_str()));
}

#[tokio::test]
async fn the_status_is_checking_while_the_task_runs_and_outdated_once_the_settings_change() {
    let s = setup();
    s.h.engine.save_delivery_settings(valid(&s)).unwrap();
    let id = check(&s.h.engine).unwrap().check.task_id.unwrap();
    let changed = DeliverySettingsInput { test_environment: "Start Redis too.".into(), ..valid(&s) };
    assert_eq!(
        status(&s.h.engine.save_delivery_settings(changed.clone()).unwrap()),
        "checking",
        "checking comes first"
    );
    s.h.engine.save_delivery_settings(valid(&s)).unwrap();

    let files = [("tests.log", "All 12 tests passed"), ("page.png", "a page")];
    report(&s, &id, "passed", &files, json!([tests_passed(), browser_passed()])).await;
    assert_eq!(status(&s.h.engine.delivery_settings().unwrap()), "passed");

    let saved = s.h.engine.save_delivery_settings(changed).unwrap();
    assert_eq!(status(&saved), "outdated");
    assert_eq!(saved.check.items.len(), 7, "the last results are kept");
    assert_eq!(status(&s.h.engine.save_delivery_settings(valid(&s)).unwrap()), "passed", "the same settings again");
}

#[test]
fn checking_needs_saved_settings() {
    let s = setup();
    assert_eq!(refused(check(&s.h.engine)), refusal("deliveryNotSet", json!({})));
}

#[tokio::test]
async fn a_check_is_refused_while_the_last_check_task_runs() {
    let s = setup();
    s.h.engine.save_delivery_settings(valid(&s)).unwrap();
    let first = check(&s.h.engine).unwrap();

    assert_eq!(refused(check(&s.h.engine)), refusal("deliveryCheckRunning", json!({})));
    assert_eq!(s.h.engine.delivery_settings().unwrap().check, first.check, "the running check is kept");
    assert_eq!(s.h.engine.list_work_items().await.unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_checks_make_one_check_task() {
    let s = setup();
    s.h.engine.save_delivery_settings(valid(&s)).unwrap();
    let calls = 4;
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(calls));
    let handles: Vec<_> = (0..calls)
        .map(|_| {
            let (engine, barrier) = (s.h.engine.clone(), barrier.clone());
            tokio::task::spawn_blocking(move || {
                barrier.wait();
                check(&engine)
            })
        })
        .collect();
    let mut made = 0;
    for handle in handles {
        match handle.await.unwrap() {
            Ok(view) => made += usize::from(view.check.task_id.is_some()),
            refused_one => assert_eq!(refused(refused_one), refusal("deliveryCheckRunning", json!({}))),
        }
    }
    assert_eq!(made, 1);
    let tasks = s.h.engine.list_work_items().await.unwrap();
    assert_eq!(tasks.iter().filter(|t| t.title == CHECK_TITLE).count(), 1, "{tasks:?}");
}

// The setup check's word on browser testing, in the Code section of later deliveries.

/// Starts a delivery titled `title` in the ticked workflow and returns the request its writer got, which carries
/// the Code section. The delivery before it is over first (`move_on`), so it takes its turn on the project's branch at
/// once.
async fn delivery_request(s: &Setup, title: &str) -> String {
    move_on(&s.h).await;
    let instructions = format!("{title}, please.");
    let delivery = sonata_core::work_items::NewWorkItem {
        parent_id: None,
        title: title.into(),
        instructions: instructions.clone(),
        executor: sonata_core::orchestration::Executor::Workflow { name: s.workflow.name.clone() },
        manual_start: false,
        depends_on: vec![],
        files: vec![],
        review_depth: Default::default(),
    };
    s.h.engine.create_work_item(delivery).unwrap();
    let [request] = &received(s, &s.writer, &instructions)[..] else { panic!("one request for {title}") };
    request.clone()
}

/// The messages `bot` got whose text contains `needle`.
fn received(s: &Setup, bot: &Bot, needle: &str) -> Vec<String> {
    let mut bodies = Vec::new();
    for session in s.h.engine.sessions_of(&bot.id).unwrap() {
        for message in s.h.engine.session_messages(&session.id).unwrap() {
            if message.recipient_session.as_ref() == Some(&session.id) && message.body.contains(needle) {
                bodies.push(message.body);
            }
        }
    }
    bodies
}

/// The writer of the delivery whose request contains `needle` hands in its step's result, so its reviewer is asked.
async fn writer_hands_in(s: &Setup, needle: &str) {
    let sessions = s.h.engine.sessions_of(&s.writer.id).unwrap();
    let session = sessions
        .into_iter()
        .find(|session| s.h.engine.session_messages(&session.id).unwrap().iter().any(|m| m.body.contains(needle)))
        .expect("the writer's session");
    s.h.engine.pump_session(&session.id).await;
    let pane = pane(&s.h, &session);
    let command = bridge_proto::BridgeCommand::Result {
        receipt: None,
        body: "Wrote the spec.".into(),
        files: vec![],
        outcome: None,
        verdict: None,
        decision: None,
        lesson: None,
    };
    let response = s.h.engine.handle_bridge(request(&pane, command)).await;
    assert!(response.ok, "{response:?}");
    finish_turn(&s.h, &pane).await;
}

/// The line every Code section has, after what the setup check found about browser testing.
const OWN_DESKTOP: &str = "Never use the user's own browser, screen or apps, for example through a computer-use or \
                           desktop-control tool: the user is working on them. Where browser testing works, a browser \
                           tool that opens its own browser is fine.";

/// The line after it, in every Code section too: in the fifth live trial bots stopped their servers with `pkill -f`.
const OWN_PROGRAMS: &str = "To stop a program you started, use its process id or the port it listens on, never a name \
                            or pattern (for example `pkill -f` or `killall`): that can stop the user's own programs.";

/// The request names the tests and says nothing of what a setup check found about browser testing.
fn browser_unknown(request: &str) -> bool {
    request.contains(&format!(
        "\nTests: `npm test`\nBrowser capability unknown. Try your own isolated browser when needed.\n{OWN_DESKTOP}\n"
    )) && !request.contains("Browser testing")
}

#[tokio::test]
async fn deliveries_are_told_whose_browser_testing_works_after_a_passed_check_for_the_current_settings_only() {
    let s = setup();
    s.h.engine.save_delivery_settings(valid(&s)).unwrap();
    let before = delivery_request(&s, "Add CSV export").await;
    assert!(browser_unknown(&before), "no check yet: {before}");

    let id = check(&s.h.engine).unwrap().check.task_id.unwrap();
    let during = delivery_request(&s, "Add PDF export").await;
    assert!(browser_unknown(&during), "the check runs: {during}");
    let files = [("tests.log", "All 12 tests passed"), ("page.png", "a page")];
    report(&s, &id, "passed", &files, json!([tests_passed(), browser_passed()])).await;

    let view = s.h.engine.delivery_settings().unwrap();
    assert_eq!(status(&view), "passed");
    let line = format!(
        "\nTests: `npm test`\nBrowser capability unknown. Try your own isolated browser when needed.\n\
         {OWN_DESKTOP}\n{OWN_PROGRAMS}\nTest environment: "
    );
    let after = delivery_request(&s, "Add XML export").await;
    assert_eq!(after.matches(&line).count(), 1, "{after}");
    writer_hands_in(&s, "Add XML export, please.").await;
    let [reviewed] = &received(&s, &s.reviewer, "Add XML export, please.")[..] else { panic!("one review request") };
    assert_eq!(reviewed.matches(&line).count(), 1, "a later step is told too: {reviewed}");

    let changed = DeliverySettingsInput { test_environment: "Start Redis too.".into(), ..valid(&s) };
    assert_eq!(status(&s.h.engine.save_delivery_settings(changed).unwrap()), "outdated");
    let outdated = delivery_request(&s, "Add JSON export").await;
    assert!(outdated.contains("Start Redis too.") && browser_unknown(&outdated), "outdated: {outdated}");
}

#[tokio::test]
async fn other_bots_have_unknown_capability_after_a_check_failed_it() {
    let s = setup();
    s.h.engine.save_delivery_settings(valid(&s)).unwrap();
    let id = check(&s.h.engine).unwrap().check.task_id.unwrap();
    let browser_failed = json!({ "name": "browser", "status": "failed", "reason": "The page did not load.",
            "evidence": ["<evidence>/page.png"] });
    let files = [("tests.log", "All 12 tests passed"), ("page.png", "a blank page")];

    report(&s, &id, "failed", &files, json!([tests_passed(), browser_failed])).await;

    assert_eq!(word(item(&s.h.engine.delivery_settings().unwrap(), "browser").result), "failed");
    let request = delivery_request(&s, "Add CSV export").await;
    let line = format!(
        "\nTests: `npm test`\nBrowser capability unknown. Try your own isolated browser when needed.\n{OWN_DESKTOP}\n{OWN_PROGRAMS}\n\
         Test environment: "
    );
    assert_eq!(request.matches(&line).count(), 1, "{request}");
}

#[tokio::test]
async fn capability_is_unknown_when_the_check_skipped_it_or_got_no_word_on_it() {
    let s = setup();
    s.h.engine.save_delivery_settings(valid(&s)).unwrap();
    let id = check(&s.h.engine).unwrap().check.task_id.unwrap();
    report(&s, &id, "passed", &[("tests.log", "All 12 tests passed")], json!([tests_passed()])).await;
    assert!(item(&s.h.engine.delivery_settings().unwrap(), "browser").missing);
    let unreported = delivery_request(&s, "Add CSV export").await;
    assert!(browser_unknown(&unreported), "not reported: {unreported}");

    s.h.engine.save_delivery_settings(DeliverySettingsInput { browser_qa: false, ..valid(&s) }).unwrap();
    let id = check(&s.h.engine).unwrap().check.task_id.unwrap();
    report(&s, &id, "passed", &[("tests.log", "All 12 tests passed")], json!([tests_passed()])).await;
    let view = s.h.engine.delivery_settings().unwrap();
    assert_eq!((word(item(&view, "browser").result), status(&view)), ("skipped".into(), "passed".into()));
    let skipped = delivery_request(&s, "Add PDF export").await;
    assert!(browser_unknown(&skipped), "skipped: {skipped}");
}

#[tokio::test]
async fn requested_but_blocked_browser_is_unknown_and_setup_needs_attention() {
    let s = setup();
    s.h.engine.save_delivery_settings(valid(&s)).unwrap();
    let id = check(&s.h.engine).unwrap().check.task_id.unwrap();
    report(
        &s,
        &id,
        "blocked",
        &[("tests.log", "passed")],
        json!([tests_passed(),{"name":"browser","status":"blocked","reason":"No tool"}]),
    )
    .await;
    let view = s.h.engine.delivery_settings().unwrap();
    assert_eq!(view.check.status, SetupStatus::Problems);
    assert!(item(&view, "browser").missing);
}

#[tokio::test]
async fn guide_only_probe_records_results_and_expires_on_guide_edits() {
    let s = setup();
    let mut settings = DeliverySettingsInput { test_command: String::new(), browser_qa: false, ..valid(&s) };
    for value in ["password=example", "--password example", r#"{"password":"example"}"#, "Authorization: Basic example"]
    {
        settings.qa_guide.insert("sign_in".into(), value.into());
        assert!(s.h.engine.save_delivery_settings(settings.clone()).is_err());
    }
    settings.qa_guide.insert("documentation".into(), "task-runner.md".into());
    settings.qa_guide.insert("sign_in".into(), "Use the test profile".into());
    settings.qa_guide.insert("startup".into(), "npm start".into());
    settings.qa_guide.insert("shutdown".into(), "Stop the test server".into());
    s.h.engine.save_delivery_settings(settings.clone()).unwrap();
    let id = check(&s.h.engine).unwrap().check.task_id.unwrap();
    let prompt = first_message(&s, &id).await.body;
    assert!(prompt.contains("Use the test profile") && prompt.contains("npm start"), "{prompt}");
    report(
        &s,
        &id,
        "failed",
        &[("start.log", "OK")],
        json!([
           {"name":"startup","status":"passed","evidence":["<evidence>/start.log"]},
           {"name":"sign_in","status":"failed","reason":"Missing profile"}
        ]),
    )
    .await;
    let view = s.h.engine.delivery_settings().unwrap();
    assert_eq!(view.check.status, SetupStatus::Problems);
    assert!(view.check.checked_at.is_some());
    assert_eq!(item(&view, "startup").result, CheckResult::Passed);
    assert_eq!(item(&view, "sign_in").result, CheckResult::Failed);
    assert!(item(&view, "shutdown").missing);
    assert!(delivery_request(&s, "Add notes").await.contains("Use the test profile"));
    settings.qa_guide.insert("startup".into(), "npm run dev".into());
    assert_eq!(s.h.engine.save_delivery_settings(settings).unwrap().check.status, SetupStatus::Outdated);
}
