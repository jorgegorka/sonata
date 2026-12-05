use super::*;
use crate::development::*;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::io::Read;

const MAX_STATE: u64 = 8 * 1024 * 1024;

#[derive(Deserialize)]
struct BatchState {
    version: u32,
    config: BatchConfig,
    worktree: String,
    head_sha: String,
    orchestration_id: Option<String>,
    #[serde(default)]
    approvals: BTreeMap<String, Approval>,
    #[serde(default)]
    contexts: BTreeMap<String, Value>,
    pending: Option<Value>,
}
#[derive(Deserialize)]
struct BatchConfig {
    title: String,
    branch: String,
    publication: Option<Value>,
}
#[derive(Deserialize)]
struct Approval {
    sha256: String,
    reference: String,
}

fn invalid(message: &str) -> CoreError {
    CoreError::Orchestration(message.into())
}

fn read_state(path: &str) -> Result<BatchState> {
    if !Path::new(path).is_absolute() {
        return Err(invalid("Choose an absolute coordinator state path."));
    }
    let metadata = std::fs::metadata(path)?;
    if !metadata.is_file() || metadata.len() > MAX_STATE {
        return Err(invalid("Coordinator state must be a regular JSON file smaller than 8 MB."));
    }
    let file = std::fs::File::open(path)?;
    let mut bytes = Vec::new();
    file.take(MAX_STATE + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_STATE {
        return Err(invalid("Coordinator state is too large."));
    }
    let state: BatchState = serde_json::from_slice(&bytes)?;
    if state.version != 1
        || !Path::new(&state.worktree).is_absolute()
        || ![40, 64].contains(&state.head_sha.len())
        || !state.head_sha.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(invalid("Unsupported or incomplete coordinator state."));
    }
    Ok(state)
}

async fn git(path: &str, args: &[&str]) -> Option<String> {
    let mut cmd = tokio::process::Command::new("git");
    cmd.args(["--no-optional-locks", "-c", "core.fsmonitor=false", "-C", path])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .kill_on_drop(true);
    let out = tokio::time::timeout(Duration::from_secs(3), cmd.output()).await.ok()?.ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn current_spec(tree: &str, id: &str, hash: &str) -> Option<Vec<String>> {
    if id.is_empty() || !id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-') {
        return None;
    }
    let path = Path::new(tree).join(".sonata/specs").join(format!("{id}.md"));
    let root = Path::new(tree).canonicalize().ok()?;
    let real = path.canonicalize().ok()?;
    if !real.starts_with(root) || path.is_symlink() {
        return None;
    }
    if !std::fs::metadata(&real).is_ok_and(|m| m.is_file() && m.len() <= MAX_STATE) {
        return None;
    }
    let file = std::fs::File::open(real).ok()?;
    let mut bytes = Vec::new();
    if file.take(MAX_STATE + 1).read_to_end(&mut bytes).is_err() || bytes.len() as u64 > MAX_STATE {
        return None;
    }
    if format!("{:x}", Sha256::digest(&bytes)) != hash {
        return None;
    }
    // A malformed requirement list cannot be approved, so it is shown as unavailable.
    requirement_ids(std::str::from_utf8(&bytes).ok()?).ok()
}

fn descendants(items: &[crate::work_items::WorkItem], roots: &[String]) -> Vec<String> {
    let mut ids: HashSet<String> = roots.iter().cloned().collect();
    loop {
        let before = ids.len();
        for item in items {
            if item.parent_id.as_ref().is_some_and(|id| ids.contains(id)) {
                ids.insert(item.id.clone());
            }
        }
        if ids.len() == before {
            break;
        }
    }
    items.iter().filter(|w| ids.contains(&w.id)).map(|w| w.id.clone()).collect()
}

