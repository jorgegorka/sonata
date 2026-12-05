//! The user's approvals in a workflow run: asking, answering, and what later steps are told.
use super::workflows::{forget_copies, step_name};
use super::*;
use crate::envelope::quoted;
use crate::store::{Answered, ApprovalOpen, RunThen};
use crate::workflow;
use crate::workflow::gates::{self, Ask, Gate, Next, StepReport};
use crate::workflow::prompts::{approved_body, changes_requested_body, Approved, CodeBrief, Seen, Settled};

/// A run's record as its next move reads it: its visits, its approvals, the questions its steps asked the
/// user, the user's overrides, and where its bots work on the code when it is part of a delivery.
#[derive(Default)]
pub(super) struct Ledger {
    pub visits: Vec<Visit>,
    pub approvals: Vec<Approval>,
    pub decisions: Vec<Decision>,
    pub overrides: Vec<(String, String)>,
    pub workspace: Option<CodeBrief>,
}

/// The result an approval is about: its visit and the engine's snapshots of its deliverables.
pub(super) struct Source<'a> {
    pub visit: &'a Visit,
    pub files: &'a [Attachment],
}

impl Engine {
    pub(super) fn ledger(&self, run_id: &str) -> Result<Ledger> {
        let store = &self.store;
        Ok(Ledger {
            visits: store.run_visits(run_id)?,
            approvals: store.run_approvals(run_id)?,
            decisions: store.run_decisions(run_id)?,
            overrides: store.run_overrides(run_id)?,
            workspace: self.run_brief(run_id)?,
        })
    }

    /// Asks the user at an approval step about `source`'s result: its files, or the files of the stale
    /// approval asked again. The request goes to the source's chat, else the run's first.
    pub(super) fn approval_then(&self, run: &WorkflowRun, ask: Ask, source: Option<Source>) -> Result<RunThen> {
        let artifacts = match (&ask.stale, &source) {
            (Some(stale), _) => stale.artifacts.clone(),
            (None, Some(source)) => source.files.to_vec(),
            (None, None) => Vec::new(),
        };
        let source_visit = source.as_ref().map(|s| s.visit.id.clone());
        let chat = source.and_then(|s| s.visit.session_id.clone());
        let session = self.chat_of(run, chat.as_deref())?;
        let step = step_name(run, &ask.step_id);
        let message = NewMessage {
            attachments: artifacts.clone(),
            ..NewMessage::system(&session, "workflow_approval_requested", json!({ "step": step }))
        };
        let outdated_by =
            ask.stale.as_ref().map(|s| json!({"name": s.by.name, "sha256": s.by.sha256, "visit_id": source_visit}));
        Ok(RunThen::AwaitApproval(ApprovalOpen {
            approval: Approval {
                id: new_id(),
                visit_id: new_id(),
                step_id: ask.step_id,
                source_visit_id: source_visit,
                artifacts,
                replaces: ask.stale.map(|s| s.approval_id),
                resume_to: ask.resume_to,
                status: ApprovalStatus::Waiting,
                comment: None,
            },
            n: ask.n,
            outdated_by,
            message_id: new_id(),
            message,
        }))
    }

    /// Asks the user about the stored result of `source`.
    pub(super) fn approve_about(&self, run: &WorkflowRun, ask: Ask, source: Option<&Visit>) -> Result<RunThen> {
        let files = self.deliverables_of(source)?;
        self.approval_then(run, ask, source.map(|visit| Source { visit, files: &files }))
    }

    /// The deliverables of the result `visit` handed in, as stored.
    pub(super) fn deliverables_of(&self, visit: Option<&Visit>) -> Result<Vec<Attachment>> {
        let result = match visit.and_then(|v| v.result_message.as_deref()) {
            Some(id) => self.store.get_message(id)?,
            None => None,
        };
        Ok(result.map_or_else(Vec::new, |m| gates::deliverables(&m.attachments, &m.receipts)))
    }

    /// A chat of the run to tell the user in: `session`, else the run's first.
    fn chat_of(&self, run: &WorkflowRun, session: Option<&str>) -> Result<Session> {
        let id = session.or(run.root_session.as_deref());
        let found = match id {
            Some(id) => self.store.get_session(id)?,
            None => None,
        };
        found.ok_or_else(|| CoreError::Internal(format!("run {} has no chat to tell the user in", run.id)))
    }

