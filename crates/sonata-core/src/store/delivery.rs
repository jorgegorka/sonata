//! Each project's delivery settings, and the copies of the code its tasks work in.
use super::*;

/// Migration 20 only adds tables, so a database rewound to an older version still has them and opens.
/// `probe` is the setup check's state; `delivery_workspaces` holds the tasks' copies of the code.
pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS project_delivery_settings (
  project_id TEXT PRIMARY KEY REFERENCES projects(id),
  settings TEXT NOT NULL,
  probe TEXT,
  updated_at TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS delivery_workspaces (
  work_item_id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id),
  repository TEXT NOT NULL, path TEXT NOT NULL UNIQUE,
  branch TEXT NOT NULL, base_branch TEXT NOT NULL, base_sha TEXT NOT NULL,
  status TEXT NOT NULL CHECK (status IN ('creating','ready','removed','failed')),
  leftovers TEXT, error TEXT, created_at TEXT NOT NULL, removed_at TEXT);
CREATE INDEX IF NOT EXISTS delivery_workspaces_open
  ON delivery_workspaces(status) WHERE status != 'removed';
";

impl Store {
    pub fn delivery_settings(&self) -> Result<Option<DeliverySettings>> {
        let conn = self.conn.lock().unwrap();
        let json: Option<String> = conn
            .query_row(
                "SELECT settings FROM project_delivery_settings WHERE project_id = ?1",
                [self.project_key()],
                |r| r.get(0),
            )
            .optional()?;
        Ok(json.map(|json| serde_json::from_str(&json)).transpose()?)
    }

    /// Saves the settings and keeps the setup check's state: the check tells by the settings when it is outdated.
    pub fn save_delivery_settings(&self, settings: &DeliverySettings) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "INSERT INTO project_delivery_settings (project_id, settings, updated_at) VALUES (?1, ?2, ?3) \
             ON CONFLICT(project_id) DO UPDATE SET settings = excluded.settings, updated_at = excluded.updated_at",
            params![self.project_key(), serde_json::to_string(settings)?, now()],
        )?;
        Ok(())
    }
}
