# One project branch: design

Status: implemented (T2–T8) and tried live with real bots (T9: [live-trial.md](live-trial.md), sixth run). This design is T1 of
the plan `~/.claude/plans/we-are-following-this-twinkling-sonnet.md`. It replaces "a copy
of the code per delivery" ([delivery-settings.md](delivery-settings.md) §3.3) with "one
Sonata branch per project; deliveries take turns and add commits to it". It builds on the
per-part turns of [delivery-routes.md](delivery-routes.md) §3.7 and on publication from
[compounding.md](compounding.md) §2.5. The product owner decided the five points in §1 on
2026-12-08. The released version is 2.0.2 (`app/package.json`), so existing users have copies
per delivery and per-delivery pull requests. §9 covers them.

All references are to `crates/sonata-core/src` unless they say otherwise. Line numbers were
checked against commit 0a4c73d. Where the plan and the code disagree, this document follows
the code. §13 lists the differences.

## 1. Summary for product managers

Today each delivery gets its own copy of the code on its own branch. Deliveries of one
project run side by side, never see each other's changes, and each ends as its own pull
request, so they clash later. With copies off, several deliveries change your own folder at
the same time. This change puts every delivery of a project on one line.

- **One branch for the project.** Sonata keeps one copy of the code per project, on a branch
  of its own, started from the branch you chose in Delivery setup. Your own folder stays as
  you left it.
- **Deliveries take turns.** One delivery works at a time. The next one starts from where
  the last one ended, so it sees and builds on its changes. Deliveries start in the order you
  started them. While one waits, its card on the Overview says which delivery it waits for,
  and why: that delivery is working, it needs you (for example to approve a spec or answer a
  question), or its changes wait for you to keep or discard them. A delivery that waits for
  you holds up the later ones, so the Overview also lists it under **Needs you**.
- **A delivery that stops after changing the code pauses the line.** If a delivery fails or
  is cancelled after it changed the code, the next delivery waits. The card asks you to
  choose:
  - **Keep** leaves its changes on the branch, and the next delivery builds on them.
  - **Discard** takes its changes off the branch. The next delivery starts as if it never
    ran. Whoever set up the project can still get the changes back.
  A delivery that stopped without changing anything doesn't pause anything.
- **One draft pull request for the branch.** When Delivery setup allows draft pull requests,
  the Overview shows the project's branch with **Open a draft pull request**. It lists every
  finished delivery on the branch. When more deliveries finish, the button reads **Update
  pull request (2 new deliveries)**. Nothing is pushed until you press it, every time.
- **Start a new branch.** The branch is used until you press **Start a new branch** on the
  Overview, typically after the pull request is merged. The next delivery then starts from
  the start branch as it is at that moment. You can't press it while a delivery is working or
  waits for Keep or Discard. Changing the code folder or the start branch in Delivery setup
  also starts a new branch with the next delivery.
- **Copies off.** If whoever set up the project turns separate copies off, bots work in your
  own folder, and deliveries still take turns there. There is no Keep or Discard, because
  Sonata never undoes anything in your own folder.

A PM still never sees a folder or a commit. The Overview names deliveries by their titles,
and the branch only as "the project's branch". Its name and folder are under **Details** for
whoever set up the project.

## 2. Model and storage

### 2.1 Layout on disk

| Folder | What | Removed |
|---|---|---|
| `<data_dir>/deliveries/<project>/branch-<branch id>/code` | Sonata's worktree of the project's branch (`project_branches.path`) | when the branch is retired (§3.10) |
| `<data_dir>/deliveries/<project>/branch-<branch id>` | the Git ceiling for every Git command in that worktree (`GIT_CEILING_DIRECTORIES`), and where the retirement's scratch index goes | with the worktree |
| `<data_dir>/deliveries/<project>/<task>/evidence` | the delivery's evidence folder: bots' logs and screenshots | when the delivery's turn ends (§3.8) |
| `<data_dir>/deliveries/<project>/<task>/` | the delivery's own folder: `evidence`, and the scratch indexes the turn end writes (`leftovers.index`, `staged.index`) | when the turn ends |
| `<data_dir>/deliveries/<project>/<task>/code` | a delivery's own copy, as today: only the setup check's task and deliveries that started before the upgrade | as today (`tidy_copies`) |

The branch id is a ULID, so `branch-<id>` never clashes with a task folder (a bare ULID) or a
setup check folder (`check-<ULID>`, `engine/delivery.rs:52`).

The evidence folder moves. Today `brief()` puts it beside the copy:
`Path::new(&row.path).with_file_name(EVIDENCE)` (`engine/delivery.rs:1914`). For a delivery on
the project branch it is the delivery's own `<task>/evidence`, never inside `branch-<id>`, so
one delivery's evidence never reaches the next delivery.

`CopyFolders` (`engine/delivery.rs:1620`) gains a separate `ceiling`. For a delivery's own
copy, `ceiling` is the task folder, as today. For the project branch, `ceiling` is
`branch-<id>` and `task` is the delivery's folder. A new `branch_folders(branch, task)` is the
safety check for the new layout, as `copy_folders` (`:1185-1200`) is for the old one. It
requires the canonical deliveries root, then `<project>/branch-<id>/code` exactly equal to
`branch.path` and `<project>/<task>` for the task folder. Project, branch and task ids must be
plain (`[0-9A-Za-z]` only) and no part of the path may be a link. Nothing that writes, cleans,
stops programs or removes folders runs before this check passes.

### 2.2 Migration 27: project branches and turns

New module `store/branch.rs`, entry `Migration::Sql(branch::SCHEMA)` after
`work_items::review_depth` in `MIGRATIONS` (`store.rs:37-209`). The migration only adds tables
and indexes, with `IF NOT EXISTS`, so a database rewound to 26 still opens and no backup is
taken (backups are only for migrations 4, 12, 15 and 16, `store.rs:1345-1366`).

```sql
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
```

Why these columns and states:

- **`project_branches.status`**:
  - `creating`: claimed, worktree being made.
  - `ready`: the project's branch.
  - `retiring`: the PM pressed Start a new branch, or Delivery setup changed. The pass removes
    the worktree.
  - `retired`: worktree gone, branch kept (unless empty).
  - `failed`: it could not be made. Rows are never deleted: `delivery_turns.branch_id` and
    `branch_publications.branch_id` point at them, and `foreign_keys` is on
    (`store.rs:1338`).
- **The unique index covers only `creating` and `ready`.** The plan said "at most one row per
  project is not retired". A worktree whose removal keeps failing (a submodule with unsaved
  work, a locked file) would then block every later delivery. Here a `retiring` row only
  retries, and a new branch can be made beside it.
- **`attempts`, `retry_at`** wait longer after each failure in a row, as `delivery_workspaces`
  does since migration 21 (`store/delivery.rs:26-29`). On a `ready` row they say the
  worktree can't be used right now (§3.3). On a `retiring` row they say the removal failed.
- **`leftovers`**: `refs/sonata/leftovers/branch-<id>`, the uncommitted work saved at
  retirement.
- **`delivery_turns.state`**:
  - `waiting`: started by the PM, waits for the turn. It keeps `asked_at`, which orders the
    line.
  - `holding`: has the turn.
  - `adopted`: a delivery that was running when the upgrade came. It counts as holding but
    has no branch, and several may exist in one project (§3.5).
  - `held`: it ended failed or cancelled after changing the code, and waits for Keep or
    Discard. It still blocks the line.
  - `done`: handed on.
  - `kept` and `discarded`: the PM's choice on a `held` turn.
  - `failed`: the branch could not be made for it.
  The plan had `holding|done|held|kept|discarded`. §13 says why the other three were added.
- **The unique index covers `holding` and `held`.** It is the atomic part of the turn rule:
  two starts racing for the turn can't both win, whatever the engine does.
- **`hold`**: why a turn is `held` (§3.8):
  - `unfinished`: failed or cancelled after committing.
  - `rewritten`: the branch no longer contains the commit the delivery started from.
  - `moved`: a bot left the worktree on another branch or commit.
- **`branch_id`** is NULL for a turn with copies off and for an adopted turn.
- **`start_sha`**: the branch tip when the delivery took the turn.
- **`end_sha`, `commits`**: the tip at the turn's end and `rev-list --count start..end`.
- **`leftovers`, `discarded_ref`**: the refs Sonata wrote for the turn (§3.8, §3.9). A `held`
  turn has `discarded_ref` once a Discard began and did not finish (§3.9).
- **`error`, `attempts`, `retry_at`**: a turn end that failed, with backoff (§3.8).

`work_item_id` has no foreign key, like `delivery_workspaces` (`store/delivery.rs:12-20`).

### 2.3 Rust model (`model.rs`, beside `DeliveryWorkspace` at `:1664`)

```rust
pub struct ProjectBranch {
    pub id: String,
    pub project_id: String,
    pub repository: String,
    /// The canonical worktree path: `<data_dir>/deliveries/<project>/branch-<id>/code`.
    pub path: String,
    /// Empty until the name is chosen (`free_branch`).
    pub branch: String,
    pub base_branch: String,
    /// Empty until the base commit is read.
    pub base_sha: String,
    pub status: BranchStatus,
    pub leftovers: Option<String>,
    pub error: Option<String>,
    pub attempts: u32,
    pub retry_at: Option<String>,
    pub created_at: String,
    pub retired_at: Option<String>,
}
pub enum BranchStatus { Creating, Ready, Retiring, Retired, Failed }

pub struct DeliveryTurn {
    pub work_item_id: String,
    pub project_id: String,
    pub branch_id: Option<String>,
    pub state: TurnState,
    pub hold: Option<TurnHold>,
    pub start_sha: Option<String>,
    pub end_sha: Option<String>,
    pub commits: Option<u32>,
    pub leftovers: Option<String>,
    pub discarded_ref: Option<String>,
    pub error: Option<String>,
    pub attempts: u32,
    pub retry_at: Option<String>,
    pub asked_at: String,
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
    pub decided_at: Option<String>,
}
pub enum TurnState { Waiting, Holding, Adopted, Held, Done, Kept, Discarded, Failed }
pub enum TurnHold { Unfinished, Rewritten, Moved }
```

All three enums serialize `snake_case`. `Workspace` (`engine/delivery.rs:132-139`) gains
`Waiting`: the delivery waits for its turn and stays pending, as `Creating` already does.

`CodeBrief` (`workflow/prompts.rs:232-257`) gains `delivery_start: Option<String>`. That is the
commit the delivery started from on the project branch, beside `part_start`. It is None for a
delivery with its own copy or with copies off.

### 2.4 Store functions (`store/branch.rs`)

They are scoped as the rest of the store is:

- The lists (`current_branch`, `project_branches`, `delivery_turns`) read the store's project.
- The functions that take a turn's task or a branch's id call `check_owner` first, as
  `start_pending_work_item` does. A store scoped to another project refuses the row, and an
  unscoped store acts on any. `take_turn` works in the turn's own project.
- The passes (`turns_to_end`, `forget_stale_waiting`, `branches_to_retire`,
  `branches_creating`, `retry_turns_now`, `adopt_deliveries`) read every project's rows, as
  `delivery_copies_to_tidy`, `delivery_copies_creating` and `retry_delivery_copies_now` do.

Each "one transaction" function takes the connection lock once. The answer types
(`BranchClaim`, `Taken`, `Wait`, `TurnEnd`, `TurnDecision`, `BranchRetire`, `TurnToEnd`) are in
`store/branch.rs`, re-exported from `store`.

| Function | What it does |
|---|---|
| `project_branch(id)`, `current_branch()` | a row; the project's `creating` or `ready` row |
| `project_branches()` | the project's rows, newest first, for the Overview |
| `delivery_turn(work_item)`, `delivery_turns()` | a turn; the project's turns in `asked_at` order |
| `ask_turn(work_item, now)` | `INSERT OR IGNORE` a `waiting` row, for a root task only |
| `take_turn(work_item, claim, now)` | one transaction, §3.2. Answers `Taken::Holding { branch, claimed }` or `Taken::Waits(Wait)`, with `Wait::Holder(task)`, `Wait::Ahead` or `Wait::BranchUnusable`. It sets `started_at` when it gives the turn. A turn that is neither `waiting` nor `holding`, or no turn, is an internal error |
| `give_back_turn(work_item)` | `holding` back to `waiting`, `asked_at` kept; `branch_id`, `start_sha` and `started_at` cleared |
| `turn_started(work_item, start_sha, now)` | sets `start_sha` and `started_at` on the holding row, only while it has no `start_sha` |
| `turn_failed(work_item, error)` | `holding` to `failed` |
| `name_branch(id, branch, base_sha)` | records the name and base commit of a `creating` row before `worktree add`, as `name_delivery_copy` does, so recovery can undo a make a crash cut short (§3.3, §3.12) |
| `branch_name_used(branch)` | whether any project's row ever had this name, for `free_branch` (§3.3) |
| `branch_ready(id, branch, base_sha)`, `branch_failed(id, error)` | the end of making a branch |
| `branch_unusable(id, error, retry_at)`, `branch_usable(id)` | a ready branch whose worktree can't be used now (§3.3), and back |
| `turns_to_end(now, kept)` | holding and adopted turns whose root is not busy and whose `retry_at` has passed, with the root's title and outcome (§3.8) |
| `turn_ended(work_item, end, now)`, `turn_end_error(work_item, error, retry_at)` | the turn end's result. `TurnEnd { hold, end_sha, commits, leftovers }` ends `held` when `hold` is set, else `done`; `now` is `ended_at` |
| `forget_stale_waiting()` | deletes `waiting` rows whose root is no longer pending: it was cancelled or failed before it got the turn |
| `decide_turn(work_item, decision, now)` | `held` to `kept` or `discarded` (with `discarded_ref`), `WHERE state='held'`, and for `kept` only while `discarded_ref` is NULL; answers whether it changed a row |
| `turn_discarding(work_item, reference)` | sets `discarded_ref` on a `held` row, before Discard moves the branch back (§3.9) |
| `retire_branch(id)` | one transaction, §3.10: answers `BranchRetire::Busy(task)` while a turn of the project holds or is adopted, `Held(task)` while one is held, `NotCurrent` unless the row is `ready` or `creating`; otherwise the row becomes `retiring`, with its backoff cleared, and it answers `Retiring` |
| `branches_to_retire(now)`, `branch_retired(id, leftovers, now)`, `branch_retire_error(id, error, retry_at)` | the retirement pass |
| `branches_creating()`, `retry_turns_now()` | startup recovery (§3.12) |
| `adopt_deliveries(roots, now)` | `INSERT OR IGNORE` `adopted` rows (§3.5) for the given roots that have no turn, are not pending and are busy, by the CTE below seeded with `roots` |
| `delivery_start_of_run(run)` | the part's `started_from`, else the root's (§2.6) |

`turns_to_end` uses the `BUSY_DELIVERIES` CTE (`store/delivery.rs:369-381`) with its seed taken
from `delivery_turns WHERE state IN ('holding','adopted')` instead of ready copies. The CTE
becomes a function of its seed, `busy_deliveries(seed)` in `store/delivery.rs`, so both passes
share one definition. Its rules stay the same:
a root is busy while it or a task below it is unfinished, has a kept session (`?2`, the
`keep_copies` list, `engine/delivery.rs:812`), runs a workflow run that is running or paused, or
has a chat that opened such a run or coordinates an active plan. A root that is still pending
is unfinished, so a turn whose branch is still being made never ends.

`entity_project` (`store/projects.rs:208-216`) learns `project_branches`, so that Tauri commands
can pass a branch id to `request_project`.

### 2.5 What stays in `delivery_workspaces`

The table, its functions and `tidy_copies`' removal of own copies stay as they are. They now
serve only:

- the setup check's task, which always takes the own-copy path and never takes the turn. Its
  throwaway copy for the `copy` item (`check_copy`, `engine/delivery.rs:322-343`) is
  unchanged;
- deliveries that started before the upgrade with their own copy, until `tidy_copies`
  removes it;
- `copy_state` and `publishable` for those deliveries' cards.

No new row is written for a delivery that takes the turn. `claim_delivery_copy` is called only
for the setup check.

### 2.6 The delivery's start on the root task

`orch::Task.started_from` (`orchestration.rs:114-117`) is already written for parts, in the
`work_items.execution` JSON. The root's start now goes there too, with no migration.
`start_pending_work_item` (`store/work_items.rs:847-910`) gains a `started_from: Option<&str>`
argument and sets `task.started_from` before it writes the execution back (`:907`). The turn
row's `start_sha` is the same commit. The turn row is what the turn end and Discard compare
against. The execution's copy lets one query serve parts and roots:

```sql
-- delivery_start_of_run(run): the part's start, else its delivery's
SELECT COALESCE(
  (SELECT json_extract(execution,'$.started_from') FROM work_items
    WHERE workflow_run_id = ?1 AND orchestration_id IS NOT NULL ORDER BY rowid LIMIT 1),
  (SELECT json_extract(execution,'$.started_from') FROM work_items WHERE id = ?2))
```

`?2` is `root_task_of_run(run)`'s id. `part_started_from` (`store/delivery.rs:236-247`) keeps its
meaning: the part's own start, for the Code section's part sentence. The callers that today
fall back to the base call `delivery_start_of_run` instead (§3.7).

### 2.7 Migration 28

`branch_publications`, for T6, is in §4.6.

### 2.8 Upgrade tests

Migration 27 goes in `tests/delivery.rs`, beside the copy tests, as
`a_database_from_before_project_branches_opens_with_its_copies_unchanged`. It follows the
pattern of `tests/gates.rs:725-760`:

1. Open a harness and make a delivery with a ready own copy. Close it.
2. `DROP TABLE delivery_turns; DROP TABLE project_branches; PRAGMA user_version=26;`.
3. Relaunch. Assert `user_version` is `LATEST`, no `.bak` file is next to the database, and the
   `delivery_workspaces` row is byte for byte the same.
