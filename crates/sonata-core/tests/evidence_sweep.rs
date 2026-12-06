mod support;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use sonata_core::engine::{Swept, EVIDENCE_GRACE};
use sonata_core::model::*;
use sonata_core::orchestration::Executor;
use sonata_core::store::EVIDENCE_DOCUMENTS;
use sonata_core::work_items::{NewWorkItem, WorkItem};
use support::*;

const DAY: Duration = Duration::from_secs(24 * 60 * 60);
const SPEC: &str = "Approved spec";

/// A snapshot folder name as the engine writes it, made `age` ago.
fn made_ago(age: Duration) -> String {
    ulid::Ulid::from_datetime(SystemTime::now() - age).to_string()
}

/// A name older than the grace period, and so older than any engine started now.
fn old() -> String {
    made_ago(EVIDENCE_GRACE + DAY)
}

/// Writes `<root>/<name>/0/spec.md` and returns the folder.
fn snapshot(root: &Path, name: &str) -> PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(dir.join("0")).unwrap();
    std::fs::write(dir.join("0/spec.md"), SPEC).unwrap();
    dir
}

fn file_in(dir: &Path) -> String {
    dir.join("0/spec.md").display().to_string()
}

fn evidence(h: &Harness) -> PathBuf {
    h.paths.data_dir.join("result-evidence")
}

fn inputs(h: &Harness, project: &str) -> PathBuf {
    h.paths.data_dir.join("task-inputs").join(project)
}

fn db(h: &Harness) -> rusqlite::Connection {
    rusqlite::Connection::open(h.paths.db_path()).unwrap()
}

/// Moves `h`'s clock past the grace period of everything made until now.
fn after_the_grace_period(h: &Harness) {
    let later = chrono::Utc::now() + chrono::Duration::from_std(EVIDENCE_GRACE + DAY).unwrap();
    h.engine.set_clock(Arc::new(move || later));
}

fn work_item(h: &Harness, bot: &Bot, files: &[&Path]) -> WorkItem {
    h.engine
        .create_work_item(NewWorkItem {
            parent_id: None,
            title: "Task".into(),
            instructions: "Do it".into(),
            executor: Executor::Bot { handle: bot.handle.clone() },
            manual_start: true,
            depends_on: vec![],
            files: files.iter().map(|f| f.display().to_string()).collect(),
            review_depth: Default::default(),
        })
        .unwrap()
}

#[test]
fn an_old_unreferenced_snapshot_is_removed() {
    let h = harness_after(|_| {});
    let result = snapshot(&evidence(&h), &old());
    let task = snapshot(&inputs(&h, "default"), &old());
    let swept = h.engine.sweep_evidence().unwrap();
    assert!(!result.exists());
    assert!(!task.exists());
    assert!(inputs(&h, "default").exists(), "the project folder stays");
    assert_eq!(swept, Swept { folders: 2, bytes: 2 * SPEC.len() as u64 });
}

/// Snapshots that only `column` names survive the sweep, in `result-evidence` and in a removed task's inputs.
fn kept_while_named_only_in(column: (&str, &str)) {
    let h = harness_after(|_| {});
    let result = snapshot(&evidence(&h), &old());
    let task = snapshot(&inputs(&h, "default"), &old());
    let unnamed = snapshot(&evidence(&h), &old());
    let db = db(&h);
    name_only_in(&db, column, &file_in(&result));
    name_only_in(&db, column, &file_in(&task));
    h.engine.sweep_evidence().unwrap();
    assert_eq!(std::fs::read_to_string(file_in(&result)).unwrap(), SPEC, "{column:?} keeps the result it names");
    assert_eq!(std::fs::read_to_string(file_in(&task)).unwrap(), SPEC, "{column:?} keeps the inputs it names");
    assert!(!unnamed.exists(), "{column:?} keeps only what it names");
}

#[test]
fn a_snapshot_named_only_in_a_message_attachment_is_kept() {
    kept_while_named_only_in(("messages", "attachments"));
}

#[test]
fn a_snapshot_named_only_in_a_message_receipt_is_kept() {
    kept_while_named_only_in(("messages", "receipts"));
}

