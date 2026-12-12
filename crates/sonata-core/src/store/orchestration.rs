mod plan_review;
use super::*;
use crate::orchestration::{self as orch, invalid, Orchestration, Status, TaskState};
use crate::plan_review::Phase;
use serde_json::json;

pub(super) const SCHEMA: &str = r#"
CREATE TABLE orchestrations (
 id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES projects(id),
 session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
 request_message_id TEXT NOT NULL UNIQUE, status TEXT NOT NULL, data TEXT NOT NULL
);
CREATE UNIQUE INDEX orchestration_active_session ON orchestrations(session_id) WHERE status = 'active';
CREATE INDEX orchestration_project ON orchestrations(project_id, status);
CREATE INDEX orchestration_session ON orchestrations(session_id);
CREATE TABLE orchestration_operations (
 session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
 operation_key TEXT NOT NULL, fingerprint TEXT NOT NULL,
 run_id TEXT NOT NULL REFERENCES orchestrations(id) ON DELETE CASCADE,
 PRIMARY KEY(session_id, operation_key)
);
CREATE TABLE orchestration_executions (
 run_id TEXT NOT NULL REFERENCES orchestrations(id) ON DELETE CASCADE,
 task_key TEXT NOT NULL, session_id TEXT UNIQUE, workflow_run_id TEXT UNIQUE,
 PRIMARY KEY(run_id, task_key)
);
CREATE TABLE orchestration_events (
 run_id TEXT NOT NULL REFERENCES orchestrations(id) ON DELETE CASCADE,
 event_key TEXT NOT NULL, message_id TEXT NOT NULL UNIQUE,
 PRIMARY KEY(run_id, event_key)
);
"#;

pub(super) fn read(conn: &Connection, id: &str) -> Result<Orchestration> {
    let data: String = conn
        .query_row("SELECT data FROM orchestrations WHERE id = ?1", [id], |r| r.get(0))
        .optional()?
        .ok_or_else(|| invalid("Orchestration not found."))?;
    let mut run: Orchestration = serde_json::from_str(&data)?;
    if run.control.as_ref().is_none_or(|c| c.materialized) {
        run.tasks = work_items::graph_tasks(conn, id)?;
    }
    // Older deliveries never recorded permission to run the whole plan. Gate them before any recovery dispatch.
    if run.control.is_none() && run.status == Status::Active && controlled_parts_conn(conn, &run.session_id)? {
        run.control = Some(orch::PartsControl::new(true));
    }
    // Older plans recorded one execution per dispatched part, in dispatch order. Recover the last one
    // before a retry removes its execution record.
    if let Some(control) = run.control.as_mut().filter(|c| {
        c.last_started_task.is_none()
            && run.status == Status::Active
            && run.tasks.iter().any(|t| t.started_from.is_some())
    }) {
        control.last_started_task = conn
            .query_row(
                "SELECT task_key FROM orchestration_executions WHERE run_id=?1 ORDER BY rowid DESC LIMIT 1",
                [id],
                |r| r.get(0),
            )
            .optional()?;
    }
    Ok(run)
}

pub(super) fn save(conn: &Connection, run: &Orchestration) -> Result<()> {
    let mut metadata = run.clone();
    if run.control.as_ref().is_none_or(|c| c.materialized) {
        work_items::save_graph(conn, run)?;
        metadata.tasks.clear();
    }
    conn.execute(
        "UPDATE orchestrations SET data = ?2, status = ?3 WHERE id = ?1",
        params![run.id, serde_json::to_string(&metadata)?, serde_json::to_value(run.status)?.as_str()],
    )?;
    Ok(())
}

fn require_active(run: &Orchestration, revision: i64) -> Result<()> {
    if run.status != Status::Active {
        return Err(invalid("This orchestration is no longer active."));
    }
    if run.revision != revision {
        return Err(invalid("The orchestration changed. Read its current revision and retry."));
    }
    Ok(())
}

fn replay(conn: &Connection, session: &str, key: &str, fingerprint: &str) -> Result<Option<Orchestration>> {
    let old: Option<(String, String)> = conn
        .query_row(
            "SELECT fingerprint, run_id FROM orchestration_operations WHERE session_id = ?1 AND operation_key = ?2",
            params![session, key],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    match old {
        Some((same, id)) if same == fingerprint => Ok(Some(read(conn, &id)?)),
        Some(_) => Err(invalid("This operation key was already used with different input.")),
        None => Ok(None),
    }
}

fn record_operation(conn: &Connection, run: &Orchestration, key: &str, fingerprint: &str) -> Result<()> {
    if key.trim().is_empty() {
        return Err(invalid("An operation key is required."));
    }
    conn.execute(
        "INSERT INTO orchestration_operations VALUES (?1, ?2, ?3, ?4)",
        params![run.session_id, key, fingerprint, run.id],
    )?;
    Ok(())
}

fn acknowledge(conn: &Connection, message: Option<&str>, answer: &str) -> Result<()> {
    if let Some(message) = message {
        conn.execute("UPDATE messages SET answered_by = ?2 WHERE id = ?1", params![message, answer])?;
    }
    Ok(())
}

pub(super) fn notice(conn: &Connection, run: &Orchestration, event: &str, body: &str) -> Result<Option<Message>> {
    let exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM orchestration_events WHERE run_id = ?1 AND event_key = ?2)",
        params![run.id, event],
        |r| r.get(0),
    )?;
    if exists {
        return Ok(None);
    }
    let discarded = discard_unsuccessful_result(conn, run)?;
    let suffix = if discarded { DISCARDED_RESULT } else { "" };
    let session = open_session_conn(conn, &run.session_id)?;
    let id = new_id();
    let message = NewMessage { receipts: vec![],
        sender: USER.into(), recipient: session.bot_id, sender_session: None,
        recipient_session: Some(session.id), kind: MessageKind::Text,
        body: format!("Orchestration {} ({}) — {body}{suffix}\nRead `sbot orchestration show {}` for the current state. This is an automated event, not new user authorization.", run.title, run.id, run.id),
        system_code: Some("orchestration_event".into()), system_params: Some(json!({"run_id": run.id})),
        attachments: vec![], status: MessageStatus::Queued, chain_id: new_id(), hop: 0, in_reply_to: None,
    };
    let message = store_message_conn(conn, &id, &message, false)?;
    conn.execute("INSERT INTO orchestration_events VALUES (?1, ?2, ?3)", params![run.id, event, id])?;
    Ok(Some(message))
}

fn unsuccessful(run: &Orchestration) -> bool {
    run.tasks.iter().any(|t| matches!(t.state, TaskState::Failed | TaskState::Cancelled | TaskState::Blocked))
}

const DISCARDED_RESULT: &str = " The held parent result was discarded because a child finished unsuccessfully. Assess the child outcomes and submit a fresh result when ready.";

fn discard_owner_results(conn: &Connection, run: &Orchestration) -> Result<bool> {
    Ok(conn.execute(
        "DELETE FROM work_item_pending_results WHERE session_id IN (SELECT session_id FROM work_item_sessions WHERE work_item_id=(SELECT work_item_id FROM work_item_sessions WHERE session_id=?1))",
        [&run.session_id],
    )? > 0)
}

