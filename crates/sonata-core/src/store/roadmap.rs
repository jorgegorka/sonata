//! Project-owned planning metadata. No scheduler reads these tables.
use super::*;
use crate::orchestration::invalid;
use serde::{Deserialize, Serialize};

pub(super) const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS roadmap_milestones (
 project_id TEXT NOT NULL REFERENCES projects(id), id TEXT NOT NULL, title TEXT NOT NULL, target TEXT,
 PRIMARY KEY(project_id,id)
);
CREATE TABLE IF NOT EXISTS roadmap_features (
 project_id TEXT NOT NULL REFERENCES projects(id), id TEXT NOT NULL, title TEXT NOT NULL, description TEXT NOT NULL,
 priority INTEGER NOT NULL CHECK(priority BETWEEN 1 AND 4), position TEXT NOT NULL CHECK(position IN ('now','next','later')),
 ordering INTEGER NOT NULL, milestone TEXT, starts TEXT, target TEXT, completed_at TEXT, archived_at TEXT, updated_at TEXT NOT NULL,
 PRIMARY KEY(project_id,id), FOREIGN KEY(project_id,milestone) REFERENCES roadmap_milestones(project_id,id)
);
CREATE UNIQUE INDEX IF NOT EXISTS roadmap_root ON work_items(project_id,id);
CREATE TABLE IF NOT EXISTS roadmap_feature_deliveries (
 project_id TEXT NOT NULL, feature TEXT NOT NULL, delivery TEXT PRIMARY KEY,
 FOREIGN KEY(project_id,feature) REFERENCES roadmap_features(project_id,id),
 FOREIGN KEY(project_id,delivery) REFERENCES work_items(project_id,id) ON DELETE CASCADE
);
CREATE TABLE IF NOT EXISTS roadmap_dependencies (
 project_id TEXT NOT NULL, feature TEXT NOT NULL, prerequisite TEXT NOT NULL,
 PRIMARY KEY(project_id,feature,prerequisite),
 FOREIGN KEY(project_id,feature) REFERENCES roadmap_features(project_id,id),
 FOREIGN KEY(project_id,prerequisite) REFERENCES roadmap_features(project_id,id)
);
CREATE TRIGGER IF NOT EXISTS roadmap_cycle BEFORE INSERT ON roadmap_dependencies BEGIN
 SELECT RAISE(ABORT,'Circular roadmap dependency') WHERE EXISTS (
 WITH RECURSIVE ancestors(id) AS (SELECT NEW.prerequisite UNION
 SELECT d.prerequisite FROM roadmap_dependencies d JOIN ancestors a ON a.id=d.feature WHERE d.project_id=NEW.project_id)
 SELECT 1 FROM ancestors WHERE id=NEW.feature);
END;
CREATE INDEX IF NOT EXISTS workflow_history ON workflow_runs(project_id,created_at DESC,id DESC);
"#;

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Change {
    Feature {
        id: Option<String>,
        title: String,
        description: String,
        priority: u8,
        position: String,
        milestone: Option<String>,
        starts: Option<String>,
        target: Option<String>,
        dependencies: Vec<String>,
    },
    Milestone {
        id: Option<String>,
        title: String,
        target: Option<String>,
    },
    RemoveMilestone {
        id: String,
    },
    Move {
        id: String,
        position: String,
        before: Option<String>,
    },
    Complete {
        id: String,
        value: bool,
    },
    Archive {
        id: String,
        value: bool,
    },
    Link {
        delivery: String,
        feature: Option<String>,
    },
}
#[derive(Serialize, Debug)]
pub struct Roadmap {
    pub features: Vec<Feature>,
    pub milestones: Vec<Milestone>,
    pub deliveries: Vec<Delivery>,
}
#[derive(Serialize, Debug)]
pub struct Feature {
    pub id: String,
    pub title: String,
    pub description: String,
    pub priority: u8,
    pub position: String,
    pub milestone: Option<String>,
    pub starts: Option<String>,
    pub target: Option<String>,
    pub completed_at: Option<String>,
    pub archived_at: Option<String>,
    pub updated_at: String,
    pub dependencies: Vec<String>,
}
#[derive(Serialize, Debug)]
pub struct Milestone {
    pub id: String,
    pub title: String,
    pub target: Option<String>,
}
#[derive(Serialize, Debug)]
pub struct Delivery {
    pub id: String,
    pub title: String,
    pub state: String,
    pub outcome: Option<String>,
    pub run: Option<String>,
    pub feature: Option<String>,
    pub manual: bool,
}

