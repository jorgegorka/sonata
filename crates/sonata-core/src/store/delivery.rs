//! Each project's delivery settings, and the copies of the code its tasks work in.
use super::*;

/// Migration 20 only adds tables, so a database rewound to an older version still has them and opens.
/// `probe` is the setup check's state; `delivery_workspaces` holds the tasks' copies of the code.
pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS project_delivery_settings (
  project_id TEXT PRIMARY KEY REFERENCES projects(id),
  settings TEXT NOT NULL,
  probe TEXT,
  updated_at TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS delivery_workspaces (
  work_item_id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id),
  repository TEXT NOT NULL, path TEXT NOT NULL UNIQUE,
  branch TEXT NOT NULL, base_branch TEXT NOT NULL, base_sha TEXT NOT NULL,
  status TEXT NOT NULL CHECK (status IN ('creating','ready','removed','failed')),
  leftovers TEXT, error TEXT, created_at TEXT NOT NULL, removed_at TEXT);
CREATE INDEX IF NOT EXISTS delivery_workspaces_open
  ON delivery_workspaces(status) WHERE status != 'removed';
";

/// Migration 21 only adds the wait between tries at removing a copy: how many removals failed in a row, and when
/// the next pass may try again. A database rewound to an older version may still have them, so it adds only what
/// is missing.
pub(super) fn copy_retries(conn: &Connection) -> rusqlite::Result<()> {
    add_column(conn, "delivery_workspaces", "attempts", "INTEGER NOT NULL DEFAULT 0")?;
    add_column(conn, "delivery_workspaces", "retry_at", "TEXT")
}

impl Store {
    pub fn delivery_settings(&self) -> Result<Option<DeliverySettings>> {
        let conn = self.conn.lock().unwrap();
        let json: Option<String> = conn
            .query_row(
                "SELECT settings FROM project_delivery_settings WHERE project_id = ?1",
                [self.project_key()],
                |r| r.get(0),
            )
            .optional()?;
        Ok(json.map(|json| serde_json::from_str(&json)).transpose()?)
    }

    /// The copy of the code of the delivery `work_item`, in any state.
    pub fn delivery_copy(&self, work_item: &str) -> Result<Option<DeliveryWorkspace>> {
        Ok(copy_conn(&self.conn.lock().unwrap(), work_item)?)
    }

