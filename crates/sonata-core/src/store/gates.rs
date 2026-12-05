//! What the user decides at a run's gates.
use super::*;

/// The user's override of a review step that used its rounds: `note` says why the work can go on, and
/// `notice` tells the review step's chat.
pub struct Override<'a> {
    pub run_id: &'a str,
    pub visit_id: &'a str,
    pub question: &'a str,
    pub note: &'a str,
    pub notice: Option<&'a NewMessage>,
}

impl Store {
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
}
