//! The project's Overview, from what Sonata recorded: tasks, workflow runs, their visits, approvals and receipts, the
//! delivery copies' rows, the project's branches and its deliveries' turns on them, and what became of each draft pull
//! request. It runs no Git and reads no state file; the only files it reads are the engine's snapshots of approved
//! files, to count the requirements a check covered (`Engine::verified`).
use std::cmp::Reverse;

use bridge_proto::receipt::{CheckStatus, Verdict};

use super::board::{preview, PREVIEW_MAX};
use super::publication::publishable;
use super::tasks::stamp;
use super::*;
use crate::development::workflow_stage;
use crate::envelope::flat;
use crate::orchestration::Assignment;
use crate::overview::*;
use crate::work_items::WorkItem;
use crate::workflow::{self, gates, run_step};

/// The outcomes of a delivery that ended without its work done.
const STOPPED: [&str; 3] = ["failed", "blocked", "cancelled"];
/// The most characters of a check's name the Overview shows; the bot names it. A file the fix changed again is cut
/// the same.
const CHECK_NAME_MAX: usize = 60;
/// The most characters of a proof's command the Overview shows; the bot recorded it.
const COMMAND_MAX: usize = 120;

/// The lessons bots suggested that wait for the user, by the root task of the task whose review suggested them: a
/// delivery's own, and its parts'. Each list keeps the Lessons list's order.
fn suggested_lessons(lessons: Vec<Lesson>, items: &[WorkItem]) -> HashMap<String, Vec<Lesson>> {
    let parents: HashMap<&str, Option<&str>> = items.iter().map(|w| (w.id.as_str(), w.parent_id.as_deref())).collect();
    // A task's parents end at its root; the bound only guards against a loop in damaged data.
    let root_of = |id: &str| {
        let mut at = id;
        for _ in 0..=items.len() {
            match parents.get(at)? {
                Some(parent) => at = parent,
                None => return Some(at.to_string()),
            }
        }
        None
    };
    let mut by_root: HashMap<String, Vec<Lesson>> = HashMap::new();
    for lesson in lessons.into_iter().filter(|l| l.state == LessonState::Proposed) {
        if let Some(root) = lesson.work_item_id.as_deref().and_then(root_of) {
            by_root.entry(root).or_default().push(lesson);
        }
    }
    by_root
}

/// The workflow a root task runs: as its run's snapshot keeps it once it started, else as the task keeps it.
struct Route {
    workflow_id: Option<String>,
    name: String,
    def: WorkflowDef,
    run: Option<WorkflowRun>,
}

impl Engine {
    /// The project's deliveries, its branch, the earlier Development pack's deliveries, and the tasks that wait for
    /// the user or to start. A delivery is a root task that runs a workflow with a step that takes its bot from a
    /// Delivery role, or a workflow ticked in Delivery setup, or that has a copy of the code or a turn on the
    /// project's branch, which keeps a delivery listed after the settings change.
    pub async fn project_overview(&self) -> Result<ProjectOverview> {
        let items = self.list_work_items().await?;
        let attention = self.attention().await;
        let settings = self.store.delivery_settings()?;
        let ticked = settings.as_ref().map(|s| s.workflows.clone()).unwrap_or_default();
        let copies: HashMap<String, DeliveryWorkspace> =
            self.store.delivery_copy_rows()?.into_iter().map(|c| (c.work_item_id.clone(), c)).collect();
        let mut publications: HashMap<String, DeliveryPublication> =
            self.store.delivery_publications()?.into_iter().map(|p| (p.work_item_id.clone(), p)).collect();
        let mut suggested = suggested_lessons(self.store.lessons()?, &items);
        let line = Line {
            turns: self.store.delivery_turns()?,
            branches: self.store.project_branches()?,
            items: &items,
            settings: settings.as_ref(),
            now: stamp(self.now_utc()),
        };
        let mut deliveries = Vec::new();
        let mut old = Vec::new();
        for (at, root) in items.iter().enumerate().filter(|(_, w)| w.parent_id.is_none()) {
            let Some(route) = self.route_of(root)? else { continue };
            let roles = route.def.steps.iter().any(|s| s.role.is_some());
            let is_ticked = route.workflow_id.as_ref().is_some_and(|id| ticked.contains(id));
            let turn = line.turn_of(&root.id);
            if roles || is_ticked || copies.contains_key(&root.id) || turn.is_some() {
                let copy = copies.get(&root.id);
                let publishable = settings.as_ref().is_some_and(|s| publishable(s, root, route.run.as_ref(), copy));
                let mut delivery = self.delivery(root, route, &items, copy, &line, &attention)?;
                delivery.publishable = publishable;
                delivery.publication = publications.remove(&root.id);
                delivery.lessons = suggested.remove(&root.id).unwrap_or_default();
                deliveries.push((at, delivery));
            } else if workflow_stage(&route.name).is_some() {
                old.push(root);
            }
        }
        deliveries.sort_by_key(|(at, d)| (finished(&d.now), Reverse(*at)));
        let delivered: HashSet<&str> = deliveries.iter().map(|(_, d)| d.task.id.as_str()).collect();
        let earlier = self.earlier(&items, &delivered, &old)?;
        // A delivery that waits for the user only through its part is listed by that part, whose row says why. A
        // delivery whose changes wait for Keep or Discard holds up the later ones, so it waits for the user too.
        let through_part: HashSet<&str> =
            deliveries.iter().filter(|(_, d)| waits_through_part(d)).map(|(_, d)| d.task.id.as_str()).collect();
        let needs_you = items
            .iter()
            .filter(|w| (w.state == "needs_you" && !through_part.contains(w.id.as_str())) || w.turn_held)
            .cloned()
            .collect();
        let waiting = items.iter().filter(|w| w.state == "pending").cloned().collect();
        let deliveries = deliveries.into_iter().map(|(_, d)| d).collect();
        let branch = self.branch_view(&line)?;
        let earlier_branches = self.earlier_branches(&line, branch.as_ref())?;
        Ok(ProjectOverview { deliveries, earlier, needs_you, waiting, branch, earlier_branches })
    }

