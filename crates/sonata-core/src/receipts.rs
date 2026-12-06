//! Engine-recorded provenance, kept separate from agent assertions.
use crate::model::{Attachment, Provider};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvidenceBinding {
    pub reference: String,
    pub attachment: Attachment,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordedReceipt {
    pub id: String,
    pub submitted_at: String,
    pub bot_id: String,
    pub session_id: String,
    pub provider: Provider,
    pub model: Option<String>,
    pub report: bridge_proto::receipt::Receipt,
    pub artifacts: Vec<EvidenceBinding>,
    /// None for a receipt handed in outside a workflow step, and for one recorded before Sonata stamped receipts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stamp: Option<Stamp>,
}

/// What Sonata recorded about a receipt handed in at a workflow step; never from the bot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    pub run_id: String,
    /// The step's name at the time.
    pub step: String,
    /// `<run id>/<review step id>`, when the step is a loop's review step.
    #[serde(default)]
    pub scope_key: Option<String>,
    /// The review step's round, counted as the run's glance counts it.
    #[serde(default)]
    pub review_round: Option<u32>,
    /// The delivery's copy of the code as Sonata read it, when the run works in one.
    #[serde(default)]
    pub candidate: Option<bridge_proto::receipt::Candidate>,
}

pub(crate) fn extend_unique(target: &mut Vec<RecordedReceipt>, receipts: &[RecordedReceipt]) {
    for receipt in receipts {
        if !target.iter().any(|existing| existing.id == receipt.id) {
            target.push(receipt.clone());
        }
    }
}

/// A transport retry gets fresh snapshot paths and receipt IDs. Compare submitted
/// content, while refusing changed reports or changed attachment bytes.
pub(crate) fn same_submission(
    message: &crate::model::Message,
    body: &str,
    files: &[Attachment],
    receipts: &[RecordedReceipt],
) -> bool {
    message.body == body
        && message.attachments.len() == files.len()
        && message.attachments.iter().zip(files).all(|(a, b)| match (&a.sha256, &b.sha256) {
            (Some(a_hash), Some(b_hash)) => a.name == b.name && a_hash == b_hash,
            _ => a == b,
        })
        && message.receipts.iter().map(|r| &r.report).eq(receipts.iter().map(|r| &r.report))
}