fn has_owner_result(conn: &Connection, run: &Orchestration) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM work_item_pending_results WHERE session_id IN (SELECT session_id FROM work_item_sessions WHERE work_item_id=(SELECT work_item_id FROM work_item_sessions WHERE session_id=?1)))",
        [&run.session_id], |r| r.get(0),
    )?)
}

fn discard_unsuccessful_result(conn: &Connection, run: &Orchestration) -> Result<bool> {
    if !unsuccessful(run) {
        return Ok(false);
    }
    discard_owner_results(conn, run)
}

// Recovery can encounter a result held by an older engine after its child event was
// delivered. Reuse that event, including its identity, instead of adding a separate
// discard notification. The delete and event update share the caller's transaction.
pub(super) fn reconcile_held_result(conn: &Connection, run: &Orchestration) -> Result<()> {
    if run.status != Status::Active || !unsuccessful(run) || !has_owner_result(conn, run)? {
        return Ok(());
    }
    let event: Option<String> = conn.query_row(
        "SELECT e.message_id FROM orchestration_events e JOIN messages m ON m.id=e.message_id WHERE e.run_id=?1 AND (e.event_key LIKE 'ready:%' OR e.event_key LIKE 'resolved:%' OR e.event_key LIKE 'blocked:%' OR e.event_key LIKE 'failed:%' OR e.event_key LIKE 'stopped:%') ORDER BY m.created_at DESC, m.id DESC LIMIT 1",
        [&run.id], |r| r.get(0),
    ).optional()?;
    if let Some(event) = event {
        discard_owner_results(conn, run)?;
        let body = format!("Orchestration {} ({}) — A child finished unsuccessfully.{DISCARDED_RESULT}\nRead `sbot orchestration show {}` for the current state. This is an automated event, not new user authorization.", run.title, run.id, run.id);
        conn.execute("UPDATE messages SET body=?2,status='queued',answered_by=NULL,turn_ended_at=NULL,delivered_at=NULL WHERE id=?1", params![event,body])?;
    } else {
        ready_notice(conn, run)?;
    }
    Ok(())
}

fn ready_notice(conn: &Connection, run: &Orchestration) -> Result<Option<Message>> {
    if run.status == Status::Active && run.tasks.iter().all(|t| t.state.terminal()) {
        // A step that coordinates parts hands in its step's result: its step forbids `sbot orchestration finish`.
        let body = if automatic_review_conn(conn, &run.session_id)? {
            "All parts are resolved. Hand in your step's result as the step says."
        } else {
            "All tasks are resolved. Review the whole outcome, add any necessary in-scope follow-up tasks, or save the combined report with `sbot orchestration finish`."
        };
        notice(conn, run, &format!("ready:{}", run.revision), body)
    } else if run.status == Status::Active && unsuccessful(run) && has_owner_result(conn, run)? {
        notice(
            conn,
            run,
            &format!("resolved:{}", run.revision),
            if run.control.is_some() {
                "A child finished unsuccessfully. Remaining tasks are held for the user."
            } else {
                "A child finished unsuccessfully. Independent tasks continue."
            },
        )
    } else {
        Ok(None)
    }
}

/// Tells the planner of `run`, a plan the user controls, to hand in its step's result now that every part is accepted,
/// when Sonata holds none: it dropped the planner's result as the user asked for changes to the plan or a part stopped.
/// Nothing else moves the step on. A held result moves it on by itself (`ready_work_item_results`), and the planner
/// stays idle.
fn accepted_notice(conn: &Connection, run: &Orchestration) -> Result<()> {
    if run.control.is_some()
        && run.status == Status::Active
        && run.tasks.iter().all(|t| t.state == TaskState::Succeeded)
        && !has_owner_result(conn, run)?
    {
        notice(
            conn,
            run,
            &format!("ready:{}", run.revision),
            "Every part is accepted, and Sonata holds no result of yours for this step: it drops your result when \
             the user asks for changes to the plan or a part stops. Hand in the step's result now with `sbot result`, \
             as the step says: only then does the delivery go on.",
        )?;
    }
    Ok(())
}