    /// The project's branch the panel shows: the one being made or ready, else the newest Sonata is putting away. Its
    /// publication is read as the panel's button needs it (`branch_publication_view`), which runs no Git.
    fn branch_view(&self, line: &Line) -> Result<Option<ProjectBranchView>> {
        let current = line.branches.iter().find(|b| matches!(b.status, BranchStatus::Creating | BranchStatus::Ready));
        let retiring = || line.branches.iter().find(|b| b.status == BranchStatus::Retiring);
        let Some(branch) = current.or_else(retiring) else { return Ok(None) };
        let view = self.branch_publication_view(&branch.id)?;
        let problem = match branch.status {
            BranchStatus::Ready | BranchStatus::Retiring => branch.error.clone(),
            _ => None,
        };
        Ok(Some(ProjectBranchView {
            id: branch.id.clone(),
            branch: branch.branch.clone(),
            base_branch: branch.base_branch.clone(),
            path: branch.path.clone(),
            status: branch.status,
            problem,
            deliveries: line.finished_on(&branch.id),
            working: line.working_on(&branch.id).map(|task| flat(&task.title)),
            busy: line.holder().is_some(),
            publishable: view.publishable,
            publication: view.publication,
        }))
    }

    /// The project's branches it left for a new one, the shown one aside: retired, or still being put away. Each that
    /// holds finished deliveries, or whose pull request has an address, newest first; a branch with neither holds
    /// nothing to look for.
    fn earlier_branches(&self, line: &Line, shown: Option<&ProjectBranchView>) -> Result<Vec<EarlierBranch>> {
        let mut publications: HashMap<String, BranchPublication> =
            self.store.branch_publications()?.into_iter().map(|p| (p.branch_id.clone(), p)).collect();
        let left = line.branches.iter().filter(|b| matches!(b.status, BranchStatus::Retiring | BranchStatus::Retired));
        let mut earlier = Vec::new();
        for branch in left.filter(|b| shown.is_none_or(|shown| shown.id != b.id)) {
            let publication = publications.remove(&branch.id);
            let deliveries = line.finished_on(&branch.id);
            if deliveries == 0 && publication.as_ref().is_none_or(|p| p.url.is_none()) {
                continue;
            }
            earlier.push(EarlierBranch {
                id: branch.id.clone(),
                branch: branch.branch.clone(),
                retired_at: branch.retired_at.clone(),
                deliveries,
                publication,
            });
        }
        Ok(earlier)
    }

    /// The sessions that need the user's attention, read once, so that every card reads the same moment.
    async fn attention(&self) -> Attention {
        let live = self.inner.live.lock().await;
        let mut attention = Attention::default();
        for (id, l) in live.iter().filter(|(_, l)| l.status == BotStatus::NeedsAttention) {
            match l.rt {
                Some(_) => attention.dialogs.insert(id.clone()),
                None => attention.stuck.insert(id.clone()),
            };
        }
        attention
    }

