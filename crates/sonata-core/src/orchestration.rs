use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::model::{Attachment, WorkflowDef};
use crate::{CoreError, Result};

pub fn invalid(message: impl Into<String>) -> CoreError {
    CoreError::Orchestration(message.into())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Executor {
    Bot { handle: String },
    Workflow { name: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskSpec {
    pub key: String,
    pub title: String,
    pub instructions: String,
    pub acceptance_criteria: Vec<String>,
    pub executor: Executor,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub manual_start: bool,
    /// The failed task of the same orchestration that this task tries again (`check_retries`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_of: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub title: String,
    pub goal: String,
    pub tasks: Vec<TaskSpec>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Review {
    pub task: String,
    pub succeeded: bool,
    pub explanation: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Update {
    #[serde(default)]
    pub add: Vec<TaskSpec>,
    #[serde(default)]
    pub replace: Vec<TaskSpec>,
    #[serde(default)]
    pub reviews: Vec<Review>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remove: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    Waiting,
    Running,
    AwaitingReview,
    Succeeded,
    Failed,
    Blocked,
    Cancelled,
}

impl TaskState {
    pub fn terminal(self) -> bool {
        matches!(self, Self::Succeeded | Self::Failed | Self::Blocked | Self::Cancelled)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Active,
    Completed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Assignment {
    Bot { bot_id: String },
    Workflow { workflow_id: String, name: String, definition: WorkflowDef },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Task {
    #[serde(default)]
    pub inputs: Vec<Attachment>,
    #[serde(default)]
    pub receipts: Vec<crate::receipts::RecordedReceipt>,
    #[serde(default)]
    pub work_item_id: Option<String>,
    pub spec: TaskSpec,
    pub assignment: Assignment,
    pub state: TaskState,
    pub session_id: Option<String>,
    pub workflow_run_id: Option<String>,
    pub request_message_id: Option<String>,
    pub result_message_id: Option<String>,
    pub result: Option<String>,
    pub attachments: Vec<Attachment>,
    pub review: Option<String>,
    pub archived_at: Option<String>,
    /// For a part of a delivery that works in a copy of the code: the commit of the delivery's branch when the part
    /// started, retained across consecutive attempts. Its steps' Code section names it as where the part's work starts
    /// (`CodeBrief::part_start`). For a delivery's root task on the project's branch: the commit of that branch when
    /// the delivery started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_from: Option<String>,
}

impl Task {
    pub fn new(spec: TaskSpec, assignment: Assignment) -> Self {
        Self {
            work_item_id: None,
            inputs: vec![],
            receipts: vec![],
            spec,
            assignment,
            state: TaskState::Waiting,
            session_id: None,
            workflow_run_id: None,
            request_message_id: None,
            result_message_id: None,
            result: None,
            attachments: vec![],
            review: None,
            archived_at: None,
            started_from: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Orchestration {
    pub id: String,
    pub project_id: String,
    pub session_id: String,
    pub request_message_id: String,
    pub title: String,
    pub goal: String,
    pub revision: i64,
    pub status: Status,
    /// Present only on user-controlled delivery parts. Draft tasks stay in the plan until approval creates cards.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control: Option<PartsControl>,
    pub tasks: Vec<Task>,
    pub final_message_id: Option<String>,
    pub final_report: Option<String>,
    pub final_files: Vec<Attachment>,
    #[serde(default)]
    pub final_receipts: Vec<crate::receipts::RecordedReceipt>,
    pub created_at: String,
    pub ended_at: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionMode {
    One,
    All,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartsControl {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_review: Option<crate::plan_review::PlanReview>,
    pub approved: bool,
    #[serde(default)]
    pub changes_requested: bool,
    pub materialized: bool,
    /// Existing cards are retained on upgrade without inventing a historical approval.
    pub legacy: bool,
    pub mode: Option<ExecutionMode>,
    pub released_task: Option<String>,
    /// Last part actually dispatched, even if a retry has since been requested and paused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_started_task: Option<String>,
    pub decisions: Vec<ControlDecision>,
}

impl PartsControl {
    pub fn can_execute(&self, tasks: &[Task]) -> bool {
        self.materialized
            && match &self.plan_review {
                None => self.approved || self.legacy,
                Some(review) => {
                    self.approved
                        && review.phase == crate::plan_review::Phase::Approved
                        && review.passed(tasks)
                        && self
                            .decisions
                            .iter()
                            .rev()
                            .find(|d| d.action == PartsAction::ApprovePlan)
                            .and_then(|d| d.review_request.as_deref())
                            .is_some_and(|id| review.history.last().is_some_and(|r| r.request_id == id))
                }
            }
    }

    pub fn new(legacy: bool) -> Self {
        Self {
            plan_review: None,
            approved: false,
            changes_requested: false,
            materialized: legacy,
            legacy,
            mode: None,
            released_task: None,
            last_started_task: None,
            decisions: vec![],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ControlDecision {
    pub at: String,
    pub user_message_id: Option<String>,
    pub revision: i64,
    pub action: PartsAction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved_tasks: Option<Vec<TaskSpec>>,
    /// The exact independent review the user approved, including after an unchanged resubmission.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_request: Option<String>,
}

/// Both native UI and user-requested CLI actions use this contract. Ordinary bot updates cannot grant these rights.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PartsAction {
    ApprovePlan,
    RetryPlanReview,
    RevisePlan { comment: String },
    Start { mode: ExecutionMode },
    Pause,
    ApproveTask { task: String, result_message_id: String },
    ReviseTask { task: String, result_message_id: String, comment: String },
}

#[derive(Debug, Clone, Serialize)]
pub struct TaskView {
    #[serde(flatten)]
    pub task: Task,
    pub session_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct OrchestrationView {
    #[serde(flatten)]
    pub run: Orchestration,
    pub executions: Vec<TaskView>,
    pub approvable_tasks: Vec<String>,
    /// Of `approvable_tasks`, those whose result no bot review passed: the user is its only reviewer.
    pub unreviewed_tasks: Vec<String>,
}

pub fn validate_graph(tasks: &[Task]) -> Result<()> {
    if tasks.is_empty() {
        return Err(invalid("An orchestration needs at least one task."));
    }
    let mut by_key = HashMap::new();
    for task in tasks {
        let s = &task.spec;
        if s.key.is_empty()
            || s.key.len() > 80
            || !s.key.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        {
            return Err(invalid("Task keys use 1–80 letters, digits, hyphens or underscores."));
        }
        if by_key.insert(s.key.as_str(), task).is_some() {
            return Err(invalid(format!("Duplicate task key: {}.", s.key)));
        }
        if s.title.trim().is_empty()
            || s.instructions.trim().is_empty()
            || s.acceptance_criteria.is_empty()
            || s.acceptance_criteria.iter().any(|c| c.trim().is_empty())
        {
            return Err(invalid(format!("Task {} needs a title, instructions and acceptance criteria.", s.key)));
        }
    }
    for task in tasks {
        let mut seen = HashSet::new();
        for dep in &task.spec.depends_on {
            if !by_key.contains_key(dep.as_str()) || !seen.insert(dep) {
                return Err(invalid(format!("Task {} has an unknown or duplicate dependency: {dep}.", task.spec.key)));
            }
        }
    }
    let mut visited = HashSet::new();
    loop {
        let before = visited.len();
        for task in tasks {
            if task.spec.depends_on.iter().all(|d| visited.contains(d)) {
                visited.insert(task.spec.key.clone());
            }
        }
        if visited.len() == tasks.len() {
            return Ok(());
        }
        if before == visited.len() {
            return Err(invalid("Task dependencies contain a cycle."));
        }
    }
}

/// Refuses a task that tries again a task that has not failed, a task that is itself a second try, or a task that
/// another task already tries again: Sonata allows one more try per task. The failed task keeps its result and review.
pub fn check_retries(tasks: &[Task]) -> Result<()> {
    for task in tasks {
        let Some(key) = &task.spec.retry_of else { continue };
        let failed = tasks
            .iter()
            .find(|t| t.spec.key == *key)
            .ok_or_else(|| invalid(format!("Task to try again not found: {key}.")))?;
        if let Some(first) = &failed.spec.retry_of {
            return Err(invalid(format!(
                "Sonata allows one more try per task: {key} is already the second try of {first}."
            )));
        }
        if tasks.iter().filter(|t| t.spec.retry_of.as_ref() == Some(key)).count() > 1 {
            return Err(invalid(format!("Sonata allows one more try per task: {key} was already tried again.")));
        }
        if failed.state != TaskState::Failed {
            return Err(invalid(format!("Only a failed task can be tried again, and {key} has not failed.")));
        }
    }
    Ok(())
}

pub fn block_dependents(run: &mut Orchestration) {
    // Controlled plans stop as a whole; retain the pending cards so user-requested repairs can release them later.
    if run.control.is_some() {
        return;
    }
    loop {
        let failed: HashSet<_> = run
            .tasks
            .iter()
            .filter(|t| t.state.terminal() && t.state != TaskState::Succeeded)
            .map(|t| t.spec.key.clone())
            .collect();
        let mut changed = false;
        for task in &mut run.tasks {
            if task.state == TaskState::Waiting {
                let causes: Vec<_> = task.spec.depends_on.iter().filter(|d| failed.contains(*d)).cloned().collect();
                if !causes.is_empty() {
                    task.state = TaskState::Blocked;
                    task.review = Some(format!("Prerequisites did not succeed: {}.", causes.join(", ")));
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
}

pub fn ready(run: &Orchestration, task: &Task) -> bool {
    run.status == Status::Active
        && task.state == TaskState::Waiting
        && !task.spec.manual_start
        && controlled_ready(run, task)
        && task
            .spec
            .depends_on
            .iter()
            .all(|key| run.tasks.iter().any(|t| t.spec.key == *key && t.state == TaskState::Succeeded))
}

fn controlled_ready(run: &Orchestration, task: &Task) -> bool {
    let Some(control) = &run.control else { return true };
    if !control.can_execute(&run.tasks) {
        return false;
    }
    // Acceptance, not just execution finishing, releases the next part, including independent parts.
    let next = run.tasks.iter().find(|t| t.state != TaskState::Succeeded);
    if next.is_none_or(|t| t.spec.key != task.spec.key) {
        return false;
    }
    match control.mode {
        Some(ExecutionMode::All) => true,
        Some(ExecutionMode::One) => control.released_task.as_deref() == Some(task.spec.key.as_str()),
        None => false,
    }
}

pub fn validate_part_order(tasks: &[Task]) -> Result<()> {
    let mut before = HashSet::new();
    for task in tasks {
        if task.spec.depends_on.iter().any(|key| !before.contains(key)) {
            return Err(invalid("Order the parts with every prerequisite before the task that needs it."));
        }
        before.insert(task.spec.key.clone());
    }
    Ok(())
}
