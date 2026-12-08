//! Each delivery's draft pull request, and each project branch's: what Sonata's last attempt to open or update it
//! did (`engine/publication.rs`).
use super::*;

/// Migration 23 only adds a table, so a database rewound to an older version still has it and opens. One row per
/// delivery: each attempt overwrites the last, keeping when the first began.
pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS delivery_publications (
  work_item_id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id),
  forge TEXT NOT NULL, repository TEXT NOT NULL, remote TEXT NOT NULL, remote_url TEXT NOT NULL,
  branch TEXT NOT NULL, target TEXT NOT NULL, head_sha TEXT, title TEXT, body_sha256 TEXT,
  state TEXT NOT NULL CHECK (state IN ('pushing','creating','created','found','uncertain','failed')),
  url TEXT, error TEXT, created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
";

/// Migration 24: whether an open pull request Sonata found lacks the reviewed changes (`DeliveryPublication::behind`).
/// It only adds the column when it is missing, so a database rewound to an older version still opens.
pub(super) fn behind(conn: &Connection) -> rusqlite::Result<()> {
    add_column(conn, "delivery_publications", "behind", "INTEGER NOT NULL DEFAULT 0")
}

/// Migration 28 only adds a table, so a database rewound to an older version still has it and opens. One row per
/// project branch (`docs/development/project-branch.md` §4.6): each attempt overwrites the last, keeping when the
/// first began. A branch's row is never deleted, as its publication's row points at it.
pub(super) const BRANCH_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS branch_publications (
  branch_id TEXT PRIMARY KEY REFERENCES project_branches(id),
  project_id TEXT NOT NULL REFERENCES projects(id),
  forge TEXT NOT NULL, repository TEXT NOT NULL, remote TEXT NOT NULL, remote_url TEXT NOT NULL,
  branch TEXT NOT NULL, target TEXT NOT NULL,
  number TEXT, opened INTEGER NOT NULL DEFAULT 0,
  head_sha TEXT, head_turn TEXT, title TEXT, body_sha256 TEXT,
  state TEXT NOT NULL CHECK (state IN ('pushing','creating','created','found','editing',
    'updated','uncertain','failed','closed','merged')),
  url TEXT, error TEXT, behind INTEGER NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
";

const COLUMNS: &str = "work_item_id, project_id, forge, repository, remote, remote_url, branch, target, head_sha, \
                       title, body_sha256, state, url, error, created_at, updated_at, behind";

const BRANCH_COLUMNS: &str = "branch_id, project_id, forge, repository, remote, remote_url, branch, target, number, \
                              opened, head_sha, head_turn, title, body_sha256, state, url, error, behind, created_at, \
                              updated_at";

impl Store {
    /// The publication of this project's delivery `work_item`, if Sonata ever tried to open its pull request.
    pub fn delivery_publication(&self, work_item: &str) -> Result<Option<DeliveryPublication>> {
        let conn = self.conn.lock().unwrap();
        let sql = format!("SELECT {COLUMNS} FROM delivery_publications WHERE work_item_id = ?1 AND project_id = ?2");
        Ok(conn.query_row(&sql, params![work_item, self.project_key()], from_row).optional()?)
    }

    /// The publications of this project's deliveries.
    pub fn delivery_publications(&self) -> Result<Vec<DeliveryPublication>> {
        let conn = self.conn.lock().unwrap();
        let mut rows = conn.prepare(&format!("SELECT {COLUMNS} FROM delivery_publications WHERE project_id = ?1"))?;
        let found = rows.query_map([self.project_key()], from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(found)
    }

    /// Records `publication` as its delivery's, in place of the last attempt's; the first attempt's `created_at`
    /// stays.
    pub fn save_delivery_publication(&self, publication: &DeliveryPublication) -> Result<()> {
        let error = publication.error.as_ref().map(serde_json::to_string).transpose()?;
        let forge = serde_json::to_value(publication.forge)?;
        self.conn.lock().unwrap().execute(
            &format!(
                "INSERT INTO delivery_publications ({COLUMNS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17) \
                 ON CONFLICT(work_item_id) DO UPDATE SET project_id = excluded.project_id, forge = excluded.forge, \
                 repository = excluded.repository, remote = excluded.remote, remote_url = excluded.remote_url, \
                 branch = excluded.branch, target = excluded.target, head_sha = excluded.head_sha, \
                 title = excluded.title, body_sha256 = excluded.body_sha256, state = excluded.state, \
                 url = excluded.url, error = excluded.error, updated_at = excluded.updated_at, behind = excluded.behind"
            ),
            params![
                publication.work_item_id,
                publication.project_id,
                forge.as_str(),
                publication.repository,
                publication.remote,
                publication.remote_url,
                publication.branch,
                publication.target,
                publication.head_sha,
                publication.title,
                publication.body_sha256,
                publication.state.as_str(),
                publication.url,
                error,
                publication.created_at,
                publication.updated_at,
                publication.behind
            ],
        )?;
        Ok(())
    }

    /// At startup, in every project: an attempt an earlier run left pushing stopped before it opened anything, so it
    /// becomes `failed` with `pushing_error`; one left creating may have opened the pull request, so it becomes
    /// `uncertain`. Only rows written before `started`, so an attempt of this run is left alone. Gives how many
    /// changed.
    pub fn recover_delivery_publications(&self, started: &str, pushing_error: &Problem) -> Result<usize> {
        let error = serde_json::to_string(pushing_error)?;
        let conn = self.conn.lock().unwrap();
        let at = now();
        let failed = conn.execute(
            "UPDATE delivery_publications SET state = 'failed', error = ?3, updated_at = ?2 \
             WHERE state = 'pushing' AND updated_at < ?1",
            params![started, at, error],
        )?;
        let uncertain = conn.execute(
            "UPDATE delivery_publications SET state = 'uncertain', updated_at = ?2 \
             WHERE state = 'creating' AND updated_at < ?1",
            params![started, at],
        )?;
        Ok(failed + uncertain)
    }

    /// The publication of this project's branch `branch`, if Sonata ever tried to open its pull request.
    pub fn branch_publication(&self, branch: &str) -> Result<Option<BranchPublication>> {
        self.check_owner("project_branches", branch)?;
        let conn = self.conn.lock().unwrap();
        let sql = format!("SELECT {BRANCH_COLUMNS} FROM branch_publications WHERE branch_id = ?1 AND project_id = ?2");
        Ok(conn.query_row(&sql, params![branch, self.project_key()], branch_from_row).optional()?)
    }

    /// The publications of this project's branches.
    pub fn branch_publications(&self) -> Result<Vec<BranchPublication>> {
        let conn = self.conn.lock().unwrap();
        let sql = format!("SELECT {BRANCH_COLUMNS} FROM branch_publications WHERE project_id = ?1 ORDER BY created_at");
        let mut rows = conn.prepare(&sql)?;
        let found = rows.query_map([self.project_key()], branch_from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(found)
    }

    /// Records `publication` as its branch's, in place of the last attempt's; the first attempt's `created_at` stays.
    pub fn save_branch_publication(&self, publication: &BranchPublication) -> Result<()> {
        self.check_owner("project_branches", &publication.branch_id)?;
        let error = publication.error.as_ref().map(serde_json::to_string).transpose()?;
        let forge = serde_json::to_value(publication.forge)?;
        self.conn.lock().unwrap().execute(
            &format!(
                "INSERT INTO branch_publications ({BRANCH_COLUMNS}) VALUES \
                 (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20) \
                 ON CONFLICT(branch_id) DO UPDATE SET project_id = excluded.project_id, forge = excluded.forge, \
                 repository = excluded.repository, remote = excluded.remote, remote_url = excluded.remote_url, \
                 branch = excluded.branch, target = excluded.target, number = excluded.number, \
                 opened = excluded.opened, head_sha = excluded.head_sha, head_turn = excluded.head_turn, \
                 title = excluded.title, body_sha256 = excluded.body_sha256, state = excluded.state, \
                 url = excluded.url, error = excluded.error, behind = excluded.behind, updated_at = excluded.updated_at"
            ),
            params![
                publication.branch_id,
                publication.project_id,
                forge.as_str(),
                publication.repository,
                publication.remote,
                publication.remote_url,
                publication.branch,
                publication.target,
                publication.number,
                publication.opened,
                publication.head_sha,
                publication.head_turn,
                publication.title,
                publication.body_sha256,
                publication.state.as_str(),
                publication.url,
                error,
                publication.behind,
                publication.created_at,
                publication.updated_at
            ],
        )?;
        Ok(())
    }

    /// At startup, in every project: a branch's attempt an earlier run left pushing stopped before the push was
    /// shown to have reached the forge, so it becomes `failed`, with `opening` when it knew no pull request yet and
    /// `updating` when it was updating one; one left creating may have opened the pull request, so it becomes
    /// `uncertain`; one left editing had pushed, so it becomes `failed` with `editing`. Each keeps its address. Only
    /// rows written before `started`, so an attempt of this run is left alone. Gives how many changed.
    pub fn recover_branch_publications(
        &self,
        started: &str,
        opening: &Problem,
        updating: &Problem,
        editing: &Problem,
    ) -> Result<usize> {
        let (opening, updating, editing) =
            (serde_json::to_string(opening)?, serde_json::to_string(updating)?, serde_json::to_string(editing)?);
        let conn = self.conn.lock().unwrap();
        let at = now();
        let failed = conn.execute(
            "UPDATE branch_publications SET state = 'failed', \
             error = CASE WHEN state = 'editing' THEN ?5 WHEN number IS NULL THEN ?3 ELSE ?4 END, updated_at = ?2 \
             WHERE state IN ('pushing','editing') AND updated_at < ?1",
            params![started, at, opening, updating, editing],
        )?;
        let uncertain = conn.execute(
            "UPDATE branch_publications SET state = 'uncertain', updated_at = ?2 \
             WHERE state = 'creating' AND updated_at < ?1",
            params![started, at],
        )?;
        Ok(failed + uncertain)
    }
}

fn branch_from_row(r: &Row<'_>) -> rusqlite::Result<BranchPublication> {
    let bad = |column: usize, what: &str| {
        rusqlite::Error::FromSqlConversionFailure(column, rusqlite::types::Type::Text, what.to_string().into())
    };
    let forge: String = r.get(2)?;
    let state: String = r.get(14)?;
    let error: Option<String> = r.get(16)?;
    Ok(BranchPublication {
        branch_id: r.get(0)?,
        project_id: r.get(1)?,
        forge: serde_json::from_value(serde_json::Value::String(forge)).map_err(|_| bad(2, "not a forge"))?,
        repository: r.get(3)?,
        remote: r.get(4)?,
        remote_url: r.get(5)?,
        branch: r.get(6)?,
        target: r.get(7)?,
        number: r.get(8)?,
        opened: r.get(9)?,
        head_sha: r.get(10)?,
        head_turn: r.get(11)?,
        title: r.get(12)?,
        body_sha256: r.get(13)?,
        state: PublicationState::parse(&state).ok_or_else(|| bad(14, "not a publication state"))?,
        url: r.get(15)?,
        error: error.map(|e| serde_json::from_str(&e)).transpose().map_err(|_| bad(16, "not a problem"))?,
        behind: r.get(17)?,
        created_at: r.get(18)?,
        updated_at: r.get(19)?,
        unpublished: 0,
        confirm_create: false,
        unchanged: false,
    })
}

fn from_row(r: &Row<'_>) -> rusqlite::Result<DeliveryPublication> {
    let bad = |column: usize, what: &str| {
        rusqlite::Error::FromSqlConversionFailure(column, rusqlite::types::Type::Text, what.to_string().into())
    };
    let forge: String = r.get(2)?;
    let state: String = r.get(11)?;
    let error: Option<String> = r.get(13)?;
    Ok(DeliveryPublication {
        work_item_id: r.get(0)?,
        project_id: r.get(1)?,
        forge: serde_json::from_value(serde_json::Value::String(forge)).map_err(|_| bad(2, "not a forge"))?,
        repository: r.get(3)?,
        remote: r.get(4)?,
        remote_url: r.get(5)?,
        branch: r.get(6)?,
        target: r.get(7)?,
        head_sha: r.get(8)?,
        title: r.get(9)?,
        body_sha256: r.get(10)?,
        state: PublicationState::parse(&state).ok_or_else(|| bad(11, "not a publication state"))?,
        url: r.get(12)?,
        error: error.map(|e| serde_json::from_str(&e)).transpose().map_err(|_| bad(13, "not a problem"))?,
        behind: r.get(16)?,
        created_at: r.get(14)?,
        updated_at: r.get(15)?,
        confirm_create: false,
    })
}