    /// The workflow the root task runs; None for a task a bot works on alone, such as a chat or the setup check.
    fn route_of(&self, root: &WorkItem) -> Result<Option<Route>> {
        let run = root.workflow_run_id.as_deref().map(|id| self.store.get_run(id)).transpose()?.flatten();
        let assigned = root.execution.as_ref().and_then(|e| match &e.assignment {
            Assignment::Workflow { workflow_id, name, definition } => Some((workflow_id, name, definition)),
            Assignment::Bot { .. } => None,
        });
        Ok(match (run, assigned) {
            (Some(run), assigned) => Some(Route {
                workflow_id: assigned.map(|(id, ..)| id.clone()).or_else(|| run.workflow_id.clone()),
                name: run.name.clone(),
                def: run.def.clone(),
                run: Some(run),
            }),
            (None, Some((id, name, def))) => {
                Some(Route { workflow_id: Some(id.clone()), name: name.clone(), def: def.clone(), run: None })
            }
            (None, None) => None,
        })
    }

    fn delivery(
        &self,
        root: &WorkItem,
        route: Route,
        items: &[WorkItem],
        copy: Option<&DeliveryWorkspace>,
        line: &Line,
        attention: &Attention,
    ) -> Result<DeliveryGlance> {
        let visits = match &route.run {
            Some(run) => self.store.run_visits(&run.id)?,
            None => Vec::new(),
        };
        let parts = self.parts_of(root, &route.def, &visits, items, attention)?;
        let turn = line.turn_of(&root.id);
        let own = match (self.now_of(root, route.run.as_ref(), &visits, attention)?, turn) {
            (DeliveryNow::NotStarted, Some(turn)) if turn.state == TurnState::Waiting => line.waits(turn),
            (own, _) => own,
        };
        let now = with_parts(own, route.run.as_ref(), &visits, &parts);
        let ended = finished(&now);
        let result = if ended { last_result(&visits) } else { None };
        let failed_before = self.failed_before_of(&route.def, &visits)?;
        let review_skipped = self.review_skipped_of(&visits)?;
        let proof = self.proof_of(&route.def, &visits)?;
        let on = turn.and_then(|turn| line.branch(turn.branch_id.as_deref()?));
        Ok(DeliveryGlance {
            task: root.clone(),
            steps: marks(&route.def, route.run.as_ref(), &visits, ended),
            parts,
            copy: copy_state(copy, turn, on, ended),
            route: route.name,
            now,
            result,
            failed_before,
            publishable: false,
            publication: None,
            lessons: Vec::new(),
            review_skipped,
            proof,
            turn: turn.map(|turn| TurnGlance {
                state: turn.state,
                hold: turn.hold,
                leftovers: turn.leftovers.clone(),
                discarding: turn.state == TurnState::Held && turn.discarded_ref.is_some(),
            }),
        })
    }

    /// Where the delivery stands: from its run's status, the step it is at and what it waits for. A running delivery
    /// whose bot asked the user a question waits for the answer, whatever its step does meanwhile; else one whose
    /// bot's terminal shows a dialog (`Attention::dialogs`) waits for the user to answer it; else one whose bot can't
    /// go on (`Attention::stuck`) waits for the user to look at its task.
    fn now_of(
        &self,
        root: &WorkItem,
        run: Option<&WorkflowRun>,
        visits: &[Visit],
        attention: &Attention,
    ) -> Result<DeliveryNow> {
        let ended = root.outcome.as_deref().filter(|o| STOPPED.contains(o));
        let stopped = |otherwise: &str| DeliveryNow::Stopped { outcome: ended.unwrap_or(otherwise).to_string() };
        let Some(run) = run else {
            return Ok(match root.state.as_str() {
                "finished" if ended.is_none() => DeliveryNow::Done { verified: None },
                "finished" => stopped("failed"),
                _ if root.archived_at.is_some() => stopped("cancelled"),
                _ => DeliveryNow::NotStarted,
            });
        };
        Ok(match run.status {
            RunStatus::Running => {
                let at = run_step(run, visits);
                // A round belongs to the step the run is at; between two steps there is none, and the step that just
                // ended says where the run is.
                let looped = at.and_then(|_| gates::loop_round(run, visits));
                let step = match at {
                    Some(at) => name(at),
                    None => {
                        let last = visits.last().and_then(|v| workflow::step(&run.def, &v.step_id));
                        last.map(name).unwrap_or_default()
                    }
                };
                let round = looped.map(|(review, r)| RoundView { step: name(review), round: r.round, max: r.max });
                if let Some((handle, question)) = self.question_of(root, visits)? {
                    DeliveryNow::Question { step, round, handle, question }
                } else if let Some(handle) = self.bot_among(root, visits, &attention.dialogs)? {
                    DeliveryNow::Dialog { step, round, handle }
                } else if let Some(handle) = self.bot_among(root, visits, &attention.stuck)? {
                    DeliveryNow::Stuck { step, round, handle }
                } else {
                    match looped {
                        Some((review, r)) if at.is_some_and(|at| at.id != review.id) => {
                            DeliveryNow::ChangesRequested { step, round: r.round, max: r.max }
                        }
                        _ => DeliveryNow::Working { step, round },
                    }
                }
            }
            RunStatus::Paused => {
                let glance = self.run_glance(run)?;
                match (&glance.pause, &glance.approval) {
                    (Some(PauseReason::Approval { .. }), Some(asked)) => DeliveryNow::Approval {
                        step: asked.step.clone(),
                        files: asked.artifacts.iter().map(|f| f.name.clone()).collect(),
                        changed: !asked.changed.is_empty() || !asked.removed.is_empty(),
                    },
                    _ => DeliveryNow::Paused { glance },
                }
            }
            RunStatus::Finished if ended.is_some() => stopped("failed"),
            RunStatus::Finished => DeliveryNow::Done { verified: self.verified_of(run, visits)? },
            RunStatus::Stopped => stopped("cancelled"),
        })
    }

