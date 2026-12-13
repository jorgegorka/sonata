//! Project read models. Execution, permissions and decisions stay in their original commands.
use super::*;
use crate::orchestration::{invalid, Orchestration, Status, TaskState};
use crate::store::{
    hub::{Check, Document, RunFilter, RunRow},
    roadmap::{Change, Roadmap},
};
use crate::workflow::gates;
use bridge_proto::receipt::{Stage, Verdict};
use sha2::{Digest, Sha256};

pub(super) fn snapshot(file: &Attachment) -> Option<String> {
    let hash = file.sha256.as_ref()?;
    let meta = std::fs::symlink_metadata(&file.path).ok()?;
    if !meta.is_file() || meta.len() > 4 * 1024 * 1024 {
        return None;
    }
    let bytes = std::fs::read(&file.path).ok()?;
    if &format!("{:x}", Sha256::digest(&bytes)) != hash {
        return None;
    }
    String::from_utf8(bytes).ok()
}

fn coverage(doc: &Document, file: &Attachment, plans: &[Orchestration], checks: &[Check]) -> Option<Vec<Value>> {
    let hash = file.sha256.as_ref()?;
    let text = snapshot(file)?;
    let approved = [(file.clone(), text)];
    let requirements = gates::requirements(&approved, None).ok()?;
    let latest = checks.iter().rev().find(|c| c.run == doc.run && c.ord > doc.ord && c.covers);
    let qa = latest
        .filter(|c| !c.open && c.verdict.as_deref() == Some("passed") && c.outcome.as_deref() != Some("skipped"))
        .and_then(|c| c.receipt.as_ref())
        .filter(|r| {
            r.report.stage == Stage::VerifyCompletion
                && r.report.verdict == Verdict::Passed
                && r.stamp.as_ref().is_some_and(|s| s.run_id == doc.run)
        });
    let verified = gates::requirements(&approved, qa).ok()?;
    let mut rows = vec![];
    for ((key, _), (_, passed)) in requirements.into_iter().zip(verified) {
        let id = key.rsplit(':').next()?;
        let prefix = format!("- **{id}:**");
        let label = approved[0].1.lines().find_map(|l| l.strip_prefix(&prefix)).unwrap_or("").trim();
        let mut parts = vec![];
        let mut complete = true;
        // Follow-up messages can reopen the delivery without adding a visit to its finished run.
        // Leave the original evidence accessible, but do not credit it to the new work.
        let mut stale = doc.reopened;
        for plan in plans.iter().filter(|p| p.status != Status::Cancelled) {
            let Some(control) = &plan.control else { continue };
            let Some(gate) = control
                .plan_review
                .as_ref()
                .filter(|g| g.workflow_run == doc.run && g.requirements.get(&key) == Some(hash))
            else {
                continue;
            };
            let Some(keys) = gate.assignments.get(&key) else { continue };
            for k in keys {
                let task = plan.tasks.iter().find(|t| t.spec.key == *k);
                let done = control.approved
                    && gate.phase == crate::plan_review::Phase::Approved
                    && task.is_some_and(|t| t.state == TaskState::Succeeded);
                complete &= done;
                stale |= !done
                    || latest.is_some_and(|c| {
                        plan.created_at > c.date || plan.ended_at.as_ref().is_some_and(|at| at > &c.date)
                    });
                parts.push(json!({"plan":plan.id,"key":k,"title":task.map(|t|&t.spec.title),"result":task.and_then(|t|t.result_message_id.as_ref()),"done":done}));
            }
        }
        let implementation = checks.iter().rev().find(|c| {
            c.run == doc.run
                && c.ord > doc.ord
                && c.receipt.as_ref().is_some_and(|r| r.report.stage == Stage::ImplementChange)
        });
        let proven = implementation.and_then(|c| c.receipt.as_ref()).is_some_and(|r| {
            r.report.verdict == Verdict::Passed
                && r.stamp.as_ref().is_some_and(|s| s.run_id == doc.run)
                && gates::requirements(&approved, Some(r))
                    .is_ok_and(|ids| ids.iter().any(|(k, ok)| *ok && k.rsplit(':').next() == Some(id)))
        });
        stale |= implementation.zip(latest).is_some_and(|(i, q)| i.ord > q.ord);
        rows.push(json!({
            "key":key, "label":label, "planned":!parts.is_empty(),
            "implemented":if parts.is_empty(){proven && !doc.reopened}else{complete},
            "verified":passed && !stale, "parts":parts,
            "qa":latest.and_then(|c|c.message.as_ref()),
            "implementation":implementation.filter(|_|proven).and_then(|c|c.message.as_ref())
        }));
    }
    rows.sort_by_key(|row| !row["label"].as_str().is_some_and(|label| label.starts_with("[inferred]")));
    Some(rows)
}