#[test]
fn a_snapshot_named_only_in_a_held_result_file_is_kept() {
    kept_while_named_only_in(("work_item_pending_results", "files"));
}

#[test]
fn a_snapshot_named_only_in_a_held_result_receipt_is_kept() {
    kept_while_named_only_in(("work_item_pending_results", "receipts"));
}

#[test]
fn a_snapshot_named_only_in_an_orchestration_is_kept() {
    kept_while_named_only_in(("orchestrations", "data"));
}

#[test]
fn a_snapshot_named_only_in_a_task_execution_is_kept() {
    kept_while_named_only_in(("work_items", "execution"));
}

#[test]
fn a_snapshot_named_only_in_a_workflow_run_request_is_kept() {
    kept_while_named_only_in(("workflow_runs", "request_files"));
}

#[test]
fn a_snapshot_named_only_in_an_approval_is_kept() {
    kept_while_named_only_in(("workflow_approvals", "artifacts"));
}

#[test]
fn every_evidence_document_has_a_sweep_case() {
    assert_eq!(
        EVIDENCE_DOCUMENTS,
        [
            ("messages", "attachments"),
            ("messages", "receipts"),
            ("work_item_pending_results", "files"),
            ("work_item_pending_results", "receipts"),
            ("orchestrations", "data"),
            ("work_items", "execution"),
            ("workflow_runs", "request_files"),
            ("workflow_approvals", "artifacts"),
        ]
    );
}

#[test]
fn a_snapshot_younger_than_the_grace_period_is_kept_until_it_is_older() {
    let h = harness_after(|_| {});
    let young = made_ago(EVIDENCE_GRACE - DAY / 24);
    let result = snapshot(&evidence(&h), &young);
    let task = snapshot(&inputs(&h, "default"), &young);
    assert_eq!(h.engine.sweep_evidence().unwrap(), Swept::default());
    assert!(result.exists());
    assert!(task.exists());
    let later = chrono::Utc::now() + chrono::Duration::hours(2);
    h.engine.set_clock(Arc::new(move || later));
    h.engine.sweep_evidence().unwrap();
    assert!(!result.exists(), "the engine's clock decides the age");
    assert!(!task.exists());
}

#[test]
fn a_snapshot_made_after_the_engine_started_is_kept() {
    let h = harness_after(|_| {});
    let result = snapshot(&evidence(&h), &sonata_core::ids::new_id());
    let task = snapshot(&inputs(&h, "default"), &sonata_core::ids::new_id());
    let control = snapshot(&evidence(&h), &old());
    after_the_grace_period(&h);
    h.engine.sweep_evidence().unwrap();
    assert!(result.exists(), "a result being handed in to this engine");
    assert!(task.exists(), "a task this engine is creating");
    assert!(!control.exists());
}

#[test]
fn only_folders_named_by_a_ulid_are_removed() {
    let h = harness_after(|_| {});
    let root = evidence(&h);
    let lowercase = old().to_lowercase();
    let short = &old()[..25];
    let overflowing = format!("8{}", &old()[1..]);
    let mut kept: Vec<PathBuf> = ["backup", lowercase.as_str(), short, overflowing.as_str()]
        .into_iter()
        .flat_map(|name| [snapshot(&root, name), snapshot(&inputs(&h, "default"), name)])
        .collect();
    for stray in [root.join(old()), inputs(&h, "default").join(old()), h.paths.data_dir.join("task-inputs/notes.txt")] {
        std::fs::write(&stray, "Not a folder").unwrap();
        kept.push(stray);
    }
    let control = snapshot(&root, &old());
    h.engine.sweep_evidence().unwrap();
    for path in kept {
        assert!(path.exists(), "{}", path.display());
    }
    assert!(!control.exists());
}

