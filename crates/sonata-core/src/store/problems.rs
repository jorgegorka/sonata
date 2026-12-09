//! Problem reports: what bots reported broken in their environment with `sbot problem`, for the user to read.
use std::collections::HashMap;

use super::*;

/// Migration 29 only adds the problem reports. A database rewound to an older version may have them already, so it
/// adds only what is missing. `scope` groups a bot's reports: `run:<id>` in a run, else `chat:<id>`; `key` is the
/// text trimmed and in lower case. An open report is one the user has not dismissed: the same bot, scope and key
/// count again on it.
pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS problem_reports (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id),
  text TEXT NOT NULL,
  key TEXT NOT NULL,
  scope TEXT NOT NULL,
  bot_id TEXT REFERENCES bots(id) ON DELETE SET NULL,
  handle TEXT NOT NULL,
  session_id TEXT REFERENCES sessions(id) ON DELETE SET NULL,
  work_item_id TEXT REFERENCES work_items(id) ON DELETE SET NULL,
  run_id TEXT REFERENCES workflow_runs(id) ON DELETE SET NULL,
  step_id TEXT,
  visit_id TEXT REFERENCES workflow_visits(id) ON DELETE SET NULL,
  count INTEGER NOT NULL DEFAULT 1,
  first_at TEXT NOT NULL,
  last_at TEXT NOT NULL,
  dismissed_at TEXT);
CREATE UNIQUE INDEX IF NOT EXISTS problem_reports_open
  ON problem_reports(project_id, bot_id, scope, key) WHERE dismissed_at IS NULL;
CREATE INDEX IF NOT EXISTS problem_reports_task ON problem_reports(work_item_id);
";

const COLUMNS: &str =
    "id, project_id, text, bot_id, handle, session_id, work_item_id, run_id, step_id, visit_id, count, first_at, last_at";

/// The run, step and visit a bot was in when it reported a problem.
#[derive(Debug, Clone, Copy)]
pub struct ProblemAt<'a> {
    pub run_id: &'a str,
    pub step_id: &'a str,
    pub visit_id: &'a str,
}

impl Store {
    /// Records the problem `text`, trimmed and checked by the engine, that `bot` reported from its chat `session_id`,
    /// in the run step `at` if any: a new open report, or one more on the open report of the same bot with the same
    /// text, trimmed and in any case, in the same run, or in the same chat outside a run. The report keeps where it was
    /// first made: the chat, the task of the chat or of the run, the run, the step and the visit. Ok: the report, and
    /// whether it was counted again.
    pub fn record_problem(
        &self,
        text: &str,
        bot: &Bot,
        session_id: &str,
        at: Option<ProblemAt>,
    ) -> Result<(ProblemReport, bool)> {
        let key = text.trim().to_lowercase();
        let scope = match at {
            Some(at) => format!("run:{}", at.run_id),
            None => format!("chat:{session_id}"),
        };
        let (run, step, visit) = match at {
            Some(at) => (Some(at.run_id), Some(at.step_id), Some(at.visit_id)),
            None => (None, None, None),
        };
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let open = "SELECT id FROM problem_reports WHERE project_id = ?1 AND bot_id = ?2 AND scope = ?3 AND key = ?4 \
                    AND dismissed_at IS NULL";
        let found: Option<String> =
            tx.query_row(open, params![self.project_key(), bot.id, scope, key], |r| r.get(0)).optional()?;
        let (id, again) = match found {
            Some(id) => {
                tx.execute(
                    "UPDATE problem_reports SET count = count + 1, last_at = ?2 WHERE id = ?1",
                    params![id, now()],
                )?;
                (id, true)
            }
            None => {
                let id = new_id();
                tx.execute(
                    "INSERT INTO problem_reports (id, project_id, text, key, scope, bot_id, handle, session_id, \
                     work_item_id, run_id, step_id, visit_id, count, first_at, last_at) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, COALESCE((SELECT work_item_id FROM work_item_sessions \
                     WHERE session_id = ?8), (SELECT id FROM work_items WHERE workflow_run_id = ?9 ORDER BY rowid \
                     LIMIT 1), (SELECT s.work_item_id FROM workflow_runs r JOIN work_item_sessions s \
                     ON s.session_id = r.opener_session WHERE r.id = ?9)), ?9, ?10, ?11, 1, ?12, ?12)",
                    params![
                        id,
                        self.project_key(),
                        text.trim(),
                        key,
                        scope,
                        bot.id,
                        bot.handle,
                        session_id,
                        run,
                        step,
                        visit,
                        now()
                    ],
                )?;
                (id, false)
            }
        };
        let mut report =
            tx.query_row(&format!("SELECT {COLUMNS} FROM problem_reports WHERE id = ?1"), [&id], from_row)?;
        tasks_above(&tx, std::slice::from_mut(&mut report))?;
        tx.commit()?;
        Ok((report, again))
    }