4. Assert the indexes. A second `ready` branch row for the project fails, and a `retiring`
   one beside a `ready` one succeeds. A second `holding` turn fails, and a `held` one beside a
   `holding` one fails. Two `adopted` turns beside a `holding` one succeed.
5. Rewind (`PRAGMA user_version=26` with the tables there). Relaunch. It opens at `LATEST`.

`const LATEST` moves from `tests/delivery.rs:92` to `tests/support/mod.rs` and becomes 27, then
28 with T6. The hard-coded 26s in `tests/gates.rs:652`, `:688`, `:714`, `:741`, `:756`,
`tests/publication.rs:1347`, `:1351` and `tests/receipts.rs:341` now read `LATEST`, so T6 bumps
one line. The tests inside `store.rs` already use `MIGRATIONS.len()`.

Migration 28 goes in `tests/publication.rs`, beside the test at `:1331`, as
`a_database_from_before_branch_publications_opens_with_its_publications_unchanged`. It uses the
same steps, with a `delivery_publications` row that must read back unchanged.

## 3. Engine behaviour

### 3.1 Which roots take turns

A root task takes the turn when `ensure_copy` (`engine/delivery.rs:596-635`) would give it code.
That means Delivery setup is saved and `delivers()` (`:875`) is true, and it is not the setup
check (`is_setup_check`, `:937`). Parts never take the project turn. They take turns inside
their delivery, as today (`part_running_conn`, `store/delivery.rs:353-364`; `startable`,
`store/orchestration.rs:775-791`; `waits_turn`, `engine/orchestration.rs:246`). Roots that are
no delivery, such as a bot task in a project with no code workflow, never wait.

### 3.2 Asking for and taking the turn

`ensure_copy` becomes:

1. As today, it answers `Workspace::None` without settings or for a root that is no delivery
   (`:597-605`).
2. If the root has a `ready` `delivery_workspaces` row, it answers that copy's brief, as
   today. That covers the setup check after its first start and a delivery from before the
   upgrade.
3. The setup check goes through today's own-copy path (`copy_claim`, `claim_delivery_copy`,
   `make_copy`, `:612-634`), or the repository brief with copies off (`:609-611`).
4. Every other delivery calls `ask_turn`, then `take_turn` with a `BranchClaim`. The claim
   carries a new ULID, the canonical `branch-<id>/code` path, and Delivery setup's repository
   and base branch. With copies off it passes no claim.

`take_turn`, in one transaction:

1. **Re-entry.** If this turn is already `holding`, it answers its branch. A
   `start_work_item` that left the task pending (for example while the branch is made)
   comes back here.
2. **Someone holds the line.** If another turn of the project is `holding`, `held` or
   `adopted`, it answers `Waits(Holder(id))`.
3. **First in, first out.** If an older `waiting` turn of the project exists (by `asked_at`,
   then `work_item_id`), it answers `Waits(Ahead)`. Its root must be pending, not archived,
   and its project not archived.
4. **Copies off.** With no claim, it sets the turn `holding` with no branch and answers
   `Holding { branch: None }`.
5. **A ready branch** whose `repository` and `base_branch` equal the claim's:
   - If `retry_at` is still in the future, the worktree is not usable now (§3.3). It answers
     `Waits(BranchUnusable)`.
   - Otherwise it sets the turn `holding` with that branch.
6. **A ready branch that differs** (Delivery setup changed, §3.11). It sets that row
   `retiring`, inserts the claim as `creating`, and sets the turn `holding` with the new id.
   This is safe because no turn holds or is held.
7. **No current branch.** It inserts the claim as `creating` and sets the turn `holding` with
   it. It answers `claimed: true`.
8. **A `creating` row** that this call didn't insert is one being made by another call for
   this same turn. Step 1 finds it, because that call set the turn `holding` with it. It
   answers `Holding { claimed: false }`, and `ensure_copy` answers `Workspace::Creating`. A
   `creating` row that no turn holds answers `Waits(BranchUnusable)`. The engine prevents that
   row by calling `branch_failed` before `turn_failed` or `give_back_turn`.

The turn is taken atomically. The partial unique index rejects a second `holding` row even if
two engines raced. The insert into `project_branches` is guarded the same way. The plan said
"check again in `start_pending_work_item`". That is no longer needed: the claim itself is
atomic, and `start_pending_work_item` only starts a root that is still pending (`store/work_items.rs:860`).

Then, outside the transaction:

- **claimed** makes the branch (§3.3). On success it reads the tip. On failure it calls
  `branch_failed` and `turn_failed`, and answers `Refusal::DeliveryCopyFailed`, which fails the
  task as today (`engine/work_items.rs:460-467`).
- **ready** checks the folders and that Git still lists the worktree on its branch (§3.3).
  If the worktree can't be used, it calls `give_back_turn` and `branch_unusable`, and answers
  `Workspace::Waiting`.
- **start_sha.** If the turn has no `start_sha`, it reads `rev-parse --verify --quiet
  refs/heads/<branch>^{commit}` in the worktree, with the ceiling, and calls `turn_started`. A
  turn that already has one, after a restart, keeps it.
- **The delivery's folder.** It makes `<task>/evidence`. If that fails (for example, a link or a
  file is in its place), it calls `turn_failed` and answers `Refusal::DeliveryCopyFailed`: the
  delivery fails, and the branch stays ready for the next one.
- It answers `Workspace::Ready(brief)`. The brief has `copy = { path, branch, evidence:
  <task>/evidence }` and `delivery_start = start_sha`.

`start_work_item` (`engine/work_items.rs:414-546`) handles `Workspace::Waiting` as it handles
`Creating` at `:456-459`: it emits and leaves the task pending. It passes
`brief.delivery_start` to `start_pending_work_item` as `started_from`, for both a bot task and
a workflow.

**Why reconcile alone isn't first in, first out.** The plan relied on
`reconcile_work_items` retrying pending roots in `created_at` order (`engine/work_items.rs:145`,
`store/work_items.rs:934`). Three things break that:

- `create_work_item` starts a root without `manual_start` at once (`:339`), ahead of older
  roots that wait.
- A root with `manual_start` joins the line when the PM presses Start, not when it was
  created.
- `tidy_copies` runs after the pending-root loop (`:167`), so a turn that ends in that pass
  would let the next delivery start only at a later, unrelated reconcile.

`asked_at` fixes the first two. §3.8 fixes the third.

### 3.3 Making the project branch, and using it again

**Make** (a new `make_branch`, beside `make_copy` at `engine/delivery.rs:977`):