    /// The question a bot of the delivery asked the user and no answer has closed yet, from the session's
    /// `waiting_question_id` as the task's board card reads it: the open step's bot first, then any other bot of the
    /// task. Gives the bot's handle and its question on one line, cut as a card cuts a bot's reply, so that no line
    /// of the bot's can pass for a line of the Overview's own.
    fn question_of(&self, root: &WorkItem, visits: &[Visit]) -> Result<Option<(String, String)>> {
        for id in chats_of(root, visits) {
            let Some(session) = self.store.get_session(id)? else { continue };
            let Some(asked) = session.waiting_question_id.as_deref() else { continue };
            let (Some(message), Some(bot)) = (self.store.get_message(asked)?, self.store.get_bot(&session.bot_id)?)
            else {
                continue;
            };
            return Ok(Some((bot.handle, preview(&flat(&message.body), PREVIEW_MAX))));
        }
        Ok(None)
    }

    /// The bot of the delivery whose session is among `sessions` (`Attention`): the open step's bot first, then any
    /// other bot of the task, as for a question. Gives the bot's handle alone: what its terminal shows, a dialog or why
    /// it didn't start, stays in the task's board card and chat, where the user answers it.
    fn bot_among(&self, root: &WorkItem, visits: &[Visit], sessions: &HashSet<String>) -> Result<Option<String>> {
        for id in chats_of(root, visits).filter(|id| sessions.contains(id.as_str())) {
            let Some(session) = self.store.get_session(id)? else { continue };
            let Some(bot) = self.store.get_bot(&session.bot_id)? else { continue };
            return Ok(Some(bot.handle));
        }
        Ok(None)
    }

    /// How many approved requirements the last receipt of a step that must cover them all covered; None when the
    /// route has no such step or it handed in no receipt.
    pub(super) fn verified_of(&self, run: &WorkflowRun, visits: &[Visit]) -> Result<Option<Verified>> {
        let covers = |id: &str| {
            workflow::step(&run.def, id).and_then(|s| s.verdict.as_ref()).is_some_and(|rule| rule.covers_approved)
        };
        let last = visits.iter().rev().filter(|v| covers(&v.step_id)).find_map(|v| v.result_message.as_deref());
        let Some(receipt) =
            last.map(|id| self.store.get_message(id)).transpose()?.flatten().and_then(|m| m.receipts.last().cloned())
        else {
            return Ok(None);
        };
        self.verified(&run.id, &receipt)
    }

    /// The bot whose own test run stood in for the latest review Sonata skipped: who handed in that visit's evidence.
    pub(super) fn review_skipped_of(&self, visits: &[Visit]) -> Result<Option<String>> {
        let skipped = visits.iter().rev().find(|v| gates::skipped(v)).and_then(|v| v.result_message.as_deref());
        let Some(evidence) = skipped.map(|id| self.store.get_message(id)).transpose()?.flatten() else {
            return Ok(None);
        };
        Ok(Some(self.handle_of(&evidence.sender)))
    }

    /// The defect the delivery proved test first: the latest proof Sonata recorded at a step whose test passes after
    /// the fix (`Engine::latest_proof`). The command and the file names come from bots, so each is one line and cut
    /// short. The command keeps its quote marks, so that it reads as the command that ran: the card shows it as code,
    /// not inside quotes of its own.
    fn proof_of(&self, def: &WorkflowDef, visits: &[Visit]) -> Result<Option<ProofView>> {
        let Some(proof) = self.latest_proof(def, visits, Proof::PassesAfter, None)? else { return Ok(None) };
        let Some(passes_at) = proof.passes_at else { return Ok(None) };
        Ok(Some(ProofView {
            command: preview(&flat(&proof.command), COMMAND_MAX),
            failed_at: proof.failed_at,
            passes_at,
            changed_test: proof.changed_again.iter().map(|file| preview(&flat(file), CHECK_NAME_MAX)).collect(),
        }))
    }

