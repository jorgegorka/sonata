//! What a project's Overview shows: its deliveries as Sonata recorded them, the deliveries made with an earlier
//! Development pack, and the tasks that wait for the user. Built from the database alone (`Engine::project_overview`).
use serde::Serialize;

use crate::model::{RoundView, RunGlance, Verified};
use crate::work_items::WorkItem;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProjectOverview {
    /// Unfinished first, then finished; newest first in each.
    pub deliveries: Vec<DeliveryGlance>,
    /// Made with the Development pack of Sonata 1.0.15 to 1.0.17, to read only; newest first.
    pub earlier: Vec<EarlierDelivery>,
    /// The tasks that wait for the user, as the board shows them.
    pub needs_you: Vec<WorkItem>,
    /// The tasks not started yet.
    pub waiting: Vec<WorkItem>,
}

/// A delivery: a root task that runs a workflow that changes code.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DeliveryGlance {
    /// The delivery's root task.
    pub task: WorkItem,
    /// The workflow's name in the run's snapshot, else in the task's.
    pub route: String,
    /// The route's steps in definition order.
    pub steps: Vec<StepMark>,
    pub now: DeliveryNow,
    /// The parts a step that runs parts started, once it started one.
    pub parts: Option<Parts>,
    pub copy: CopyState,
    /// Where the result of a finished or stopped delivery is: the last result one of its steps handed in. The UI
    /// loads it from that chat when the user asks; the Overview carries no result text.
    pub result: Option<ResultRef>,
    /// The steps whose latest result passed with checks that already failed before the change, in step order.
    pub failed_before: Vec<FailedBefore>,
}

/// A step whose latest result passed while some of its checks fail as they did before the change: the step's name
/// and the names of those checks, as the bot gave them, on one line each.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FailedBefore {
    pub step: String,
    pub checks: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StepMark {
    pub name: String,
    pub state: MarkState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MarkState {
    Done,
    Current,
    Ahead,
    /// Where a delivery that ended without its work done stopped; such a delivery has no current step.
    Stopped,
}

/// Where a delivery stands, in the words the Overview uses.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DeliveryNow {
    /// The task waits to start.
    NotStarted,
    /// A step works; `round` while it is in a review loop.
    Working { step: String, round: Option<RoundView> },
    /// The maker `step` works on the changes a review asked for, in that review's `round` of `max`: the round under
    /// way, whose visit of the review comes next. The round that asked is the one before it.
    ChangesRequested { step: String, round: u32, max: u32 },
    /// A bot of the delivery asked the user a question and waits for the answer, at `step`, with `round` as for
    /// `Working`. `handle` is the bot that asks; `question` is its words, on one line and cut short.
    Question { step: String, round: Option<RoundView>, handle: String, question: String },
    /// The run waits for the user to approve `files` at `step`; `changed` when they changed since the user approved
    /// them, or were removed.
    Approval { step: String, files: Vec<String>, changed: bool },
    /// Every other pause.
    Paused { glance: RunGlance },
    /// The run finished; `verified` counts the approved requirements its last coverage check covered.
    Done { verified: Option<Verified> },
    /// `failed`, `blocked` or `cancelled`.
    Stopped { outcome: String },
}

/// The parts of a delivery: how many succeeded, how many there are, and a part whose run waits for the user.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Parts {
    pub done: u32,
    pub total: u32,
    pub waiting: Option<RunGlance>,
}

/// The delivery's copy of the code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CopyState {
    Preparing,
    Ready,
    Failed {
        error: String,
    },
    /// The delivery ended and its copy is still there, until Sonata removes it.
    Removing,
    Removed,
    /// The delivery has no copy: it hasn't started, or the project's bots work in the repository itself.
    #[serde(rename = "none")]
    NoCopy,
}

/// A result message and the chat that holds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ResultRef {
    pub message_id: String,
    pub session_id: String,
}

/// A delivery made with an earlier Development pack: its title, its root task, and its tasks, the root first.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EarlierDelivery {
    pub title: String,
    pub root_task_id: String,
    pub tasks: Vec<WorkItem>,
}