    /// The copies of the code of this project's deliveries, in any state.
    pub fn delivery_copy_rows(&self) -> Result<Vec<DeliveryWorkspace>> {
        let conn = self.conn.lock().unwrap();
        let mut rows =
            conn.prepare(&format!("SELECT {COPY_COLUMNS} FROM delivery_workspaces WHERE project_id = ?1"))?;
        let copies = rows.query_map([self.project_key()], copy_from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(copies)
    }

    /// Tasks of this project that have a copy of the code now.
    pub fn delivery_copies(&self) -> Result<u32> {
        Ok(self.conn.lock().unwrap().query_row(
            "SELECT COUNT(*) FROM delivery_workspaces WHERE project_id = ?1 AND status = 'ready'",
            [self.project_key()],
            |r| r.get(0),
        )?)
    }

    /// Claims the making of `copy` for this call, as `creating`: the primary key lets one call claim it. None
    /// when this call claimed it, else the row another call made first.
    pub fn claim_delivery_copy(&self, copy: &DeliveryWorkspace) -> Result<Option<DeliveryWorkspace>> {
        let conn = self.conn.lock().unwrap();
        let claimed = conn.execute(
            &format!(
                "INSERT OR IGNORE INTO delivery_workspaces ({COPY_COLUMNS}) \
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)"
            ),
            params![
                copy.work_item_id,
                copy.project_id,
                copy.repository,
                copy.path,
                copy.branch,
                copy.base_branch,
                copy.base_sha,
                WorkspaceStatus::Creating.as_str(),
                copy.leftovers,
                copy.error,
                copy.created_at,
                copy.removed_at,
                copy.attempts,
                copy.retry_at
            ],
        )?;
        if claimed == 1 {
            return Ok(None);
        }
        let taken = || CoreError::Internal(format!("another task's copy is at {}", copy.path));
        Ok(Some(copy_conn(&conn, &copy.work_item_id)?.ok_or_else(taken)?))
    }

    /// Records the branch and base commit of a copy being made, before Git makes the branch.
    pub fn name_delivery_copy(&self, work_item: &str, branch: &str, base_sha: &str) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "UPDATE delivery_workspaces SET branch = ?2, base_sha = ?3 WHERE work_item_id = ?1 AND status = 'creating'",
            params![work_item, branch, base_sha],
        )?;
        Ok(())
    }

    /// The copy at its canonical `path` is made.
    pub fn delivery_copy_ready(&self, work_item: &str, path: &str) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "UPDATE delivery_workspaces SET status = 'ready', path = ?2 WHERE work_item_id = ?1 AND status = 'creating'",
            params![work_item, path],
        )?;
        Ok(())
    }

    /// The copy could not be made, and nothing of it is left in Sonata's folder.
    pub fn delivery_copy_failed(&self, work_item: &str, error: &str) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "UPDATE delivery_workspaces SET status = 'failed', error = ?2 WHERE work_item_id = ?1 AND status = 'creating'",
            params![work_item, error],
        )?;
        Ok(())
    }

    /// Every project's ready copies whose delivery is over and that may be tried at `now`, oldest first, each with
    /// its task's title: the task is finished or gone, no task below it is unfinished, has a session in `kept` or
    /// has a chat whose workflow run or plan is still on, and no failed removal makes it wait past `now`.
    pub fn delivery_copies_to_tidy(&self, now: &str, kept: &[String]) -> Result<Vec<(DeliveryWorkspace, String)>> {
        let conn = self.conn.lock().unwrap();
        let sql = format!(
            "{} SELECT {COPY_COLUMNS}, \
             COALESCE((SELECT w.title FROM work_items w WHERE w.id = work_item_id), work_item_id) \
             FROM delivery_workspaces WHERE status = 'ready' AND (retry_at IS NULL OR retry_at <= ?1) \
             AND work_item_id NOT IN (SELECT root FROM busy) ORDER BY created_at, work_item_id",
            busy_deliveries(READY_COPIES)
        );
        let mut statement = conn.prepare(&sql)?;
        let kept = serde_json::to_string(kept)?;
        let rows =
            statement.query_map(params![now, kept], |r| Ok((copy_from_row(r)?, r.get::<_, String>(COPY_COUNT)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Every project's copies that a call claimed and has not made yet, oldest first.
    pub fn delivery_copies_creating(&self) -> Result<Vec<DeliveryWorkspace>> {
        let conn = self.conn.lock().unwrap();
        let sql = format!(
            "SELECT {COPY_COLUMNS} FROM delivery_workspaces WHERE status = 'creating' ORDER BY created_at, work_item_id"
        );
        let mut statement = conn.prepare(&sql)?;
        let rows = statement.query_map([], copy_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The uncommitted work of a ready copy is saved under `reference`.
    pub fn delivery_copy_leftovers(&self, work_item: &str, reference: &str) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "UPDATE delivery_workspaces SET leftovers = ?2 WHERE work_item_id = ?1 AND status = 'ready'",
            params![work_item, reference],
        )?;
        Ok(())
    }

    /// A ready copy could not be removed this time; it stays ready, and no pass tries it again before `retry_at`.
    pub fn delivery_copy_error(&self, work_item: &str, error: &str, retry_at: &str) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "UPDATE delivery_workspaces SET error = ?2, attempts = attempts + 1, retry_at = ?3 \
             WHERE work_item_id = ?1 AND status = 'ready'",
            params![work_item, error, retry_at],
        )?;
        Ok(())
    }

    /// A ready copy is removed from the repository and from Sonata's folder.
    pub fn delivery_copy_removed(&self, work_item: &str) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "UPDATE delivery_workspaces SET status = 'removed', removed_at = ?2, error = NULL, attempts = 0, \
             retry_at = NULL WHERE work_item_id = ?1 AND status = 'ready'",
            params![work_item, now()],
        )?;
        Ok(())
    }

    /// At startup, every project's ready copies may be tried again at once, and their failed removals count afresh.
    pub fn retry_delivery_copies_now(&self) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "UPDATE delivery_workspaces SET attempts = 0, retry_at = NULL \
             WHERE status = 'ready' AND (attempts != 0 OR retry_at IS NOT NULL)",
            [],
        )?;
        Ok(())
    }

    /// Drops the claim of a copy that was never made, so the task's next start claims a new one.
    pub fn forget_delivery_copy(&self, work_item: &str) -> Result<()> {
        self.conn
            .lock()
            .unwrap()
            .execute("DELETE FROM delivery_workspaces WHERE work_item_id = ?1 AND status = 'creating'", [work_item])?;
        Ok(())
    }

    /// The chat of the task `work_item`, where the notices about its copy of the code go: its first conversation.
    pub fn delivery_chat(&self, work_item: &str) -> Result<Option<String>> {
        let conn = self.conn.lock().unwrap();
        let chat = conn
            .query_row("SELECT primary_session_id FROM work_items WHERE id = ?1", [work_item], |r| {
                r.get::<_, Option<String>>(0)
            })
            .optional()?;
        Ok(chat.flatten())
    }

    /// The root task above the task `work_item`.
    pub fn root_task(&self, work_item: &str) -> Result<Option<RootTask>> {
        Ok(root_conn(&self.conn.lock().unwrap(), "?1", work_item)?)
    }

    /// The root task above the task a chat belongs to.
    pub fn root_task_of_session(&self, session: &str) -> Result<Option<RootTask>> {
        let start = "SELECT work_item_id FROM work_item_sessions WHERE session_id = ?1";
        Ok(root_conn(&self.conn.lock().unwrap(), start, session)?)
    }

    /// The root task above the task that runs `run`, or else above the task whose chat started it.
    pub fn root_task_of_run(&self, run: &str) -> Result<Option<RootTask>> {
        let start = "SELECT COALESCE((SELECT id FROM work_items WHERE workflow_run_id = ?1 ORDER BY rowid LIMIT 1), \
                     (SELECT s.work_item_id FROM workflow_runs r JOIN work_item_sessions s \
                      ON s.session_id = r.opener_session WHERE r.id = ?1))";
        Ok(root_conn(&self.conn.lock().unwrap(), start, run)?)
    }

    /// The commit the branch of its delivery was at when the part that runs `run` started (`Task::started_from`).
    /// None for a run that is no part, or a part that started without one.
    pub fn part_started_from(&self, run: &str) -> Result<Option<String>> {
        let conn = self.conn.lock().unwrap();
        let start = conn
            .query_row(
                "SELECT json_extract(execution, '$.started_from') FROM work_items \
                 WHERE workflow_run_id = ?1 AND orchestration_id IS NOT NULL ORDER BY rowid LIMIT 1",
                [run],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()?;
        Ok(start.flatten())
    }

    /// Whether a part of the delivery `root` runs, other than one above the chat `session` (`part_running_conn`).
    pub fn part_running(&self, root: &str, session: &str) -> Result<bool> {
        Ok(part_running_conn(&self.conn.lock().unwrap(), root, session)?)
    }

    /// What the last setup check recorded when it started.
    pub fn delivery_probe(&self) -> Result<Option<DeliveryProbe>> {
        let conn = self.conn.lock().unwrap();
        let json: Option<String> = conn
            .query_row("SELECT probe FROM project_delivery_settings WHERE project_id = ?1", [self.project_key()], |r| {
                r.get(0)
            })
            .optional()?
            .flatten();
        Ok(json.map(|json| serde_json::from_str(&json)).transpose()?)
    }

    /// Records a setup check in place of the last one. The settings must be saved.
    pub fn save_delivery_probe(&self, probe: &DeliveryProbe) -> Result<()> {
        let saved = self.conn.lock().unwrap().execute(
            "UPDATE project_delivery_settings SET probe = ?2 WHERE project_id = ?1",
            params![self.project_key(), serde_json::to_string(probe)?],
        )?;
        match saved {
            1 => Ok(()),
            _ => Err(crate::Refusal::DeliveryNotSet.into()),
        }
    }

    /// The state of this project's task `work_item` and the message that finished it, if the task is still there.
    pub fn work_item_result(&self, work_item: &str) -> Result<Option<(String, Option<String>)>> {
        Ok(self
            .conn
            .lock()
            .unwrap()
            .query_row(
                "SELECT state, result_message_id FROM work_items WHERE id = ?1 AND project_id = ?2",
                params![work_item, self.project_key()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    }

    /// Saves the settings and keeps the setup check's state: the check tells by the settings when it is outdated.
    pub fn save_delivery_settings(&self, settings: &DeliverySettings) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "INSERT INTO project_delivery_settings (project_id, settings, updated_at) VALUES (?1, ?2, ?3) \
             ON CONFLICT(project_id) DO UPDATE SET settings = excluded.settings, updated_at = excluded.updated_at",
            params![self.project_key(), serde_json::to_string(settings)?, now()],
        )?;
        Ok(())
    }
}

/// Unticks the workflow `id`, being deleted, in the delivery settings of `project`, when they tick it.
pub(super) fn untick_workflow_conn(conn: &Connection, project: &str, id: &str) -> Result<()> {
    let json: Option<String> = conn
        .query_row("SELECT settings FROM project_delivery_settings WHERE project_id = ?1", [project], |r| r.get(0))
        .optional()?;
    let Some(json) = json else { return Ok(()) };
    let mut settings: DeliverySettings = serde_json::from_str(&json)?;
    if !settings.workflows.iter().any(|ticked| ticked == id) {
        return Ok(());
    }
    settings.workflows.retain(|ticked| ticked != id);
    conn.execute(
        "UPDATE project_delivery_settings SET settings = ?2, updated_at = ?3 WHERE project_id = ?1",
        params![project, serde_json::to_string(&settings)?, now()],
    )?;
    Ok(())
}

/// A task with no parent: a delivery when it runs a workflow the project's settings tick, or one with a step that
/// takes its bot from a Delivery role. The tasks below it, and the workflow runs they start, share its copy of the
/// code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RootTask {
    pub id: String,
    pub project_id: String,
    /// The workflow it runs, when a workflow runs it.
    pub workflow_id: Option<String>,
    /// A step of the workflow it runs, as the task keeps it, takes its bot from a Delivery role.
    pub roles: bool,
}

