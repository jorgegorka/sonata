//! What the user decides at a run's gates.
use super::*;

const APPROVAL_COLUMNS: &str =
    "id, visit_id, step_id, source_visit_id, artifacts, replaces, resume_to, status, comment";

fn approval_from_row(r: &Row) -> rusqlite::Result<Approval> {
    let status: String = r.get(7)?;
    Ok(Approval {
        id: r.get(0)?,
        visit_id: r.get(1)?,
        step_id: r.get(2)?,
        source_visit_id: r.get(3)?,
        artifacts: from_json("artifacts", &r.get::<_, String>(4)?)?,
        replaces: r.get(5)?,
        resume_to: r.get(6)?,
        status: ApprovalStatus::parse(&status).ok_or_else(|| bad_value("status", &status))?,
        comment: r.get(8)?,
    })
}

/// The user's override of a review step that used its rounds: `note` says why the work can go on, and
/// `notice` tells the review step's chat.
pub struct Override<'a> {
    pub run_id: &'a str,
    pub visit_id: &'a str,
    pub question: &'a str,
    pub note: &'a str,
    pub notice: Option<&'a NewMessage>,
}

/// An approval visit to open: the `approval`, waiting, and its request in the source session. A re-approval
/// marks the approval it replaces outdated, `outdated_by` the file that changed.
#[derive(Debug, Clone, PartialEq)]
pub struct ApprovalOpen {
    pub approval: Approval,
    pub n: u32,
    pub outdated_by: Option<serde_json::Value>,
    pub message_id: String,
    pub message: NewMessage,
}

/// The user's answer to the approval a run waits for; `result` closes its visit.
pub struct Answered<'a> {
    pub run_id: &'a str,
    pub approval_id: &'a str,
    pub answer: ApprovalAnswer,
    pub comment: Option<&'a str>,
    pub result_id: &'a str,
    pub result: &'a NewMessage,
}

/// Opens the approval visit, without a session, and pauses the run on it. Returns the request as stored.
pub(super) fn await_approval_conn(conn: &Connection, run_id: &str, open: &ApprovalOpen, at: &str) -> Result<Message> {
    let a = &open.approval;
    if let (Some(replaced), Some(by)) = (&a.replaces, &open.outdated_by) {
        conn.execute(
            "UPDATE workflow_approvals SET status = 'outdated', outdated_at = ?2, outdated_by = ?3 WHERE id = ?1",
            params![replaced, at, by.to_string()],
        )?;
    }
    let request = insert_message_conn(conn, &open.message_id, &open.message)?;
    conn.execute(
        &format!(
            "INSERT INTO workflow_visits ({VISIT_COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, NULL, ?6, NULL, NULL, 0, ?7, NULL, NULL)"
        ),
        params![a.visit_id, run_id, next_ord_conn(conn, run_id)?, a.step_id, open.n, open.message_id, at],
    )?;
    conn.execute(
        "INSERT INTO workflow_approvals \
         (id, run_id, visit_id, step_id, source_visit_id, artifacts, replaces, resume_to, status, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            a.id,
            run_id,
            a.visit_id,
            a.step_id,
            a.source_visit_id,
            serde_json::to_string(&a.artifacts)?,
            a.replaces,
            a.resume_to,
            ApprovalStatus::Waiting.as_str(),
            at
        ],
    )?;
    let reason = PauseReason::Approval { step_id: a.step_id.clone() };
    conn.execute(
        "UPDATE workflow_runs SET status = ?2, pause = ?3 WHERE id = ?1",
        params![run_id, RunStatus::Paused.as_str(), serde_json::to_string(&reason)?],
    )?;
    Ok(request)
}

