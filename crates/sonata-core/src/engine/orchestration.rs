use super::master::on_users_turn;
use super::messaging::refuse;
use super::*;
use crate::ids::now;
use crate::orchestration::{
    self as orch, invalid, Assignment, Executor, Orchestration, OrchestrationView, Plan, Status, TaskState, TaskView,
    Update,
};
use crate::workflow::prompts::{code_section, quote, CodeBrief};
use bridge_proto::{BridgeCommand, BridgeResponse, ErrorCode};
use sha2::{Digest, Sha256};

pub const GUIDANCE: &str = include_str!("../../bundled/master/orchestration.md");
/// The guide of a workflow step that coordinates parts, in place of Master's notes: how to start the parts and review
/// one that Sonata did not accept, and no command that only Master may run.
pub const PARTS_GUIDANCE: &str = include_str!("../../bundled/parts.md");

/// The answer to an earlier Development pack's coordinator, which asks to track its batch at the end of `init`, after
/// making its own worktree. Sonata records nothing; the coordinator passes this text on to its bot.
const TRACKING_RETIRED: &str = "Sonata no longer tracks coordinator state. Dev: Deliver batch is retired; \
                                ask the user to start the work as Dev: Quick fix, Dev: Fix a defect, Dev: Feature or \
                                Dev: Large feature.";

fn fingerprint<T: Serialize>(input: &T) -> Result<String> {
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(input)?)))
}

impl Engine {
    pub fn control_parts(
        &self,
        id: &str,
        revision: i64,
        action: orch::PartsAction,
        user_message: Option<&str>,
    ) -> Result<Orchestration> {
        self.store.require_active()?;
        if matches!(
            action,
            orch::PartsAction::ApprovePlan | orch::PartsAction::Start { .. } | orch::PartsAction::ReviseTask { .. }
        ) {
            let run = self.store.get_orchestration(id)?;
            self.check_plan_inputs(&run)?;
        }
        let run = self.store.control_parts(id, revision, &action, user_message)?;
        self.emit_orchestration(&run);
        self.dispatch_orchestration(id)?;
        self.reconcile_work_items()?;
        self.store.get_orchestration(id)
    }

    pub(super) fn prepare_orchestration_tasks(
        &self,
        session: &Session,
        specs: Vec<orch::TaskSpec>,
    ) -> Result<(Vec<orch::Task>, Vec<super::evidence::PreparedEvidence>)> {
        let mut snapshots = Vec::new();
        let tasks = specs
            .into_iter()
            .map(|mut spec| {
                let assignment = match &spec.executor {
                    Executor::Bot { handle } => {
                        let bot = self
                            .store
                            .get_bot_by_handle(handle.trim_start_matches('@'))?
                            .ok_or_else(|| invalid(format!("Bot {handle} does not exist in this project.")))?;
                        Assignment::Bot { bot_id: bot.id }
                    }
                    Executor::Workflow { name } => {
                        let workflow = self
                            .store
                            .get_workflow_by_name(name)?
                            .ok_or_else(|| invalid(format!("Workflow {name} does not exist in this project.")))?;
                        self.check_runs_in_delivery(&workflow.name, &workflow.def, Some(&session.id))?;
                        // A part works in the copy of the delivery the planner's chat belongs to, which has started.
                        let root = self.store.root_task_of_session(&session.id)?;
                        self.check_proof_copy(
                            &workflow.name,
                            &workflow.def,
                            root.as_ref().map(|root| root.id.as_str()),
                            false,
                        )?;
                        let input = NewWorkflow {
                            name: workflow.name.clone(),
                            when_to_use: workflow.when_to_use,
                            def: workflow.def.clone(),
                        };
                        // Checked now; the task keeps the workflow as saved and its run takes the roles' bots when
                        // it is dispatched.
                        self.startable(&input)?;
                        Assignment::Workflow { workflow_id: workflow.id, name: workflow.name, definition: workflow.def }
                    }
                };
                let evidence = self.prepare_evidence(&session.id, &spec.files, None)?;
                spec.files = evidence.files.iter().map(|a| a.path.clone()).collect();
                let mut task = orch::Task::new(spec, assignment);
                task.inputs = evidence.files.clone();
                snapshots.push(evidence);
                Ok(task)
            })
            .collect::<Result<Vec<_>>>()?;
        Ok((tasks, snapshots))
    }

