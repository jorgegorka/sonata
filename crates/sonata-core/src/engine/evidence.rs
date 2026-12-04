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
    pub(super) fn retain_referenced(&mut self, store: &Store, message: Option<&str>, session: &str) {
        if !self.files.is_empty() {
            // A retry can return an earlier message; a legacy result can also be
            // copied into an inbox without retaining this intermediate snapshot.
            // On a DB error keep evidence conservatively rather than deleting it.
            self.retained = store.result_evidence_referenced(&self.directory, message, session).unwrap_or(true);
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
        let mut references = Vec::new();
        if let Some(receipt) = &receipt {
            for reference in receipt.evidence() {
                if reference.starts_with("https://") || reference.starts_with("http://") {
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
            });
        }
        Ok(result)
    }
}
