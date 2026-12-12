use super::delivery::Workspace;
use super::*;
use crate::model::ReviewDepth;
use crate::orchestration::{self as orch, invalid, Assignment, TaskSpec};
use crate::work_items::{NewWorkItem, WorkItem};
use crate::workflow::gates::{self, StepReport};
use crate::workflow::prompts::code_section;

impl Engine {
    /// Tells the UI that tasks of this engine's project changed. An engine with no project reads and
    /// changes the tasks of every project, so its event names none.
    pub(super) fn emit_work_items(&self) {
        let project_id = self.store.is_scoped().then(|| self.store.project_key().to_string());
        self.emit(UiEvent::WorkItemsChanged { project_id });
    }

    pub fn archive_work_item(&self, id: &str, archived: bool) -> Result<()> {
        for session in self.store.archive_work_item(id, archived)? {
            self.emit(UiEvent::SessionUpdated { session: self.session_view(session) });
        }
        self.tidy_copies_after("archive");
        self.emit_work_items();
        Ok(())
    }

    pub async fn cancel_work_item(&self, id: &str) -> Result<()> {
        let items = self.store.list_work_items()?;
        let item = items.iter().find(|w| w.id == id).ok_or_else(|| invalid("Task not found."))?;
        if item.state == "finished" {
            return Ok(());
        }
        let mut ids = HashSet::from([id.to_string()]);
        loop {
            let before = ids.len();
            for w in &items {
                if w.parent_id.as_ref().is_some_and(|p| ids.contains(p)) {
                    ids.insert(w.id.clone());
                }
            }
            if ids.len() == before {
                break;
            }
        }
        for run in self.store.list_orchestrations()?.into_iter().rev() {
            if self.store.work_item_of_session(&run.session_id)?.is_some_and(|id| ids.contains(&id)) {
                self.cancel_orchestration(&run.id, None).await?;
            }
        }
        // A pending subtree may have no sessions or orchestration yet.
        for child in
            items.iter().filter(|w| ids.contains(&w.id) && w.state == "pending" && w.orchestration_id.is_none())
        {
            self.store.cancel_pending_work_item(&child.id)?;
        }
        if let (Some(run), Some(execution)) = (&item.orchestration_id, &item.execution) {
            self.cancel_orchestration(run, Some(&execution.spec.key)).await?;
        } else if item.state == "pending" {
            self.store.cancel_pending_work_item(id)?;
        } else if item.primary_session_id.is_some() {
            // Once the record says cancelled, a pass may remove the copy: none does before the sessions are stopped.
            let stopping = self.keep_copies(item.session_ids.clone());
            self.store.cancel_work_item_record(id)?;
            let sessions = item
                .session_ids
                .iter()
                .map(|id| self.store.get_session(id))
                .collect::<Result<Vec<_>>>()?
                .into_iter()
                .flatten()
                .collect::<Vec<_>>();
            let runs = self.stop_runs_of_sessions(&sessions, "cancelled")?;
            self.wind_down(&runs).await;
            for session in sessions {
                match self.stop_session(&session.id).await {
                    // Its task is cancelled now, so once its CLI has started, `start` closes it without handing it
                    // anything, and its start keeps the task's copy until then.
                    Ok(()) | Err(CoreError::Refused(Refusal::SessionStarting)) => {}
                    Err(e) => return Err(e),
                }
            }
            drop(stopping);
        }
        self.tidy_copies_after("cancel");
        self.emit_work_items();
        Ok(())
    }

    pub(super) fn finish_waiting_task(
        &self,
        session: &str,
        body: &str,
        files: &[Attachment],
        report: StepReport,
        receipts: &[crate::receipts::RecordedReceipt],
    ) -> Result<Message> {
        let s = self.store.get_session(session)?.ok_or_else(|| invalid("Task conversation not found."))?;
        let bot = self.store.get_bot(&s.bot_id)?.ok_or_else(|| invalid("Bot not found."))?;
        let stored = files.to_vec();
        if let Some((run, visit)) = self.store.open_visit_of_session(session)? {
            self.move_on(&run, &visit, &bot, session, body.into(), stored, report, None, receipts.to_vec())?;
            return self
                .store
                .get_message(
                    &self
                        .store
                        .run_visits(&run.id)?
                        .into_iter()
                        .find(|v| v.id == visit.id)
                        .and_then(|v| v.result_message)
                        .ok_or_else(|| invalid("Missing workflow result."))?,
                )?
                .ok_or_else(|| invalid("Missing workflow result."));
        }
        let own = self.store.own_orchestration(session)?;
        let coordinated = own
            .map(|r| self.finish_orchestration_evidence(&r.id, r.revision, body, files, None, receipts))
            .transpose()?;
        match coordinated {
            Some(message) => Ok(message),
            None => self.store.finish_standalone_task(session, body, &stored, receipts),
        }
    }

