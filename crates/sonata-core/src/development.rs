//! The earlier Development pack's deliveries: the work a coordinator registered, and its stage workflows by name.
//! The Overview lists them under "Earlier deliveries" and no longer tracks them.
use bridge_proto::receipt::Stage;
use serde::{Deserialize, Serialize};

pub use crate::workflow::requirements::requirement_ids;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeliveryLink {
    pub root_task_id: String,
    pub title: String,
    pub task_ids: Vec<String>,
    pub state_path: Option<String>,
}

/// The stage of a workflow of the earlier Development pack, by its exact name; None for any other workflow.
pub fn workflow_stage(name: &str) -> Option<Stage> {
    Some(match name {
        "Dev: Define spec" => Stage::DefineSpec,
        "Dev: Review spec" => Stage::ReviewSpec,
        "Dev: Break down spec" => Stage::BreakDownSpec,
        "Dev: Implement change" => Stage::ImplementChange,
        "Dev: Review change" => Stage::ReviewChange,
        "Dev: Verify completion" => Stage::VerifyCompletion,
        "Dev: Prepare PR" => Stage::PreparePr,
        "Dev: Deliver batch" => Stage::DeliverBatch,
        _ => return None,
    })
}
