//! Agent-reported evidence. The engine separately records submitter and file hashes.
use serde::{Deserialize, Serialize};

pub const RECEIPT_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    DefineSpec,
    ReviewSpec,
    BreakDownSpec,
    ImplementChange,
    ReviewChange,
    VerifyCompletion,
    PreparePr,
    DeliverBatch,
    QaProbe,
}
impl Stage {
    pub fn is_review(self) -> bool {
        matches!(self, Self::ReviewSpec | Self::ReviewChange | Self::VerifyCompletion)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Passed,
    ChangesNeeded,
    Blocked,
    Failed,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Passed,
    Failed,
    Skipped,
    Blocked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Candidate {
    pub repository: String,
    pub worktree: String,
    pub branch: String,
    pub base_sha: String,
    pub head_sha: String,
    pub dirty: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpecReference {
    pub id: String,
    pub file: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    pub name: String,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub exit_code: Option<i32>,
    pub status: CheckStatus,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub evidence: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Coverage {
    pub spec_id: String,
    pub requirement_id: String,
    pub status: CheckStatus,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub evidence: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub version: u32,
    pub stage: Stage,
    pub verdict: Verdict,
    pub candidate: Candidate,
    pub specs: Vec<SpecReference>,
    #[serde(default)]
    pub scope_key: Option<String>,
    #[serde(default)]
    pub review_round: Option<u8>,
    pub checks: Vec<Check>,
    pub coverage: Vec<Coverage>,
    #[serde(default)]
    pub limitations: Vec<String>,
}

impl Receipt {
    pub fn validate(&self) -> Result<(), String> {
        if self.version != RECEIPT_VERSION {
            return Err("Unsupported receipt version.".into());
        }
        let c = &self.candidate;
        if !std::path::Path::new(&c.repository).is_absolute()
            || !std::path::Path::new(&c.worktree).is_absolute()
            || c.branch.trim().is_empty()
            || !sha(&c.base_sha)
            || !sha(&c.head_sha)
        {
            return Err(
                "Receipt candidate requires absolute repository/worktree paths, a branch and full commit hashes."
                    .into(),
            );
        }
        if self.stage.is_review()
            && (self.scope_key.as_ref().is_none_or(|s| s.trim().is_empty())
                || !matches!(self.review_round, Some(1..=3)))
        {
            return Err("Review receipts require scope_key and review_round from 1 to 3.".into());
        }
        if self.review_round.is_some()
            && (!self.stage.is_review() || self.scope_key.as_ref().is_none_or(|s| s.trim().is_empty()))
        {
            return Err("Only review stages may record a review round.".into());
        }
        let mut specs = std::collections::HashSet::new();
        for spec in &self.specs {
            if spec.id.trim().is_empty() || spec.file.trim().is_empty() || !specs.insert(&spec.id) {
                return Err("Spec references require distinct nonempty IDs and attached file paths.".into());
            }
        }
        for check in &self.checks {
            if check.name.trim().is_empty() {
                return Err("Checks require a name.".into());
            }
            status(check.status, check.reason.as_deref(), &check.evidence)?;
            if check.command.is_some()
                && matches!(check.status, CheckStatus::Passed | CheckStatus::Failed)
                && check.exit_code.is_none()
            {
                return Err("Executed commands require an exit code.".into());
            }
            if check.status == CheckStatus::Passed && check.exit_code.is_some_and(|code| code != 0) {
                return Err("A passing check cannot have a nonzero exit code.".into());
            }
        }
        let mut coverage = std::collections::HashSet::new();
        for item in &self.coverage {
            let rid = item.requirement_id.strip_prefix('R').unwrap_or("");
            if !specs.contains(&item.spec_id)
                || rid.is_empty()
                || !rid.chars().next().unwrap().is_ascii_digit()
                || !rid.chars().all(|c| c.is_ascii_alphanumeric())
                || !coverage.insert((&item.spec_id, &item.requirement_id))
            {
                return Err("Coverage requires a referenced spec and a distinct R-number requirement ID.".into());
            }
            status(item.status, item.reason.as_deref(), &item.evidence)?;
        }
        if self.verdict == Verdict::Passed
            && (self.checks.iter().any(|c| matches!(c.status, CheckStatus::Failed | CheckStatus::Blocked))
                || self.coverage.iter().any(|c| matches!(c.status, CheckStatus::Failed | CheckStatus::Blocked)))
        {
            return Err("A passed verdict cannot include failed or blocked checks/coverage.".into());
        }
        Ok(())
    }
    pub fn evidence(&self) -> impl Iterator<Item = &str> {
        self.specs
            .iter()
            .map(|s| s.file.as_str())
            .chain(self.checks.iter().flat_map(|c| c.evidence.iter().map(String::as_str)))
            .chain(self.coverage.iter().flat_map(|c| c.evidence.iter().map(String::as_str)))
    }
}
fn sha(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|c| c.is_ascii_hexdigit())
}
fn status(status: CheckStatus, reason: Option<&str>, evidence: &[String]) -> Result<(), String> {
    if matches!(status, CheckStatus::Skipped | CheckStatus::Blocked) && reason.is_none_or(|s| s.trim().is_empty()) {
        return Err("Skipped or blocked checks/coverage require a reason.".into());
    }
    if status == CheckStatus::Passed && evidence.is_empty() {
        return Err("Passing checks/coverage require evidence.".into());
    }
    if evidence.iter().any(|s| s.trim().is_empty()) {
        return Err("Evidence references cannot be empty.".into());
    }
    Ok(())
}
