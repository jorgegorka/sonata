//! Project overview metadata. Execution and acceptance still belong to work items.
use std::collections::BTreeMap;

use bridge_proto::receipt::Stage;
use serde::{Deserialize, Serialize};

pub use crate::workflow::requirements::requirement_ids;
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
