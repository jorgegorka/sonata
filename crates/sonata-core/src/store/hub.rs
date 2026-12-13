//! Read through the recorded run, never the editable catalogue entry.
use super::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct RunFilter {
    pub search: String,
    pub workflow: String,
    pub feature: String,
    pub status: String,
    pub date: String,
    pub bot: String,
    pub delivery: String,
    pub offset: u32,
}

#[derive(Serialize, Debug)]
pub struct RunRow {
    pub id: String,
    pub workflow: Option<String>,
    pub name: String,
    pub request: String,
    pub status: String,
    pub started: String,
    pub ended: Option<String>,
    pub delivery: Option<String>,
    pub step: Option<String>,
    pub bot: Option<String>,
    pub pause: Option<String>,
    pub round: Option<u32>,
}

// Resolve both task-owned and chat-initiated runs identically in summaries and history.
const OWNERS: &str = r#" WITH RECURSIVE tree(id,root) AS (
 SELECT id,id FROM work_items WHERE project_id=?1 AND parent_id IS NULL UNION ALL
 SELECT w.id,t.root FROM work_items w JOIN tree t ON w.parent_id=t.id WHERE w.project_id=?1
 ), runs AS (
 SELECT r.*,coalesce((SELECT id FROM work_items WHERE workflow_run_id=r.id AND project_id=?1 ORDER BY rowid LIMIT 1),
 (SELECT work_item_id FROM work_item_sessions WHERE session_id=r.opener_session)) AS owner
 FROM workflow_runs r WHERE project_id=?1)
"#;