fn review(c: &Check, checks: &[Check]) -> Value {
    let writer = checks.iter().find(|w| {
        c.outcome.as_deref() == Some("skipped")
            && c.message.is_some()
            && w.run == c.run
            && w.message == c.message
            && w.ord < c.ord
    });
    let stamp = writer.and_then(|w| w.receipt.as_ref()).or(c.receipt.as_ref()).and_then(|r| r.stamp.as_ref());
    let receipt = c.receipt.as_ref();
    let status = if c.outcome.as_deref() == Some("skipped") {
        "skipped"
    } else if c.open {
        "outstanding"
    } else {
        c.verdict.as_deref().or_else(|| receipt.map(|r| gates::verdict_word(r.report.verdict))).unwrap_or("unknown")
    };
    let checks = receipt
        .filter(|_| status != "skipped")
        .map(|r| r.report.checks.iter().map(|k| json!({"name":k.name,"status":k.status})).collect::<Vec<_>>())
        .unwrap_or_default();
    json!({
        "run":c.run, "step":c.step, "title":c.name, "bot":if status=="skipped" { "" } else { &c.bot },
        "writer":writer.map(|w|&w.bot), "overridden":c.overridden,
        "round":stamp.and_then(|s|s.review_round).unwrap_or(c.round),
        "commit":stamp.and_then(|s|s.candidate.as_ref()).filter(|c|!c.dirty).map(|c|&c.head_sha), "date":c.date, "message":c.message,
        "status":status, "stage":receipt.map(|r|r.report.stage), "receipt":receipt.map(|r|&r.id),
        "quality":receipt.and_then(|r|r.report.quality.as_ref()),
        "checks":checks, "severity":receipt.and_then(|r|r.report.quality.as_ref()).map(|q|q.findings.iter().map(|f|f.severity).collect::<Vec<_>>()).unwrap_or_default(), "proof":c.proof || receipt.and_then(|r|r.stamp.as_ref()).is_some_and(|s|s.proof.is_some())
    })
}

impl Engine {
    pub fn change_roadmap(&self, change: Change) -> Result<String> {
        let id = self.store.change_roadmap(change)?;
        self.emit_work_items();
        Ok(id)
    }
    pub fn roadmap(&self) -> Result<Roadmap> {
        self.store.roadmap()
    }
    pub fn workflow_history(&self, filter: &RunFilter) -> Result<Vec<RunRow>> {
        self.store.history(filter)
    }

    pub fn run_detail(&self, id: &str) -> Result<Value> {
        let view = self.get_workflow_run(id)?;
        let glance = self.run_glance(&view.run)?;
        Ok(
            json!({"view":view,"glance":glance,"decisions":self.store.decisions(id)?,"approvals":self.store.documents(Some(id))?.into_iter().filter(|d|d.approval.is_some()).collect::<Vec<_>>()}),
        )
    }

    pub fn hub_message(&self, id: &str) -> Result<Option<Message>> {
        if self.store.entity_project("messages", id)?.as_deref() != Some(self.store.project_key()) {
            return Ok(None);
        }
        self.store.get_message(id)
    }

    // No caller-supplied path. Only read hashed versions belonging to a recorded visit in this project.
    pub fn specification_text(&self, run: &str, message: &str, index: usize) -> Result<Option<String>> {
        let docs = self.store.documents(Some(run))?;
        let file = docs
            .iter()
            .find(|d| d.message == message)
            .and_then(|d| d.files.get(index))
            .ok_or_else(|| invalid("Specification not found."))?;
        Ok(snapshot(file))
    }