pub(super) fn link(conn: &Connection, project: &str, delivery: &str, feature: &str) -> Result<()> {
    let added = conn.execute(
        "INSERT INTO roadmap_feature_deliveries(project_id,delivery,feature)
 SELECT ?1,w.id,f.id FROM roadmap_features f JOIN work_items w ON w.project_id=f.project_id
 WHERE f.project_id=?1 AND f.id=?3 AND f.archived_at IS NULL AND w.id=?2 AND w.parent_id IS NULL",
        params![project, delivery, feature],
    )?;
    if added != 1 {
        return Err(invalid("Select an active feature and a root task in this project."));
    }
    Ok(())
}
fn required(count: usize) -> Result<()> {
    if count != 1 {
        return Err(invalid("Roadmap record no longer available."));
    }
    Ok(())
}
fn date(value: Option<String>) -> Result<Option<String>> {
    value
        .map(|s| {
            chrono::NaiveDate::parse_from_str(&s, "%Y-%m-%d")
                .map(|d| d.to_string())
                .map_err(|_| invalid("Invalid date."))
        })
        .transpose()
}
fn title_of(title: &str) -> Result<&str> {
    if title.trim().is_empty() {
        return Err(invalid("A title is required."));
    }
    Ok(title.trim())
}
impl Store {
    pub fn roadmap(&self) -> Result<Roadmap> {
        let p = self.project_key();
        let db = self.conn.lock().unwrap();
        let features = db.prepare(
            "SELECT id,title,description,priority,position,milestone,starts,target,completed_at,archived_at,updated_at,
             (SELECT json_group_array(prerequisite) FROM roadmap_dependencies d
               WHERE d.project_id=f.project_id AND d.feature=f.id)
             FROM roadmap_features f WHERE project_id=?1 ORDER BY ordering,id"
        )?.query_map([p], |r| {
            Ok(Feature {
                id: r.get(0)?, title: r.get(1)?, description: r.get(2)?, priority: r.get(3)?,
                position: r.get(4)?, milestone: r.get(5)?, starts: r.get(6)?, target: r.get(7)?,
                completed_at: r.get(8)?, archived_at: r.get(9)?, updated_at: r.get(10)?,
                dependencies: from_json("dependencies", &r.get::<_, String>(11)?)?,
            })
        })?.collect::<rusqlite::Result<_>>()?;
        let milestones = db.prepare(
            "SELECT id,title,target FROM roadmap_milestones WHERE project_id=?1 ORDER BY target IS NULL,target,title"
        )?.query_map([p], |r| {
            Ok(Milestone { id: r.get(0)?, title: r.get(1)?, target: r.get(2)? })
        })?.collect::<rusqlite::Result<_>>()?;
        // Chats also have a root work item. Only show deliveries, pending workflows,
        // and roots that actually own a workflow or have been linked explicitly.
        let deliveries = db
            .prepare(
                "WITH RECURSIVE owners(id) AS (
               SELECT ws.work_item_id FROM workflow_runs r JOIN work_item_sessions ws ON ws.session_id=r.opener_session
               WHERE r.project_id=?1
               UNION SELECT id FROM work_items WHERE project_id=?1 AND workflow_run_id IS NOT NULL
               UNION SELECT w.parent_id FROM work_items w JOIN owners o ON o.id=w.id
                     WHERE w.project_id=?1 AND w.parent_id IS NOT NULL
             )
             SELECT w.id,w.title,w.state,w.outcome,w.workflow_run_id,l.feature,w.manual_start
             FROM work_items w LEFT JOIN roadmap_feature_deliveries l ON l.delivery=w.id AND l.project_id=w.project_id
             WHERE w.project_id=?1 AND w.parent_id IS NULL AND (l.feature IS NOT NULL OR w.id IN owners
               OR w.id IN (SELECT root_task_id FROM project_deliveries WHERE project_id=?1)
               OR json_extract(w.execution,'$.assignment.kind')='workflow')
             ORDER BY w.created_at DESC,w.id DESC",
            )?
            .query_map([p], |r| {
                Ok(Delivery {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    state: r.get(2)?,
                    outcome: r.get(3)?,
                    run: r.get(4)?,
                    feature: r.get(5)?,
                    manual: r.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Roadmap { features, milestones, deliveries })
    }

    pub fn change_roadmap(&self, change: Change) -> Result<String> {
        self.require_active()?;
        let p = self.project_key();
        let mut db = self.conn.lock().unwrap();
        let tx = db.transaction()?;
        let at = now();
        let id = match change {
            Change::Feature { id, title, description, priority, position, milestone, starts, target, dependencies } => {
                let starts = date(starts)?;
                let target = date(target)?;
                if starts.as_ref().zip(target.as_ref()).is_some_and(|(s, t)| s > t) {
                    return Err(invalid("Target date precedes start date."));
                }
                let title = title_of(&title)?;

                let creating = id.is_none();
                let id = id.unwrap_or_else(new_id);
                let sql = if creating {
                    "INSERT INTO roadmap_features(project_id,id,title,description,priority,position,milestone,starts,target,updated_at,ordering)
 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,(SELECT coalesce(max(ordering),0)+1 FROM roadmap_features WHERE project_id=?1))"
                } else {
                    "UPDATE roadmap_features SET title=?3,description=?4,priority=?5,position=?6,milestone=?7,starts=?8,target=?9,updated_at=?10 WHERE project_id=?1 AND id=?2"
                };
                required(tx.execute(
                    sql,
                    params![p, id, title, description, priority, position, milestone, starts, target, at],
                )?)?;
                tx.execute("DELETE FROM roadmap_dependencies WHERE project_id=?1 AND feature=?2", params![p, id])?;
                for dep in dependencies {
                    tx.execute("INSERT INTO roadmap_dependencies VALUES(?1,?2,?3)", params![p, id, dep])?;
                }
                id
            }
            Change::Milestone { id, title, target } => {
                let sql = if id.is_some() {
                    "UPDATE roadmap_milestones SET title=?3,target=?4 WHERE project_id=?1 AND id=?2"
                } else {
                    "INSERT INTO roadmap_milestones VALUES(?1,?2,?3,?4)"
                };
                let id = id.unwrap_or_else(new_id);
                required(tx.execute(sql, params![p, id, title_of(&title)?, date(target)?])?)?;
                id
            }
            Change::RemoveMilestone { id } => {
                tx.execute(
                    "UPDATE roadmap_features SET milestone=NULL WHERE project_id=?1 AND milestone=?2",
                    params![p, id],
                )?;
                required(tx.execute("DELETE FROM roadmap_milestones WHERE project_id=?1 AND id=?2", params![p, id])?)?;
                id
            }
            Change::Move { id, position, before } => {
                let order: i64 = if let Some(other) = before {
                    tx.query_row(
                        "SELECT ordering FROM roadmap_features WHERE project_id=?1 AND id=?2",
                        params![p, other],
                        |r| r.get(0),
                    )?
                } else {
                    tx.query_row(
                        "SELECT coalesce(max(ordering),0)+1 FROM roadmap_features WHERE project_id=?1",
                        [p],
                        |r| r.get(0),
                    )?
                };
                tx.execute(
                    "UPDATE roadmap_features SET ordering=ordering+1 WHERE project_id=?1 AND ordering>=?2",
                    params![p, order],
                )?;
                required(tx.execute("UPDATE roadmap_features SET ordering=?3,position=?4,updated_at=?5 WHERE project_id=?1 AND id=?2 AND completed_at IS NULL AND archived_at IS NULL",params![p,id,order,position,at])?)?;
                id
            }
            Change::Complete { id, value } => {
                required(tx.execute("UPDATE roadmap_features SET completed_at=?3,updated_at=?4 WHERE project_id=?1 AND id=?2 AND archived_at IS NULL",params![p,id,value.then_some(&at),at])?)?;
                id
            }
            Change::Archive { id, value } => {
                required(tx.execute(
                    "UPDATE roadmap_features SET archived_at=?3,updated_at=?4 WHERE project_id=?1 AND id=?2",
                    params![p, id, value.then_some(&at), at],
                )?)?;
                id
            }
            Change::Link { delivery, feature } => {
                let n = tx.execute(
                    "DELETE FROM roadmap_feature_deliveries WHERE project_id=?1 AND delivery=?2",
                    params![p, delivery],
                )?;
                if let Some(feature) = feature {
                    link(&tx, p, &delivery, &feature)?;
                } else {
                    required(n)?;
                }
                delivery
            }
        };
        tx.commit()?;
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn feature(id: Option<String>, dep: &str) -> Change {
        Change::Feature {
            id,
            title: "CSV".into(),
            description: "".into(),
            priority: 1,
            position: "later".into(),
            milestone: None,
            starts: None,
            target: None,
            dependencies: if dep.is_empty() { vec![] } else { vec![dep.into()] },
        }
    }
    #[test]
    fn scoped_links_and_cycles() {
        let db = Store::open_in_memory().unwrap();
        db.conn.lock().unwrap().execute_batch("INSERT INTO projects(id,name,default_provider,created_at,updated_at) VALUES('other','Other','claude','t','t');
 INSERT INTO work_items(id,project_id,title,state,created_at) VALUES('d','default','D','pending','t');
 INSERT INTO work_items(id,project_id,title,state,created_at,parent_id) VALUES('child','default','C','pending','t','d');").unwrap();
        assert!(db.roadmap().unwrap().deliveries.is_empty(), "ordinary chats are not unassigned deliveries");
        let other = db.scoped("other");
        let a = db.change_roadmap(feature(None, "")).unwrap();
        let b = db.change_roadmap(feature(None, &a)).unwrap();
        let c = db.change_roadmap(feature(None, &b)).unwrap();
        assert!(db.change_roadmap(feature(Some(a.clone()), &c)).is_err());
        assert!(other.change_roadmap(feature(None, &a)).is_err());
        assert!(other.change_roadmap(feature(Some(a.clone()), "")).is_err());
        assert!(other.roadmap().unwrap().features.is_empty());
        let remote = other.change_roadmap(feature(None, "")).unwrap();
        let link = |task: &str, id: &str| Change::Link { feature: Some(id.into()), delivery: task.into() };
        db.change_roadmap(link("d", &a)).unwrap();
        assert!(db.change_roadmap(link("child", &a)).is_err());
        assert!(db.change_roadmap(link("d", &remote)).is_err());
        assert!(other.change_roadmap(link("d", &remote)).is_err());
        assert_eq!(db.roadmap().unwrap().deliveries[0].feature.as_ref(), Some(&a));
        assert!(other.roadmap().unwrap().deliveries.is_empty());
        db.change_roadmap(link("d", &b)).unwrap();
        assert_eq!(db.roadmap().unwrap().deliveries[0].feature.as_ref(), Some(&b));
    }
    #[test]
    fn history_is_scoped_paginated_and_survives_catalogue_deletion() {
        let db = Store::open_in_memory().unwrap();
        db.conn.lock().unwrap().execute_batch(r#"INSERT INTO projects(id,name,default_provider,created_at,updated_at) VALUES('other','Other','claude','t','t');
 INSERT INTO workflows(id,name,definition,created_at,updated_at) VALUES('w','Custom','{}','t','t');
 WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<30)
 INSERT INTO workflow_runs(id,workflow_id,name,definition,request,status,created_at)
 SELECT printf('%02d',i),'w','Saved','{"version":1,"start":null,"steps":[]}','CSV','finished','2026-01-01' FROM n;
 DELETE FROM workflows WHERE id='w';"#).unwrap();
        let mut q = super::super::hub::RunFilter { search: "csv".into(), ..Default::default() };
        assert_eq!(db.history(&q).unwrap().len(), 26);
        assert!(db.scoped("other").history(&q).unwrap().is_empty());
        assert!(db.get_run("30").unwrap().unwrap().workflow_id.is_none());
        q.offset = 25;
        let last = db.history(&q).unwrap();
        assert_eq!(last.len(), 5);
        assert_eq!(last[0].name, "Saved");
        q.status = "paused".into();
        assert!(db.history(&q).unwrap().is_empty());
    }
}