1. Check `branch_folders`. Make `branch-<id>`, which must not exist yet (as `:1945`, "a copy
   never takes over a folder it did not make").
2. Read the base commit with `base_commit` (`:1018`).
3. Choose the name with `free_branch` (`:1028`). Start from `sonata/<project slug>`, where the
   slug is the project's name folded as `branch_name` folds a title (`:1935-1943`), at most 40
   characters, else `project`. Skip any name that an existing `project_branches` row ever
   used (`branch_name_used`), as well as local refs. So `-2`, `-3` and so on are never reused.
   A name a row had is skipped without asking Git; only the names left are looked up as local
   refs, and the make fails ("the branches `sonata/<slug>` to `sonata/<slug>-<n>` are all
   taken") only once the repository has 100 of them. However many branches had the name
   before, a project gets a new one. A forge's list of pull requests for a name then never
   shows an earlier branch's pull request (§12 Q5). Record the name and base with
   `name_branch`, as `make_copy` calls `name_delivery_copy` (`:1001`), so recovery knows which
   branch to undo.
4. Run `worktree add -b <branch> <path> <base_sha>`, as `check_out_copy` does (`:993-1016`).
5. Call `branch_ready`. On failure, run `undo_copy`'s steps for the branch (`:1043`). That
   means Git's record only if Git registered it, the folder only inside the deliveries root,
   and the new branch only if nothing is on it.

**Use again.** At each take, a `ready` branch is checked before the turn is used:

1. `branch_folders` passes.
2. `worktree list --porcelain` lists `path` on `refs/heads/<branch>`.
3. The folder is there.

If the folder is missing but Git still lists it (deleted outside Sonata), the take repairs it.
It runs `worktree add --force <path> <branch>` (no `-b`), which reuses Git's record for the
same path. It never repairs if another worktree has the branch checked out, and it never runs
`worktree prune`. If Git doesn't list the path at all, it runs `worktree add <path> <branch>`
without `--force`. If repair fails, or the branch ref is gone, the take calls
`branch_unusable` with the error and a backoff (`retry_delay`), and the line waits. The
Overview says so (§6.2). The PM can still press Start a new branch: nothing holds the turn.
Sonata never starts a new branch on its own because the old one broke (decision 5).

### 3.4 Copies off

The same turn rule applies with no branch. The turn is `holding` with `branch_id` NULL. The
bots get the repository brief, as today (`brief(None, …)`). The engine runs no Git in the
user's checkout, writes no `start_sha`, and the turn always ends `done`: there is no Keep or
Discard. This closes the gap the plan names: today every delivery of a project with copies
off works in the user's checkout at the same time.

A ready branch from when copies were on stays. Deliveries with copies off don't touch it, and
the Overview still shows it with its pull request. When copies are turned on again, the next
delivery takes that branch, if the repository and base still match.

### 3.5 Deliveries that started before the upgrade

At startup (§3.12), `adopt_running_deliveries` looks at every root that:

- is a delivery (`delivers`, not the setup check);
- has no turn row;
- is not pending;
- is busy as the CTE of §2.4 counts it, seeded with every such root.

It gives each one an `adopted` turn with no branch. Several may exist in one project: two
deliveries that ran side by side before the upgrade both go on until they end. Until every
adopted turn of the project has ended, no new delivery takes the turn. An adopted turn ends
`done` with no Git: its own copy, if it has one, is removed by `tidy_copies` as today.

A delivery from before the upgrade that never started (still pending) has no copy and no
turn. When it starts, it asks for the turn like any other.

### 3.6 Who reads the code, and when

The readers below resolve a root's code through one new function, `code_of(root)`, in this
order:

1. A `ready` `delivery_workspaces` row: the delivery's own copy, read as today with
   `copy_folders`.
2. A `holding` turn with a branch whose row is `ready`: the project branch, with
   `branch_folders`.
3. A `holding` or `adopted` turn with no branch, or no turn row at all for a delivery: the
   repository. The last case is a delivery from before the upgrade with copies off, where
   `root_brief` keeps its rule at `:769-772`.
4. Anything else: none.

| Reader | Anchor | With the project branch |
|---|---|---|
| `ready_folders`, `ready_copy`, `run_copy`, `run_copy_git`, `session_copy` | `engine/delivery.rs:689-723` | the worktree and its folders, only while the delivery holds the turn |
| `root_brief`, `run_brief`, `session_brief`, `opener_brief` | `:638-641`, `:671-687`, `:763-775` | the branch brief while holding, with `delivery_start` from the turn; the repository brief for a copies-off or adopted turn; None once the turn ended |
| `part_start` | `:647-668` | reads the branch tip in the worktree, ceiling `branch-<id>` |
| `delivery_of_session` | `:677-681` | unchanged: Some while `root_brief` is, so parts keep taking turns inside a delivery |
| `run_candidate`, `read_candidate` | `:730-756` | `base_sha` is the delivery start (§3.7) |
| `check_proof_copy` | `:903-923` | a holding branch turn counts as "has a copy"; a copies-off turn of a started delivery gives `deliveryProofStartedWithoutCopy` |
| approvals `on_disk` | `engine/approvals.rs:120` | `run_copy`: approved files are read only while the delivery holds the turn |
| `evidence.rs` | `engine/evidence.rs:48` | `session_copy`, the worktree |
| skip-review check | `engine/workflows.rs:532` | `run_candidate`, unchanged |
| programs left at a step's end | `engine/workflows.rs:717`, `programs_left` `engine/delivery.rs:1159` | looks in `branch-<id>` and in the delivery's folder |
| the stamp's candidate | `engine/asking.rs:85` | `run_candidate`, unchanged |

Once a delivery's turn ends, its bots no longer get the code. That matches today, where a
removed copy gives None (`:763-775`). A PM who writes in a finished delivery's chat gets a bot
with no Code section, as today after the copy is removed.

### 3.7 The delivery's start: briefs, proofs, gates, the candidate

The commit a delivery's change is measured from becomes: the part's start, else the
delivery's start, else the base.

- **Code section.** `run_brief` (`:638-641`) sets `part_start` from `part_started_from(run)`,
  and `delivery_start` from the turn (through `code_of`). `code_section`'s "(from …)" names
  `part_start`, else `delivery_start`, else the base branch. §8.1 has the sentences.
- **Fails first** (`workflow/gates.rs:684`): `code.head_sha == part_start.unwrap_or(&code.base_sha)`
  stays as it is. `code.base_sha` is now the delivery's start, because the candidate's base is
  (below). The `part_start` its caller passes comes from `delivery_start_of_run`.
- **Proofs** (`engine/proofs.rs:54`, `:84-88`, `:140`): `part_started_from(..)` becomes
  `delivery_start_of_run(..)`. The fallback to the candidate's `base_sha` then only applies to
  a delivery with its own copy, where it is right.
- **The candidate** (`read_candidate`, `engine/delivery.rs:743-756`): `base_sha` is the turn's
  `start_sha` for a branch turn. For an own copy it stays the row's base. `still_covers`
  (`workflow/gates.rs:862-865`) compares base, branch and head. All three stay fixed within a
  delivery, so nothing changes there.
- **Submodule check** (`repositories_with_work`, `engine/delivery.rs:1211`): it takes the base
  as an argument instead of reading `row.base_sha`. That is the turn's `start_sha` at a turn
  end, and the branch's `base_sha` at retirement.
- **The receipt contract** says the candidate's base is "the commit the delivery started
  from". §8.5 has the wording.

Approved files on disk are read only while the delivery holds the turn (§3.6). An approved spec
of an earlier delivery stays on the branch, but no later run checks it: approvals belong to
their own run.

### 3.8 Ending the turn

A new `end_turns()` runs inside `tidy_copies` (`engine/delivery.rs:783-801`), in the same
`tidying` lock and with the same `kept` sessions, after the own copies are tidied.
`tidy_copies` then answers `Result<bool>`: whether a turn ended or a branch was retired. For
each turn from `turns_to_end`:

- **Copies off or adopted** (`branch_id` NULL): `turn_ended(done)`. No Git runs.
- **The branch is still being made**: skip it.
- **The branch is no longer in use** (`retiring`, `retired` or `failed`): `turn_ended(done)`,
  logged. No Git runs.
- **A branch turn**, in this order. Each Git command runs in the worktree, with the ceiling
  `branch-<id>`, hooks off and `-c submodule.recurse=false`.
  1. `branch_folders` passes, and Git lists the worktree. If the folder is gone (deleted
     outside Sonata), skip steps 2 and 4 and read the tip in the repository. Step 3 still
     runs, as `remove_copy` does: programs may still run in the delivery's folder. What an
     earlier pass that failed later wrote still counts: a `moved` finding on the row, and the
     ref `refs/sonata/leftovers/<task>` if it saved one, so a folder deleted between two
     passes doesn't hand the branch on without the PM's Keep or Discard.
  2. `repositories_with_work(folders, start_sha)`. If a submodule or an inner repository
     holds work Sonata can't save, record the error with `turn_end_error` and a backoff, and do
     nothing else. The line waits, and the card says so (§6.1). This is the rule
     `remove_copy` has had since a43eccb.
  3. `stop_programs` in `branch-<id>` and in the delivery's folder. The notices go to the
     delivery's chat (§3.13).
  4. `save_leftovers` (`:1299-1341`) writes `refs/sonata/leftovers/<task>` when the worktree
     has uncommitted or staged work. The scratch index goes in the delivery's folder, made
     again if something removed it. `symbolic-ref -q HEAD` tells whether HEAD is still on
     `refs/heads/<branch>`. If not, `moved` is set, and the leftovers commit's parent is that
     HEAD, so the off-branch commits are kept too; with no uncommitted work, the ref names that
     HEAD itself. A ref an earlier pass saved before it failed is found again and recorded, and
     never moved to a commit that doesn't hold it (`point_leftovers`): a pass that tries again
     after a failure before the put-back saves the worktree again as a commit whose parents are
     that commit and the earlier one. The ref is written on the still-`holding` row
     (`turn_saved`, `leftovers`) just before the put-back, so a pass that tries again after a
     put-back that failed part-way (`reset --hard` or `checkout --force` ran, `clean -fd`
     didn't) saves nothing of the worktree, which no longer holds what the delivery left: the
     ref keeps the files the earlier pass saved. A `moved` finding is written on the
     still-`holding` row (`turn_moved`, `hold = moved`) before the put-back, so a pass that
     tries again after `checkout --force` ran still holds the turn as `moved`, and saves nothing
     over the earlier ref.
     Then, after the reads of step 5, the worktree is put back:
     - `checkout --force <branch>` if HEAD moved;
     - `reset --hard`, with no commit named, so the branch doesn't move;
     - `clean -fd`, which leaves ignored files such as `node_modules`.
  5. `end_sha` = `rev-parse refs/heads/<branch>`. `merge-base --is-ancestor <start_sha>
     <end_sha>` tells whether the start is still below the tip. `commits` = `rev-list --count
     <start_sha>..<end_sha>`. These reads run before the put-back of step 4, which never moves
     the branch, so a pass that tries again after a failed put-back reads the same.
  6. The state:
     - `done` when the delivery succeeded, the start is below the tip, and HEAD had not
       moved;
     - `done` when the tip is still `start_sha` and HEAD had not moved, whatever the outcome;
     - otherwise `held`, with `hold = rewritten` if the start is no longer below the tip,
       else `moved` if HEAD had moved, else `unfinished`.
     A `held` turn sends `delivery_held` to the delivery's chat (§5.3).
  7. Remove the delivery's folder (`remove_folder`, `:1759`), only after `branch_folders`
     passed.
  8. `turn_ended`. On any error, from step 1 on: `turn_end_error` with a backoff. The turn
     stays `holding`, and the next pass after `retry_at` tries again.

`drop_empty_branch` (`:1363-1388`) is never called at a turn's end. It also gains a guard: it
returns without deleting any branch that a `project_branches` row names. Only retirement
deletes a project branch, and only an empty one (§3.10).

Then `forget_stale_waiting()` drops the waiting rows of roots that were cancelled before
their turn.

**The next delivery starts at once.** `reconcile_work_items` (`engine/work_items.rs:124-170`)
moves `tidy_copies` into its loop. After the pending-root starts and the ready results, it
runs `tidy_copies()`. It breaks only when no result was ready and `tidy_copies` ended nothing.
`tidy_copies_after(change)` (`:804`), called after a cancel and other changes outside
reconcile, calls `reconcile_work_items` when `tidy_copies` answered true, on an engine with no
project, so the next delivery of any project starts. `tidy_copies` has released the `tidying`
lock by then.

### 3.9 Held deliveries: Keep and Discard

Keep and Discard each take the `tidying` lock for their change, so neither runs while a pass
ends turns, and a Keep and a Discard of one delivery can't both go through.

`Engine::keep_delivery_changes(task)`:

1. A `held` turn with `discarded_ref` is refused `deliveryDiscardUnfinished`: a Discard of it
   began and may have moved the branch back, so only Discard goes on.
2. `decide_turn(task, Kept)`. If no row changed, refuse `deliveryTurnNotHeld`.
3. Send `delivery_kept` to the delivery's chat.
4. `reconcile_work_items`, so that the next delivery starts.

No Git runs. A kept delivery's commits stay where they are.

`Engine::discard_delivery_changes(task)` runs off the async workers (`spawn_blocking`, as
`publish_delivery` does at `engine/publication.rs:184`):

1. The turn must be `held` (`deliveryTurnNotHeld`). Its branch must be `ready`,
   `branch_folders` must pass, and the worktree must be there with HEAD on the branch.
   Otherwise refuse `deliveryDiscardFailed { error }`, with the reason, and the turn stays
   `held`.
2. The tip must still be `end_sha`, or be `start_sha` on a turn whose `discarded_ref` is
   `refs/sonata/discarded/<task>`: an earlier Discard moved the branch back and stopped before
   step 6. Otherwise refuse `deliveryDiscardMoved`: someone moved the branch, and Sonata won't
   guess. A tip at `start_sha` with no `discarded_ref` on the turn is refused too.
3. `update-ref refs/sonata/discarded/<task> <end_sha> 0000000000000000000000000000000000000000`
   (as many zeros as `end_sha` has digits): create only, so an existing ref fails the step,
   unless it already names `end_sha`, as an earlier Discard that stopped after it leaves it.
4. `turn_discarding(task, ref)`, then `update-ref refs/heads/<branch> <start_sha> <end_sha>`:
   compare-and-swap. Skipped when step 2 found the branch already moved back.
5. In the worktree (ceiling, hooks off, `-c submodule.recurse=false`): `reset --hard` and
   `clean -fd`. HEAD is the branch, so the files follow it to `start_sha`.
6. `decide_turn(task, Discarded { ref })`, `delivery_discarded` to the chat, reconcile.

A failure at steps 3 to 5 refuses `deliveryDiscardFailed { error }`, and the turn stays
`held`: no decision, no `delivery_discarded`, and later deliveries wait. A failure at step 5
leaves the branch back at the start and the delivery's files in the worktree. Marking the turn
`discarded` there would start the next delivery on the files the PM discarded, and it could
commit them: `use_branch` checks only that the worktree is on the branch. It doesn't also
refuse a worktree with changes, because Git can report changes right after a checkout (line
endings, file modes, a submodule left at another commit), and that would make every turn wait
for someone to clean the folder. The held turn is the guard.

A failure at step 5, a crash, or a failed write at step 6, leaves the turn `held` with
`discarded_ref` and the branch back at the start. The turn records the ref before the branch
moves, so this is how Sonata knows the move was its own: pressing Discard again skips step 4,
puts the files back and records the decision. Keep is refused from step 4 on, as the
delivery's commits may already be off the branch. If step 4's compare-and-swap failed, the
branch is still at `end_sha` and Discard runs as the first time. The card says a Discard began
(§6.1).

The plan said `git reset --hard <start_sha>` in the worktree. `update-ref` with the old value
is a compare-and-swap, so a branch that moved after the check stays where it is. `reset --hard`
after it only brings the files in line. Both leave a reflog entry.

The commits of a held turn were never published. The pin (§4.2) is the reviewed head of a
`done` turn, and a held turn blocks every turn after it. So Discard never takes back anything
that is in a pull request.

### 3.10 Start a new branch, and retiring

`Engine::start_new_branch(branch_id)`:

1. The row must be the project's `ready` (or `creating`) branch. Otherwise refuse
   `projectBranchNone`.
2. A publication of it must not be under way (§4.7). Otherwise refuse
   `projectBranchPublishing`.
3. `retire_branch` runs in one transaction. A `holding` turn refuses with
   `projectBranchBusy { task }`, an `adopted` turn the same, and a `held` turn with
   `projectBranchHeld { task }`. Otherwise the row becomes `retiring`.
4. Emit, then `tidy_copies_after("a new branch")`.

The retirement pass (`retire_branches()`, in `tidy_copies` after `end_turns`) takes each
`retiring` row whose `retry_at` has passed:

1. `branch_folders` passes.
2. `repositories_with_work(folders, base_sha)` finds nothing to keep. Otherwise record the
   error and back off.
3. `stop_programs` in `branch-<id>`. The notices go to the chat of the branch's newest
   delivery, if there is one.
4. `save_leftovers` to `refs/sonata/leftovers/branch-<id>`.
5. `worktree remove --force <path>` (`unregister`, `:1391`), then remove `branch-<id>`.
6. Delete the branch only if its tip is still `base_sha` and no other worktree has it checked
   out. That is `drop_empty_branch`'s rule, `drop_at_base`, called here directly with the
   branch row, as `drop_empty_branch` itself now keeps every project branch: compare-and-delete
   with `update-ref -d <ref> <base_sha>`.
7. `branch_retired`.

A folder that is gone but still listed by Git is handled as `remove_copy` handles it
(`:1108-1113`). Sonata logs it and leaves Git's record, because it never prunes. The next
delivery makes a new branch from the base tip.

### 3.11 Delivery setup changes, and archiving

When Delivery setup changes the repository or the base branch, the ready branch is retired at
the next take (§3.2 step 6), never while a delivery holds the turn. Other changes (tests, bots,
copies on or off) leave the branch alone.

Archiving a project leaves its branch, worktree and turns as they are. The plan said archiving
retires the branch. But decision 5 says only the PM's button starts a new branch, and an
unarchived project would come back on a new branch. §12 Q6 has the options.
`archive_project` (`store/projects.rs:176-190`) is unchanged. A held turn doesn't block
archiving. `reconcile_work_items` already skips archived projects (`:149`), so their
waiting deliveries stay waiting. The turn-end pass still runs for them, so a delivery that
finished just before the archive hands on cleanly.

### 3.12 Startup recovery

`recover` (`engine.rs:428-470`) calls `recover_branches()` right after `recover_copies()`
(`:449`):

1. `retry_turns_now()`: turn ends and `retiring` rows that failed are tried at once.
   `branch_unusable` backoffs are cleared, as `retry_delivery_copies_now` does today.
2. For each `creating` branch row from an earlier run (`created_at` before `started_at()`,
   `engine/delivery.rs:862`):
   - undo it as a failed make (§3.3);
   - set it `failed` with "Sonata stopped while it made this branch";
   - `give_back_turn` its holding turn, so the delivery is first in line again and keeps its
     `asked_at`.
3. `adopt_running_deliveries()` (§3.5).

`recover_publications` (`:450`) learns the branch rows (§4.7). `reconcile_work_items` (`:455`)
then starts whoever is first in line.

### 3.13 Notices, and which chat gets them

Every notice about a turn goes to the delivery's chat, `delivery_chat(root)`
(`store/delivery.rs:205`), which is the root's primary session. That is where
`copy_programs_stopped` and `copy_programs_left` go today (`stop_programs`,
`engine/delivery.rs:1125`):

- programs stopped or left at the turn's end: the existing `copy_programs_stopped` and
  `copy_programs_left`;
- `delivery_held`, `delivery_kept`, `delivery_discarded` (§5.3).

Retirement's program notices go to the chat of the branch's newest delivery, if it has one, and
are logged either way.

### 3.14 What the engine does to the user's repository

This updates the table in delivery-settings.md §3.3:

| Write | When |
|---|---|
| `.git/worktrees/<name>` metadata | `worktree add` / `worktree remove` of Sonata's own worktrees: the project branch's, a legacy delivery's own copy, the setup check's throwaway copy; `worktree add --force` only to put back the project branch's own missing folder at its own path (§3.3) |
| `refs/heads/sonata/*` | one per project branch, made when it is first needed; one per legacy delivery copy. Moved by bots' commits; moved by Sonata only by Discard's compare-and-swap back to the delivery's start; deleted only when empty, compare-and-delete, at retirement or a legacy copy's removal |
| `refs/sonata/leftovers/<task>` and `refs/sonata/leftovers/branch-<id>`, with their objects | uncommitted work at a turn's end or a branch's retirement, with staged work as a second parent when it differs, and HEAD as the parent when a bot left HEAD off the branch; never moved to a commit that doesn't hold what it named (a pass that tries again adds the earlier commit as a parent); never deleted |
| `refs/sonata/discarded/<task>` | the end of a discarded delivery, before the branch moves back; create-only; never deleted |
| `reset --hard`, `checkout --force <branch>`, `clean -fd` | only in Sonata's own project-branch worktree, at a turn's end and at Discard; `clean` without `-x`, so ignored files stay |

As before, Sonata never runs `checkout`, `reset`, `clean`, `stash` or `commit` in the user's
checkout, never runs `git worktree prune`, and deletes folders only inside
`<data_dir>/deliveries` after the folder check. The publishing push is unchanged
(`engine/publication.rs:516-531`). It pushes a commit of the project branch to the address
Delivery setup recorded, without force.

## 4. Publishing per branch

### 4.1 What may be published

The project's branch may be published (`branch_publishable`) when all of these hold:

- Delivery setup allows draft pull requests (`settings.publication` is Some);
- the branch is the project's `ready` branch, and its `repository` equals Delivery setup's;
- a pin exists (§4.2).

The legacy rule `publishable()` (`engine/publication.rs:752-770`) stays for deliveries with
their own copy. `publish_delivery` (`:184`), `delivery_publications` and the card's
`PublicationPanel` stay for those. A delivery on the project branch has no
`delivery_workspaces` row, so `publishable()` is false for it and its card offers nothing.
Publishing is on the branch panel (§6.2).

### 4.2 The pin

The pin is the commit Sonata pushes. It is the reviewed head of the newest `done` turn on the
branch (by `ended_at`) whose root succeeded and whose run has a reviewed head.
`reviewed_head` (`:400-409`) keeps its rule: the last passed verdict's own receipt carries a
stamp candidate with no uncommitted changes. That candidate's branch and repository must now
equal the branch row's. Today's `branch_at` (`:419-426`) required the branch tip to equal the
head. That becomes "the pin is the tip or one of its ancestors" (`merge-base --is-ancestor
<pin> refs/heads/<branch>`). The PM can publish while a later delivery works: Sonata pushes the
pin, never the tip. If a kept `rewritten` turn left the pin off the branch, publishing refuses
`publicationBranchMoved`.

Commits of a kept delivery that lie below the pin are published with it (§12 Q2). The body
marks them.

`unpublished` (the N in "Update pull request (N new deliveries)") counts the `done` and `kept`
turns with `commits > 0` that ended after `head_turn` (§4.6) and no later than the pin's turn.

### 4.3 Open, then update

`Engine::publish_branch(branch_id, confirm_create)` uses `spawn_blocking` and the lock
`branch:<id>` (§4.7). The steps reuse `steps` (`:287-367`), `checked_remote` (`:457`), `push`
(`:516-531`), `pushed` (`:535`) and the `ForgeTool`:

1. The pin (§4.2), or refuse `publicationBranchUnreviewed`, recorded as `failed`. With no
   delivery on the branch that succeeded, it refuses `publicationBranchNotAllowed` and records
   nothing.
2. `checked_remote`, as today.
3. **Look.** `look` (`:630-691`) adds the number. gh adds `number` to `--json`; glab reads
   `iid`. It also tells merged from closed:
   - gh reads `state` (`OPEN`, `CLOSED`, `MERGED`);
   - glab reads `opened`, `closed`, `merged`, `locked`; `locked` counts as closed.
   `Look` becomes `{ Nothing, Open { url, head, number }, Closed { url, merged }, Many }`.
   `Many` now means more than one *open* pull request. One open pull request beside closed
   ones is `Open`. With none open, a merged one gives `merged`, else a closed one gives
   `closed`.
4. **Merged or closed.** Record the state (`merged` or `closed`), the url and the number,
   then refuse `publicationBranchMerged { url }` or `publicationBranchClosed { url }` (§4.5).
5. **Nothing.** If there is no row, or the last state is `uncertain` and the PM did not
   confirm, this is today's path: `AskFirst` for an uncertain row, else push, `pushed`,
   `creating`, `create`, look again, then `created`, `found` or `uncertain`.
   - `create` is unchanged:
     - gh: `pr create --repo=<repository> --base=<target> --head=<branch> --draft --title=<title> --body-file=<file>`;
     - glab: `mr create --repo=https://<repository> --target-branch=<target> --source-branch=<branch> --draft --title=<title> --description-file=<file> --yes`.
   - `opened` is set, and the state is `created`, only when `create` succeeded. When it failed
     and the look after it lists an open pull request, that one may be someone's, opened since
     the first look (the forge refuses a second one for the branch), or one the failed `create`
     opened anyway. Sonata can't tell them apart, so it records `found` with `opened` false, as
     in step 6, and never rewrites its description. It follows the branch, where Sonata pushed
     the pin, so `head_sha` and `head_turn` are the pin's. With nothing listed, `uncertain`.
   - A row that was `created` or `updated` but whose pull request the forge no longer lists
     goes the same way: the PM confirms before Sonata opens another (`confirmCreate`).
6. **Open, and not the one Sonata recorded** (no row, no number on record, or another
   number: someone opened it by hand, or an `uncertain` attempt did). Record `found` with
   `behind`, as today (`:319-328`), `opened` false, and push nothing.
7. **Open, with the number Sonata recorded** (an update):
   1. If the forge's head is already the pin, skip to step 7.4.
   2. Set `pushing`. Push the pin to `refs/heads/<branch>` without force (`push` as today).
      Git's "rejected (non-fast-forward)" or "(fetch first)" refuses
      `publicationNotFastForward`, as it does for step 5's first push.
   3. `pushed`, as today.
   4. If `opened` is true and the body's SHA-256 differs from `body_sha256`, set `editing` and
      edit the body:
      - gh: `pr edit <number> --repo=<repository> --body-file=<file>`;
      - glab: `mr update <iid> --repo=https://<repository> --description-file=<file> --yes`.
      A pull request Sonata only found keeps its description (§12 Q7).
   5. Look again, for the url. Record `updated`, with `head_sha` = pin, `head_turn` = the
      pin's turn, and `behind` false: `pushed` read the pin on the forge's branch, which the
      pull request follows, and a look right after a push may still list the old head. A
      failed edit records `failed` with
      `publicationUpdateFailed` or `publicationUpdateProgramFailed`. The push already
      happened, so `head_sha` and `head_turn` are recorded anyway.
   6. **Nothing new.** When step 7.1 skipped the push and step 7.4 had no edit to make, the
      attempt changed nothing, and it doesn't claim an update. The row keeps its state when
      that was `created`, `found` or `updated`, else it records `found`: the pull request was
      found open as it is. `head_sha`, `head_turn`, `behind` false and the url are recorded as
      in step 7.5. The answer carries `unchanged: true`, which is never stored (like
      `confirm_create`), and the panel says `publication.unchanged` (§6.2). The sixth live
      trial saw "Pull request updated" after such a click.

What the row knows of a pull request (its number, `opened`, `body_sha256`, its head, title,
state and url) holds only for the forge repository it was learned in: the same forge and
`repository` (`host/owner/repo`), which is where the forge's tool looks, opens and edits. When
Delivery setup now names another, the attempt starts as if there were no row there, keeping
only `created_at`. An open pull request of the same number in the new repository is step 6's
`found`, and its description is never rewritten. With nothing listed there, step 5 opens one
without asking for `confirmCreate`. Another remote, or another address of the same repository,
keeps what the row knows.

The flags were checked against the forge tools' own manuals.

- **gh.** `gh pr edit [<number> | <url> | <branch>]` takes `-F/--body-file <file>` and
  `-R/--repo [HOST/]OWNER/REPO`.
- **glab.** `glab mr update [<id> | <branch>]` takes `--description-file <file>` (`-` reads
  standard input), `-y/--yes` and `-R/--repo` (a full URL works).
- **Why a number.** Editing by number, not by branch, means the edit can't land on another
  pull request of the same branch.
- **Risk.** The first glab version with `mr update --description-file` is not known (§10).
  The plan said `--description`. A file keeps a 60,000-character body off the command line.

### 4.4 The body and title

The title is `<project name>: changes from Sonata`, flattened (`flat`), the same on every
update (§12 Q8). The body replaces `body()` (`:557-585`) for branches. It uses the engine's
facts and the PMs' requests, never a bot's result text:

```
Opened by Sonata as a draft. Sonata rewrites this description each time it updates the pull request.

## <delivery title>

Request:

> <request, quoted, at most 2,000 characters>

Checks:
- <step>: <verdict>, round <n>

Verified: <passed>/<total> requirements
<step> passed. Already failing before this change: `<check>`, …
Commits: <start_sha 12>..<end_sha 12>

## <title of a kept delivery>

Kept after it stopped (<outcome>). Its changes were not reviewed as a whole.
Commits: <start>..<end>

Reviewed commit: <pin>
```

- One section per `done` or `kept` turn with commits, in `ended_at` order, up to the pin's
  turn.
- Discarded turns and turns with no commits are left out.
- The checks, Verified and failed-before lines reuse the code of today's `body()`.
- If the body is over 60,000 characters, the oldest sections lose their requests first.
  Then they become one line, `Earlier deliveries: <n>`. GitHub's limit is 65,536.

### 4.5 Closed or merged

Sonata never pushes to a branch whose pull request was merged or closed. The refusal says to
start a new branch: decision 5 keeps that a button. The panel shows the state:

- `publication.merged` suggests Start a new branch;
- `publication.closed` also says it can be reopened on the forge.

A PM who reopens the pull request on the forge and presses Update again gets a normal update,
because the next look finds it open.

### 4.6 Storage: migration 28

`Migration::Sql(publication::BRANCH_SCHEMA)`, additive, in `store/publication.rs`:

```sql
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
```

The `BranchPublication` struct mirrors `DeliveryPublication` (`model.rs:1798`), with:

- `branch_id` in place of `work_item_id`;
- `number`, the forge's pull request number, gh's `number` or glab's `iid`, kept as text;
- `opened`, true when Sonata opened it, which allows body edits;
- `head_turn`, the turn whose reviewed head is on the pull request;
- `unpublished: u32` (not stored, filled for the UI);
- `confirm_create`, as today.

`PublicationState` (`model.rs:1691`) gains `Editing`, `Updated`, `Closed` and `Merged`. The
old table's `CHECK` doesn't list them, and no code writes them there.

### 4.7 Locks, recovery, old rows

- **Lock.** `inner.publishing` (`:369`) holds `branch:<id>` keys beside task ids. A second press
  refuses `publicationBranchUnderway`. Start a new branch checks the same set (§3.10).
- **Recovery.** `recover_publications` (`:210`) also rewrites `branch_publications`:
  - `pushing` becomes `failed`, keeping its url: `publicationUpdateFailed` when the row has a
    number (an update's push), else `publicationFailed`;
  - `creating` becomes `uncertain`;
  - `editing` becomes `failed` with `publicationUpdateFailed`, keeping its url, because the
    push had finished.
- **Old rows.** `delivery_publications` rows stay readable on legacy deliveries' cards and in
  the task view (`get_delivery_publication`, `app/src-tauri/src/main.rs:175`). Nothing moves
  them into `branch_publications`.

### 4.8 The fake forge tools

`tests/fixtures/forge/gh` and `glab` learn:

- **The number.** `list.json` entries carry `number` (gh) or `iid` (glab).
- **`gh pr edit`.** It copies `--body-file=` to `state/edited.md` and logs its arguments.
  `edit_fails` makes it fail with that file's text. `edited.json`, if present, becomes
  `list.json`.
- **`glab mr update`.** It does the same with `--description-file=`, `update_fails` and
  `updated.json`.
- **Merged and closed.** `list.json` entries may say `MERGED` / `CLOSED` (gh) or `merged` /
  `closed` (glab). This is data only: no script change.
- **Opened by someone before the create.** `taken.json`, if present, becomes `list.json` when
  `pr create` / `mr create` runs, which then fails as the real tool does when the branch
  already has an open pull request.

Each fake's header comment lists the new files, as it lists the others now.

## 5. Validation rules and messages

### 5.1 New refusals (`refusal.rs`, `code()` at `:343`, the examples list near `:740-780`)

| Variant | Code | English (`#[error]`) |
|---|---|---|
| `ProjectBranchBusy { task }` | `projectBranchBusy` | Sonata can't start a new branch while “{task}” is working on this one. Try again when it's done. |
| `ProjectBranchHeld { task }` | `projectBranchHeld` | Keep or discard the changes of “{task}” before you start a new branch. |
| `ProjectBranchPublishing` | `projectBranchPublishing` | Sonata is updating this branch's pull request. Try again when it's done. |
| `ProjectBranchNone` | `projectBranchNone` | This project has no branch of Sonata's yet. The next delivery starts one. |
| `DeliveryTurnNotHeld` | `deliveryTurnNotHeld` | These changes no longer wait for you to keep or discard them. |
| `DeliveryDiscardMoved` | `deliveryDiscardMoved` | The project's branch changed after this delivery stopped, so Sonata didn't discard its changes. Ask whoever set up this project to look at it. |
| `DeliveryDiscardFailed { error }` | `deliveryDiscardFailed` | Sonata could not discard this delivery's changes: {error} |
| `DeliveryDiscardUnfinished` | `deliveryDiscardUnfinished` | Sonata already began to discard these changes and didn't finish, so it can't keep them. Discard them again to finish. |
| `PublicationBranchNotAllowed` | `publicationBranchNotAllowed` | Sonata opens a draft pull request for the project's branch only when Delivery setup allows draft pull requests and a delivery on the branch succeeded. |
| `PublicationBranchUnreviewed` | `publicationBranchUnreviewed` | No check passed on a commit of this branch with all its work committed, so Sonata didn't publish it. |
| `PublicationBranchUnderway` | `publicationBranchUnderway` | Sonata is already publishing this branch's pull request. |
| `PublicationBranchMerged { url }` | `publicationBranchMerged` | The pull request for this branch was merged: {url}. Start a new branch for the next deliveries. |
| `PublicationBranchClosed { url }` | `publicationBranchClosed` | The pull request for this branch was closed: {url}. Reopen it, or start a new branch for the next deliveries. |
| `PublicationNotFastForward` | `publicationNotFastForward` | The remote's copy of this branch has commits that Sonata's branch doesn't have, so Sonata pushed nothing. Ask whoever set up this project to look at it. |
| `PublicationUpdateFailed { error }` | `publicationUpdateFailed` | Sonata could not update the draft pull request: {error} |
| `PublicationUpdateProgramFailed { program, said, error }` | `publicationUpdateProgramFailed` | Sonata could not update the draft pull request: {program} said {said} |

`task` is the delivery's title, flattened, and quoted in the sentence as the app quotes a name
(§7). `params()` gives `{task}`, `{error}`, `{url}`, and
`{program, said}`, with `error` kept for the record as `PublicationProgramFailed` does
(`:328-332`). All codes go in `ERROR_CODES` (`app/src/locales.test.ts:52`).

`publicationBranchMoved` (`:313`) is reused when the pin is no longer below the tip.
`deliveryCopyFailed` (`:279`) is reused when a branch can't be made.

### 5.2 Changed refusals

The setting's label changes (§6.4), and these two quote it:

- `DeliveryProofNeedsCopies` (`:284-288`): "{workflow} proves the defect with commits in
  Sonata's copy of the code. Turn on “Work in a separate copy of the code” in Delivery setup to
  run it."
- `DeliveryProofStartedWithoutCopy` (`:289-296`): "{workflow} proves the defect with commits in
  Sonata's copy of the code, and this delivery started without it. Start it as a new task on
  the board, with “Work in a separate copy of the code” on in Delivery setup."

### 5.3 Chat notices (system codes, `model.rs:11-32`; `SYSTEM_CODES`, `locales.test.ts:8`)

| Constant | Code | Params | English |
|---|---|---|---|
| `DELIVERY_HELD` | `delivery_held` | none | This delivery stopped after changing the code. Its changes stay on the project's branch, and later deliveries wait until you keep or discard them on the Overview. |
| `DELIVERY_KEPT` | `delivery_kept` | none | You kept this delivery's changes. Later deliveries build on them. |
| `DELIVERY_DISCARDED` | `delivery_discarded` | none | You discarded this delivery's changes. Sonata took them off the project's branch. |

The notices carry no parameters, so no bot's words reach them. The programs notices are
unchanged.

## 6. UI

### 6.1 Overview: a delivery's card

`DeliveryNow` (`overview.rs:94-125`) gains:

```rust
/// The delivery was started and waits for its turn on the project's branch.
WaitsTurn {
    /// The delivery that holds the turn, or whose changes wait for Keep or Discard. Boxed, as
    /// `PartNeedsYou`'s part is, to keep the enum small.
    holder: Option<Box<WorkItem>>,
    waits_for: TurnWaitsFor,
    /// Waiting deliveries of the project that asked before this one.
    ahead: u32,
},
pub enum TurnWaitsFor { Working, NeedsYou, KeepOrDiscard, Tidying, Branch, Queue }
```

`now_of` (`engine/overview.rs:178-251`) answers it for a pending root whose turn is `waiting`.
`NotStarted` stays for a root that waits for the PM's Start (`manual_start`). The line
quotes the holder's title (§7). Which `TurnWaitsFor` applies:

| Holder | `waits_for` |
|---|---|
| a `holding` or `adopted` turn whose root is busy and `needs_you` (the board's state, which a part that waits lifts to its root) | `NeedsYou` |
| a `holding` or `adopted` turn whose root is busy otherwise | `Working` |
| a `holding` turn whose root is over: the turn end is due, or failed and waits to retry | `Tidying` |
| a `held` turn | `KeepOrDiscard` |
| no holder; the ready branch can't be used now (`retry_at` in the future) | `Branch` (holder None) |
| no holder; older deliveries wait ahead of it | `Queue` (holder None) |

The plan's `{ holder, holder_needs_you }` becomes `waits_for`, because the line also waits on a
held delivery, on a tidy-up and on a broken branch. The UI names the holder by its title and
opens its task, as a part's state does today.

`CopyState` (`overview.rs:154-173`) gains `HandingOn` and `HandOnFailed { error, path }`.
`copy_state` (`engine/overview.rs:514-530`) maps a turn delivery like this:

| Turn | `CopyState` |
|---|---|
| waiting | `NoCopy` |
| holding, no branch (separate copies off) | `NoCopy` |
| holding, branch creating | `Preparing` |
| holding, branch ready, root busy | `Ready` |
| holding, root over, no error | `HandingOn` |
| holding, root over, error | `HandOnFailed { error, path }` |
| failed | `Failed { error }` (the existing `overview.copyFailed`) |
| adopted, done, held, kept, discarded | `Removed` (nothing shown) |

`DeliveryGlance` (`overview.rs:23`) gains
`turn: Option<TurnGlance { state, hold, leftovers, discarding }>`.
`leftovers` is the turn's `refs/sonata/leftovers/<task>`, when its end saved aside work the
delivery left that isn't on the branch (§3.8). `discarding` is true for a `held` turn with
`discarded_ref`: a Discard began and did not finish (§3.9). On the card
(`ProjectOverview.tsx:219-290`):

- `held`:
  - text: `overview.held`, plus `overview.heldRewritten` or `overview.heldMoved`;
  - with `leftovers`, `overview.heldLeftovers`: the delivery also left unfinished work that
    isn't on the branch, Sonata saved it aside, Keep keeps only what the delivery committed,
    and whoever set up the project can get it back. It is information only: Keep and Discard
    do what they did. A `moved` hold skips the line, as `overview.heldMoved` already says
    Sonata saved that work. The ref is shown only under **Details** (`overview.copyKeptDetails`),
    as code in `overview.heldLeftoversRef`, for a `moved` hold too. The sixth live trial kept
    failing tests whose fixes were only in the leftovers ref, with no word of it on the card;
  - buttons: **Keep changes** (`overview.keep`) and **Discard changes** (`overview.discard`);
  - with `discarding`, only `overview.heldDiscarding` and **Discard changes**, and the leftovers
    ref under Details: the other lines speak of Keep or say the changes are still on the
    branch, and Keep is refused `deliveryDiscardUnfinished`. Without it, after a failed Discard
    or a reload, the card told the PM to keep changes that were already off the branch;
  - Discard asks `overview.discardConfirm` first. Keep asks `overview.keepConfirmRewritten`
    only for `rewritten`.
- `kept` or `discarded`: a muted line, `overview.kept` or `overview.discarded`.
- `HandingOn`: a muted line, `overview.copyHandingOn`.
- `HandOnFailed`: `overview.copyHandOnFailed`, with the same Details as `copyKept` (error, then
  `overview.copyKeptFolder`).

`project_overview` (`engine/overview.rs:62-104`) counts a root as a delivery when it has a turn
row, beside its copy row (`:78`). That keeps a copies-off delivery listed after the settings
change.

### 6.2 Overview: the project's branch

`ProjectOverview` (`overview.rs:9`) gains two fields.

`branch: Option<ProjectBranchView>`: the `creating` or `ready` row, else the newest `retiring`
one:

```rust
pub struct ProjectBranchView {
    pub id: String,
    pub branch: String,
    pub base_branch: String,
    pub path: String,
    pub status: BranchStatus,
    /// The last error while the worktree can't be used, or its retirement fails.
    pub problem: Option<String>,
    /// `done` and `kept` turns with commits.
    pub deliveries: u32,
    /// The title of the delivery whose `holding` turn is on this branch, while its task isn't
    /// over (not `finished` or `done`), flattened. None while the holder is held or tidied up
    /// after, and for an adopted turn, which works elsewhere.
    pub working: Option<String>,
    /// A turn holds or is held: Start a new branch is refused (§3.10).
    pub busy: bool,
    pub publishable: bool,
    pub publication: Option<BranchPublication>,
}
```

`earlier_branches: Vec<EarlierBranch { id, branch, retired_at, deliveries, publication }>`: the
`retiring` and `retired` rows other than the one `branch` shows, newest first, that hold finished
deliveries (`deliveries`, counted as the current branch's) or have a publication with a url. A
branch with neither holds nothing to look for and is left out. `publication` is the row's
record, None when Sonata never tried. A branch being put away while a newer one is ready is
earlier too; its `retired_at` is None until the pass removes its worktree. The sixth live trial
listed only branches with a pull request, so a retired branch with finished or kept deliveries
and none dropped out of sight.

The panel goes above the delivery list, in a new `ProjectBranchPanel.tsx`. Its parts:

- title `overview.branch.title` and intro `overview.branch.intro`;
- `overview.branch.deliveries` (or `overview.branch.none`). Both say "finished": a delivery
  that works on the branch has its commits there before its turn ends and it is counted, and
  the sixth live trial read "No delivery has changed the code on it yet." beside two commits;
- `overview.branch.working` with `working`'s title, quoted, while a delivery works on it;
- `overview.branch.problem` when `problem` is set, or `overview.branch.retiring`;
- the publication:
  - **Open a draft pull request** (`publication.open`) when `publishable` and there is no
    publication;
  - **Update pull request (N new deliveries)** (`publication.update`) when `unpublished > 0`
    or `behind`, N being `unpublished`, or 1 when only `behind`;
  - the status line agrees with the button. For an open pull request (`created`, `found`,
    `updated`), what the last attempt did shows first: `publication.opened`,
    `publication.found`, or `publication.updated` only while the pull request lacks nothing,
    as it reads as current; then `publication.behind` when `behind`; then
    `publication.upToDate` when it lacks nothing, or `publication.missing` (N `unpublished`)
    when it lacks some. So Update pull request never stands beside "updated" or "every
    finished delivery", and with nothing new there is no button and a true line. The sixth
    live trial read "Pull request updated" beside "Update pull request (1 new delivery)";
  - an answer with `unchanged` (§4.3 step 7.6) shows `publication.unchanged` alone, for as
    long as the record the panel shows is that answer's (same `updated_at`, which the
    Overview's next read keeps) and the pull request still lacks nothing;
  - the link `publication.view`;
  - `publication.merged`, with no button: Start a new branch is the way on;
  - `publication.closed` with **Try again**, which looks again and finds a pull request the PM
    reopened;
  - `publication.failed` or `publication.uncertain` with **Try again**;
  - `publication.updating` while it runs, and while a record is `editing`, or `pushing` with a
    pull request number; `publication.opening` while it opens one;
- **Start a new branch** (`overview.branch.startNew`), on a `ready` branch only, disabled while
  `busy`:
  - it asks `overview.branch.startNewConfirm`;
  - it adds `overview.branch.startNewUnpublished` when `unpublished > 0`. With no publication
    yet, the count is `deliveries` when `publishable`, else nothing is added;
  - a refusal shows under the button;
- **Details** (`overview.copyKeptDetails`) with `problem`'s own words when set, then
  `overview.branch.name` and `overview.copyKeptFolder`, as `copyKept`'s Details show the error
  first;
- **Earlier branches** (`overview.branch.earlier`), collapsed, each with its count
  (`overview.branch.deliveries`), its `publication.view` link when its publication has a url,
  and its name under **Details** (`overview.branch.name`), never in the line itself.

The panel shows nothing when there is no branch and no earlier one, such as with copies off
from the start. `PublicationPanel.tsx`'s confirm and error handling are reused for the branch
through a `publish` prop. The card's `PublicationPanel` (`ProjectOverview.tsx:280`) stays for
legacy deliveries. For the others it shows nothing, since `publishable` is false and there is
no publication.

### 6.3 Needs you and the board

- `WorkItem` (`work_items.rs:30-42`) gains `turn_held: bool`. Like `waiting_turn`, it is filled
  by `list_work_items`, never stored, and serialized only when true.
- `waiting_turn` (`engine/work_items.rs:238-243`) is also true for a pending root whose turn is
  `waiting`.
- `project_overview` puts held roots in `needs_you` (`w.state == "needs_you" || w.turn_held`),
  so the summary's count and the side column include them. `turn_held` is set on an archived
  root too, since a held turn still blocks the line.
- `taskStatus` (`ProjectOverview.tsx:123-128`) shows:
  - `board.turnHeld` for `turn_held`;
  - `board.waitingLine` for a root (`orchestration_id` empty) with `waiting_turn`;
  - `board.waitingTurn` for a part, as today.
- The board (`WorkBoard.tsx:97`) shows `board.waitingLine` for a pending root with
  `waiting_turn`. A finished root with `turn_held` gets `board.turnHeld` under its state.

### 6.4 Delivery setup

The toggle (`DeliverySetup.tsx:197-198`) keeps its key names, `separateCopies` and
`separateCopiesHint`, with new text (§7). `saveNote` (`:335`) and `publicationLater` get new
text. The check item `item_copy` ("A separate copy of the code") is unchanged: the check still
makes a throwaway worktree.

### 6.5 Tauri commands and `api.ts`

| Command (`app/src-tauri/src/main.rs`) | Engine | `request_project` targets |
|---|---|---|
| `keep_delivery_changes(project_id, task_id)` (async) | `keep_delivery_changes` | `("work_items", task_id)` |
| `discard_delivery_changes(project_id, task_id)` (async) | `discard_delivery_changes` | `("work_items", task_id)` |
| `start_new_project_branch(project_id, branch_id)` (async) | `start_new_branch` | `("project_branches", branch_id)` |
| `publish_project_branch(project_id, branch_id, confirm_create)` (async) | `publish_branch` | `("project_branches", branch_id)` |

All three are async: each may start the next delivery, which spawns on the async workers,
and Tauri runs a command that is not async with none. `archive_work_item` becomes async for
the same reason, as archiving a delivery can end its turn.

`api.ts` adds:

- the functions `keepDeliveryChanges`, `discardDeliveryChanges`, `startNewProjectBranch` and
  `publishProjectBranch`;
- the types `ProjectBranchView`, `EarlierBranch`, `BranchPublication`, `TurnGlance` and
  `TurnWaitsFor`;
- `turn_held?: boolean` beside `waiting_turn` (`:237`);
- the new `DeliveryNow` and `CopyState` variants.

### 6.6 Events

There is no new event type. Each of these already ends in `emit_work_items`, which sends
`work_items_changed`, and `useProjectOverview` refreshes on it (`CHANGES`, `:8`):

- a turn taken, ended, kept or discarded;
- a branch made, found unusable, retired;
- a publication recorded (`record`, `engine/publication.rs:391`).

Keep, Discard and Start a new branch emit after their change and again from the reconcile
they start. A Discard whose files could not follow the branch emits as it refuses, so that the
card reads that a Discard began.

## 7. Locale keys (en, es, de, fr)

Placeholders are identical in every language. The forms of address follow each file's usage:

- Spanish: tú.
- French: vous.
- German: Sie in `overview.*`; du in `board.*`, `deliverySetup.*`, `publication.*`, `errors.*`
  and `system.*`. The German `overview` texts that ask someone else to look ("Bitte die Person …")
  keep `copyKept`'s wording.
- German names a delivery "Lieferung" in `overview.*` and `publication.*`, as the Overview's
  other texts do ("Neue Lieferung", "Lieferungen"), and "Auslieferung" in `board.*`,
  `deliverySetup.*`, `errors.*` and `system.*`, as theirs do.

A delivery's title inside a sentence is quoted as each file quotes a chat's name
(`chat.closeSessionConfirm`): “…” in English, «…» in Spanish, „…“ in German and « … » in
French. That covers the waiting lines, the Keep and Discard confirmations, `overview.branch.working`
and the two Start a new branch refusals, whose English (§5.1) quotes it too. The sixth live
trial read "Waits for its turn: Show how many items the list has is changing the code first".
`locales.test.ts` checks each file against its own `closeSessionConfirm`.

French apostrophes follow the neighbouring keys: typographic (’) in `overview.*`, as its
`copy*` texts have, and straight (') in `board.*`, `publication.*`, `deliverySetup.*` and
`errors.*`. `board.turnHeld` keeps "vue d’ensemble", the page's own name.

**Board**

- `board.waitingLine`
  - en: "Waits for its turn: deliveries of this project add to one branch, one at a time."
  - es: "Espera su turno: las entregas de este proyecto se suman a una sola rama, de una en una."
  - de: "Wartet, bis sie an der Reihe ist: Die Auslieferungen dieses Projekts kommen nacheinander auf einen gemeinsamen Branch."
  - fr: "Attend son tour : les livraisons de ce projet s'ajoutent à une seule branche, une à la fois."
- `board.turnHeld`
  - en: "Stopped after changing the code. Keep or discard its changes on the Overview; later deliveries wait until you do."
  - es: "Se detuvo después de cambiar el código. Conserva o descarta sus cambios en el Resumen; las entregas siguientes esperan hasta que lo hagas."
  - de: "Angehalten, nachdem sie den Code geändert hatte. Behalte oder verwirf ihre Änderungen in der Übersicht; spätere Auslieferungen warten so lange."
  - fr: "Arrêtée après avoir modifié le code. Gardez ou écartez ses modifications dans la vue d’ensemble ; les livraisons suivantes attendent jusque-là."
- `board.waitingTurn` (parts) is unchanged: parts of one delivery still share one copy of the code.

**Overview: waiting**

- `overview.now.waitsTurn` (`{{title}}`)
  - en: "Waits for its turn: “{{title}}” is changing the code first"
  - es: "Espera su turno: antes, «{{title}}» está cambiando el código"
  - de: "Wartet, bis sie an der Reihe ist: Zuerst ändert „{{title}}“ den Code"
  - fr: "Attend son tour : « {{title}} » modifie le code avant elle"
- `overview.now.waitsTurnNeedsYou` (`{{title}}`)
  - en: "Waits for its turn: “{{title}}” needs you first"
  - es: "Espera su turno: antes, «{{title}}» te necesita"
  - de: "Wartet, bis sie an der Reihe ist: Zuerst braucht „{{title}}“ Sie"
  - fr: "Attend son tour : « {{title}} » a d’abord besoin de vous"
- `overview.now.waitsHeld` (`{{title}}`)
  - en: "Waits for its turn: keep or discard the changes of “{{title}}” first"
  - es: "Espera su turno: antes, conserva o descarta los cambios de «{{title}}»"
  - de: "Wartet, bis sie an der Reihe ist: Behalten oder verwerfen Sie zuerst die Änderungen von „{{title}}“"
  - fr: "Attend son tour : gardez ou écartez d’abord les modifications de « {{title}} »"
- `overview.now.waitsTidying` (`{{title}}`)
  - en: "Waits for its turn: Sonata is tidying up after “{{title}}”"
  - es: "Espera su turno: Sonata está ordenando lo que dejó «{{title}}»"
  - de: "Wartet, bis sie an der Reihe ist: Sonata räumt nach „{{title}}“ auf"
  - fr: "Attend son tour : Sonata range après « {{title}} »"
- `overview.now.waitsBranch`
  - en: "Waits: Sonata can't use the project's branch right now. Ask whoever set up this project to look at it."
  - es: "Espera: Sonata no puede usar la rama del proyecto ahora mismo. Pide a quien configuró este proyecto que la revise."
  - de: "Wartet: Sonata kann den Branch des Projekts gerade nicht verwenden. Bitte die Person, die dieses Projekt eingerichtet hat, ihn sich anzusehen."
  - fr: "En attente : Sonata ne peut pas utiliser la branche du projet pour l’instant. Demandez à la personne qui a configuré ce projet de l’examiner."
- `overview.now.waitsQueue`
  - en: "Waits for its turn"
  - es: "Espera su turno"
  - de: "Wartet, bis sie an der Reihe ist"
  - fr: "Attend son tour"
- `overview.now.ahead_one` / `overview.now.ahead_other` (`{{count}}`, shown after the line as ` · …`)
  - en: "{{count}} delivery waits before it" / "{{count}} deliveries wait before it"
  - es: "{{count}} entrega espera antes" / "{{count}} entregas esperan antes"
  - de: "{{count}} Lieferung wartet davor" / "{{count}} Lieferungen warten davor"
  - fr: "{{count}} livraison attend avant elle" / "{{count}} livraisons attendent avant elle"

**Overview: held, kept, discarded, handing on**

- `overview.held`
  - en: "This delivery stopped after changing the code. Its changes are still on the project's branch, and later deliveries wait until you choose: keep them to build on them, or discard them to take them off."
  - es: "Esta entrega se detuvo después de cambiar el código. Sus cambios siguen en la rama del proyecto, y las entregas siguientes esperan a que elijas: consérvalos para construir sobre ellos o descártalos para quitarlos."
  - de: "Diese Lieferung wurde angehalten, nachdem sie den Code geändert hatte. Ihre Änderungen sind noch auf dem Branch des Projekts, und spätere Lieferungen warten, bis Sie entscheiden: Behalten Sie sie, um darauf aufzubauen, oder verwerfen Sie sie, um sie zu entfernen."
  - fr: "Cette livraison s’est arrêtée après avoir modifié le code. Ses modifications sont toujours sur la branche du projet, et les livraisons suivantes attendent votre choix : gardez-les pour construire dessus, ou écartez-les pour les retirer."
- `overview.heldRewritten`
  - en: "A bot also rewrote changes that earlier deliveries made. Discard puts the branch back as it was before this delivery. If you keep them, Sonata may not be able to update the pull request."
  - es: "Un bot también reescribió cambios que hicieron entregas anteriores. Descartar deja la rama como estaba antes de esta entrega. Si los conservas, puede que Sonata no pueda actualizar la pull request."
  - de: "Ein Bot hat außerdem Änderungen früherer Lieferungen umgeschrieben. Verwerfen setzt den Branch auf den Stand vor dieser Lieferung zurück. Wenn Sie sie behalten, kann Sonata den Pull Request womöglich nicht aktualisieren."
  - fr: "Un bot a aussi réécrit des modifications faites par des livraisons précédentes. Écarter remet la branche comme elle était avant cette livraison. Si vous les gardez, Sonata ne pourra peut-être pas mettre à jour la pull request."
- `overview.heldMoved`
  - en: "A bot also left the code on another branch. Sonata saved that work and put the code back on the project's branch. Ask whoever set up this project before you choose."
  - es: "Un bot también dejó el código en otra rama. Sonata guardó ese trabajo y devolvió el código a la rama del proyecto. Pregunta a quien configuró este proyecto antes de elegir."
  - de: "Ein Bot hat den Code außerdem auf einem anderen Branch hinterlassen. Sonata hat diese Arbeit gesichert und den Code wieder auf den Branch des Projekts gesetzt. Fragen Sie die Person, die dieses Projekt eingerichtet hat, bevor Sie entscheiden."
  - fr: "Un bot a aussi laissé le code sur une autre branche. Sonata a sauvegardé ce travail et remis le code sur la branche du projet. Demandez à la personne qui a configuré ce projet avant de choisir."
- `overview.heldLeftovers`
  - en: "This delivery also left unfinished work that isn't on the project's branch. Sonata saved it aside: if you keep the changes, only what the delivery committed stays on the branch. Whoever set up this project can get the saved work back."
  - es: "Esta entrega también dejó trabajo sin terminar que no está en la rama del proyecto. Sonata lo guardó aparte: si conservas los cambios, en la rama solo queda lo que la entrega confirmó. Quien configuró este proyecto puede recuperar el trabajo guardado."
  - de: "Diese Lieferung hat außerdem unfertige Arbeit hinterlassen, die nicht auf dem Branch des Projekts ist. Sonata hat sie beiseitegelegt: Wenn Sie die Änderungen behalten, bleibt auf dem Branch nur, was die Lieferung committet hat. Die Person, die dieses Projekt eingerichtet hat, kann die beiseitegelegte Arbeit zurückholen."
  - fr: "Cette livraison a aussi laissé du travail inachevé qui n’est pas sur la branche du projet. Sonata l’a mis de côté : si vous gardez les modifications, seul ce que la livraison a commité reste sur la branche. La personne qui a configuré ce projet peut récupérer le travail mis de côté."
- `overview.heldLeftoversRef` (`{{ref}}`, shown as code with `withCode`, under Details)
  - en: "Saved work: {{ref}}"
  - es: "Trabajo guardado: {{ref}}"
  - de: "Beiseitegelegte Arbeit: {{ref}}"
  - fr: "Travail mis de côté : {{ref}}"
- `overview.heldDiscarding`
  - en: "Sonata began to discard this delivery's changes and didn't finish, so later deliveries wait. Discard them again to finish. If that fails too, ask whoever set up this project to look at it."
  - es: "Sonata empezó a descartar los cambios de esta entrega y no terminó, así que las entregas siguientes esperan. Descártalos de nuevo para terminar. Si vuelve a fallar, pide a quien configuró este proyecto que lo revise."
  - de: "Sonata hat begonnen, die Änderungen dieser Lieferung zu verwerfen, und ist nicht fertig geworden, daher warten spätere Lieferungen. Verwerfen Sie sie erneut, um das abzuschließen. Falls das wieder fehlschlägt, fragen Sie die Person, die dieses Projekt eingerichtet hat."
  - fr: "Sonata a commencé à écarter les modifications de cette livraison sans terminer : les livraisons suivantes attendent. Écartez-les à nouveau pour terminer. Si cela échoue encore, demandez à la personne qui a configuré ce projet de l’examiner."
- `overview.keep`
  - en: "Keep changes"
  - es: "Conservar los cambios"
  - de: "Änderungen behalten"
  - fr: "Garder les modifications"
- `overview.discard`
  - en: "Discard changes"
  - es: "Descartar los cambios"
  - de: "Änderungen verwerfen"
  - fr: "Écarter les modifications"
- `overview.discardConfirm` (`{{title}}`)
  - en: "Discard the changes of “{{title}}”? Sonata takes them off the project's branch, and the next delivery starts without them. Whoever set up the project can still get them back."
  - es: "¿Descartar los cambios de «{{title}}»? Sonata los quita de la rama del proyecto y la siguiente entrega empieza sin ellos. Quien configuró el proyecto todavía puede recuperarlos."
  - de: "Die Änderungen von „{{title}}“ verwerfen? Sonata entfernt sie vom Branch des Projekts, und die nächste Lieferung beginnt ohne sie. Die Person, die das Projekt eingerichtet hat, kann sie noch zurückholen."
  - fr: "Écarter les modifications de « {{title}} » ? Sonata les retire de la branche du projet, et la livraison suivante commence sans elles. La personne qui a configuré le projet peut encore les récupérer."
- `overview.keepConfirmRewritten` (`{{title}}`)
  - en: "Keep the changes of “{{title}}”? They rewrote changes of earlier deliveries, so Sonata may not be able to update the pull request."
  - es: "¿Conservar los cambios de «{{title}}»? Reescribieron cambios de entregas anteriores, así que puede que Sonata no pueda actualizar la pull request."
  - de: "Die Änderungen von „{{title}}“ behalten? Sie haben Änderungen früherer Lieferungen umgeschrieben, daher kann Sonata den Pull Request womöglich nicht aktualisieren."
  - fr: "Garder les modifications de « {{title}} » ? Elles ont réécrit des modifications de livraisons précédentes, donc Sonata ne pourra peut-être pas mettre à jour la pull request."
- `overview.kept`
  - en: "You kept its changes."
  - es: "Conservaste sus cambios."
  - de: "Sie haben ihre Änderungen behalten."
  - fr: "Vous avez gardé ses modifications."
- `overview.discarded`
  - en: "You discarded its changes."
  - es: "Descartaste sus cambios."
  - de: "Sie haben ihre Änderungen verworfen."
  - fr: "Vous avez écarté ses modifications."
- `overview.copyHandingOn`
  - en: "Tidying up the code for the next delivery"
  - es: "Ordenando el código para la siguiente entrega"
  - de: "Der Code wird für die nächste Lieferung aufgeräumt"
  - fr: "Rangement du code pour la livraison suivante"
- `overview.copyHandOnFailed`
  - en: "Sonata couldn't tidy up the code after this delivery, so later deliveries wait. It will try again later. Ask whoever set up this project to look at it."
  - es: "Sonata no pudo ordenar el código después de esta entrega, así que las entregas siguientes esperan. Lo volverá a intentar más tarde. Pide a quien configuró este proyecto que lo revise."
  - de: "Sonata konnte den Code nach dieser Lieferung nicht aufräumen, daher warten spätere Lieferungen. Sonata versucht es später erneut. Bitte die Person, die dieses Projekt eingerichtet hat, ihn sich anzusehen."
  - fr: "Sonata n’a pas pu ranger le code après cette livraison : les livraisons suivantes attendent. Sonata réessaiera plus tard. Demandez à la personne qui a configuré ce projet de l’examiner."

**Overview: the project's branch**

- `overview.branch.title`
  - en: "The project's branch"
  - es: "La rama del proyecto"
  - de: "Der Branch des Projekts"
  - fr: "La branche du projet"
- `overview.branch.intro`
  - en: "Each finished delivery adds its changes here, one after another. Your own folder stays as you left it."
  - es: "Cada entrega terminada añade aquí sus cambios, una tras otra. Tu carpeta se queda como la dejaste."
  - de: "Jede fertige Lieferung fügt hier ihre Änderungen hinzu, eine nach der anderen. Ihr eigener Ordner bleibt, wie Sie ihn verlassen haben."
  - fr: "Chaque livraison terminée ajoute ici ses modifications, l’une après l’autre. Votre propre dossier reste tel que vous l’avez laissé."
- `overview.branch.deliveries_one` / `_other` (`{{count}}`; also each earlier branch's count)
  - en: "{{count}} finished delivery on it" / "{{count}} finished deliveries on it"
  - es: "{{count}} entrega terminada en ella" / "{{count}} entregas terminadas en ella"
  - de: "{{count}} fertige Lieferung darauf" / "{{count}} fertige Lieferungen darauf"
  - fr: "{{count}} livraison terminée dessus" / "{{count}} livraisons terminées dessus"
- `overview.branch.none`
  - en: "No finished delivery on it yet."
  - es: "Todavía no hay ninguna entrega terminada en ella."
  - de: "Noch keine fertige Lieferung darauf."
  - fr: "Aucune livraison terminée dessus pour l’instant."
- `overview.branch.working` (`{{title}}`)
  - en: "“{{title}}” is working on it now."
  - es: "«{{title}}» está trabajando en ella ahora."
  - de: "„{{title}}“ arbeitet gerade daran."
  - fr: "« {{title}} » y travaille en ce moment."
- `overview.branch.name` (`{{branch}}`, shown as code with `withCode`)
  - en: "Branch: {{branch}}"
  - es: "Rama: {{branch}}"
  - de: "Branch: {{branch}}"
  - fr: "Branche : {{branch}}"
- `overview.branch.startNew`
  - en: "Start a new branch"
  - es: "Empezar una rama nueva"
  - de: "Neuen Branch beginnen"
  - fr: "Commencer une nouvelle branche"
- `overview.branch.startNewConfirm` (`{{base}}`)
  - en: "Start a new branch from {{base}}? The next delivery starts from {{base}} as it is then. This branch and its pull request stay as they are."
  - es: "¿Empezar una rama nueva desde {{base}}? La siguiente entrega empieza desde {{base}} tal como esté entonces. Esta rama y su pull request se quedan como están."
  - de: "Einen neuen Branch von {{base}} beginnen? Die nächste Lieferung beginnt bei {{base}}, so wie er dann ist. Dieser Branch und sein Pull Request bleiben, wie sie sind."
  - fr: "Commencer une nouvelle branche à partir de {{base}} ? La livraison suivante part de {{base}} tel qu’il sera alors. Cette branche et sa pull request restent telles quelles."
- `overview.branch.startNewUnpublished_one` / `_other` (`{{count}}`)
  - en: "{{count}} finished delivery on this branch isn't in its pull request yet." / "{{count}} finished deliveries on this branch aren't in its pull request yet."
  - es: "{{count}} entrega terminada de esta rama aún no está en su pull request." / "{{count}} entregas terminadas de esta rama aún no están en su pull request."
  - de: "{{count}} fertige Lieferung auf diesem Branch ist noch nicht in seinem Pull Request." / "{{count}} fertige Lieferungen auf diesem Branch sind noch nicht in seinem Pull Request."
  - fr: "{{count}} livraison terminée sur cette branche n’est pas encore dans sa pull request." / "{{count}} livraisons terminées sur cette branche ne sont pas encore dans sa pull request."
- `overview.branch.retiring`
  - en: "Sonata is putting the old branch away. The next delivery starts a new one."
  - es: "Sonata está guardando la rama anterior. La siguiente entrega empieza una nueva."
  - de: "Sonata legt den alten Branch beiseite. Die nächste Lieferung beginnt einen neuen."
  - fr: "Sonata range l’ancienne branche. La livraison suivante en commence une nouvelle."
- `overview.branch.problem`
  - en: "Sonata can't use this branch right now and will try again later. Ask whoever set up this project to look at it."
  - es: "Sonata no puede usar esta rama ahora mismo y lo volverá a intentar más tarde. Pide a quien configuró este proyecto que la revise."
  - de: "Sonata kann diesen Branch gerade nicht verwenden und versucht es später erneut. Bitte die Person, die dieses Projekt eingerichtet hat, ihn sich anzusehen."
  - fr: "Sonata ne peut pas utiliser cette branche pour l’instant et réessaiera plus tard. Demandez à la personne qui a configuré ce projet de l’examiner."
- `overview.branch.earlier`
  - en: "Earlier branches"
  - es: "Ramas anteriores"
  - de: "Frühere Branches"
  - fr: "Branches précédentes"

**Publication** (`locales.test.ts:273` compares `en.publication` whole, so it gains these)

- `publication.update_one` / `_other` (`{{count}}`)
  - en: "Update pull request ({{count}} new delivery)" / "Update pull request ({{count}} new deliveries)"
  - es: "Actualizar la pull request ({{count}} entrega nueva)" / "Actualizar la pull request ({{count}} entregas nuevas)"
  - de: "Pull Request aktualisieren ({{count}} neue Lieferung)" / "Pull Request aktualisieren ({{count}} neue Lieferungen)"
  - fr: "Mettre à jour la pull request ({{count}} nouvelle livraison)" / "Mettre à jour la pull request ({{count}} nouvelles livraisons)"
- `publication.updating`
  - en: "Updating the pull request…"
  - es: "Actualizando la pull request…"
  - de: "Pull Request wird aktualisiert…"
  - fr: "Mise à jour de la pull request…"
- `publication.updated`
  - en: "Pull request updated"
  - es: "Pull request actualizada"
  - de: "Pull Request aktualisiert"
  - fr: "Pull request mise à jour"
- `publication.upToDate`
  - en: "Every finished delivery is in the pull request."
  - es: "Todas las entregas terminadas están en la pull request."
  - de: "Alle fertigen Lieferungen sind im Pull Request."
  - fr: "Toutes les livraisons terminées sont dans la pull request."
- `publication.missing_one` / `_other` (`{{count}}`)
  - en: "{{count}} finished delivery isn't in the pull request yet." / "{{count}} finished deliveries aren't in the pull request yet."
  - es: "{{count}} entrega terminada aún no está en la pull request." / "{{count}} entregas terminadas aún no están en la pull request."
  - de: "{{count}} fertige Lieferung ist noch nicht im Pull Request." / "{{count}} fertige Lieferungen sind noch nicht im Pull Request."
  - fr: "{{count}} livraison terminée n'est pas encore dans la pull request." / "{{count}} livraisons terminées ne sont pas encore dans la pull request."
- `publication.unchanged`
  - en: "Nothing to update: every finished delivery is already in the pull request."
  - es: "Nada que actualizar: todas las entregas terminadas ya están en la pull request."
  - de: "Nichts zu aktualisieren: Alle fertigen Lieferungen sind schon im Pull Request."
  - fr: "Rien à mettre à jour : toutes les livraisons terminées sont déjà dans la pull request."
- `publication.merged`
  - en: "The pull request was merged. Start a new branch for the next deliveries."
  - es: "La pull request se fusionó. Empieza una rama nueva para las siguientes entregas."
  - de: "Der Pull Request wurde zusammengeführt. Beginne einen neuen Branch für die nächsten Lieferungen."
  - fr: "La pull request a été fusionnée. Commencez une nouvelle branche pour les livraisons suivantes."
- `publication.closed` (`{{forge}}`)
  - en: "The pull request was closed. Reopen it on {{forge}}, or start a new branch."
  - es: "La pull request se cerró. Vuelve a abrirla en {{forge}} o empieza una rama nueva."
  - de: "Der Pull Request wurde geschlossen. Öffne ihn auf {{forge}} wieder oder beginne einen neuen Branch."
  - fr: "La pull request a été fermée. Rouvrez-la sur {{forge}}, ou commencez une nouvelle branche."

**Delivery setup** (changed text; `locales.test.ts:263` asserts `publicationLater` in English)

- `deliverySetup.separateCopies`
  - en: "Work in a separate copy of the code"
  - es: "Trabajar en una copia aparte del código"
  - de: "In einer eigenen Kopie des Codes arbeiten"
  - fr: "Travailler dans une copie à part du code"
- `deliverySetup.separateCopiesHint`
  - en: "Sonata keeps one copy of the code for this project on its own branch; deliveries take turns and add their commits to it. Your own folder stays as you left it. When this is off, bots work in your folder, still one delivery at a time."
  - es: "Sonata mantiene una copia del código de este proyecto en su propia rama; las entregas se turnan y le añaden sus commits. Tu carpeta se queda como la dejaste. Si lo desactivas, los bots trabajan en tu carpeta, también de una entrega en una."
  - de: "Sonata hält für dieses Projekt eine Kopie des Codes auf einem eigenen Branch; die Auslieferungen kommen nacheinander dran und fügen ihre Commits hinzu. Dein eigener Ordner bleibt, wie du ihn verlassen hast. Ist das aus, arbeiten Bots in deinem Ordner, ebenfalls eine Auslieferung nach der anderen."
  - fr: "Sonata garde une copie du code de ce projet sur sa propre branche ; les livraisons passent chacune à leur tour et y ajoutent leurs commits. Votre propre dossier reste tel que vous l'avez laissé. Si c'est désactivé, les bots travaillent dans votre dossier, toujours une livraison à la fois."
- `deliverySetup.saveNote`
  - en: "A delivery already running keeps working where it started. If you change the folder or the branch new work starts from, the next delivery starts a new branch."
  - es: "Una entrega que ya está en marcha sigue trabajando donde empezó. Si cambias la carpeta o la rama de la que parte el trabajo nuevo, la siguiente entrega empieza una rama nueva."
  - de: "Eine Auslieferung, die schon läuft, arbeitet dort weiter, wo sie begonnen hat. Wenn du den Ordner oder den Branch änderst, von dem neue Arbeit ausgeht, beginnt die nächste Auslieferung einen neuen Branch."
  - fr: "Une livraison déjà en cours continue là où elle a commencé. Si vous changez le dossier ou la branche dont part le nouveau travail, la livraison suivante commence une nouvelle branche."
- `deliverySetup.publicationLater`
  - en: "The person running deliveries opens one draft pull request for the project's branch, and updates it when new deliveries are done."
  - es: "Quien lleva las entregas abre una pull request en borrador para la rama del proyecto y la actualiza cuando terminan entregas nuevas."
  - de: "Wer die Auslieferungen betreut, öffnet einen Pull Request als Entwurf für den Branch des Projekts und aktualisiert ihn, wenn neue Auslieferungen fertig sind."
  - fr: "La personne qui suit les livraisons ouvre une pull request en brouillon pour la branche du projet, et la met à jour quand de nouvelles livraisons sont terminées."

**System notices**

- `system.delivery_held`
  - en: "This delivery stopped after changing the code. Its changes stay on the project's branch, and later deliveries wait until you keep or discard them on the Overview."
  - es: "Esta entrega se detuvo después de cambiar el código. Sus cambios se quedan en la rama del proyecto, y las entregas siguientes esperan hasta que los conserves o los descartes en el Resumen."
  - de: "Diese Auslieferung wurde angehalten, nachdem sie den Code geändert hatte. Ihre Änderungen bleiben auf dem Branch des Projekts, und spätere Auslieferungen warten, bis du sie in der Übersicht behältst oder verwirfst."
  - fr: "Cette livraison s'est arrêtée après avoir modifié le code. Ses modifications restent sur la branche du projet, et les livraisons suivantes attendent que vous les gardiez ou les écartiez dans la vue d’ensemble."
- `system.delivery_kept`
  - en: "You kept this delivery's changes. Later deliveries build on them."
  - es: "Conservaste los cambios de esta entrega. Las entregas siguientes construyen sobre ellos."
  - de: "Du hast die Änderungen dieser Auslieferung behalten. Spätere Auslieferungen bauen darauf auf."
  - fr: "Vous avez gardé les modifications de cette livraison. Les livraisons suivantes s'appuient dessus."
- `system.delivery_discarded`
  - en: "You discarded this delivery's changes. Sonata took them off the project's branch."
  - es: "Descartaste los cambios de esta entrega. Sonata los quitó de la rama del proyecto."
  - de: "Du hast die Änderungen dieser Auslieferung verworfen. Sonata hat sie vom Branch des Projekts entfernt."
  - fr: "Vous avez écarté les modifications de cette livraison. Sonata les a retirées de la branche du projet."

**Errors: new** (the English is §5.1's)

- `errors.projectBranchBusy` (`{{task}}`)
  - es: "Sonata no puede empezar una rama nueva mientras «{{task}}» trabaja en esta. Vuelve a intentarlo cuando termine."
  - de: "Sonata kann keinen neuen Branch beginnen, solange „{{task}}“ an diesem arbeitet. Versuche es erneut, wenn sie fertig ist."
  - fr: "Sonata ne peut pas commencer une nouvelle branche tant que « {{task}} » travaille sur celle-ci. Réessayez quand elle sera terminée."
- `errors.projectBranchHeld` (`{{task}}`)
  - es: "Conserva o descarta los cambios de «{{task}}» antes de empezar una rama nueva."
  - de: "Behalte oder verwirf die Änderungen von „{{task}}“, bevor du einen neuen Branch beginnst."
  - fr: "Gardez ou écartez les modifications de « {{task}} » avant de commencer une nouvelle branche."
- `errors.projectBranchPublishing`
  - es: "Sonata está actualizando la pull request de esta rama. Vuelve a intentarlo cuando termine."
  - de: "Sonata aktualisiert gerade den Pull Request dieses Branches. Versuche es erneut, wenn das erledigt ist."
  - fr: "Sonata met à jour la pull request de cette branche. Réessayez quand ce sera terminé."
- `errors.projectBranchNone`
  - es: "Este proyecto aún no tiene una rama de Sonata. La siguiente entrega empieza una."
  - de: "Dieses Projekt hat noch keinen Branch von Sonata. Die nächste Auslieferung beginnt einen."
  - fr: "Ce projet n'a pas encore de branche de Sonata. La livraison suivante en commencera une."
- `errors.deliveryTurnNotHeld`
  - es: "Estos cambios ya no esperan a que los conserves o los descartes."
  - de: "Diese Änderungen warten nicht mehr darauf, dass du sie behältst oder verwirfst."
  - fr: "Ces modifications n'attendent plus que vous les gardiez ou les écartiez."
- `errors.deliveryDiscardMoved`
  - es: "La rama del proyecto cambió después de que esta entrega se detuviera, así que Sonata no descartó sus cambios. Pide a quien configuró este proyecto que la revise."
  - de: "Der Branch des Projekts hat sich geändert, nachdem diese Auslieferung angehalten wurde, daher hat Sonata ihre Änderungen nicht verworfen. Bitte die Person, die dieses Projekt eingerichtet hat, ihn sich anzusehen."
  - fr: "La branche du projet a changé après l'arrêt de cette livraison, donc Sonata n'a pas écarté ses modifications. Demandez à la personne qui a configuré ce projet de l'examiner."
- `errors.deliveryDiscardFailed` (`{{error}}`)
  - es: "Sonata no pudo descartar los cambios de esta entrega: {{error}}"
  - de: "Sonata konnte die Änderungen dieser Auslieferung nicht verwerfen: {{error}}"
  - fr: "Sonata n'a pas pu écarter les modifications de cette livraison : {{error}}"
- `errors.deliveryDiscardUnfinished`
  - es: "Sonata ya empezó a descartar estos cambios y no terminó, así que no puede conservarlos. Descártalos de nuevo para terminar."
  - de: "Sonata hat bereits begonnen, diese Änderungen zu verwerfen, und ist nicht fertig geworden, daher kann Sonata sie nicht behalten. Verwirf sie erneut, um das abzuschließen."
  - fr: "Sonata a déjà commencé à écarter ces modifications sans terminer, donc Sonata ne peut pas les garder. Écartez-les à nouveau pour terminer."
- `errors.publicationBranchNotAllowed`
  - es: "Sonata solo abre una pull request en borrador para la rama del proyecto cuando la configuración de entrega permite pull requests en borrador y una entrega de la rama terminó bien."
  - de: "Sonata öffnet einen Pull Request als Entwurf für den Branch des Projekts nur, wenn die Auslieferungs-Einrichtung Pull Requests als Entwurf erlaubt und eine Auslieferung auf dem Branch erfolgreich war."
  - fr: "Sonata n'ouvre une pull request en brouillon pour la branche du projet que si la configuration de la livraison autorise les pull requests en brouillon et qu'une livraison de la branche a réussi."
- `errors.publicationBranchUnreviewed`
  - es: "Ninguna comprobación aprobó un commit de esta rama con todo su trabajo confirmado, así que Sonata no la publicó."
  - de: "Keine Prüfung hat einen Commit dieses Branches bestanden, in dem alle Arbeit committet war, daher hat Sonata ihn nicht veröffentlicht."
  - fr: "Aucune vérification n'a validé un commit de cette branche avec tout son travail commité, donc Sonata ne l'a pas publiée."
- `errors.publicationBranchUnderway`
  - es: "Sonata ya está publicando la pull request de esta rama."
  - de: "Sonata veröffentlicht den Pull Request dieses Branches bereits."
  - fr: "Sonata publie déjà la pull request de cette branche."
- `errors.publicationBranchMerged` (`{{url}}`)
  - es: "La pull request de esta rama se fusionó: {{url}}. Empieza una rama nueva para las siguientes entregas."
  - de: "Der Pull Request für diesen Branch wurde zusammengeführt: {{url}}. Beginne einen neuen Branch für die nächsten Auslieferungen."
  - fr: "La pull request de cette branche a été fusionnée : {{url}}. Commencez une nouvelle branche pour les livraisons suivantes."
- `errors.publicationBranchClosed` (`{{url}}`)
  - es: "La pull request de esta rama se cerró: {{url}}. Vuelve a abrirla o empieza una rama nueva para las siguientes entregas."
  - de: "Der Pull Request für diesen Branch wurde geschlossen: {{url}}. Öffne ihn wieder oder beginne einen neuen Branch für die nächsten Auslieferungen."
  - fr: "La pull request de cette branche a été fermée : {{url}}. Rouvrez-la, ou commencez une nouvelle branche pour les livraisons suivantes."
- `errors.publicationNotFastForward`
  - es: "La copia remota de esta rama tiene commits que la rama de Sonata no tiene, así que Sonata no subió nada. Pide a quien configuró este proyecto que lo revise."
  - de: "Die entfernte Kopie dieses Branches hat Commits, die Sonatas Branch nicht hat, daher hat Sonata nichts gepusht. Bitte die Person, die dieses Projekt eingerichtet hat, sich das anzusehen."
  - fr: "La copie distante de cette branche a des commits que la branche de Sonata n'a pas, donc Sonata n'a rien poussé. Demandez à la personne qui a configuré ce projet de l'examiner."
- `errors.publicationUpdateFailed` (`{{error}}`)
  - es: "Sonata no pudo actualizar la pull request en borrador: {{error}}"
  - de: "Sonata konnte den Pull Request als Entwurf nicht aktualisieren: {{error}}"
  - fr: "Sonata n'a pas pu mettre à jour la pull request en brouillon : {{error}}"
- `errors.publicationUpdateProgramFailed` (`{{program}}`, `{{said}}`)
  - es: "Sonata no pudo actualizar la pull request en borrador: {{program}} dijo {{said}}"
  - de: "Sonata konnte den Pull Request als Entwurf nicht aktualisieren: {{program}} meldete {{said}}"
  - fr: "Sonata n'a pas pu mettre à jour la pull request en brouillon : {{program}} a répondu {{said}}"

**Errors: changed**

- `errors.deliveryProofNeedsCopies` (`{{workflow}}`)
  - en: "{{workflow}} proves the defect with commits in Sonata's copy of the code. Turn on “Work in a separate copy of the code” in Delivery setup to run it."
  - es: "{{workflow}} demuestra el defecto con commits en la copia del código de Sonata. Activa «Trabajar en una copia aparte del código» en la configuración de entrega para ejecutarlo."
  - de: "{{workflow}} weist den Fehler mit Commits in Sonatas Kopie des Codes nach. Schalte in der Auslieferungs-Einrichtung „In einer eigenen Kopie des Codes arbeiten“ ein, um ihn auszuführen."
  - fr: "{{workflow}} prouve le défaut avec des commits dans la copie du code de Sonata. Activez « Travailler dans une copie à part du code » dans la configuration de la livraison pour l'exécuter."
- `errors.deliveryProofStartedWithoutCopy` (`{{workflow}}`)
  - en: "{{workflow}} proves the defect with commits in Sonata's copy of the code, and this delivery started without it. Start it as a new task on the board, with “Work in a separate copy of the code” on in Delivery setup."
  - es: "{{workflow}} demuestra el defecto con commits en la copia del código de Sonata, y esta entrega empezó sin ella. Inícialo como una tarea nueva en el tablero, con «Trabajar en una copia aparte del código» activado en la configuración de entrega."
  - de: "{{workflow}} weist den Fehler mit Commits in Sonatas Kopie des Codes nach, und diese Auslieferung wurde ohne sie gestartet. Starte ihn als neue Aufgabe auf dem Board, mit „In einer eigenen Kopie des Codes arbeiten“ eingeschaltet in der Auslieferungs-Einrichtung."
  - fr: "{{workflow}} prouve le défaut avec des commits dans la copie du code de Sonata, et cette livraison a commencé sans elle. Lancez-le comme nouvelle tâche sur le tableau, avec « Travailler dans une copie à part du code » activé dans la configuration de la livraison."

`locales.test.ts` gains:

- the 15 new error codes in `ERROR_CODES` and the 3 notices in `SYSTEM_CODES`;
- a check that every `deliveryProof*` text quotes `deliverySetup.separateCopies` in its own
  language, as the `botForm` texts are checked against `deliverySetup.title` (delivery-settings.md §5.4);
- `heldLeftovers`, `heldLeftoversRef`, `heldDiscarding` and `branch.working` in the
  Overview's key lists, the `publication.missing` and `publication.unchanged` texts in its
  `publication` comparison, and a check that each file quotes a delivery's title as it quotes a
  chat's name.

## 8. Bot-facing text

### 8.1 Code section (`workflow/prompts.rs:336-408`)

A brief with `delivery_start` (the project branch) gets these lines. A brief without it (an own
copy, or copies off) keeps today's text word for word, so the tests of legacy deliveries hold.

- Copy line (`:342`), unchanged in form. "from" names the part's start, else the delivery's
  start: "Work in the copy of the code at `<path>`, on branch `<branch>` (from `<start>`)."
- A new delivery line, when there is no `part_start`: "Earlier deliveries of this project are
  already on this branch. This delivery started from commit `<sha>` and is reviewed for what it
  changes since then."
- The part sentence (`:349-353`), when there is a `part_start`: "This is one part of a larger
  change: earlier deliveries of this project and any earlier parts of the same delivery are
  already on this branch, and this part started from commit `<start>`. It is reviewed for what
  it builds, not for whether it could ship without the earlier parts."
- The commit line for bots that commit (`:338`): "Commit your changes there and do not push.
  Stay on this branch and add commits on top of it: never amend, rebase or reset a commit that
  was on it when this work started."
- The left-running line (`:366-372`): "Programs @<handle> left running in the copy: <names>.
  Sonata stops them before the next delivery starts."
- The read-only and evidence lines are unchanged. The evidence folder is the delivery's own
  (§2.1).

Tests (`workflow/prompts.rs`, beside
`a_part_is_told_the_commit_it_started_from_and_that_earlier_parts_are_on_its_branch` at
`:1584`):

- `a_delivery_on_the_project_branch_is_told_where_it_started_and_that_earlier_deliveries_are_below`
- `a_part_on_the_project_branch_names_earlier_deliveries_and_parts`
- `a_writer_on_the_project_branch_is_told_to_add_commits_on_top`
- `programs_left_on_the_project_branch_are_stopped_before_the_next_delivery`
- `a_delivery_with_its_own_copy_keeps_todays_code_section`

### 8.2 Pack steps (`workflow-packs/development/steps/`)

- `review_change.md:3`: after the sentence that ends "…and `git status` for anything not
  committed.", add "Earlier deliveries of the project may be on the branch below that commit:
  they are not part of this change."
- `make_change.md:4`: after the part bullet, add a bullet: "Earlier deliveries of the project
  may already be on the branch. Build on them, stay on the branch the Code section names, and
  never amend, rebase or reset commits that were there when your work started."
- `write_spec.md:2`: "…where `<name>` is a short lowercase name such as `csv-export` that no
  spec in that folder has yet." Specs of earlier deliveries are now on the branch.
- `fix_defect.md`, `reproduce_defect.md`: no change. "Commit the test alone" still holds, and
  `fails_first` reads from the delivery's start (§3.7).
- `plan_parts.md:5`: no change. "They run one at a time, in plan order, each on top of the
  parts before it" is still true.

### 8.3 `skills/dev-delivery/SKILL.md`

After line 28, add: "A delivery is reviewed for its own commits since the commit it started
from. Earlier deliveries of the project are already on the branch below it and are not part of
the change." Line 21 ("Commit the test before any fix…") stays.

### 8.4 Pack README (`workflow-packs/development/README.md`)

- `:41-43`, the setup bullet: "whether the bots work in a separate copy of the code
  (recommended): Sonata keeps one copy for the project on a branch of its own, deliveries take
  turns and add their commits to it, and your own folder stays as you left it;"
- `:63`: "The bots commit their work on the project's branch in Sonata's copy and never push.
  Deliveries of a project run one at a time."
- `:125-132`, Draft pull requests: one draft pull request for the project's branch, opened and
  then updated from the Overview's branch panel; **Start a new branch** after it is merged;
  Keep or Discard for a delivery that stopped after changing the code.

### 8.5 Receipt contract (`docs/development/receipt-contract.md`, copied to `skills/dev-delivery/references/receipts.md`)

- Lines 43-46: "It runs Git only to manage Sonata's copies of the code: the project's branch
  that deliveries take turns on, and the copy of its own that the setup check, or a delivery
  started with an earlier version of Sonata, works in. It also runs Git to read a copy's commit
  for a receipt's stamp." The setup check keeps a copy of its own (§3.2), so it is named too.
- Lines 161-166: "when the run's delivery works in Sonata's copy of the code, the candidate as
  Sonata reads it there: the repository, the copy and its branch, from Sonata's record of the
  copy; as its base, the commit the delivery started from on the project's branch, or for a
  delivery with a copy of its own, that copy's base; and the copy's commit and whether it has
  uncommitted changes (…)".
- The lines that say "the delivery's copy of the code" (`:124`, `:240`) say "the copy of the
  code" and "Sonata's copy of the code". "A delivery that already had its copy when separate
  copies were turned off" (`:174`) says "already worked in Sonata's copy": a delivery on the
  project's branch keeps it until it is over too (§3.6).

Then `cp` it to the skill's `references/receipts.md` and run
`python3 workflow-packs/development/build.py --output workflow-packs/development/development.sonata.yaml`.
`tests/development_pack.rs:382` (`the_skill_carries_the_receipt_contract_of_the_docs`) checks
the copy. `build.py` embeds the skill and the steps, not the README.

### 8.6 Master guide (`crates/sonata-core/bundled/master/orchestration.md:14-16`)

"Inside a delivery, the parts share one copy of the code, so Sonata starts them one at a time,
in plan order." becomes "Deliveries of a project take turns on one branch, and inside a
delivery the parts share it, so Sonata starts them one at a time, in plan order." The code
comments that say the same follow it: `engine/orchestration.rs:222` and `work_items.rs:37`.

### 8.7 Root README and CHANGELOG

- `README.md:46`, `:103`, `:133`, `:144-145` say "a copy per delivery" and "a draft pull
  request per delivery". They become one branch per project, deliveries taking turns, Keep or
  Discard, and one pull request updated by the PM.
- `CHANGELOG.md`, Unreleased (`:3`):
  - one entry that says it reverses the 2.0.0 entries at `:174-176` and `:182-185`;
  - what happens to deliveries already running (§9).

## 9. Existing users

On first start after the upgrade:

- **Running deliveries with their own copy** go on in that copy until they end, as before.
  They get `adopted` turns (§3.5), so no new delivery starts beside them. When they end,
  `tidy_copies` removes their copy, keeps their branch if it has work, and saves leftovers, as
  today. Their cards and pull request buttons (`delivery_publications`) work as before.
- **Running deliveries with copies off** also get `adopted` turns, and keep working in the
  user's folder.
- **Pending deliveries** take turns when they start. The first one makes the project's branch
  from the base tip. It does not start from a legacy delivery's branch: that work is in its own
  pull request or branch, as the user left it.
- **Finished legacy deliveries** keep their branches and pull requests. Nothing moves them onto
  the project branch.
- **Delivery setup** keeps its saved values. `separate_copies` keeps its meaning, "Sonata's
  copy of the code", so no settings migration is needed. The label changes.
- **The Overview** shows a legacy delivery's card as before. The branch panel appears once the
  first delivery takes a branch.

The CHANGELOG says this in a PM's words: "Deliveries that were already running finish as
before. New deliveries take turns on one branch for the project."

## 10. Risks and how to test them

| Risk | What could happen | Guard | Test |
|---|---|---|---|
| A long-lived worktree holds the branch | The user can't `git checkout sonata/<project>` in their own folder: Git says it is checked out elsewhere | Documented in the pack README; the branch is Sonata's, and the user reads it, or merges the pull request | none (Git's rule) |
| A bot rewrites history | Earlier deliveries' commits vanish from the branch | the writer's Code section line; `held` with `rewritten`; Discard brings them back; publishing refuses a pin off the branch | `a_delivery_that_rewrote_earlier_commits_is_held_as_rewritten`, `discard_puts_back_the_commits_a_rewrite_dropped` |
| A bot switches branches | Work lands off the project branch | `held` with `moved`; leftovers keep the off-branch HEAD | `a_delivery_that_left_head_off_the_branch_is_held_and_its_work_saved` |
| A turn end fails (a submodule with work, a locked file) | The whole line stops | backoff and retry; the card's `HandOnFailed` and the waiting cards' `Tidying` say so; startup retries at once | `a_turn_end_that_fails_keeps_the_line_waiting_and_says_why`, `a_turn_end_is_retried_at_startup` |
| Discard can't put the files back after it moved the branch back (Git fails, a locked file) | The turn is marked discarded, and the next delivery starts on, and may commit, the files the PM discarded | the turn stays held with `discarded_ref`, nothing is told to the chat, and the line waits; the card says a Discard began (`overview.heldDiscarding`) and offers Discard alone; Discard again finishes | `a_discard_whose_files_could_not_follow_keeps_the_line_waiting_until_discard_finishes_it`, `a_held_delivery_whose_discard_did_not_finish_says_so_until_discard_finishes_it` |
| Discard stops after it moved the branch back (a crash, a failed write) | The turn stays held, a second Discard sees a moved branch, and Keep records kept commits that are off the branch | the turn records `discarded_ref` before the branch moves; Discard again finishes; Keep is refused `deliveryDiscardUnfinished` | `discard_again_finishes_a_discard_that_stopped_after_the_branch_moved_back`, `keep_is_refused_once_a_discard_began_and_discard_finishes_it`, `discard_again_puts_back_the_files_a_discard_that_stopped_left` |
| The worktree folder is deleted outside Sonata | Every take fails | repair with `worktree add [--force]` at its own path; otherwise `Branch` wait and Start a new branch | `a_missing_branch_folder_is_put_back_at_the_next_take`, `a_branch_that_cannot_be_put_back_makes_the_line_wait` |
| Two starts race for the turn | Two deliveries in one worktree | the atomic `take_turn` plus the unique index | `two_starts_at_once_give_the_turn_to_one` (two threads) |
| A delivery created later jumps the line | Unfair order | `asked_at` order in `take_turn` | `deliveries_take_the_turn_in_the_order_they_were_started` |
| The next delivery waits for an unrelated event | The line stalls after a turn ends | `tidy_copies` returns whether a turn ended, and reconcile loops | `the_next_delivery_starts_as_soon_as_the_last_one_is_tidied` |
| glab lacks `mr update --description-file` | The update fails after the push | `publicationUpdateProgramFailed` with glab's words; the pushed head is recorded; T9 runs the real glab version once. Checked 2026-12-08 against the help of gh 2.106.1 (`pr edit <n> --repo --body-file`, `number` in `--json`) and glab 1.135.0 (`mr update <iid> -R <url> --description-file --yes`): all present | fake test `an_update_whose_edit_fails_records_the_push_and_says_why` |
| The body grows over the forge's limit | The edit fails | 60,000-character cap with shortening (§4.4) | `a_long_branch_body_is_shortened_from_the_oldest_delivery` |
| A branch name was used on the remote before | The first look finds an old closed pull request | `publicationBranchClosed`, then Start a new branch gives a new name | `a_closed_pull_request_for_the_branch_points_to_start_a_new_branch` |
| A user hand-edits the description | Sonata overwrites it | Sonata edits only pull requests it opened; the body says it rewrites it (§12 Q7) | `a_found_pull_request_keeps_its_description_on_update` |
| Someone opens a pull request for the branch between Sonata's look and its create | Sonata's create fails, the look after it lists theirs, and Update rewrites their description | only a create that succeeded sets `opened`; after one that failed, the listed pull request is `found` (§4.3 step 5), even one the failed create opened | `a_pull_request_someone_opened_before_the_create_is_found_and_keeps_its_description`, `a_merge_request_someone_opened_before_the_create_is_found_and_keeps_its_description`, `a_pull_request_listed_after_a_create_that_failed_is_found_even_when_the_create_opened_it` |
| The 95 tests in `tests/delivery_copies.rs` assume a copy per delivery | Big rewrite, easy to lose coverage | T3 and T4 restate each test for the branch, keeping its name's intent; a test removed only when its behaviour is gone, listed in the commit message | the suite itself |
| Live-trial scenarios assume deliveries run side by side | The trial hangs or misreads | T9 rewrites `copy_of` (`examples/delivery_routes_trial.rs:3527`) to read turns, and expects queued starts | the trial's own checks |
| Disk use | One worktree per project stays (with `node_modules`) until a new branch | less than today, which had one per running delivery; §12 Q6 for archived projects | none |

## 11. Tasks

Each task is one agent, then validation (read the diff, `cargo test --workspace`,
`cd app && npm test`), then one local commit, without pushing. Test names are the ones to add.
"Rewrite" means restating an existing test for the branch.

**T2. Store and model.**

- **Files:**
  - `store/branch.rs` (new): schema, functions (§2.4), the generalized busy CTE;
  - `store.rs`: migration 27;
  - `model.rs`: the types of §2.3;
  - `store/work_items.rs`: `start_pending_work_item(…, started_from)`;
  - `store/projects.rs:212`;
  - `workflow/prompts.rs`: the field `CodeBrief.delivery_start`.
- **Tests** (`tests/delivery.rs` and `store/branch.rs` unit tests):
  - `a_database_from_before_project_branches_opens_with_its_copies_unchanged`;
  - `only_one_turn_of_a_project_holds_or_is_held`;
  - `take_turn_gives_the_turn_to_the_oldest_waiting_delivery`;
  - `take_turn_retires_a_branch_whose_folder_or_base_changed`;
  - `a_root_records_the_commit_it_started_from`;
  - `delivery_start_of_run_is_the_part_start_else_the_delivery_start`.
- **Done:** the migration and functions exist, nothing calls them yet, every suite passes, and
  `LATEST` and the hard-coded versions say 27.

**T3. Engine: taking the turn.**

- **Files:**
  - `engine/delivery.rs`: `ensure_copy`, `make_branch`, `branch_folders`, `CopyFolders.ceiling`,
    `code_of` and every reader of §3.6;
  - `engine/work_items.rs`: `Workspace::Waiting`, `started_from`, `waiting_turn` for roots;
  - `workflow/prompts.rs`: §8.1;
  - `engine/proofs.rs`, `workflow/gates.rs` caller: `delivery_start_of_run`;
  - `read_candidate`.
- **Tests** (`tests/delivery_copies.rs`):
  - `two_deliveries_queue_and_the_second_starts_from_the_firsts_tip`;
  - `the_second_deliverys_reviewer_is_told_the_firsts_end_as_its_start`;
  - `deliveries_take_the_turn_in_the_order_they_were_started`;
  - `two_starts_at_once_give_the_turn_to_one`;
  - `copies_off_deliveries_take_turns_in_the_users_folder`;
  - `the_setup_check_never_waits_for_the_turn`;
  - `a_branch_that_cannot_be_made_fails_its_delivery_and_the_next_one_tries_again`;
  - `a_missing_branch_folder_is_put_back_at_the_next_take`;
  - `the_candidate_base_is_the_delivery_start`;
  - `a_proof_on_the_project_branch_reads_from_the_delivery_start` (in `tests/receipts.rs`, beside
    its `defect()` fixture);
  - `approved_files_are_read_only_while_the_delivery_holds_the_turn`.
- **Rewrites:** the create, branch-name, approved-file (`:2002-2349`), part (`:2669`) and copies
  on/off (`:3051-3304`) tests.
- **Done:** deliveries queue and build on each other, with the turn released only by T4's pass.
  Until then, a test helper ends turns.

**T4. Engine: ending the turn, Keep, Discard, Start a new branch.**

- **Files:**
  - `engine/delivery/branch.rs`, a child module of `engine/delivery.rs` that uses its private
    helpers: `end_turns`, `retire_branches`,
    `keep_delivery_changes`, `discard_delivery_changes`, `start_new_branch`,
    `recover_branches`, `adopt_running_deliveries`, the `drop_empty_branch` guard, and
    `tidy_copies -> bool`;
  - `engine/work_items.rs`: the reconcile loop;
  - `engine.rs`: recover;
  - `refusal.rs`: the refusals of §5.1 that are not about publishing;
  - `model.rs`: the system codes;
  - `app/src-tauri/src/main.rs`: three commands.
- **Tests:**
  - `the_next_delivery_starts_as_soon_as_the_last_one_is_tidied`;
  - `a_cancelled_delivery_that_committed_holds_the_line`;
  - `a_failed_delivery_that_committed_nothing_hands_on_at_once`;
  - `keep_lets_the_next_delivery_build_on_the_changes`;
  - `discard_moves_the_branch_back_to_the_start_and_saves_a_ref`;
  - `discard_refuses_when_the_branch_moved_after_the_delivery_stopped`;
  - `a_delivery_that_rewrote_earlier_commits_is_held_as_rewritten`;
  - `discard_puts_back_the_commits_a_rewrite_dropped`;
  - `a_delivery_that_left_head_off_the_branch_is_held_and_its_work_saved`;
  - `uncommitted_work_at_a_turns_end_is_saved_and_the_worktree_cleaned`;
  - `ignored_files_stay_in_the_worktree_between_deliveries`;
  - `programs_left_by_a_delivery_are_stopped_before_the_next_starts`;
  - `a_turn_end_that_fails_keeps_the_line_waiting_and_says_why`;
  - `a_turn_end_is_retried_at_startup`;
  - `start_a_new_branch_is_refused_while_a_delivery_works_or_is_held`;
  - `start_a_new_branch_keeps_a_branch_with_work_and_the_next_delivery_starts_from_the_base_tip`;
  - `a_retirement_that_fails_does_not_block_new_work`;
  - `a_branch_made_when_sonata_stopped_is_undone_and_its_delivery_goes_first`;
  - `deliveries_running_at_the_upgrade_are_adopted_and_hold_the_line`;
  - `drop_empty_branch_never_deletes_a_project_branch`;
  - `held_and_kept_notices_go_to_the_deliverys_chat`.
- **Rewrites:** the removal, leftovers (`:786`, `:804`) and program (`:2880-3010`) tests.
- **Done:** the line runs end to end in the engine, recovers at startup, and §3.14's table is
  true.

**T5. Checks and pack.**

- **Files:**
  - `docs/development/receipt-contract.md` and its copy;
  - `steps/review_change.md`, `make_change.md`, `write_spec.md`;
  - `skills/dev-delivery/SKILL.md`;
  - `bundled/master/orchestration.md`;
  - the comments at `engine/orchestration.rs:222`, `work_items.rs:37`;
  - the `build.py` rebuild.
- **Tests:**
  - `tests/development_pack.rs` passes, receipts copy included;
  - `the_master_guide_says_deliveries_take_turns_on_one_branch` (`tests/workflows.rs`, beside
    the test of the guide a step that plans parts gets);
  - `fails_first_reads_from_the_delivery_start_on_the_project_branch` (the unit tests of
    `workflow/gates.rs`);
  - `changed_again_is_measured_from_the_delivery_start` (`tests/receipts.rs`, where the proof
    tests run on a real Git checkout).
- **Pack version:** none changes. `build.py` writes fixed `version`, `exported_at` and
  `app_version`, and a pack update compares the installed text with the bundle's, so only the
  changed texts differ in `development.sonata.yaml`.
- **Done:** bots and checks speak of the delivery's start everywhere, and the pack file is
  rebuilt.

**T6. Publishing per branch.**

- **Files:**
  - `store/publication.rs`: migration 28 and functions;
  - `engine/publication.rs`: `publish_branch`, the pin, `Look`, `edit`, the body, recovery;
  - `refusal.rs`: the publication refusals of §5.1;
  - `model.rs`: `BranchPublication` and the new states;
  - the fakes (§4.8);
  - `main.rs`: `publish_project_branch`.
- **Tests** (`tests/publication.rs`):
  - `a_database_from_before_branch_publications_opens_with_its_publications_unchanged`;
  - `the_branch_publishes_the_newest_reviewed_delivery`;
  - `publishing_while_a_later_delivery_works_pushes_the_pin_not_the_tip`;
  - `update_pushes_fast_forward_and_rewrites_the_body`;
  - `update_with_the_head_already_there_only_edits_the_body`;
  - `the_body_lists_every_delivery_and_marks_kept_ones`;
  - `a_long_branch_body_is_shortened_from_the_oldest_delivery`;
  - `a_merged_pull_request_is_refused_with_a_pointer_to_start_a_new_branch`;
  - `a_closed_pull_request_for_the_branch_points_to_start_a_new_branch`;
  - `a_rejected_push_says_not_fast_forward`;
  - `an_update_whose_edit_fails_records_the_push_and_says_why`;
  - `a_found_pull_request_keeps_its_description_on_update`;
  - `editing_left_by_a_crash_reads_as_failed`;
  - `one_publication_per_branch_at_a_time`;
  - `legacy_delivery_publications_still_open_and_read`;
  - glab twins of the update, merged and edit-failure tests.
- **Done:** a branch opens and updates on both fakes. Legacy publication tests pass
  unchanged.

**T7. UI.**

- **Files:**
  - `overview.rs`, `engine/overview.rs`: §6.1-6.3;
  - `work_items.rs`: `turn_held`;
  - `ProjectOverview.tsx`, new `ProjectBranchPanel.tsx`, `PublicationPanel.tsx`,
    `WorkBoard.tsx`, `DeliverySetup.tsx`;
  - `api.ts`;
  - the four locale files;
  - `locales.test.ts`.
- **Tests** (vitest):
  - `ProjectOverview.test.tsx`:
    - `a_waiting_delivery_names_the_delivery_it_waits_for`;
    - `a_held_delivery_offers_keep_and_discard_and_counts_in_needs_you`;
    - `discard_asks_first`;
    - `the_branch_panel_offers_update_with_the_count_of_new_deliveries`;
    - `start_a_new_branch_is_disabled_while_busy_and_warns_of_unpublished_deliveries`;
    - `a_merged_pull_request_says_to_start_a_new_branch`;
  - `WorkBoard.test.tsx`: `a_root_waiting_its_turn_shows_the_line_text`;
  - `locales.test.ts`: lists and parity.
  - Engine: `overview_waits_turn_names_the_holder_and_why`, `a_held_delivery_is_in_needs_you`.
- **Done:** a PM can see, answer and publish everything from the Overview in all four
  languages.

**T8. Docs.**

- **Files:**
  - `README.md` (§8.7);
  - `CHANGELOG.md` Unreleased;
  - `workflow-packs/development/README.md` (§8.4);
  - the first lines of delivery-settings.md §3.3 and delivery-routes.md §3.7, only to say
    "implemented" in their pointer notes.
- **Done:** no user doc says "a copy per delivery" or "a pull request per delivery" for new
  work.

**T9. Live trial.**

- **Harness:** in `crates/sonata-core/examples/delivery_routes_trial.rs`, `Scenario` (`:198`)
  and `ALL` (`:219`) gain:
  - `TurnQueue`: two Quick fixes queued; the second starts from the first's tip; its
    reviewer's Code section names that start.
  - `HeldDiscard`: cancel a delivery after its writer committed; held; Discard; the branch is
    back at the start; the `discarded` ref is there; the next delivery starts.
  - `HeldKeep`: Keep, then the next delivery builds on the kept commits.
  - `PublishUpdate`: the existing `Publish` scenario on the fake forge opens one pull request
    for the branch; a second delivery; **Update pull request (1 new delivery)** pushes fast
    forward and edits the body, which lists both.
  - `NewBranch`: Start a new branch is refused while a delivery works; then it is accepted;
    the next delivery is on `sonata/<project>-2` from the base tip.
- `copy_of` (`:3527`) and the commit-range checks (`:3740-3751`, `:3932-3968`) read turns and
  branches.
- **Live run:** a live run with real bots, then fix what it finds one agent at a time.
- **App check:** a look at the running app with the `run` skill.
- **Write-up:** in `docs/development/live-trial.md`.
- **Done:** every scenario passes on fakes and in the live run, and the report is in front of
  the user before release.

## 12. Open questions

Implementation goes ahead on each recommendation until the product owner answers.

1. **Does Discard keep the refs it writes?**
   - (a) Keep `refs/sonata/discarded/<task>` and `refs/sonata/leftovers/<task>` for ever, as
     leftovers are kept today.
   - (b) Delete them after N days.
   - (c) Delete at Start a new branch.
   Recommend (a). They cost a few objects, "whoever set up the project can still get them
   back" stays true, and Sonata deletes nothing it can't recreate.
2. **Is a kept delivery's work published with the next update?** Its commits are below every
   later delivery's start, so a later pin includes them.
   - (a) Yes, marked in the body as "Kept after it stopped (outcome). Its changes were not
     reviewed as a whole."
   - (b) Refuse to publish while a kept turn lies below the pin.
   Recommend (a). The PM chose Keep, the later deliveries were reviewed on top of it, and the
   body says what it is.
3. **Should the setup check also check the branch tip?**
   - (a) No: it checks the base, as today.
   - (b) Also run the tests on the project branch.
   Recommend (a). The check is about the setup (folder, Git, tests, browser), not the work. A
   failing branch shows in the next delivery's own test run. `failed_before` stays tied to the
   base, so a check that an earlier delivery broke is never excused as "already failing".
4. **A hint when the pull request is merged.** Start a new branch stays a button (decision 5).
   Should the panel suggest it?
   - (a) Yes: when an update or the panel's look finds the pull request merged, it shows
     `publication.merged`, which suggests the button.
   - (b) Say nothing until the PM presses Update.
   Recommend (a), and only from a look the PM started: Sonata doesn't poll the forge.
5. **Branch naming.**
   - (a) `sonata/<project slug>`, with `-2`, `-3` and so on after it, never reusing a name a
     row used.
   - (b) A date suffix, `sonata/<slug>-2026-12-08`.
   - (c) An id suffix, `sonata/<slug>-<6 of the branch id>`.
   Recommend (a). It is the plan's, and short. "-2" reads as "the second branch".
6. **Archiving a project.**
   - (a) Keep the branch and worktree as they are.
   - (b) Retire the branch (the plan). The next delivery after unarchiving starts a new branch.
   - (c) Park: remove the worktree but keep the row `ready`, and put the worktree back at the
     next take.
   Recommend (a) now, because (b) starts a new branch without the button. (c) is the better
   later step if disk use matters.
7. **Rewriting the description on update.**
   - (a) Sonata rewrites the description of a pull request it opened, and the first line says
     so. It never rewrites one it only found.
   - (b) Never rewrite. Add a comment per update instead.
   - (c) Always rewrite.
   Recommend (a). The description stays the list of deliveries, and nobody's own pull request
   text is lost.
8. **The pull request's title.**
   - (a) `<project name>: changes from Sonata`.
   - (b) The first delivery's title.
   - (c) Let the PM edit it.
   Recommend (a). It doesn't go stale as deliveries are added, and it's the same on every
   update.
9. **Settings changes start a new branch.** The plan makes a changed folder or start branch
   retire the branch at the next take. That is the one case where a branch changes without the
   button.
   - (a) As the plan says, with `saveNote` saying it.
   - (b) Refuse to save those changes while a branch exists, until the PM presses Start a new
     branch.
   Recommend (a). A new folder or base can't use the old worktree anyway.

## 13. Where the code differs from the plan

- **More turn states.**
  - `waiting` is added because the order of the line must be stored. Reconcile's `created_at`
    order (`store/work_items.rs:934`) is not first in, first out: `create_work_item` starts a
    root at once (`engine/work_items.rs:339`), a manual root joins when started, and
    `tidy_copies` ran after the loop (`:167`).
  - `adopted` is added because the unique index allows one holding turn per project, while
    several legacy deliveries may be running at the upgrade. It also covers legacy deliveries
    with copies off, which the plan didn't mention.
  - `failed` is added so that a branch that couldn't be made shows on its card.
  - The `hold` reason, `attempts`, `retry_at` and timestamps are added too.
- **`retiring`, and a narrower unique index.** The plan's "at most one row not retired" would
  let one failed removal block every later delivery.
- **Atomic claim instead of a second check.** The plan checks again in
  `start_pending_work_item` (`:847`). Here `take_turn` claims in one transaction under a
  unique index, and `start_pending_work_item` only records `started_from`.
- **Held for more than failures.** A succeeded delivery is also held when it rewrote earlier
  commits or left HEAD off the branch. Otherwise it would silently drop earlier deliveries'
  work.
- **Discard.** It uses compare-and-swap `update-ref`, then `reset --hard` to bring the files
  in line, instead of `reset --hard <start_sha>`.
- **Archive.** It doesn't retire the branch (decision 5; §12 Q6).
- **A broken worktree makes the line wait**, with a repair, instead of failing tasks or
  starting a new branch.
- **The evidence folder** moves to the delivery's own folder. `CopyFolders` gains `ceiling`.
- **`WaitsTurn`.** It is `{ holder, waits_for, ahead }`, not `{ holder, holder_needs_you }`.
  Held roots count in Needs you through a computed `WorkItem.turn_held`.
- **The UI (T7).**
  - `holder` is boxed (`Option<Box<WorkItem>>`), as `PartNeedsYou`'s part is.
  - `earlier_branches` also lists a `retiring` branch other than the shown one, since Start a
    new branch makes the newer one while the old one is still being put away.
  - The branch panel's Start a new branch shows on a `ready` branch only, and its warning counts
    `deliveries` while the branch has no publication. A closed pull request offers Try again,
    which finds one the PM reopened; a merged one offers no button.
  - `PublicationPanel` takes a `publish` prop in place of `taskId`, and renders the branch's
    states too (`editing`, `updated`, `closed`, `merged`, the update count). `withCode` moved to
    `ui.tsx` beside a `withNode`, which names the holder as a link in the waiting line.
  - The two `deliveryProof*` refusals of §5.2 change their English in `refusal.rs` as well, with
    their test, the constants of `tests/development_routes.rs` and the quoted label in
    `engine/proposals.rs`.
  - German says "Lieferung" in the Overview's and the publication panel's new texts, and the
    French Overview texts use the typographic apostrophe (§7).
- **Publishing.**
  - glab uses `--description-file`, not `--description`, and edits are by number.
  - Merged and closed get separate codes.
  - `Look::Many` counts only open pull requests.
  - The description of a found pull request is never rewritten.
  - Update failures get their own codes, because today's texts say "could not open".
  - An update needs the open pull request's number to be the recorded one. Any other open
    one, including one an `uncertain` attempt may have opened, is `found`: nothing is pushed
    and its description is never rewritten.
  - Only a `create` that succeeded sets `opened`. An open pull request listed after a `create`
    that failed is `found` (§4.3 step 5): someone may have opened it first, and Sonata can't
    tell. One the failed `create` opened itself keeps its first description.
  - The recorded number, `opened` and the rest hold only in the forge and `repository` they
    were recorded in (§4.3). A Delivery setup that moved to another forge repository starts
    there as if Sonata knew no pull request.
  - After an update's push, `behind` is false rather than read from the look: the forge may
    list the old head for a moment, and `pushed` already read the pin on its branch.
  - A branch with no succeeded delivery refuses `publicationBranchNotAllowed` and records
    nothing; `publicationBranchUnreviewed` is recorded as `failed`.
  - The first push maps a non-fast-forward rejection to `publicationNotFastForward` too.
  - There is no Tauri read command for the branch's publication.
    `Engine::branch_publication_view` gives `BranchPublicationView { publishable, publication }`,
    with `unpublished` filled, for `ProjectBranchView` (§6.2, T7).
- **The writer's Code section** gains "stay on this branch, never amend, rebase or reset".
  `write_spec.md` asks for a spec name not yet used.
- **Code references in the plan.** All resolve, with these notes:
  - `publishable()` is at `engine/publication.rs:752` (its doc comment starts at `:749`).
  - "`workflow/prompts.rs:318-408`" starts at `code_section`'s doc comment; the function is
    at `:336-408`.
  - The pin is `reviewed_head` at `:400-409` plus `branch_at` at `:419-426`.
  - "`reconcile_work_items` already retries pending roots in `created_at` order" is true of
    the order (`store/work_items.rs:934`) but not enough for first in, first out (above).
