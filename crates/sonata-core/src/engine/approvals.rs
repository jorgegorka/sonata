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
    /// The review the run's task asked for: with none, a scaled loop's review may be skipped.
    pub review_depth: ReviewDepth,
    /// The proof of a defect that the result handed in now holds, which `visits` does not hold yet: its step and the
    /// proof Sonata recorded beside its receipt's stamp.
    pub handed_proof: Option<(String, crate::receipts::ProofStamp)>,
    /// The visit whose result is handed in now, as Sonata records it, which `visits` still hold as open.
    pub handed: Option<Visit>,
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
            review_depth: store.review_depth_of_run(run_id)?,
            handed_proof: None,
            handed: None,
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

    /// What the delivery's copy of the code holds now of the files the standing approvals took from it, for check 5
    /// to read after the files `handed_in`: a new snapshot of each one whose version check 5 would not read last
    /// without it, and a tombstone for each one that is gone, is no longer a regular file, is reached through a
    /// link or is too large to snapshot. No snapshot is needed of the version of the last file handed in from the
    /// same place, or, when none was, of a version a standing approval or `handed_in` has. So a file handed in that
    /// the copy no longer holds never outdates the approval of the version it holds now. Each place is read once.
    /// Nothing is read unless the run's delivery has a ready copy, whatever separate copies are set to now
    /// (`ready_copy`), and never a place that is not a plain path inside the copy.
    pub(super) fn on_disk(
        &self,
        run: &WorkflowRun,
        approvals: &[Approval],
        handed_in: &[Attachment],
    ) -> Result<Vec<Attachment>> {
        let approved: Vec<&Attachment> =
            gates::standing(run, approvals).into_iter().flat_map(|a| &a.artifacts).collect();
        let mut places: Vec<&str> = Vec::new();
        for place in approved.iter().filter_map(|a| a.repo_path.as_deref()) {
            if !places.contains(&place) {
                places.push(place);
            }
        }
        let code = if places.is_empty() { None } else { self.run_copy(&run.id)? };
        let Some(code) = code else { return Ok(Vec::new()) };
        let known = |f: &Attachment| match handed_in.iter().rev().find(|k| k.repo_path == f.repo_path) {
            Some(last) => last.sha256 == f.sha256,
            None => approved.iter().copied().chain(handed_in).any(|k| gates::same_file(k, f) && k.sha256 == f.sha256),
        };
        let (mut changed, mut removed) = (Vec::new(), Vec::new());
        for place in places {
            let Some(relative) = delivery::in_copy(place) else { continue };
            let name = place.rsplit('/').next().unwrap_or(place).to_string();
            let at = Attachment { sha256: None, name, path: String::new(), repo_path: Some(place.to_string()) };
            let Some((file, sha256)) = read_in_copy(&code, &relative) else {
                removed.push(at);
                continue;
            };
            let at = Attachment { sha256: Some(sha256), ..at };
            if !known(&at) {
                changed.push((file, at));
            }
        }
        Ok(self.snapshot_from_copy(changed)?.into_iter().chain(removed).collect())
    }

    /// Snapshots `changed`, files open in a copy of the code, into a new `result-evidence/<id>/<n>/<name>`, each
    /// keeping its place in the code.
    fn snapshot_from_copy(&self, changed: Vec<(std::fs::File, Attachment)>) -> Result<Vec<Attachment>> {
        let directory = self.inner.cfg.paths.data_dir.join("result-evidence").join(new_id());
        let (files, places): (Vec<_>, Vec<_>) = changed.into_iter().map(|(f, at)| ((f, at.name), at.repo_path)).unzip();
        let snapshots = attachments::snapshot_open(files, &directory)
            .and_then(|paths| attachments::snapshot_metadata(&paths))
            .map_err(Refusal::Attachment)?;
        Ok(snapshots
            .into_iter()
            .zip(places)
            .map(|(snapshot, repo_path)| Attachment { repo_path, ..snapshot })
            .collect())
    }

    /// A chat of the run to tell the user in: `session`, else the run's first.
    pub(super) fn chat_of(&self, run: &WorkflowRun, session: Option<&str>) -> Result<Session> {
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
    /// result's files again and goes on to where the run was going; otherwise the answer's arrow. Approved, check 5
    /// first reads what the copy of the code holds now of the approved files: one a bot changed or deleted while the
    /// user looked is asked again, and once that is approved the run goes where the approved arrow leads.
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
        let mut files = self.deliverables_of(source)?;
        let report =
            StepReport { outcome: Some(decided.status.as_str().into()), verdict: None, decision: None, lesson: None };
        let approved = decided.status == ApprovalStatus::Approved;
        let on_disk;
        let from = match decided.resume_to.as_deref() {
            Some(to) if approved => {
                files.extend(self.on_disk(run, &ledger.approvals, &files)?);
                Gate::Fresh { to, files: &files }
            }
            // The approval just decided stands, so check 5 meets what the copy holds now of the files it approved.
            None if approved => {
                on_disk = self.on_disk(run, &ledger.approvals, &[])?;
                Gate::Result { step, report: &report, files: &on_disk }
            }
            _ => Gate::Result { step, report: &report, files: &[] },
        };
        Ok(match gates::next(run, &ledger.visits, &ledger.approvals, &self.roster(&run.def)?, from) {
            Next::Visit { step_id, n } => self.open_step(run, ledger, &step_id, n, Some(seen), &[], None)?,
            Next::Approve(ask) => self.approve_about(run, ask, source)?,
            Next::Pause(reason) => RunThen::Pause(reason),
            Next::Decide(_) => return Err(CoreError::Internal(format!("approval {} asks no question", decided.id))),
            Next::Finish => self.finish_then(run, ledger, visit, seen, &[], None, None)?,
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
            replaced.is_some_and(|r| !r.artifacts.iter().any(|o| gates::same_file(o, f) && o.sha256 == f.sha256))
        };
        // An approval asked again leaves out the files removed from the code (`gates::stale`).
        let removed = replaced.map_or_else(Vec::new, |r| {
            let kept = |o: &&Attachment| a.artifacts.iter().any(|f| gates::same_file(o, f));
            r.artifacts.iter().filter(|o| !kept(o)).map(|o| o.name.clone()).collect()
        });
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
            removed,
            source_step: source.map(|v| step_name(run, &v.step_id)),
            result_message_id: source.and_then(|v| v.result_message.clone()),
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

/// The regular file at `relative` in the copy of the code at `code`, open, with its hash: None when it can't be read
/// without following a link (`delivery::open_in_copy`), or is larger than a snapshot may be.
fn read_in_copy(code: &Path, relative: &Path) -> Option<(std::fs::File, String)> {
    let file = delivery::open_in_copy(code, relative)?;
    if file.metadata().ok()?.len() > attachments::MAX_FILE_BYTES {
        return None;
    }
    let sha256 = attachments::hash_of(&file).ok()?;
    Some((file, sha256))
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