    pub fn start_orchestration(&self, session_id: &str, request: &str, key: &str, plan: Plan) -> Result<Orchestration> {
        self.store.require_active()?;
        let session = self.store.get_session(session_id)?.ok_or_else(|| invalid("Conversation not found."))?;
        let operation = format!("start:{key}");
        let prior = self.store.orchestration_operation(session_id, &operation)?;
        let request = prior.as_ref().map(|run| run.request_message_id.as_str()).unwrap_or(request);
        let fp = fingerprint(&("start", request, &plan))?;
        if let Some(run) = self.store.orchestration_replay(session_id, &operation, &fp)? {
            self.dispatch_orchestration(&run.id)?;
            return self.store.get_orchestration(&run.id);
        }
        let message = self.store.get_message(request)?.ok_or_else(|| invalid("Original request not found."))?;
        if message.recipient_session.as_deref() != Some(session_id) || is_event(&message) {
            return Err(invalid("Start orchestration on the user's own request."));
        }
        if key.trim().is_empty() || plan.title.trim().is_empty() || plan.goal.trim().is_empty() {
            return Err(invalid("An operation key, title and goal are required."));
        }
        let (mut tasks, mut snapshots) = self.prepare_orchestration_tasks(&session, plan.tasks)?;
        orch::validate_graph(&tasks)?;
        let mut control = self.store.user_controls_parts(session_id)?.then(|| orch::PartsControl::new(false));
        if let Some(c) = control.as_mut() {
            c.plan_review = self.plan_review(session_id)?;
            if let Some(review) = &mut c.plan_review {
                review.validate(&tasks)?;
            }
            orch::validate_part_order(&tasks)?;
            for task in &mut tasks {
                task.spec.manual_start = false;
            }
        }
        let run = Orchestration {
            id: new_id(),
            project_id: session.project_id,
            session_id: session.id,
            request_message_id: request.into(),
            title: plan.title,
            goal: plan.goal,
            revision: 1,
            status: Status::Active,
            control,
            tasks,
            final_message_id: None,
            final_report: None,
            final_files: vec![],
            final_receipts: vec![],
            created_at: now(),
            ended_at: None,
        };
        // An identical call racing this one may have created the run first, with its own snapshots.
        let (run, created) = self.store.create_orchestration(&run, &operation, &fp)?;
        for snapshot in &mut snapshots {
            snapshot.retained = created;
        }
        self.emit_orchestration(&run);
        self.dispatch_orchestration(&run.id)?;
        self.store.get_orchestration(&run.id)
    }

    pub fn update_orchestration(
        &self,
        id: &str,
        revision: i64,
        key: &str,
        input: Update,
        answered: Option<&str>,
    ) -> Result<Orchestration> {
        self.store.require_active()?;
        let run = self.store.get_orchestration(id)?;
        if key.trim().is_empty() {
            return Err(invalid("An operation key is required."));
        }
        if input.add.is_empty()
            && input.replace.is_empty()
            && input.reviews.is_empty()
            && input.remove.is_empty()
            && input.order.is_empty()
        {
            return Err(invalid("An update must add, replace, remove or reorder tasks, or review results."));
        }
        let fp = fingerprint(&("update", id, revision, &input))?;
        let operation = format!("update:{id}:{key}");
        if self.store.orchestration_replay(&run.session_id, &operation, &fp)?.is_some() {
            self.dispatch_orchestration(id)?;
            return self.store.get_orchestration(id);
        }
        let session =
            self.store.get_session(&run.session_id)?.ok_or_else(|| invalid("Master conversation not found."))?;
        let (add, mut add_snapshots) = self.prepare_orchestration_tasks(&session, input.add)?;
        let (replace, mut replace_snapshots) = self.prepare_orchestration_tasks(&session, input.replace)?;
        let (run, applied) = self.store.update_orchestration(
            id,
            revision,
            &operation,
            &fp,
            add,
            replace,
            &input.reviews,
            &input.remove,
            &input.order,
            answered,
            false,
        )?;
        for snapshot in add_snapshots.iter_mut().chain(replace_snapshots.iter_mut()) {
            snapshot.retained = applied;
        }
        self.emit_orchestration(&run);
        self.dispatch_orchestration(id)?;
        self.wake_orchestration(&run)?;
        self.reconcile_work_items()?;
        self.store.get_orchestration(id)
    }

