//! User-facing units of work. Recurring schedules remain `model::Task`.
use crate::model::{ReviewDepth, RunGlance};
use crate::orchestration::{Executor, Task as Execution};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Stable graph key for a dependency on an existing sibling, including an earlier workflow step.
pub(crate) fn dependency_key(id: &str) -> String {
    format!("wi_{:x}", Sha256::digest(id.as_bytes()))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkItem {
    pub id: String,
    pub project_id: String,
    pub parent_id: Option<String>,
    pub title: String,
    pub instructions: String,
    pub state: String,
    pub outcome: Option<String>,
    pub primary_session_id: Option<String>,
    pub session_ids: Vec<String>,
    pub workflow_run_id: Option<String>,
    pub orchestration_id: Option<String>,
    pub execution: Option<Execution>,
    pub manual_start: bool,
    pub created_at: String,
    pub finished_at: Option<String>,
    pub archived_at: Option<String>,
    pub result_message_id: Option<String>,
    pub depends_on: Vec<String>,
    /// What the task's workflow run waits for while it is paused; filled for the UI by
    /// `Engine::list_work_items`, never stored or read back.
    #[serde(default, skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<RunGlance>,
    /// A delivery that waits for its turn on the project's branch, or a part of a delivery that is ready to start but
    /// waits while another part of the delivery runs: deliveries of a project take turns on one branch, and the parts
    /// of a delivery share it, so they run one at a time. Filled for the UI by `Engine::list_work_items`, never stored.
    #[serde(default, skip_deserializing, skip_serializing_if = "std::ops::Not::not")]
    pub waiting_turn: bool,
    /// A delivery that stopped after changing the code on the project's branch, whose changes wait for the user to
    /// keep or discard them: later deliveries of the project wait until the user does. Filled for the UI by
    /// `Engine::list_work_items`, never stored.
    #[serde(default, skip_deserializing, skip_serializing_if = "std::ops::Not::not")]
    pub turn_held: bool,
    /// How many bots review the change at its workflow's scaled review loops; set when the task is created, fixed
    /// once it starts. A part a bot planned has one reviewer.
    #[serde(default)]
    pub review_depth: ReviewDepth,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewWorkItem {
    pub parent_id: Option<String>,
    #[serde(default)]
    pub title: String,
    pub instructions: String,
    pub executor: Executor,
    #[serde(default)]
    pub manual_start: bool,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub files: Vec<String>,
    /// One reviewer unless the user asks for none, which only a workflow with a scaled review loop takes, and only
    /// when the project's Delivery setup allows it.
    #[serde(default)]
    pub review_depth: ReviewDepth,
}