    /// The steps that report a verdict whose latest result passed with checks its own receipt calls failed before the
    /// change, which Sonata accepted only on the setup check's record. A name is the bot's: on one line, cut short.
    pub(super) fn failed_before_of(&self, def: &WorkflowDef, visits: &[Visit]) -> Result<Vec<FailedBefore>> {
        let mut found = Vec::new();
        for step in def.steps.iter().filter(|s| gates::reports_verdict(s)) {
            let latest = visits.iter().rev().find(|v| v.step_id == step.id && v.result_message.is_some());
            let Some(visit) = latest.filter(|v| v.verdict == Some(Verdict::Passed)) else { continue };
            let Some(id) = visit.result_message.as_deref() else { continue };
            let receipts = self.store.get_message(id)?.map(|m| m.receipts).unwrap_or_default();
            let own = receipts.into_iter().rev().find(|r| visit.session_id.as_ref() == Some(&r.session_id));
            let Some(receipt) = own else { continue };
            let mut checks = Vec::new();
            for check in receipt.report.checks.iter().filter(|c| c.status == CheckStatus::FailedBefore) {
                let name = preview(&flat(&check.name), CHECK_NAME_MAX);
                if !checks.contains(&name) {
                    checks.push(name);
                }
            }
            if !checks.is_empty() {
                found.push(FailedBefore { step: name(step), checks });
            }
        }
        Ok(found)
    }

    /// The parts the delivery's steps that run parts started: those of the plans their chats made.
    fn parts_of(
        &self,
        root: &WorkItem,
        def: &WorkflowDef,
        visits: &[Visit],
        items: &[WorkItem],
        attention: &Attention,
    ) -> Result<Option<Parts>> {
        let runs_parts = |id: &str| workflow::step(def, id).is_some_and(|s| s.automatic_child_review);
        let chats: HashSet<&str> =
            visits.iter().filter(|v| runs_parts(&v.step_id)).filter_map(|v| v.session_id.as_deref()).collect();
        if chats.is_empty() {
            return Ok(None);
        }
        let below: HashSet<&str> = items
            .iter()
            .filter(|w| w.parent_id.as_deref() == Some(root.id.as_str()))
            .filter_map(|w| w.orchestration_id.as_deref())
            .collect();
        let mut plans = HashSet::new();
        for id in below {
            if chats.contains(self.store.get_orchestration(id)?.session_id.as_str()) {
                plans.insert(id);
            }
        }
        let parts: Vec<&WorkItem> =
            items.iter().filter(|w| w.orchestration_id.as_deref().is_some_and(|id| plans.contains(id))).collect();
        if parts.is_empty() {
            return Ok(None);
        }
        let total = parts.len() as u32;
        Ok(Some(Parts {
            done: parts.iter().filter(|w| w.outcome.as_deref() == Some("succeeded")).count() as u32,
            total,
            running: self.running_part(&parts, total, attention)?,
            waiting: parts.iter().find_map(|w| w.waiting.clone()),
        }))
    }

    /// The first of `parts`, in plan order, whose workflow run is on, and where it stands: read from its own run as a
    /// delivery's own `now` is (`now_of`), its bot's question, dialog and failed start included.
    fn running_part(&self, parts: &[&WorkItem], total: u32, attention: &Attention) -> Result<Option<PartNow>> {
        for (at, part) in parts.iter().enumerate() {
            let Some(id) = part.workflow_run_id.as_deref() else { continue };
            let Some(run) = self.store.get_run(id)? else { continue };
            if !matches!(run.status, RunStatus::Running | RunStatus::Paused) {
                continue;
            }
            let now = self.now_of(part, Some(&run), &self.store.run_visits(&run.id)?, attention)?;
            return Ok(Some(PartNow { number: at as u32 + 1, total, task: (*part).clone(), now }));
        }
        Ok(None)
    }

