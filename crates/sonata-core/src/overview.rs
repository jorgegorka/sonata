//! What a project's Overview shows: its deliveries as Sonata recorded them, the project's branch they take turns on,
//! the deliveries made with an earlier Development pack, and the tasks that wait for the user. Built from the database
//! alone (`Engine::project_overview`).
use serde::Serialize;

use crate::model::{
    BranchPublication, BranchStatus, DeliveryPublication, Lesson, RoundView, RunGlance, TurnHold, TurnState, Verified,
};
use crate::work_items::WorkItem;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProjectOverview {
    /// Unfinished first, then finished; newest first in each.
    pub deliveries: Vec<DeliveryGlance>,
    /// Made with the Development pack of Sonata 1.0.15 to 1.0.17, to read only; newest first.
    pub earlier: Vec<EarlierDelivery>,
    /// The tasks that wait for the user, as the board shows them; but a delivery that waits for the user only through
    /// the part that runs is listed by that part alone.
    pub needs_you: Vec<WorkItem>,
    /// The tasks not started yet.
    pub waiting: Vec<WorkItem>,
    /// The project's branch that its deliveries take turns on (`docs/development/project-branch.md` §6.2): the one
    /// being made or ready, else the newest one Sonata is putting away. None when the project has none, as with copies
    /// off from the start.
    pub branch: Option<ProjectBranchView>,
    /// The project's earlier branches that hold finished deliveries, or whose pull request has an address, newest
    /// first.
    pub earlier_branches: Vec<EarlierBranch>,
}

/// The project's branch, as the Overview's branch panel shows it. Its name and folder are for whoever set up the
/// project, under Details.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProjectBranchView {
    pub id: String,
    /// Empty until the name is chosen, while the branch is being made.
    pub branch: String,
    /// The branch it started from, which Start a new branch starts from again.
    pub base_branch: String,
    pub path: String,
    pub status: BranchStatus,
    /// The last error while its worktree can't be used, or while putting it away fails. Sonata's words, which name
    /// folders and Git.
    pub problem: Option<String>,
    /// The finished deliveries on it, done or kept, that added commits. A delivery that works on it now is not counted
    /// until its turn ends, though its commits are already there.
    pub deliveries: u32,
    /// The delivery that works on it now, by its title on one line: it holds the turn on this branch and isn't over.
    /// None when no delivery does, as while the one that stopped waits for Keep or Discard.
    pub working: Option<String>,
    /// A delivery of the project holds the turn, was running when the project's branch came, or waits for Keep or
    /// Discard: Start a new branch is refused (§3.10).
    pub busy: bool,
    /// It may offer to open or update its draft pull request (`Engine::branch_publication_view`).
    pub publishable: bool,
    /// What Sonata's last attempt to open or update its pull request did, with the deliveries it lacks counted; None
    /// when it never tried.
    pub publication: Option<BranchPublication>,
}

/// A branch the project left for a new one: how many finished deliveries it holds, and its pull request. Its name is
/// for whoever set up the project, under Details.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EarlierBranch {
    pub id: String,
    pub branch: String,
    /// When Sonata put it away; None while it still does.
    pub retired_at: Option<String>,
    /// The finished deliveries on it, done or kept, that added commits, as `ProjectBranchView::deliveries` counts them.
    pub deliveries: u32,
    /// What Sonata's last attempt to open or update its pull request did; None when it never tried. The pull request
    /// has an address only once one was opened or found.
    pub publication: Option<BranchPublication>,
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
    /// Delivery setup allows draft pull requests, the delivery succeeded, and it has a branch of its own: the card
    /// may offer to open its draft pull request. The engine checks the rest when asked (`publish_delivery`).
    pub publishable: bool,
    /// What Sonata's last attempt to open the delivery's draft pull request did; None when it never tried.
    pub publication: Option<DeliveryPublication>,
    /// The lessons its reviews suggested that wait for the user to keep or discard: those of its own task and of its
    /// parts, in the order the Lessons list shows them. Each is a bot's words, shown quoted under its handle.
    pub lessons: Vec<Lesson>,
    /// The bot whose own test run stood in for the review the task asked to skip: its handle, from the latest review
    /// Sonata skipped. None when no review was skipped.
    pub review_skipped: Option<String>,
    /// The defect its route proved test first (compounding.md §2.4): the test that failed before the fix and passes
    /// after it, as Sonata recorded it when a step whose test passes after the fix passed. None until then.
    pub proof: Option<ProofView>,
    /// Its turn on the project's branch; None for a delivery that never asked for one.
    pub turn: Option<TurnGlance>,
}

/// A delivery's turn on the project's branch, as its card reads it: `held` asks the PM to keep or discard the changes
/// it left there, and `kept` and `discarded` say what the PM chose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TurnGlance {
    pub state: TurnState,
    pub hold: Option<TurnHold>,
    /// `refs/sonata/leftovers/<task>`, when the turn's end saved aside work the delivery left that isn't on the
    /// branch: what it hadn't committed, and the commits of a HEAD a bot left off the branch. Keep doesn't keep it; the
    /// card says so while the turn is held, and names the ref for whoever set up the project, under Details.
    pub leftovers: Option<String>,
    /// A Discard of the held changes began and did not finish (`Store::turn_discarding`): they may already be off the
    /// branch, Keep no longer applies, and later deliveries wait until Discard finishes. False in every other state.
    pub discarding: bool,
}