#[test]
fn references_under_another_data_folder_keep_their_snapshots() {
    let h = harness_after(|_| {});
    let db = db(&h);
    let mut kept = Vec::new();
    for reached in ["/Volumes/Old disk/Sonata", "/private", "relative"] {
        let result = snapshot(&evidence(&h), &old());
        let task = snapshot(&inputs(&h, "default"), &old());
        let moved = |dir: &Path| match reached {
            "/private" => format!("/private{}", file_in(dir)),
            "relative" => file_in(dir).strip_prefix(&format!("{}/", h.paths.data_dir.display())).unwrap().into(),
            _ => format!("{reached}{}", file_in(dir).strip_prefix(&h.paths.data_dir.display().to_string()).unwrap()),
        };
        name_only_in(&db, ("messages", "attachments"), &moved(&result));
        name_only_in(&db, ("workflow_runs", "request_files"), &moved(&task));
        kept.extend([result, task]);
    }
    let control = snapshot(&evidence(&h), &old());
    h.engine.sweep_evidence().unwrap();
    for dir in kept {
        assert!(dir.exists(), "{}", dir.display());
    }
    assert!(!control.exists());
}

#[test]
fn references_in_another_case_keep_their_snapshots() {
    let h = harness_after(|_| {});
    let result = snapshot(&evidence(&h), &old());
    let task = snapshot(&inputs(&h, "default"), &old());
    let db = db(&h);
    name_only_in(&db, ("messages", "attachments"), &file_in(&result).to_lowercase());
    name_only_in(&db, ("messages", "attachments"), &file_in(&task).to_uppercase());
    let control = snapshot(&evidence(&h), &old());
    h.engine.sweep_evidence().unwrap();
    assert!(result.exists(), "macOS reaches a folder by a name in any case");
    assert!(task.exists());
    assert!(!control.exists());
}

#[test]
fn a_database_error_removes_nothing() {
    let broken = [
        "DROP TABLE workflow_approvals",
        "UPDATE messages SET attachments = substr(attachments, 1, length(attachments) - 2)",
    ];
    for breaking in broken {
        let h = harness_after(|_| {});
        let result = snapshot(&evidence(&h), &old());
        let task = snapshot(&inputs(&h, "default"), &old());
        let db = db(&h);
        // Another snapshot's name, so the sweep parses the message whose JSON is then broken.
        name_only_in(&db, ("messages", "attachments"), &file_in(&evidence(&h).join(old())));
        db.execute_batch(breaking).unwrap();
        assert!(h.engine.sweep_evidence().is_err(), "{breaking}");
        assert!(result.exists(), "{breaking}");
        assert!(task.exists(), "{breaking}");
    }
}

#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_read_removes_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let h = harness_after(|_| {});
    let result = snapshot(&evidence(&h), &old());
    let locked = inputs(&h, "locked");
    snapshot(&locked, &old());
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    let readable = std::fs::read_dir(&locked).is_ok();
    let swept = h.engine.sweep_evidence();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
    if readable {
        return; // Permissions do not bind this user (root), so nothing here is unreadable.
    }
    assert!(swept.is_err());
    assert!(result.exists());
}

#[tokio::test]
async fn a_live_task_keeps_its_inputs_and_a_deleted_temporary_task_loses_them() {
    let h = harness_after(|_| {});
    let bot = h.engine.create_bot(claude_bot("Worker")).unwrap();
    let brief = h.paths.bots_root.join("brief.md");
    std::fs::write(&brief, "Brief").unwrap();
    let live = work_item(&h, &bot, &[&brief]);
    let temporary = work_item(&h, &bot, &[&brief]);
    let unnamed = work_item(&h, &bot, &[]);
    let folder = |item: &WorkItem| inputs(&h, "default").join(&item.id);
    assert!(folder(&live).is_dir() && folder(&temporary).is_dir());
    snapshot(&inputs(&h, "default"), &unnamed.id);
    db(&h).execute("DELETE FROM work_items WHERE id = ?1", [&temporary.id]).unwrap();
    let restarted = relaunch(&h);
    after_the_grace_period(&restarted);
    restarted.engine.sweep_evidence().unwrap();
    assert!(folder(&live).is_dir(), "a live task keeps its inputs");
    assert!(folder(&unnamed).is_dir(), "a task that exists keeps its folder even when nothing names it");
    assert!(!folder(&temporary).exists(), "a deleted temporary task loses its inputs");
}