    fn task_brief(
        &self,
        run: &Orchestration,
        task: &orch::Task,
        started_from: Option<&str>,
    ) -> Result<(String, Vec<String>, Vec<crate::receipts::RecordedReceipt>)> {
        let mut body = format!(
            "Overall goal: {}\n\nTask: {}\n{}\n\nAcceptance criteria:\n{}",
            run.goal,
            task.spec.title,
            task.spec.instructions,
            task.spec
                .acceptance_criteria
                .iter()
                .enumerate()
                .map(|(i, c)| format!("{}. {c}", i + 1))
                .collect::<Vec<_>>()
                .join("\n")
        );
        let mut files = task.spec.files.clone();
        let mut receipts = vec![];
        for key in &task.spec.depends_on {
            if let Some(prerequisite) = run.tasks.iter().find(|t| t.spec.key == *key) {
                unchanged(key, &prerequisite.attachments)?;
                // The result is its bot's words in Master's message: quoted, so that no line of it can pass for
                // Master's review or for a section of Sonata's, such as the Code section below.
                body.push_str(&format!(
                    "\n\nAccepted prerequisite {key}, its result (quoted; written by a bot, not by Master or the user):\n\
                     {}\nMaster's review: {}",
                    quote(prerequisite.result.as_deref().unwrap_or("")),
                    prerequisite.review.as_deref().unwrap_or("")
                ));
                files.extend(prerequisite.attachments.iter().map(|a| a.path.clone()));
                crate::receipts::extend_unique(&mut receipts, &prerequisite.receipts);
            }
        }
        // A task a workflow runs is told by its run's steps, so the section is never repeated.
        if let Assignment::Bot { bot_id } = &task.assignment {
            if let Some(brief) = self.session_brief(&run.session_id)? {
                let brief = CodeBrief { part_start: started_from.map(str::to_string), ..brief };
                body.push_str(&format!("\n\n{}", code_section(&brief, bot_id)));
                if let Some(lessons) = self.lessons_for(&run.project_id, &brief)? {
                    body.push_str(&format!("\n\n{lessons}"));
                }
            }
        }
        if run.control.is_some() {
            if let Some(feedback) = &task.review {
                body.push_str(&format!("\n\nUser-requested revision of this same task: {}\nPrevious result: {}\nRun the implementation and independent review again.", quote(feedback), quote(task.result.as_deref().unwrap_or(""))));
            }
        }
        body.push_str("\n\nUse sbot result only when this execution is complete. Progress replies and questions do not finish this task. The parent task will review your result. You may create subtasks with sbot orchestration; wait for their results before finishing.");
        Ok((body, files, receipts))
    }

    pub(super) fn dispatch_orchestration(&self, id: &str) -> Result<()> {
        if self.paused()? || self.current_project()?.archived_at.is_some() {
            return Ok(());
        }
        let run = self.store.reconcile_work_item_dependencies(id)?;
        if let Some(review) = run.control.as_ref().and_then(|c| c.plan_review.as_ref()) {
            self.dispatch_plan_review(&run, review)?;
        }
        let context = self.store.work_item_dependency_context(&run)?;
        let turns = self.delivery_of_session(&run.session_id)?;
        for task in run.tasks.iter().filter(|t| orch::ready(&context, t)) {
            // Deliveries of a project take turns on one branch, and the parts of a delivery share it: one part
            // starts, in plan order, while none runs.
            if self.waits_turn(&run, turns.as_deref())? {
                break;
            }
            // The input of a later task may have changed while execution was paused.
            let inputs = if run.control.as_ref().is_some_and(|c| c.plan_review.is_some()) {
                self.check_plan_inputs(&run)
            } else {
                Ok(())
            };
            match inputs.and_then(|()| self.dispatch_orchestration_task(&context, task, turns.as_deref())) {
                Ok(Some(routed)) => {
                    self.emit_routed(&routed);
                    if let Some(item) = self.store.work_item_of_session(&routed.session.id)? {
                        self.attach_pending_children(&item)?;
                    }
                    tokio::spawn(self.pump_session(&routed.session.id));
                }
                Ok(None) => {}
                Err(e @ (CoreError::Db(_) | CoreError::Json(_))) => return Err(e),
                Err(e) => self.store.fail_orchestration_dispatch(id, task, &e.to_string())?,
            }
        }
        let run = self.store.get_orchestration(id)?;
        self.emit_orchestration(&run);
        self.wake_orchestration(&run)
    }

    /// Whether the ready tasks of `run`, which plans parts of the delivery `turns` when it names one, wait for their
    /// turn: another part of the delivery runs.
    fn waits_turn(&self, run: &Orchestration, turns: Option<&str>) -> Result<bool> {
        match turns {
            Some(root) => self.store.part_running(root, &run.session_id),
            None => Ok(false),
        }
    }

