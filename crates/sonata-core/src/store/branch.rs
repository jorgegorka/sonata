//! Each project's branch of Sonata's, and the turns its deliveries take on it (`docs/development/project-branch.md`).
use super::delivery::busy_deliveries;
use super::*;

/// Migration 27 only adds tables and indexes, so a database rewound to an older version still has them and opens.
/// At most one branch of a project is `creating` or `ready`, and at most one turn of a project holds or is held.
pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS project_branches (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id),
  repository TEXT NOT NULL,
  path TEXT NOT NULL UNIQUE,
  branch TEXT NOT NULL,
  base_branch TEXT NOT NULL,
  base_sha TEXT NOT NULL,
  status TEXT NOT NULL CHECK (status IN ('creating','ready','retiring','retired','failed')),
  leftovers TEXT, error TEXT,
  attempts INTEGER NOT NULL DEFAULT 0, retry_at TEXT,
  created_at TEXT NOT NULL, retired_at TEXT);
CREATE UNIQUE INDEX IF NOT EXISTS project_branches_current
  ON project_branches(project_id) WHERE status IN ('creating','ready');
CREATE TABLE IF NOT EXISTS delivery_turns (
  work_item_id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id),
  branch_id TEXT REFERENCES project_branches(id),
  state TEXT NOT NULL CHECK (state IN
    ('waiting','holding','adopted','held','done','kept','discarded','failed')),
  hold TEXT CHECK (hold IN ('unfinished','rewritten','moved')),
  start_sha TEXT, end_sha TEXT, commits INTEGER,
  leftovers TEXT, discarded_ref TEXT, error TEXT,
  attempts INTEGER NOT NULL DEFAULT 0, retry_at TEXT,
  asked_at TEXT NOT NULL, started_at TEXT, ended_at TEXT, decided_at TEXT);
CREATE UNIQUE INDEX IF NOT EXISTS delivery_turns_current
  ON delivery_turns(project_id) WHERE state IN ('holding','held');
CREATE INDEX IF NOT EXISTS delivery_turns_open
  ON delivery_turns(project_id, state) WHERE state IN ('waiting','holding','adopted','held');
";

/// The project branch a delivery makes when it takes the turn and the project has none it can use: a new id, the
/// canonical `branch-<id>/code` path, and Delivery setup's repository and base branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchClaim {
    pub id: String,
    pub repository: String,
    pub path: String,
    pub base_branch: String,
}

/// What `take_turn` answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Taken {
    /// The delivery has the turn. `branch` is None with copies off; `claimed` when this call made the branch's row,
    /// `creating`, so this call makes the branch.
    Holding {
        branch: Option<ProjectBranch>,
        claimed: bool,
    },
    Waits(Wait),
}

/// Why a delivery waits for the turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wait {
    /// The delivery that holds the turn, is held, or was adopted.
    Holder(String),
    /// Older deliveries of the project wait for it first.
    Ahead,
    /// The project's ready branch can't be used before its `retry_at`, or a branch is being made or undone with no
    /// turn on it.
    BranchUnusable,
}

/// How a turn ended: `done` without `hold`, else `held` for that reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnEnd {
    pub hold: Option<TurnHold>,
    pub end_sha: Option<String>,
    pub commits: Option<u32>,
    pub leftovers: Option<String>,
}

/// The PM's choice on a held turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnDecision {
    Kept,
    /// With the ref that keeps the changes taken off the branch.
    Discarded {
        reference: String,
    },
}

/// What `retire_branch` answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BranchRetire {
    /// The branch is now `retiring`.
    Retiring,
    /// A delivery of the project holds the turn, or one from before the upgrade still runs.
    Busy(String),
    /// A delivery of the project waits for Keep or Discard.
    Held(String),
    /// The branch is not the project's `creating` or `ready` one.
    NotCurrent,
}

/// A turn whose delivery is over, with its root task's title and outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnToEnd {
    pub turn: DeliveryTurn,
    pub title: String,
    pub outcome: Option<String>,
}

/// The turns `turns_to_end` seeds `busy_deliveries` with.
const TURNS_ON: &str = "SELECT work_item_id FROM delivery_turns WHERE state IN ('holding','adopted')";

impl Store {
    /// The project branch `id`, in any state.
    pub fn project_branch(&self, id: &str) -> Result<Option<ProjectBranch>> {
        self.check_owner("project_branches", id)?;
        Ok(branch_conn(&self.conn.lock().unwrap(), id)?)
    }

    /// This project's `creating` or `ready` branch.
    pub fn current_branch(&self) -> Result<Option<ProjectBranch>> {
        Ok(current_conn(&self.conn.lock().unwrap(), self.project_key())?)
    }