    /// The earlier Development pack's deliveries that aren't deliveries now: the work a coordinator registered, and
    /// the root tasks `old` that ran one of its workflows. Newest first.
    fn earlier(
        &self,
        items: &[WorkItem],
        delivered: &HashSet<&str>,
        old: &[&WorkItem],
    ) -> Result<Vec<EarlierDelivery>> {
        let mut earlier: Vec<(usize, EarlierDelivery)> = Vec::new();
        let mut add = |root_id: &str, title: String, ids: &[String]| {
            let Some((at, root)) = items.iter().enumerate().find(|(_, w)| w.id == root_id) else { return };
            if delivered.contains(root_id) || earlier.iter().any(|(_, e)| e.root_task_id == root_id) {
                return;
            }
            let delivery =
                EarlierDelivery { title, root_task_id: root.id.clone(), tasks: tasks_under(items, root, ids) };
            earlier.push((at, delivery));
        };
        for link in self.store.delivery_links()? {
            add(&link.root_task_id, link.title, &link.task_ids);
        }
        for root in old {
            add(&root.id, root.title.clone(), &[]);
        }
        earlier.sort_by_key(|(at, _)| Reverse(*at));
        Ok(earlier.into_iter().map(|(_, e)| e).collect())
    }
}

/// The project's line of deliveries on its branch, read once: every turn, in the order they were asked for, the
/// project's branches, newest first, its tasks as the board sees them, Delivery setup, and the moment it was read.
struct Line<'a> {
    turns: Vec<DeliveryTurn>,
    branches: Vec<ProjectBranch>,
    items: &'a [WorkItem],
    settings: Option<&'a DeliverySettings>,
    now: String,
}

impl Line<'_> {
    fn turn_of(&self, task: &str) -> Option<&DeliveryTurn> {
        self.turns.iter().find(|turn| turn.work_item_id == task)
    }

    fn branch(&self, id: &str) -> Option<&ProjectBranch> {
        self.branches.iter().find(|branch| branch.id == id)
    }

    fn item(&self, id: &str) -> Option<&WorkItem> {
        self.items.iter().find(|item| item.id == id)
    }

    /// The delivery the line waits for, as `take_turn` finds it: one that holds the turn or is held, the oldest
    /// first, else one that was running when the project's branch came.
    fn holder(&self) -> Option<&DeliveryTurn> {
        let holds =
            |turn: &&DeliveryTurn| matches!(turn.state, TurnState::Holding | TurnState::Held | TurnState::Adopted);
        self.turns
            .iter()
            .filter(holds)
            .min_by_key(|turn| (turn.state == TurnState::Adopted, &turn.asked_at, &turn.work_item_id))
    }

    /// How many finished deliveries the project's branch `branch` holds: its turns that ended done or kept with
    /// commits.
    fn finished_on(&self, branch: &str) -> u32 {
        let added = |turn: &&DeliveryTurn| {
            turn.branch_id.as_deref() == Some(branch)
                && matches!(turn.state, TurnState::Done | TurnState::Kept)
                && turn.commits.is_some_and(|commits| commits > 0)
        };
        u32::try_from(self.turns.iter().filter(added).count()).unwrap_or(u32::MAX)
    }

    /// The delivery that works on the project's branch `branch` now: its turn holds the branch, and it isn't over, so
    /// its commits are there before its turn ends and it is counted (`finished_on`).
    fn working_on(&self, branch: &str) -> Option<&WorkItem> {
        let holds = |turn: &&DeliveryTurn| {
            turn.state == TurnState::Holding && turn.branch_id.as_deref() == Some(branch) && turn.error.is_none()
        };
        let task = self.turns.iter().filter(holds).find_map(|turn| self.item(&turn.work_item_id))?;
        (!over(task)).then_some(task)
    }

    /// Where the delivery whose turn `turn` waits stands in the line: whom it waits for and why, and how many
    /// deliveries that still wait to start asked before it (`take_turn`).
    fn waits(&self, turn: &DeliveryTurn) -> DeliveryNow {
        let before = |other: &&DeliveryTurn| {
            other.state == TurnState::Waiting
                && (&other.asked_at, &other.work_item_id) < (&turn.asked_at, &turn.work_item_id)
                && self.item(&other.work_item_id).is_some_and(|item| item.state == "pending")
        };
        let ahead = u32::try_from(self.turns.iter().filter(before).count()).unwrap_or(u32::MAX);
        let Some(holder) = self.holder() else {
            let waits_for = if self.branch_unusable() { TurnWaitsFor::Branch } else { TurnWaitsFor::Queue };
            return DeliveryNow::WaitsTurn { holder: None, waits_for, ahead };
        };
        let task = self.item(&holder.work_item_id);
        let over = task.is_none_or(over);
        let waits_for = match holder.state {
            TurnState::Held => TurnWaitsFor::KeepOrDiscard,
            _ if holder.error.is_some() || over => TurnWaitsFor::Tidying,
            _ if task.is_some_and(|task| task.state == "needs_you") => TurnWaitsFor::NeedsYou,
            _ => TurnWaitsFor::Working,
        };
        DeliveryNow::WaitsTurn { holder: task.cloned().map(Box::new), waits_for, ahead }
    }

    /// With copies on, no delivery takes the turn now on the project's branch: it is being made with no turn on it,
    /// or its worktree can't be used before its `retry_at` (`take_turn`).
    fn branch_unusable(&self) -> bool {
        let Some(settings) = self.settings.filter(|settings| settings.separate_copies) else { return false };
        let current = self.branches.iter().find(|b| matches!(b.status, BranchStatus::Creating | BranchStatus::Ready));
        current.is_some_and(|branch| match branch.status {
            BranchStatus::Creating => true,
            _ => {
                branch.repository == settings.repository
                    && branch.base_branch == settings.base_branch
                    && branch.retry_at.as_deref().is_some_and(|at| at > self.now.as_str())
            }
        })
    }
}