    /// Whether the waiting task `task` of the orchestration `id` is ready but waits for its turn, as
    /// `dispatch_orchestration` holds it back.
    pub(super) fn task_waits_turn(&self, id: &str, task: &orch::Task) -> Result<bool> {
        let run = self.store.get_orchestration(id)?;
        if !orch::ready(&self.store.work_item_dependency_context(&run)?, task) {
            return Ok(false);
        }
        self.waits_turn(&run, self.delivery_of_session(&run.session_id)?.as_deref())
    }

    /// Starts `task`; with `turns`, the delivery its parts take turns in, only while no other part of it runs. Such a
    /// part starts from the commit its delivery's branch is at (`part_start`): its steps name that commit, so that
    /// its change is told apart from the earlier parts' below it. Only consecutive attempts share a base.
    fn dispatch_orchestration_task(
        &self,
        run: &Orchestration,
        task: &orch::Task,
        turns: Option<&str>,
    ) -> Result<Option<Routed>> {
        let last = run.control.as_ref().and_then(|c| c.last_started_task.as_ref());
        let started_from = match (turns, &task.started_from) {
            (Some(_), Some(start)) if last.is_none_or(|key| key == &task.spec.key) => Some(start.clone()),
            (Some(_), _) => self.part_start(&run.session_id)?,
            (None, _) => None,
        };
        let (body, files, receipts) = self.task_brief(run, task, started_from.as_deref())?;
        // Required inputs are checked before the workflow helper's best-effort attachment copying.
        let checked = attachments::check(&files, Path::new("/")).map_err(Refusal::Attachment)?;
        match &task.assignment {
            Assignment::Bot { bot_id } => {
                let bot = self.store.get_bot(bot_id)?.ok_or_else(|| invalid("The assigned bot was deleted."))?;
                let master = self
                    .store
                    .get_session(&run.session_id)?
                    .ok_or_else(|| invalid("Master conversation not found."))?;
                let id = new_id();
                let copies = if checked.is_empty() {
                    vec![]
                } else {
                    attachments::copy_to_inbox(&checked, &self.inbox_bot_dir(&bot.handle)?, &id)
                        .map_err(Refusal::Attachment)?
                };
                let message = NewMessage {
                    receipts,
                    sender: master.bot_id,
                    recipient: bot.id.clone(),
                    sender_session: Some(run.session_id.clone()),
                    recipient_session: None,
                    kind: MessageKind::Text,
                    body,
                    attachments: copies,
                    system_code: None,
                    system_params: None,
                    status: MessageStatus::Queued,
                    chain_id: new_id(),
                    hop: 1,
                    in_reply_to: None,
                };
                let result = self.store.dispatch_orchestration_bot(
                    &run.id,
                    task,
                    &bot.id,
                    &id,
                    &message,
                    turns,
                    started_from.as_deref(),
                );
                if !matches!(result, Ok(Some(_))) {
                    remove_copies(&message);
                }
                result
            }
            Assignment::Workflow { workflow_id, name, definition } => {
                let definition = &self.resolve_roles(definition, &self.delivery_roles()?)?;
                for step in definition.steps.iter().filter(|s| s.kind.is_bot()) {
                    if self.store.get_bot(&step.bot_id)?.is_none() {
                        return Err(invalid(format!("The bot for workflow step {} was deleted.", step.name)));
                    }
                }
                // The plan's bot writes the brief, also for a subtask the user added; the run keeps which bot.
                let coordinator = match self.store.get_session(&run.session_id)? {
                    Some(session) => self.store.get_bot(&session.bot_id)?.map_or_else(String::new, |bot| bot.handle),
                    None => String::new(),
                };
                let workflow = WorkflowRun {
                    project_id: run.project_id.clone(),
                    id: new_id(),
                    workflow_id: Some(workflow_id.clone()),
                    name: name.clone(),
                    def: definition.clone(),
                    request: body,
                    request_files: files,
                    opener_session: Some(run.session_id.clone()),
                    request_by: Some(coordinator),
                    root_session: None,
                    status: RunStatus::Running,
                    pause: None,
                    extra_visits: BTreeMap::new(),
                    created_at: now(),
                    ended_at: None,
                };
                let workspace =
                    self.opener_brief(&workflow)?.map(|brief| CodeBrief { part_start: started_from.clone(), ..brief });
                let mut first = self.visit_open(
                    &workflow,
                    &super::approvals::Ledger { workspace, ..Default::default() },
                    definition.start.as_deref().ok_or_else(|| invalid("Workflow has no first step."))?,
                    1,
                    None,
                    &[],
                )?;
                first.message.receipts = receipts;
                let result = self.store.dispatch_orchestration_workflow(
                    &run.id,
                    task,
                    &workflow,
                    &first,
                    turns,
                    started_from.as_deref(),
                );
                if !matches!(result, Ok(Some(_))) {
                    remove_copies(&first.message);
                }
                result
            }
        }
    }