impl Engine {
    pub fn connect_delivery(&self, mut link: DeliveryLink) -> Result<()> {
        let _metadata = self.inner.importing.lock().unwrap();
        let items = self.store.list_work_items()?;
        let root =
            items.iter().find(|w| w.id == link.root_task_id).ok_or_else(|| invalid("Delivery task not found."))?;
        let existing = self.store.delivery_links()?;
        let registered_root = existing.iter().any(|d| d.root_task_id == root.id);
        if root.parent_id.is_some() && !registered_root {
            return Err(invalid("Choose a top-level task as the delivery owner."));
        }
        link.title = link.title.trim().to_string();
        if link.title.is_empty() || link.title.chars().count() > 200 {
            return Err(invalid("Give the delivery a title of 1–200 characters."));
        }
        if link.task_ids.len() > 500 {
            return Err(invalid("Too many linked tasks."));
        }
        link.task_ids.push(root.id.clone());
        link.task_ids.sort();
        link.task_ids.dedup();
        for id in &link.task_ids {
            let item =
                items.iter().find(|w| &w.id == id).ok_or_else(|| invalid("Linked task not found in this project."))?;
            if item.parent_id.is_some() && !(id == &root.id && registered_root) {
                return Err(invalid("Link top-level tasks; their subtasks are included automatically."));
            }
            if existing.iter().any(|d| {
                d.root_task_id != link.root_task_id
                    && d.task_ids.contains(id)
                    && !link.task_ids.contains(&d.root_task_id)
            }) {
                return Err(invalid("This task already belongs to another delivery."));
            }
            if id != &link.root_task_id && existing.iter().any(|d| &d.root_task_id == id && d.state_path.is_some()) {
                return Err(invalid("Keep deliveries with different coordinators separate."));
            }
        }
        // Preserve previously linked roots when merging inferred or manually connected work.
        for prior in &existing {
            if link.task_ids.contains(&prior.root_task_id) && prior.root_task_id != link.root_task_id {
                link.task_ids.extend(prior.task_ids.clone());
            }
        }
        link.task_ids.sort();
        link.task_ids.dedup();
        if let Some(path) = &link.state_path {
            let state = read_state(path)?;
            let run = state
                .orchestration_id
                .as_deref()
                .ok_or_else(|| invalid("Choose state from a batch that has dispatched its first task."))?;
            let run = self.store.get_orchestration(run)?;
            if !root.session_ids.contains(&run.session_id) {
                return Err(invalid("This state belongs to another delivery conversation."));
            }
        }
        self.store.save_delivery_link(&link)?;
        self.emit(UiEvent::WorkItemsChanged);
        Ok(())
    }

    /// Called only by the owning coordinator. Registration is idempotent and grants no execution authority.
    pub(super) fn track_development(&self, session: &str, path: &str) -> Result<()> {
        let _metadata = self.inner.importing.lock().unwrap();
        let state = read_state(path)?;
        if let Some(id) = &state.orchestration_id {
            if self.store.get_orchestration(id)?.session_id != session {
                return Err(invalid("Only the owning coordinator may register this batch."));
            }
        }
        let id = self.store.work_item_of_session(session)?.ok_or_else(|| invalid("Coordinator has no task."))?;
        let items = self.store.list_work_items()?;
        items.iter().find(|w| w.id == id).ok_or_else(|| invalid("Coordinator task is missing."))?;

        let mut link =
            self.store.delivery_links()?.into_iter().find(|d| d.root_task_id == id).unwrap_or(DeliveryLink {
                root_task_id: id.clone(),
                title: state.config.title.clone(),
                task_ids: vec![id],
                state_path: None,
            });
        if link.state_path.as_deref().is_some_and(|old| old != path) {
            return Err(invalid("This delivery already tracks another batch state. Use a new delivery task."));
        }
        link.state_path = Some(path.into());
        self.store.save_delivery_link(&link)?;
        self.emit(UiEvent::WorkItemsChanged);
        Ok(())
    }