    pub fn project_hub(&self) -> Result<Value> {
        let store = self.store.scoped(self.store.project_key());
        let runs = store.run_summaries()?;
        let owners: HashMap<_, _> =
            runs.iter().filter_map(|r| Some((r["session"].as_str()?, r["id"].as_str()?))).collect();
        let plans = store.list_orchestrations()?;
        let mut checks = store.checks()?;
        // A skip borrows the writer's receipt, which has no review round.
        let mut cached = None;
        for check in checks.iter_mut().filter(|c| c.outcome.as_deref() == Some("skipped")) {
            if cached.as_ref().is_none_or(|v: &RunView| v.run.id != check.run) {
                cached = Some(self.get_workflow_run(&check.run)?);
            }
            let view = cached.as_ref().unwrap();
            if let Some(step) = view.run.def.steps.iter().find(|s| s.id == check.step) {
                let index = view.visits.partition_point(|v| v.ord < check.ord);
                if let Some(r) = gates::round(&view.run, &view.visits[..index], step) {
                    check.round = r.round;
                }
            }
        }
        let mut reviews: Vec<_> = checks
            .iter()
            .filter(|c| {
                // A successful writing step alone does not constitute a passed review.
                c.review
                    || c.proof
                    || c.covers
                    || c.outcome.as_deref() == Some("skipped")
                    || matches!(c.verdict.as_deref(), Some("blocked" | "failed" | "changes_needed"))
                    || c.receipt.as_ref().is_some_and(|r| {
                        r.report.stage.is_review()
                            || r.report.stage == Stage::QaProbe
                            || !r.report.checks.is_empty()
                            || r.report.verdict != Verdict::Passed
                    })
            })
            .map(|c| review(c, &checks))
            .collect();
        let mut summaries = vec![];
        for p in &plans {
            let gate = p.control.as_ref().and_then(|c| c.plan_review.as_ref());
            let root = store.root_task_of_session(&p.session_id)?.map(|t| t.id);
            let run = gate
                .map(|g| g.workflow_run.as_str())
                .or_else(|| owners.get(p.session_id.as_str()).copied())
                .or_else(|| {
                    root.as_ref().and_then(|root| {
                        runs.iter().find(|r| r["delivery"] == *root && r["parent"].is_null())?.get("id")?.as_str()
                    })
                });
            let done = p.tasks.iter().filter(|t| t.state == TaskState::Succeeded).count();
            let status = match p.status {
                Status::Completed => "completed",
                Status::Cancelled => "cancelled",
                Status::Active if p.tasks.iter().any(|t| t.state == TaskState::Running) => "running",
                Status::Active if p.control.as_ref().is_some_and(|c| c.approved) => "approved",
                Status::Active => "proposed",
            };
            summaries.push(json!({
                "id":p.id, "title":p.title, "run":run, "delivery":root, "status":status, "date":p.created_at,
                "done":done, "total":p.tasks.len(), "phase":gate.map(|g|g.phase), "controlled":p.control.is_some()
            }));
            if let Some(gate) = gate {
                for round in &gate.history {
                    let result = round.result.as_ref();
                    reviews.push(json!({
                        "plan":p.id, "run":gate.workflow_run, "title":p.title, "bot":round.bot_id,
                        "reviewer":round.reviewer, "date":result.map_or(&round.started_at,|r|&r.receipt.submitted_at),
                        "message":result.map(|r|&r.message_id), "stage":"review_plan", "round":round.number,
                        "status":result.map_or("outstanding",|r|gates::verdict_word(r.receipt.report.verdict)),
                        "severity":result.map(|r|r.report.findings.iter().map(|f|f.severity).collect::<Vec<_>>()).unwrap_or_default(),
                        "checks":result.map(|r|r.receipt.report.checks.iter()
                            .map(|k|json!({"name":k.name,"status":k.status})).collect::<Vec<_>>()).unwrap_or_default()
                    }));
                }
            }
        }
        let docs = store.documents(None)?;
        let mut specs = vec![];
        for (n, d) in docs.iter().enumerate() {
            let current = d.approval.is_some()
                && !docs[n + 1..]
                    .iter()
                    .take_while(|next| next.run == d.run)
                    .any(|next| next.approval.is_some() && next.step == d.step);
            for (index, file) in d.files.iter().enumerate() {
                if d.deliverables.as_ref().is_some_and(|files| !files.contains(file)) {
                    continue;
                }
                // The review often returns the same snapshot as the writer. Show the decision once.
                if d.approval.is_none()
                    && docs[n + 1..]
                        .iter()
                        .take_while(|next| next.run == d.run)
                        .any(|next| next.files.iter().any(|f| f.name == file.name && f.sha256 == file.sha256))
                {
                    continue;
                }
                let name = file.name.to_lowercase();
                if d.approval.is_none()
                    && ![".md", ".markdown", ".txt", ".rst", ".adoc"].iter().any(|ext| name.ends_with(ext))
                {
                    continue;
                }
                let requirements = if current && d.status.as_deref() == Some("approved") {
                    coverage(d, file, &plans, &checks)
                } else {
                    None
                };
                specs.push(json!({
                    "run":d.run, "message":d.message, "index":index, "name":file.name, "hash":file.sha256,
                    "date":d.date, "decided":d.decided, "by":d.by, "comment":d.comment, "approval":d.approval,
                    "step":d.step, "status":d.status.as_deref().unwrap_or("draft"),
                    "current":current, "requirements":requirements
                }));
            }
        }
        Ok(json!({"runs":runs,"specs":specs,"plans":summaries,"reviews":reviews}))
    }
}