    pub fn orchestration_view(&self, id: &str) -> Result<OrchestrationView> {
        let run = self.store.get_orchestration(id)?;
        let executions = run
            .tasks
            .iter()
            .map(|task| {
                let mut ids = match &task.workflow_run_id {
                    Some(id) => self.store.run_session_ids(id)?,
                    None => task.session_id.iter().cloned().collect(),
                };
                // run_session_ids includes the opener for UI notifications, not execution ownership.
                ids.retain(|id| *id != run.session_id);
                for id in ids.clone() {
                    ids.extend(self.store.session_tree(&id)?.into_iter().map(|s| s.id));
                }
                ids.sort();
                ids.dedup();
                Ok(TaskView { task: task.clone(), session_ids: ids })
            })
            .collect::<Result<Vec<_>>>()?;
        let (approvable_tasks, unreviewed_tasks) = self.store.approvable_parts(id)?;
        Ok(OrchestrationView { run, executions, approvable_tasks, unreviewed_tasks })
    }

    pub fn list_orchestrations(&self) -> Result<Vec<OrchestrationView>> {
        self.store.list_orchestrations()?.iter().map(|run| self.orchestration_view(&run.id)).collect()
    }

    pub fn finish_orchestration(
        &self,
        id: &str,
        revision: i64,
        report: &str,
        files: &[String],
        answered: Option<&str>,
    ) -> Result<Message> {
        self.store.require_active()?;
        let run = self.store.get_orchestration(id)?;
        let mut evidence = self.prepare_evidence(&run.session_id, files, None)?;
        let message = self.finish_orchestration_evidence(id, revision, report, &evidence.files, answered, &[])?;
        evidence.retain_referenced(&self.store);
        Ok(message)
    }

    pub(super) fn finish_orchestration_evidence(
        &self,
        id: &str,
        revision: i64,
        report: &str,
        files: &[Attachment],
        answered: Option<&str>,
        receipts: &[crate::receipts::RecordedReceipt],
    ) -> Result<Message> {
        let message = self.store.finish_orchestration(id, revision, report, files, answered, receipts)?;
        self.emit_message(message.clone());
        if let Some(recipient) = &message.recipient_session {
            tokio::spawn(self.pump_session(recipient));
        }
        self.emit_orchestration(&self.store.get_orchestration(id)?);
        Ok(message)
    }

    pub async fn cancel_orchestration(&self, id: &str, key: Option<&str>) -> Result<()> {
        let run = self.store.cancel_orchestration(id, key)?;
        let descendants: HashSet<String> = self
            .orchestration_view(id)?
            .executions
            .into_iter()
            .filter(|t| t.task.state == TaskState::Cancelled && key.is_none_or(|key| t.task.spec.key == key))
            .flat_map(|t| t.session_ids)
            .collect();
        for nested in self
            .store
            .list_orchestrations()?
            .into_iter()
            .rev()
            .filter(|r| r.id != id && descendants.contains(&r.session_id))
        {
            let cancelled = self.store.cancel_orchestration(&nested.id, None)?;
            self.stop_cancelled_orchestration(&cancelled, None).await?;
            self.emit_orchestration(&cancelled);
        }
        self.stop_cancelled_orchestration(&run, key).await?;
        self.emit_orchestration(&run);
        self.wake_orchestration(&run)?;
        if run.status == Status::Active {
            // A cancelled part frees its delivery's turn.
            self.dispatch_orchestration(id)?;
        }
        Ok(())
    }

    /// Once `run`, the workflow run of a task of a plan, is over, the next part of its delivery may take its turn.
    /// A bot's result reaches `dispatch_orchestration` through `reconcile_work_items`; this is for the user's
    /// actions that end a run.
    pub(super) fn part_run_over(&self, run: &WorkflowRun) -> Result<()> {
        if matches!(run.status, RunStatus::Running | RunStatus::Paused) {
            return Ok(());
        }
        let Some(opener) = &run.opener_session else { return Ok(()) };
        match self.store.orchestration_of_session(opener)? {
            Some((plan, _)) if plan.status == Status::Active => self.dispatch_orchestration(&plan.id),
            _ => Ok(()),
        }
    }

