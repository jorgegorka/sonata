use super::*;
use crate::orchestration::invalid;
use crate::receipts::{EvidenceBinding, RecordedReceipt};

pub(super) struct PreparedEvidence {
    pub files: Vec<Attachment>,
    pub receipts: Vec<RecordedReceipt>,
    directory: PathBuf,
    pub retained: bool,
}
impl Drop for PreparedEvidence {
    fn drop(&mut self) {
        if !self.retained {
            let _ = std::fs::remove_dir_all(&self.directory);
        }
    }
}
impl PreparedEvidence {
    pub(super) fn retain_referenced(&mut self, store: &Store) {
        if !self.files.is_empty() {
            // A retry can return an earlier message, and a result sent to a bot
            // outside a batch leaves only the recipient's inbox copies.
            // On a DB error keep evidence conservatively rather than deleting it.
            self.retained = store.result_evidence_referenced(&self.directory).unwrap_or(true);
        }
    }
}
impl Engine {
    pub(super) fn prepare_evidence(
        &self,
        session: &str,
        files: &[String],
        receipt: Option<bridge_proto::receipt::Receipt>,
    ) -> Result<PreparedEvidence> {
        let session = self.store.get_session(session)?.ok_or_else(|| invalid("Session not found."))?;
        let bot = self.store.get_bot(&session.bot_id)?.ok_or_else(|| invalid("Bot not found."))?;
        let base = self.bot_directory(&bot)?;
        let paths = attachments::check(files, &base).map_err(Refusal::Attachment)?;
        if let Some(receipt) = &receipt {
            receipt.validate().map_err(invalid)?;
        }
        let directory = self.inner.cfg.paths.data_dir.join("result-evidence").join(new_id());
        let mut result = PreparedEvidence { files: vec![], receipts: vec![], directory, retained: false };
        // Validate references before copying. Canonical paths accept the same file supplied
        // with an absolute --file and a relative reference in the JSON receipt.
        let canonical = paths.iter().map(std::fs::canonicalize).collect::<std::io::Result<Vec<_>>>()?;
        // A file handed in from the delivery's copy of the code keeps its place there, for check 5 to read it again.
        let code = (!paths.is_empty()).then(|| self.session_copy(&session.id)).transpose()?.flatten();
        let mut references = Vec::new();
        if let Some(receipt) = &receipt {
            for reference in receipt.evidence() {
                if bridge_proto::receipt::external(reference) {
                    if receipt.specs.iter().any(|s| s.file == reference) {
                        return Err(invalid("Specs must be attached files."));
                    }
                    continue;
                }
                let path = std::fs::canonicalize(base.join(reference))
                    .map_err(|_| invalid(format!("Evidence was not attached: {reference}")))?;
                let index = canonical
                    .iter()
                    .position(|p| p == &path)
                    .ok_or_else(|| invalid(format!("Evidence was not attached: {reference}")))?;
                if !references.iter().any(|(r, _)| r == reference) {
                    references.push((reference.to_string(), index));
                }
            }
        }
        let snapshots = attachments::snapshot_task_inputs(&paths, &result.directory).map_err(Refusal::Attachment)?;
        result.files = attachments::snapshot_metadata(&snapshots).map_err(Refusal::Attachment)?;
        if let Some(code) = &code {
            for (file, source) in result.files.iter_mut().zip(&canonical) {
                file.repo_path = delivery::repo_path(code, source);
            }
        }
        if let Some(report) = receipt {
            let artifacts = references
                .into_iter()
                .map(|(reference, i)| EvidenceBinding { reference, attachment: result.files[i].clone() })
                .collect();
            result.receipts.push(RecordedReceipt {
                id: new_id(),
                submitted_at: crate::ids::now(),
                bot_id: bot.id,
                session_id: session.id,
                provider: bot.provider,
                model: bot.model,
                report,
                artifacts,
                stamp: None,
            });
        }
        Ok(result)
    }
}

/// How long a snapshot that no record names stays on disk: a margin for a column missing from `EVIDENCE_DOCUMENTS`
/// and for a clock or engine instance that is not what it seems.
pub const EVIDENCE_GRACE: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// What one evidence sweep removed.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Swept {
    pub folders: usize,
    pub bytes: u64,
}

