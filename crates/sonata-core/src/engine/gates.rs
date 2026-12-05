use super::workflows::step_name;
use super::*;
use crate::workflow::prompts::Seen;

impl Engine {
    /// Asks a step whose verdict has no arrow for its result again: one more visit of the step, past its
    /// cap, with the user's note among the results it has not seen. Refused unless the run is paused on
    /// such a verdict.
    pub fn retry_step(&self, run_id: &str, note: Option<String>) -> Result<()> {
        let run = self.run_by_id(run_id)?;
        let step_id = match (run.status, &run.pause) {
            (RunStatus::Paused, Some(PauseReason::Verdict { step_id, .. })) => step_id.clone(),
            _ => return Err(Refusal::WorkflowRunNotPaused.into()),
        };
        let name = step_name(&run, &step_id);
        let visits = self.store.run_visits(run_id)?;
        let visit = visits.iter().rev().find(|v| v.step_id == step_id).map_or(0, |v| v.n);
        let note = note.as_deref().map(str::trim).filter(|note| !note.is_empty());
        let seen = note.map(|body| Seen { step: &name, handle: USER, visit, outcome: None, body });
        let moved = self.one_more_visit(run.clone(), &step_id, seen)?;
        tracing::info!(workflow = %moved.run.name, step = %name, noted = note.is_some(), status = moved.run.status.as_str(), pause = ?moved.run.pause, "the user asked a workflow step for its result again");
        Ok(())
    }
}