    pub(super) fn reconcile_work_items(&self) -> Result<()> {
        // Each pass removes at least one durable result or ends a turn; nesting has no fixed depth limit.
        loop {
            let items = self.store.list_work_items()?;
            let parents: HashSet<_> = items
                .iter()
                .filter(|w| w.state == "pending" && w.orchestration_id.is_none())
                .filter_map(|w| w.parent_id.clone())
                .collect();
            for parent in parents {
                let Some(item) = items.iter().find(|w| w.id == parent) else { continue };
                let engine = self.for_project(&item.project_id)?;
                if engine.current_project()?.archived_at.is_none() {
                    // Subtasks that can't join their task's work wait on the board; they hold up no other task.
                    if let Err(error) = engine.attach_pending_children(&parent) {
                        tracing::warn!(task = %parent, %error, "could not add the task's waiting subtasks to its work; a later pass tries again");
                    }
                }
            }
            for run in self.store.list_orchestrations()? {
                if run.status == orch::Status::Active {
                    self.for_project(&run.project_id)?.dispatch_orchestration(&run.id)?;
                }
            }
            for item in self.store.list_work_items()?.into_iter().filter(|w| {
                w.state == "pending" && !w.manual_start && w.orchestration_id.is_none() && w.parent_id.is_none()
            }) {
                let engine = self.for_project(&item.project_id)?;
                if engine.current_project()?.archived_at.is_some() {
                    continue;
                }
                match engine.start_work_item(&item.id) {
                    Ok(()) => {}
                    Err(e @ (CoreError::Db(_) | CoreError::Json(_))) => return Err(e),
                    Err(e) => engine.store.fail_pending_work_item(&item.id, &e.to_string())?,
                }
            }
            let ready = self.store.ready_work_item_results()?;
            let finished = !ready.is_empty();
            for (session, body, files, report, receipts) in ready {
                let message = self.finish_waiting_task(&session, &body, &files, report, &receipts)?;
                self.emit_message(message);
            }
            // A delivery whose turn ended hands the project's branch to the next one, which starts on the next round.
            let handed_on = self.tidy_copies()?;
            if !finished && !handed_on {
                break;
            }
        }
        self.emit_work_items();
        Ok(())
    }