/// Walks up `parent_id` from the task `start` selects with `arg` to the task that has no parent.
fn root_conn(conn: &Connection, start: &str, arg: &str) -> rusqlite::Result<Option<RootTask>> {
    let sql = format!(
        "WITH RECURSIVE up(id) AS (SELECT ({start}) \
         UNION SELECT w.parent_id FROM work_items w JOIN up ON w.id = up.id WHERE w.parent_id IS NOT NULL) \
         SELECT w.id, w.project_id, json_extract(w.execution, '$.assignment.workflow_id'), \
         EXISTS (SELECT 1 FROM json_each(w.execution, '$.assignment.definition.steps') s \
                 WHERE json_extract(s.value, '$.role') IS NOT NULL) \
         FROM up JOIN work_items w ON w.id = up.id WHERE w.parent_id IS NULL"
    );
    conn.query_row(&sql, [arg], |r| {
        Ok(RootTask { id: r.get(0)?, project_id: r.get(1)?, workflow_id: r.get(2)?, roles: r.get(3)? })
    })
    .optional()
}

/// Whether a part of the delivery `root` runs: a task of a plan (`orch::Task`), below the root, whose state is
/// running. The root task, its workflow run and the chats that coordinate the parts are not parts. Neither is a part
/// above the chat `session`, which plans pieces of its own and waits for them.
pub(super) fn part_running_conn(conn: &Connection, root: &str, session: &str) -> rusqlite::Result<bool> {
    conn.query_row(
        "WITH RECURSIVE down(id) AS (SELECT ?1 UNION SELECT w.id FROM work_items w JOIN down ON w.parent_id = down.id), \
         up(id) AS (SELECT work_item_id FROM work_item_sessions WHERE session_id = ?2 \
           UNION SELECT w.parent_id FROM work_items w JOIN up ON w.id = up.id WHERE w.parent_id IS NOT NULL) \
         SELECT EXISTS (SELECT 1 FROM down JOIN work_items w ON w.id = down.id \
           WHERE w.orchestration_id IS NOT NULL AND json_extract(w.execution, '$.state') = 'running' \
           AND w.id NOT IN (SELECT id FROM up))",
        params![root, session],
        |r| r.get(0),
    )
}

