use super::*;
use crate::development::DeliveryLink;

pub(super) const SCHEMA: &str = "
CREATE TABLE project_deliveries (
 root_task_id TEXT PRIMARY KEY REFERENCES work_items(id) ON DELETE CASCADE,
 project_id TEXT NOT NULL REFERENCES projects(id),
 data TEXT NOT NULL
);
CREATE INDEX project_deliveries_project ON project_deliveries(project_id);
";

impl Store {
    pub fn delivery_links(&self) -> Result<Vec<DeliveryLink>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT data FROM project_deliveries WHERE project_id=?1 ORDER BY rowid")?;
        let rows = stmt.query_map([self.project_key()], |r| r.get::<_, String>(0))?;
        rows.map(|row| Ok(serde_json::from_str(&row?)?)).collect()
    }
}