impl Store {
    pub fn history(&self, q: &RunFilter) -> Result<Vec<RunRow>> {
        let db = self.conn.lock().unwrap();
        let mut stmt=db.prepare(&format!(r#"{OWNERS}

 SELECT r.id,r.workflow_id,r.name,substr(r.request,1,240),r.status,r.created_at,r.ended_at,t.root,
 json_extract(s.value,'$.name'),json_extract(s.value,'$.bot_id'),json_extract(r.pause,'$.kind'),
 CASE WHEN json_extract(s.value,'$.review') IS NOT NULL THEN v.n END
 FROM runs r LEFT JOIN tree t ON t.id=r.owner
 LEFT JOIN roadmap_feature_deliveries l ON l.delivery=t.root AND l.project_id=?1
 LEFT JOIN workflow_visits v ON v.id=(SELECT id FROM workflow_visits WHERE run_id=r.id ORDER BY ord DESC LIMIT 1)
 LEFT JOIN json_each(r.definition,'$.steps') s ON json_extract(s.value,'$.id')=coalesce(json_extract(r.pause,'$.step_id'),v.step_id)
 WHERE (?2='' OR instr(lower(r.name||' '||r.request),lower(?2))>0)
 AND (?3='' OR r.workflow_id=?3 OR r.name=?3)
 AND (?4='' OR l.feature=?4)
 AND (?5='' OR r.status=?5 OR (?5='active' AND r.status IN ('running','paused')))
 AND (?6='' OR date(r.created_at,'localtime')=?6)
 AND (?7='' OR EXISTS (SELECT 1 FROM workflow_run_sessions rs WHERE rs.run_id=r.id AND rs.bot_id=?7)
 OR EXISTS(SELECT 1 FROM json_each(r.definition,'$.steps') b JOIN workflow_visits bv ON bv.step_id=json_extract(b.value,'$.id') AND bv.run_id=r.id WHERE json_extract(b.value,'$.bot_id')=?7))
 AND (?8='' OR t.root=?8) ORDER BY r.created_at DESC,r.id DESC LIMIT 26 OFFSET ?9"#))?;
        let rows = stmt
            .query_map(
                params![
                    self.project_key(),
                    q.search,
                    q.workflow,
                    q.feature,
                    q.status,
                    q.date,
                    q.bot,
                    q.delivery,
                    q.offset
                ],
                |r| {
                    Ok(RunRow {
                        id: r.get(0)?,
                        workflow: r.get(1)?,
                        name: r.get(2)?,
                        request: r.get(3)?,
                        status: r.get(4)?,
                        started: r.get(5)?,
                        ended: r.get(6)?,
                        delivery: r.get(7)?,
                        step: r.get(8)?,
                        bot: r.get(9)?,
                        pause: r.get(10)?,
                        round: r.get(11)?,
                    })
                },
            )?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    pub(crate) fn run_summaries(&self) -> Result<Vec<Value>> {
        let db = self.conn.lock().unwrap();
        let mut stmt = db.prepare(&format!(
            r#"{OWNERS}
            SELECT r.id,r.workflow_id,r.name,r.status,r.created_at,r.ended_at,json_extract(r.pause,'$.kind'),
              (SELECT run_id FROM workflow_visits WHERE session_id=r.opener_session LIMIT 1),
              (SELECT max(coalesce(ended_at,started_at)) FROM workflow_visits WHERE run_id=r.id),
              t.root,r.root_session
            FROM runs r LEFT JOIN tree t ON t.id=r.owner ORDER BY r.created_at DESC,r.id DESC"#
        ))?;
        let rows = stmt
            .query_map([self.project_key()], |r| {
                let field = |n: usize| r.get::<_, Option<String>>(n);
                Ok(json!({
                    "id":field(0)?, "workflow":field(1)?, "name":field(2)?, "status":field(3)?,
                    "started":field(4)?, "ended":field(5)?, "pause":field(6)?, "parent":field(7)?,
                    "activity":field(8)?, "delivery":field(9)?, "session":field(10)?
                }))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    pub(crate) fn documents(&self, run: Option<&str>) -> Result<Vec<Document>> {
        let db = self.conn.lock().unwrap();
        // Include the original inputs and draft revisions even when no approval was reached.
        let mut stmt = db.prepare(
            r#"
 SELECT v.run_id,v.ord,v.request_message,coalesce(a.artifacts,m.attachments,'[]'),v.started_at,
 a.status,a.decided_by,a.decided_at,a.comment,a.id,a.step_id,v.outcome,NULL,
 EXISTS (SELECT 1 FROM work_items w WHERE w.project_id=r.project_id AND w.workflow_run_id=r.id
         AND w.followup_session_id IS NOT NULL AND r.ended_at IS NOT NULL)
 FROM workflow_visits v JOIN workflow_runs r ON r.id=v.run_id
 LEFT JOIN workflow_approvals a ON a.visit_id=v.id AND a.run_id=r.id
 LEFT JOIN messages m ON m.id=v.request_message
 WHERE r.project_id=?1 AND (?2 IS NULL OR r.id=?2) AND (a.id IS NOT NULL OR (v.ord=1 AND r.opener_session IS NULL AND r.request_files!='[]'))
 UNION ALL
 SELECT v.run_id,v.ord,m.id,m.attachments,v.ended_at,NULL,NULL,NULL,NULL,NULL,NULL,NULL,m.receipts,0
 FROM workflow_visits v JOIN workflow_runs r ON r.id=v.run_id JOIN messages m ON m.id=v.result_message
 WHERE r.project_id=?1 AND (?2 IS NULL OR r.id=?2) AND m.attachments!='[]'
 AND (v.step_id='spec' OR EXISTS(SELECT 1 FROM json_each(m.receipts) j WHERE json_extract(j.value,'$.session_id')=v.session_id
 AND json_extract(j.value,'$.report.stage') IN ('define_spec','review_spec')))
 ORDER BY 1,2"#,
        )?;
        let rows = stmt
            .query_map(params![self.project_key(), run], |r| {
                let status: Option<String> = r.get(5)?;
                let by: Option<String> = r.get(6)?;
                let decided: Option<String> = r.get(7)?;
                let approved = status.as_deref() == Some("approved")
                    && by.as_deref() == Some(USER)
                    && decided.is_some()
                    && r.get::<_, Option<String>>(11)?.as_deref() == Some("approved");
                let files: Vec<Attachment> = from_json("artifacts", &r.get::<_, String>(3)?)?;
                let deliverables = r
                    .get::<_, Option<String>>(12)?
                    .map(|s| {
                        let receipts: Vec<crate::receipts::RecordedReceipt> = from_json("receipts", &s)?;
                        Ok::<_, rusqlite::Error>(crate::workflow::gates::deliverables(&files, &receipts))
                    })
                    .transpose()?;
                Ok(Document {
                    run: r.get(0)?,
                    ord: r.get(1)?,
                    message: r.get(2)?,
                    files,
                    deliverables,
                    date: r.get(4)?,
                    status: if !approved && status.as_deref() == Some("approved") {
                        Some("unknown".into())
                    } else {
                        status
                    },
                    by,
                    decided,
                    comment: r.get(8)?,
                    approval: r.get(9)?,
                    step: r.get(10)?,
                    reopened: r.get(13)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    pub(crate) fn checks(&self) -> Result<Vec<Check>> {
        let db = self.conn.lock().unwrap();
        // Do not attribute a carried receipt from another step to this visit.
        let mut stmt = db.prepare(
            r#"
 SELECT v.run_id,v.ord,v.step_id,v.session_id,v.result_message,v.outcome,v.verdict,coalesce(v.ended_at,v.started_at),
 json_extract(s.value,'$.name'),coalesce(json_extract(s.value,'$.bot_id'),''),json_extract(s.value,'$.verdict.covers_approved'),
 (SELECT j.value FROM json_each(m.receipts) j WHERE json_extract(j.value,'$.session_id')=v.session_id
 AND coalesce(json_extract(j.value,'$.stamp.run_id'),v.run_id)=v.run_id ORDER BY j.key DESC LIMIT 1),
 v.ended_at IS NULL, json_extract(s.value,'$.review') IS NOT NULL, json_extract(s.value,'$.verdict.proves') IS NOT NULL,
 v.n, EXISTS (SELECT 1 FROM workflow_decisions d WHERE d.visit_id=v.id AND d.kind='override' AND d.status='answered')
 FROM workflow_runs r JOIN workflow_visits v ON v.run_id=r.id
 JOIN json_each(r.definition,'$.steps') s ON json_extract(s.value,'$.id')=v.step_id
 LEFT JOIN messages m ON m.id=v.result_message
 WHERE r.project_id=?1 AND (v.verdict IS NOT NULL OR m.receipts!='[]' OR json_extract(s.value,'$.review') IS NOT NULL
 OR json_extract(s.value,'$.verdict') IS NOT NULL)
 ORDER BY v.run_id,v.ord"#,
        )?;
        let rows = stmt
            .query_map([self.project_key()], |r| {
                Ok(Check {
                    run: r.get(0)?,
                    ord: r.get(1)?,
                    step: r.get(2)?,
                    message: r.get(4)?,
                    outcome: r.get(5)?,
                    verdict: r.get(6)?,
                    date: r.get(7)?,
                    name: r.get(8)?,
                    bot: r.get(9)?,
                    covers: r.get::<_, Option<bool>>(10)?.unwrap_or(false),
                    receipt: r.get::<_, Option<String>>(11)?.map(|s| from_json("receipt", &s)).transpose()?,
                    open: r.get(12)?,
                    review: r.get(13)?,
                    proof: r.get(14)?,
                    round: r.get(15)?,
                    overridden: r.get(16)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }
    pub(crate) fn decisions(&self, run: &str) -> Result<Vec<Value>> {
        self.check_owner("workflow_runs", run)?;
        let db = self.conn.lock().unwrap();
        let mut stmt = db.prepare(
            "SELECT visit_id,question,answer,status,answered_at FROM workflow_decisions WHERE run_id=?1 ORDER BY rowid",
        )?;
        let rows=stmt.query_map([run],|r|Ok(json!({"visit":r.get::<_,String>(0)?,"question":r.get::<_,String>(1)?,"answer":r.get::<_,Option<String>>(2)?,"status":r.get::<_,String>(3)?,"date":r.get::<_,Option<String>>(4)?})))?.collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }
}

#[derive(Serialize)]
pub(crate) struct Document {
    pub run: String,
    pub ord: i64,
    pub message: String,
    pub files: Vec<Attachment>,
    #[serde(skip)]
    pub deliverables: Option<Vec<Attachment>>,
    pub date: String,
    pub status: Option<String>,
    pub by: Option<String>,
    pub decided: Option<String>,
    pub comment: Option<String>,
    pub approval: Option<String>,
    pub step: Option<String>,
    #[serde(skip)]
    pub reopened: bool,
}
pub(crate) struct Check {
    pub run: String,
    pub ord: i64,
    pub step: String,
    pub message: Option<String>,
    pub outcome: Option<String>,
    pub verdict: Option<String>,
    pub date: String,
    pub name: String,
    pub bot: String,
    pub covers: bool,
    pub receipt: Option<crate::receipts::RecordedReceipt>,
    pub open: bool,
    pub review: bool,
    pub proof: bool,
    pub round: u32,
    pub overridden: bool,
}
