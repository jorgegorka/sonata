//! Independent review belongs to the coordinating step. It never creates an execution or a work item.
use crate::model::{Attachment, PlanReviewConfig};
use crate::orchestration::{invalid, Assignment, Task, TaskSpec};
use crate::receipts::RecordedReceipt;
use crate::Result;
use bridge_proto::receipt::{Stage, Verdict};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Drafting,
    Validating,
    Reviewing,
    Revising,
    Blocked,
    ReviewLimitReached,
    AwaitingApproval,
    Approved,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanReview {
    pub config: PlanReviewConfig,
    pub workflow_run: String,
    pub phase: Phase,
    pub round: u32,
    pub specs: Vec<Attachment>,
    /// Qualified requirement ID -> approved file hash.
    pub requirements: BTreeMap<String, String>,
    pub accepted: Vec<String>,
    pub assignments: BTreeMap<String, Vec<String>>,
    pub history: Vec<Round>,
    pub writer_response: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Definition {
    pub spec: TaskSpec,
    pub assignment: Assignment,
    pub inputs: Vec<Attachment>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Round {
    pub number: u32,
    pub reviewer: String,
    pub bot_id: String,
    pub session_id: String,
    pub request_id: String,
    pub started_at: String,
    pub specs: Vec<Attachment>,
    pub tasks: Vec<Definition>,
    pub board: Vec<TaskSpec>,
    pub writer_response: String,
    pub result: Option<ReviewResult>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewResult {
    pub receipt: RecordedReceipt,
    pub report: Report,
    pub message_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub summary: String,
    pub findings: Vec<Finding>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Finding {
    pub severity: Severity,
    pub tasks: Vec<String>,
    pub requirements: Vec<String>,
    pub problem: String,
    pub consequence: String,
    pub evidence: String,
    pub recommendation: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Critical,
    Major,
    Suggestion,
}

pub(crate) fn definitions(tasks: &[Task]) -> Vec<Definition> {
    tasks
        .iter()
        .filter(|t| t.work_item_id.is_none())
        .map(|t| Definition { spec: t.spec.clone(), assignment: t.assignment.clone(), inputs: t.inputs.clone() })
        .collect()
}

impl PlanReview {
    pub fn passed(&self, tasks: &[Task]) -> bool {
        self.history.last().is_some_and(|round| {
            round.result.as_ref().is_some_and(|result| result.receipt.report.verdict == Verdict::Passed)
                && self.matches(round, tasks)
        })
    }

    pub(crate) fn matches(&self, round: &Round, tasks: &[Task]) -> bool {
        round.specs == self.specs
            && round
                .tasks
                .iter()
                .map(|t| (&t.spec, &t.assignment, &t.inputs))
                .eq(tasks.iter().filter(|t| t.work_item_id.is_none()).map(|t| (&t.spec, &t.assignment, &t.inputs)))
    }

    pub(crate) fn revise(&mut self) {
        if matches!(self.phase, Phase::AwaitingApproval | Phase::Approved) {
            self.round = 1;
        }
        self.phase = Phase::Revising;
        self.error = None;
    }

    /// The delivery skill uses qualified IDs in the acceptance criteria. Match whole tokens,
    /// so R1 never covers R10. A board card has its own work item ID and no planner contract.
    pub(crate) fn validate(&mut self, tasks: &[Task]) -> Result<()> {
        self.assignments.clear();
        for t in tasks.iter().filter(|t| t.work_item_id.is_none()) {
            let key = &t.spec.key;
            let mut assigned = false;
            let criteria = t.spec.acceptance_criteria.iter().map(|s| (s, true));
            let prose = [&t.spec.title, &t.spec.instructions].into_iter().map(|s| (s, false));
            for (text, criterion) in criteria.chain(prose) {
                for token in text.split(|c: char| !c.is_alphanumeric() && !"-_:.".contains(c)) {
                    let token = token.trim_matches([':', '.']);
                    let id = token.rsplit(':').next().unwrap_or_default();
                    if !id.strip_prefix('R').is_some_and(|s| {
                        s.starts_with(|c: char| c.is_ascii_digit())
                            || token.contains(':') && s.chars().all(|c| c.is_ascii_uppercase())
                    }) {
                        continue;
                    }
                    // In prose a short R-number can refer back to an approved requirement.
                    // Only the explicit qualified IDs in the criteria assign requirements.
                    if !criterion
                        && !token.contains(':')
                        && self.requirements.keys().any(|qualified| qualified.rsplit(':').next() == Some(token))
                    {
                        continue;
                    }
                    let Some(hash) = self.requirements.get(token) else {
                        return Err(invalid(format!("Task {key} references unknown requirement {token}. Use an approved spec:R-number in acceptance_criteria.")));
                    };
                    if !t.inputs.iter().any(|a| a.sha256.as_ref() == Some(hash)) {
                        return Err(invalid(format!("Task {key} must attach the approved spec for {token} in files.")));
                    }
                    if !criterion {
                        continue;
                    }
                    let keys = self.assignments.entry(token.into()).or_default();
                    if !keys.contains(key) {
                        keys.push(key.clone());
                    }
                    assigned = true;
                }
            }
            if !assigned {
                return Err(invalid(format!("Task {key} needs a qualified requirement such as export:R1 in acceptance_criteria, including for foundation work.")));
            }
        }
        let missing: Vec<_> = self
            .requirements
            .keys()
            .filter(|id| !self.accepted.contains(id) && !self.assignments.contains_key(*id))
            .cloned()
            .collect();
        if !missing.is_empty() {
            return Err(invalid(format!("Assign every outstanding requirement. Missing: {}.", missing.join(", "))));
        }
        Ok(())
    }

    pub(crate) fn submit(&mut self, tasks: &[Task], body: &str) -> Result<()> {
        if !matches!(self.phase, Phase::Drafting | Phase::Revising) {
            return Err(invalid("This draft has already been submitted. Wait for review or user guidance."));
        }
        if let Some(result) = self
            .history
            .last()
            .and_then(|r| r.result.as_ref())
            .filter(|r| r.receipt.report.verdict == Verdict::ChangesNeeded)
        {
            for (i, finding) in result.report.findings.iter().enumerate() {
                let prefix = format!("F{}:", i + 1);
                if finding.severity != Severity::Suggestion
                    && !body.lines().any(|line| line.trim().strip_prefix(&prefix).is_some_and(|s| !s.trim().is_empty()))
                {
                    return Err(invalid(format!(
                        "Explain how you addressed each blocking finding on a separate line starting with {prefix}"
                    )));
                }
            }
        }
        self.validate(tasks)?;
        self.writer_response = body.into();
        self.phase = Phase::Validating;
        Ok(())
    }

    pub(crate) fn check_report(&self, round: &Round, report: &Report, receipt: &RecordedReceipt) -> Result<()> {
        let r = &receipt.report;
        if r.stage != Stage::ReviewPlan
            || r.version != 2
            || receipt.bot_id != round.bot_id
            || receipt.session_id != round.session_id
            || report.summary.trim().is_empty()
        {
            return Err(invalid("Submit a summary and your own version 2 review_plan receipt."));
        }
        r.validate().map_err(invalid)?;
        if r.verdict != Verdict::Blocked
            && !r
                .checks
                .iter()
                .any(|check| check.evidence.iter().any(|path| receipt.artifacts.iter().any(|a| &a.reference == path)))
        {
            return Err(invalid("Attach source inspection evidence to a review check."));
        }
        for f in &report.findings {
            if f.tasks.is_empty()
                || f.requirements.is_empty()
                || f.tasks.iter().any(|key| {
                    !round.tasks.iter().any(|t| &t.spec.key == key) && !round.board.iter().any(|t| &t.key == key)
                })
                || f.requirements.iter().any(|id| !self.requirements.contains_key(id))
                || [&f.problem, &f.consequence, &f.evidence, &f.recommendation].iter().any(|s| s.trim().is_empty())
            {
                return Err(invalid("Each finding needs known task keys and qualified requirement IDs, a problem, consequence, evidence and recommendation."));
            }
        }
        let blocking = report.findings.iter().any(|f| f.severity != Severity::Suggestion);
        if r.verdict != Verdict::Blocked && blocking != (r.verdict == Verdict::ChangesNeeded) {
            return Err(invalid(
                "Critical or major findings require changes_needed. Suggestions alone do not block approval.",
            ));
        }
        Ok(())
    }
}
