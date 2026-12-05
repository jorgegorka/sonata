mod support;

use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use sonata_core::engine::git::{self, GitError};
use sonata_core::engine::Engine;
use sonata_core::model::*;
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
        test_environment: "Start Postgres with docker compose up db first.".into(),
        browser_qa: true,
        roles: DeliveryRoles {
            writer: Some(s.writer.id.clone()),
            reviewer: Some(s.reviewer.id.clone()),
            qa: Some(s.qa.id.clone()),
        },
        publication: None,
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
        test_environment: String::new(),
        browser_qa: false,
        roles: DeliveryRoles::default(),
        publication: None,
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

#[test]
fn a_workflow_that_prepares_its_own_copy_cannot_be_ticked() {
    let s = setup();
    let own_copy = s.h.engine.create_skill(skill("dev-delivery", "Prepare a worktree.")).unwrap();
    assert_eq!(own_copy.slug, "dev-delivery");
    let coordinator =
        s.h.engine.create_bot(NewBot { skill_ids: vec![own_copy.id], ..codex_bot("Coordinator") }).unwrap();
    let pack = s
        .h
        .engine
        .create_workflow(NewWorkflow { name: "Dev: Deliver batch".into(), ..gated_workflow(&s.writer, &coordinator) })
        .unwrap();
    let input = DeliverySettingsInput { workflows: vec![s.workflow.id.clone(), pack.id], ..valid(&s) };
    assert_eq!(
        refused(s.h.engine.save_delivery_settings(input)),
        refusal("deliveryWorkflowOwnCopy", json!({ "workflow": "Dev: Deliver batch" }))
    );
}

#[tokio::test]
async fn an_unknown_workflow_and_an_archived_project_reuse_their_refusals() {
    let s = setup();
    let second = second_project(&s);
    for workflows in [vec!["01JNOWORKFLOW".to_string()], vec![s.workflow.id.clone()]] {
        let input = DeliverySettingsInput { workflows, roles: DeliveryRoles::default(), ..valid(&s) };
        assert_eq!(refused(second.save_delivery_settings(input)), refusal("workflowNotFound", json!({})));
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
fn a_role_names_a_bot_of_this_project() {
    let s = setup();
    let stranger = second_project(&s).create_bot(codex_bot("Stranger")).unwrap();
    for id in ["01JNOBOT".to_string(), stranger.id] {
        let roles = DeliveryRoles { qa: Some(id), ..valid(&s).roles };
        let input = DeliverySettingsInput { roles, ..valid(&s) };
        assert_eq!(refused(s.h.engine.save_delivery_settings(input)), refusal("deliveryRoleMissing", json!({})));
    }
}

#[test]
fn sonata_must_know_the_ai_company_of_both_bots_of_a_pair() {
    let s = setup();
    let local = s
        .h
        .engine
        .create_bot(NewBot { provider: Provider::Opencode, model: Some("ollama/llama3".into()), ..claude_bot("Local") })
        .unwrap();
    let unknown = refusal("deliveryRoleVendorUnknown", json!({ "bot": local.handle }));
    let with = |roles: DeliveryRoles| DeliverySettingsInput { roles, ..valid(&s) };
    let base = valid(&s).roles;
    let reviewer = DeliveryRoles { reviewer: Some(local.id.clone()), ..base.clone() };
    assert_eq!(refused(s.h.engine.save_delivery_settings(with(reviewer))), unknown);
    let writer = DeliveryRoles { writer: Some(local.id.clone()), ..base.clone() };
    assert_eq!(refused(s.h.engine.save_delivery_settings(with(writer))), unknown);
    let alone = DeliveryRoles { writer: Some(local.id.clone()), reviewer: None, qa: None };
    assert!(s.h.engine.save_delivery_settings(with(alone)).is_ok(), "a pair is checked only when both roles are set");
}

#[test]
fn the_reviewer_and_the_tester_use_another_ai_company_than_the_writer() {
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
        assert_eq!(refused(s.h.engine.save_delivery_settings(input)), refusal(code, anthropic.clone()));
    }
    assert!(s.h.engine.save_delivery_settings(valid(&s)).is_ok(), "the reviewer and the tester may share a company");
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
    let own_copy = s.h.engine.create_skill(skill("dev-delivery", "Prepare a worktree.")).unwrap();
    s.h.engine.update_bot(&s.writer.id, NewBot { skill_ids: vec![own_copy.id], ..claude_bot("Writer") }).unwrap();
    assert_eq!(
        problems(&s.h.engine),
        json!([{ "code": "deliveryWorkflowOwnCopy", "params": { "workflow": "Gated" } }])
    );
    s.h.engine.delete_workflow(&s.workflow.id).unwrap();
    s.h.engine.delete_bot(&s.qa.id).await.unwrap();
    assert_eq!(
        problems(&s.h.engine),
        json!([{ "code": "workflowNotFound", "params": {} }, { "code": "deliveryRoleMissing", "params": {} }])
    );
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
    assert_eq!(user_version(&conn), 20);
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
    assert_eq!(user_version(&rusqlite::Connection::open(next.paths.db_path()).unwrap()), 20);
    assert_eq!(next.engine.delivery_settings().unwrap(), saved);
    assert!(backups(&next.paths.data_dir).is_empty());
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