/// The open visit of approval `approval_id` while run `run_id` waits for it.
fn waiting_visit_conn(conn: &Connection, run_id: &str, approval_id: &str) -> rusqlite::Result<Option<String>> {
    conn.query_row(
        "SELECT a.visit_id FROM workflow_approvals a JOIN workflow_runs r ON r.id = a.run_id \
         JOIN workflow_visits v ON v.id = a.visit_id WHERE a.id = ?1 AND a.run_id = ?2 AND a.status = 'waiting' \
         AND v.ended_at IS NULL AND r.status = ?3 AND json_extract(r.pause, '$.kind') = 'approval'",
        params![approval_id, run_id, RunStatus::Paused.as_str()],
        |r| r.get(0),
    )
    .optional()
}

impl Store {
    /// Records the user's answer to the approval a run waits for and moves the run on with `then`, in one
    /// transaction: the visit closes with the answer, the approval records who decided and when, and the
    /// extra visits the user allowed end with the pass. Refused unless the run waits for that approval.
    pub fn answer_approval(&self, a: &Answered, then: &RunThen) -> Result<RunMoved> {
        self.check_owner("workflow_runs", a.run_id)?;
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let visit_id = waiting_visit_conn(&tx, a.run_id, a.approval_id)?.ok_or(crate::Refusal::WorkflowNoApproval)?;
        let at = now();
        let result = insert_message_conn(&tx, a.result_id, a.result)?;
        tx.execute(
            "UPDATE workflow_visits SET result_message = ?2, outcome = ?3, ended_at = ?4 WHERE id = ?1",
            params![visit_id, a.result_id, a.answer.word(), at],
        )?;
        tx.execute(
            "UPDATE workflow_approvals SET status = ?2, decided_by = ?3, decided_at = ?4, comment = ?5 WHERE id = ?1",
            params![a.approval_id, a.answer.word(), USER, at, a.comment],
        )?;
        tx.execute(
            "UPDATE workflow_runs SET status = ?2, pause = NULL, extra_visits = '{}' WHERE id = ?1",
            params![a.run_id, RunStatus::Running.as_str()],
        )?;
        let (opened, left) = run_then_conn(&tx, a.run_id, then, &at)?;
        let run = get_run_conn(&tx, a.run_id)?.expect("run just moved");
        tx.commit()?;
        Ok(RunMoved { run, result: Some(result), opened, left })
    }

    /// Resumes a run that used its review rounds with `then`, recording the user's override, answered, and
    /// its notice in the same transaction. Returns the notice as stored.
    pub fn continue_anyway(&self, o: &Override, then: &RunThen) -> Result<(RunMoved, Option<Message>)> {
        self.check_owner("workflow_runs", o.run_id)?;
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let at = now();
        tx.execute(
            "INSERT INTO workflow_decisions \
             (id, run_id, visit_id, kind, question, status, answer, answered_by, answered_at, created_at) \
             VALUES (?1, ?2, ?3, 'override', ?4, 'answered', ?5, ?6, ?7, ?7)",
            params![new_id(), o.run_id, o.visit_id, o.question, o.note, USER, at],
        )?;
        let notice = o.notice.map(|notice| insert_message_conn(&tx, &new_id(), notice)).transpose()?;
        let moved = resume_conn(&tx, o.run_id, None, then)?;
        tx.commit()?;
        Ok((moved, notice))
    }

    /// The user's overrides in a run, oldest first: each question with the user's note.
    pub fn run_overrides(&self, run_id: &str) -> Result<Vec<(String, String)>> {
        self.check_owner("workflow_runs", run_id)?;
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT question, COALESCE(answer, '') FROM workflow_decisions \
             WHERE run_id = ?1 AND kind = 'override' AND status = 'answered' ORDER BY created_at, rowid",
        )?;
        let overrides =
            stmt.query_map(params![run_id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(overrides)
    }

    /// The approvals a run asked for, oldest first.
    pub fn run_approvals(&self, run_id: &str) -> Result<Vec<Approval>> {
        self.check_owner("workflow_runs", run_id)?;
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(&format!(
            "SELECT {APPROVAL_COLUMNS} FROM workflow_approvals WHERE run_id = ?1 ORDER BY created_at, rowid"
        ))?;
        let approvals = stmt.query_map(params![run_id], approval_from_row)?.collect::<rusqlite::Result<_>>()?;
        Ok(approvals)
    }
}