/// The delivery's task is over, in the board's states: finished, or archived, which reads `done`. A task whose run,
/// bot or part waits for the user reads `needs_you`, and is not over.
fn over(task: &WorkItem) -> bool {
    matches!(task.state.as_str(), "finished" | "done")
}

/// The sessions that need the user's attention (`BotStatus::NeedsAttention`): `dialogs`, whose terminal runs and
/// shows a dialog, as `answer_dialog` takes them; and `stuck`, whose terminal isn't running, as when it failed to
/// start: the chat says so and restarts it.
#[derive(Default)]
struct Attention {
    dialogs: HashSet<String>,
    stuck: HashSet<String>,
}

fn name(step: &Step) -> String {
    step.name.trim().to_string()
}

/// The chats of a delivery's bots, as its task's board card reads them: the open step's first, then the task's.
fn chats_of<'a>(root: &'a WorkItem, visits: &'a [Visit]) -> impl Iterator<Item = &'a String> {
    let step = visits.iter().rev().find(|v| v.ended_at.is_none()).and_then(|v| v.session_id.as_ref());
    step.into_iter().chain(&root.session_ids)
}

fn finished(now: &DeliveryNow) -> bool {
    matches!(now, DeliveryNow::Done { .. } | DeliveryNow::Stopped { .. })
}

/// Where the delivery stands with its parts. A step that runs parts works for as long as they run, so while the
/// delivery's own bots wait for nothing from the user, the part that runs and waits for the user makes the delivery
/// wait for the user on that part: its bot's question or dialog, its bot that can't go on, its approval or its pause.
fn with_parts(own: DeliveryNow, run: Option<&WorkflowRun>, visits: &[Visit], parts: &Option<Parts>) -> DeliveryNow {
    let at_parts = run.and_then(|run| run_step(run, visits)).is_some_and(|step| step.automatic_child_review);
    let working = matches!(own, DeliveryNow::Working { .. } | DeliveryNow::ChangesRequested { .. });
    let part = parts.as_ref().and_then(|p| p.running.as_ref()).filter(|part| {
        matches!(
            part.now,
            DeliveryNow::Question { .. }
                | DeliveryNow::Dialog { .. }
                | DeliveryNow::Stuck { .. }
                | DeliveryNow::Approval { .. }
                | DeliveryNow::Paused { .. }
        )
    });
    match part {
        Some(part) if at_parts && working => DeliveryNow::PartNeedsYou { part: Box::new(part.clone()) },
        _ => own,
    }
}

/// Whether the delivery waits for the user only through the part that runs: the board then says the part needs the
/// user, and the delivery's task with it, while the delivery's own bots and run wait for nothing from the user. A
/// delivery whose own bot asks, waits on a dialog or can't go on (`Question`, `Dialog`, `Stuck`) waits for the user
/// itself, so it is listed too.
fn waits_through_part(delivery: &DeliveryGlance) -> bool {
    let own = matches!(
        delivery.now,
        DeliveryNow::Working { .. } | DeliveryNow::ChangesRequested { .. } | DeliveryNow::PartNeedsYou { .. }
    );
    let running = delivery.parts.as_ref().and_then(|p| p.running.as_ref());
    own && running.is_some_and(|part| part.task.state == "needs_you")
}