    pub async fn list_work_items(&self) -> Result<Vec<WorkItem>> {
        let mut items = self.store.list_work_items()?;
        // The setup check's task finishes with its bot's verdict, `failed` when tests ran and some fail. Delivery
        // setup reads those as already failing and the check as passed, and the task's card says the same; the
        // receipt keeps the bot's verdict.
        if let Some(task) = self.check_task_passed()? {
            let failed = items.iter_mut().find(|w| w.id == task && w.outcome.as_deref() == Some("failed"));
            if let Some(item) = failed {
                item.outcome = Some("succeeded".into());
            }
        }
        let ids = items.iter().flat_map(|w| w.session_ids.clone()).collect::<Vec<_>>();
        let activity = self.session_activity(&ids).await?;
        let live = self.inner.live.lock().await;
        for item in &mut items {
            let turn = match item.parent_id {
                None => self.store.delivery_turn(&item.id)?,
                Some(_) => None,
            };
            // A held delivery holds up the later ones even once it is archived, so it still asks for Keep or Discard.
            item.turn_held = turn.as_ref().is_some_and(|turn| turn.state == TurnState::Held);
            if item.archived_at.is_some() {
                item.state = "done".into();
                continue;
            }
            item.waiting = self.waiting_of(item)?;
            item.waiting_turn = self.waiting_turn(item, turn.as_ref())?;
            if item.state == "working" && item.waiting.is_some() {
                item.state = "needs_you".into();
            }
            if item.state == "working"
                && item.session_ids.iter().any(|id| {
                    self.store.get_session(id).ok().flatten().is_some_and(|s| s.waiting_question_id.is_some())
                        || live.get(id).is_some_and(|l| l.status == BotStatus::NeedsAttention)
                        || activity.iter().any(|a| {
                            a.session_id == *id
                                && (a.cut_off.is_some()
                                    || a.workflow.as_ref().is_some_and(|w| w.status == RunStatus::Paused))
                        })
                })
            {
                item.state = "needs_you".into();
            }
        }
        drop(live);
        for run in self.store.list_orchestrations()?.into_iter().filter(|r| r.status == orch::Status::Active) {
            let Some(control) = &run.control else { continue };
            let next = run.tasks.iter().find(|t| t.state != orch::TaskState::Succeeded);
            use crate::plan_review::Phase;
            if control.plan_review.as_ref().is_some_and(|r| {
                matches!(r.phase, Phase::Drafting | Phase::Validating | Phase::Reviewing | Phase::Revising)
            }) {
                continue;
            }
            let needs_user = !(control.approved || control.legacy)
                || next.is_some_and(|t| match t.state {
                    orch::TaskState::Waiting => {
                        control.mode != Some(orch::ExecutionMode::All)
                            && control.released_task.as_deref() != Some(t.spec.key.as_str())
                    }
                    orch::TaskState::Running => false,
                    _ => true,
                });
            let parent = self.store.work_item_of_session(&run.session_id)?;
            for item in &mut items {
                if item.archived_at.is_none()
                    && (needs_user && Some(&item.id) == parent.as_ref()
                        || item.orchestration_id.as_deref() == Some(run.id.as_str())
                            && item.execution.as_ref().is_some_and(|t| t.state == orch::TaskState::AwaitingReview))
                {
                    item.state = "needs_you".into();
                }
            }
        }
        loop {
            let parents: HashSet<String> =
                items.iter().filter(|w| w.state == "needs_you").filter_map(|w| w.parent_id.clone()).collect();
            let mut changed = false;
            for item in &mut items {
                if parents.contains(&item.id) && item.state == "working" {
                    item.state = "needs_you".into();
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        Ok(items)
    }

    /// The glance of the task's workflow run while the run waits for the user.
    fn waiting_of(&self, item: &WorkItem) -> Result<Option<RunGlance>> {
        let Some(run_id) = &item.workflow_run_id else { return Ok(None) };
        match self.store.get_run(run_id)? {
            Some(run) if run.status == RunStatus::Paused => self.run_glance(&run).map(Some),
            _ => Ok(None),
        }
    }

    /// Whether the pending part `item` is ready but waits while another part of its delivery runs, or the pending
    /// delivery `item`, whose turn is `turn`, waits for its turn on the project's branch.
    fn waiting_turn(&self, item: &WorkItem, turn: Option<&DeliveryTurn>) -> Result<bool> {
        match (&item.orchestration_id, &item.execution) {
            (Some(run), Some(task)) if item.state == "pending" => self.task_waits_turn(run, task),
            (None, _) if item.state == "pending" && item.parent_id.is_none() => {
                Ok(turn.is_some_and(|turn| turn.state == TurnState::Waiting))
            }
            _ => Ok(false),
        }
    }

    pub fn create_work_item(&self, input: NewWorkItem) -> Result<WorkItem> {
        self.create_delivery(input, None)
    }
    pub fn create_delivery(&self, input: NewWorkItem, feature: Option<&str>) -> Result<WorkItem> {
        if feature.is_some()
            && (input.parent_id.is_some() || !matches!(input.executor, orch::Executor::Workflow { .. }))
        {
            return Err(invalid("A feature delivery needs a root workflow."));
        }
        self.store.require_active()?;
        let default_title = session_title(&input.instructions).ok_or_else(|| invalid("Instructions are required."))?;
        let title = match input.title.trim() {
            "" => default_title,
            title => title.into(),
        };
        let key = new_id();
        let items = self.store.list_work_items()?;
        let parent = input
            .parent_id
            .as_ref()
            .map(|id| items.iter().find(|w| &w.id == id).ok_or_else(|| invalid("Parent task not found.")))
            .transpose()?;
        let mut spec = TaskSpec {
            key: key.clone(),
            title,
            instructions: input.instructions,
            acceptance_criteria: vec!["Complete the requested work and report the result.".into()],
            executor: input.executor,
            depends_on: vec![],
            files: vec![],
            manual_start: input.manual_start,
            retry_of: None,
        };
        if let Some(parent) = parent {
            if parent.archived_at.is_some() {
                return Err(invalid("Restore the parent before adding work."));
            }
            for dep in &input.depends_on {
                let sibling = items
                    .iter()
                    .find(|w| &w.id == dep && w.parent_id == input.parent_id)
                    .ok_or_else(|| invalid("Dependencies must be sibling tasks."))?;
                spec.depends_on.push(crate::work_items::dependency_key(&sibling.id));
            }
        } else if !input.depends_on.is_empty() {
            return Err(invalid("Dependencies require a common parent."));
        }
        // Resolve and snapshot the executor without starting a bot or manufacturing a session.
        let assignment = match &spec.executor {
            orch::Executor::Bot { handle } => Assignment::Bot {
                bot_id: self
                    .store
                    .get_bot_by_handle(handle.trim_start_matches('@'))?
                    .ok_or_else(|| invalid("Bot not found."))?
                    .id,
            },
            orch::Executor::Workflow { name } => {
                let w = self.store.get_workflow_by_name(name)?.ok_or_else(|| invalid("Workflow not found."))?;
                if w.def.steps.iter().any(|s| s.role.is_some()) && self.store.delivery_settings()?.is_none() {
                    return Err(Refusal::WorkflowNeedsDelivery { workflow: w.name }.into());
                }
                // A subtask works in its delivery's copy; a new delivery gets one when it starts, or never.
                let root = parent.map(|parent| self.store.root_task(&parent.id)).transpose()?.flatten();
                let fresh =
                    root.as_ref().is_none_or(|root| items.iter().any(|i| i.id == root.id && i.state == "pending"));
                self.check_proof_copy(&w.name, &w.def, root.as_ref().map(|root| root.id.as_str()), fresh)?;
                // Checked now; the task keeps the workflow as saved and its run takes the roles' bots at its start.
                self.startable(&NewWorkflow {
                    name: w.name.clone(),
                    when_to_use: w.when_to_use.clone(),
                    def: w.def.clone(),
                })?;
                Assignment::Workflow { workflow_id: w.id, name: w.name, definition: w.def }
            }
        };
        // A task skips its review only where the admin allows it, and only at a loop its workflow scales.
        if input.review_depth == ReviewDepth::None {
            let scaled =
                matches!(&assignment, Assignment::Workflow { definition, .. } if gates::scales_review(definition));
            if !scaled || !self.store.delivery_settings()?.is_some_and(|s| s.allow_no_review) {
                return Err(Refusal::ReviewSkipNotAllowed.into());
            }
        }
        let files = attachments::check(&input.files, Path::new("/")).map_err(Refusal::Attachment)?;
        let id = new_id();
        let input_dir = self.inner.cfg.paths.data_dir.join("task-inputs").join(self.store.project_key()).join(&id);
        spec.files = attachments::snapshot_task_inputs(&files, &input_dir).map_err(Refusal::Attachment)?;
        let mut task = orch::Task::new(spec, assignment);
        task.inputs = attachments::snapshot_metadata(&task.spec.files).map_err(Refusal::Attachment)?;
        let inserted = self.store.insert_linked_item(
            &id,
            &task,
            input.parent_id.as_deref(),
            &input.depends_on,
            input.review_depth,
            feature,
        );
        if inserted.is_err() && !files.is_empty() {
            let _ = std::fs::remove_dir_all(&input_dir);
        }
        let item = inserted?;
        if let Some(parent) = &input.parent_id {
            self.attach_pending_children(parent)?;
        } else if !item.manual_start {
            self.start_work_item(&item.id)?;
        }
        self.emit_work_items();
        self.store.list_work_items()?.into_iter().find(|w| w.id == item.id).ok_or_else(|| invalid("Task not found."))
    }

    pub(super) fn attach_pending_children(&self, parent_id: &str) -> Result<()> {
        let items = self.store.list_work_items()?;
        let Some(parent) = items.iter().find(|w| w.id == parent_id) else { return Ok(()) };
        let active_session = parent
            .workflow_run_id
            .as_ref()
            .map(|id| self.store.run_visits(id))
            .transpose()?
            .unwrap_or_default()
            .into_iter()
            .rev()
            .find(|v| v.ended_at.is_none())
            .and_then(|v| v.session_id);
        let Some(session_id) = active_session.as_deref().or(parent.primary_session_id.as_deref()) else {
            return Ok(());
        };
        let children = items
            .iter()
            .filter(|w| {
                w.parent_id.as_deref() == Some(parent_id) && w.state == "pending" && w.orchestration_id.is_none()
            })
            .filter_map(|w| w.execution.clone())
            .collect::<Vec<_>>();
        if children.is_empty() {
            return Ok(());
        }
        let (run, _) = if let Some(run) = self.store.own_orchestration(session_id)? {
            // A task plan the user controls has no cards while a draft: the subtasks join it once the user approves it.
            if run.control.as_ref().is_some_and(|c| !c.materialized) {
                return Ok(());
            }
            let key = children[0].spec.key.clone();
            self.store.update_orchestration(
                &run.id,
                run.revision,
                &format!("attach:{key}"),
                &key,
                children,
                vec![],
                &[],
                &[],
                &[],
                None,
                true,
            )?
        } else {
            if self.store.open_visit_of_session(session_id)?.is_some_and(|(r, v)| {
                crate::workflow::step(&r.def, &v.step_id).is_some_and(|s| s.plan_review.is_some())
            }) {
                return Ok(());
            }
            let message = self.queue_user_message_to_session(
                session_id,
                "Coordinate the planned subtasks and report their results.",
                &[],
            )?;
            let run = orch::Orchestration {
                id: new_id(),
                project_id: parent.project_id.clone(),
                session_id: session_id.into(),
                request_message_id: message.id,
                title: parent.title.clone(),
                goal: if parent.instructions.is_empty() { parent.title.clone() } else { parent.instructions.clone() },
                revision: 1,
                status: orch::Status::Active,
                control: None,
                tasks: children,
                final_message_id: None,
                final_report: None,
                final_files: vec![],
                final_receipts: vec![],
                created_at: crate::ids::now(),
                ended_at: None,
            };
            self.store.create_orchestration(&run, &format!("user-plan:{}", run.id), &run.id)?
        };
        self.dispatch_orchestration(&run.id)?;
        self.emit_orchestration(&run);
        tokio::spawn(self.pump_session(session_id));
        Ok(())
    }

    pub fn start_work_item(&self, id: &str) -> Result<()> {
        self.store.require_active()?;
        let item =
            self.store.list_work_items()?.into_iter().find(|w| w.id == id).ok_or_else(|| invalid("Task not found."))?;
        if item.state != "pending" {
            return Ok(());
        }
        if item.parent_id.is_some() && item.orchestration_id.is_none() {
            self.store.release_pending_work_item(id)?;
            self.attach_pending_children(item.parent_id.as_deref().unwrap())?;
            return Ok(());
        }
        if item.orchestration_id.is_some() {
            let run = self.store.release_work_item(id)?;
            self.dispatch_orchestration(&run)?;
        } else {
            let task = item.execution.as_ref().ok_or_else(|| invalid("Task has no executor."))?;
            // Its role steps take the bots Delivery setup chooses now. A task that can't start yet still waits.
            let assignment = match &task.assignment {
                Assignment::Workflow { workflow_id, name, definition } => Assignment::Workflow {
                    workflow_id: workflow_id.clone(),
                    name: name.clone(),
                    definition: self.resolve_roles(definition, &self.delivery_roles()?)?,
                },
                bot => bot.clone(),
            };
            self.store.release_pending_work_item(id)?;
            if self.paused()? {
                self.emit_work_items();
                return Ok(());
            }
            let checked = attachments::check(&task.spec.files, Path::new("/")).map_err(Refusal::Attachment)?;
            // A task made while Delivery setup gave each task a copy may start after it stopped doing so.
            let proof = match &assignment {
                Assignment::Workflow { name, definition, .. } => {
                    self.check_proof_copy(name, definition, Some(id), true)
                }
                Assignment::Bot { .. } => Ok(()),
            };
            let workspace = match proof.and_then(|()| self.ensure_copy(&item)) {
                Ok(Workspace::None) => None,
                Ok(Workspace::Ready(brief)) => Some(brief),
                Ok(Workspace::Creating | Workspace::Waiting) => {
                    self.emit_work_items();
                    return Ok(());
                }
                Err(
                    e @ CoreError::Refused(
                        Refusal::DeliveryCopyFailed { .. } | Refusal::DeliveryProofNeedsCopies { .. },
                    ),
                ) => {
                    self.store.fail_pending_work_item(id, &e.to_string())?;
                    self.emit_work_items();
                    return Err(e);
                }
                Err(e) => return Err(e),
            };
            let routed = match &assignment {
                Assignment::Bot { bot_id } => {
                    let bot =
                        self.store.get_bot(bot_id)?.ok_or_else(|| invalid("The assigned bot no longer exists."))?;
                    let copies = if checked.is_empty() {
                        vec![]
                    } else {
                        attachments::copy_to_inbox(&checked, &self.inbox_bot_dir(&bot.handle)?, &new_id())
                            .map_err(Refusal::Attachment)?
                    };
                    let code = workspace.as_ref().map(|brief| code_section(brief, bot_id));
                    let started_from = workspace.as_ref().and_then(|brief| brief.delivery_start.as_deref());
                    let result = self.store.start_pending_work_item(
                        id,
                        Some(bot_id),
                        None,
                        &copies,
                        code.as_deref(),
                        started_from,
                    );
                    if !matches!(result, Ok(Some(_))) {
                        for copy in copies {
                            let _ = std::fs::remove_file(copy.path);
                        }
                    }
                    result?
                }
                Assignment::Workflow { workflow_id, name, definition } => {
                    let run = WorkflowRun {
                        project_id: item.project_id.clone(),
                        id: new_id(),
                        workflow_id: Some(workflow_id.clone()),
                        name: name.clone(),
                        def: definition.clone(),
                        request: task.spec.instructions.clone(),
                        request_files: task.spec.files.clone(),
                        opener_session: None,
                        request_by: None,
                        root_session: None,
                        status: RunStatus::Running,
                        pause: None,
                        extra_visits: BTreeMap::new(),
                        created_at: crate::ids::now(),
                        ended_at: None,
                    };
                    // The run is not stored yet, so its first visit is told the copy and the task's review here.
                    let started_from = workspace.as_ref().and_then(|brief| brief.delivery_start.clone());
                    let ledger =
                        super::approvals::Ledger { workspace, review_depth: item.review_depth, ..Default::default() };
                    let first = self.visit_open(
                        &run,
                        &ledger,
                        definition.start.as_deref().ok_or_else(|| invalid("Workflow has no start."))?,
                        1,
                        None,
                        &[],
                    )?;
                    let new = crate::store::NewRun {
                        id: run.id.clone(),
                        workflow_id: workflow_id.clone(),
                        name: name.clone(),
                        def: definition.clone(),
                        request: run.request,
                        request_files: run.request_files,
                        opener_session: None,
                        request_by: None,
                    };
                    let result = self.store.start_pending_work_item(
                        id,
                        None,
                        Some((&new, &first)),
                        &[],
                        None,
                        started_from.as_deref(),
                    );
                    if !matches!(result, Ok(Some(_))) {
                        for copy in &first.message.attachments {
                            let _ = std::fs::remove_file(&copy.path);
                        }
                    }
                    result?
                }
            };
            if let Some(routed) = routed {
                self.emit_routed(&routed);
                self.attach_pending_children(id)?;
                tokio::spawn(self.pump_session(&routed.session.id));
            }
        }
        self.emit_work_items();
        Ok(())
    }
}