    /// Answers the approval `approval_id` the run waits for. Approved, the run goes on along the approved
    /// arrow, or a re-approval to where the run was going; with changes requested, along the
    /// changes_requested arrow, the comment reaching the next step. Refused unless the run waits for that
    /// approval, and a request for changes without a comment.
    pub fn answer_approval(
        &self,
        run_id: &str,
        approval_id: &str,
        answer: ApprovalAnswer,
        comment: Option<String>,
    ) -> Result<()> {
        let run = self.run_by_id(run_id)?;
        let ledger = self.ledger(run_id)?;
        let approval = waiting(&run, &ledger, approval_id).ok_or(Refusal::WorkflowNoApproval)?;
        let comment = comment.as_deref().map(str::trim).filter(|c| !c.is_empty());
        if answer == ApprovalAnswer::ChangesRequested && comment.is_none() {
            return Err(Refusal::WorkflowCommentRequired.into());
        }
        let visit = ledger.visits.iter().find(|v| v.id == approval.visit_id).cloned();
        let visit = visit.ok_or_else(|| CoreError::Internal(format!("approval {approval_id} has no visit")))?;
        let name = step_name(&run, &approval.step_id);
        let decided = Approval { status: answer.status(), comment: comment.map(Into::into), ..approval };
        let body = match answer {
            ApprovalAnswer::Approved => approved_body(&approved(&run, &ledger.visits, &decided)),
            ApprovalAnswer::ChangesRequested => changes_requested_body(comment.unwrap_or_default()),
        };
        let result_id = new_id();
        let (run, ledger) = answered(run, ledger, &decided, &result_id);
        let seen = Seen { step: &name, handle: USER, visit: visit.n, outcome: Some(answer.word()), body: &body };
        let then = self.after_answer(&run, &ledger, &decided, &visit, seen)?;
        let result = self.answer_message(&run, &visit, &decided, body)?;
        let record = Answered { run_id, approval_id, answer, comment, result_id: &result_id, result: &result };
        let moved = self.store.answer_approval(&record, &then).inspect_err(|_| forget_copies(&then))?;
        if let Some(result) = moved.result.clone() {
            self.emit_message(result);
        }
        self.moved_by_user(&moved);
        tracing::info!(workflow = %moved.run.name, step = %name, answer = answer.word(), status = moved.run.status.as_str(), pause = ?moved.run.pause, "the user answered a workflow approval");
        Ok(())
    }

    /// The user's answer in the chat that showed the request: the engine's `body` is what later steps read.
    fn answer_message(&self, run: &WorkflowRun, visit: &Visit, decided: &Approval, body: String) -> Result<NewMessage> {
        let request = self.store.get_message(&visit.request_message)?.and_then(|m| m.sender_session);
        let chat = self.chat_of(run, request.as_deref())?;
        let code = format!("workflow_{}", decided.status.as_str());
        let params =
            json!({"step": step_name(run, &decided.step_id), "note": decided.comment.clone().unwrap_or_default()});
        Ok(NewMessage { body, ..NewMessage::system(&chat, &code, params) })
    }

    /// Where the run goes once the user `decided` at the approval `visit`: an approved re-approval checks the
    /// result's files again and goes on to where the run was going; otherwise the answer's arrow.
    fn after_answer(
        &self,
        run: &WorkflowRun,
        ledger: &Ledger,
        decided: &Approval,
        visit: &Visit,
        seen: Seen,
    ) -> Result<RunThen> {
        let step = workflow::step(&run.def, &decided.step_id)
            .ok_or_else(|| CoreError::Internal(format!("run {} has no step {}", run.id, decided.step_id)))?;
        let source = decided.source_visit_id.as_ref().and_then(|id| ledger.visits.iter().find(|v| v.id == *id));
        let files = self.deliverables_of(source)?;
        let report = StepReport { outcome: Some(decided.status.as_str().into()), verdict: None, decision: None };
        let from = match decided.resume_to.as_deref() {
            Some(to) if decided.status == ApprovalStatus::Approved => Gate::Fresh { to, files: &files },
            _ => Gate::Result { step, report: &report, files: &[] },
        };
        Ok(match gates::next(run, &ledger.visits, &ledger.approvals, &self.roster(&run.def)?, from) {
            Next::Visit { step_id, n } => RunThen::Visit(self.visit_open(run, ledger, &step_id, n, Some(seen), &[])?),
            Next::Approve(ask) => self.approve_about(run, ask, source)?,
            Next::Pause(reason) => RunThen::Pause(reason),
            Next::Decide(_) => return Err(CoreError::Internal(format!("approval {} asks no question", decided.id))),
            Next::Finish => self.finish_then(run, ledger, visit, seen, &[], None)?,
        })
    }