/// A defect proved test first, as the Overview shows it: the command that runs the test, on one line and cut short,
/// since a bot recorded it, with its quote marks kept so that it reads as the command that ran (the card shows it as
/// code); the commit where the test failed and the one where it passes; and the test's files the fix changed again,
/// each on one line and cut short.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProofView {
    pub command: String,
    pub failed_at: String,
    pub passes_at: String,
    pub changed_test: Vec<String>,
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
    /// The terminal of a bot of the delivery shows a dialog that waits for the user, at `step`, with `round` as for
    /// `Working`. `handle` is that bot; the dialog's own words stay in its terminal and on the task's board card.
    Dialog { step: String, round: Option<RoundView>, handle: String },
    /// A bot of the delivery can't go on: its session needs the user's attention and its terminal isn't running, as
    /// when it failed to start, at `step`, with `round` as for `Working`. `handle` is that bot; the task's chat says it
    /// isn't running and restarts it. A question or a dialog comes first.
    Stuck { step: String, round: Option<RoundView>, handle: String },
    /// The run waits for the user to approve `files` at `step`; `changed` when they changed since the user approved
    /// them, or were removed.
    Approval { step: String, files: Vec<String>, changed: bool },
    /// Every other pause.
    Paused { glance: RunGlance },
    /// The run finished; `verified` counts the approved requirements its last coverage check covered.
    Done { verified: Option<Verified> },
    /// `failed`, `blocked` or `cancelled`.
    Stopped { outcome: String },
    /// The delivery is at a step that runs parts, and the part that runs waits for the user: its bot asked a question,
    /// waits on a dialog or can't go on (`part.now` is `Question`, `Dialog` or `Stuck`), or its run waits (`Approval`
    /// or `Paused`). The user answers on the part's task.
    PartNeedsYou { part: Box<PartNow> },
    /// The delivery was started and waits for its turn on the project's branch. `holder` is the delivery that holds
    /// the turn, or whose changes wait for Keep or Discard; `ahead` counts the deliveries of the project that wait and
    /// asked before it.
    WaitsTurn { holder: Option<Box<WorkItem>>, waits_for: TurnWaitsFor, ahead: u32 },
}

/// Why a delivery waits for its turn (`DeliveryNow::WaitsTurn`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnWaitsFor {
    /// The holder works on the code.
    Working,
    /// The holder waits for the user, as the board says: a question, an approval, a pause, or a part that does.
    NeedsYou,
    /// The holder stopped after changing the code, and its changes wait for the user to keep or discard them.
    KeepOrDiscard,
    /// The holder is over, and Sonata hands the branch on: it tidies the code, or tries again after it failed to.
    Tidying,
    /// No delivery holds the turn, and Sonata can't use the project's branch now: it tries again later.
    Branch,
    /// No delivery holds the turn; older deliveries of the project wait first, or this one is about to start.
    Queue,
}

/// The parts of a delivery: how many succeeded, how many there are, the part that runs, and a part whose run waits
/// for the user.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Parts {
    pub done: u32,
    pub total: u32,
    /// The part whose run is on: started and not ended. A delivery's parts run one at a time.
    pub running: Option<PartNow>,
    pub waiting: Option<RunGlance>,
}

/// A part of a delivery and where it stands.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PartNow {
    /// Its place among the delivery's parts, from 1, in the order its plan gave them; of `total`.
    pub number: u32,
    pub total: u32,
    /// The part's board task, where the user answers its bot.
    pub task: WorkItem,
    /// Where the part's run stands, read as a delivery's own `now` is: `Working`, `ChangesRequested`, `Question`,
    /// `Dialog`, `Stuck`, `Approval` or `Paused`.
    pub now: DeliveryNow,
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
    /// The delivery ended and its copy is still there, until Sonata removes it. No removal of it has failed yet.
    Removing,
    /// The delivery ended and Sonata tried to remove its copy and couldn't, or wouldn't, such as when a submodule in
    /// it holds work Sonata can't save: the copy stays at `path`, as it was, and later passes try again (`tidy_copies`).
    /// `error` is why the last try failed.
    Kept {
        error: String,
        path: String,
    },
    Removed,
    /// The delivery has no copy: it hasn't started, or the project's bots work in the repository itself.
    #[serde(rename = "none")]
    NoCopy,
    /// The delivery on the project's branch is over, and Sonata hands the branch on to the next one.
    HandingOn,
    /// Sonata could not hand the project's branch on after the delivery, so later deliveries wait, and a later pass
    /// tries again. `error` is why the last try failed; `path` is the branch's folder.
    HandOnFailed {
        error: String,
        path: String,
    },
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