    /// This project's branches, newest first.
    pub fn project_branches(&self) -> Result<Vec<ProjectBranch>> {
        let conn = self.conn.lock().unwrap();
        let sql = format!(
            "SELECT {BRANCH_COLUMNS} FROM project_branches WHERE project_id = ?1 ORDER BY created_at DESC, id DESC"
        );
        let mut statement = conn.prepare(&sql)?;
        let rows = statement.query_map([self.project_key()], branch_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The turn of the delivery `work_item`, in any state.
    pub fn delivery_turn(&self, work_item: &str) -> Result<Option<DeliveryTurn>> {
        self.check_owner("work_items", work_item)?;
        Ok(turn_conn(&self.conn.lock().unwrap(), work_item)?)
    }

    /// This project's turns, in the order they were asked for.
    pub fn delivery_turns(&self) -> Result<Vec<DeliveryTurn>> {
        let conn = self.conn.lock().unwrap();
        let sql =
            format!("SELECT {TURN_COLUMNS} FROM delivery_turns WHERE project_id = ?1 ORDER BY asked_at, work_item_id");
        let mut statement = conn.prepare(&sql)?;
        let rows = statement.query_map([self.project_key()], turn_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The root task `work_item` joins its project's line, `waiting`, unless it has a turn already.
    pub fn ask_turn(&self, work_item: &str, now: &str) -> Result<()> {
        self.check_owner("work_items", work_item)?;
        self.conn.lock().unwrap().execute(
            "INSERT OR IGNORE INTO delivery_turns (work_item_id, project_id, state, asked_at) \
             SELECT id, project_id, 'waiting', ?2 FROM work_items WHERE id = ?1 AND parent_id IS NULL",
            params![work_item, now],
        )?;
        Ok(())
    }

    /// Gives the turn to the delivery `work_item`, which asked for it, when it is its turn: no other turn of the
    /// project holds, is held or adopted, and no older waiting delivery of the project can start. With a `claim`,
    /// the turn comes with the project's ready branch when it has the claim's repository and base branch; a ready
    /// branch with others is retired, and the claim becomes the project's branch, `creating`. Without one (copies
    /// off), the turn comes with no branch. A turn that holds already answers its branch.
    pub fn take_turn(&self, work_item: &str, claim: Option<&BranchClaim>, now: &str) -> Result<Taken> {
        self.check_owner("work_items", work_item)?;
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let turn = turn_conn(&tx, work_item)?
            .ok_or_else(|| CoreError::Internal(format!("the task {work_item} has not asked for its turn")))?;
        match turn.state {
            TurnState::Holding => {
                let branch = match &turn.branch_id {
                    Some(id) => branch_conn(&tx, id)?,
                    None => None,
                };
                return Ok(Taken::Holding { branch, claimed: false });
            }
            TurnState::Waiting => {}
            state => {
                return Err(CoreError::Internal(format!("the task {work_item} can't take its turn: it is {state:?}")))
            }
        }
        let project = turn.project_id.as_str();
        if let Some((holder, _)) = holder_conn(&tx, project)? {
            return Ok(Taken::Waits(Wait::Holder(holder)));
        }
        let ahead: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM delivery_turns t JOIN work_items w ON w.id = t.work_item_id \
             JOIN projects p ON p.id = t.project_id WHERE t.project_id = ?1 AND t.state = 'waiting' \
             AND (t.asked_at < ?3 OR (t.asked_at = ?3 AND t.work_item_id < ?2)) \
             AND w.state = 'pending' AND w.archived_at IS NULL AND p.archived_at IS NULL)",
            params![project, work_item, turn.asked_at],
            |r| r.get(0),
        )?;
        if ahead {
            return Ok(Taken::Waits(Wait::Ahead));
        }
        let Some(claim) = claim else {
            hold_conn(&tx, work_item, None, now)?;
            tx.commit()?;
            return Ok(Taken::Holding { branch: None, claimed: false });
        };
        let current = current_conn(&tx, project)?;
        let taken = match current {
            Some(row) if row.status == BranchStatus::Creating => return Ok(Taken::Waits(Wait::BranchUnusable)),
            Some(row) if row.repository == claim.repository && row.base_branch == claim.base_branch => {
                if row.retry_at.as_deref().is_some_and(|at| at > now) {
                    return Ok(Taken::Waits(Wait::BranchUnusable));
                }
                hold_conn(&tx, work_item, Some(&row.id), now)?;
                Taken::Holding { branch: Some(row), claimed: false }
            }
            other => {
                if let Some(row) = other {
                    retiring_conn(&tx, &row.id)?;
                }
                let row = claim_conn(&tx, project, claim, now)?;
                hold_conn(&tx, work_item, Some(&row.id), now)?;
                Taken::Holding { branch: Some(row), claimed: true }
            }
        };
        tx.commit()?;
        Ok(taken)
    }

    /// The holding turn of `work_item` goes back to `waiting`, keeping its place in the line, with no branch.
    pub fn give_back_turn(&self, work_item: &str) -> Result<()> {
        self.check_owner("work_items", work_item)?;
        self.conn.lock().unwrap().execute(
            "UPDATE delivery_turns SET state = 'waiting', branch_id = NULL, start_sha = NULL, started_at = NULL \
             WHERE work_item_id = ?1 AND state = 'holding'",
            [work_item],
        )?;
        Ok(())
    }

    /// Records the branch tip the holding turn of `work_item` starts from, unless it has one already.
    pub fn turn_started(&self, work_item: &str, start_sha: &str, now: &str) -> Result<()> {
        self.check_owner("work_items", work_item)?;
        self.conn.lock().unwrap().execute(
            "UPDATE delivery_turns SET start_sha = ?2, started_at = ?3 \
             WHERE work_item_id = ?1 AND state = 'holding' AND start_sha IS NULL",
            params![work_item, start_sha, now],
        )?;
        Ok(())
    }

    /// The branch could not be made for the holding turn of `work_item`.
    pub fn turn_failed(&self, work_item: &str, error: &str) -> Result<()> {
        self.check_owner("work_items", work_item)?;
        self.conn.lock().unwrap().execute(
            "UPDATE delivery_turns SET state = 'failed', error = ?2 WHERE work_item_id = ?1 AND state = 'holding'",
            params![work_item, error],
        )?;
        Ok(())
    }

    /// Records the name and base commit of a branch being made, before Git makes it, so that undoing it after a crash
    /// finds them.
    pub fn name_branch(&self, id: &str, branch: &str, base_sha: &str) -> Result<()> {
        self.check_owner("project_branches", id)?;
        self.conn.lock().unwrap().execute(
            "UPDATE project_branches SET branch = ?2, base_sha = ?3 WHERE id = ?1 AND status = 'creating'",
            params![id, branch, base_sha],
        )?;
        Ok(())
    }

    /// Whether a project branch ever had the name `branch`, in any project, so that no name is used twice.
    pub fn branch_name_used(&self, branch: &str) -> Result<bool> {
        Ok(self.conn.lock().unwrap().query_row(
            "SELECT EXISTS (SELECT 1 FROM project_branches WHERE branch = ?1)",
            [branch],
            |r| r.get(0),
        )?)
    }

    /// The branch being made is ready.
    pub fn branch_ready(&self, id: &str, branch: &str, base_sha: &str) -> Result<()> {
        self.check_owner("project_branches", id)?;
        self.conn.lock().unwrap().execute(
            "UPDATE project_branches SET status = 'ready', branch = ?2, base_sha = ?3, error = NULL \
             WHERE id = ?1 AND status = 'creating'",
            params![id, branch, base_sha],
        )?;
        Ok(())
    }

    /// The branch could not be made, and nothing of it is left in Sonata's folder.
    pub fn branch_failed(&self, id: &str, error: &str) -> Result<()> {
        self.check_owner("project_branches", id)?;
        self.conn.lock().unwrap().execute(
            "UPDATE project_branches SET status = 'failed', error = ?2 WHERE id = ?1 AND status = 'creating'",
            params![id, error],
        )?;
        Ok(())
    }

    /// The ready branch's worktree can't be used now; no delivery takes the turn on it before `retry_at`.
    pub fn branch_unusable(&self, id: &str, error: &str, retry_at: &str) -> Result<()> {
        self.check_owner("project_branches", id)?;
        self.conn.lock().unwrap().execute(
            "UPDATE project_branches SET error = ?2, attempts = attempts + 1, retry_at = ?3 \
             WHERE id = ?1 AND status = 'ready'",
            params![id, error, retry_at],
        )?;
        Ok(())
    }

    /// The ready branch's worktree can be used again.
    pub fn branch_usable(&self, id: &str) -> Result<()> {
        self.check_owner("project_branches", id)?;
        self.conn.lock().unwrap().execute(
            "UPDATE project_branches SET error = NULL, attempts = 0, retry_at = NULL WHERE id = ?1 AND status = 'ready'",
            [id],
        )?;
        Ok(())
    }

    /// Every project's holding and adopted turns whose delivery is over and that may be ended at `now`, in the
    /// order they were asked for, with the root task's title and outcome: the root is finished or gone, no task
    /// below it is unfinished, has a session in `kept` or has a chat whose workflow run or plan is still on, and no
    /// failed end makes it wait past `now`.
    pub fn turns_to_end(&self, now: &str, kept: &[String]) -> Result<Vec<TurnToEnd>> {
        let conn = self.conn.lock().unwrap();
        let sql = format!(
            "{} SELECT {TURN_COLUMNS}, \
             COALESCE((SELECT w.title FROM work_items w WHERE w.id = work_item_id), work_item_id), \
             (SELECT w.outcome FROM work_items w WHERE w.id = work_item_id) \
             FROM delivery_turns WHERE state IN ('holding','adopted') AND (retry_at IS NULL OR retry_at <= ?1) \
             AND work_item_id NOT IN (SELECT root FROM busy) ORDER BY asked_at, work_item_id",
            busy_deliveries(TURNS_ON)
        );
        let mut statement = conn.prepare(&sql)?;
        let kept = serde_json::to_string(kept)?;
        let rows = statement.query_map(params![now, kept], |r| {
            Ok(TurnToEnd { turn: turn_from_row(r)?, title: r.get(TURN_COUNT)?, outcome: r.get(TURN_COUNT + 1)? })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The holding or adopted turn of `work_item` ended: `done`, or `held` for `end.hold`.
    pub fn turn_ended(&self, work_item: &str, end: &TurnEnd, now: &str) -> Result<()> {
        self.check_owner("work_items", work_item)?;
        let state = if end.hold.is_some() { TurnState::Held } else { TurnState::Done };
        self.conn.lock().unwrap().execute(
            "UPDATE delivery_turns SET state = ?2, hold = ?3, end_sha = ?4, commits = ?5, leftovers = ?6, \
             ended_at = ?7, error = NULL, attempts = 0, retry_at = NULL \
             WHERE work_item_id = ?1 AND state IN ('holding','adopted')",
            params![
                work_item,
                state.as_str(),
                end.hold.map(TurnHold::as_str),
                end.end_sha,
                end.commits,
                end.leftovers,
                now
            ],
        )?;
        Ok(())
    }

    /// A pass ending the holding turn of `work_item` found HEAD off the project's branch, before it puts the worktree
    /// back: a pass that tries again once HEAD is back on the branch still holds the turn as `moved`. `turn_ended`
    /// writes the reason the turn is held for.
    pub fn turn_moved(&self, work_item: &str) -> Result<()> {
        self.check_owner("work_items", work_item)?;
        self.conn.lock().unwrap().execute(
            "UPDATE delivery_turns SET hold = ?2 WHERE work_item_id = ?1 AND state = 'holding'",
            params![work_item, TurnHold::Moved.as_str()],
        )?;
        Ok(())
    }

    /// A pass ending the holding turn of `work_item` saved what the delivery left under `leftovers`, and is about to
    /// put the worktree back: a pass that tries again after that put-back failed part-way saves nothing over the ref.
    /// `turn_ended` writes the ref again.
    pub fn turn_saved(&self, work_item: &str, leftovers: &str) -> Result<()> {
        self.check_owner("work_items", work_item)?;
        self.conn.lock().unwrap().execute(
            "UPDATE delivery_turns SET leftovers = ?2 WHERE work_item_id = ?1 AND state = 'holding'",
            params![work_item, leftovers],
        )?;
        Ok(())
    }

    /// Ending the turn of `work_item` failed this time; it stays on, and no pass tries again before `retry_at`.
    pub fn turn_end_error(&self, work_item: &str, error: &str, retry_at: &str) -> Result<()> {
        self.check_owner("work_items", work_item)?;
        self.conn.lock().unwrap().execute(
            "UPDATE delivery_turns SET error = ?2, attempts = attempts + 1, retry_at = ?3 \
             WHERE work_item_id = ?1 AND state IN ('holding','adopted')",
            params![work_item, error, retry_at],
        )?;
        Ok(())
    }

    /// Drops every project's waiting turns whose root task no longer waits to start: it was cancelled or failed
    /// before it got the turn. Gives how many.
    pub fn forget_stale_waiting(&self) -> Result<usize> {
        Ok(self.conn.lock().unwrap().execute(
            "DELETE FROM delivery_turns WHERE state = 'waiting' AND NOT EXISTS \
             (SELECT 1 FROM work_items w WHERE w.id = delivery_turns.work_item_id AND w.state = 'pending')",
            [],
        )?)
    }

    /// The PM's Discard of the held turn of `work_item` kept the commit its delivery stopped at under `reference`,
    /// and is about to move the project's branch back. The turn stays held until `decide_turn`, so a Discard that
    /// stopped after the branch moved back leaves this record: Keep no longer applies to the turn, and a Discard that
    /// tries again goes on from there.
    pub fn turn_discarding(&self, work_item: &str, reference: &str) -> Result<()> {
        self.check_owner("work_items", work_item)?;
        self.conn.lock().unwrap().execute(
            "UPDATE delivery_turns SET discarded_ref = ?2 WHERE work_item_id = ?1 AND state = 'held'",
            params![work_item, reference],
        )?;
        Ok(())
    }

    /// The PM's `decision` on the held turn of `work_item`. A turn whose Discard began (`turn_discarding`) is only
    /// discarded. Whether it changed.
    pub fn decide_turn(&self, work_item: &str, decision: &TurnDecision, now: &str) -> Result<bool> {
        self.check_owner("work_items", work_item)?;
        let (state, reference) = match decision {
            TurnDecision::Kept => (TurnState::Kept, None),
            TurnDecision::Discarded { reference } => (TurnState::Discarded, Some(reference)),
        };
        // Keep, with no ref, needs a turn no Discard began on.
        let changed = self.conn.lock().unwrap().execute(
            "UPDATE delivery_turns SET state = ?2, discarded_ref = ?3, decided_at = ?4 \
             WHERE work_item_id = ?1 AND state = 'held' AND (?3 IS NOT NULL OR discarded_ref IS NULL)",
            params![work_item, state.as_str(), reference, now],
        )?;
        Ok(changed == 1)
    }

    /// The project's branch `id` becomes `retiring`, unless a turn of its project holds, is adopted or is held.
    pub fn retire_branch(&self, id: &str) -> Result<BranchRetire> {
        self.check_owner("project_branches", id)?;
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let Some(row) = branch_conn(&tx, id)? else { return Ok(BranchRetire::NotCurrent) };
        if !matches!(row.status, BranchStatus::Creating | BranchStatus::Ready) {
            return Ok(BranchRetire::NotCurrent);
        }
        match holder_conn(&tx, &row.project_id)? {
            Some((task, TurnState::Held)) => return Ok(BranchRetire::Held(task)),
            Some((task, _)) => return Ok(BranchRetire::Busy(task)),
            None => {}
        }
        retiring_conn(&tx, id)?;
        tx.commit()?;
        Ok(BranchRetire::Retiring)
    }

    /// Every project's retiring branches that may be tried at `now`, oldest first.
    pub fn branches_to_retire(&self, now: &str) -> Result<Vec<ProjectBranch>> {
        let conn = self.conn.lock().unwrap();
        let sql = format!(
            "SELECT {BRANCH_COLUMNS} FROM project_branches WHERE status = 'retiring' \
             AND (retry_at IS NULL OR retry_at <= ?1) ORDER BY created_at, id"
        );
        let mut statement = conn.prepare(&sql)?;
        let rows = statement.query_map([now], branch_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The retiring branch's worktree is gone; `leftovers` names its saved uncommitted work.
    pub fn branch_retired(&self, id: &str, leftovers: Option<&str>, now: &str) -> Result<()> {
        self.check_owner("project_branches", id)?;
        self.conn.lock().unwrap().execute(
            "UPDATE project_branches SET status = 'retired', leftovers = ?2, retired_at = ?3, error = NULL, \
             attempts = 0, retry_at = NULL WHERE id = ?1 AND status = 'retiring'",
            params![id, leftovers, now],
        )?;
        Ok(())
    }

    /// Retiring the branch failed this time; it stays retiring, and no pass tries again before `retry_at`.
    pub fn branch_retire_error(&self, id: &str, error: &str, retry_at: &str) -> Result<()> {
        self.check_owner("project_branches", id)?;
        self.conn.lock().unwrap().execute(
            "UPDATE project_branches SET error = ?2, attempts = attempts + 1, retry_at = ?3 \
             WHERE id = ?1 AND status = 'retiring'",
            params![id, error, retry_at],
        )?;
        Ok(())
    }

    /// Every project's branches that a call claimed and has not made yet, oldest first.
    pub fn branches_creating(&self) -> Result<Vec<ProjectBranch>> {
        let conn = self.conn.lock().unwrap();
        let sql =
            format!("SELECT {BRANCH_COLUMNS} FROM project_branches WHERE status = 'creating' ORDER BY created_at, id");
        let mut statement = conn.prepare(&sql)?;
        let rows = statement.query_map([], branch_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// At startup, in every project: failed turn ends and retirements are tried again at once, a ready branch that
    /// could not be used may be used again, and their failures count afresh.
    pub fn retry_turns_now(&self) -> Result<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE delivery_turns SET attempts = 0, retry_at = NULL \
             WHERE state IN ('holding','adopted') AND (attempts != 0 OR retry_at IS NOT NULL)",
            [],
        )?;
        tx.execute(
            "UPDATE project_branches SET attempts = 0, retry_at = NULL \
             WHERE status IN ('ready','retiring') AND (attempts != 0 OR retry_at IS NOT NULL)",
            [],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Gives an `adopted` turn, with no branch, to each of the root tasks `roots` that has no turn, is not pending and
    /// is busy as `turns_to_end` counts it: deliveries that were running when the upgrade came. Gives how many.
    pub fn adopt_deliveries(&self, roots: &[String], now: &str) -> Result<usize> {
        let sql = format!(
            "{} INSERT OR IGNORE INTO delivery_turns (work_item_id, project_id, state, asked_at, started_at) \
             SELECT id, project_id, 'adopted', ?3, ?3 FROM work_items WHERE id IN (SELECT root FROM seed) \
             AND parent_id IS NULL AND state != 'pending' AND id IN (SELECT root FROM busy) ORDER BY created_at, rowid",
            busy_deliveries("SELECT value FROM json_each(?1)")
        );
        let roots = serde_json::to_string(roots)?;
        Ok(self.conn.lock().unwrap().execute(&sql, params![roots, "[]", now])?)
    }

    /// The commit the code of the run `run` started from: its part's start (`part_started_from`), else its
    /// delivery's start on the project branch, recorded on the root task.
    pub fn delivery_start_of_run(&self, run: &str) -> Result<Option<String>> {
        let root = self.root_task_of_run(run)?.map(|root| root.id);
        let conn = self.conn.lock().unwrap();
        Ok(conn.query_row(
            "SELECT COALESCE(\
               (SELECT json_extract(execution, '$.started_from') FROM work_items \
                WHERE workflow_run_id = ?1 AND orchestration_id IS NOT NULL ORDER BY rowid LIMIT 1), \
               (SELECT json_extract(execution, '$.started_from') FROM work_items WHERE id = ?2))",
            params![run, root],
            |r| r.get(0),
        )?)
    }
}

/// The turn of `project` that blocks the line, with its state: the one that holds or is held, else the oldest
/// adopted one.
fn holder_conn(conn: &Connection, project: &str) -> rusqlite::Result<Option<(String, TurnState)>> {
    conn.query_row(
        "SELECT work_item_id, state FROM delivery_turns WHERE project_id = ?1 AND state IN ('holding','held','adopted') \
         ORDER BY state = 'adopted', asked_at, work_item_id LIMIT 1",
        [project],
        |r| {
            let state: String = r.get(1)?;
            let state = TurnState::parse(&state).ok_or_else(|| bad_text(1, "state", &state))?;
            Ok((r.get(0)?, state))
        },
    )
    .optional()
}

fn hold_conn(conn: &Connection, work_item: &str, branch: Option<&str>, now: &str) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE delivery_turns SET state = 'holding', branch_id = ?2, started_at = ?3 \
         WHERE work_item_id = ?1 AND state = 'waiting'",
        params![work_item, branch, now],
    )?;
    Ok(())
}

/// A `ready` or `creating` branch becomes `retiring`, so the next pass tries to remove it at once.
fn retiring_conn(conn: &Connection, id: &str) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE project_branches SET status = 'retiring', error = NULL, attempts = 0, retry_at = NULL \
         WHERE id = ?1 AND status IN ('creating','ready')",
        [id],
    )?;
    Ok(())
}

fn claim_conn(conn: &Connection, project: &str, claim: &BranchClaim, now: &str) -> rusqlite::Result<ProjectBranch> {
    conn.execute(
        "INSERT INTO project_branches (id, project_id, repository, path, branch, base_branch, base_sha, status, \
         created_at) VALUES (?1, ?2, ?3, ?4, '', ?5, '', 'creating', ?6)",
        params![claim.id, project, claim.repository, claim.path, claim.base_branch, now],
    )?;
    branch_conn(conn, &claim.id)?.ok_or(rusqlite::Error::QueryReturnedNoRows)
}

fn branch_conn(conn: &Connection, id: &str) -> rusqlite::Result<Option<ProjectBranch>> {
    let sql = format!("SELECT {BRANCH_COLUMNS} FROM project_branches WHERE id = ?1");
    conn.query_row(&sql, [id], branch_from_row).optional()
}

fn current_conn(conn: &Connection, project: &str) -> rusqlite::Result<Option<ProjectBranch>> {
    let sql = format!(
        "SELECT {BRANCH_COLUMNS} FROM project_branches WHERE project_id = ?1 AND status IN ('creating','ready')"
    );
    conn.query_row(&sql, [project], branch_from_row).optional()
}

fn turn_conn(conn: &Connection, work_item: &str) -> rusqlite::Result<Option<DeliveryTurn>> {
    let sql = format!("SELECT {TURN_COLUMNS} FROM delivery_turns WHERE work_item_id = ?1");
    conn.query_row(&sql, [work_item], turn_from_row).optional()
}

fn bad_text(column: usize, name: &str, value: &str) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(column, rusqlite::types::Type::Text, format!("{name} {value}").into())
}

const BRANCH_COLUMNS: &str = "id, project_id, repository, path, branch, base_branch, base_sha, status, leftovers, \
                              error, attempts, retry_at, created_at, retired_at";

fn branch_from_row(r: &Row) -> rusqlite::Result<ProjectBranch> {
    let status: String = r.get(7)?;
    Ok(ProjectBranch {
        id: r.get(0)?,
        project_id: r.get(1)?,
        repository: r.get(2)?,
        path: r.get(3)?,
        branch: r.get(4)?,
        base_branch: r.get(5)?,
        base_sha: r.get(6)?,
        status: BranchStatus::parse(&status).ok_or_else(|| bad_text(7, "status", &status))?,
        leftovers: r.get(8)?,
        error: r.get(9)?,
        attempts: r.get(10)?,
        retry_at: r.get(11)?,
        created_at: r.get(12)?,
        retired_at: r.get(13)?,
    })
}

const TURN_COLUMNS: &str = "work_item_id, project_id, branch_id, state, hold, start_sha, end_sha, commits, leftovers, \
                            discarded_ref, error, attempts, retry_at, asked_at, started_at, ended_at, decided_at";
/// How many columns `TURN_COLUMNS` names.
const TURN_COUNT: usize = 17;

fn turn_from_row(r: &Row) -> rusqlite::Result<DeliveryTurn> {
    let state: String = r.get(3)?;
    let hold: Option<String> = r.get(4)?;
    Ok(DeliveryTurn {
        work_item_id: r.get(0)?,
        project_id: r.get(1)?,
        branch_id: r.get(2)?,
        state: TurnState::parse(&state).ok_or_else(|| bad_text(3, "state", &state))?,
        hold: hold.map(|hold| TurnHold::parse(&hold).ok_or_else(|| bad_text(4, "hold", &hold))).transpose()?,
        start_sha: r.get(5)?,
        end_sha: r.get(6)?,
        commits: r.get(7)?,
        leftovers: r.get(8)?,
        discarded_ref: r.get(9)?,
        error: r.get(10)?,
        attempts: r.get(11)?,
        retry_at: r.get(12)?,
        asked_at: r.get(13)?,
        started_at: r.get(14)?,
        ended_at: r.get(15)?,
        decided_at: r.get(16)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Times in order, as the store writes them.
    fn at(minute: u32) -> String {
        format!("2026-01-01T00:{minute:02}:00.000Z")
    }

    fn sql(store: &Store, sql: &str, values: impl rusqlite::Params) -> rusqlite::Result<usize> {
        store.conn.lock().unwrap().execute(sql, values)
    }

    /// A root task of `project`, in `state`, titled by its id.
    fn root_of(store: &Store, project: &str, id: &str, state: &str) {
        sql(
            store,
            "INSERT INTO work_items (id, project_id, title, state, created_at) VALUES (?1, ?2, ?1, ?3, ?4)",
            params![id, project, state, at(0)],
        )
        .unwrap();
    }

    /// A pending root task of the default project that asked for the turn at `minute`.
    fn asked(store: &Store, id: &str, minute: u32) {
        root_of(store, DEFAULT_PROJECT, id, "pending");
        store.ask_turn(id, &at(minute)).unwrap();
    }

    fn finish(store: &Store, id: &str, outcome: &str) {
        sql(store, "UPDATE work_items SET state = 'finished', outcome = ?2 WHERE id = ?1", params![id, outcome])
            .unwrap();
    }

    fn claim(id: &str) -> BranchClaim {
        BranchClaim {
            id: id.into(),
            repository: "/code/shop".into(),
            path: format!("/data/deliveries/p/branch-{id}/code"),
            base_branch: "main".into(),
        }
    }

    fn state(store: &Store, id: &str) -> TurnState {
        store.delivery_turn(id).unwrap().expect("a turn").state
    }

    fn status(store: &Store, id: &str) -> BranchStatus {
        store.project_branch(id).unwrap().expect("a branch").status
    }

    fn holding(store: &Store, id: &str, branch: Option<&str>) -> bool {
        let turn = store.delivery_turn(id).unwrap().expect("a turn");
        turn.state == TurnState::Holding && turn.branch_id.as_deref() == branch
    }

    /// The delivery `id` takes the turn with `claim` and makes the branch, ready.
    fn take_ready(store: &Store, id: &str, claim: &BranchClaim) {
        let Taken::Holding { branch: Some(row), claimed: true } = store.take_turn(id, Some(claim), &at(1)).unwrap()
        else {
            panic!("{id} claims {}", claim.id)
        };
        store.branch_ready(&row.id, "sonata/shop", &"a".repeat(40)).unwrap();
    }

    fn done() -> TurnEnd {
        TurnEnd { hold: None, end_sha: Some("b".repeat(40)), commits: Some(1), leftovers: None }
    }

    fn held() -> TurnEnd {
        TurnEnd { hold: Some(TurnHold::Unfinished), ..done() }
    }

    #[test]
    fn only_one_turn_of_a_project_holds_or_is_held() {
        let store = Store::open_in_memory().unwrap();
        for id in ["a", "b"] {
            asked(&store, id, 0);
        }
        assert_eq!(store.take_turn("a", None, &at(1)).unwrap(), Taken::Holding { branch: None, claimed: false });
        let set = |id: &str, state: &str| {
            sql(&store, "UPDATE delivery_turns SET state = ?2 WHERE work_item_id = ?1", params![id, state])
        };
        assert!(set("b", "holding").is_err(), "a second holding turn");
        assert!(set("b", "held").is_err(), "a held turn beside a holding one");
        set("a", "held").unwrap();
        assert!(set("b", "holding").is_err(), "a holding turn beside a held one");
        assert_eq!(store.take_turn("b", None, &at(1)).unwrap(), Taken::Waits(Wait::Holder("a".into())));
        assert_eq!(state(&store, "b"), TurnState::Waiting);

        sql(&store, "INSERT INTO projects (id, name, default_provider, created_at, updated_at) VALUES ('other', 'Other', 'claude', ?1, ?1)", [at(0)]).unwrap();
        root_of(&store, "other", "c", "pending");
        store.ask_turn("c", &at(0)).unwrap();
        assert_eq!(store.take_turn("c", None, &at(1)).unwrap(), Taken::Holding { branch: None, claimed: false });
    }

    #[test]
    fn take_turn_gives_the_turn_to_the_oldest_waiting_delivery() {
        let store = Store::open_in_memory().unwrap();
        asked(&store, "a", 2);
        asked(&store, "b", 1);
        asked(&store, "c", 1);
        assert_eq!(store.take_turn("c", None, &at(3)).unwrap(), Taken::Waits(Wait::Ahead), "b asked as early");
        assert_eq!(store.take_turn("a", None, &at(3)).unwrap(), Taken::Waits(Wait::Ahead));
        assert_eq!(store.take_turn("b", None, &at(3)).unwrap(), Taken::Holding { branch: None, claimed: false });
        assert_eq!(store.take_turn("c", None, &at(3)).unwrap(), Taken::Waits(Wait::Holder("b".into())));

        store.turn_ended("b", &done(), &at(4)).unwrap();
        assert_eq!(store.take_turn("a", None, &at(5)).unwrap(), Taken::Waits(Wait::Ahead), "c asked first");
        assert_eq!(store.take_turn("c", None, &at(5)).unwrap(), Taken::Holding { branch: None, claimed: false });
    }

    #[test]
    fn an_older_delivery_that_no_longer_waits_to_start_keeps_no_one_waiting() {
        let store = Store::open_in_memory().unwrap();
        asked(&store, "cancelled", 0);
        finish(&store, "cancelled", "cancelled");
        asked(&store, "archived", 1);
        sql(&store, "UPDATE work_items SET archived_at = ?2 WHERE id = ?1", params!["archived", at(1)]).unwrap();
        asked(&store, "next", 2);
        assert_eq!(store.take_turn("next", None, &at(3)).unwrap(), Taken::Holding { branch: None, claimed: false });
    }

    #[test]
    fn a_delivery_that_holds_the_turn_takes_it_again_with_its_branch() {
        let store = Store::open_in_memory().unwrap();
        asked(&store, "a", 0);
        let Taken::Holding { branch: Some(made), claimed: true } =
            store.take_turn("a", Some(&claim("b1")), &at(1)).unwrap()
        else {
            panic!("a claims b1")
        };
        assert_eq!((made.status, made.branch.as_str(), made.base_sha.as_str()), (BranchStatus::Creating, "", ""));

        let again = store.take_turn("a", Some(&claim("b2")), &at(2)).unwrap();
        assert_eq!(again, Taken::Holding { branch: Some(made), claimed: false }, "another call makes b1");
        assert_eq!(store.project_branch("b2").unwrap(), None);

        store.branch_ready("b1", "sonata/shop", &"a".repeat(40)).unwrap();
        let Taken::Holding { branch: Some(ready), claimed: false } = store.take_turn("a", None, &at(3)).unwrap() else {
            panic!("a holds b1")
        };
        assert_eq!(
            (ready.id.as_str(), ready.status, ready.branch.as_str()),
            ("b1", BranchStatus::Ready, "sonata/shop")
        );
    }

    #[test]
    fn a_delivery_waits_while_another_holds_is_held_or_was_running_at_the_upgrade() {
        let store = Store::open_in_memory().unwrap();
        asked(&store, "a", 0);
        asked(&store, "b", 1);
        store.take_turn("a", None, &at(2)).unwrap();
        assert_eq!(store.take_turn("b", None, &at(2)).unwrap(), Taken::Waits(Wait::Holder("a".into())));
        store.turn_ended("a", &held(), &at(3)).unwrap();
        assert_eq!(store.take_turn("b", None, &at(3)).unwrap(), Taken::Waits(Wait::Holder("a".into())));
        assert!(store.decide_turn("a", &TurnDecision::Kept, &at(4)).unwrap());

        root_of(&store, DEFAULT_PROJECT, "old", "working");
        assert_eq!(store.adopt_deliveries(&["old".into()], &at(4)).unwrap(), 1);
        assert_eq!(store.take_turn("b", None, &at(5)).unwrap(), Taken::Waits(Wait::Holder("old".into())));
        finish(&store, "old", "succeeded");
        store
            .turn_ended("old", &TurnEnd { hold: None, end_sha: None, commits: None, leftovers: None }, &at(6))
            .unwrap();
        assert_eq!(store.take_turn("b", None, &at(6)).unwrap(), Taken::Holding { branch: None, claimed: false });
    }

    #[test]
    fn with_copies_off_the_turn_comes_with_no_branch_and_the_ready_one_stays() {
        let store = Store::open_in_memory().unwrap();
        asked(&store, "a", 0);
        take_ready(&store, "a", &claim("b1"));
        store.turn_ended("a", &done(), &at(2)).unwrap();
        asked(&store, "b", 3);
        assert_eq!(store.take_turn("b", None, &at(4)).unwrap(), Taken::Holding { branch: None, claimed: false });
        assert!(holding(&store, "b", None));
        assert_eq!(status(&store, "b1"), BranchStatus::Ready);
        assert_eq!(store.project_branches().unwrap().len(), 1);
    }

    #[test]
    fn a_ready_branch_with_the_same_repository_and_base_is_taken_again() {
        let store = Store::open_in_memory().unwrap();
        asked(&store, "a", 0);
        take_ready(&store, "a", &claim("b1"));
        store.turn_ended("a", &done(), &at(2)).unwrap();
        asked(&store, "b", 3);
        let Taken::Holding { branch: Some(row), claimed: false } =
            store.take_turn("b", Some(&claim("b2")), &at(4)).unwrap()
        else {
            panic!("b takes b1")
        };
        assert_eq!((row.id.as_str(), row.status), ("b1", BranchStatus::Ready));
        assert!(holding(&store, "b", Some("b1")));
        assert_eq!(store.project_branch("b2").unwrap(), None, "the claim is not used");
        let turn = store.delivery_turn("b").unwrap().unwrap();
        assert_eq!((turn.asked_at, turn.started_at, turn.start_sha), (at(3), Some(at(4)), None));
        store.turn_started("b", &"b".repeat(40), &at(5)).unwrap();
        store.turn_started("b", &"c".repeat(40), &at(6)).unwrap();
        let turn = store.delivery_turn("b").unwrap().unwrap();
        assert_eq!((turn.start_sha, turn.started_at), (Some("b".repeat(40)), Some(at(5))), "it keeps its start");
    }

    #[test]
    fn a_ready_branch_that_cannot_be_used_makes_the_line_wait_until_it_may_be_tried_again() {
        let store = Store::open_in_memory().unwrap();
        asked(&store, "a", 0);
        take_ready(&store, "a", &claim("b1"));
        store.give_back_turn("a").unwrap();
        store.branch_unusable("b1", "the folder is gone", &at(10)).unwrap();
        let turn = store.delivery_turn("a").unwrap().unwrap();
        assert_eq!(
            (turn.state, turn.branch_id, turn.started_at, turn.asked_at),
            (TurnState::Waiting, None, None, at(0))
        );

        assert_eq!(store.take_turn("a", Some(&claim("b2")), &at(5)).unwrap(), Taken::Waits(Wait::BranchUnusable));
        assert_eq!(state(&store, "a"), TurnState::Waiting);
        let Taken::Holding { branch: Some(row), claimed: false } =
            store.take_turn("a", Some(&claim("b2")), &at(10)).unwrap()
        else {
            panic!("a takes b1 again")
        };
        assert_eq!((row.id.as_str(), row.attempts, row.error.as_deref()), ("b1", 1, Some("the folder is gone")));
        store.branch_usable("b1").unwrap();
        let row = store.project_branch("b1").unwrap().unwrap();
        assert_eq!((row.attempts, row.retry_at, row.error), (0, None, None));
    }

    #[test]
    fn take_turn_retires_a_branch_whose_folder_or_base_changed() {
        let store = Store::open_in_memory().unwrap();
        asked(&store, "a", 0);
        take_ready(&store, "a", &claim("b1"));
        store.branch_unusable("b1", "locked", &at(1)).unwrap();
        store.turn_ended("a", &done(), &at(2)).unwrap();

        asked(&store, "b", 3);
        let folder = BranchClaim { repository: "/code/other".into(), ..claim("b2") };
        let Taken::Holding { branch: Some(row), claimed: true } = store.take_turn("b", Some(&folder), &at(4)).unwrap()
        else {
            panic!("b claims b2")
        };
        assert_eq!(
            (row.id.as_str(), row.status, row.repository.as_str()),
            ("b2", BranchStatus::Creating, "/code/other")
        );
        let old = store.project_branch("b1").unwrap().unwrap();
        assert_eq!((old.status, old.attempts, old.retry_at), (BranchStatus::Retiring, 0, None), "retired at once");
        assert!(holding(&store, "b", Some("b2")));
        store.branch_ready("b2", "sonata/shop-2", &"a".repeat(40)).unwrap();
        store.turn_ended("b", &done(), &at(5)).unwrap();

        asked(&store, "c", 6);
        let base = BranchClaim { base_branch: "develop".into(), ..folder.clone() };
        let base = BranchClaim { id: "b3".into(), path: claim("b3").path, ..base };
        assert!(matches!(store.take_turn("c", Some(&base), &at(7)).unwrap(), Taken::Holding { claimed: true, .. }));
        assert_eq!((status(&store, "b2"), status(&store, "b3")), (BranchStatus::Retiring, BranchStatus::Creating));
        assert_eq!(store.current_branch().unwrap().map(|row| row.id), Some("b3".into()));
        let ids: Vec<String> = store.project_branches().unwrap().into_iter().map(|row| row.id).collect();
        assert_eq!(ids, ["b3", "b2", "b1"], "newest first");
        assert_eq!(
            store.branches_to_retire(&at(8)).unwrap().into_iter().map(|row| row.id).collect::<Vec<_>>(),
            ["b1", "b2"]
        );
    }

    #[test]
    fn a_branch_being_made_with_no_turn_on_it_makes_the_line_wait() {
        let store = Store::open_in_memory().unwrap();
        asked(&store, "a", 0);
        store.take_turn("a", Some(&claim("b1")), &at(1)).unwrap();
        store.give_back_turn("a").unwrap();
        assert_eq!(store.take_turn("a", Some(&claim("b2")), &at(2)).unwrap(), Taken::Waits(Wait::BranchUnusable));
        store.branch_failed("b1", "Git failed").unwrap();
        assert!(matches!(
            store.take_turn("a", Some(&claim("b2")), &at(3)).unwrap(),
            Taken::Holding { claimed: true, .. }
        ));
    }

    #[test]
    fn a_branch_that_could_not_be_made_fails_its_turn() {
        let store = Store::open_in_memory().unwrap();
        asked(&store, "a", 0);
        store.take_turn("a", Some(&claim("b1")), &at(1)).unwrap();
        store.name_branch("b1", "sonata/shop", &"a".repeat(40)).unwrap();
        assert!(store.branch_name_used("sonata/shop").unwrap());
        assert!(!store.branch_name_used("sonata/shop-2").unwrap());
        store.branch_failed("b1", "Git failed").unwrap();
        store.turn_failed("a", "Git failed").unwrap();
        let turn = store.delivery_turn("a").unwrap().unwrap();
        assert_eq!((turn.state, turn.error.as_deref()), (TurnState::Failed, Some("Git failed")));
        assert_eq!(store.current_branch().unwrap(), None);
        assert!(store.take_turn("a", None, &at(2)).is_err(), "a failed turn is not taken again");
        assert!(store.branches_creating().unwrap().is_empty());
    }

    #[test]
    fn only_a_held_turn_is_kept_or_discarded() {
        let store = Store::open_in_memory().unwrap();
        asked(&store, "a", 0);
        store.take_turn("a", None, &at(1)).unwrap();
        let discard = TurnDecision::Discarded { reference: "refs/sonata/discarded/a".into() };
        assert!(!store.decide_turn("a", &discard, &at(2)).unwrap(), "a holding turn");
        store.turn_ended("a", &held(), &at(2)).unwrap();
        assert!(store.decide_turn("a", &discard, &at(3)).unwrap());
        assert!(!store.decide_turn("a", &TurnDecision::Kept, &at(4)).unwrap(), "already discarded");
        let turn = store.delivery_turn("a").unwrap().unwrap();
        assert_eq!(
            (turn.state, turn.hold, turn.discarded_ref.as_deref(), turn.decided_at),
            (TurnState::Discarded, Some(TurnHold::Unfinished), Some("refs/sonata/discarded/a"), Some(at(3)))
        );
    }

    #[test]
    fn a_held_turn_whose_discard_began_is_not_kept() {
        let store = Store::open_in_memory().unwrap();
        let saved = "refs/sonata/discarded/a";
        asked(&store, "a", 0);
        store.take_turn("a", None, &at(1)).unwrap();
        store.turn_discarding("a", saved).unwrap();
        assert_eq!(store.delivery_turn("a").unwrap().unwrap().discarded_ref, None, "a holding turn");
        store.turn_ended("a", &held(), &at(2)).unwrap();
        store.turn_discarding("a", saved).unwrap();
        let turn = store.delivery_turn("a").unwrap().unwrap();
        assert_eq!((turn.state, turn.discarded_ref.as_deref()), (TurnState::Held, Some(saved)));
        assert!(!store.decide_turn("a", &TurnDecision::Kept, &at(3)).unwrap(), "a Discard began");
        let discard = TurnDecision::Discarded { reference: saved.into() };
        assert!(store.decide_turn("a", &discard, &at(4)).unwrap());
        let turn = store.delivery_turn("a").unwrap().unwrap();
        assert_eq!((turn.state, turn.decided_at), (TurnState::Discarded, Some(at(4))));
    }

    #[test]
    fn a_branch_is_not_retired_while_a_turn_holds_is_adopted_or_is_held() {
        let store = Store::open_in_memory().unwrap();
        asked(&store, "a", 0);
        take_ready(&store, "a", &claim("b1"));
        assert_eq!(store.retire_branch("b1").unwrap(), BranchRetire::Busy("a".into()));
        store.turn_ended("a", &held(), &at(2)).unwrap();
        assert_eq!(store.retire_branch("b1").unwrap(), BranchRetire::Held("a".into()));
        assert!(store.decide_turn("a", &TurnDecision::Kept, &at(3)).unwrap());
        root_of(&store, DEFAULT_PROJECT, "old", "working");
        store.adopt_deliveries(&["old".into()], &at(3)).unwrap();
        assert_eq!(store.retire_branch("b1").unwrap(), BranchRetire::Busy("old".into()));
        assert_eq!(status(&store, "b1"), BranchStatus::Ready);

        finish(&store, "old", "succeeded");
        store
            .turn_ended("old", &TurnEnd { hold: None, end_sha: None, commits: None, leftovers: None }, &at(4))
            .unwrap();
        assert_eq!(store.retire_branch("b1").unwrap(), BranchRetire::Retiring);
        assert_eq!(store.retire_branch("b1").unwrap(), BranchRetire::NotCurrent);
        store.branch_retire_error("b1", "a submodule has work", &at(9)).unwrap();
        assert!(store.branches_to_retire(&at(5)).unwrap().is_empty());
        store.retry_turns_now().unwrap();
        assert_eq!(store.branches_to_retire(&at(5)).unwrap().len(), 1);
        store.branch_retired("b1", Some("refs/sonata/leftovers/branch-b1"), &at(6)).unwrap();
        let row = store.project_branch("b1").unwrap().unwrap();
        assert_eq!(
            (row.status, row.leftovers.as_deref(), row.retired_at, row.error),
            (BranchStatus::Retired, Some("refs/sonata/leftovers/branch-b1"), Some(at(6)), None)
        );
        assert_eq!(store.retire_branch("missing").unwrap(), BranchRetire::NotCurrent);
    }

    #[test]
    fn waiting_turns_of_deliveries_that_no_longer_wait_to_start_are_forgotten() {
        let store = Store::open_in_memory().unwrap();
        for id in ["a", "b", "c"] {
            asked(&store, id, 0);
        }
        store.take_turn("a", None, &at(1)).unwrap();
        finish(&store, "a", "failed");
        finish(&store, "b", "cancelled");
        assert_eq!(store.forget_stale_waiting().unwrap(), 1);
        let left: Vec<String> = store.delivery_turns().unwrap().into_iter().map(|turn| turn.work_item_id).collect();
        assert_eq!(left, ["a", "c"], "a holding turn stays until its end");
    }

    #[test]
    fn a_turn_ends_once_its_delivery_is_over() {
        let store = Store::open_in_memory().unwrap();
        asked(&store, "a", 0);
        store.take_turn("a", None, &at(1)).unwrap();
        sql(&store, "UPDATE work_items SET state = 'working' WHERE id = 'a'", []).unwrap();
        root_of(&store, DEFAULT_PROJECT, "old", "working");
        store.adopt_deliveries(&["old".into()], &at(1)).unwrap();
        sql(
            &store,
            "INSERT INTO work_items (id, project_id, parent_id, title, state, created_at) VALUES ('part', ?1, 'a', 'Part', 'working', ?2)",
            params![DEFAULT_PROJECT, at(1)],
        )
        .unwrap();
        assert!(store.turns_to_end(&at(2), &[]).unwrap().is_empty(), "both still work");

        finish(&store, "a", "failed");
        finish(&store, "old", "succeeded");
        let due: Vec<String> =
            store.turns_to_end(&at(2), &[]).unwrap().into_iter().map(|t| t.turn.work_item_id).collect();
        assert_eq!(due, ["old"], "a part of a still works");

        finish(&store, "part", "cancelled");
        let due = store.turns_to_end(&at(2), &[]).unwrap();
        let found: Vec<_> =
            due.iter().map(|t| (t.turn.work_item_id.as_str(), t.title.as_str(), t.outcome.as_deref())).collect();
        assert_eq!(found, [("a", "a", Some("failed")), ("old", "old", Some("succeeded"))]);

        store.turn_end_error("a", "a submodule has work", &at(9)).unwrap();
        let due: Vec<String> =
            store.turns_to_end(&at(2), &[]).unwrap().into_iter().map(|t| t.turn.work_item_id).collect();
        assert_eq!(due, ["old"], "a waits to be tried again");
        store.retry_turns_now().unwrap();
        assert_eq!(store.turns_to_end(&at(2), &[]).unwrap().len(), 2);

        store.turn_ended("a", &held(), &at(3)).unwrap();
        let turn = store.delivery_turn("a").unwrap().unwrap();
        assert_eq!(
            (turn.state, turn.hold, turn.commits, turn.ended_at, turn.error, turn.attempts),
            (TurnState::Held, Some(TurnHold::Unfinished), Some(1), Some(at(3)), None, 0)
        );
        assert_eq!(store.turns_to_end(&at(3), &[]).unwrap().len(), 1, "a held turn has ended");
    }

    #[test]
    fn only_running_deliveries_with_no_turn_are_adopted() {
        let store = Store::open_in_memory().unwrap();
        root_of(&store, DEFAULT_PROJECT, "running", "working");
        root_of(&store, DEFAULT_PROJECT, "over", "finished");
        asked(&store, "pending", 0);
        root_of(&store, DEFAULT_PROJECT, "taken", "working");
        store.ask_turn("taken", &at(0)).unwrap();
        let roots: Vec<String> = ["running", "over", "pending", "taken"].map(String::from).to_vec();
        assert_eq!(store.adopt_deliveries(&roots, &at(1)).unwrap(), 1);
        assert_eq!(state(&store, "running"), TurnState::Adopted);
        assert_eq!(store.delivery_turn("over").unwrap(), None);
        assert_eq!(state(&store, "pending"), TurnState::Waiting);
        assert_eq!(state(&store, "taken"), TurnState::Waiting);
    }

    #[test]
    fn delivery_start_of_run_is_the_part_start_else_the_delivery_start() {
        let store = Store::open_in_memory().unwrap();
        let conn = store.conn.lock().unwrap();
        conn.execute_batch(
            "INSERT INTO bots (id, handle, display_name, color, provider, instructions, created_at, updated_at, project_id) \
             VALUES ('bot', 'planner', 'Planner', '#123456', 'claude', '', '2026', '2026', 'default');
             INSERT INTO sessions (id, bot_id, number, title, created_at, last_activity_at, project_id) \
             VALUES ('chat', 'bot', 1, 'Plan', '2026', '2026', 'default');
             INSERT INTO orchestrations (id, project_id, session_id, request_message_id, status, data) \
             VALUES ('plan', 'default', 'chat', 'request', 'active', '{}');
             INSERT INTO workflow_runs (id, name, definition, request, status, created_at, project_id) VALUES
             ('root-run', 'Change', '{}', 'Do it.', 'running', '2026', 'default'),
             ('part-run', 'Change', '{}', 'Do it.', 'running', '2026', 'default'),
             ('bare-run', 'Change', '{}', 'Do it.', 'running', '2026', 'default'),
             ('other-run', 'Change', '{}', 'Do it.', 'running', '2026', 'default');
             INSERT INTO work_items (id, project_id, parent_id, title, state, workflow_run_id, orchestration_id, execution, created_at) VALUES
             ('root', 'default', NULL, 'Root', 'working', 'root-run', NULL, '{\"started_from\":\"aaa\"}', '2026'),
             ('part', 'default', 'root', 'Part', 'working', 'part-run', 'plan', '{\"started_from\":\"bbb\"}', '2026'),
             ('bare', 'default', 'root', 'Bare', 'working', 'bare-run', 'plan', '{}', '2026'),
             ('other', 'default', NULL, 'Other', 'working', 'other-run', NULL, '{}', '2026');",
        )
        .unwrap();
        drop(conn);
        let start = |run: &str| store.delivery_start_of_run(run).unwrap();
        assert_eq!(start("part-run").as_deref(), Some("bbb"), "the part's own start");
        assert_eq!(start("bare-run").as_deref(), Some("aaa"), "a part that started without one");
        assert_eq!(start("root-run").as_deref(), Some("aaa"), "the delivery's own run");
        assert_eq!(start("other-run"), None, "a delivery with no start");
        assert_eq!(start("missing"), None);
    }
}
