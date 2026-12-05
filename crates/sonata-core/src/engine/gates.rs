use bridge_proto::receipt::Verdict;

use super::approvals::Ledger;
use super::workflows::{forget_copies, step_name};
use super::*;
use crate::store::{Override, RunThen};
use crate::workflow;
use crate::workflow::gates::{self, Gate, Next};
use crate::workflow::prompts::{Round, Seen};

impl Engine {
    /// Asks a paused step again. A step whose verdict has no arrow gets one more visit, past its cap, with the
    /// user's note among the results it has not seen. A step that could not open on its bot's AI company is
    /// checked again with the bots as they are now: it opens, or the run stays paused and the refusal says
    /// why. Refused unless the run is paused on one of these.
    pub fn retry_step(&self, run_id: &str, note: Option<String>) -> Result<()> {
        let run = self.run_by_id(run_id)?;
        let step_id = match (run.status, &run.pause) {
            (RunStatus::Paused, Some(PauseReason::Verdict { step_id, .. })) => step_id.clone(),
            (RunStatus::Paused, Some(PauseReason::NotIndependent { step_id, .. })) => {
                let step_id = step_id.clone();
                return self.check_again(run, &step_id);
            }
            _ => return Err(Refusal::WorkflowRunNotPaused.into()),
        };
        let name = step_name(&run, &step_id);
        let visits = self.store.run_visits(run_id)?;
        let visit = visits.iter().rev().find(|v| v.step_id == step_id).map_or(0, |v| v.n);
        let note = note.as_deref().map(str::trim).filter(|note| !note.is_empty());
        let seen = note.map(|body| Seen { step: &name, handle: USER, visit, outcome: None, body });
        let moved = self.one_more_visit(run.clone(), &step_id, &step_id, seen)?;
        tracing::info!(workflow = %moved.run.name, step = %name, noted = note.is_some(), status = moved.run.status.as_str(), pause = ?moved.run.pause, "the user asked a workflow step for its result again");
        Ok(())
    }

    /// Opens `step_id` once its bot and those of the steps it must differ from use different known AI
    /// companies; until then the run stays as it is and the refusal names the pair.
    fn check_again(&self, run: WorkflowRun, step_id: &str) -> Result<()> {
        let then = self.target_then(&run, step_id, None)?;
        if let RunThen::Pause(PauseReason::NotIndependent { .. }) = then {
            if let Some(step) = workflow::step(&run.def, step_id) {
                gates::check_pairs(&run.def, &self.roster(&run.def)?, step).map_err(|(_, refusal)| refusal)?;
            }
        }
        let moved = self.resume(&run.id, None, then)?;
        tracing::info!(workflow = %moved.run.name, step = %step_name(&run, step_id), status = moved.run.status.as_str(), pause = ?moved.run.pause, "the user checked a workflow step's AI companies again");
        Ok(())
    }

    /// Moves a run that used its review rounds on past the reviewer, along the review step's passed arrow.
    /// The review's last result still meets check 5: a file the user approved that it changed is approved
    /// again first. The user's note says why: it reaches the next step, stays on record as the user's
    /// override, and shows in the review step's chat. Refused unless the run waits on its rounds, and without a note.
    pub fn continue_anyway(&self, run_id: &str, note: &str) -> Result<()> {
        let run = self.run_by_id(run_id)?;
        let Some(PauseReason::ReviewRounds { step_id, .. }) =
            run.pause.clone().filter(|_| run.status == RunStatus::Paused)
        else {
            return Err(Refusal::WorkflowRunNotPaused.into());
        };
        let note = note.trim();
        if note.is_empty() {
            return Err(Refusal::WorkflowNoteRequired.into());
        }
        let mut ledger = self.ledger(run_id)?;
        let internal =
            |what: &str| CoreError::Internal(format!("run {run_id} waits on the rounds of {step_id}: {what}"));
        let (review, Round { round, max }) =
            gates::loop_round(&run, &ledger.visits).ok_or_else(|| internal("no loop"))?;
        let to = gates::follow_verdict(review, Verdict::Passed).ok_or_else(|| internal("no passed arrow"))?;
        let name = review.name.trim().to_string();
        let question = format!("{name} still asked for changes in round {round} of {max}. Continue anyway?");
        ledger.overrides.push((question.clone(), note.to_string()));
        let visits = &ledger.visits;
        let last = visits.iter().rev().find(|v| v.step_id == step_id).ok_or_else(|| internal("no visit"))?;
        let files = self.deliverables_of(Some(last))?;
        let from = Gate::Fresh { to, files: &files };
        let then = match gates::next(&run, visits, &ledger.approvals, &self.roster(&run.def)?, from) {
            Next::Visit { step_id, n } => {
                let seen = Seen { step: &name, handle: USER, visit: last.n, outcome: None, body: note };
                RunThen::Visit(self.visit_open(&run, &ledger, &step_id, n, Some(seen), &[])?)
            }
            Next::Approve(ask) => self.approve_about(&run, ask, Some(last))?,
            Next::Pause(reason) => RunThen::Pause(reason),
            Next::Decide(_) => return Err(internal("a question without a result")),
            Next::Finish => self.finish_after(&run, &ledger, last, &name, &review.bot_id)?,
        };
        let notice = match &last.session_id {
            Some(id) => self.store.get_session(id)?.map(|session| {
                let params = json!({"step": name, "round": round.to_string(), "max": max.to_string(), "note": note});
                NewMessage::system(&session, "workflow_continued_anyway", params)
            }),
            None => None,
        };
        let record = Override { run_id, visit_id: &last.id, question: &question, note, notice: notice.as_ref() };
        let (moved, notice) = self.store.continue_anyway(&record, &then).inspect_err(|_| forget_copies(&then))?;
        if let Some(notice) = notice {
            self.emit_message(notice);
        }
        self.moved_by_user(&moved);
        tracing::info!(workflow = %moved.run.name, step = %name, round, max, status = moved.run.status.as_str(), pause = ?moved.run.pause, "the user let a workflow run go on past its review rounds");
        Ok(())
    }

    /// How a run finishes after the step's `last` visit, whose own result stands as the last one.
    pub(super) fn finish_after(
        &self,
        run: &WorkflowRun,
        ledger: &Ledger,
        last: &Visit,
        name: &str,
        bot_id: &str,
    ) -> Result<RunThen> {
        let result = match &last.result_message {
            Some(id) => self.store.get_message(id)?,
            None => None,
        };
        let result = result.ok_or_else(|| CoreError::Internal(format!("visit {} has no result", last.id)))?;
        let handle = self.handle_of(bot_id);
        let seen =
            Seen { step: name, handle: &handle, visit: last.n, outcome: last.outcome.as_deref(), body: &result.body };
        let files: Vec<String> = result.attachments.iter().map(|a| a.path.clone()).collect();
        self.finish_then(run, ledger, last, seen, &files, last.verdict)
    }
}
