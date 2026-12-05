//! The questions only the user can settle that a step's result asks in a workflow run.
use super::approvals::Ledger;
use super::workflows::{forget_copies, step_name};
use super::*;
use crate::store::{DecisionAnswer, RunThen};
use crate::workflow;
use crate::workflow::gates::{self, Next};

impl Engine {
    /// The question a paused run waits for the user to answer, as the user sees it.
    pub(super) fn decision_view(&self, run: &WorkflowRun, visits: &[Visit]) -> Result<Option<DecisionView>> {
        let Some(PauseReason::Decision { step_id, decision_id }) =
            run.pause.as_ref().filter(|_| run.status == RunStatus::Paused)
        else {
            return Ok(None);
        };
        let decisions = self.store.run_decisions(&run.id)?;
        let Some(d) = decisions.into_iter().find(|d| d.id == *decision_id && d.status == DecisionStatus::Open) else {
            return Ok(None);
        };
        let result = visits.iter().find(|v| v.id == d.visit_id).and_then(|v| v.result_message.clone());
        let Some(result_message_id) = result else { return Ok(None) };
        Ok(Some(DecisionView {
            decision_id: d.id,
            step: step_name(run, step_id),
            handle: workflow::step(&run.def, step_id).map_or_else(String::new, |s| self.handle_of(&s.bot_id)),
            question: d.question,
            options: d.options,
            result_message_id,
        }))
    }

    /// Answers the question `decision_id` the run waits for with one of its options or the user's own words.
    /// The result that asked goes on through the gates as if just handed in, the answer reaching every later
    /// step: a verdict without an arrow asks the step again, and the last review round allows one more.
    /// Refused unless the run waits for that question, and without an answer.
    pub fn answer_decision(&self, run_id: &str, decision_id: &str, answer: &str) -> Result<()> {
        let run = self.run_by_id(run_id)?;
        let mut ledger = self.ledger(run_id)?;
        let asked = waiting(&run, &ledger, decision_id).ok_or(Refusal::WorkflowNoDecision)?;
        let answer = answer.trim();
        if answer.is_empty() {
            return Err(Refusal::WorkflowAnswerRequired.into());
        }
        let visit = ledger.visits.iter().find(|v| v.id == asked.visit_id).cloned();
        let visit = visit.ok_or_else(|| CoreError::Internal(format!("decision {decision_id} has no visit")))?;
        for d in ledger.decisions.iter_mut().filter(|d| d.id == asked.id) {
            d.status = DecisionStatus::Answered;
            d.answer = Some(answer.to_string());
        }
        let (then, extra_for) = self.after_decision(&run, &ledger, &visit)?;
        let notice = match &visit.session_id {
            Some(id) => self.store.get_session(id)?.map(|session| {
                let params = json!({"question": asked.question, "answer": answer});
                NewMessage::system(&session, "workflow_decision_answered", params)
            }),
            None => None,
        };
        let record =
            DecisionAnswer { run_id, decision_id, answer, notice: notice.as_ref(), extra_for: extra_for.as_deref() };
        let (moved, notice) = self.store.answer_decision(&record, &then).inspect_err(|_| forget_copies(&then))?;
        if let Some(notice) = notice {
            self.emit_message(notice);
        }
        self.moved_by_user(&moved);
        tracing::info!(workflow = %moved.run.name, step = %step_name(&run, &visit.step_id), status = moved.run.status.as_str(), pause = ?moved.run.pause, "the user answered a workflow step's question");
        Ok(())
    }

    /// Where the run goes once the user answered the question the result of `visit` asked, and the step the
    /// answer gives one more visit.
    fn after_decision(&self, run: &WorkflowRun, ledger: &Ledger, visit: &Visit) -> Result<(RunThen, Option<String>)> {
        let mut files = self.deliverables_of(Some(visit))?;
        files.extend(self.on_disk(run, &ledger.approvals, &files)?);
        let roster = self.roster(&run.def)?;
        let mut run = run.clone();
        let (next, extra_for) = gates::answered(&mut run, &ledger.visits, &ledger.approvals, &roster, visit, &files);
        let then = match next {
            Next::Visit { step_id, n } => RunThen::Visit(self.visit_open(&run, ledger, &step_id, n, None, &[])?),
            Next::Approve(ask) => self.approve_about(&run, ask, Some(visit))?,
            Next::Pause(reason) => RunThen::Pause(reason),
            Next::Decide(_) => {
                return Err(CoreError::Internal(format!("run {} asked a second question at once", run.id)))
            }
            Next::Finish => {
                let bot = workflow::step(&run.def, &visit.step_id).map_or("", |s| s.bot_id.as_str());
                self.finish_after(&run, ledger, visit, &step_name(&run, &visit.step_id), bot)?
            }
        };
        Ok((then, extra_for))
    }
}

/// Question `id`, while the run waits for it.
fn waiting(run: &WorkflowRun, ledger: &Ledger, id: &str) -> Option<Decision> {
    let paused = run.status == RunStatus::Paused
        && matches!(&run.pause, Some(PauseReason::Decision { decision_id, .. }) if decision_id == id);
    let found = ledger.decisions.iter().find(|d| d.id == id && d.status == DecisionStatus::Open);
    found.filter(|_| paused).cloned()
}