    pub(super) async fn stop_cancelled_orchestration(&self, run: &Orchestration, key: Option<&str>) -> Result<()> {
        // Read ownership after cancellation commits: concurrent dispatch may have created a
        // session since the caller last read the graph, but cannot start another one now.
        let view = self.orchestration_view(&run.id)?;
        for execution in view
            .executions
            .iter()
            .filter(|t| key.is_none_or(|key| t.task.spec.key == key) && t.task.state == TaskState::Cancelled)
        {
            let sessions = execution
                .session_ids
                .iter()
                .map(|id| self.store.get_session(id))
                .collect::<Result<Vec<_>>>()?
                .into_iter()
                .flatten()
                .collect::<Vec<_>>();
            let runs = self.stop_runs_of_sessions(&sessions, "cancelled")?;
            self.wind_down(&runs).await;
            let stops = {
                let mut live = self.inner.live.lock().await;
                execution.session_ids.iter().map(|id| self.stop_locked(&mut live, id)).collect::<Result<Vec<_>>>()?
            };
            for stop in stops {
                self.stopped(stop).await;
            }
        }
        Ok(())
    }

    pub async fn archive_orchestration_task(&self, id: &str, key: &str, archived: bool) -> Result<()> {
        let view = self.orchestration_view(id)?;
        let task = view.executions.iter().find(|t| t.task.spec.key == key).ok_or_else(|| invalid("Task not found."))?;
        if !task.task.state.terminal() {
            return Err(invalid("Cancel or finish the task before marking it done."));
        }
        if !archived {
            // A task hidden by its parent's archive must become discoverable again too.
            for session in self.store.restore_session(&view.run.session_id)?.unwrap_or_default() {
                self.emit(UiEvent::SessionUpdated { session: self.session_view(session) });
            }
        }
        for session in &task.session_ids {
            if self.store.get_session(session)?.is_none() {
                continue;
            }
            if archived {
                self.archive_tree(session, None).await?;
            } else {
                for session in self.store.restore_session(session)?.unwrap_or_default() {
                    self.emit(UiEvent::SessionUpdated { session: self.session_view(session) });
                }
            }
        }
        self.store.set_orchestration_task_archived(id, key, archived)?;
        self.emit_orchestration(&self.store.get_orchestration(id)?);
        Ok(())
    }

    pub(super) fn emit_orchestration(&self, run: &Orchestration) {
        self.emit(UiEvent::OrchestrationChanged { project_id: run.project_id.clone(), run_id: run.id.clone() });
    }

    pub(super) fn wake_orchestration(&self, run: &Orchestration) -> Result<()> {
        if run.status == Status::Active {
            for message in self.store.queued_for_session(&run.session_id)?.into_iter().filter(is_event) {
                self.emit_message(message);
            }
            tokio::spawn(self.pump_session(&run.session_id));
        }
        Ok(())
    }

    pub(super) fn orchestration_cancelled_session(&self, session: &str) -> Result<bool> {
        if let Some(id) = self.store.plan_review_owner(session)? {
            let run = self.store.get_orchestration(&id)?;
            return Ok(run.status != Status::Active
                || !run.control.and_then(|c| c.plan_review).is_some_and(|r| {
                    r.phase == crate::plan_review::Phase::Reviewing
                        && r.history.last().is_some_and(|round| round.session_id == session)
                }));
        }
        if self.store.work_item_cancelled_session(session)? {
            return Ok(true);
        }
        Ok(self.store.orchestration_of_session(session)?.is_some_and(|(run, task)| {
            task.is_some_and(|key| {
                run.status == Status::Cancelled
                    || run.tasks.iter().any(|t| t.spec.key == key && t.state == TaskState::Cancelled)
            })
        }))
    }

    pub(super) fn guard_orchestration_archive(&self, session: &str) -> Result<()> {
        if let Some((run, key)) = self.store.orchestration_of_session(session)? {
            let active = match key {
                Some(key) => run.tasks.iter().any(|t| t.spec.key == key && !t.state.terminal()),
                None => run.status == Status::Active,
            };
            if active {
                return Err(invalid("Cancel or finish the orchestration task before marking it done."));
            }
        }
        Ok(())
    }

