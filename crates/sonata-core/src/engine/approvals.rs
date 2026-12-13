//! The user's approvals in a workflow run: asking, answering, and what later steps are told.
use bridge_proto::receipt::Verdict;

use super::workflows::{forget_copies, step_name};
use super::*;
use crate::envelope::quoted;
use crate::store::{Answered, ApprovalOpen, RunThen, SentBack};
use crate::workflow;
use crate::workflow::gates::{self, Ask, Gate, Next, StepReport};
use crate::workflow::prompts::{
    approved_body, changes_requested_body, sent_back_body, Approved, CodeBrief, Seen, Settled,
};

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
    pub handed_quality: Option<bridge_proto::receipt::Quality>,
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
            handed_quality: None,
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

    /// Sends a run that a step's blocked or failed verdict paused back through the approval that stands before the step
    /// (`gates::send_back`): the approval is asked again and answered with changes requested, `note` its comment, in one
    /// move. As at a re-approval answered so, the approval that stood goes outdated, so the new result goes through its
    /// review and waits for the user's approval again, and the run goes along the approval's changes_requested arrow in a
    /// new pass, the note and the step that stopped reaching the next step. Refused unless the run is paused on such a
    /// verdict after an approval that stands, and without a note.
    pub fn send_back(&self, run_id: &str, note: &str) -> Result<()> {
        let run = self.run_by_id(run_id)?;
        let paused = run.pause.clone().filter(|_| run.status == RunStatus::Paused);
        let Some(PauseReason::Verdict { step_id, verdict: verdict @ (Verdict::Blocked | Verdict::Failed) }) = paused
        else {
            return Err(Refusal::WorkflowRunNotPaused.into());
        };
        let mut ledger = self.ledger(run_id)?;
        let (stood, to) = gates::send_back(&run, &ledger.visits, &ledger.approvals)
            .map(|(a, to)| (a.clone(), to.to_string()))
            .ok_or(Refusal::WorkflowNothingToSendBack)?;
        let note = note.trim();
        if note.is_empty() {
            return Err(Refusal::WorkflowCommentRequired.into());
        }
        let stopped = ledger.visits.iter().rev().find(|v| v.step_id == step_id).cloned();
        let stopped =
            stopped.ok_or_else(|| CoreError::Internal(format!("run {run_id} paused at {step_id} unvisited")))?;
        let (name, from) = (step_name(&run, &stood.step_id), step_name(&run, &step_id));
        let at = crate::ids::now();
        let result_id = new_id();
        let decided = Approval {
            id: new_id(),
            visit_id: new_id(),
            replaces: Some(stood.id.clone()),
            resume_to: None,
            status: ApprovalStatus::ChangesRequested,
            comment: Some(note.into()),
            ..stood.clone()
        };
        let visit = Visit {
            id: decided.visit_id.clone(),
            run_id: run.id.clone(),
            ord: ledger.visits.last().map_or(1, |v| v.ord + 1),
            step_id: decided.step_id.clone(),
            n: gates::next_n(&ledger.visits, &decided.step_id),
            session_id: None,
            request_message: result_id.clone(),
            result_message: Some(result_id.clone()),
            outcome: Some(CHANGES_REQUESTED.into()),
            verdict: None,
            reminded: false,
            started_at: at.clone(),
            ended_at: Some(at),
        };
        // The record as the store leaves it: the approval outdated, its visit closed, and the run going on.
        for a in ledger.approvals.iter_mut().filter(|a| a.id == stood.id) {
            a.status = ApprovalStatus::Outdated;
        }
        ledger.approvals.push(decided.clone());
        ledger.visits.push(visit.clone());
        let mut run = run;
        (run.status, run.pause) = (RunStatus::Running, None);
        run.extra_visits.clear();
        let body = sent_back_body(&from, verdict, note);
        let seen = Seen { step: &name, handle: USER, visit: visit.n, outcome: Some(CHANGES_REQUESTED), body: &body };
        let then = self.after_answer(&run, &ledger, &decided, &visit, seen)?;
        let chat = self.chat_of(&run, stopped.session_id.as_deref())?;
        let params = json!({"step": from, "to": step_name(&run, &to), "note": note});
        let result = NewMessage { body, ..NewMessage::system(&chat, "workflow_sent_back", params) };
        let outdated_by = json!({"visit_id": stopped.id, "verdict": gates::verdict_word(verdict)});
        let record = SentBack {
            run_id,
            step_id: &step_id,
            approval: &decided,
            n: visit.n,
            outdated_by: &outdated_by,
            result_id: &result_id,
            result: &result,
        };
        let moved = self.store.send_back(&record, &then).inspect_err(|_| forget_copies(&then))?;
        if let Some(result) = moved.result.clone() {
            self.emit_message(result);
        }
        self.moved_by_user(&moved);
        tracing::info!(workflow = %moved.run.name, step = %from, to = %step_name(&moved.run, &to), status = moved.run.status.as_str(), pause = ?moved.run.pause, "the user sent a workflow run back past the approval before the step that stopped it");
        Ok(())
    }

    /// Where the user may send back a run that a step's blocked or failed verdict paused (`gates::send_back`): the step
    /// the work goes back to, with its bot's handle.
    pub(super) fn send_back_view(&self, run: &WorkflowRun, visits: &[Visit]) -> Result<Option<SendBackView>> {
        if run.status != RunStatus::Paused || !matches!(run.pause, Some(PauseReason::Verdict { .. })) {
            return Ok(None);
        }
        let approvals = self.store.run_approvals(&run.id)?;
        let Some(step) = gates::send_back(run, visits, &approvals).and_then(|(_, to)| workflow::step(&run.def, to))
        else {
            return Ok(None);
        };
        let handle = self.store.get_bot(&step.bot_id)?.map(|b| b.handle).unwrap_or_default();
        Ok(Some(SendBackView { step: step.name.trim().to_string(), handle }))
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
        let mut inferred = Vec::new();
        for file in &a.artifacts {
            if let Some(text) = super::hub::snapshot(file) {
                for line in text
                    .lines()
                    .skip_while(|l| l.trim_end() != "## Acceptance Criteria")
                    .skip(1)
                    .take_while(|l| !l.starts_with("## "))
                {
                    if let Some((id, label)) = line.strip_prefix("- **").and_then(|l| l.split_once(":**")) {
                        if let Some(label) = label.trim().strip_prefix("[inferred]") {
                            inferred.push(format!("{id} — {}", label.trim()));
                        }
                    }
                }
            }
        }
        Ok(Some(ApprovalView {
            inferred,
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