    pub async fn project_overview(&self) -> Result<ProjectOverview> {
        let items = self.list_work_items().await?;
        let mut tasks = Vec::new();
        for item in &items {
            let mut receipts = item.execution.as_ref().map(|e| e.receipts.clone()).unwrap_or_default();
            let mut result =
                item.result_message_id.as_deref().map(|id| self.store.get_message(id)).transpose()?.flatten();
            if let Some(message) = &result {
                crate::receipts::extend_unique(&mut receipts, &message.receipts);
            }
            // A completed workflow's work item can point to an empty finish marker.
            // Read its actual step result, including snapshots, instead of losing the handoff.
            if result.as_ref().is_some_and(|m| m.body.trim().is_empty() && m.attachments.is_empty()) {
                if let Some(run) = &item.workflow_run_id {
                    for visit in self.store.run_visits(run)?.into_iter().rev() {
                        if let Some(message) =
                            visit.result_message.as_deref().map(|id| self.store.get_message(id)).transpose()?.flatten()
                        {
                            if !message.body.trim().is_empty() || !message.attachments.is_empty() {
                                crate::receipts::extend_unique(&mut receipts, &message.receipts);
                                result = Some(message);
                                break;
                            }
                        }
                    }
                }
            }
            receipts.retain(|r| item.session_ids.contains(&r.session_id));
            receipts.sort_by(|a, b| a.submitted_at.cmp(&b.submitted_at).then(a.id.cmp(&b.id)));
            let name = item
                .execution
                .as_ref()
                .and_then(|e| match &e.spec.executor {
                    crate::orchestration::Executor::Workflow { name } => Some(name.clone()),
                    _ => None,
                })
                .or_else(|| {
                    item.workflow_run_id.as_ref().and_then(|id| self.store.get_run(id).ok().flatten().map(|r| r.name))
                });
            let stage = name.as_deref().and_then(workflow_stage).or_else(|| receipts.last().map(|r| r.report.stage));
            receipts.retain(|r| Some(r.report.stage) == stage);
            tasks.push(DevelopmentTask {
                task_id: item.id.clone(),
                stage,
                receipts,
                result: result.map(|m| DevelopmentResult {
                    message_id: m.id,
                    body: m.body,
                    attachments: m.attachments,
                }),
            });
        }
        let links = self.store.delivery_links()?;
        let mut deliveries = Vec::new();
        let mut linked: HashSet<String> = links.iter().flat_map(|d| descendants(&items, &d.task_ids)).collect();
        for root in items.iter().filter(|w| w.parent_id.is_none()) {
            if linked.contains(&root.id) {
                continue;
            }
            let ids = descendants(&items, std::slice::from_ref(&root.id));
            if !tasks.iter().any(|t| ids.contains(&t.task_id) && !linked.contains(&t.task_id) && t.stage.is_some()) {
                continue;
            }
            linked.insert(root.id.clone());
            deliveries.push((
                DeliveryLink {
                    root_task_id: root.id.clone(),
                    title: root.title.clone(),
                    task_ids: vec![root.id.clone()],
                    state_path: None,
                },
                false,
            ));
        }
        let registered = links.clone();
        deliveries.extend(links.into_iter().map(|link| (link, true)));
        let mut progress = Vec::new();
        for (mut link, saved) in deliveries {
            let Some(root) = items.iter().find(|w| w.id == link.root_task_id) else { continue };
            link.task_ids = descendants(&items, &link.task_ids);
            for other in registered.iter().filter(|d| d.root_task_id != link.root_task_id) {
                let other_ids = descendants(&items, &other.task_ids);
                // A nested delivery owns its subtree, even when its ancestor is also registered.
                if !other_ids.contains(&link.root_task_id) {
                    link.task_ids.retain(|id| !other_ids.contains(id));
                }
            }
            let mut entry = DeliveryProgress {
                link,
                saved,
                owner_session_id: root.primary_session_id.clone(),
                specs: vec![],
                contexts: BTreeMap::new(),
                head_sha: None,
                settled: false,
                candidate_current: false,
                publication_requested: false,
                source_error: None,
            };
            if let Some(path) = &entry.link.state_path {
                match read_state(path) {
                    Ok(state) => {
                        let owner =
                            state.orchestration_id.as_deref().map(|id| self.store.get_orchestration(id)).transpose();
                        match owner {
                            Ok(run) if run.as_ref().is_none_or(|r| root.session_ids.contains(&r.session_id)) => {
                                // A finished batch is history: show what was recorded at completion.
                                let settled =
                                    run.as_ref().is_some_and(|r| r.status == crate::orchestration::Status::Completed);
                                entry.settled = settled;
                                if let Some(run) = run {
                                    entry.owner_session_id = Some(run.session_id);
                                }
                                let mut hashes = BTreeMap::new();
                                for (key, context) in &state.contexts {
                                    // Context keys are linked to persisted task executions, not inferred from titles.
                                    if let Ok(context) = serde_json::from_value::<TaskContext>(context.clone()) {
                                        if let Some(item) = items.iter().find(|w| {
                                            entry.link.task_ids.contains(&w.id)
                                                && w.orchestration_id == state.orchestration_id
                                                && w.execution.as_ref().is_some_and(|e| &e.spec.key == key)
                                        }) {
                                            if let Some(task) = tasks.iter_mut().find(|t| t.task_id == item.id) {
                                                if context.stage.is_some() {
                                                    task.stage = context.stage;
                                                    task.receipts.retain(|r| Some(r.report.stage) == task.stage);
                                                }
                                            }
                                            entry.contexts.insert(item.id.clone(), context);
                                        }
                                    }
                                    if let Some(specs) = context.get("specs").and_then(Value::as_array) {
                                        for spec in specs {
                                            if let (Some(id), Some(hash)) =
                                                (spec["id"].as_str(), spec["sha256"].as_str())
                                            {
                                                hashes.insert(id.to_string(), hash.to_string());
                                            }
                                        }
                                    }
                                }
                                for task in tasks.iter().filter(|t| entry.link.task_ids.contains(&t.task_id)) {
                                    for receipt in &task.receipts {
                                        for spec in &receipt.report.specs {
                                            if let Some(hash) = receipt
                                                .artifacts
                                                .iter()
                                                .find(|a| a.reference == spec.file)
                                                .and_then(|a| a.attachment.sha256.as_ref())
                                            {
                                                hashes.entry(spec.id.clone()).or_insert_with(|| hash.clone());
                                            }
                                        }
                                    }
                                }
                                // Approval hashes are authoritative for freshness; changing a spec invalidates approval.
                                for (id, approval) in &state.approvals {
                                    hashes.insert(id.clone(), approval.sha256.clone());
                                }
                                for (id, hash) in hashes {
                                    let requirements = current_spec(&state.worktree, &id, &hash);
                                    let current = settled || requirements.is_some();
                                    let approval = state.approvals.get(&id);
                                    entry.specs.push(SpecProgress {
                                        id,
                                        sha256: hash,
                                        requirements: requirements.unwrap_or_default(),
                                        current,
                                        approved: current && approval.is_some_and(|a| !a.reference.trim().is_empty()),
                                        reference: approval.map(|a| a.reference.clone()),
                                    });
                                }
                                entry.candidate_current = settled || {
                                    let (head, branch, dirty) = tokio::join!(
                                        git(&state.worktree, &["rev-parse", "HEAD"]),
                                        git(&state.worktree, &["branch", "--show-current"]),
                                        git(&state.worktree, &["status", "--porcelain", "--untracked-files=all"])
                                    );
                                    head.as_deref() == Some(state.head_sha.as_str())
                                        && branch.as_deref() == Some(state.config.branch.as_str())
                                        && dirty.as_deref() == Some("")
                                };
                                entry.head_sha = Some(state.head_sha);
                                entry.publication_requested = state.config.publication.is_some();
                                if state.pending.is_some() {
                                    entry.source_error = Some("recovery".into());
                                }
                            }
                            _ => entry.source_error = Some("owner".into()),
                        }
                    }
                    Err(_) => entry.source_error = Some("unavailable".into()),
                }
            }
            progress.push(entry);
        }
        Ok(ProjectOverview { items, tasks, deliveries: progress })
    }
}