/// Collects `result` for the coordinated task that `session` runs. `evidence` is the engine's snapshot of the
/// result's files when `result` holds the parent's inbox copies of them: dependents get the snapshot, which the
/// parent cannot edit. It is empty when `result` holds the snapshot itself.
pub(super) fn result_conn(conn: &Connection, session: &str, result: &Message, evidence: &[Attachment]) -> Result<bool> {
    let found: Option<(String, String)> = conn
        .query_row(
            "SELECT w.orchestration_id,json_extract(w.execution,'$.spec.key') FROM work_items w JOIN work_item_sessions s ON s.work_item_id=w.id WHERE s.session_id=?1 AND w.orchestration_id IS NOT NULL AND (w.primary_session_id=?1 OR w.followup_session_id=?1) AND (w.workflow_run_id IS NULL OR w.followup_session_id=?1)",
            [session],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((id, key)) = found else { return Ok(false) };
    collect(conn, &id, &key, result, evidence)?;
    Ok(true)
}

/// Whether the chat `session` runs a workflow step, still open, that accepts its subtasks' results without
/// reviewing each: it coordinates parts.
pub(super) fn automatic_review_conn(conn: &Connection, session: &str) -> Result<bool> {
    Ok(conn.query_row("SELECT COALESCE(json_extract(r.definition, '$.steps[' || (SELECT key FROM json_each(r.definition, '$.steps') WHERE json_extract(value,'$.id')=v.step_id) || '].automatic_child_review'),0) FROM workflow_visits v JOIN workflow_runs r ON r.id=v.run_id WHERE v.session_id=?1 AND v.ended_at IS NULL ORDER BY v.ord DESC LIMIT 1", [session], |r|r.get(0)).optional()?.unwrap_or(false))
}

fn controlled_parts_conn(conn: &Connection, session: &str) -> Result<bool> {
    Ok(conn.query_row("SELECT EXISTS(SELECT 1 FROM workflow_visits v JOIN workflow_runs r ON r.id=v.run_id, json_each(r.definition,'$.steps') s WHERE v.session_id=?1 AND v.ended_at IS NULL AND json_extract(s.value,'$.id')=v.step_id AND json_extract(s.value,'$.automatic_child_review')=1 AND json_extract(s.value,'$.role')='writer')", [session], |r| r.get(0))?)
}

/// Ends the user's request for changes to the plan that the chat `session` coordinates, as its bot hands in the plan
/// again: it made the changes it could with `update`, or none. Until then the user can't approve the plan; after, the
/// user can approve it or ask again once required independent reviews pass. The latest
/// feedback still in effect must have reached the planner. Returns whether this hand-in resolved a revision.
pub(super) fn plan_handed_in(conn: &Connection, session: &str, body: &str) -> Result<bool> {
    let id: Option<String> = conn
        .query_row("SELECT id FROM orchestrations WHERE session_id=?1 AND status='active'", [session], |r| r.get(0))
        .optional()?;
    let Some(id) = id else { return Ok(false) };
    let mut run = read(conn, &id)?;
    let Some(control) = run.control.as_mut() else { return Ok(false) };
    let revised = control.changes_requested;
    if !revised && (control.plan_review.is_none() || control.approved) {
        return Ok(false);
    }
    // Cancelling a queued notice withdraws that request but keeps its decision in the audit trail.
    let received: Option<bool> = conn
        .query_row(
            "SELECT m.delivered_at IS NOT NULL FROM orchestration_events e JOIN messages m ON m.id=e.message_id \
             WHERE e.run_id=?1 AND e.event_key LIKE 'plan-feedback:%' AND m.status!='cancelled' \
             ORDER BY m.seq DESC LIMIT 1",
            [&id],
            |r| r.get(0),
        )
        .optional()?;
    if received == Some(false) {
        return Err(invalid("Newer task plan feedback is waiting. End this turn to receive it, then hand in the plan after addressing that request."));
    }
    if let Some(review) = &mut control.plan_review {
        review.submit(&run.tasks, body)?;
        conn.execute("UPDATE messages SET answered_by=?1 WHERE id IN (SELECT message_id FROM orchestration_events WHERE run_id=?1 AND event_key LIKE 'plan-feedback:%') AND status='delivered' AND answered_by IS NULL",[&id])?;
    }
    control.changes_requested = false;
    run.revision += 1;
    save(conn, &run)?;
    Ok(revised)
}

fn passed_result(conn: &Connection, task: &orch::Task) -> Result<bool> {
    let result = task.result_message_id.as_deref().map(|id| get_message_conn(conn, id)).transpose()?.flatten();
    Ok(result.and_then(|m| m.workflow_mark).and_then(|m| m.verdict) == Some(bridge_proto::receipt::Verdict::Passed))
}

/// Puts `task`, a part of the plan `id` the user sends back with `feedback` or runs again, back to waiting on its
/// card, which keeps its chats: it runs from its first step again, implementation and bot review.
fn run_again(conn: &Connection, id: &str, task: &mut orch::Task, feedback: Option<String>) -> Result<()> {
    task.state = TaskState::Waiting;
    task.review = feedback;
    task.session_id = None;
    task.workflow_run_id = None;
    task.request_message_id = None;
    task.archived_at = None;
    task.spec.manual_start = false;
    conn.execute("DELETE FROM orchestration_executions WHERE run_id=?1 AND task_key=?2", params![id, task.spec.key])?;
    Ok(())
}

/// The blocked or failed verdict that `result`, the result of `task`, reports: the verdict its workflow run ended
/// with, else the latest receipt one of the task's own chats handed in. Such a result never counts as succeeded.
fn reported_failure(conn: &Connection, task: &orch::Task, result: Option<&Message>) -> Result<Option<&'static str>> {
    use bridge_proto::receipt::Verdict;
    let verdict = match result.and_then(|m| m.workflow_mark.as_ref()).and_then(|m| m.verdict) {
        Some(verdict) => Some(verdict),
        None => work_items::own_verdict(conn, task.session_id.as_deref().unwrap_or_default(), &task.receipts)?,
    };
    Ok(match verdict {
        Some(Verdict::Blocked) => Some("blocked"),
        Some(Verdict::Failed) => Some("failed"),
        _ => None,
    })
}

/// The blocked or failed verdict that the current result of `task`, a part of a plan the user controls, reports.
/// Without one the user can approve the result, also one no bot review passed: nothing reviewed a part a bot runs on
/// its own, or a subtask the user added for one bot, so the user is its reviewer.
fn approval_refused(conn: &Connection, task: &orch::Task) -> Result<Option<&'static str>> {
    let result = task.result_message_id.as_deref().map(|id| get_message_conn(conn, id)).transpose()?.flatten();
    reported_failure(conn, task, result.as_ref())
}

/// Records `result` for the running task `key`. A step that accepts its subtasks automatically accepts it only when
/// it reports no blocked or failed verdict; otherwise, and without automatic acceptance, it waits for review.
///
/// The result stays in the parent's chat as an orchestration event. Only a result the parent must act on is typed
/// into its bot: one that waits for its review. A part accepted automatically is shown in the chat, never typed
/// (`delivered_at` stays empty), and answered by the orchestration, so that no turn is owed on it. In the first live
/// Large feature each accepted part woke the planner while Sonata held its result: it handed in a progress note that
/// replaced the held plan, and wrote to the user.
fn collect(conn: &Connection, id: &str, key: &str, result: &Message, evidence: &[Attachment]) -> Result<()> {
    let mut run = read(conn, id)?;
    let automatic = automatic_review_conn(conn, &run.session_id)?;
    let task = run.tasks.iter_mut().find(|t| t.spec.key == key).ok_or_else(|| invalid("Task not found."))?;
    if run.status != Status::Active || task.state != TaskState::Running {
        return Err(invalid("This task no longer accepts results."));
    }
    task.result_message_id = Some(result.id.clone());
    task.result = Some(result.body.clone());
    task.attachments = if evidence.is_empty() { result.attachments.clone() } else { evidence.to_vec() };
    task.receipts = result.receipts.clone();
    let controlled = run.control.is_some();
    let accepted = if let Some(control) = &run.control {
        // Working on all tasks accepts only a result a bot review passed. Any other waits for the user, also one no
        // bot reviewed, and holds the parts after it.
        control.mode == Some(orch::ExecutionMode::All) && passed_result(conn, task)?
    } else {
        automatic && reported_failure(conn, task, Some(result))?.is_none()
    };
    task.state = if accepted { TaskState::Succeeded } else { TaskState::AwaitingReview };
    acknowledge(conn, task.request_message_id.as_deref(), &result.id)?;
    conn.execute(
        "UPDATE messages SET system_code = 'orchestration_event', system_params = ?2 WHERE id = ?1",
        params![result.id, json!({"run_id": id, "task": key}).to_string()],
    )?;
    if accepted || controlled {
        conn.execute(
            "UPDATE messages SET status = 'delivered', answered_by = COALESCE(answered_by, ?2) \
             WHERE id = ?1 AND status = 'queued'",
            params![result.id, id],
        )?;
    }
    run.revision += 1;
    save(conn, &run)?;
    if accepted {
        accepted_notice(conn, &run)?;
    }
    Ok(())
}

