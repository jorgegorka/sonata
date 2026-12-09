# Delivery settings: Phase 2 design

Status: proposal, not implemented. Scope is Phase 2 of the Flow-Next review roadmap
(`~/.claude/plans/in-the-last-week-sleepy-beaver.md`, "Phase 2: Project Delivery
settings", and findings P4, P5, E5, E6, E7). It builds on Phase 1
(`docs/development/workflow-gates.md`, commits 6dd7b57 to dc5bc18), whose open
questions the product owner confirmed as recommended. Phase 1 is not released yet:
`app/package.json` and `app/src-tauri/tauri.conf.json` still say 1.0.17.

All references are to `crates/sonata-core/src` unless they say otherwise. Where the
roadmap and the code disagree, this document follows the code; §10 lists the
differences.

## 1. Summary for product managers

Today, someone has to answer technical questions every time a development batch
starts: which folder, which branch, where evidence goes, which test environment.
The coordinator bot then freezes your own copy of the code: if you commit or save
a file while a batch runs, the batch stops for good. Phase 2 moves the technical
setup to one screen. The admin fills it in once per project, and after that a task
needs nothing technical from you.

- **Delivery setup, once per project.** In *Manage projects*, each project gets a
  **Delivery setup** screen. Whoever sets up the project's code fills it in:
  - where the code is, and which branch new work starts from;
  - which workflows change code;
  - how to run the tests, and what the tests need;
  - which bots write, review and test (Sonata checks that the reviewer and the
    tester use a different AI company than the writer; 2026-12-07: advice only,
    see [workflow-gates.md](workflow-gates.md) §3.4, and each job also shows and
    changes its bot's coding tool and model, §5.1, and since 2026-12-09 its
    effort);
  - whether Sonata may open draft pull requests, and where. Sonata only ever opens
    drafts, and only when the PM asks for a finished delivery's
    ([compounding.md](compounding.md) §2.5).
- **Check setup.** One button checks the setup: Git, the branch, making a separate
  copy of the code, running the tests, and browser testing. The test and browser
  checks run as a normal task on the board, called "Check delivery setup". The
  screen shows each check as passed or failed, in plain words.
- **Each task gets its own copy of the code.** When a task starts in a workflow
  that changes code, Sonata makes a separate copy of the code on a new branch, and
  bots work there. Your own folder stays as you left it, and you can keep working
  in it. A batch no longer stops because "the original checkout changed".
  Superseded by [project-branch.md](project-branch.md), now implemented, for
  deliveries: Sonata keeps one copy per project on its own branch, and deliveries
  take turns on it.
- **Approved files are watched.** If you approved a file (for example a spec) and a
  bot later changes or deletes it in the task's copy without handing it in, the run
  stops and asks you to approve it again before it goes on.
- **Tidying up.** When a task finishes, Sonata removes its copy. The branch is
  kept if it has work on it. Uncommitted changes are saved in Git first, so nothing
  is lost. Evidence files that no task, chat or approval needs any more are removed
  the next time Sonata starts. Files that the history shows are never removed.
- **Programs left running.** Before it removes a copy, Sonata stops the programs
  the bots started in it, such as a server left on a port, and says so in the
  task's chat. Programs in the copy that no bot started, such as your editor's
  terminal or a server you started to look at the change, keep running, and the
  chat names them. When a bot's step ends, the chat names the programs it left
  running in the copy, and the next bot is told; nothing is stopped then.
- **Bot editor warning.** If you change a bot so that a workflow's "different AI
  company" rule no longer holds, the bot editor tells you which workflow and steps
  are affected. You can still save. Affected runs stop at that step and ask you,
  as in Phase 1. (2026-12-07: advice only, see workflow-gates.md §3.4. Runs no
  longer stop on it.)

A PM never sees a path, branch, worktree or state file. The only new things on the
board are the "Check delivery setup" task and a clear failure if a copy of the code
can't be made.

## 2. Model and storage

### 2.1 Delivery settings (`model.rs`)

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliverySettings {
    pub repository: String,            // canonical absolute path of the checkout root
    pub base_branch: String,           // a local branch, e.g. "main"
    #[serde(default = "yes")]
    pub separate_copies: bool,         // a worktree per delivery; default on
    #[serde(default)]
    pub workflows: Vec<String>,        // ids of this project's workflows that change code
    #[serde(default)]
    pub test_command: String,          // one line; empty = none
    #[serde(default)]
    pub test_environment: String,      // free text for bots: services, settings, setup steps
    #[serde(default)]
    pub browser_qa: bool,
    #[serde(default)]
    pub allow_no_review: bool,         // tasks may skip a scaled review (compounding.md §2.3); default off
    #[serde(default)]
    pub roles: DeliveryRoles,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publication: Option<Publication>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliveryRoles {        // bot ids of this project; each optional
    pub writer: Option<String>,
    pub reviewer: Option<String>,
    pub qa: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Publication {          // drafts only: there is no other mode
    pub forge: Forge,             // github | gitlab
    pub remote: String,           // e.g. "origin"
    pub target: String,           // branch pull requests go into
    pub remote_url: String,       // recorded by the engine at save
    pub repository: String,       // host[:port]/owner/repo, recorded by the engine at save
    pub allowed_at: String,
}
```

`remote_url` and `repository` are the identity the permission is bound to
(`remote_identity`, `engine/delivery.rs`); publishing checks both again before it
pushes ([compounding.md](compounding.md) §2.5, `engine/publication.rs`).
The engine fills them; the UI never sends them.

`repository` is the address's host in lower case (an IPv6 one in its brackets),
then its path without trailing slashes or `.git`. An https address on a port
other than 443 keeps the port, `gitlab.example:8443/group/repo`, because the
forge's web pages and API answer there too: the setup check's sign-in question,
`gh` and `glab` go to that port, and the pull request's link opens only there.
`:443` is the same as no port. An `ssh://` address's port is only its SSH
server's, so it is left out (`user@host:path` names none). A record saved before
this rule names an https address's host without its port. Publishing then
refuses with "no longer sends changes to the address Delivery setup recorded",
and the setup check's `publication` item fails with the address as its detail,
as it passes only when the remote's one push address is `remote_url` and still
names `repository`. Saving Delivery setup again records the port.

The view returned to the UI:

```rust
pub struct DeliveryView {
    pub settings: Option<DeliverySettings>,
    pub problems: Vec<Problem>,     // {code, params}: rules broken since the last save
    pub check: SetupCheck,
    pub copies: u32,                // tasks that have a copy right now
}
pub struct SetupCheck {             // worked out when the view is read (§3.2)
    pub status: SetupStatus,        // not_checked | checking | passed | problems | outdated
    pub checked_at: Option<String>, // when the check started
    pub items: Vec<CheckItem>,      // in order: repository, copy, roles, publication, forge, tests, browser
    pub task_id: Option<String>,    // the "Check delivery setup" task, when a bot had something to check
    pub reported_by: Option<String>, // the handle of the bot whose receipt the tests and browser items quote;
                                     // left out while the check runs or once that bot is gone
}
pub struct CheckItem {
    pub name: String,               // repository | copy | roles | publication | forge | tests | browser
    pub result: CheckResult,        // passed | failed | skipped
    pub detail: Option<String>,     // Git's or the bot's own words
    pub problems: Vec<Problem>,     // the rules found broken, for the UI to word
    pub evidence: Vec<Attachment>,  // the engine's snapshots of the files the bot cited
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub missing: bool,              // the check task did not report this check
}
```

The status enum is `SetupStatus` because the receipt module already has a
`CheckStatus`. `Problem` reuses `Refusal::code()` and `Refusal::params()`
(`refusal.rs:224`, `:339`), and can be read back from JSON, since check items
are stored.

What a check records when it starts, in `project_delivery_settings.probe`
(§2.4):

```rust
pub struct DeliveryProbe {
    pub settings_hash: String,      // SHA-256 of the settings' JSON
    pub started_at: String,
    pub engine: Vec<CheckItem>,     // the engine's items, and tests/browser when not asked
    pub task_id: Option<String>,    // the check task, if any
}
```

What is *not* added: no field on `WorkflowDef` (`model.rs:788-797`). Which
workflows change code is an admin choice per project, kept in the settings. This
leaves the workflow format (`WORKFLOW_FORMAT = 2`, `model.rs:689`), the plain-text
form and export untouched, and avoids changing the 20 `WorkflowDef {…}` literals.

### 2.2 Delivery copies (`model.rs`)

```rust
pub struct DeliveryWorkspace {
    pub work_item_id: String,       // the delivery: a root task
    pub project_id: String,
    pub repository: String,         // the settings' repository when the copy was made
    pub path: String,               // canonical worktree path under <data_dir>/deliveries
    pub branch: String,
    pub base_branch: String,
    pub base_sha: String,
    pub status: WorkspaceStatus,    // creating | ready | removed | failed
    pub leftovers: Option<String>,  // refs/sonata/leftovers/<id>, when saved
    pub error: Option<String>,
    pub created_at: String,
    pub removed_at: Option<String>,
}
```

Each row keeps its own repository and base. Changing the settings never affects a
copy that already exists.

### 2.3 `Attachment.repo_path` (`model.rs:225-231`)

```rust
pub struct Attachment {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    pub name: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo_path: Option<String>,  // NEW: '/'-separated path inside the delivery copy
}
```

The engine sets it only on its own snapshots of files that a bot handed in from
inside a delivery copy (§3.6). Old JSON loads unchanged, and attachments without it
serialize exactly as before. There are 18 `Attachment {…}` literals in `crates` and
`app/src-tauri`; each gets `repo_path: None`. In `app/src/api.ts:113-116` the type
gets `repo_path?: string`.

### 2.4 Database: migration 20 (`store.rs:32-198`)

One additive migration (index 19), written as `Migration::Code` with
`IF NOT EXISTS`, like `workflow_gates` (`store.rs:229-246`), so a database that
was rewound to an older version still upgrades:

```sql
CREATE TABLE IF NOT EXISTS project_delivery_settings (
  project_id TEXT PRIMARY KEY REFERENCES projects(id),
  settings TEXT NOT NULL,            -- JSON DeliverySettings
  probe TEXT,                        -- JSON DeliveryProbe (§2.1)
  updated_at TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS delivery_workspaces (
  work_item_id TEXT PRIMARY KEY,     -- no foreign key: a removed task's copy must still be cleaned up
  project_id TEXT NOT NULL REFERENCES projects(id),
  repository TEXT NOT NULL, path TEXT NOT NULL UNIQUE,
  branch TEXT NOT NULL, base_branch TEXT NOT NULL, base_sha TEXT NOT NULL,
  status TEXT NOT NULL CHECK (status IN ('creating','ready','removed','failed')),
  leftovers TEXT, error TEXT, created_at TEXT NOT NULL, removed_at TEXT);
CREATE INDEX IF NOT EXISTS delivery_workspaces_open
  ON delivery_workspaces(status) WHERE status != 'removed';
```

**Backup convention.** `Store::init` (`store.rs:1255-1304`) runs `back_up`
(`store.rs:1229`) only before migrations that rewrite data (indices 4, 12, 15,
16). Migration 20 only adds tables. It takes no copy and gets the same
"no backup file" assertion as `store.rs:3414`. As with every migration, older
builds refuse the upgraded file (`DatabaseTooNew`, `store.rs:1260`).

### 2.5 Engine API, Tauri commands, client

- `Engine::delivery_settings() -> DeliveryView`,
  `Engine::save_delivery_settings(DeliverySettingsInput) -> DeliveryView`
  (`require_active`, then validate per §4.1),
  `Engine::check_delivery_setup(task_title: &str) -> DeliveryView` (§3.2). The
  UI passes the task title in its own language. All three are project-scoped
  through `Engine::request_project` (`engine/projects.rs:223`), like `update_bot`
  (`app/src-tauri/src/main.rs:770-778`).
- Tauri commands `get_delivery_settings`, `save_delivery_settings` and
  `check_delivery_setup`, each taking `project_id: Option<String>`. In
  `app/src/api.ts`, next to the project API (`:745-756`):
  `getDeliverySettings()`, `saveDeliverySettings(input)` and
  `checkDeliverySetup(title)`.
- `Engine::set_command_path(String)`: the PATH used for the engine's Git commands.
  `main.rs` calls it once the login-shell environment is read
  (`app/src-tauri/src/main.rs:50-70`, awaited at `:1389`), the same way
  `set_trash` is wired (`engine/changing.rs:81`). Until then, the inherited PATH
  is used.
- No new bridge commands. Bots learn where to work from their messages (§3.4).

## 3. Engine behaviour

### 3.1 What a delivery is

A **delivery** is a root task (`parent_id` and `orchestration_id` are NULL) that
either:

- runs a workflow whose id is in `settings.workflows`
  (`Assignment::Workflow { workflow_id, .. }`, `engine/work_items.rs:393`), or
- is the setup check task (§3.2).

This is decided when the task starts, not when it is created. A task created before
the settings existed still becomes a delivery. Every task under a delivery uses
the delivery's copy: child tasks, orchestration tasks, and the workflow runs those
tasks start. A root task is found by walking up `parent_id`
(`store/work_items.rs:10`). Plain tasks assigned directly to a bot are not
deliveries in Phase 2 (§9, Q8).

### 3.2 Settings and the setup check

**Saving** validates the rules in §4.1. Git-based rules run only at save and at
Check setup. When the view is read, the engine re-checks only the rules that need
no Git: roles and workflows. These are what a bot edit or a deleted workflow can
break later. They come back in `problems`, and nothing is blocked.

**Check setup** (`check_delivery_setup`):

1. It refuses `deliveryNotSet` if nothing is saved. It refuses
   `deliveryCheckRunning` while the previous check task is unfinished, and while
   another check of the same project is under way. That guard is a set of
   projects kept in the running engine (`Inner.checking`). A second call made at
   the same time is refused at once; it does not wait.
2. **Cleanup.** It first removes what earlier checks left of their throwaway
   copies: folders in `<data_dir>/deliveries/<project>` named exactly
   `check-<ulid>`, as the engine writes them, and the records Git still lists for
   such folders, including records whose folder is already gone. Links and other
   names are left alone. A failed cleanup is logged and the check goes on.
3. **Engine checks**, run synchronously and stored in `probe.engine`. A rule
   that fails gives its refusal in `problems`; anything else gives Git's words in
   `detail`.
   - `repository`: Git is present and 2.17 or newer, the folder is the checkout
     root, and the base branch exists.
   - `copy`: the engine makes a throwaway detached worktree in
     `<data_dir>/deliveries/<project>/check-<ulid>` from the base commit, then
     removes it. Skipped when separate copies are off, or when `repository`
     failed, since there is nothing to copy from.
   - `roles`: §4.1 rules. Skipped when no role is set. (2026-12-07: a role whose
     bot left the project fails it; the AI company rules only warn, result
     `warning`, shown as "Passed, with advice".)
   - `publication`: the remote still has exactly one push URL, it equals the
     recorded `remote_url`, and it still names the recorded `repository` (a
     repository recorded before an https port was kept does not). Skipped when
     draft pull requests are not allowed, or when Git is missing or the folder is
     not the checkout root. It still runs when only the base branch is missing. A
     gone remote gives `deliveryRemoteUnknown`. Two or more push URLs, or one
     that is not a plain https or ssh address, give `deliveryRemoteUnsupported`.
     A single push URL that changed, or names another repository than the
     recorded one, matches no §4.1 rule: it fails with that URL in `detail`.
   - `forge`: the forge's own tool, `gh` or `glab`, found on the engine's command
     PATH, says it is signed in to the host of the recorded `repository`, with
     its port when it names one (`<cli> auth status --hostname=<host>`, run from
     an empty folder of Sonata's). It asks the tool only; Sonata reads and stores
     no token. Skipped when draft pull requests are not allowed. A missing tool
     gives `deliveryForgeMissing`; a tool that is not signed in gives
     `deliveryForgeSignedOut`; a tool that times out or can't run fails with its
     words in `detail`. Since Phase 4 (compounding.md T20).
4. **Bot checks**: `tests` if a test command is set, `browser` if browser QA is
   on. A check that is not asked is stored in `probe.engine` as `skipped`. When
   at least one is asked, the engine creates a root bot task titled
   `task_title`. It goes to the tester if the tester is still a bot of this
   project, otherwise to the writer, so a deleted tester falls back to the
   writer. When neither resolves, it refuses `deliveryCheckNoBot`, before any
   engine check runs.
   The task is created with `manual_start` (`store/work_items.rs:16`), so
   `reconcile_work_items` does not start it (`engine/work_items.rs:126`). Its id is
   recorded in `probe.task_id`, and only then is it started. If saving the probe
   fails, the waiting task is cancelled. If the task can't start for a reason
   other than a database error, it fails the way a later automatic start would,
   the call still returns the view, and `tests` and `browser` show as not
   reported. Because it is a delivery (§3.1), it runs in its own copy. Its
   instructions are English prompt text in `workflow/prompts.rs`. They tell the
   bot to change no code and commit nothing, and its Code section has the
   read-only form (§3.4). They ask the bot to follow the test environment, run
   the test command, and, if browser QA is on, open a page with its browser tool
   and take a screenshot. The bot hands in a receipt with stage `qa_probe`
   (`crates/bridge-proto/src/receipt.rs:17`) and checks named `tests` and
   `browser`, each with its command, exit code and attached output, and a short
   report. When the tests ran and some fail and every other check passed, the
   report names the failing tests and doesn't call the setup failed
   ([delivery-routes.md](delivery-routes.md) §3.17).
5. **Results are worked out when the view is read**, so nothing has to hook task
   completion. While the task is unfinished, the status is `checking`, and
   `items` holds only what `probe.engine` stored: an asked bot check is not there
   yet. Once the task is finished, `tests` and `browser` come from the last
   `qa_probe` receipt on its result message
   (`work_items.result_message_id` → `Message.receipts`). Check names match
   ignoring case. A check passes only when the bot says `passed`. `failed`,
   `skipped` and `blocked` all count as failed, since an asked check that was not
   verified is not a pass, and the bot's reason goes in `detail`. Since Phase 4,
   `tests` reported `failed` ran and some fail: the item is `already_failing`, a
   notice that doesn't make the status `problems`
   ([delivery-routes.md](delivery-routes.md) §3.17). `evidence`
   holds the engine's snapshots of the files the check cites. A check missing
   from the receipt, or a task that ended without one, fails with
   `missing: true` ("The check did not report this.").
   `checking` comes first. Otherwise the status is `outdated` when the SHA-256 of
   the saved settings JSON differs from `probe.settings_hash`, `passed` when every
   item passed, was skipped or is `already_failing`, and `problems` otherwise.
   The hash leaves `allow_no_review` out (it reads as false), since the check
   doesn't look at it, so turning it on or off doesn't outdate the check.
   `checked_at` is when the check started. Items always come in the order repository, copy, roles,
   publication, forge, tests, browser.
6. **Cleanup at startup.** `recover_copies` sweeps each project with settings,
   as in step 2, but only for `check-<ulid>` folders made before the running
   engine started, so a check this run is making is left alone. It runs Git only
   when such a folder exists. A record whose folder is already gone waits for the
   next check, which lists Git's worktrees.

The check gives advice. It does not gate anything: code tasks start whatever its
status (§9, Q6). It replaces the per-batch QA probe for deliveries defined here.
The legacy Development pack keeps its own probe until Phase 3 (§6).

### 3.3 Copy lifecycle

Superseded by [project-branch.md](project-branch.md), now implemented, for
deliveries that start after it ships: they take turns on one Sonata branch per
project (its §2 and §3). This section still describes the setup check's copy, and
deliveries that started before the change with a copy of their own.

**Layout.** `<data_dir>/deliveries/<project_id>/<work_item_id>/code` is the
worktree, and `…/evidence` is a scratch folder for the bots' logs and screenshots.
Engine snapshots stay in `result-evidence/` (`engine/evidence.rs:42`). The scratch
folder goes away with the copy, because anything a bot hands in is snapshotted.

**Branch.** The branch is named `sonata/<slug>-<suffix>`. The slug is the task
title transliterated with `deunicode` (already a dependency: `handle.rs:14`),
lowercased, with runs of `[a-z0-9]` joined by `-`. It is at most 40 characters,
and `task` if empty. The suffix is the last 6 characters of the task ULID,
lowercased. The name is checked with `git check-ref-format --branch`. If it is
taken, `-2`, `-3`… is appended. Names are lowercase, so branches can't clash on
case-insensitive file systems.

**Create** (`Engine::ensure_copy`, called from `start_work_item`,
`engine/work_items.rs:352-444`). It runs before the first visit opens (`:410-417`)
or, for a bot task, before the first message is written (`:376-391`):

1. If settings are missing or the task is not a delivery, it returns `None`.
   If separate copies are off, no row is made: it returns a brief that names the
   repository, or the task's `ready` copy when one was made before separate
   copies were turned off (a start that made the copy and then failed). Only a
   waiting task starts, and a root task waits only until its first bot is asked,
   so a delivery that started without a copy never gets one here once copies are
   turned on.
2. `INSERT OR IGNORE` a row with status `creating`. The primary key means only
   one call creates the copy. A call that finds a `ready` row reuses it. A call that
   finds `creating` leaves the task pending until the next pass.
3. `base_sha = git rev-parse --verify refs/heads/<base>^{commit}`.
4. `git worktree add -b <branch> <path> <base_sha>`. The `<base_sha>` (not the
   branch name) pins the base against a concurrent update.
5. Canonicalize the path, create `evidence/`, and set the row to `ready`.

If any step fails, the engine removes the partly made folder (only inside the
deliveries root), runs `git worktree remove --force <path>` if Git registered
it, deletes the branch as in step 4 of **Remove** (`worktree add -b` makes it
before it checks out), and sets the row to `failed` with the error. The start then fails with
`deliveryCopyFailed`, and the task fails with that text through
`fail_pending_work_item` (`engine/work_items.rs:132-136`).

**Reuse.** Later steps, Try again after a pause, subtasks and their workflow runs
all find the root's `ready` row (§3.4).

**Remove** (`Engine::tidy_copies`). It looks at `ready` rows whose task is
finished or gone, with nothing below it still working: walking down `parent_id`,
no task is unfinished, runs a workflow run that is running or paused, or has a
chat that started such a run or coordinates an active plan. Finished covers Done,
failed, cancelled (`engine/work_items.rs:15-66`), and the task chat being removed,
which finishes and archives the task through the trigger at
`store/work_items.rs:53-55`. Stopping a task's own run (Stop the run, `stop_run`)
cancels the task through `cancel_work_item`, so it counts as cancelled; a run a
chat started is no task's, and stopping it ends only the run. One pass runs at a
time.

A copy is also kept while a session of a task in it is held in memory
(`Engine::keep_copies`, `kept_copies`): from the moment its CLI is `Starting`
until that start is over, and while a Cancel stops the task's sessions. Cancel
(and so Stop) marks the task cancelled, stops its runs, then stops its sessions.
A session still starting is not refused any more: Cancel completes, emits the
task and run events, and leaves that session to `start`, which sees the task
cancelled once the CLI is up, closes it and hands it nothing. The pass Cancel
runs keeps the copy meanwhile. When the start is over, a pass runs if the
session's task is cancelled (`tidy_copies_after_start`), so the copy goes on its
own, with leftovers saved as below. A second Cancel on the cancelled task returns
Ok and changes nothing. For each row:

0. Nothing runs until the row names Sonata's own copy: plain `project_id` and
   `work_item_id`, `path` exactly `<canonical deliveries>/<project>/<id>/code`,
   and no link on the way to the task folder (`folder_inside`) or the copy. A row
   that fails this gets `error` and stays: it could name one of the user's
   worktrees. A repository that is no longer there is an error too, and so is a
   copy whose folder is there but that Git no longer lists (step 3). Then, before
   anything is stopped, the engine looks for work in the repositories inside the
   copy that removing it would delete and Sonata can't save under the
   repository's refs (`repositories_with_work`). Git keeps a copy's submodules
   inside its record of the copy (`.git/worktrees/<id>/modules/`), so
   `worktree remove --force` deletes their work and their commits; and
   `git add -A` (step 2) saves another repository in the copy as the commit it
   has checked out, a gitlink, without its files or history. All of it is read
   only and local, with no remote, and every command takes `--no-optional-locks`.
   In the copy Git runs with the `GIT_CEILING_DIRECTORIES` of step 2; in a
   repository inside it, with the copy as the ceiling, so Git never falls back to
   the copy's own repository.
   - `git status --porcelain=v2 -z --ignore-submodules=none --untracked-files=all`
     in the copy. A checked-out submodule holds work when its `S<c><m><u>` flags
     show another commit than the copy's index records (`C`), changed or staged
     files (`M`) or untracked files (`U`), its own submodules included, or when
     the copy's index records another commit for it than HEAD does (`X` not `.`)
     while it has a `.git`.
   - `git ls-files --stage -z` lists the gitlinks (mode `160000`); each whose
     folder has a `.git`, with no link on the way to it, is checked out. For each
     one the status did not already name, `git ls-tree -z <base_sha> -- <paths>`
     (with `--literal-pathspecs`) gives the commit the copy's base records for
     it, and in the submodule
     `git rev-list --max-count=1 --ignore-missing --exclude=refs/remotes/* --exclude=refs/tags/* --all --not --remotes [<recorded commit>]`
     names a commit on its HEAD, a branch or any other ref but a tag (a stash
     among them) that neither a remote-tracking ref nor the recorded commit leads
     to: a commit made in the submodule and committed on the copy's branch, or
     one on a branch of the submodule's own. Such a submodule holds work. Tags
     don't count, as a fresh clone may have tags on commits no branch has. The
     engine looks in the submodules of each submodule that holds none the same
     way, with the commit the outer one's recorded commit records for them. A
     submodule the base doesn't have, or a base the submodule can't read, gives
     no recorded commit: only the remotes are looked past, so more counts, never
     less.
   - Any other repository in the copy shows in the status above as an untracked
     folder ending in `/` that has a `.git` (Git does not look inside it). One in
     a folder the copy ignores is not listed, and does not count: Sonata saves no
     ignored file. It holds work when
     `git status --porcelain --ignore-submodules=none --untracked-files=all` in
     it shows anything, or the `rev-list` above, without a recorded commit, names
     a commit.

   Any such place is an error: "the copy is kept because a submodule or a
   repository inside it holds work that Sonata can't save: <paths>", the paths
   sorted and joined by `, `. Nothing is stopped, saved or removed. A clean
   submodule at the base's recorded commit, with or without a remote, one whose
   commits are all on its remote, one that is not checked out, and a clean clone
   whose commits are all on its remote do not keep the copy. With no submodule
   and no other repository in the copy, the check costs the status and
   `ls-files`.
1. The engine stops the programs the bots left running in the task folder, the
   copy and its evidence (`engine/processes.rs`, `stop_bot_programs`). It lists
   the processes whose working folder is inside it (`lsof -n -P -w -d cwd -F pcn`
   on macOS, `/proc/<pid>/cwd` on Linux), and reads each one's command line and
   environment (`sysctl(KERN_PROCARGS2)` on macOS, `/proc/<pid>/{cmdline,environ}`
   on Linux; only `SBOT_SOCKET` and `HERDR_PANE_ID` are kept). A process is a
   bot's when it carries this app's `SBOT_SOCKET`, or when the nearest process
   above it that carries a socket at all carries this app's: macOS hides the
   environment of Apple's own programs, such as the `/bin/zsh` a bot's CLI runs a
   command in. Herdr, a process up to two levels below it (a pane's shell, a
   bot's CLI), a process working in the bots' folder, and Sonata itself are never
   signalled. Each bot's program gets TERM, then KILL if it still runs after 5
   seconds; before each signal the engine reads the process again and spares one
   whose folder, socket, pane or start time changed, since its PID may now be
   another program's. The others keep running. The task's chat (its first
   conversation) gets `system.copy_programs_stopped` (`count`, `names`) and
   `system.copy_programs_left` (`names`), the names quoted as the bots' words
   (`envelope::inline_quoted`), cut to 60 characters, five at most. The copy is
   removed after that, whatever still runs in it. The setup check's task has a copy
   of its own and goes the same way: its bot, which proves browser testing, is the
   likeliest to leave the app's server running. A `check-<ulid>` throwaway copy is
   the engine's alone, made and removed in one call, so nothing is looked for in it.
   Elsewhere than macOS and Linux the engine finds no process and says so once in
   the log.
2. If `git --no-optional-locks status --porcelain --untracked-files=all` shows
   anything, the engine saves the leftovers without touching the copy's index. It
   sets `GIT_INDEX_FILE=<task folder>/leftovers.index`, seeds it with
   `git read-tree HEAD` (so tracked files that match `.gitignore` are kept), runs
   `git add -A`, `write-tree`,
   `commit-tree -p HEAD -m "Sonata: uncommitted work of <title>" <tree>` with
   `GIT_AUTHOR_*`/`GIT_COMMITTER_*` set to `Sonata <sonata@localhost>` (so a
   machine with no Git identity still works), then
   `update-ref refs/sonata/leftovers/<work_item_id> <commit>`, and records the ref
   on the row at once. When the copy's own index holds staged work that differs
   from both HEAD and the saved files (a file staged and then changed again on
   disk, say), the index is saved too, as `git stash` keeps it. The engine copies
   the index (`git rev-parse --git-path index`) to `<task folder>/staged.index`,
   since `write-tree` may rewrite the index it reads, writes it with `write-tree`,
   commits that tree with `commit-tree -p HEAD -m "Sonata: staged work of <title>"`
   and the same identity, and makes it the leftovers commit's second parent
   (`commit-tree -p HEAD -p <staged commit>`). The leftovers commit's first parent
   and tree stay as above: `<ref>:<file>` is the file on disk, `<ref>^2:<file>`
   the staged one. An index that can't be written, with unmerged files from a
   stopped merge, say, is an error (step 5), so the copy stays. These commands run
   in the copy with `GIT_CEILING_DIRECTORIES=<task folder>`, so Git never finds a
   repository around Sonata's folders. Ignored files such as `node_modules` and
   build output are not saved.
3. `git worktree remove --force <path>` (120 s), then remove
   `<data_dir>/deliveries/<project>/<id>`. A copy whose folder is gone while Git
   still lists it is logged and let go; Git's own clean-up drops the record. A copy
   whose folder is there but that Git no longer lists is an error: its work can't
   be saved, so it stays. So does a copy in which a submodule or another
   repository holds work (step 0).
4. If no leftovers were saved and the branch (under `sonata/`) still points at
   `base_sha`, so nothing was committed on it, it is deleted with
   `git update-ref -d refs/heads/<branch> <base_sha>`, unless another worktree
   has it checked out (`git worktree list --porcelain`). Otherwise the branch is
   kept.
5. The row becomes `removed`, with `removed_at`. On error the row stays `ready`,
   `error` is set, the problem is logged, and the next pass retries. One row's
   error does not stop the others. Meanwhile the delivery's Overview card says
   Sonata kept the copy, with the error and the copy's folder under Details
   (`CopyState::Kept`), not that it is removing it.

`tidy_copies` runs at the end of `reconcile_work_items`
(`engine/work_items.rs:104-149`, which runs after every result and task change),
after `archive_work_item`, `cancel_work_item` and `remove_session` (which does not
reconcile), after the start of a cancelled task's session is over, and at startup
through `recover`. Its query usually returns no rows, and then it runs no Git at
all.

**Startup recovery** (from `recover`, before `reconcile_work_items`): each row
left in `creating` by an earlier run (created before this engine started, so a
start racing the recovery keeps its claim) gets the same row check. Its worktree
is unregistered only if Git lists it, its task folder is removed, its branch is
deleted as in step 4 of **Remove**, and the row is deleted. Its task is still pending, so the
next start makes a new copy. A row that can't be undone becomes `failed`, so the
task's next start fails with the reason instead of waiting forever. Then
`reconcile_work_items` runs `tidy_copies`.

**Archive and restore.** Archiving a project is refused while runs or
orchestrations are active (`store/projects.rs:176-190`). Copies only exist while
tasks run, so archive and restore need nothing extra. Archiving or restoring a
finished task (`engine/work_items.rs:7-13`) changes nothing: its copy is already
gone.

**Settings changes.** Running tasks keep their copy and their row's repository
and base. New tasks use the new settings. Separate copies decide only when a
delivery starts, both ways. Turning them off affects only tasks that start
afterwards: a delivery whose copy is `ready` keeps working in it, the engine keeps
reading it for its checks (approved files on disk, the receipt's candidate,
proofs, the programs bots left running; `ready_copy` asks only for the `ready`
row, not for the setting), and `tidy_copies` removes it once the delivery is over,
as before. Turning them on affects only tasks that start afterwards too: a
delivery that started without a copy has no row, and keeps working in the user's
repository until it is over. Its later steps, chats and parts are still told the
repository (`root_brief` names it for a delivery with no row, whatever the
setting), and its parts still run one at a time, since they share that checkout.
Nothing makes it a copy from the base mid-delivery, which would leave the bots'
work in the user's checkout behind: its root task has started, and only a waiting
task starts. A workflow that proves a defect needs a copy to prove it in, so with
separate copies off a new delivery of it is refused, and one made earlier that
starts afterwards without a `ready` copy fails, with `deliveryProofNeedsCopies`;
inside a delivery that started without a copy it is refused whatever the setting,
with `deliveryProofStartedWithoutCopy` (delivery-routes.md §3.18).

**What the engine does to the user's repository** (the only writes):

| Write | When |
|---|---|
| `.git/worktrees/<name>` metadata | `worktree add` / `worktree remove` of its own copies |
| `refs/heads/sonata/*` | created per delivery; deleted only when empty, compare-and-delete |
| `refs/sonata/leftovers/*` and their objects | uncommitted work at removal, with staged work as a second parent when it differs; never deleted |

It never runs `checkout`, `reset`, `clean`, `stash` or `commit` in the user's
checkout. It never runs `git worktree prune`, which would also drop the
bookkeeping of the user's *own* worktrees whose folders are missing, for example on
an unplugged drive. It deletes folders only if they are registered in
`delivery_workspaces` and inside `<data_dir>/deliveries` (checked with
`folder_inside`, `engine.rs:249-254`).

**Git helper** (new `engine/git.rs`). This is a synchronous `std::process::Command`
with a timeout: it polls `try_wait` and kills on timeout. The timeout is 120 s for
`worktree add`, `worktree remove` and the leftovers' `add -A`, which read or delete
the whole tree, and 30 s for anything else. A caller may add environment variables
(`command_with`), set before the helper's own, or settings for one command alone
(`configured`, and the push's own), each as `-c <key>=<value>`, an empty value
kept as empty; an error names the command without them. Every call passes
`-c core.fsmonitor=false -c core.hooksPath=/dev/null` and sets
`GIT_TERMINAL_PROMPT=0`, `LC_ALL=C`, and the PATH from §2.5. Hooks are off so the
engine never runs repository scripts. The bots' own commits still run hooks. One
exception since Phase 4: the push that publishes a delivery (`git::push`, run by
`run_push`) keeps hooks on, so the repository's `pre-push` hook checks it as it
checks the user's own push; it may take 600 s, and on timeout its whole process
group is killed, the hook and what it started too ([compounding.md](compounding.md)
§2.5, §8 Q9). `ls-remote` reaches the remote and may take 60 s; like the push,
it gets back the remote's own proxy settings, which Git drops for an address. The
existing async read-only helper for the Overview (`engine/development.rs:63-71`)
stays as it is. The helper is synchronous because `start_work_item` and
`reconcile_work_items` are synchronous. Callers run inside tokio
(`engine/work_items.rs:439` spawns) and already do blocking file copies (up to
100 MB, `attachments.rs:7`). §3.10 covers the cost.

### 3.4 Telling bots where to work

Bots keep their own folder as working directory (`LaunchSpec.cwd`, `engine.rs:747`).
That is where their instruction files live. The bundled checkout paragraph
already tells every bot: "When task instructions name a dedicated worktree, use
that path instead and keep the original checkout unchanged."
(`bundled.rs:43-47`). Claude and Codex bots run with permission bypass
(`provider.rs:104`, `:255`), so they can work in the copy.

The engine adds one section, `prompts::code_section(&CodeBrief, bot_id)`, for the
bot it goes to:

```
Code:
Work in the copy of the code at `<path>`, on branch `<branch>` (from `<base_branch>`).
Commit your changes there and do not push: the user decides when this branch is pushed, once the deliveries on it are done. Leave `<repository>` as it is: the user works in it.
Put logs, screenshots and other evidence in `<evidence>`, never inside the copy: the copy must stay clean for Sonata's checks and for the next step.
Programs @<handle> left running in the copy: “<program>”, “<program>”. Sonata stops them before it removes the copy.
Tests: `<test command>`
The setup check's bot, @<its handle>, reported these already failing: “<its reason, without its quote marks>”.
<what the setup check found about browser testing, for this bot>
Never use the user's own browser, screen or apps, for example through a computer-use or desktop-control tool: the user is working on them. Where browser testing works, a browser tool that opens its own browser is fine.
To stop a program you started, use its process id or the port it listens on, never a name or pattern (for example `pkill -f` or `killall`): that can stop the user's own programs.
Test environment: <test environment>
```

For a delivery without a copy (it started with separate copies off, whatever
they are set to now), the first two lines become "The code is in
`<repository>`. New work starts from branch `<base_branch>`." A part of a larger
delivery in a copy names the commit it started from in place of `<base_branch>`,
followed by a line saying it is one part of a larger change
([delivery-routes.md](delivery-routes.md) §3.7). The line on the programs left
running is there only in a copy, when the bot of the step that just ended left
programs running in it: the engine lists them as that step ends, by the bot's
Herdr pane (`HERDR_PANE_ID`) and this app's `SBOT_SOCKET`, stops none, and tells
that step's chat `system.bot_programs_running` (`bot`, `names`). The names are
the bots' words, quoted as on removal. Lines whose value is
empty are left out. The line on the tests that already fail follows the tests line
only when the latest setup check, over and for the current settings, had its bot
report `tests` as `failed` with a reason; every bot gets it
([delivery-routes.md](delivery-routes.md) §3.17). The reason is that bot's words,
so the line names it and drops the reason's own quote marks, which could otherwise
close the quotes. The browser testing line is in
[delivery-routes.md](delivery-routes.md) §3.10: only the bot that ran the setup
check is told browser testing works; the others are told "You can't use a browser
here. If the change needs one, say so in your result.", which names no bot. The
line on the user's own browser, screen and apps is in every section, for every
bot, and so is the line after it, on stopping programs. In the fifth live trial
([live-trial.md](live-trial.md), findings, fifth run, 2) Claude bots stopped the
servers they had started with `pkill -f "node server.js"` and `pkill -f "npm
start"`, which stop any such program on the machine, the user's own too. A
process id, or the port the bot's own server listens on, reaches only what the
bot started. Sonata still stops what a bot leaves running in a copy when it
removes the copy (`engine/processes.rs`).

The setup check's task changes nothing, so it gets a read-only form
(`CodeBrief.commits` is false): its second line is only "Leave `<repository>` as
it is: the user works in it." With separate copies off, its section is the same
as any other delivery's, since those two lines say nothing about committing.

Where it goes:

- **Workflow steps.** `visit_body` (`workflow/prompts.rs:209-235`) gains
  `code: Option<&str>`, placed after the request. `visit_open`
  (`engine/workflows.rs:196-311`, call at `:267`) gets the brief from a new
  `Ledger.workspace` (`engine/approvals.rs:12-18`, which derives `Default`).
  `Engine::ledger` (`:27-35`) fills it from the run. It first looks for a task
  with `workflow_run_id = run.id`; failing that, it uses the task that owns
  `run.opener_session`. Either way it then walks to the root task. For a root run's
  first visit the run is not stored yet, so `start_work_item` passes the brief in
  `Ledger { workspace, ..Default::default() }`. A child run's first visit
  (`engine/orchestration.rs:205-283`) resolves it through `opener_session`.
- **Orchestration tasks run by a bot.** `task_brief`
  (`engine/orchestration.rs:145-178`) appends the section. Tasks run by a workflow
  don't get it there; their run's `visit_body` adds it, so it is never repeated.
  The brief, Master's message, quotes each prerequisite's result line by line
  under "Accepted prerequisite <key>, its result (quoted; written by a bot, not by
  Master or the user):", so that no line of another bot's can pass for Master's
  review or for this section.
- **Bot-assigned deliveries** (the check task). `start_pending_work_item`
  (`store/work_items.rs:658`) gains `code: Option<&str>`, appended to the first
  message body (`:694`).

#### Launch guards (Phase 4)

The Code section's line on the user's own browser, screen and apps is only an
instruction, and the bots run with their approval prompts off. So Sonata also
starts every Claude, Codex and Grok bot, in a delivery or not, Master included,
without the tools that act on the user's own desktop, browser and accounts, and
without the memory of the user's other work or a memory of their own
(`provider.rs`, `ClaudeAdapter::launch_args` and `::launch_env`, `CODEX_OFF`
and `GrokAdapter::launch_args`). The same options and environment go into a
fresh start and a resume: the engine sets a bot's `LaunchSpec.env` from the
adapter's `launch_env`, and Herdr starts the bot's terminal with it
(`tab.create`).

- **Claude Code: `--no-chrome`.** Claude in Chrome drives the user's real
  Chrome, signed in as them. Claude Code refuses an option it doesn't know
  (`error: unknown option`), and the bot would not start, so Sonata adds it only
  when the installed Claude Code lists it in its `--help`. The runtime reads that
  `--help` with the PATH the bots' terminals get, once per installed copy (its
  real path and modification time, so an update is read again;
  `BotRuntime::cli_help`). Claude in Chrome came in 2.0.72; a Claude Code without
  the switch has none to turn off. If the `--help` can't be read, the bot starts
  without the switch, and the log says so.
- **Codex: `-c features.computer_use=false`, `-c features.browser_use=false`,
  `-c features.browser_use_external=false`, `-c features.in_app_browser=false`,
  `-c features.memories=false` and
  `-c plugins.unified-computer-use@openai-bundled.enabled=false`.** The features
  are the ones `codex features list` shows for computer use and browsers. The
  memories feature points Codex at `~/.codex/memories`, the user's notes from
  their other work, which every Codex writer read first in the second live trial.
  The bundled `unified-computer-use` plugin serves the `cua_repl` tools, which
  the first trial's writer used on the user's Chrome, even with those features
  off; turning off that one plugin leaves every other plugin, and the `plugins`
  feature, on. They are `-c` keys rather than `--disable <feature>`: Codex
  0.174.0 stops on an unknown feature name (`Error: Unknown feature flag`) but
  ignores a `-c` key it doesn't know, so an older or newer Codex still starts.
- **Grok: `--no-memory`.** Grok's cross-session memory brings what the user's
  own Grok sessions remembered into the bot's, and the bot's work into theirs,
  as Codex's memories did in the second live trial. As with `--no-chrome`, Sonata
  adds it only when the installed `grok --help` lists it, read the same way
  (`BotRuntime::cli_help`); Grok 1.0.104 lists it ("Disable cross-session memory
  for this process").
- **Claude Code: `ENABLE_CLAUDEAI_MCP_SERVERS=false` and
  `"disableClaudeAiConnectors":true`.** The product owner's answer: no claude.ai
  connectors. They are the servers Claude Code fetches from the user's claude.ai
  account (Gmail, Slack, Atlassian...), and they act as the user. Claude Code's
  docs (environment variables; MCP, "Disable claude.ai connectors") say either
  switch stops Claude Code from fetching them; both act only on those
  connectors, not on the servers in the user's own configuration. The variable
  goes into the bot's environment (`ClaudeAdapter::launch_env`), the setting
  into the `--settings` JSON Sonata already passes. There are two because an
  `env` block in the user's own Claude settings could override the variable
  (Claude Code writes those values over the ones it inherited), while the
  setting's `true` wins from any settings source, managed settings included.
  Neither is gated on `--help`: a Claude Code that doesn't know the variable
  ignores it. The docs don't say how a Claude Code older than the setting treats
  the unknown key in `--settings`; that is untested.
- **Claude Code: `CLAUDE_CODE_DISABLE_AUTO_MEMORY=1` and
  `"autoMemoryEnabled":false`.** Claude Code's automatic memory keeps a bot's
  own notes for its later sessions, in a folder keyed by the bot's folder
  (`~/.claude/projects/<its folder>/memory/`). In the fifth live trial the setup
  check's `dev-qa` wrote a note there, and a fresh `dev-qa` session for another
  task read it and added its own (`live-trial.md`, fifth run, finding 1). In
  the app a bot's notes would reach its later tasks without the PM keeping them;
  Sonata's lessons, which the PM keeps, are for that (`engine/lessons.rs`). It
  is Claude's match for Codex's `features.memories=false` and Grok's
  `--no-memory`. It applies to every Claude bot Sonata starts, chat bots too;
  the product owner confirmed that ("Sonata has its own memory"). As with the
  connectors, the variable goes into the bot's
  environment and the setting into the `--settings` JSON. In Claude Code
  2.1.337 (read in its binary), the variable set to `1`, `true`, `yes` or `on`
  turns automatic memory off before any setting is read, and set to `0`,
  `false`, `no` or `off` turns it on whatever the settings say. Otherwise the
  settings' `autoMemoryEnabled` decides, and `--settings` outranks the user's,
  project and local settings (managed settings outrank it). So the setting backs
  the variable up only while the variable is neither true nor false: an `env`
  block in the user's own settings that set it to `0` could turn memory back
  on. Neither is gated on `--help`.

The MCP servers the user added can't be turned off safely. For Codex,
`-c mcp_servers.<name>.enabled=false` for a server the user hasn't configured
stops Codex (`failed to load bootstrap configuration`). Claude Code's
`--strict-mcp-config` would also drop the servers a bot needs (Playwright, which
`dev-qa` used). The ChatGPT app, for example, adds a `node_repl` server to
Codex's configuration that offers browser and computer use. Codex still names it
in its instructions, though its tools were not among those the trials' Codex
sessions were offered. So the setup check names them instead, as a notice under
its items that is never a problem: "Bots can also use these tools from your own
setup: node_repl (Codex)" (`deliverySetup.mcpServers`).

They stay on by choice, not only because they can't be turned off. The product
owner's answer after the fifth live trial: "If the user has configured MCP
servers and asks us to use them, we should." A request that names one of the
user's tools, such as their issue tracker, can have a bot use it. There is no
admin switch to start bots without them (`compounding.md` §8, Q13). The
claude.ai connectors are a separate answer and stay off (above).

- **Whose.** The servers of the CLIs the delivery bots run on: the bots of the
  roles and of the ticked workflows' steps. The check records them with its
  other findings (`DeliveryProbe.mcp_servers`, `SetupCheck.mcp_servers`), so
  they show until the next check.
- **Claude Code: the top-level `mcpServers` of `~/.claude.json`,** the servers
  the user added for every folder (`claude mcp add --scope user`). Not
  `claude mcp list`: it connects to every server to report its health, so it
  starts the user's server commands, takes as long as the slowest server, and
  prints commands and addresses that can hold secrets. A folder's own servers
  (under `projects`, or in a `.mcp.json`) are left out: a bot starts in its own
  folder. The claude.ai connectors are left out too: the bots start without
  them, and the notice names only what the bots can use.
- **Codex: the `[mcp_servers.<name>]` tables of `~/.codex/config.toml`,** read
  with a TOML parser, without those set `enabled = false`.
- **Names only** (`user_mcp.rs`). A server's command, arguments, environment,
  address and headers can hold secrets: they are skipped as the file is parsed,
  never kept, logged or shown. A parser's error isn't logged either, since it
  can quote the file. A missing or unreadable file names no server and fails
  nothing.
- **Where.** The app tells the engine the user's home folder at startup
  (`Engine::set_mcp_configs`); until then the check reads nothing, so tests read
  fixture files only.

Not covered:

- MCP servers the setup check doesn't name: Claude Code's plugin servers and
  managed servers, the configuration of a `CLAUDE_CONFIG_DIR` or `CODEX_HOME`
  set elsewhere, and Grok's and OpenCode's servers.
- Codex's other bundled plugins (`browser`, `chrome`, `computer-use`) stay on;
  they add skills, and their tools come from the features and servers above.
- If OpenAI renames the `unified-computer-use` plugin, its `-c` key is ignored
  and `cua_repl` comes back. The Code section's line still applies.
- Claude Code's own computer use, an MCP server the user turns on in `/mcp`, has
  no per-session switch in 2.1.337's `--help`.
- A shell command can still open apps or a browser: the bots run commands without
  asking. Only the instruction line covers that.

### 3.5 The main-checkout guard: dropped

The roadmap offers a cheap guard (HEAD and branch of the main checkout unchanged)
or no guard once the engine manages the copies. **Phase 2 drops the guard.**

- The copy is what isolates the work. The engine never writes to the user's
  checkout (§3.3), and bots are told to leave it alone (§3.4).
- Any guard on the main checkout punishes the user for working in it, which is the
  P5 problem itself. A cheap HEAD/branch guard would still stop a delivery
  whenever the developer commits or switches branch.
- No guard can tell the user's edits from a bot's. The risk that a bot edits the
  main checkout already exists for every task outside a delivery.

The coordinator's full-checkout baseline goes too (§6): `identity()` re-hashes every
tracked file at every step (`coordinator.py:90-106`, check at `:330`).

### 3.6 Approved files on disk (Phase 1 Q3)

Phase 1's check 5 notices when a step *hands in* a new version of an approved file,
matched by file name (`workflow/gates.rs`, `stale`). Phase 2 also notices changes
made in the delivery copy that nobody handed in, and files deleted from it.

1. **Recording where a file came from.** `prepare_evidence` (`engine/evidence.rs`)
   already canonicalizes the source paths. When the session's root task has a
   `ready` copy (whatever separate copies are set to now) and a source lies inside
   the copy's canonical path (and not under `.git`), the snapshot attachment gets
   `repo_path` = the relative path with `/` separators (`delivery::repo_path`).
   Approvals copy result attachments (`approval_then`, `deliverables_of` in
   `engine/approvals.rs`), so `workflow_approvals.artifacts` keeps `repo_path`, and
   so does an approval asked again.
2. **Matching.** `gates::same_file(a, b)` compares `repo_path` when both attachments
   have one, and otherwise the name. `stale()` uses it in place of `name ==`, and so
   does the approval view's `changed`. As a result, two approved `mod.rs` files in
   different folders no longer stand for each other.
3. **Reading the disk.** `Engine::on_disk(run, approvals, handed_in) ->
   Result<Vec<Attachment>>` (`engine/approvals.rs`) reads, once each, every place
   (`repo_path`) the standing approvals' artifacts name, at `<copy>/<repo_path>`:
   - the version of the last file `handed_in` has from that place, or, when
     nothing was handed in from there, a version some standing approval or one of
     `handed_in` has: skipped, so a file a step just handed in is not snapshotted
     twice. The place comes first: when the copy no longer holds the version
     handed in from there (say the user approved a newer one a bot wrote
     meanwhile), the copy's version is snapshotted so it comes last; otherwise the
     older handed-in version would outdate that approval;
   - another version: snapshotted, from the open file, into a new
     `result-evidence/<ulid>/<n>/<name>` and returned with its `repo_path`;
   - missing, no longer a regular file, reached through a link, unreadable, or over
     the 100 MB snapshot limit: returned as a **tombstone**,
     `Attachment { sha256: None, path: "", name, repo_path: Some(..) }`.

   **Bots write freely in the copy, so the engine never follows a link there**
   (`delivery::in_copy`, `delivery::open_in_copy`):
   - A `repo_path` must be plain names joined by `/`: no absolute path, `..`, `.`,
     empty part, or `.git` part (any case). Anything else is ignored: not read, and
     no tombstone.
   - Each part of `<copy>/<repo_path>` is checked with `symlink_metadata`; a link
     anywhere, or a last part that is not a regular file, is a tombstone. The file
     opened must be the inode checked (device and inode compared after opening), and
     its canonical path must lie inside the copy's. Otherwise a bot could swap an
     approved file for a link to, say, `~/.ssh/id_rsa`, and the engine would
     snapshot the secret, show it and hand it on.
   - Only the copy `delivery_copy` names for the run's root is read, only while that
     row is `ready`, only when `copy_folders` (T4b) accepts the row, and only when
     the copy's folder is a real folder. A tampered row reads nothing.
4. **Plugging into check 5.** The on-disk list is appended to `files` after the
   handed-in deliverables, so the version on disk wins for the same file. That
   happens wherever the pipeline enters with files: the step result
   (`Gate::Result`, `run_then` in `engine/workflows.rs`), the approved answer to an
   approval (`after_answer` in `engine/approvals.rs`: `Gate::Fresh` for a
   re-approval; for a first approval, `Gate::Result` with the disk's list alone,
   read once the approval just made stands, so a file a bot changed or deleted
   while the user looked is asked again, `resume_to` = the approved arrow's
   target, before the run opens that target or finishes), Continue anyway
   (`Gate::Fresh`, `continue_anyway` in `engine/gates.rs`), and the answer to a
   step's question (`after_decision` in `engine/decisions.rs`, through
   `gates::answered`). Check again enters with `Gate::Target`, which carries no
   files and runs only the target check. An approval asked at the step the result
   goes to asks about the result's own files, as before; the disk feeds check 5
   only. In `stale()`, `newer` also accepts tombstones, and the artifacts of the
   approval asked again leave them out. `changed` still names them, and
   `outdated_by` records `sha256: null`. The approval view lists them in `removed`
   (§5.3): the files the replaced approval has that the new one lacks.

When it runs: at every result and every resume of a run whose root task has a
`ready` copy. That costs one hash per approved place. It does not run for a
delivery that started with separate copies off, because tasks then share one folder
and would cause false alarms (Phase 1 Q3); when the run is not part of a delivery;
or when the root has no `ready` copy. Turning separate copies off while a delivery
works in its copy does not stop the check for it. A removed copy, which happens
only once the run has finished, means "don't check the disk", never "the file was
deleted". Snapshots that nothing ends up referencing are reclaimed by §3.7. Because
a run's last result also passes check 5, a run still never finishes on a stale
approval.

### 3.7 Evidence ownership and cleanup (E5)

**Who owns a snapshot.** A snapshot folder, `result-evidence/<ulid>`
(`engine/evidence.rs:42`) or `task-inputs/<project>/<work_item_id>`
(`engine/work_items.rs:265`), belongs to the records that name a path inside it.
One constant, `EVIDENCE_DOCUMENTS`, lists every JSON column that can hold such a
path:

| Column | Holds |
|---|---|
| `messages.attachments`, `messages.receipts` | results, approval requests, receipt bindings |
| `work_item_pending_results.files`, `.receipts` | held results |
| `orchestrations.data` | final files and receipts (`final_files`, `final_receipts`), tasks saved before the work_items migration |
| `work_items.execution` | task input files, collected tasks and their attachments (results after §3.8) |
| `workflow_runs.request_files` | run inputs |
| `workflow_approvals.artifacts` | what the user approved |

`result_evidence_referenced` (`store/work_items.rs:333-351`) uses the same list.
Today it misses `work_items.execution`, which §3.8 needs.

**Sweep** (`Engine::sweep_evidence`, new). `build_engine` calls it before it
returns (`app/src-tauri/src/main.rs:1045-1093`), so it runs before the bridge
starts serving (`:1209-1212`) and before `recover`. No bot can be handing in a
result at that moment. This is the race that `receipt-contract.md:99-100` deferred
garbage collection for.

- **Candidates:** folders under `result-evidence/` whose name is a ULID older than
  this engine's `instance_id` (`engine.rs:324`); and `task-inputs/<project>/<id>`
  folders whose `work_items` row no longer exists. A name must be a ULID exactly as
  the engine writes it; anything else, files and links are never candidates. The
  `task-inputs` id must also be older than the `instance_id`, so nothing this
  engine snapshots, even if the sweep ran late, is ever a candidate.
- **Grace period:** a candidate is removed only when its ULID timestamp, the work
  item id's for `task-inputs`, is more than seven days old (`EVIDENCE_GRACE`,
  `engine/evidence.rs`) by the engine's clock. This is a margin against a column
  missing from `EVIDENCE_DOCUMENTS` and against clock or instance-id surprises.
- **Referenced:** every ULID that follows `/result-evidence/` in any text value of
  any column in `EVIDENCE_DOCUMENTS`, across all projects (archived ones included),
  read with `json_tree` in one read transaction into one set. A `task-inputs` folder
  counts as referenced if its path segment `/task-inputs/<project>/<id>/` appears
  anywhere. Matching on the segment, not the full prefix, keeps everything when the
  data folder has moved or is reached through `/private/var` on macOS. The match
  ignores case, as macOS does, and does not need a `/` before the folder name, so a
  relative path also counts.
- Unreferenced candidates are removed with `remove_dir_all`, which does not follow
  links, and only after a check that each one is a real folder inside
  `result-evidence/` or `task-inputs/` (`folder_inside`). If `result-evidence/`,
  `task-inputs/` or a project folder in it is itself a link, perhaps to another
  data folder's snapshots, nothing under it is swept. The engine logs how many
  folders and bytes it removed. On any database or read error it deletes nothing:
  it reads the database and every folder before it removes anything.

**What makes a snapshot unreferenced.** Removing a chat (`store.rs:2072-2124`,
`DELETE FROM messages` at `:2103`), deleting a bot (`store.rs:2046-2070`), deleting
a temporary task (`store/work_items.rs:709`), replacing waiting orchestration tasks
(`store/orchestration.rs:412-426`), a dropped held result, and the replay race
below. Sonata has no deletion of projects or tasks, only archiving
(`store/projects.rs:176-190`, `store/work_items.rs:391-446`). Archived records still
reference their snapshots, so the sweep keeps them.

**Replay orphans.** `start_orchestration` and `update_orchestration` check for a
replay before they prepare snapshots (`engine/orchestration.rs:65-71`, `:125-128`).
Orphans therefore come only from two identical calls racing past that check. The
store then returns the existing run (`store/orchestration.rs:362-364`, `:407-409`),
and the engine still marks the new snapshots as kept (`:99-101`, `:135-137`). The
fix: `create_orchestration` and `update_orchestration` also return whether they
created anything, and the engine keeps the snapshots only then. Otherwise
`PreparedEvidence::drop` removes them (`engine/evidence.rs:11-17`).

**Never deleted:**
- the user's repository and checkout, except the writes listed in §3.3;
- branches with commits beyond their base, and `refs/sonata/leftovers/*`;
- any snapshot that a record in `EVIDENCE_DOCUMENTS` names, which covers every
  approval's artifacts, every receipt's bound files and archived history;
- bots' inbox copies (removed with their chat, `engine/deleting.rs:114-165`);
- anything outside `result-evidence/`, `task-inputs/` and `deliveries/`.

Receipts carried forward into later messages (`store.rs:2273-2278`) grow only the
database's JSON. No files are copied. This is out of scope.

### 3.8 Prerequisite handoff from engine snapshots (E6)

How a result reaches the next task today:

1. A child task's result is snapshotted (`engine/asking.rs:97`) and posted to the
   parent bot (`:264-273`).
2. `post_from_bot` copies the files into the parent bot's inbox and stores those
   *inbox copies* on the message (`engine/messaging.rs:370-392`).
3. `collect` sets `task.attachments` from that message (`store/orchestration.rs:207`).
4. `task_brief` hands those paths to the dependent task
   (`engine/orchestration.rs:172`).

The parent bot can edit its inbox copy. Worse, when the result carries no receipt,
nothing references the engine snapshot and it is deleted after posting
(`engine/evidence.rs:19-26` with `store/work_items.rs:333-351`). That breaks
`receipt-contract.md:86-89`: "A later edit or deletion of the source file must not
affect a held result, parent review, prerequisite handoff…".

The fix:

- `PostKind::Result` (`engine/messaging.rs:51`) gains `evidence: Vec<Attachment>`,
  the snapshot attachments. `bridge_result_inner` passes its `files`
  (`engine/asking.rs:271`). `Store::insert_result` (`store.rs:2263`) and
  `result_conn` (`store/orchestration.rs:184`) pass them through. `collect` sets
  `task.attachments` to them when they are not empty, and to the message's
  attachments otherwise.
- The collected task in `work_items.execution`, added to `EVIDENCE_DOCUMENTS`
  (§3.7), names the snapshot, so `retain_referenced` (`engine/asking.rs:109`) now
  keeps it.
- The parent still reviews its inbox copy, as today. The dependent task gets the
  engine's copy.
- **Tasks collected before this change** still hold inbox paths. `task_brief`
  returns a `Result` and checks each prerequisite file's current hash against
  `sha256`. On a mismatch or a missing file, dispatch fails through
  `fail_orchestration_dispatch` (`store/orchestration.rs:548-567`): "A file from
  prerequisite {key} changed after it was accepted: {name}."

### 3.9 No unwrap under the database lock (E7)

`finish_orchestration` takes the connection lock (`store/orchestration.rs:579`) and
then calls `run.final_message_id.as_deref().unwrap()` (`:585`). A completed run
with no final message would panic and poison the lock for the whole app. The
replay branch becomes
`if let (Status::Completed, Some(id)) = (&run.status, run.final_message_id.as_deref())`.
Without an id it falls through to `require_active` (`:593`), which refuses as for
any finished run. Phase 2 deals with no other E7 item (§7).

### 3.10 Risks and how to test them

| Risk | Mitigation | Test |
|---|---|---|
| Engine Git writes to the user's repository | the writes in §3.3 only; compare-and-delete; no prune | real temp repos: main checkout's `HEAD`, `git status --porcelain=v2`, index hash and file hashes are identical before and after a full delivery |
| Lost uncommitted work | leftovers ref before `remove --force`, staged work as its second parent; a copy is kept when a submodule in it holds changes or commits no remote has, or another repository in it, not in an ignored folder, holds changes or such commits | dirty copy → `git show refs/sonata/leftovers/<id>:file` has the bytes; staged and changed again → `<ref>^2:file` has the staged bytes; dirty submodule, a submodule commit committed on the copy's branch or on a branch of the submodule's own → copy kept; a `git init` repository with a commit, a clone with a changed file → copy kept; a clean submodule at the base's commit, a clean clone, a repository in an ignored folder → copy removed |
| Deleting outside our folders | `folder_inside` + registered rows | a tampered row path → refused, folder intact |
| Blocking a tokio worker on a big checkout | 120 s cap; it only happens once per delivery start | measured in the manual run; switch to an async prepare if trials show it is slow |
| macOS GUI PATH; Git missing; Xcode's `/usr/bin/git` stub opening an install dialog | `set_command_path`; Git runs only for projects with saved settings; the check reports `deliveryGitMissing` | unit test of path handling; manual run with an empty PATH |
| Spaces in `~/Library/Application Support` | the check's test run would expose tools that break | manual run on macOS (§9, Q1) |
| `/var` vs `/private/var`, symlinked repos | canonical paths stored; segment matching in the sweep | tests under the temp dir on macOS CI |
| Git LFS, submodules, ignored files (`.env`, `node_modules`) missing in the copy | `GIT_TERMINAL_PROMPT=0` fails fast; the test environment text tells bots what to set up; Sonata never copies secrets | check task in a repo with a submodule (manual) |
| Hooks in `worktree add` | `core.hooksPath=/dev/null` for engine commands | repo with a failing post-checkout hook still gets a copy |
| Migration | additive, `IF NOT EXISTS`, no backup | "no backup file" test; rewound DB already has the tables |
| Sweep deletes something needed | candidates must be older than the instance and than a 7-day grace period; ULID names only; segment match; links never followed; nothing deleted on a DB or read error | one test per `EVIDENCE_DOCUMENTS` column; moved data folder keeps all |

CI runs the Rust tests on macOS and Linux (`.github/workflows/checks.yml`), and
the Git tests use the system `git` on both.

## 4. Validation rules and messages

### 4.1 Save (`Refusal`, `refusal.rs`; UI key `errors.<code>`)

| Code | Rule | English text |
|---|---|---|
| `deliveryGitMissing` | `git --version` fails or is older than 2.17 | Sonata can't run Git. Install Git 2.17 or newer, then try again. |
| `deliveryRepositoryNotGit` {path} | not absolute, missing, or not `git rev-parse --show-toplevel` | {{path}} is not the top folder of a Git repository. Choose the folder that holds the project's code. |
| `deliveryRepositoryInsideSonata` | the folder is inside the data folder or the bots folder, or contains either | Choose the project's own folder. It can't be inside Sonata's folders or contain them. |
| `deliveryBaseBranchUnknown` {branch} | `refs/heads/<branch>` missing or name invalid | The repository has no branch {{branch}}. Choose the branch new work starts from. |
| `deliveryWorkflowOwnCopy` {workflow} | a step bot of the workflow has the `dev-delivery` skill (§6) | {{workflow}} prepares its own copy of the code. Leave it unticked. |
| `deliveryTestCommandLines` | the test command has a line break | Write the test command on one line. |
| `deliveryRoleMissing` | a role names a bot that is not in this project | A bot chosen in Delivery setup is no longer in this project. Choose another. |
| `deliveryRoleVendorUnknown` {bot} | `gates::vendor` (`workflow/gates.rs:51-61`) is None for a bot in a pair; advice only since 2026-12-07 | Sonata can't tell which AI company @{{bot}} uses, so it can't tell whether its checks come from another company. Deliveries run either way. To name it, choose a Claude, Codex or Grok tool, or write the model as company/model, for example anthropic/claude-sonnet-4-5. |
| `deliveryReviewerSameVendor` {vendor} | writer and reviewer at one company; advice only since 2026-12-07 | The bot that reviews the code uses {{vendor}}, like the bot that writes it. Deliveries run either way; a reviewer from another AI company catches more mistakes. To change it, choose another tool or bot for Reviews the code. |
| `deliveryTesterSameVendor` {vendor} | writer and tester at one company; advice only since 2026-12-07 | The bot that tests the result uses {{vendor}}, like the bot that writes the code. Deliveries run either way; a tester from another AI company catches more mistakes. To change it, choose another tool or bot for Tests the result. |
| `deliveryRemoteUnknown` {remote} | `git remote get-url <remote>` fails | The repository has no remote {{remote}}. |
| `deliveryRemoteUnsupported` {remote} | not exactly one https/ssh push URL | Sonata can't tell where {{remote}} sends changes. It needs one https or ssh address. |
| `deliveryTargetRequired` | publication on, target empty or not a valid branch name | Name the branch pull requests go into. |

Unknown workflow ids reuse `workflowNotFound`. Saving an archived project reuses
`projectArchived`. Pairs are checked only when both of their roles are set. Roles
are optional in Phase 2, and the reviewer and tester may share a company.
`deliveryRoleMissing`, `deliveryRoleVendorUnknown`, the two same-company codes and
`deliveryWorkflowOwnCopy` also appear in `DeliveryView.problems` when a later edit
breaks them.

2026-12-07: `deliveryRoleVendorUnknown` and the two same-company codes are advice
(workflow-gates.md §3.4). Delivery setup saves with them (since 2.0.1), shows them
by the job they concern, and no task or run stops on them. The texts above are
their current wording; until then they said the bots "must use a different AI
company".

### 4.2 Starting tasks and checking

- `deliveryCopyFailed` {error}: "Sonata could not prepare a copy of the code for
  this task: {{error}}". The task fails with this text
  (`engine/work_items.rs:132-136`).
- `deliveryNotSet`: "Save the Delivery setup before checking it."
- `deliveryCheckRunning`: "The setup check is still running."
- `deliveryCheckNoBot`: "Choose a bot that writes or tests the code before
  checking the tests or the browser."
- Orchestration dispatch, English only (§3.8): "A file from prerequisite {key}
  changed after it was accepted: {name}."

### 4.3 Check results

These are not refusals. Each `CheckItem` has a fixed name with a UI label (§5.4).
Its `detail` is Git's or the bot's own text, shown as is under the label. Its
`problems` use the refusal codes of §4.1 and their texts.

## 5. UI

PM language throughout: "copy of the code", "branch", "test", "AI company". "Branch"
appears only on the Delivery setup screen.

### 5.1 Delivery setup screen (new `app/src/components/DeliverySetup.tsx`)

The way in is a **Delivery setup** button on each project row in *Manage projects*
(`app/src/components/ProjectsView.tsx:45-47`), next to Edit and Archive. Sonata has
no user roles. Putting the screen there, away from the board, task form and
Overview, is the closest thing to "admin only". The screen says who it is for:
"For whoever looks after the project's code. Set it up once."

Sections, top to bottom:

1. **Code**: the folder (a directory picker with `@tauri-apps/plugin-dialog`, as
   `ConnectDelivery.tsx` does; it starts at the project folder), **Start new work
   from branch**, and **Give each task its own copy of the code** (on by default)
   with its hint.
2. **Workflows that change code**: a checkbox per project workflow.
3. **Tests**: test command, test environment (textarea), **Tasks may need
   browser testing**, and **Tasks may skip the review of small changes** (off by
   default; compounding.md §2.3) with its hint "The writer's own test run then
   stands in for the review." When it is on, the task form offers "Review: No
   review" for a workflow whose review a task may skip.
4. **Bots**: three selects (writes the code, reviews the code, tests the result).
   Each option shows the bot's AI company (`vendorOf`/`vendorName`,
   `app/src/workflows.ts:69-92`). Same-company and unknown-company problems show
   inline as you choose, mirroring §4.1. The engine has the final say.
   (2026-12-07: each job also shows its bot's coding tool, model and AI company.
   Tool and model can be changed there and are saved to that bot with Save;
   changing the tool resets the model to the tool's default. Each job lists the
   steps it does, and a collapsible "Steps by workflow" list shows every step
   with its bot, company and model and marks the steps with advice. The company
   problems are advice, shown by the job and the step they concern.)
   (2026-12-09: each job also has an **Effort** select, between the model and
   the company: **Default** first, then the levels its tool's CLI takes,
   `EFFORT_LEVELS` in `provider.rs`, which the app's `botForm.ts` copies and a
   test keeps equal. OpenCode has no effort setting, so its job shows none.
   Default saves no effort: the CLI starts without a switch and follows its own
   settings on this computer, such as `model_reasoning_effort` in
   `~/.codex/config.toml` or `effortLevel` in `~/.claude/settings.json`; the hint
   above the jobs says so. A new tool keeps the effort if its CLI takes it, else
   goes back to Default; the bot's own tool gets its effort back. The effort is
   saved to the bot with Save, like the tool and model. The engine refuses a
   level the tool doesn't take, `effortUnknown`, or any level for OpenCode,
   `effortNotOffered`.)
   (2026-12-09, later: the Effort select offers the levels the tool *and model*
   take, from the engine's `effort_levels` command, read again once the model
   text settles. The engine reads them from the tool's own list of models
   (`crates/sonata-core/src/efforts.rs`): Codex's catalog from `codex debug
   models`, and Grok's `~/.grok/models_cache.json`, each kept for five minutes.
   With no model set, Codex's default is the `model` key of
   `~/.codex/config.toml`, else the first model by priority its picker shows;
   Grok's cache marks none, so any listed model's levels are offered. A list
   that can't be read, or a model it doesn't name, leaves `EFFORT_LEVELS`, where
   Codex now has `ultra`; the log says why. A level the model doesn't take is
   refused with `effortUnknown`, and a model with none with `effortNotOffered`;
   both then name the model, with the `model` context
   (`errors.<code>_model`). A saved level the model no longer takes is left off
   the launch, and logged.)
5. **Pull requests**: **Allow Sonata to open draft pull requests**. When ticked:
   service (GitHub/GitLab), remote (default `origin`), and into branch (default:
   the start branch). The note says Sonata only opens drafts, never merges, and
   that "The person running a delivery opens its draft pull request when it is
   done." (the button on a finished delivery's card and task,
   [delivery-routes.md](delivery-routes.md) §5.6; compounding.md T21).
6. **Check**: the **Check setup** button, the status, and one line per item with
   passed/failed/skipped and its detail. A link opens the check task on the board.
   If the screen belongs to another project than the one shown, the link switches
   to that project first. While the status is `checking`, the screen refetches on
   `WorkItemsChanged` (`engine/work_items.rs:147`).
   - The check looks at the saved setup. While the screen has unsaved changes, the
     button is disabled and a hint next to it says "Save your changes to check
     them." Saving enables it again.
   - While checking, `items` has no `tests` or `browser` line for a check the bot
     still has to make. The screen shows an absent one as running.
   - An item with `missing: true` shows `notReported`.
   - `problems` show as `errors.<code>` with their params. `detail` is shown as
     is.
   - The `forge` item, after "Where pull requests go", reads "Sign-in to GitHub"
     (or GitLab, the service saved). Its problems are `deliveryForgeMissing` ("gh
     is not installed, so Sonata can't open pull requests.") and
     `deliveryForgeSignedOut` ("gh isn't signed in to github.com. Run “gh auth
     login” in a terminal, then check again."), worded like any other problem.
   - The call runs Git and a full checkout, up to 120 s, so the button shows a
     busy state. The screen passes the task title in the user's language.

Save is disabled until a folder and a branch are set. It shows engine refusals
through `errorMessage`. Below the Save button: "Tasks already running keep their
current copy."

### 5.2 Bot editor warning (Phase 1 Q4)

A new pure function in `app/src/workflows.ts`:
`companyRuleWarnings(bot, draft, workflows, bots, delivery)`.

- It builds the roster twice (`rosterOf`, `:98`): with the saved bot, and with the
  draft's provider and model in place of the bot.
- It checks each rule on its own. In a workflow, a rule is a step with one of
  the steps in its `independent_of`, checked with `companyProblems` (`:370-397`).
  In the Delivery roles (`delivery.ts` `roleProblems`), the rules are writer with
  reviewer, and writer with tester.
- A rule that the saved bot already breaks is not blamed on this edit, whatever
  it would break afterwards. So an edit names only rules it newly breaks, and
  those always involve the edited bot.
- It returns `{key, params}` entries, each once:
  - `botForm.companyRuleBreaks` {workflow, step, other, vendor} for a workflow
    step;
  - `botForm.deliveryRoleBreaks` {bot, other, vendor}: the writer's handle and
    the reviewer's or tester's;
  - `botForm.companyRuleUnknown` {bot} when the edited bot's company can't be
    told. It appears once, however many workflow steps or Delivery roles it
    affects, because the fix is the same: the model field of this form.

`BotForm.tsx` gets the project's bots from `App.tsx`. When it edits an existing
bot, it loads the project's workflows and Delivery settings. It shows the warnings
above the notes (`:237-245`) in the warning style (`error-text`, `role="status"`).
- If either load fails, it shows no warnings and the form works as before.
- A new bot loads nothing, because no rule can name it yet.
- **Save stays enabled.** `submit` (`:88-107`) does not change.

At runtime, Phase 1 already pauses affected runs with Check again. (2026-12-07:
advice only, see workflow-gates.md §3.4. No run pauses on it now.)

### 5.3 Board and task

There are no new controls. A task whose copy could not be made shows the
`deliveryCopyFailed` text, as task failures already do. When an approval asked
again leaves out files removed from the code, `ApprovalView.removed` names them, and
the approval shows "{{file}} was removed from the code." once for each
(`board.workflowApprovalRemoved`). Files that changed but are still there stay on
the changed-file line. The check task is an ordinary task.

### 5.4 New locale keys (en, es, de, fr; `app/src/locales.test.ts` lists codes)

- `projects.deliverySetup`.
- `deliverySetup.`: `title`, `intro`, `back`, `code`, `repository`, `repositoryHint`,
  `chooseFolder`, `baseBranch`, `separateCopies`, `separateCopiesHint`, `workflows`,
  `workflowsHint`, `workflowsNone`, `tests`, `testCommand`, `testEnvironment`,
  `testEnvironmentHint`, `browserQa`, `allowNoReview`, `allowNoReviewHint` (compounding.md T24), `bots`, `writer`, `reviewer`, `qa`,
  `roleNone`, `rolesHint`, `companyOf`, `companyUnknown`, `publication`,
  `publicationAllow`, `forge`, `forge_github`, `forge_gitlab`, `remote`, `target`,
  `draftsOnly`, `publicationLater`, `check`, `checking`, `checkTaskTitle`,
  `checkOpenTask`, `status_{not_checked,checking,passed,problems,outdated}`,
  `item_{repository,copy,roles,publication,forge,tests,browser}` (`item_forge`:
  "Sign-in to {{forge}}", since compounding.md T21),
  `result_{passed,failed,skipped}`, `notReported`, `running`, `save`, `saved`,
  `saveNote`, `saveFirst`. The screen also reuses `setup.projectNone` (no folder
  chosen yet) and `botForm.saving`. Later, `reportedBy` ("@{{bot}} reported") and
  `reportedByBot` ("A bot reported"): the caption over a `tests` or `browser`
  item's detail, which is the bot's words and shows in a quote block under it,
  never inside Sonata's sentence (`SetupCheck.reported_by`).
- `botForm.`:
  - `companyRuleBreaks`: "{{workflow}}: {{step}} and {{other}} would both use
    {{vendor}}. Runs stop at that step until you change one of the bots."
  - `companyRuleUnknown`: "Sonata can't tell which AI company @{{bot}} would use,
    but a workflow or Delivery setup needs it to use a different one than another
    bot. Write the model as company/model, for example
    anthropic/claude-sonnet-4-5."
  - `deliveryRoleBreaks`: "Delivery setup: @{{bot}} writes the code and @{{other}}
    checks it, but both would use {{vendor}}. They must use different AI
    companies."
  - 2026-12-07: all three are reworded as advice: runs and deliveries go on, and
    a check from another AI company catches more mistakes (workflow-gates.md
    §3.4).

  The last two name the screen as `deliverySetup.title` does in each language.
  `locales.test.ts` checks this.
- `board.workflowApprovalRemoved`.
- `errors.` (add to `ERROR_CODES`): the 13 codes of §4.1 and the 4 of §4.2.

## 6. Coordinator and pack changes before Phase 3

These are kept small. The Development pack keeps its coordinator, its own worktree
and its per-batch QA probe until Phase 3 rebuilds it. T9 removed the freeze, so the
`coordinator.py` line numbers below are from before that change.

- **`coordinator.py`**: remove `snapshot()` (`:90-106`), the
  `"baseline": snapshot(repo)` entry in `init` (`:310`) and the freeze check in
  `identity()` (`:330`). The worktree checks stay (`:331-343`). Existing
  `state.json` files keep a `baseline` key that nothing reads. Nothing else in the
  repository reads `baseline`.
- **Test**: replace `test_original_checkout_changes_block_without_repair`
  (`workflow-packs/development/tests/test_coordinator.py:256-262`) with a test that
  `identity()` passes, and never lists the original checkout's files, when that
  checkout has a new HEAD and new files.
- **Docs** that state the baseline policy: `workflow-packs/development/README.md:105-109`,
  `skills/dev-delivery/references/coordinator.md:11`, `:19`, `:101-104`, `:196`,
  `skills/dev-delivery/references/receipts.md:119`, `stages/deliver_batch.md:51`;
  and `docs/development/receipt-contract.md:119` (baseline) and `:35-36`. The core
  now runs Git to manage delivery copies, not only to read the Overview.
  `docs/development/implementation-validation.md` is a dated record of a past
  validation and is left as it is.
- **Regenerate** `development.sonata.yaml`. It embeds the skill files, and
  `tests/development_pack.rs:17-30` fails until it is rebuilt.
  `engine/config_transfer/builtin.rs:7` compiles it into the app. Projects that
  already installed the pack see `coordinator.py` as a changed file in the built-in
  pack update preview.
- **Not changed**: the coordinator still makes its own worktree (`:294`, `:316`)
  and still requires an accepted QA probe when `qa_required` is set (`:450-452`).
  Delivery setup refuses to tick the pack's workflows (`deliveryWorkflowOwnCopy`),
  so a Dev pack batch never gets two copies with conflicting instructions.

## 7. Out of scope and later phases

- **Phase 3:** built-in routes (Quick fix, Feature, Large) that fill their steps
  from the Delivery roles; retiring `coordinator.py`, `state.json` and the
  Overview's delivery tracking (`engine/development.rs`); retiring the per-batch QA
  probe; parallel writers in one delivery.
- **Phase 4:** acting on the publication permission, pushing and opening draft
  pull requests, is in the engine since compounding.md T20 (§2.5), and in the app
  since T21: the PM's button on a finished delivery's card and task
  ([delivery-routes.md](delivery-routes.md) §5.6).
- Fetching from the remote before a delivery. The engine reaches the network only
  to publish a delivery the PM chose and for the setup check's `forge` item.
- Copies for plain tasks assigned to a bot (§9, Q8), and getting a copy back for a
  follow-up on a finished task.
- The rest of E7: the protocol version bump for Catalog, Lookup and Track, and the
  Overview's Git reads.
- E5's receipts carried forward in database JSON (§3.7).
- User roles and permissions; Windows.

## 8. Implementation tasks

Land them in order; T9 may land at any point. Each one keeps
`cargo test --workspace`, `npm --prefix app test` and `npm --prefix app run build`
green. Ship no release until T7 has landed. If Phase 1 ships first, nothing here
changes a format, so no format bump is needed.

**T1. Evidence custody: E7, replay orphans, E6.**
*Files:* `store/orchestration.rs` (`:585`; `create_orchestration` and
`update_orchestration` return a created flag; `result_conn` and `collect` take the
evidence), `store.rs` (`insert_result`), `engine/messaging.rs` (`PostKind::Result`),
`engine/asking.rs` (`:271`), `engine/orchestration.rs` (`:99-101`, `:135-137`,
`task_brief` returns `Result` and checks legacy hashes), `store/work_items.rs`
(`EVIDENCE_DOCUMENTS` and `result_evidence_referenced`).
*Tests first* (`tests/orchestration.rs`):
- a child's result without a receipt keeps its snapshot after posting;
- the parent edits its inbox copy, and the dependent task still gets the original
  bytes, matching the recorded hash;
- a second create or update with the same operation reports nothing created, and
  its snapshot folders are gone;
- a legacy task whose inbox file changed fails dispatch with the §3.8 message;
- `finish_orchestration` on a completed run with a NULL final message returns an
  error, and the store keeps working.

*Verify:* `cargo test -p sonata-core --test orchestration --test receipts --test asking`,
then the three suite commands.

**T2. Evidence sweep (E5).**
*Files:* `store/work_items.rs` (a referenced-ULID query over
`EVIDENCE_DOCUMENTS`), `engine/evidence.rs` (`sweep_evidence`),
`app/src-tauri/src/main.rs` (call it in `build_engine`),
`docs/development/receipt-contract.md:99-100`.
*Tests first* (new `tests/evidence_sweep.rs`):
- an old unreferenced folder is removed;
- a folder referenced from each of the 8 columns is kept (one case each);
- a folder newer than the engine instance is kept, and so is a name that is not a
  ULID;
- references written under another data-folder prefix keep everything;
- a database error deletes nothing;
- `task-inputs` of a live task are kept, and those of a deleted temporary task are
  removed.

*Verify:* `cargo test -p sonata-core --test evidence_sweep`, then the suites.

**T3. Delivery settings: model, migration, store, validation, commands.**
*Files:* `model.rs` (§2.1, §2.2), `store.rs` (migration 20), new
`store/delivery.rs`, new `engine/git.rs`, new `engine/delivery.rs` (validate, save,
view, `set_command_path`), `refusal.rs` (§4.1 codes), `app/src-tauri/src/main.rs`
(three commands and the PATH hook), `app/src/api.ts`, `errors.*` in four locales,
`app/src/locales.test.ts`.
*Tests first* (new `tests/delivery.rs`, with a `git_repo()` helper in
`tests/support/mod.rs` that builds real temp repositories):
- one case per §4.1 code;
- a valid save round-trips, and two projects keep separate settings;
- `problems` appear after a role bot is switched to the writer's company;
- the migration takes no backup file;
- a rewound database that already has the tables still opens.

*Verify:* `cargo test -p sonata-core --test delivery`,
`cargo test -p sonata-core --lib store`, `npm --prefix app test -- locales`.

**T4. Delivery copies: create, tell bots, remove.**
*Files:* `engine/delivery.rs` (`ensure_copy`, `tidy_copies`, recovery),
`store/delivery.rs` (rows, root lookup by recursive CTE), `engine/work_items.rs`
(`start_work_item`, the end of `reconcile_work_items`, archive and cancel),
`engine/approvals.rs` (`Ledger.workspace`, `ledger()`), `engine/workflows.rs`
(`visit_open`), `workflow/prompts.rs` (`code_section`, `visit_body`),
`engine/orchestration.rs` (`task_brief`), `store/work_items.rs`
(`start_pending_work_item`), `engine.rs` (`recover`).
*Tests first* (new `tests/delivery_copies.rs`, real Git):
- a task in a code workflow gets a copy on `sonata/<slug>-<suffix>` from the base,
  and its first step's request names the copy;
- a task in a workflow that is not ticked gets no copy and no section;
- a subtask's brief and a child workflow run name the same copy, exactly once;
- Done with committed work removes the copy and keeps the branch;
- uncommitted work is saved under `refs/sonata/leftovers/<id>`;
- a branch with no commits is deleted;
- the main checkout is byte-identical before and after;
- a `creating` row left by a crash is cleaned up at recovery;
- a failed creation fails the task with `deliveryCopyFailed` and leaves no folder;
- with separate copies off, the section names the repository;
- unicode titles and name collisions produce valid branch names;
- a tampered row path is never deleted;
- a failing post-checkout hook does not block the copy.

*Verify:* `cargo test -p sonata-core --test delivery_copies --test workflows --test orchestration`,
the suites, and a manual run with an isolated `SONATA_DATA_DIR` on macOS.

**T5. Setup check.**
*Files:* `engine/delivery.rs` (`check_delivery_setup`, results worked out at read),
`workflow/prompts.rs` (check task instructions), `store/delivery.rs` (`probe`),
`app/src-tauri/src/main.rs`, `app/src/api.ts`.
*Tests first* (`tests/delivery.rs`):
- engine items pass and fail on temp repositories;
- the check task goes to the tester, or to the writer when there is none, starts
  only after `probe.task_id` is saved, and runs in its own copy;
- a receipt with `tests`/`browser` checks gives the item results;
- a missing check reports "not reported";
- the status is `outdated` after a settings change;
- `deliveryCheckRunning` and `deliveryCheckNoBot`.

*Verify:* `cargo test -p sonata-core --test delivery`, then the suites.

**T6. Approved files on disk (Q3).**
*Files:* `model.rs` (`Attachment.repo_path` and the 18 literals,
`ApprovalView.removed`), `attachments.rs` (`hash_of`, `snapshot_open`),
`engine/evidence.rs` (`repo_path`), `engine/delivery.rs` (`run_copy`,
`session_copy`, `in_copy`, `repo_path`, `open_in_copy`), `workflow/gates.rs`
(`same_file`, tombstones in `stale`), `engine/approvals.rs` (`on_disk`,
`after_answer`, the approval view), `engine/workflows.rs` (`run_then`),
`engine/gates.rs` (`continue_anyway`), `engine/decisions.rs` (`after_decision`),
`app/src/api.ts`, `WorkflowPause.tsx`, and the `board.workflowApprovalRemoved` key.
*Tests first:*
- `workflow::gates` unit tests: a `repo_path` match beats the name; two approved
  `mod.rs` in different folders don't stand for each other; a tombstone is stale;
  tombstones are left out of the re-approval's artifacts;
- in `tests/delivery_copies.rs` with a real copy: a later step edits the approved
  spec in the copy without handing it in, and the run asks again with the version
  on disk (and again on approval, if it changed meanwhile);
- deleting the approved file asks again with the file named as removed;
- an unchanged file does not pause the run and makes no snapshot;
- with separate copies off, the disk is not checked;
- a same-named file in another folder does not trigger a re-approval;
- an approved file or a folder on its way swapped for a link out of the copy is a
  tombstone, and nothing outside is snapshotted;
- after the copy is removed, nothing counts as removed; a tampered row or place
  reads nothing;
- the answer to a step's question and Continue anyway meet a file changed on disk;
- `model` unit test: an attachment without `repo_path` reads and writes as before.

*Verify:* `cargo test -p sonata-core --lib workflow::gates`,
`cargo test -p sonata-core --test delivery_copies --test workflows --test gates`,
`npm --prefix app test`.

**T7. Delivery setup screen.**
*Files:* new `app/src/components/DeliverySetup.tsx`, new `app/src/delivery.ts`
(draft, client-side company check), `ProjectsView.tsx`, app routing, the four
locales, `locales.test.ts`.
*Tests first* (`DeliverySetup.test.tsx`):
- the screen loads and saves;
- an engine refusal is shown;
- the same-company warning appears as you choose;
- each check status renders;
- the pull request fields stay hidden until allowed;
- the locales test passes.

*Verify:* `npm --prefix app test`, `npm --prefix app run build`.

**T8. Bot editor warning (Q4).**
*Files:* `app/src/workflows.ts` (`companyRuleWarnings`), `BotForm.tsx`, locales.
*Tests first* (`workflows.test.ts`):
- moving a reviewer's bot to the writer's company names the workflow and the steps;
- an unrelated edit names nothing;
- a pair that was already broken is not repeated;
- a change to an unknown company gives the unknown warning, once;
- Delivery roles are covered.

In the BotForm test (`BotForm.test.tsx`):
- the warning is shown, Save is enabled, and `updateBot` is called;
- with workflows failing to load, the form shows no warning and still saves;
- a new bot loads nothing.
*Verify:* `npm --prefix app test`, `npm --prefix app run build`.

**T9. Pack and docs: drop the checkout freeze.**
*Files:* everything in §6.
*Tests first:* the replacement test in `test_coordinator.py`.
*Verify:* `python3 -m unittest discover -s workflow-packs/development/tests -v`,
`python3 workflow-packs/development/build.py --output workflow-packs/development/development.sonata.yaml`,
`cargo test -p sonata-core --test development_pack --test builtin_pack`, then the
suites.

## 9. Open questions for the product owner

Implementation proceeds with each recommendation below as a provisional decision.

1. **Where should the copies live?** *Recommend
   `<data folder>/deliveries`, as the roadmap says.* `SONATA_DATA_DIR` then isolates
   test runs, and Sonata cleans up its own folder. On macOS the path contains a
   space ("Application Support"), which a few build tools mishandle. The setup
   check's test run shows this before any real task runs. Revisit only if trials
   hit it.
2. **Should Sonata fetch the start branch from the remote before each delivery?**
   *Recommend no.* Work starts from the local branch, and the engine needs no
   network or credentials. Whoever looks after the code keeps the local branch
   current.
3. **Should a task's copy be removed when the task finishes?** *Recommend yes.*
   The branch keeps the committed work, and uncommitted work is saved in Git
   first. A follow-up question about a finished task does not get the copy back in
   Phase 2.
4. **Should a delivery branch with no commits be deleted?** *Recommend yes,* and
   only when it still points at its base.
5. **Should deleting an approved file require approving again?** *Recommend yes.*
   A deletion changes what you approved as much as an edit does.
6. **Should code tasks wait until the setup check has passed?** *Recommend no.*
   The check gives advice and shows problems in plain words. A flaky test run
   would otherwise block all work. Phase 3 routes can read the browser result to
   decide whether to ask for browser QA.
7. **Should the setup check be a visible task on the board?** *Recommend yes.* If
   its bot has a question, it reaches you like any other task. It needs no special
   screen.
8. **Should plain tasks assigned directly to a bot also get their own copy?**
   *Recommend no in Phase 2.* Code work goes through workflows, which Phase 3's
   built-in routes make the norm.
9. **Is it enough that disk space from removed chats and bots comes back the next
   time Sonata starts?** *Recommend yes.* A sweep at startup can't race with a
   result being handed in.

## 10. Where the code differs from the roadmap

- **E7:** the `unwrap` is at `store/orchestration.rs:585` (lock at `:579`), not `:562`.
- **E6:** the custody rule is at `receipt-contract.md:86-89`, not `:60-61`. Also,
  the handoff reads the *parent bot's* inbox copies, through
  `store/orchestration.rs:207` and `engine/messaging.rs:384`. Without a receipt,
  no engine snapshot survives posting at all.
- **E5 replay:** the engine checks for a replay before it snapshots
  (`engine/orchestration.rs:65-71`, `:125-128`). Orphans need two identical calls
  racing, and the store then returns the existing run
  (`store/orchestration.rs:362-364`, `:407-409`).
- **E5 "deleted tasks or projects":** Sonata cannot delete projects or tasks, only
  archive them. Chats, bots and temporary tasks are what get deleted (§3.7).
- **E7 "core never runs git":** `receipt-contract.md:35-36` already says the core
  reads Git for the Overview. Phase 2 makes it write as well (§3.3), and T9 updates
  that line.
- **P5:** `identity()` is at `coordinator.py:328-344`, with the freeze at `:330`,
  not `:270`.
- **Phase 1 design doc** line references have moved since it was written: `Step`
  is now at `model.rs:743-767`, migrations at `store.rs:32-198`, and `Store::init`
  at `store.rs:1255-1304`. Its migration number (19, index 18) is still right.
