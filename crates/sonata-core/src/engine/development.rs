use super::*;
use crate::development::*;
use serde::Deserialize;
use std::io::Read;

const MAX_STATE: u64 = 8 * 1024 * 1024;

// The Overview no longer reads the coordinator's state; connecting and tracking still parse all of it. Removed in T14.
#[allow(dead_code)]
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
#[allow(dead_code)]
#[derive(Deserialize)]
struct BatchConfig {
    title: String,
    branch: String,
    publication: Option<Value>,
}
#[allow(dead_code)]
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
        self.emit_work_items();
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
        self.emit_work_items();
        Ok(())
    }
}