/// The tasks with a ready copy, for `busy_deliveries`.
const READY_COPIES: &str = "SELECT work_item_id FROM delivery_workspaces WHERE status = 'ready'";

/// `busy(root)`: the root tasks `seed` selects, in one column, that still need their code. Walks down `parent_id`
/// from each: a task below it, or the task itself, is unfinished, has a session in `?2` (a JSON array of session ids),
/// runs a workflow run that is still on, or has a chat that started a workflow run still on or coordinates an active
/// plan. A pending root is unfinished.
pub(super) fn busy_deliveries(seed: &str) -> String {
    format!(
        "WITH RECURSIVE seed(root) AS ({seed}), down(root, id) AS (\
      SELECT root, root FROM seed \
      UNION SELECT down.root, w.id FROM work_items w JOIN down ON w.parent_id = down.id), \
    busy(root) AS (\
      SELECT down.root FROM down JOIN work_items w ON w.id = down.id WHERE w.state != 'finished' \
      UNION SELECT down.root FROM down JOIN work_item_sessions s ON s.work_item_id = down.id \
        WHERE s.session_id IN (SELECT value FROM json_each(?2)) \
      UNION SELECT down.root FROM down JOIN work_items w ON w.id = down.id \
        JOIN workflow_runs r ON r.id = w.workflow_run_id WHERE r.status IN ('running', 'paused') \
      UNION SELECT down.root FROM down JOIN work_item_sessions s ON s.work_item_id = down.id \
        JOIN workflow_runs r ON r.opener_session = s.session_id WHERE r.status IN ('running', 'paused') \
      UNION SELECT down.root FROM down JOIN work_item_sessions s ON s.work_item_id = down.id \
        JOIN orchestrations o ON o.session_id = s.session_id WHERE o.status = 'active')"
    )
}

