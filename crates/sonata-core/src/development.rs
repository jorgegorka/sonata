//! Project overview metadata. Execution and acceptance still belong to work items.
use std::collections::BTreeMap;

use bridge_proto::receipt::Stage;
use serde::{Deserialize, Serialize};

use crate::{receipts::RecordedReceipt, work_items::WorkItem};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeliveryLink {
    pub root_task_id: String,
    pub title: String,
    pub task_ids: Vec<String>,
    pub state_path: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DevelopmentTask {
    pub task_id: String,
    pub stage: Option<Stage>,
    /// Only receipts produced by this task, never inherited prerequisite reports.
    pub receipts: Vec<RecordedReceipt>,
    /// Human result and attachments also exist for work done outside the delivery workflows.
    pub result: Option<DevelopmentResult>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DevelopmentResult {
    pub message_id: String,
    pub body: String,
    pub attachments: Vec<crate::model::Attachment>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SpecProgress {
    pub id: String,
    pub sha256: String,
    pub requirements: Vec<String>,
    pub current: bool,
    pub approved: bool,
    pub reference: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DeliveryProgress {
    pub link: DeliveryLink,
    pub saved: bool,
    pub owner_session_id: Option<String>,
    pub specs: Vec<SpecProgress>,
    /// Validated coordinator context by persisted task ID, never by a reusable graph key.
    pub contexts: BTreeMap<String, TaskContext>,
    pub head_sha: Option<String>,
    /// The coordinator finished this delivery: its recorded result is shown without
    /// re-reading a worktree that may since have been removed or moved on.
    pub settled: bool,
    pub candidate_current: bool,
    pub publication_requested: bool,
    pub source_error: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TaskContext {
    pub stage: Option<Stage>,
    pub root_key: Option<String>,
    pub scope_key: Option<String>,
    pub accepted_verdict: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProjectOverview {
    pub items: Vec<WorkItem>,
    pub tasks: Vec<DevelopmentTask>,
    pub deliveries: Vec<DeliveryProgress>,
}

pub fn workflow_stage(name: &str) -> Option<Stage> {
    Some(match name {
        "Dev: Define spec" => Stage::DefineSpec,
        "Dev: Review spec" => Stage::ReviewSpec,
        "Dev: Break down spec" => Stage::BreakDownSpec,
        "Dev: Implement change" => Stage::ImplementChange,
        "Dev: Review change" => Stage::ReviewChange,
        "Dev: Verify completion" => Stage::VerifyCompletion,
        "Dev: Prepare PR" => Stage::PreparePr,
        "Dev: Deliver batch" => Stage::DeliverBatch,
        _ => return None,
    })
}

/// Requirement IDs from a spec's `## Acceptance Criteria` section. Bullets that look like
/// requirements but are not written as `- **R1:** ...` are refused rather than skipped, so
/// coverage can never silently pass against a subset. A spec without the section has none.
pub fn requirement_ids(text: &str) -> Result<Vec<String>, String> {
    let mut lines = text.lines().skip_while(|line| line.trim_end() != "## Acceptance Criteria");
    if lines.next().is_none() {
        if text.lines().any(acceptance_heading) {
            return Err("Use the exact heading `## Acceptance Criteria`.".into());
        }
        return Ok(vec![]);
    }
    let mut ids = Vec::new();
    for line in lines.take_while(|line| !line.starts_with("## ")) {
        match canonical_requirement(line) {
            Some(id) if ids.contains(&id) => return Err(format!("Duplicate requirement ID {id}.")),
            Some(id) => ids.push(id),
            None if requirement_like(line) => {
                return Err(format!("Write each requirement as `- **R1:** ...`; found `{}`.", line.trim()))
            }
            None => {}
        }
    }
    Ok(ids)
}

fn acceptance_heading(line: &str) -> bool {
    line.strip_prefix("##")
        .filter(|rest| rest.starts_with(char::is_whitespace))
        .is_some_and(|rest| rest.trim().eq_ignore_ascii_case("acceptance criteria"))
}

/// `- **R1:**`: a dash bullet without indentation, a bold ID and the colon inside the bold.
fn canonical_requirement(line: &str) -> Option<String> {
    let rest = line.strip_prefix("- **")?;
    let end = rest.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(rest.len());
    let (id, after) = rest.split_at(end);
    let mut chars = id.chars();
    (chars.next() == Some('R') && chars.next().is_some_and(|c| c.is_ascii_digit()) && after.starts_with(":**"))
        .then(|| id.to_string())
}

/// Any list item (`-`, `*`, `+` or numbered) whose text starts with an optionally bold R-number.
fn requirement_like(line: &str) -> bool {
    let item = line.trim_start();
    let rest = match item.strip_prefix(['-', '*', '+']) {
        Some(rest) => rest,
        None => {
            let digits = item.find(|c: char| !c.is_ascii_digit()).unwrap_or(item.len());
            match item[digits..].strip_prefix(['.', ')']) {
                Some(rest) if digits > 0 => rest,
                _ => return false,
            }
        }
    };
    if !rest.starts_with(char::is_whitespace) {
        return false;
    }
    let rest = rest.trim_start();
    let mut chars = rest.strip_prefix("**").unwrap_or(rest).trim_start().chars();
    matches!(chars.next(), Some('R' | 'r')) && chars.next().is_some_and(|c| c.is_ascii_digit())
}