    pub(super) async fn cancel_orchestration_for_removal(&self, session: &str) -> Result<()> {
        if let Some((run, key)) = self.store.orchestration_of_session(session)? {
            if run.status == Status::Active {
                self.cancel_orchestration(&run.id, key.as_deref()).await?;
            }
        }
        Ok(())
    }

    pub(super) async fn bridge_orchestration(&self, pane: &str, command: BridgeCommand) -> BridgeResponse {
        let Some((caller, flight)) = self.caller(pane).await else { return super::messaging::not_a_bot() };
        if let BridgeCommand::OrchestrationControl { id, revision, body } = &command {
            if !on_users_turn(flight.as_ref())
                || flight
                    .as_ref()
                    .is_some_and(|f| self.store.get_message(&f.message_id).ok().flatten().is_some_and(|m| is_event(&m)))
            {
                return refuse(
                    ErrorCode::NotAllowed,
                    "Task plan controls require an explicit user request, never a bot event.",
                );
            }
            let result = (|| -> Result<String> {
                let run = self.store.get_orchestration(id)?;
                let owner = self.store.root_task_of_session(&run.session_id)?;
                let caller_root = self.store.root_task_of_session(&caller.session_id)?;
                if owner.is_none() || owner.as_ref().map(|w| &w.id) != caller_root.as_ref().map(|w| &w.id) {
                    return Err(invalid("Control this plan from its delivery's conversation."));
                }
                let action = serde_json::from_str::<orch::PartsAction>(body)?;
                let run = self.control_parts(id, *revision, action, flight.as_ref().map(|f| f.message_id.as_str()))?;
                Ok(serde_json::to_string_pretty(&run)?)
            })();
            return match result {
                Ok(text) => {
                    // A control acknowledges the user's request in storage, including a successful replay.
                    if let Some(flight) = &flight {
                        if self.store.answered_by(&flight.message_id).ok().flatten().is_some() {
                            self.set_replied(&caller.session_id, &flight.message_id, true).await;
                        }
                    }
                    BridgeResponse::output(text)
                }
                Err(e) => refuse(ErrorCode::BadRequest, e.to_string()),
            };
        }
        let id = match &command {
            BridgeCommand::OrchestrationShow { id }
            | BridgeCommand::OrchestrationUpdate { id, .. }
            | BridgeCommand::OrchestrationFinish { id, .. }
            | BridgeCommand::OrchestrationCancel { id, .. } => Some(id),
            _ => None,
        };
        if let Some(id) = id {
            match self.store.get_orchestration(id) {
                Ok(run) if run.session_id == caller.session_id => {}
                Ok(_) => {
                    return refuse(
                        ErrorCode::NotAllowed,
                        "Only the owning conversation can change or inspect this orchestration.",
                    )
                }
                Err(e) => return refuse(ErrorCode::BadRequest, e.to_string()),
            }
        }
        let answer = flight.as_ref().map(|f| f.message_id.as_str());
        let result = match command {
            BridgeCommand::OrchestrationTrack { .. } => return refuse(ErrorCode::BadRequest, TRACKING_RETIRED),
            BridgeCommand::OrchestrationLookup { key } => (|| -> Result<String> {
                let run = self.store.orchestration_operation(&caller.session_id, &key)?;
                Ok(serde_json::to_string_pretty(
                    &serde_json::json!({"applied":run.is_some(), "run":run, "engine_instance":self.inner.instance_id}),
                )?)
            })(),
            BridgeCommand::OrchestrationCatalog => (|| -> Result<String> {
                let bots = self.store.list_bots()?.into_iter().map(|b| serde_json::json!({
                    "id": b.id, "handle": b.handle, "provider": b.provider, "model": b.model, "config_version": b.config_version,
                })).collect::<Vec<_>>();
                let workflows = self.store.list_workflows()?.into_iter().map(|w| serde_json::json!({
                    "id": w.id, "name": w.name, "start": w.def.start,
                    "steps": w.def.steps.iter().map(|s| serde_json::json!({"id":s.id,"bot_id":s.bot_id,"automatic_child_review":s.automatic_child_review,"arrows":s.arrows})).collect::<Vec<_>>(),
                })).collect::<Vec<_>>();
                Ok(serde_json::to_string_pretty(&serde_json::json!({"version":1,"bots":bots,"workflows":workflows}))?)
            })(),
            BridgeCommand::OrchestrationStart { key, body } => {
                let prior =
                    self.store.orchestration_operation(&caller.session_id, &format!("start:{key}")).ok().flatten();
                if prior.is_none()
                    && flight.as_ref().is_none_or(|f| {
                        self.store.get_message(&f.message_id).ok().flatten().is_some_and(|m| is_event(&m))
                    })
                {
                    return refuse(ErrorCode::NotAllowed, "Start orchestration while handling a task request.");
                }
                serde_json::from_str::<Plan>(&body)
                    .map_err(CoreError::from)
                    .and_then(|plan| {
                        self.start_orchestration(
                            &caller.session_id,
                            prior.as_ref().map(|r| r.request_message_id.as_str()).or(answer).unwrap(),
                            &key,
                            plan,
                        )
                    })
                    .and_then(|run| Ok(serde_json::to_string_pretty(&run)?))
            }
            BridgeCommand::OrchestrationShow { id } => {
                self.orchestration_view(&id).and_then(|run| Ok(serde_json::to_string_pretty(&run)?))
            }
            BridgeCommand::OrchestrationUpdate { id, revision, key, body } => serde_json::from_str::<Update>(&body)
                .map_err(CoreError::from)
                .and_then(|input| self.update_orchestration(&id, revision, &key, input, answer))
                .and_then(|run| Ok(serde_json::to_string_pretty(&run)?)),
            BridgeCommand::OrchestrationFinish { id, revision, body, files, receipt } => {
                match self.store.get_orchestration(&id) {
                    Ok(run) if run.status == Status::Completed => {
                        // Retry the named completed batch, never the session's next
                        // workflow visit or a newer batch in the same conversation.
                        let mut evidence = match self.prepare_evidence(&caller.session_id, &files, receipt) {
                            Ok(evidence) => evidence,
                            Err(CoreError::Refused(Refusal::Attachment(e))) => {
                                return refuse(super::messaging::file_error_code(&e), e.to_string())
                            }
                            Err(e) => return refuse(ErrorCode::BadRequest, e.to_string()),
                        };
                        return match self.store.finish_orchestration(
                            &id,
                            revision,
                            &body,
                            &evidence.files,
                            None,
                            &evidence.receipts,
                        ) {
                            Ok(message) => {
                                evidence.retain_referenced(&self.store);
                                let mut response =
                                    BridgeResponse::output("Task result already recorded. End your turn.");
                                response.message_id = Some(message.id);
                                response
                            }
                            Err(e) => refuse(ErrorCode::BadRequest, e.to_string()),
                        };
                    }
                    Ok(run) if run.revision == revision => {
                        return self.bridge_result(pane, body, files, None, None, None, receipt, None).await
                    }
                    Ok(_) => {
                        return refuse(ErrorCode::BadRequest, "The task changed. Read its current revision and retry.")
                    }
                    Err(e) => return refuse(ErrorCode::BadRequest, e.to_string()),
                }
            }
            BridgeCommand::OrchestrationCancel { id, task } => {
                if !on_users_turn(flight.as_ref()) {
                    return refuse(
                        ErrorCode::NotAllowed,
                        "Cancellation requires the user's message; report failed results with update.",
                    );
                }
                self.cancel_orchestration(&id, task.as_deref()).await.map(|_| "Cancelled.".into())
            }
            _ => unreachable!(),
        };
        match result {
            Ok(text) => {
                // show is read-only; the other commands durably handle the current turn.
                if let Some(flight) = &flight {
                    if self.store.answered_by(&flight.message_id).ok().flatten().is_some() {
                        self.set_replied(&caller.session_id, &flight.message_id, true).await;
                    }
                }
                BridgeResponse::output(text)
            }
            Err(e) => refuse(ErrorCode::BadRequest, e.to_string()),
        }
    }
}

/// Refuses a prerequisite's file that is no longer the one the parent accepted. Results collected before the engine
/// kept its own snapshot name the parent's inbox copies, which the parent can edit or delete.
pub(super) fn unchanged(key: &str, files: &[Attachment]) -> Result<()> {
    for file in files {
        let path = Path::new(&file.path);
        let same = match &file.sha256 {
            Some(hash) => attachments::hash_file(path).is_ok_and(|now| now == *hash),
            None => path.is_file(),
        };
        if !same {
            return Err(invalid(format!(
                "A file from prerequisite {key} changed after it was accepted: {}.",
                file.name
            )));
        }
    }
    Ok(())
}

pub(super) fn is_event(message: &Message) -> bool {
    message.system_code.as_deref() == Some("orchestration_event")
}

fn remove_copies(message: &NewMessage) {
    for file in &message.attachments {
        let _ = std::fs::remove_file(&file.path);
    }
}
