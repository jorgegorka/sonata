pub mod attachments;
pub mod bridge;
pub mod bundled;
pub mod config_file;
pub mod context;
pub mod detect;
pub mod development;
pub mod efforts;
pub mod engine;
pub mod envelope;
pub mod handle;
pub mod ids;
pub mod limits;
pub mod model;
pub mod orchestration;
pub mod overview;
pub mod paths;
pub mod plan_review;
mod project_error;
pub mod provider;
pub use project_error::ProjectError;
pub mod refusal;
pub mod runtime;
pub mod schedule;
pub mod skills;
pub mod store;
pub mod user_mcp;
pub mod work_items;
pub mod workflow;

pub use refusal::Refusal;

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("{0}")]
    Orchestration(String),
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Refused(#[from] Refusal),
    #[error(transparent)]
    Project(#[from] ProjectError),
    #[error("internal error: {0}")]
    Internal(String),
}

pub type Result<T> = std::result::Result<T, CoreError>;

pub mod receipts;