#[cfg(unix)]
#[test]
fn a_link_is_never_followed() {
    use std::os::unix::fs::symlink;
    let h = harness_after(|_| {});
    let outside = tempfile::tempdir().unwrap();
    let theirs = snapshot(outside.path(), &old());
    let (root, project) = (evidence(&h), inputs(&h, "default"));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&project).unwrap();
    let links = [
        (theirs.clone(), root.join(old())),
        (theirs.clone(), project.join(old())),
        (outside.path().to_path_buf(), h.paths.data_dir.join("task-inputs").join("linked")),
    ];
    for (target, link) in &links {
        symlink(target, link).unwrap();
    }
    let holding = snapshot(&root, &old());
    symlink(&theirs, holding.join("link")).unwrap();
    h.engine.sweep_evidence().unwrap();
    assert_eq!(std::fs::read_to_string(file_in(&theirs)).unwrap(), SPEC);
    for (_, link) in &links {
        assert!(std::fs::symlink_metadata(link).unwrap().file_type().is_symlink(), "{}", link.display());
    }
    assert!(!holding.exists(), "a folder holding a link is removed without following it");
}

#[cfg(unix)]
#[test]
fn snapshot_folders_reached_through_a_link_are_left_alone() {
    let h = harness_after(|_| {});
    let elsewhere = tempfile::tempdir().unwrap();
    let results = snapshot(&elsewhere.path().join("results"), &old());
    let task = snapshot(&elsewhere.path().join("inputs/default"), &old());
    std::os::unix::fs::symlink(elsewhere.path().join("results"), evidence(&h)).unwrap();
    std::os::unix::fs::symlink(elsewhere.path().join("inputs"), h.paths.data_dir.join("task-inputs")).unwrap();
    assert_eq!(h.engine.sweep_evidence().unwrap(), Swept::default());
    assert_eq!(std::fs::read_to_string(file_in(&results)).unwrap(), SPEC, "perhaps another data folder's");
    assert_eq!(std::fs::read_to_string(file_in(&task)).unwrap(), SPEC);
}

#[tokio::test]
async fn an_archived_project_keeps_what_it_names() {
    let h = harness_after(|_| {});
    let checkout = tempfile::tempdir().unwrap();
    let project = h
        .engine
        .create_project(ProjectInput {
            name: "Archived".into(),
            default_directory: Some(checkout.path().display().to_string()),
            default_provider: Provider::Claude,
        })
        .unwrap();
    let scoped = h.engine.for_project(&project.id).unwrap();
    let bot = scoped.create_bot(claude_bot("Worker")).unwrap();
    let brief = h.paths.bots_root.join("brief.md");
    std::fs::write(&brief, "Brief").unwrap();
    let item = scoped
        .create_work_item(NewWorkItem {
            parent_id: None,
            title: "Task".into(),
            instructions: "Do it".into(),
            executor: Executor::Bot { handle: bot.handle.clone() },
            manual_start: true,
            depends_on: vec![],
            files: vec![brief.display().to_string()],
            review_depth: Default::default(),
        })
        .unwrap();
    let result = snapshot(&evidence(&h), &old());
    let removed_task = snapshot(&inputs(&h, &project.id), &old());
    let attachments = serde_json::json!([{"name": "spec.md", "sha256": "aa", "path": file_in(&result)},
        {"name": "spec.md", "sha256": "aa", "path": file_in(&removed_task)}]);
    db(&h)
        .execute(
            "UPDATE work_items SET execution = json_set(execution, '$.attachments', json(?1)) WHERE id = ?2",
            [attachments.to_string(), item.id.clone()],
        )
        .unwrap();
    h.engine.archive_project(&project.id).await.unwrap();
    let control = snapshot(&inputs(&h, &project.id), &old());
    let restarted = relaunch(&h);
    after_the_grace_period(&restarted);
    restarted.engine.sweep_evidence().unwrap();
    assert!(result.exists(), "an archived task keeps the result it names");
    assert!(removed_task.exists());
    assert!(inputs(&h, &project.id).join(&item.id).is_dir());
    assert!(!control.exists());
}