/// Collects the final `result` of a coordinated task's workflow run, with the engine's snapshots of its files.
pub(super) fn workflow_finished_conn(
    conn: &Connection,
    workflow: &str,
    result: Option<&Message>,
    evidence: &[Attachment],
) -> Result<()> {
    let found: Option<(String, String)> = conn
        .query_row(
            "SELECT run_id, task_key FROM orchestration_executions WHERE workflow_run_id = ?1",
            [workflow],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((id, key)) = found {
        let result = result.ok_or_else(|| invalid("An orchestrated workflow must preserve its final result."))?;
        collect(conn, &id, &key, result, evidence)?;
    }
    Ok(())
}

pub(super) fn combined_receipts(
    conn: &Connection,
    run: &Orchestration,
    submitted: &[crate::receipts::RecordedReceipt],
) -> Result<Vec<crate::receipts::RecordedReceipt>> {
    let mut receipts = work_items::task_request_receipts(conn, &run.session_id)?;
    if let Some(request) = get_message_conn(conn, &run.request_message_id)? {
        crate::receipts::extend_unique(&mut receipts, &request.receipts);
    }
    for task in &run.tasks {
        // These request records preserve the exact prerequisite handoff, even if
        // a prerequisite is later reopened or its current result changes.
        if let Some(id) = &task.request_message_id {
            if let Some(request) = get_message_conn(conn, id)? {
                crate::receipts::extend_unique(&mut receipts, &request.receipts);
            }
        }
        crate::receipts::extend_unique(&mut receipts, &task.receipts);
    }
    crate::receipts::extend_unique(&mut receipts, submitted);
    Ok(receipts)
}

pub(super) fn step_completion_receipts(
    conn: &Connection,
    session: &str,
    submitted: &[crate::receipts::RecordedReceipt],
) -> Result<Vec<crate::receipts::RecordedReceipt>> {
    let id: Option<String> = conn
        .query_row("SELECT id FROM orchestrations WHERE session_id=?1 AND status='active'", [session], |r| r.get(0))
        .optional()?;
    match id {
        Some(id) => combined_receipts(conn, &read(conn, &id)?, submitted),
        None => Ok(submitted.to_vec()),
    }
}

/// A coordinating workflow step closes its graph in the same transaction as its visit.
pub(super) fn finish_step_graph(conn: &Connection, session: &str, result: &Message) -> Result<()> {
    let id: Option<String> = conn
        .query_row("SELECT id FROM orchestrations WHERE session_id=?1 AND status='active'", [session], |r| r.get(0))
        .optional()?;
    let Some(id) = id else { return Ok(()) };
    let mut run = read(conn, &id)?;
    if run.control.as_ref().is_some_and(|c| {
        c.plan_review.is_some()
            && (!c.can_execute(&run.tasks) || run.tasks.iter().any(|t| t.state != TaskState::Succeeded))
    }) {
        return Err(invalid("The approved plan must pass review and every part must succeed."));
    }
    if run.tasks.iter().any(|t| !t.state.terminal()) {
        return Err(invalid("This step is waiting for subtasks and their reviews."));
    }
    run.status = Status::Completed;
    run.final_message_id = Some(result.id.clone());
    run.final_report = Some(result.body.clone());
    run.final_files = result.attachments.clone();
    run.final_receipts = result.receipts.clone();
    run.ended_at = Some(now());
    run.revision += 1;
    save(conn, &run)?;
    acknowledge(conn, Some(&run.request_message_id), &result.id)?;
    cancel_events(conn, &id)?;
    Ok(())
}

pub(super) fn workflow_stopped_conn(conn: &Connection, workflow: &str) -> Result<()> {
    let found: Option<(String, String)> = conn
        .query_row(
            "SELECT run_id, task_key FROM orchestration_executions WHERE workflow_run_id = ?1",
            [workflow],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((id, key)) = found {
        let mut run = read(conn, &id)?;
        if run.status == Status::Active {
            if let Some(task) = run.tasks.iter_mut().find(|t| t.spec.key == key && !t.state.terminal()) {
                task.state = TaskState::Cancelled;
                task.review = Some("The workflow was stopped.".into());
                run.revision += 1;
                orch::block_dependents(&mut run);
                save(conn, &run)?;
                let body = if run.control.is_some() {
                    "A task was cancelled. Remaining tasks are held for the user."
                } else {
                    "A task was cancelled. Independent tasks continue."
                };
                notice(conn, &run, &format!("stopped:{key}"), body)?;
                ready_notice(conn, &run)?;
            }
        }
    }
    Ok(())
}

impl Store {
    /// The parts of the plan `id` whose result the user can approve, and of those the ones no bot review passed.
    pub fn approvable_parts(&self, id: &str) -> Result<(Vec<String>, Vec<String>)> {
        self.get_orchestration(id)?;
        let conn = self.conn.lock().unwrap();
        let run = read(&conn, id)?;
        let (mut keys, mut unreviewed) = (vec![], vec![]);
        if run.control.is_some() {
            for task in run.tasks.iter().filter(|t| t.state == TaskState::AwaitingReview) {
                if approval_refused(&conn, task)?.is_none() {
                    keys.push(task.spec.key.clone());
                    if !passed_result(&conn, task)? {
                        unreviewed.push(task.spec.key.clone());
                    }
                }
            }
        }
        Ok((keys, unreviewed))
    }

    /// Atomic user decision, shared by native controls and chat. Replays are safe; stale, different decisions fail.
    pub fn control_parts(
        &self,
        id: &str,
        revision: i64,
        action: &orch::PartsAction,
        user_message: Option<&str>,
    ) -> Result<Orchestration> {
        self.get_orchestration(id)?;
        let fingerprint = serde_json::to_string(&(revision, action, user_message))?;
        let operation = format!("control:{id}:{fingerprint}");
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let mut run = read(&tx, id)?;
        if let Some(run) = replay(&tx, &run.session_id, &operation, &fingerprint)? {
            if matches!(action, orch::PartsAction::ApprovePlan | orch::PartsAction::Start { .. })
                && run.control.as_ref().is_some_and(|c| c.plan_review.is_some() && !c.can_execute(&run.tasks))
            {
                return Err(invalid("That decision was for an earlier plan. Review the current draft."));
            }
            return Ok(run);
        }
        require_active(&run, revision)?;
        let mut control =
            run.control.clone().ok_or_else(|| invalid("This process does not use task plan controls."))?;
        match action {
            orch::PartsAction::RetryPlanReview => {
                let review =
                    control.plan_review.as_mut().ok_or_else(|| invalid("No independent review configured."))?;
                match review.phase {
                    Phase::Blocked => review.phase = Phase::Validating,
                    Phase::ReviewLimitReached => {
                        review.round += 1;
                        review.phase = Phase::Revising;
                        control.changes_requested = true;
                        discard_owner_results(&tx, &run)?;
                        let report = review
                            .history
                            .last()
                            .and_then(|r| r.result.as_ref())
                            .ok_or_else(|| invalid("The previous review is missing."))?;
                        let feedback = serde_json::to_string(&report.report)?;
                        notice(
                            &tx,
                            &run,
                            &format!("plan-feedback:{revision}"),
                            &format!(
                                "The user requested one more round. Address the last independent review in this plan. \
                             Explain each blocking finding on a line starting F1:, F2:, etc. \
                             Hand in with sbot result --verdict passed.\n{feedback}"
                            ),
                        )?;
                    }
                    _ => return Err(invalid("The plan review is not paused.")),
                }
                review.error = None;
            }
            orch::PartsAction::ApprovePlan => {
                if control.changes_requested {
                    return Err(invalid("Wait for the revised task plan before approving it."));
                }
                orch::validate_part_order(&work_items::part_order(&run))?;
                if let Some(review) = &mut control.plan_review {
                    if review.phase != Phase::AwaitingApproval || !review.passed(&run.tasks) {
                        return Err(invalid("This task plan must pass independent review before approval."));
                    }
                    review.phase = Phase::Approved;
                }
                control.approved = true;
                control.materialized = true;
                control.legacy = false;
                control.mode = None;
                control.released_task = None;
                for task in run.tasks.iter_mut().filter(|t| t.state == TaskState::Waiting) {
                    task.spec.manual_start = false;
                }
            }
            orch::PartsAction::RevisePlan { comment } => {
                if comment.trim().is_empty() {
                    return Err(invalid("Describe the changes to the task plan."));
                }
                if run.tasks.iter().any(|t| t.state == TaskState::Running) {
                    return Err(invalid("Wait for the running part before revising the plan."));
                }
                if let Some(review) = &mut control.plan_review {
                    if review.phase == Phase::ReviewLimitReached {
                        review.round += 1;
                    }
                    review.revise();
                }
                control.approved = false;
                control.changes_requested = true;
                control.legacy = false;
                control.mode = None;
                control.released_task = None;
                discard_owner_results(&tx, &run)?;
                notice(&tx, &run, &format!("plan-feedback:{revision}"), &format!("The user requests changes to the task plan: {comment}\nMake the changes you can to the waiting tasks with orchestration update, then hand in the plan with sbot result. Hand in also when you changed nothing: the user can approve the plan again only after your hand-in. Say in your result which requested changes you couldn't make, and why. Do not start implementation."))?;
            }
            orch::PartsAction::Start { mode } => {
                if !control.can_execute(&run.tasks) {
                    return Err(invalid("Approve the task plan before starting implementation."));
                }
                if run.tasks.iter().any(|t| t.state == TaskState::AwaitingReview) {
                    return Err(invalid("Review the completed task before starting another."));
                }
                let next = run
                    .tasks
                    .iter_mut()
                    .find(|t| t.state != TaskState::Succeeded)
                    .ok_or_else(|| invalid("All parts are already accepted."))?;
                if next.state == TaskState::Running && *mode == orch::ExecutionMode::One {
                    return Err(invalid("A task is already running. Use Pause after this task."));
                }
                // The plan waits on its next task: once it stopped (cancelled, or failed to start or to finish),
                // starting runs it again, as nothing else can.
                if matches!(next.state, TaskState::Cancelled | TaskState::Failed | TaskState::Blocked) {
                    run_again(&tx, id, next, None)?;
                }
                let released = (*mode == orch::ExecutionMode::One).then(|| next.spec.key.clone());
                // Starting is the user's permission to run what it releases, the next task or every waiting one, also
                // a task set to start by hand: an older plan has such tasks, and their cards no longer start them.
                for task in run
                    .tasks
                    .iter_mut()
                    .filter(|t| t.state == TaskState::Waiting && released.as_ref().is_none_or(|key| *key == t.spec.key))
                {
                    task.spec.manual_start = false;
                }
                control.mode = Some(*mode);
                control.released_task = released;
            }
            orch::PartsAction::Pause => {
                control.mode = Some(orch::ExecutionMode::One);
                control.released_task = None;
            }
            orch::PartsAction::ApproveTask { task, result_message_id }
            | orch::PartsAction::ReviseTask { task, result_message_id, .. } => {
                if control.plan_review.is_some() && !control.can_execute(&run.tasks) {
                    return Err(invalid("Approve the independently reviewed plan first."));
                }
                if run.tasks.iter().any(|t| t.state == TaskState::Running) {
                    return Err(invalid("Wait for the running task before reviewing another result."));
                }
                let part =
                    run.tasks.iter_mut().find(|t| t.spec.key == *task).ok_or_else(|| invalid("Task not found."))?;
                if part.result_message_id.as_deref() != Some(result_message_id) {
                    return Err(invalid("The task result changed. Read the current result before reviewing it."));
                }
                if let orch::PartsAction::ReviseTask { comment, .. } = action {
                    if comment.trim().is_empty() {
                        return Err(invalid("Describe the changes to this task."));
                    }
                    if !matches!(part.state, TaskState::AwaitingReview | TaskState::Succeeded | TaskState::Failed) {
                        return Err(invalid("This task has no completed execution to revise."));
                    }
                    run_again(&tx, id, part, Some(comment.clone()))?;
                    control.mode = Some(orch::ExecutionMode::One);
                    control.released_task = Some(task.clone());
                } else {
                    if part.state != TaskState::AwaitingReview {
                        return Err(invalid("Only a task whose result waits for review can be approved."));
                    }
                    if let Some(verdict) = approval_refused(&tx, part)? {
                        return Err(invalid(format!(
                            "This result reports a {verdict} verdict, so it can't be approved. \
                             Request changes to this task instead."
                        )));
                    }
                    part.state = TaskState::Succeeded;
                    part.review = Some("Approved by the user.".into());
                    control.released_task = None;
                    control.mode = Some(orch::ExecutionMode::One);
                }
            }
        }
        control.decisions.push(orch::ControlDecision {
            at: now(),
            user_message_id: user_message.map(str::to_string),
            revision,
            action: action.clone(),
            review_request: control
                .plan_review
                .as_ref()
                .filter(|_| matches!(action, orch::PartsAction::ApprovePlan))
                .and_then(|review| review.history.last())
                .map(|r| r.request_id.clone()),
            approved_tasks: matches!(action, orch::PartsAction::ApprovePlan)
                .then(|| run.tasks.iter().map(|t| t.spec.clone()).collect()),
        });
        run.control = Some(control);
        run.revision += 1;
        save(&tx, &run)?;
        if matches!(action, orch::PartsAction::ApprovePlan)
            && run.control.as_ref().is_some_and(|c| c.plan_review.is_some())
        {
            for task in &run.tasks {
                tx.execute(
                    "UPDATE work_items SET rowid=(SELECT MAX(rowid)+1 FROM work_items) WHERE id=?1",
                    [work_items::execution_id(id, task)],
                )?;
            }
        }
        if matches!(action, orch::PartsAction::ApproveTask { .. }) {
            accepted_notice(&tx, &run)?;
        }
        record_operation(&tx, &run, &operation, &fingerprint)?;
        acknowledge(&tx, user_message, &run.id)?;
        tx.commit()?;
        Ok(run)
    }

    pub fn get_orchestration(&self, id: &str) -> Result<Orchestration> {
        let run = read(&self.conn.lock().unwrap(), id)?;
        if !self.includes(&run.project_id) {
            return Err(crate::ProjectError::Mismatch.into());
        }
        Ok(run)
    }

    pub fn list_orchestrations(&self) -> Result<Vec<Orchestration>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt =
            conn.prepare("SELECT id FROM orchestrations WHERE ?1 IS NULL OR project_id = ?1 ORDER BY rowid")?;
        let rows =
            stmt.query_map([&self.project_id], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter()
            .map(|id| read(&conn, &id))
            .filter(|r: &Result<Orchestration>| r.as_ref().map_or(true, |r| self.includes(&r.project_id)))
            .collect()
    }

    pub fn orchestration_operation(&self, session: &str, key: &str) -> Result<Option<Orchestration>> {
        self.check_owner("sessions", session)?;
        let conn = self.conn.lock().unwrap();
        let id: Option<String> = conn
            .query_row(
                "SELECT run_id FROM orchestration_operations WHERE session_id = ?1 AND operation_key = ?2",
                params![session, key],
                |r| r.get(0),
            )
            .optional()?;
        id.map(|id| read(&conn, &id)).transpose()
    }

    pub fn orchestration_replay(&self, session: &str, key: &str, fingerprint: &str) -> Result<Option<Orchestration>> {
        self.check_owner("sessions", session)?;
        replay(&self.conn.lock().unwrap(), session, key, fingerprint)
    }

    /// Records `run`, or returns the run that `key` already recorded with the same input. The flag says whether
    /// this call created it.
    pub fn create_orchestration(
        &self,
        run: &Orchestration,
        key: &str,
        fingerprint: &str,
    ) -> Result<(Orchestration, bool)> {
        self.check_owner("sessions", &run.session_id)?;
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        if let Some(run) = replay(&tx, &run.session_id, key, fingerprint)? {
            return Ok((run, false));
        }
        let session = open_session_conn(&tx, &run.session_id)?;
        if session.project_id != run.project_id {
            return Err(crate::ProjectError::Mismatch.into());
        }
        let busy: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM orchestrations WHERE session_id = ?1 AND status = 'active')",
            [&run.session_id],
            |r| r.get(0),
        )?;
        if busy {
            return Err(invalid(
                "This Master conversation already has an active orchestration. Update it or start a new conversation.",
            ));
        }
        orch::validate_graph(&work_items::dependency_context(&tx, run)?.tasks)?;
        if run.tasks.iter().any(|t| t.spec.retry_of.is_some()) {
            return Err(invalid(
                "A new orchestration has no failed task, so none of its tasks can set retry_of. \
                 Add the retry with update.",
            ));
        }
        tx.execute(
            "INSERT INTO orchestrations VALUES (?1, ?2, ?3, ?4, 'active', ?5)",
            params![run.id, run.project_id, run.session_id, run.request_message_id, serde_json::to_string(run)?],
        )?;
        save(&tx, run)?;
        record_operation(&tx, run, key, fingerprint)?;
        // A committed orchestration owns this request even if the app exits before the CLI turn ends.
        acknowledge(&tx, Some(&run.request_message_id), &run.id)?;
        tx.commit()?;
        Ok((run.clone(), true))
    }

    /// Applies the update, or returns the run as it is when `key` already applied the same input. The flag says
    /// whether this call applied it. With `user_added`, `add` holds subtasks the user put on the board: the user's own
    /// decision, so a plan the user controls keeps its approval and execution choice, even while a part runs, and they
    /// wait at its end for their turn.
    pub fn update_orchestration(
        &self,
        id: &str,
        revision: i64,
        key: &str,
        fingerprint: &str,
        add: Vec<orch::Task>,
        replace: Vec<orch::Task>,
        reviews: &[orch::Review],
        remove: &[String],
        order: &[String],
        answered: Option<&str>,
        user_added: bool,
    ) -> Result<(Orchestration, bool)> {
        self.get_orchestration(id)?;
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let mut run = read(&tx, id)?;
        if let Some(run) = replay(&tx, &run.session_id, key, fingerprint)? {
            return Ok((run, false));
        }
        require_active(&run, revision)?;
        if run.control.is_some() && !reviews.is_empty() {
            return Err(invalid(
                "These parts require the user's review. Use the task review controls on a user request.",
            ));
        }
        if (!remove.is_empty() || !order.is_empty()) && (user_added || run.control.is_none()) {
            return Err(invalid("Only a proposed task plan can be reordered or trimmed."));
        }
        if !user_added && run.control.as_ref().is_some_and(|c| c.plan_review.is_some()) {
            discard_owner_results(&tx, &run)?;
        }
        if let Some(control) = run.control.as_mut().filter(|_| !user_added) {
            if let Some(review) = &mut control.plan_review {
                if matches!(review.phase, Phase::ReviewLimitReached | Phase::Blocked) {
                    return Err(invalid("Wait for user guidance before revising this plan."));
                }
                if review.phase != Phase::Drafting {
                    review.revise();
                    control.changes_requested = true;
                }
                // Keep existing cards untouched until the new definitions are approved.
                control.materialized = false;
            }
            if run.tasks.iter().any(|t| t.state == TaskState::Running) {
                return Err(invalid("Wait for the running part before revising its task plan."));
            }
            control.approved = false;
            // Only a hand-in after receiving the latest feedback ends the request; an update may answer an older turn.
            control.legacy = false;
            control.mode = None;
            control.released_task = None;
        }
        let mut keys = std::collections::HashSet::new();
        for key in remove {
            let at = run
                .tasks
                .iter()
                .position(|t| &t.spec.key == key && t.work_item_id.is_none() && t.state == TaskState::Waiting)
                .ok_or_else(|| invalid(format!("Unknown or started draft task: {key}.")))?;
            if work_items::graph_tasks(&tx, id)?.iter().any(|t| &t.spec.key == key) {
                return Err(invalid("Cards already created cannot be removed by editing a draft."));
            }
            run.tasks.remove(at);
        }
        for mut task in replace {
            if !keys.insert(task.spec.key.clone()) {
                return Err(invalid("A task was replaced twice."));
            }
            let old = run
                .tasks
                .iter_mut()
                .find(|t| t.spec.key == task.spec.key)
                .ok_or_else(|| invalid("Task to replace not found."))?;
            if old.state != TaskState::Waiting || old.work_item_id.is_some() && run.control.is_some() {
                return Err(invalid("Only tasks that have not started can be replaced."));
            }
            task.work_item_id = old.work_item_id.clone();
            task.started_from = old.started_from.clone();
            *old = task;
        }
        let joined: Vec<String> = if user_added && run.control.is_some() {
            add.iter().map(|t| work_items::execution_id(&run.id, t)).collect()
        } else {
            vec![]
        };
        run.tasks.extend(add);
        if !order.is_empty() {
            if order.len() != run.tasks.len()
                || order.iter().collect::<std::collections::HashSet<_>>().len() != order.len()
                || run.tasks.iter().enumerate().any(|(i, t)| {
                    !order.contains(&t.spec.key)
                        || (t.state != TaskState::Waiting || t.work_item_id.is_some()) && order[i] != t.spec.key
                })
            {
                return Err(invalid(
                    "List every key exactly once in order and leave started tasks and board additions in place.",
                ));
            }
            run.tasks.sort_by_key(|t| order.iter().position(|k| k == &t.spec.key));
        }
        orch::validate_graph(&work_items::dependency_context(&tx, &run)?.tasks)?;
        if run.control.is_some() {
            orch::validate_part_order(&work_items::part_order(&run))?;
            for task in &mut run.tasks {
                task.spec.manual_start = false;
            }
        }
        if !user_added {
            if let Some(review) = run.control.as_mut().and_then(|c| c.plan_review.as_mut()) {
                review.validate(&run.tasks)?;
            }
        }
        for review in reviews {
            let task = run
                .tasks
                .iter_mut()
                .find(|t| t.spec.key == review.task)
                .ok_or_else(|| invalid("Task to review not found."))?;
            if task.state != TaskState::AwaitingReview || review.explanation.trim().is_empty() {
                return Err(invalid("Review requires a completed execution and a nonempty explanation."));
            }
            if review.succeeded {
                let result = task.result_message_id.as_deref().map(|id| get_message_conn(&tx, id)).transpose()?;
                if let Some(verdict) = reported_failure(&tx, task, result.flatten().as_ref())? {
                    return Err(invalid(format!(
                        "This result reports a {verdict} verdict and cannot be accepted as succeeded. \
                         Reject it with an explanation, then schedule the work it needs."
                    )));
                }
            }
            task.state = if review.succeeded { TaskState::Succeeded } else { TaskState::Failed };
            task.review = Some(review.explanation.clone());
        }
        // After the reviews, so that one update can reject a result and try its task again.
        orch::check_retries(&run.tasks)?;
        orch::block_dependents(&mut run);
        run.revision += 1;
        save(&tx, &run)?;
        // A plan's order is its cards' order (`graph_tasks`). A subtask the user made while the plan was a draft is
        // older than the plan's cards: it joins last all the same.
        for id in &joined {
            tx.execute("UPDATE work_items SET rowid=(SELECT MAX(rowid)+1 FROM work_items) WHERE id=?1", [id])?;
        }
        record_operation(&tx, &run, key, fingerprint)?;
        // A writer may have saved an edit and still owe the revised hand-in. Preserve
        // the outstanding request so restart recovery can redeliver it.
        if !run.control.as_ref().is_some_and(|c| c.plan_review.is_some() && c.changes_requested) {
            acknowledge(&tx, answered, &run.id)?;
        }
        ready_notice(&tx, &run)?;
        tx.commit()?;
        Ok((run, true))
    }

    /// Starts the task `expected` with `bot`, while it is still ready and, with `turns`, the delivery whose parts take
    /// turns, while no other part of that delivery runs. A part records `started_from`, the commit its delivery's
    /// branch was at as it starts (`Task::started_from`).
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_orchestration_bot(
        &self,
        id: &str,
        expected: &orch::Task,
        bot: &str,
        message_id: &str,
        message: &NewMessage,
        turns: Option<&str>,
        started_from: Option<&str>,
    ) -> Result<Option<Routed>> {
        self.get_orchestration(id)?;
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let mut run = read(&tx, id)?;
        let key = &expected.spec.key;
        let pos = run.tasks.iter().position(|t| t.spec.key == *key).ok_or_else(|| invalid("Task not found."))?;
        if !startable(&tx, &run, pos, expected, turns)? {
            return Ok(None);
        }
        let session = create_session_conn(&tx, bot, Some(&run.tasks[pos].spec.title), Some(&run.session_id))?;
        let message = insert_message_conn(
            &tx,
            message_id,
            &NewMessage { recipient_session: Some(session.id.clone()), ..message.clone() },
        )?;
        tx.execute("UPDATE sessions SET open_request_id = ?2 WHERE id = ?1", params![session.id, message_id])?;
        let session = get_session_conn(&tx, &session.id)?.expect("created session");
        let task = &mut run.tasks[pos];
        task.session_id = Some(session.id.clone());
        task.request_message_id = Some(message_id.into());
        task.state = TaskState::Running;
        task.started_from = started_from.map(str::to_string);
        if let Some(control) = &mut run.control {
            control.last_started_task = Some(key.clone());
        }
        tx.execute("INSERT INTO orchestration_executions VALUES (?1, ?2, ?3, NULL)", params![id, key, session.id])?;
        run.revision += 1;
        save(&tx, &run)?;
        tx.commit()?;
        Ok(Some(Routed { session, message, created: true }))
    }

    /// Starts the task `expected` with the workflow run `workflow`, as `dispatch_orchestration_bot` starts one.
    pub fn dispatch_orchestration_workflow(
        &self,
        id: &str,
        expected: &orch::Task,
        workflow: &WorkflowRun,
        first: &VisitOpen,
        turns: Option<&str>,
        started_from: Option<&str>,
    ) -> Result<Option<Routed>> {
        self.get_orchestration(id)?;
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let mut run = read(&tx, id)?;
        let key = &expected.spec.key;
        let pos = run.tasks.iter().position(|t| t.spec.key == *key).ok_or_else(|| invalid("Task not found."))?;
        if !startable(&tx, &run, pos, expected, turns)? {
            return Ok(None);
        }
        open_session_conn(&tx, &run.session_id)?;
        // The assigned snapshot remains runnable if the reusable workflow is subsequently edited/deleted.
        let source = workflow.workflow_id.as_ref().filter(|id| get_workflow_conn(&tx, id).ok().flatten().is_some());
        tx.execute("INSERT INTO workflow_runs (id, workflow_id, name, definition, request, request_files, opener_session, status, created_at, project_id, request_by) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'running', ?8, ?9, ?10)",
            params![workflow.id, source, workflow.name, serde_json::to_string(&workflow.def)?, workflow.request,
                serde_json::to_string(&workflow.request_files)?, run.session_id, now(), run.project_id, workflow.request_by])?;
        let opened = open_visit_conn(&tx, &workflow.id, 1, first)?;
        let task = &mut run.tasks[pos];
        task.session_id = Some(opened.session.id.clone());
        task.workflow_run_id = Some(workflow.id.clone());
        task.request_message_id = Some(opened.message.id.clone());
        task.state = TaskState::Running;
        task.started_from = started_from.map(str::to_string);
        if let Some(control) = &mut run.control {
            control.last_started_task = Some(key.clone());
        }
        tx.execute(
            "INSERT INTO orchestration_executions VALUES (?1, ?2, ?3, ?4)",
            params![id, key, opened.session.id, workflow.id],
        )?;
        run.revision += 1;
        save(&tx, &run)?;
        tx.commit()?;
        Ok(Some(opened))
    }

    pub fn fail_orchestration_dispatch(&self, id: &str, expected: &orch::Task, reason: &str) -> Result<()> {
        self.get_orchestration(id)?;
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let mut run = read(&tx, id)?;
        let key = &expected.spec.key;
        if run.status == Status::Active {
            if let Some(task) = run.tasks.iter_mut().find(|t| *t == expected && t.state == TaskState::Waiting) {
                task.state = TaskState::Failed;
                task.review = Some(reason.into());
                run.revision += 1;
                orch::block_dependents(&mut run);
                save(&tx, &run)?;
                notice(&tx, &run, &format!("failed:{key}"), &format!("Task {key} could not start: {reason}"))?;
                ready_notice(&tx, &run)?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn finish_orchestration(
        &self,
        id: &str,
        revision: i64,
        report: &str,
        files: &[Attachment],
        answered: Option<&str>,
        receipts: &[crate::receipts::RecordedReceipt],
    ) -> Result<Message> {
        self.get_orchestration(id)?;
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let mut run = read(&tx, id)?;
        let submitted = receipts;
        let receipts = combined_receipts(&tx, &run, submitted)?;
        if let (Status::Completed, Some(final_id)) = (&run.status, run.final_message_id.as_deref()) {
            let message = get_message_conn(&tx, final_id)?.ok_or_else(|| invalid("The final report was removed."))?;
            if crate::receipts::same_submission(&message, report, files, &receipts)
                || crate::receipts::same_submission(&message, report, files, submitted)
            {
                return Ok(message);
            }
        }
        require_active(&run, revision)?;
        if run.control.as_ref().is_some_and(|c| c.plan_review.is_some()) {
            return Err(invalid("Use sbot result for the planning step."));
        }
        if report.trim().is_empty() || run.tasks.iter().any(|t| !t.state.terminal()) {
            return Err(invalid("A nonempty final report and resolved tasks (including every review) are required."));
        }
        let session = open_session_conn(&tx, &run.session_id)?;
        let request =
            get_message_conn(&tx, &run.request_message_id)?.ok_or_else(|| invalid("Original request not found."))?;
        let recipient_session = request.sender_session.clone();
        let recipient = request.sender.clone();
        let message = NewMessage {
            receipts,
            sender: session.bot_id,
            recipient: recipient.clone(),
            sender_session: Some(session.id.clone()),
            recipient_session,
            kind: MessageKind::Text,
            body: report.into(),
            attachments: files.to_vec(),
            system_code: None,
            system_params: None,
            status: if recipient == USER { MessageStatus::Delivered } else { MessageStatus::Queued },
            chain_id: new_id(),
            hop: 0,
            in_reply_to: Some(run.request_message_id.clone()),
        };
        let message = insert_message_conn(&tx, &new_id(), &message)?;
        acknowledge(&tx, Some(&run.request_message_id), &message.id)?;
        acknowledge(&tx, answered, &message.id)?;
        run.status = Status::Completed;
        run.final_message_id = Some(message.id.clone());
        run.final_report = Some(report.into());
        run.final_files = files.to_vec();
        run.final_receipts = message.receipts.clone();
        run.ended_at = Some(now());
        run.revision += 1;
        save(&tx, &run)?;
        cancel_events(&tx, id)?;
        let workflow_step: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM workflow_visits WHERE session_id=?1 AND ended_at IS NULL)",
            [&session.id],
            |r| r.get(0),
        )?;
        if !workflow_step {
            tx.execute("UPDATE sessions SET open_request_id=NULL WHERE id=?1", [&session.id])?;
            discard_owner_results(&tx, &run)?;
            if !result_conn(&tx, &session.id, &message, &[])? {
                work_items::complete(&tx, &session.id, &message, None)?;
            }
        }
        tx.commit()?;
        Ok(message)
    }

    pub fn cancel_orchestration(&self, id: &str, key: Option<&str>) -> Result<Orchestration> {
        self.get_orchestration(id)?;
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let mut run = read(&tx, id)?;
        if run.status != Status::Active {
            return Ok(run);
        }
        if key.is_some_and(|key| !run.tasks.iter().any(|t| t.spec.key == key)) {
            return Err(invalid("Task not found."));
        }
        for task in &mut run.tasks {
            if key.is_none_or(|key| task.spec.key == key) && !task.state.terminal() {
                task.state = TaskState::Cancelled;
                task.review = Some("Cancelled.".into());
            }
        }
        orch::block_dependents(&mut run);
        if key.is_none() {
            run.status = Status::Cancelled;
            run.ended_at = Some(now());
        }
        run.revision += 1;
        save(&tx, &run)?;
        if key.is_none() {
            // A cancelled owner must never be resumed by its old held result.
            discard_owner_results(&tx, &run)?;
            cancel_events(&tx, id)?;
        } else {
            ready_notice(&tx, &run)?;
        }
        tx.commit()?;
        Ok(run)
    }

    pub fn set_orchestration_task_archived(&self, id: &str, key: &str, archive: bool) -> Result<()> {
        self.get_orchestration(id)?;
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let mut run = read(&tx, id)?;
        let task = run.tasks.iter_mut().find(|t| t.spec.key == key).ok_or_else(|| invalid("Task not found."))?;
        if !task.state.terminal() {
            return Err(invalid("Cancel or finish the task before marking it done."));
        }
        task.archived_at = archive.then(now);
        save(&tx, &run)?;
        tx.commit()?;
        Ok(())
    }

    /// Whether the chat `session` runs a workflow step, still open, that accepts its subtasks automatically: a step
    /// that coordinates parts.
    pub fn coordinates_parts(&self, session: &str) -> Result<bool> {
        self.check_owner("sessions", session)?;
        automatic_review_conn(&self.conn.lock().unwrap(), session)
    }

    pub fn user_controls_parts(&self, session: &str) -> Result<bool> {
        self.check_owner("sessions", session)?;
        controlled_parts_conn(&self.conn.lock().unwrap(), session)
    }

    pub fn orchestration_of_session(&self, session: &str) -> Result<Option<(Orchestration, Option<String>)>> {
        self.check_owner("sessions", session)?;
        let conn = self.conn.lock().unwrap();
        let parent: Option<String> = conn
            .query_row(
                "SELECT id FROM orchestrations WHERE session_id = ?1 ORDER BY rowid DESC LIMIT 1",
                [session],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = parent {
            return Ok(Some((read(&conn, &id)?, None)));
        }
        let found: Option<(String, String)> = conn.query_row(
            "WITH RECURSIVE ancestors(id, opened_by) AS (SELECT id, opened_by FROM sessions WHERE id = ?1 UNION SELECT s.id, s.opened_by FROM sessions s JOIN ancestors a ON s.id = a.opened_by) SELECT e.run_id, e.task_key FROM orchestration_executions e WHERE e.session_id IN (SELECT id FROM ancestors) OR e.workflow_run_id IN (SELECT run_id FROM workflow_run_sessions WHERE session_id IN (SELECT id FROM ancestors)) LIMIT 1", [session], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        found.map(|(id, key)| Ok((read(&conn, &id)?, Some(key)))).transpose()
    }
}

/// Whether task `pos` of `run` is still `expected`, ready, and, with `turns`, not waiting for its turn in that
/// delivery (`delivery::part_running_conn`).
fn startable(
    conn: &Connection,
    run: &Orchestration,
    pos: usize,
    expected: &orch::Task,
    turns: Option<&str>,
) -> Result<bool> {
    if &run.tasks[pos] != expected || !orch::ready(&work_items::dependency_context(conn, run)?, &run.tasks[pos]) {
        return Ok(false);
    }
    match turns {
        Some(root) => Ok(!delivery::part_running_conn(conn, root, &run.session_id)?),
        None => Ok(true),
    }
}

fn cancel_events(conn: &Connection, id: &str) -> Result<()> {
    conn.execute("UPDATE messages SET status = 'cancelled' WHERE status = 'queued' AND (id IN (SELECT message_id FROM orchestration_events WHERE run_id = ?1) OR (system_code = 'orchestration_event' AND json_extract(system_params, '$.run_id') = ?1))", [id])?;
    Ok(())
}