/// The route's steps in definition order: the step the run is at (or stopped at) is current, the steps before it
/// that the run visited are done, and the rest are ahead. Once the run finished, every step it visited is done. A
/// delivery that has `ended` works on no step, so the step its run stopped at is marked stopped, not current.
fn marks(def: &WorkflowDef, run: Option<&WorkflowRun>, visits: &[Visit], ended: bool) -> Vec<StepMark> {
    let current = run.and_then(|run| match run.status {
        RunStatus::Running | RunStatus::Paused => run_step(run, visits).map(|s| s.id.clone()),
        RunStatus::Stopped => visits.last().map(|v| v.step_id.clone()),
        RunStatus::Finished => None,
    });
    let at = current.and_then(|id| def.steps.iter().position(|s| s.id == id));
    let steps = def.steps.iter().enumerate();
    steps
        .map(|(i, step)| {
            let visited = visits.iter().any(|v| v.step_id == step.id);
            let state = match at {
                Some(at) if i == at && ended => MarkState::Stopped,
                Some(at) if i == at => MarkState::Current,
                Some(at) if i < at && visited => MarkState::Done,
                None if visited => MarkState::Done,
                _ => MarkState::Ahead,
            };
            StepMark { name: name(step), state }
        })
        .collect()
}

/// The last result a step of the run handed in, and its chat.
fn last_result(visits: &[Visit]) -> Option<ResultRef> {
    visits
        .iter()
        .rev()
        .find_map(|v| Some(ResultRef { message_id: v.result_message.clone()?, session_id: v.session_id.clone()? }))
}

/// The delivery's copy as its row says. Sonata removes the copy of a delivery that has `ended` (`tidy_copies`), but
/// not while a bot of it is still starting: until then the copy reads as being removed, not as ready for work. A
/// ready row's error is the last removal's, which failed or kept the copy on purpose, so once one is recorded the copy
/// reads as kept, with that error and its folder, while later passes try again. A delivery with no copy of its own
/// reads its `turn` on the project's branch `on` (`turn_copy`).
fn copy_state(
    copy: Option<&DeliveryWorkspace>,
    turn: Option<&DeliveryTurn>,
    on: Option<&ProjectBranch>,
    ended: bool,
) -> CopyState {
    let Some(copy) = copy else {
        return turn.map_or(CopyState::NoCopy, |turn| turn_copy(turn, on, ended));
    };
    match copy.status {
        WorkspaceStatus::Creating => CopyState::Preparing,
        WorkspaceStatus::Ready if ended => match &copy.error {
            Some(error) => CopyState::Kept { error: error.clone(), path: copy.path.clone() },
            None => CopyState::Removing,
        },
        WorkspaceStatus::Ready => CopyState::Ready,
        WorkspaceStatus::Removed => CopyState::Removed,
        WorkspaceStatus::Failed => CopyState::Failed { error: copy.error.clone().unwrap_or_default() },
    }
}

/// The project's branch as a delivery's card reads it from the delivery's `turn` on it, `on` (§6.1): being made, then
/// ready while the delivery works, then handed on once it has `ended`, or failing to be with the last error and the
/// branch's folder, while a later pass tries again. A turn that waits, works in the repository with copies off, or is
/// over shows nothing, and a branch that could not be made for it says so.
fn turn_copy(turn: &DeliveryTurn, on: Option<&ProjectBranch>, ended: bool) -> CopyState {
    match turn.state {
        TurnState::Holding => match (on, &turn.error) {
            (_, Some(error)) => CopyState::HandOnFailed {
                error: error.clone(),
                path: on.map(|branch| branch.path.clone()).unwrap_or_default(),
            },
            (Some(_), None) if ended => CopyState::HandingOn,
            (Some(branch), None) => match branch.status {
                BranchStatus::Creating => CopyState::Preparing,
                BranchStatus::Ready => CopyState::Ready,
                _ => CopyState::NoCopy,
            },
            (None, None) => CopyState::NoCopy,
        },
        TurnState::Failed => CopyState::Failed { error: turn.error.clone().unwrap_or_default() },
        TurnState::Waiting => CopyState::NoCopy,
        TurnState::Adopted | TurnState::Held | TurnState::Done | TurnState::Kept | TurnState::Discarded => {
            CopyState::Removed
        }
    }
}

/// The root first, then every task below it and below the tasks `ids`, in the board's order.
fn tasks_under(items: &[WorkItem], root: &WorkItem, ids: &[String]) -> Vec<WorkItem> {
    let mut within: HashSet<&str> = ids.iter().map(String::as_str).chain([root.id.as_str()]).collect();
    loop {
        let before = within.len();
        for item in items {
            if item.parent_id.as_deref().is_some_and(|parent| within.contains(parent)) {
                within.insert(&item.id);
            }
        }
        if within.len() == before {
            break;
        }
    }
    let rest = items.iter().filter(|w| w.id != root.id && within.contains(w.id.as_str()));
    std::iter::once(root).chain(rest).cloned().collect()
}