/// The ULID a snapshot folder is named by, when its name is exactly one as `new_id` writes it.
fn snapshot_id(name: &str) -> Option<ulid::Ulid> {
    ulid::Ulid::from_string(name).ok().filter(|id| id.to_string() == name)
}

/// The folders directly inside `dir`, by name. Links, files and names that are not UTF-8 are left out; a `dir` that
/// is missing or a link, perhaps to another data folder's snapshots, has none.
fn folders(dir: &Path) -> std::io::Result<Vec<(String, PathBuf)>> {
    let metadata = match std::fs::symlink_metadata(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        metadata => metadata?,
    };
    if !metadata.is_dir() {
        return Ok(vec![]);
    }
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if std::fs::symlink_metadata(entry.path())?.is_dir() {
            if let Ok(name) = entry.file_name().into_string() {
                found.push((name, entry.path()));
            }
        }
    }
    Ok(found)
}

/// The bytes of the files under `dir`, without following links. What cannot be read counts as nothing.
fn folder_bytes(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    entries
        .flatten()
        .map(|entry| match std::fs::symlink_metadata(entry.path()) {
            Ok(meta) if meta.is_dir() => folder_bytes(&entry.path()),
            Ok(meta) => meta.len(),
            Err(_) => 0,
        })
        .sum()
}

impl Engine {
    /// Removes the snapshot folders that no record names any more. Call it only at startup, before the bridge
    /// serves and before `recover`, so no result is being handed in. A folder goes only when its ULID name is older
    /// than this engine and than `EVIDENCE_GRACE`, and a task's inputs only once their task is gone. Links are never
    /// followed. On any database or read error nothing is removed.
    pub fn sweep_evidence(&self) -> Result<Swept> {
        let unused = self.unused_snapshots().inspect_err(
            |error| tracing::warn!(%error, "removed no evidence snapshots: could not tell which are used"),
        )?;
        let mut swept = Swept::default();
        for (folder, root) in unused {
            // Never through a link, never outside the snapshot folders.
            if !folder_inside(&folder, &root) || !std::fs::symlink_metadata(&folder).is_ok_and(|m| m.is_dir()) {
                continue;
            }
            let bytes = folder_bytes(&folder);
            match std::fs::remove_dir_all(&folder) {
                Ok(()) => {
                    swept.folders += 1;
                    swept.bytes += bytes;
                }
                Err(error) => tracing::warn!(%error, folder = %folder.display(), "could not remove an unused snapshot"),
            }
        }
        tracing::info!(folders = swept.folders, bytes = swept.bytes, "removed unused evidence snapshots");
        Ok(swept)
    }

    /// The snapshot folders the sweep may remove, each with the folder it must stay inside. The database and every
    /// folder are read before anything is removed.
    fn unused_snapshots(&self) -> Result<Vec<(PathBuf, PathBuf)>> {
        let in_use = self.store.evidence_in_use()?;
        let instance = snapshot_id(&self.inner.instance_id)
            .ok_or_else(|| CoreError::Internal("the engine instance is not a ULID".into()))?;
        let now = u64::try_from(self.now_utc().timestamp_millis()).unwrap_or(0);
        let cutoff = now.saturating_sub(EVIDENCE_GRACE.as_millis() as u64);
        let expired = |name: &str| snapshot_id(name).is_some_and(|id| id < instance && id.timestamp_ms() < cutoff);
        let data = &self.inner.cfg.paths.data_dir;
        let results = data.join("result-evidence");
        let mut unused: Vec<_> = folders(&results)?
            .into_iter()
            .filter(|(name, _)| expired(name) && !in_use.keeps_result(name))
            .map(|(_, folder)| (folder, results.clone()))
            .collect();
        let inputs = data.join("task-inputs");
        for (project, dir) in folders(&inputs)? {
            for (id, folder) in folders(&dir)? {
                if expired(&id) && !in_use.keeps_task_inputs(&project, &id) {
                    unused.push((folder, inputs.clone()));
                }
            }
        }
        Ok(unused)
    }
}