    /// This project's open problem reports, the last reported first: all of them, or those of the task `work_item`
    /// and its subtasks.
    pub fn problems(&self, work_item: Option<&str>) -> Result<Vec<ProblemReport>> {
        let conn = self.conn.lock().unwrap();
        let sql = format!(
            "WITH RECURSIVE tree(id) AS (SELECT ?2 UNION SELECT w.id FROM work_items w JOIN tree ON w.parent_id = tree.id) \
             SELECT {COLUMNS} FROM problem_reports WHERE project_id = ?1 AND dismissed_at IS NULL \
             AND (?2 IS NULL OR work_item_id IN (SELECT id FROM tree)) ORDER BY last_at DESC, id DESC"
        );
        let mut rows = conn.prepare(&sql)?;
        let mut found: Vec<ProblemReport> =
            rows.query_map(params![self.project_key(), work_item], from_row)?.collect::<rusqlite::Result<_>>()?;
        tasks_above(&conn, &mut found)?;
        Ok(found)
    }

    /// Dismisses this project's open problem report `id`. False when the project has no such open report.
    pub fn dismiss_problem(&self, id: &str) -> Result<bool> {
        let dismissed = self.conn.lock().unwrap().execute(
            "UPDATE problem_reports SET dismissed_at = ?3 WHERE id = ?1 AND project_id = ?2 AND dismissed_at IS NULL",
            params![id, self.project_key(), now()],
        )?;
        Ok(dismissed > 0)
    }
}

/// Gives each of `reports` its task and the tasks above it (`ProblemReport::work_items`): one walk up `parent_id` from
/// all their tasks at once.
fn tasks_above(conn: &Connection, reports: &mut [ProblemReport]) -> Result<()> {
    let starts: Vec<&str> = reports.iter().filter_map(|r| r.work_item_id.as_deref()).collect();
    if starts.is_empty() {
        return Ok(());
    }
    let mut rows = conn.prepare(
        "WITH RECURSIVE up(start, id, depth) AS (SELECT id, id, 0 FROM work_items WHERE id IN \
         (SELECT value FROM json_each(?1)) \
         UNION SELECT up.start, w.parent_id, up.depth + 1 FROM up JOIN work_items w ON w.id = up.id \
         WHERE w.parent_id IS NOT NULL) \
         SELECT start, id FROM up ORDER BY start, depth",
    )?;
    let mut above: HashMap<String, Vec<String>> = HashMap::new();
    for row in rows.query_map([serde_json::to_string(&starts)?], |r| Ok((r.get::<_, String>(0)?, r.get(1)?)))? {
        let (start, id) = row?;
        above.entry(start).or_default().push(id);
    }
    for report in reports {
        report.work_items = report.work_item_id.as_ref().and_then(|task| above.get(task)).cloned().unwrap_or_default();
    }
    Ok(())
}

fn from_row(r: &Row<'_>) -> rusqlite::Result<ProblemReport> {
    Ok(ProblemReport {
        id: r.get(0)?,
        project_id: r.get(1)?,
        text: r.get(2)?,
        bot_id: r.get(3)?,
        handle: r.get(4)?,
        session_id: r.get(5)?,
        work_item_id: r.get(6)?,
        run_id: r.get(7)?,
        step_id: r.get(8)?,
        visit_id: r.get(9)?,
        work_items: Vec::new(),
        count: r.get(10)?,
        first_at: r.get(11)?,
        last_at: r.get(12)?,
    })
}
