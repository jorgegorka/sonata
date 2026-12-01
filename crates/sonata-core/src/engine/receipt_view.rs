use super::*;

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ReceiptArtifactState {
    pub receipt_id: String,
    pub index: usize,
    pub available: bool,
}

impl Engine {
    pub fn receipt_records(&self, message_id: &str) -> Result<Vec<crate::receipts::RecordedReceipt>> {
        Ok(self.store.get_message(message_id)?.ok_or_else(|| Refusal::MessageNotFound(message_id.into()))?.receipts)
    }

    pub fn receipt_artifacts(&self, message_id: &str) -> Result<Vec<ReceiptArtifactState>> {
        let message = self.store.get_message(message_id)?.ok_or_else(|| Refusal::MessageNotFound(message_id.into()))?;
        Ok(message
            .receipts
            .iter()
            .flat_map(|receipt| {
                receipt.artifacts.iter().enumerate().map(|(index, binding)| ReceiptArtifactState {
                    receipt_id: receipt.id.clone(),
                    index,
                    available: Path::new(&binding.attachment.path).is_file(),
                })
            })
            .collect())
    }

    pub fn receipt_artifact_path(&self, message_id: &str, receipt_id: &str, index: usize) -> Result<PathBuf> {
        Ok(PathBuf::from(self.receipt_artifact(message_id, receipt_id, index)?.path))
    }

    pub fn receipt_artifact(&self, message_id: &str, receipt_id: &str, index: usize) -> Result<Attachment> {
        let message = self.store.get_message(message_id)?.ok_or_else(|| Refusal::MessageNotFound(message_id.into()))?;
        let binding = message
            .receipts
            .iter()
            .find(|r| r.id == receipt_id)
            .and_then(|r| r.artifacts.get(index))
            .ok_or_else(|| Refusal::AttachmentNotFound { message: message_id.into(), index })?;
        Ok(binding.attachment.clone())
    }
}