    /// The approval a paused run waits for, as the user sees it.
    pub(super) fn approval_view(&self, run: &WorkflowRun, visits: &[Visit]) -> Result<Option<ApprovalView>> {
        if run.status != RunStatus::Paused || !matches!(run.pause, Some(PauseReason::Approval { .. })) {
            return Ok(None);
        }
        let approvals = self.store.run_approvals(&run.id)?;
        let Some(a) = approvals.iter().find(|a| a.status == ApprovalStatus::Waiting) else { return Ok(None) };
        let Some(visit) = visits.iter().find(|v| v.id == a.visit_id) else { return Ok(None) };
        let replaced = approvals.iter().find(|r| a.replaces.as_ref() == Some(&r.id));
        let changed = |f: &Attachment| {
            replaced.is_some_and(|r| !r.artifacts.iter().any(|o| o.name == f.name && o.sha256 == f.sha256))
        };
        let source = a.source_visit_id.as_ref().and_then(|id| visits.iter().find(|v| v.id == *id));
        Ok(Some(ApprovalView {
            approval_id: a.id.clone(),
            step: step_name(run, &a.step_id),
            instructions: workflow::step(&run.def, &a.step_id).map_or_else(String::new, |s| s.instructions.clone()),
            request_message_id: visit.request_message.clone(),
            artifacts: a
                .artifacts
                .iter()
                .map(|f| ApprovedFile { name: f.name.clone(), sha256: f.sha256.clone().unwrap_or_default() })
                .collect(),
            changed: a.artifacts.iter().filter(|f| changed(f)).map(|f| f.name.clone()).collect(),
            source_step: source.map(|v| step_name(run, &v.step_id)),
        }))
    }
}

/// What the user settled in the run, for every later step: each standing approval, then each question the
/// steps asked with its answer, then each override.
pub(super) fn settled(run: &WorkflowRun, ledger: &Ledger) -> Settled {
    let standing = gates::standing(run, &ledger.approvals);
    let asked = ledger.decisions.iter().filter(|d| d.status == DecisionStatus::Answered);
    Settled {
        approved: standing.into_iter().map(|a| approved(run, &ledger.visits, a)).collect(),
        answered: asked
            .map(|d| (asked_by(run, &ledger.visits, d), d.answer.clone().unwrap_or_default()))
            .chain(ledger.overrides.iter().cloned())
            .collect(),
    }
}

/// A question as later steps read it: the step whose result asked it, and the bot's question, quoted.
fn asked_by(run: &WorkflowRun, visits: &[Visit], d: &Decision) -> String {
    let step = visits.iter().find(|v| v.id == d.visit_id).map(|v| step_name(run, &v.step_id));
    format!("{} asked: {}", step.unwrap_or_default(), quoted(&d.question))
}

/// An approval as later steps read it: the files with their hashes, else the result it approved.
fn approved(run: &WorkflowRun, visits: &[Visit], a: &Approval) -> Approved {
    let source = a.source_visit_id.as_ref().and_then(|id| visits.iter().find(|v| v.id == *id));
    Approved {
        step: step_name(run, &a.step_id),
        files: a.artifacts.iter().filter_map(|f| Some((f.name.clone(), f.sha256.clone()?))).collect(),
        source: source.map(|v| step_name(run, &v.step_id)),
        note: a.comment.clone(),
    }
}

/// Approval `id`, while the run waits for it.
fn waiting(run: &WorkflowRun, ledger: &Ledger, id: &str) -> Option<Approval> {
    let paused = run.status == RunStatus::Paused && matches!(run.pause, Some(PauseReason::Approval { .. }));
    let found = ledger.approvals.iter().find(|a| a.id == id && a.status == ApprovalStatus::Waiting);
    found.filter(|_| paused).cloned()
}

/// The run and its record as they are once the user `decided`: the approval visit closed with the answer,
/// and a new pass without the extra visits the user allowed.
fn answered(mut run: WorkflowRun, mut ledger: Ledger, decided: &Approval, result_id: &str) -> (WorkflowRun, Ledger) {
    run.status = RunStatus::Running;
    run.pause = None;
    run.extra_visits.clear();
    for a in ledger.approvals.iter_mut().filter(|a| a.id == decided.id) {
        *a = decided.clone();
    }
    for v in ledger.visits.iter_mut().filter(|v| v.id == decided.visit_id) {
        v.ended_at = Some(crate::ids::now());
        v.outcome = Some(decided.status.as_str().into());
        v.result_message = Some(result_id.into());
    }
    (run, ledger)
}
