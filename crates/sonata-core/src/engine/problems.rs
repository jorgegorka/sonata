//! Problem reports: a bot names what is broken in its environment with `sbot problem`, and the user reads it later.
use bridge_proto::{BridgeResponse, ErrorCode, PROBLEM_MAX};

use super::messaging::{internal, not_a_bot, refuse};
use super::*;
use crate::store::ProblemAt;

/// What `sbot problem` always answers. Nobody reads the report during the run, so the bot goes on or hands in blocked.
const PROBLEM_RECORDED: &str = "Recorded. Nobody will answer during this run; carry on if you can, or hand in blocked.";

impl Engine {
    /// Records what the calling bot reported broken (`Store::record_problem`) and tells the project's views. It sends no
    /// message, ends no turn and moves no run: the bot carries on with its turn.
    pub(super) async fn bridge_problem(&self, pane_id: &str, text: &str) -> BridgeResponse {
        let Some((from, _)) = self.caller(pane_id).await else { return not_a_bot() };
        let text = text.trim();
        if text.is_empty() {
            return refuse(
                ErrorCode::EmptyBody,
                "The problem is empty. Name what is broken: sbot problem \"<what is broken>\"",
            );
        }
        let n = text.chars().count();
        if n > PROBLEM_MAX {
            return refuse(
                ErrorCode::BadRequest,
                format!(
                    "The problem is {n} characters long. Name what is broken in at most {PROBLEM_MAX} characters, \
                     without secret values or file contents."
                ),
            );
        }
        let bot = match self.store.get_bot(&from.bot_id) {
            Ok(Some(bot)) => bot,
            Ok(None) => return not_a_bot(),
            Err(e) => return internal(e),
        };
        let open = match self.store.open_visit_of_session(&from.session_id) {
            Ok(open) => open,
            Err(e) => return internal(e),
        };
        let at = open.as_ref().map(|(run, visit)| ProblemAt {
            run_id: &run.id,
            step_id: &visit.step_id,
            visit_id: &visit.id,
        });
        let (report, again) = match self.store.record_problem(text, &bot, &from.session_id, at) {
            Ok(recorded) => recorded,
            Err(e) => return internal(e),
        };
        let who = self.who(&from.session_id);
        let step = open.as_ref().map(|(run, visit)| super::workflows::step_name(run, &visit.step_id));
        tracing::info!(bot = %who.bot, session = who.session, problem = %report.id, count = report.count, again, step = ?step, "a bot reported a problem");
        self.problems_changed();
        BridgeResponse::output(PROBLEM_RECORDED)
    }

    /// This project's open problem reports, the last reported first: all of them, or those of the task `work_item`
    /// and its subtasks.
    pub fn problems(&self, work_item: Option<&str>) -> Result<Vec<ProblemReport>> {
        self.store.problems(work_item)
    }

    /// Dismisses this project's problem report `id`: it leaves the open reports, and the same problem reported again
    /// opens a new one. A report already dismissed, or one the project doesn't have, stays as it is. Answers with the
    /// project's open reports.
    pub fn dismiss_problem(&self, id: &str) -> Result<Vec<ProblemReport>> {
        if self.store.dismiss_problem(id)? {
            tracing::info!(problem = %id, "the user dismissed a problem report");
            self.problems_changed();
        }
        self.problems(None)
    }

    fn problems_changed(&self) {
        self.emit(UiEvent::ProblemsChanged { project_id: self.store.project_key().to_string() });
    }
}
