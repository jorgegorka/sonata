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

    pub fn save_delivery_link(&self, link: &DeliveryLink) -> Result<()> {
        self.require_active()?;
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        for id in std::iter::once(&link.root_task_id).chain(&link.task_ids) {
            let belongs: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM work_items WHERE id=?1 AND project_id=?2)",
                params![id, self.project_key()],
                |r| r.get(0),
            )?;
            if !belongs {
                return Err(crate::ProjectError::Mismatch.into());
            }
        }
        // Moving an independently tracked root into this delivery preserves its tasks.
        // The engine has already checked that it does not hide another live coordinator.
        for id in &link.task_ids {
            tx.execute(
                "DELETE FROM project_deliveries WHERE root_task_id=?1 AND project_id=?2",
                params![id, self.project_key()],
            )?;
        }
        tx.execute("INSERT INTO project_deliveries VALUES (?1,?2,?3) ON CONFLICT(root_task_id) DO UPDATE SET data=excluded.data",
            params![link.root_task_id, self.project_key(), serde_json::to_string(link)?])?;
        tx.commit()?;
        Ok(())
    }
}