fn copy_conn(conn: &Connection, work_item: &str) -> rusqlite::Result<Option<DeliveryWorkspace>> {
    let sql = format!("SELECT {COPY_COLUMNS} FROM delivery_workspaces WHERE work_item_id = ?1");
    conn.query_row(&sql, [work_item], copy_from_row).optional()
}

const COPY_COLUMNS: &str = "work_item_id, project_id, repository, path, branch, base_branch, base_sha, status, \
                            leftovers, error, created_at, removed_at, attempts, retry_at";
/// How many columns `COPY_COLUMNS` names.
const COPY_COUNT: usize = 14;

fn copy_from_row(r: &rusqlite::Row) -> rusqlite::Result<DeliveryWorkspace> {
    let status: String = r.get(7)?;
    let status = WorkspaceStatus::parse(&status).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(7, rusqlite::types::Type::Text, format!("status {status}").into())
    })?;
    Ok(DeliveryWorkspace {
        work_item_id: r.get(0)?,
        project_id: r.get(1)?,
        repository: r.get(2)?,
        path: r.get(3)?,
        branch: r.get(4)?,
        base_branch: r.get(5)?,
        base_sha: r.get(6)?,
        status,
        leftovers: r.get(8)?,
        error: r.get(9)?,
        created_at: r.get(10)?,
        removed_at: r.get(11)?,
        attempts: r.get(12)?,
        retry_at: r.get(13)?,
    })
}
