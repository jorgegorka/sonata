//! Lessons: short notes for the bots of a project's later deliveries, which the user keeps (compounding.md §2.1).
use super::*;
use crate::workflow::gates::ProposedLesson;

/// Migration 25 only adds: the lessons table, and the lesson a held result carries until Sonata records the result. A
/// database rewound to an older version may have them already, so it adds only what is missing.
const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS lessons (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id),
  text TEXT NOT NULL,
  author TEXT NOT NULL,
  state TEXT NOT NULL CHECK (state IN ('proposed','kept','discarded','retired')),
  edited INTEGER NOT NULL DEFAULT 0,
  work_item_id TEXT REFERENCES work_items(id) ON DELETE SET NULL,
  run_id TEXT REFERENCES workflow_runs(id) ON DELETE SET NULL,
  step_id TEXT,
  round INTEGER,
  result_message TEXT REFERENCES messages(id) ON DELETE SET NULL,
  created_at TEXT NOT NULL,
  decided_at TEXT);
CREATE INDEX IF NOT EXISTS lessons_state ON lessons(project_id, state);
";

pub(super) fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(SCHEMA)?;
    add_column(conn, "work_item_pending_results", "lesson", "TEXT")
}

const COLUMNS: &str = "id, project_id, text, author, state, edited, work_item_id, run_id, step_id, round, \
                       result_message, created_at, decided_at";

/// The kept lessons that are sent: the newest `LESSONS_SENT`, by when the user kept them, newest first. Two kept in
/// the same millisecond go by the newer lesson first.
const SENT: &str = "SELECT id FROM lessons WHERE project_id = ?1 AND state = 'kept' \
                    ORDER BY decided_at DESC, id DESC LIMIT ?2";

impl Store {
    /// This project's lessons as the Lessons list shows them: those that wait for the user, newest first; the kept
    /// ones, newest kept first, so the sent ones come before those over the cap; then the retired and the discarded,
    /// newest decision first. Each says whether it is sent.
    pub fn lessons(&self) -> Result<Vec<Lesson>> {
        let conn = self.conn.lock().unwrap();
        let sql = format!(
            "SELECT {COLUMNS}, id IN ({SENT}) FROM lessons WHERE project_id = ?1 ORDER BY \
             CASE state WHEN 'proposed' THEN 0 WHEN 'kept' THEN 1 WHEN 'retired' THEN 2 ELSE 3 END, \
             COALESCE(decided_at, created_at) DESC, id DESC"
        );
        let mut rows = conn.prepare(&sql)?;
        let found = rows
            .query_map(params![self.project_key(), LESSONS_SENT as i64], from_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(found)
    }

    /// The lessons this project's delivery bots are told (`prompts::lessons_section`): the newest `LESSONS_SENT`
    /// kept, newest kept first.
    pub fn sent_lessons(&self) -> Result<Vec<Lesson>> {
        Ok(self.lessons()?.into_iter().filter(|lesson| lesson.sent).collect())
    }

    /// Adds a lesson the user wrote, `text` as the engine checked it: kept at once, so it is the newest kept.
    pub fn add_lesson(&self, text: &str) -> Result<String> {
        let (id, at) = (new_id(), now());
        self.conn.lock().unwrap().execute(
            &format!("INSERT INTO lessons ({COLUMNS}) VALUES (?1,?2,?3,?4,'kept',0,NULL,NULL,NULL,NULL,NULL,?5,?5)"),
            params![id, self.project_key(), text, USER, at],
        )?;
        Ok(id)
    }

    /// Puts this project's lesson `id` in `state`, recording when; a lesson already in it is left as it is, so a
    /// kept lesson keeps its place. False when the project has no such lesson.
    pub fn decide_lesson(&self, id: &str, state: LessonState) -> Result<bool> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE lessons SET state = ?3, decided_at = ?4 WHERE id = ?1 AND project_id = ?2 AND state != ?3",
            params![id, self.project_key(), state.as_str(), now()],
        )?;
        exists(&conn, id, self.project_key())
    }

    /// Gives this project's lesson `id` the user's `text`, as the engine checked it: from then on the text is the
    /// user's. The same text again changes nothing. False when the project has no such lesson.
    pub fn edit_lesson(&self, id: &str, text: &str) -> Result<bool> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE lessons SET text = ?3, author = ?4, edited = 1 WHERE id = ?1 AND project_id = ?2 AND text != ?3",
            params![id, self.project_key(), text, USER],
        )?;
        exists(&conn, id, self.project_key())
    }

    /// Deletes this project's lesson `id`. False when the project has no such lesson.
    pub fn delete_lesson(&self, id: &str) -> Result<bool> {
        let deleted = self
            .conn
            .lock()
            .unwrap()
            .execute("DELETE FROM lessons WHERE id = ?1 AND project_id = ?2", params![id, self.project_key()])?;
        Ok(deleted > 0)
    }
}

/// Records the lesson a step's result proposes, in the transaction that records the result `result_id` of the run
/// `run`, from its bot `sender`: proposed, by the bot's handle, with the task whose run it is (the run's own task, or
/// the task of the chat that started it), the run, the step, the loop's round and the result.
pub(super) fn propose_conn(
    tx: &Connection,
    run: &WorkflowRun,
    step_id: &str,
    sender: &str,
    lesson: &ProposedLesson,
    result_id: &str,
) -> rusqlite::Result<()> {
    tx.execute(
        &format!(
            "INSERT INTO lessons ({COLUMNS}) VALUES (?1, ?2, ?3, COALESCE((SELECT handle FROM bots WHERE id = ?4), ''), \
             'proposed', 0, COALESCE((SELECT id FROM work_items WHERE workflow_run_id = ?5 ORDER BY rowid LIMIT 1), \
             (SELECT s.work_item_id FROM workflow_runs r JOIN work_item_sessions s ON s.session_id = r.opener_session \
             WHERE r.id = ?5)), ?5, ?6, ?7, ?8, ?9, NULL)"
        ),
        params![new_id(), run.project_id, lesson.text, sender, run.id, step_id, lesson.round, result_id, now()],
    )?;
    Ok(())
}

fn exists(conn: &Connection, id: &str, project: &str) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM lessons WHERE id = ?1 AND project_id = ?2)";
    Ok(conn.query_row(sql, params![id, project], |r| r.get(0))?)
}

fn from_row(r: &Row<'_>) -> rusqlite::Result<Lesson> {
    let state: String = r.get(4)?;
    let state = LessonState::parse(&state).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(4, rusqlite::types::Type::Text, "not a lesson state".into())
    })?;
    Ok(Lesson {
        id: r.get(0)?,
        project_id: r.get(1)?,
        text: r.get(2)?,
        author: r.get(3)?,
        state,
        edited: r.get(5)?,
        work_item_id: r.get(6)?,
        run_id: r.get(7)?,
        step_id: r.get(8)?,
        round: r.get(9)?,
        result_message: r.get(10)?,
        created_at: r.get(11)?,
        decided_at: r.get(12)?,
        sent: r.get(13)?,
    })
}
