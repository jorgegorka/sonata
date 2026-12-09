# Workflow gates: Phase 1 design

Status: proposal, not implemented. Scope is Phase 1 of the Flow-Next review roadmap
(`~/.claude/plans/in-the-last-week-sleepy-beaver.md`). It builds on Phase 0 (27398f6),
which made a task's own `blocked`/`failed` receipt verdict its outcome
(`store/work_items.rs:283-318`) and refused parent acceptance of such results
(`store/orchestration.rs:438-452`).

All references are to `crates/sonata-core/src` unless they say otherwise.

## 1. Summary for product managers

Today a workflow moves on when a bot picks an arrow, and the review rules of
Development Delivery live in a coordinator bot's prompt. Phase 1 moves those
rules into the workflow itself. Any workflow (code, content, research, ops) can
use them:

- **You approve.** A step can be done by *you* instead of a bot. When the run
  reaches it, the task moves to **Needs you** with the files from the previous
  step. You press **Approve** or **Request changes** (and say what should change).
  Sonata records that you approved, when, and exactly which file versions. If a
  later step hands in a different version of an approved file, the run stops and
  asks you to approve the new version before it goes on.
- **Review loops with a limit.** A step can review another step's work. The
  reviewer reports a verdict: Passed, Changes needed, Blocked or Failed. Passed
  moves on, Changes needed goes back to the maker. After the number of rounds
  you set (3 by default) the task comes to you instead of looping:
  "Changes requested, round 3 of 3".
- **A second opinion from another AI company.** A step can require that its bot
  comes from a different AI company than another step's bot (for example, the
  reviewer is OpenAI when the writer is Anthropic). Sonata checks this when you
  save the workflow and again before the step starts. (2026-12-07: advice only,
  see §3.4. Sonata shows it as advice and never stops a save or a run on it.)
- **Moving on needs a verdict.** A step can be required to report a verdict, and
  only the verdicts you draw arrows for move the run on. Anything else stops the
  run for you. For code, the verdict can be required to come with evidence (test
  results the engine has copied and fingerprinted).
- **Product decisions come to you.** When a bot finds a question only you should
  answer ("Should deleted notes be recoverable?"), the task shows the question
  with its choices. Your answer goes to the next step and every later one.

Bots cannot approve, answer decisions or skip a gate; only the app's buttons can.

## 2. Model changes

### 2.1 Step (`model.rs:571-601`)

All new fields are optional. A step without them serializes exactly as today.

```rust
pub const WORKFLOW_FORMAT: u32 = 2;            // was 1 (model.rs:561)
pub const APPROVED: &str = "approved";
pub const CHANGES_REQUESTED: &str = "changes_requested";
pub const REVIEW_ROUNDS_MAX: u32 = 5;           // workflow/mod.rs, next to VISIT_CAP

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepKind { #[default] Bot, Approval }

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Evidence { #[default] None, Receipt }

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerdictRule {
    #[serde(default)] pub evidence: Evidence,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] pub covers_approved: bool,   // delivery-routes.md §2.2
    #[serde(default, skip_serializing_if = "Option::is_none")] pub proves: Option<Proof>,     // compounding.md §2.4
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Proof { FailsFirst, PassesAfter }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewLoop {
    pub maker: String,
    pub max_rounds: u32,                                            // 1..=REVIEW_ROUNDS_MAX
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] pub lessons: bool,   // compounding.md §2.1
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] pub scaled: bool,    // compounding.md §2.3
}

pub struct Step {
    #[serde(default)] pub automatic_child_review: bool,
    pub id: String,
    pub name: String,
    #[serde(default)] pub bot_id: String,          // "" for approval steps
    #[serde(default)] pub instructions: String,    // approval: "what to check", shown to the user
    #[serde(default)] pub arrows: Vec<Arrow>,
    #[serde(default)] pub pos: Option<Pos>,
    #[serde(default, skip_serializing_if = "StepKind::is_bot")] pub kind: StepKind,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub verdict: Option<VerdictRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub review: Option<ReviewLoop>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub independent_of: Vec<String>,
}
```

`Verdict` is `bridge_proto::receipt::Verdict` (`passed`, `changes_needed`,
`blocked`, `failed`; `bridge-proto/src/receipt.rs:26-31`). `Arrow` does not change:
gates reuse `Arrow.outcome` with reserved words:

| Step | Allowed arrow outcomes | Meaning |
|---|---|---|
| `kind: approval` | exactly `approved` and `changes_requested` | the user's button |
| `verdict: Some(_)` | verdict words; or one unlabeled arrow (= `passed`) | **the arrows are the evidence policy**: a verdict moves the run only if it has an arrow; any other verdict pauses for the user |
| otherwise | free text, as today | unchanged |

There is no separate "advance on" list. "Which verdicts may advance" is exactly
"which verdicts have arrows", so it cannot disagree with the graph. A step with
`verdict` and no arrows finishes on `passed` and pauses on anything else.
`review` implies `verdict` (validation adds `VerdictRule::default()` if absent).

Example (JSON as stored in `workflows.definition` and sent by the UI):

```json
{"id":"review","name":"Review spec","bot_id":"01J…","instructions":"…",
 "arrows":[{"to":"approve","outcome":"passed"},{"to":"spec","outcome":"changes_needed"}],
 "verdict":{"evidence":"receipt"},"review":{"maker":"spec","max_rounds":3},"independent_of":["spec"]}
{"id":"approve","name":"Approve spec","bot_id":"","kind":"approval","instructions":"Scope and R-IDs.",
 "arrows":[{"to":"impl","outcome":"approved"},{"to":"spec","outcome":"changes_requested"}]}
```

TypeScript (`app/src/api.ts:304-312`): add `kind?: "bot" | "approval"`,
`verdict?: { evidence: "none" | "receipt" } | null`,
`review?: { maker: string; max_rounds: number } | null`, `independent_of?: string[]`.

`ReviewLoop.lessons` (compounding.md §2.1, migration 25) lets the loop's reviewer hand in a lesson (§3.3). It is
false by default and left out of the JSON when false, so older definitions and exports read the same. An edit in
the text format keeps it from the step it edits. The app carries it from T23 on.

`ReviewLoop.scaled` (compounding.md §2.3) marks a review a task may ask to skip (§3.3). It is false by default and
left out of the JSON when false, like `lessons`, and an edit in the text format keeps it too. The pack sets it on
Review the change in Dev: Quick fix and Dev: Feature.

`VerdictRule.proves` (compounding.md §2.4) is what a passed verdict of the step proves of a defect, from its own
receipt and the commits: `fails_first`, a committed test fails because of it, or `passes_after`, that test passes
after the fix (§3.2). It is left out of the JSON when unset, so older definitions and exports read the same. The text
format has no line for it: an edit keeps it from the step of the same name while the step still reports a verdict,
and the workflow editor keeps it while its evidence boxes change. TypeScript: `proves?: "fails_first" |
"passes_after"`.

### 2.2 Vendor detection (`workflow/gates.rs`, new)

A port of `coordinator.py:134-140` `family()` with two extensions: gateways
and bare model names. Shared test vectors live in
`crates/sonata-core/tests/fixtures/vendors.json` and are read by both the Rust
test and a vitest (the UI previews the same rule).

```rust
pub fn vendor(provider: Provider, model: Option<&str>) -> Option<&'static str> {
    match provider { Claude => return Some("anthropic"), Codex => return Some("openai"),
                     Grok => return Some("xai"), Cursor | Opencode => {} }
    let model = model?.trim().to_ascii_lowercase();
    let parts: Vec<&str> = model.split('/').collect();
    // company/model, or gateway/company/model (openrouter/anthropic/claude-sonnet-4-5)
    parts[..parts.len() - 1].iter().find_map(|p| company(p))      // anthropic|openai|xai|x-ai|google
        .or_else(|| by_model_name(parts.last()?))                   // claude*, gpt*, o1*/o3*/o4*, grok*, gemini*
}
```

Display names: Anthropic, OpenAI, xAI, Google. `None` means "unknown company".

### 2.3 Formats and versions

**Definition version.** `check_ids` (`workflow/mod.rs:48-59`) accepts
`1..=WORKFLOW_FORMAT` instead of only `WORKFLOW_FORMAT`. `checked_workflow`
(`engine/workflows.rs:75-84`) normalizes `def.version` to `required_format(def)`:
`2` if any step uses `kind`, `verdict`, `review` or `independent_of`, otherwise `1`.
The UI's hard-coded `version: 1` (`WorkflowEditor.tsx:67`) and `parse_text`'s
`WORKFLOW_FORMAT` therefore never matter. Workflows without gates stay version 1
everywhere, so exports stay readable by 1.0.17.

**Config files** (`config_file.rs:13,91-103`). `VERSION` becomes 3. `FileStep`
gains the same four fields with the same `skip_serializing_if`, so gate-free
files are byte-identical to today. `configuration()`
(`engine/config_transfer.rs:398-408`) writes `3` when any exported definition
has version 2, else today's `2`/`1`. `from_yaml` already refuses newer versions
(`config_file.rs:123-124`), so 1.0.17 shows "This file was saved by a newer
Sonata (format 3). Update Sonata to import it." instead of silently dropping
gates. Note that `Step` has no `deny_unknown_fields`, so without the bump an old
app *would* drop them. `independent_of` and `review.maker` hold step ids, which
files already keep (`FileStep.id`). Approval steps are written with `bot: null`
(`FileStep.bot` is already `Option`). Three loops that assume every step has a
bot must skip approval steps: the export bot collection
(`config_transfer/workflow.rs:129-141`, today it refuses `WorkflowStepNoBot`),
`bot_here` in `resolved_workflow` (`config_transfer.rs:268`) and the install
remap (`config_transfer.rs:664-666`). The built-in pack uses the same code.

**Plain text** (`workflow/text.rs`, used by `sbot workflow show/create/edit`).
New header lines between `Bot:`/`Subtasks:` and the arrows. Only these exact keys
are recognized, and only before the first arrow or blank line:

```text
## Review spec
Bot: @reviewer
Verdict: with evidence            # or "Verdict: required"
Reviews: Write spec (3 rounds)    # "(N rounds)" optional, default 3
Different company from: Write spec
passed -> Approve spec
changes_needed -> Write spec

Review the spec …

## Approve spec
Approval: user
approved -> Implement
changes_requested -> Write spec

Check that the scope matches the request.
```

`Approval: user` replaces the `Bot:` line. The parse error at `text.rs:97` becomes
`Step "X" needs a "Bot: @handle" or "Approval: user" line right after its heading.`
`list_entry` prints approval steps as `Approve spec (approval by the user): …`.
`crates/sonata-core/bundled/master/playbook.md:73-115` documents the new lines.

### 2.4 Runtime types

```rust
// model.rs:673-679, tag "kind" as today
pub enum PauseReason {
    VisitCap { step_id }, NoResult { step_id }, BotMissing { step_id },      // unchanged
    Approval { step_id },                     // an approval (or re-approval) waits for the user
    Decision { step_id, decision_id },        // step_id = the step that asked
    ReviewRounds { step_id, rounds: u32 },    // step_id = the review step
    Verdict { step_id, verdict: Verdict },    // a verdict without an arrow
    NotIndependent { step_id, other_step_id },// dispatch refused: same or unknown company
                                              // 2026-12-07: no longer set; an old run still loads (§3.4)
}
pub struct Visit { …, pub verdict: Option<Verdict> }             // model.rs:718-732
pub struct WorkflowMark { …, #[serde(default, skip_serializing_if = "Option::is_none")] pub verdict: Option<Verdict> }
pub struct RunGlance {                                              // model.rs:699-710
    …, pub gated: bool,                       // open/held step reports a verdict: hide "Go on"
    pub round: Option<RoundView>,             // {step, round, max} while a review loop runs or is paused
    pub approval: Option<ApprovalView>,       // {approval_id, step, instructions, request_message_id,
                                              //  artifacts:[{name, sha256}], changed:[name], source_step}
    pub decision: Option<DecisionView>,       // {decision_id, step, handle, question, options, result_message_id}
    pub independence: Option<IndependenceView>, // {step, other, bot, other_bot, vendor: Option<String>}
                                                // 2026-12-07: only for a run an earlier version paused (§3.4)
}
pub struct WorkItem { …, #[serde(skip_serializing_if = "Option::is_none")] pub waiting: Option<RunGlance> }
```

`WorkItem.waiting` is filled only by `Engine::list_work_items`
(`engine/work_items.rs:150-190`) when the item's run is paused. The Overview uses it.

### 2.5 Database: migration 19 (`store.rs:30-195`)

One additive migration (index 18). The definition change needs no migration:
`workflows.definition` and `workflow_runs.definition` are JSON.

```sql
ALTER TABLE workflow_visits ADD COLUMN verdict TEXT;
ALTER TABLE work_item_pending_results ADD COLUMN verdict TEXT;
ALTER TABLE work_item_pending_results ADD COLUMN decision TEXT;           -- JSON DecisionRequest
CREATE TABLE workflow_approvals (
  id TEXT PRIMARY KEY,
  run_id TEXT NOT NULL REFERENCES workflow_runs(id) ON DELETE CASCADE,
  visit_id TEXT NOT NULL UNIQUE REFERENCES workflow_visits(id) ON DELETE CASCADE,
  step_id TEXT NOT NULL,
  source_visit_id TEXT REFERENCES workflow_visits(id) ON DELETE SET NULL,
  artifacts TEXT NOT NULL DEFAULT '[]',    -- [{name, sha256, path}] engine snapshots, never source files
  replaces TEXT REFERENCES workflow_approvals(id),
  resume_to TEXT,                          -- re-approval: where the run continues when approved
  status TEXT NOT NULL CHECK (status IN ('waiting','approved','changes_requested','outdated','withdrawn')),
  decided_by TEXT, decided_at TEXT, comment TEXT,
  outdated_at TEXT, outdated_by TEXT,      -- JSON {name, sha256, visit_id}
  created_at TEXT NOT NULL);
CREATE INDEX workflow_approvals_run ON workflow_approvals(run_id, status);
CREATE UNIQUE INDEX workflow_approvals_waiting ON workflow_approvals(run_id) WHERE status='waiting';
CREATE TABLE workflow_decisions (
  id TEXT PRIMARY KEY,
  run_id TEXT NOT NULL REFERENCES workflow_runs(id) ON DELETE CASCADE,
  visit_id TEXT NOT NULL REFERENCES workflow_visits(id) ON DELETE CASCADE,
  kind TEXT NOT NULL DEFAULT 'question' CHECK (kind IN ('question','override')),
  question TEXT NOT NULL, options TEXT NOT NULL DEFAULT '[]',
  status TEXT NOT NULL CHECK (status IN ('open','answered','withdrawn')),
  answer TEXT, answered_by TEXT, answered_at TEXT, created_at TEXT NOT NULL);
CREATE UNIQUE INDEX workflow_decisions_open ON workflow_decisions(run_id) WHERE status='open';
```

`VISIT_COLUMNS` (`store.rs:293`) and `visit_from_row` gain `verdict`.

**Backup convention.** `Store::init` (`store.rs:1153-1202`) runs `back_up`
(`VACUUM INTO`, `store.rs:1127`) only before migrations that rewrite existing
data (indices 4, 12, 15, 16, with an `i == N && current > 0` branch). Additive
migrations take no copy, and the test at `store.rs:3318` asserts "an added column
needs no backup". Migration 19 only adds columns and tables, so it follows the
convention: no backup, plus the same "no backup file" assertion. As with every
migration, 1.0.17 refuses the upgraded file (`DatabaseTooNew`, `store.rs:1157`).
If the release owner wants a rollback copy anyway, it is one more
`i == 18 && current > 0` branch writing `sonata.db.gates.bak`.

## 3. Runtime semantics

### 3.1 The result pipeline

Today a bot result goes `bridge_result` → `bridge_result_inner`
(`engine/asking.rs:60-236`) → optional hold (`stage_work_item_result`,
`store/work_items.rs:508-537`) → `step_result`/`move_on`
(`engine/workflows.rs:308-491`) → `run_then` + `decide`
(`engine/workflows.rs:493-528`, `workflow/mod.rs:174-184`) →
`advance_workflow_run` (`store.rs:1476-1523`).

Phase 1 keeps that shape and adds one pure function,
`workflow::gates::next(run, visits, approvals, closed, report, from: Gate) -> Next`,
that replaces the `follow` + `decide` pair inside `move_on`, `another_round` and
the new resolution actions. `Next` is `Visit{step,n}`, `Approve{step,n,resume_to}`,
`Pause(PauseReason)` or `Finish`. `run_then` maps `Next` to `RunThen`, which
gains `AwaitApproval(ApprovalOpen)` and `AwaitDecision(DecisionOpen)` handled in
`run_then_conn` (`store.rs:659-728`). The visit therefore closes and the run
pauses in one transaction, as today.

**Submission checks** run in `bridge_result_inner` where `follow` runs today
(`asking.rs:99-110`), *before* a result can be held. The bot is still in its turn
and can fix a refusal. They produce a `StepReport { outcome, verdict, decision, lesson }`
(§4.2). A held result stores `verdict` and `decision` in the new columns, and its
lesson in `work_item_pending_results.lesson` (migration 25, JSON), and
`ready_work_item_results` → `finish_waiting_task` (`engine/work_items.rs:67-101`)
passes the report to `move_on` on release.

**Pipeline order** after the visit closes. Each check either passes or stops the
run. When the user resolves a stop, the pipeline continues *from the next check*.

1. **Decision.** The report carries a decision → `AwaitDecision`.
2. **Verdict.** The step has `verdict` and its verdict has no arrow
   (`follow_verdict` returns none) → `Pause(Verdict)`.
3. **Arrow.** Verdict steps use `follow_verdict(step, v)`: the arrow labeled `v`,
   else the single unlabeled arrow if `v == passed`, else no arrows and `passed` →
   Done. Other steps use `follow` (`workflow/mod.rs:149-165`) unchanged.
4. **Rounds.** The arrow is a review step's `changes_needed` arrow and the rounds
   are used up → `Pause(ReviewRounds)` (§3.3).
5. **Freshness.** The result changes an approved file → re-approval (§3.5).
6. **Target.** Approval step → `Approve`. Done → `Finish`. Bot step → bot missing
   (`BotMissing`), independence (`NotIndependent`, §3.4; 2026-12-07: no longer
   checked), visit cap (`VisitCap`), else `Visit`.

### 3.2 Verdicts and evidence policy

A step with `verdict` must report one. It comes from the step's own receipt in
this submission (`RecordedReceipt.session_id` = caller,
`engine/evidence.rs:74-83`) or from the new `--verdict` flag. With
`evidence: receipt`, a verdict that has an arrow must come from a valid receipt.
A verdict without an arrow (typically `blocked`/`failed`) may come with
`--verdict` alone, as the receipt contract already allows
(`docs/development/receipt-contract.md`, "receipt-less blocked explanation").

| Situation | Handling |
|---|---|
| No verdict; `--outcome` given; receipt required but missing; flag and receipt disagree; invalid receipt | **refuse** the result (bot fixes it in its turn) |
| Verdict with an arrow | **route** along it |
| Verdict without an arrow | **pause** `Verdict`: Needs you, "Implement reported Blocked" |

The visit stores `verdict`. `outcome` holds the verdict word when the arrow is
labeled, so `RunGlance`, `runMapState` (`app/src/workflows.ts:510`) and the
prompts keep working. `work_items::complete` (`store/work_items.rs:300-318`) takes
the final visit's recorded verdict before `own_verdict`. A run that ends with a
`--verdict blocked` (no receipt) arrow to Done therefore finishes `blocked`, not
`succeeded`. For the same reason, parent acceptance
(`store/orchestration.rs:438-452`) also looks at the child workflow's final visit
verdict.

**Proof of a defect** (compounding.md §2.4). Wherever a receipt is handed in, a `failed_as_expected` check is refused
unless the caller's open step has `proves: fails_first` (`gates::shows_defect`), so that no result can hide a failure
behind it. A passed verdict at a step with `proves` is then held against the step's own receipt, once Sonata stamped
it, before the result can be held or recorded (`Engine::proof`, `engine/proofs.rs`):

- `fails_first` (`gates::fails_first`): the receipt has exactly one `failed_as_expected` check; its stamped candidate
  is clean and its head is not the commit the work started from (the copy's base, or the part's start), so a commit
  holds the test; the project's setup check (`setup_record`) did not record a check with the same command
  (`same_command`) as `failed`. At the review step of a loop, the checker, the command and the head must be those of
  the maker's latest proof.
- `passes_after` (`gates::passes_after`): the run has a proof, the latest that a step with `fails_first` recorded; the
  receipt has a passed check of its command shown by a file the bot attached; the candidate is clean, at another
  commit than the failing one, and that commit leads to it (`git merge-base --is-ancestor` in the copy,
  `git::is_ancestor`).

Sonata records what it checked beside the receipt's stamp (`Stamp.proof`, `ProofStamp`): the command, the commit
where the test failed and, after the fix, the commit where it passes and `changed_again`, the files the commits up to
the failing one changed that the fix changed again (`git diff --name-only --no-renames` in the copy,
`git::changed_files`). A fix that changed the test is not refused for it; a Git failure there is logged and records
none. A step with `passes_after` gets an engine line in its "Your step": "Run `<command>`, the test that failed before
the fix." (`prompts::proof_line`), the command in a code span it can't leave (`envelope::code_span`).

`pick_outcome` (`engine/workflows.rs:747-765`) is refused for verdict steps
(`WorkflowOwnVerdict`). The user cannot invent a bot's verdict. `RunGlance.gated`
hides "Go on" in `WorkflowPause.tsx:38-49`.

### 3.3 Review loop and rounds

A step with `review: {maker, max_rounds}` is a **review step**. Its
`changes_needed` arrow must go to `maker` (the **loop arrow**), and it must have a
`passed` arrow.

- **Round** = the number of results the review step has handed in during the
  current **pass**. A pass starts at the run's start and after every ended
  approval visit. So when you press Request changes, the bots get a fresh set of
  rounds (Q2). This replaces `coordinator.py`'s `review_<sha>_rN` keys and
  `review_slot` (`coordinator.py:189-211`). The engine derives the count from
  `workflow_visits`, so there is no new counter.
- On `changes_needed`: if `round >= max_rounds + extra_visits[review_step]` →
  `Pause(ReviewRounds{step_id: review_step, rounds: round})`. Otherwise follow the
  loop arrow.
- The loop arrow is exempt from `VISIT_CAP` (`workflow/mod.rs:17`). Every other
  arrow keeps today's cap of 3 visits per step, now counted per pass. Runs without
  approval steps have one pass, so nothing changes for them. Runaway is still
  bounded: rounds need human action to reset, and non-loop arrows keep the cap.
- **Another round** (`another_round`, `engine/workflows.rs:718-745`) accepts
  `ReviewRounds` as well as `VisitCap`. It adds 1 to `extra_visits[review_step]`
  and follows the loop arrow. The maker sees the reviewer's last result as it does
  today (`visit_open` "Results so far").
- **Lessons.** When the loop has `lessons: true`, its reviewer may add
  `sbot result --lesson "<one line>"` to a `passed` hand-in from round 2 on:
  what the change it asked for taught (compounding.md §2.1). The lesson is
  recorded `proposed` in the `lessons` table, with its task, run, step, round
  and result message, in the transaction that records the result. Only the
  lessons the user keeps reach bots. The bot is told "Its lesson waits for the
  user to keep it." A lesson in any other case is refused (§4.2). From round 2
  on, the review step's finish line (in its visit, reminders and open-step line)
  says so in the engine's words: "With a passed verdict, you may add
  `--lesson "<one line>"` (at most 200 characters) for the user to keep for
  later work. A good lesson is a fact about this project that the changes this
  review asked for taught, not a summary of them." (`prompts::lesson_line`,
  `Finish::Verdict.lessons`, compounding.md T23).
- **Scaled loops and skipped visits.** A task records the review it asks for:
  `work_items.review_depth` (`none` or `one`; migration 26, NULL reads as
  `one`), set when the task is created and fixed for its life. `none` is
  refused (`Refusal::ReviewSkipNotAllowed`) unless Delivery setup allows it
  (`allow_no_review`) and the task's workflow has a loop with `scaled: true`
  (`gates::scales_review`). Parts are created with the default, so they are
  reviewed. For a task that asked for `none`, the maker of a scaled loop gets
  an engine line in its "Your step": "No review follows this step. Hand in a
  receipt with your test run (--receipt), or @<reviewer> reviews the change."
  (`prompts::no_review_line`). When the run reaches the scaled review step,
  the engine looks at the maker's latest result first. It skips the review
  only when that result carries a receipt that stands in for it
  (`gates::stands_in`): stamped by the engine for this run, stage
  `implement_change`, a clean candidate, verdict `passed`, and a `passed`
  check whose command is the Delivery setup test command (`same_command`)
  and whose evidence is a local file the receipt binds. The engine also reads
  the copy again as it skips (`run_candidate`): a result held while the
  maker's subtasks worked in the copy is released later, so the copy must
  still be clean and on the receipt's branch, base and HEAD
  (`gates::still_covers`). It then records the
  review's visit with outcome `skipped` and verdict `passed`, no session, the
  maker's result as its request and result (`RunThen::Skip`), and follows the
  passed arrow as a passed review would (`gates::skipped` tells such a visit
  apart). Independence is not checked for it, since no bot reviews; a pause
  for independence or a missing reviewer gives way to the skip on the main
  path. (2026-12-07: no visit checks independence now, §3.4, so only a missing
  reviewer gives way.) Otherwise the review opens as usual with one reviewer,
  and the engine posts `review_not_skipped` in the maker's chat, or
  `review_not_skipped_code_changed` when a receipt stood in but the copy
  changed since or can't be read. A skipped visit is left out
  of "Results so far" and of the run's finished message, and the run map marks
  the step "Skipped". A run with no opener that skipped a review finishes with
  the notice `workflow_finished_review_skipped`, not `workflow_finished`: "Dev:
  Quick fix finished at step Make the change. Review skipped: the task asked
  for none. @dev-writer's tests passed." (`bot` is who handed in the latest
  skipped visit's evidence; live-trial.md, findings, fifth run, 4).
- **Continue anyway** (only if Q1 is accepted) follows the `passed` arrow and
  records a `workflow_decisions` row (`kind='override'`, the user's note).
- The review step's prompt says "This is review round 2 of 3." The maker it sent
  the work back to is told "This is round 2 of 3: if Review still asks for changes
  after round 3, the run stops for the user.", with the round the pause check gives
  the review step's next visit (`gates::rework_round`); not for a review its task
  asked to skip. If the review step attaches a
  receipt, the engine ignores `receipt.review_round` for counting. To allow
  rounds 4 and 5, `Receipt::validate` (`receipt.rs:117-127`) relaxes
  `1..=3` to `>= 1`. `coordinator.py` keeps its own cap until Phase 3.

### 3.4 Independence

**2026-12-07: advice only** (commits 41ceb8a, 3020382). The product owner decided
that one AI company must be enough, since not every developer has access to more
than one model: a warning in the configuration is fine, but it must not stop work.
Now:

- `independent_of: [step_id]` means "this step's bot *should* come from a
  different company than each listed step's bot". A listed step that is not
  another bot step of the workflow is still refused
  (`WorkflowIndependentTarget`, `check_step`).
- **Save, import, install, export and start** never refuse over companies:
  `check_workflow` (`workflow/mod.rs`) checks no pair.
  `gates::company_advice` lists the rules the bots break (`WorkflowSameVendor`,
  `WorkflowVendorUnknown`, and `WorkflowSameRole` for two steps of one Delivery
  role) as advice. The workflow editor shows it in amber (`workflowAdvice`,
  `app/src/workflows.ts`) and saves; the bot editor and Delivery setup show it
  too.
- **Dispatch** checks no pair: `visit_open` and check 6 open the step whatever
  companies the bots use, so no run pauses on `NotIndependent`.
- **A run an earlier version paused** on `NotIndependent` still loads. **Check
  again** (`retry_step` → `check_again`, `engine/gates.rs`) opens the step
  whatever companies the bots use, after resolving a role step's bot again. The
  run view says an earlier version paused it.

The original Phase 1 design follows.

`independent_of: [step_id]` means "this step's bot must come from a different
company than each listed step's bot". Both bots must have a known company.

- **Save, import, install:** `check_workflow` takes a `Roster` (bot id →
  `Option<vendor>`) instead of the `bot_exists` closure (`workflow/mod.rs:19`).
  `check_runnable` (`engine/workflows.rs:86-97`) builds it from current bots.
  Import (`resolved_workflow`/`plan_workflows`, `engine/config_transfer.rs:254-288,834-881`)
  builds it from the planned bots *after* provider choices are applied
  (`with_providers`), so a provider-free template is checked against what the
  user picked. Built-in installs go through the same plan.
- **Start:** `start_run_by`, `create_work_item` and `start_work_item` already
  call `check_runnable` or `visit_open`. `visit_open` re-checks the step it opens
  and refuses with `WorkflowSameVendor`/`WorkflowVendorUnknown`.
- **Dispatch:** pipeline check 6 re-checks the target with the bots as they are
  now (bots can be edited mid-run) → `Pause(NotIndependent)`. **Check again**
  (`retry_step`) re-runs check 6. It pauses again, with the same message, if
  nothing changed.

### 3.5 Approval step

State machine for one approval visit:

```
(route reaches approval step) ──► waiting ──Approve──► approved ──(later result changes a file)──► outdated
                                     │                                              │
                                     ├─Request changes──► changes_requested         └─► new waiting row (replaces, resume_to)
                                     └─(run stopped)────► withdrawn
```

- **Opening** (`Next::Approve`): `run_then_conn` inserts a visit with
  `session_id NULL`. `request_message` is a system message
  `workflow_approval_requested {step}` in the **source session**: the session of
  the visit whose result routed here, or the run's root session. It carries the
  source result's attachments. The run pauses with `Approval{step_id}`. Artifacts
  are the source result's attachments: engine snapshots with SHA-256
  (`attachments.rs:112-165`, `evidence.rs:67-68`). A source result without files
  approves its text: the artifacts list is empty and the UI shows the result body.
- **Approve / Request changes** (`Engine::answer_approval`, new): the run must be
  paused at this approval, and Request changes needs a comment. One transaction
  closes the visit (`outcome` = `approved`/`changes_requested`). `result_message`
  is a system message `workflow_approved`/`workflow_changes_requested` whose
  *body* is the engine text later steps read: "Approved by the user: spec.md
  (sha256 1a2b3c…). Note: …" or "The user requested changes: …". The transaction
  also writes `decided_by='user'`, `decided_at`, `comment` and continues the
  pipeline at check 6. The target is `resume_to` if set, else the arrow for the
  decision. In a delivery's copy of the code (Phase 2), an approved answer meets
  check 5 first, with what the copy holds now of the approved files: a file a bot
  changed or deleted while the user looked is asked again, `resume_to` = that
  target (`delivery-settings.md` §3.6).
- **Freshness (check 5):** a "standing" approval is the latest `approved` row per
  approval step. The check fires when the closing result has an attachment with
  the **same file name** as a standing approved artifact and a SHA-256 that
  matches none of the approved versions of that name. The engine then marks the
  approval `outdated` (`outdated_by` = name, new hash, visit). It opens a new
  approval visit of the same step (`replaces`, `resume_to` = the target the result
  was routed to). Its artifacts are the newest version of each approved name, and
  `changed` lists the names that changed. Approve → continue to `resume_to`.
  Request changes → the step's `changes_requested` arrow. If several approvals go
  stale at once, they are handled one at a time in step order. Because `Finish`
  runs after check 5, a run never finishes on a stale approval.
- **What is not detected (Phase 1):** a file changed on disk but not attached to a
  result. Steps after an approval are told in their prompt: "The user approved
  spec.md (sha256 …). If you change it, attach the new version to your result;
  the user will approve it again." Watching repository files needs engine-managed
  worktrees (Phase 2, Q3). Phase 2 does this in a delivery's copy of the code, and
  matches files by their place in it: `delivery-settings.md` §3.6.
- `pause_runs_missing_a_session` (`store.rs:1628-1652`) treats an open visit
  without a session as a deleted bot. It must skip runs paused with `approval`.
  `stopped_visit`/`stop_open_step` already tolerate visits without a session
  (`engine/workflows.rs:886-892,971-973`).

### 3.6 Decisions

- A bot marks a decision with `sbot result --decision "<question>" [--option …]`
  (up to 4 options, validated by `ask_options`, `asking.rs:21-42`). Only a
  workflow step may do this. Elsewhere the bot is told to use `sbot ask`. Any
  verdict or outcome may come with a decision. The bot explains the context in
  the result body, which the user sees next to the question.
- Pipeline check 1 records the result normally, inserts a `workflow_decisions`
  row (`open`) and pauses with `Decision`. Nothing routes yet.
- **Answer** (`Engine::answer_decision`, new; option text or free text,
  non-empty): marks the row `answered` (`answered_by='user'`) and posts a system
  notice `workflow_decision_answered {question, answer}` in the asking session.
  It then continues at check 2, with one difference: if the verdict has no arrow,
  the same step runs again with the answer instead of pausing a second time.
  If check 4 would stop because the rounds are used up, the answer grants one
  more round (it is the human input that round needs).
- **How the answer flows back:** `visit_body` gains a section that every later
  visit of the run receives, not only the next one:
  `Settled by the user:` lists each answered decision ("Review spec asked: … →
  …") and each standing approval with its hashes. `finished_body` includes it for
  the opener (Master or a coordinator).

### 3.7 Resolving a pause

| Pause | Actions (engine fn → Tauri command) | Continues at |
|---|---|---|
| `approval` | Approve / Request changes (`answer_approval`) | check 6 (target or `resume_to`) |
| `decision` | Answer (`answer_decision`) | check 2 |
| `review_rounds` | Allow another round (`another_round`); [Continue anyway, Q1]; Stop | loop arrow / `passed` arrow |
| `verdict` | Ask @bot to try again, optional note (`retry_step`: new visit of the same step, +1 extra visit); Stop. 2026-12-09: after an approval that stands, blocked or failed only, Send back with a required note (`send_back`: the approval asked again and answered changes_requested; the earlier one outdated) | check 6 for the same step; Send back: the approval's `changes_requested` arrow |
| `not_independent` | Check again (`retry_step`); Stop. 2026-12-07: only a run an earlier version paused; Check again opens the step (§3.4) | check 6 |
| `visit_cap`, `no_result`, `bot_missing` | unchanged | unchanged |

A note given with "try again" reaches the bot as an extra `Seen` entry from
`@user` (the existing `extra` parameter of `visit_open`, `engine/workflows.rs:181`).

### 3.8 Interactions

- **Outcome arrows** on steps without gates behave exactly as today.
- **Needs you.** A paused run already puts its card in Needs you
  (`app/src/board.ts:176-179`) and its work item in `needs_you`
  (`engine/work_items.rs:160-172`), and that state propagates to parents
  (`:175-188`). Gates add pause kinds, not a new state.
- **Orchestrations.** A gated child workflow pauses like any run, and
  `emit_run` wakes the coordinator (`engine/workflows.rs:785-793`). The
  coordinator cannot approve or answer, because there is no bridge command for
  it. The finished run reaches the parent through `collect`
  (`store/orchestration.rs:197-217`), and acceptance respects the final verdict
  (§3.2).
- **Held results** are validated at submission, held with their verdict,
  decision and lesson, and routed on release. The lesson is recorded then.
- **Restart.** All state is in rows and there are no timers.
  `pause_runs_missing_a_session` skips approval pauses.
- **Stop, archive, delete, cancel.** All of them reach `stop_run_conn`
  (`store.rs:730`, via `stop_workflow_run` or `stop_runs_of_sessions`
  `store.rs:1589`). It withdraws `waiting` approvals and `open` decisions. Mark
  Done already requires finished work (`store/work_items.rs:395-397`).
- **Reopen.** Follow-ups on a finished task (`work_items::reopen`) are a
  conversation, not a run, so gates do not apply. History stays in the drawer.
- **Other cases.** Workflow edits do not affect running runs, which keep their
  definition snapshot. Actions on archived projects are refused by
  `require_active` (`store/projects.rs:122`).

### 3.9 When a bot can't go on

Added 2026-12-09. Two ways out for a bot whose environment is broken.

- **A step without a verdict may hand in blocked.** A writer step (Write the spec,
  Make the change, Fix the defect) finishes with `sbot result` or `--outcome`. It
  now also takes `--verdict blocked`, alone (`gates::report`): the visit records
  the verdict and no outcome, and the run pauses `Verdict` on the step
  (`gates::arrow`), as a verdict without an arrow does at a verdict step. The
  existing ways out apply (§3.7): **Ask @bot to try again**, with an optional note,
  or **Stop**. Any other verdict at such a step is still refused. The finish line
  those steps get (`prompts::finish_line`) says: "If the step can't be done
  because a tool, file or access is missing, hand in `sbot result --verdict
  blocked` and say why; the run then stops for the user."
- **`sbot problem "<what is broken>"`** reports a missing tool or file, a
  credential that doesn't work, a command that fails without an error, or an
  `sbot` error the bot can't fix. Any bot can use it, in a step or not; onboarding
  chats can't. It sends no message, ends no turn and moves no run: it always
  answers "Recorded. Nobody will answer during this run; carry on if you can, or
  hand in blocked." Empty text and text over 500 characters
  (`bridge_proto::PROBLEM_MAX`, trimmed) are refused. Sonata stores the report
  per project (`problem_reports`, migration 29) with the bot, the chat, and the
  task, run, step and visit it was in. The same bot reporting the same text
  (trimmed, case aside) in the same run, or in the same chat outside a run, counts
  again on the open report (`count`, `last_at`). The user dismisses a report; the
  same problem reported after that opens a new one. `Engine::problems` lists a
  project's open reports, or a task's and its subtasks'; `Engine::dismiss_problem`
  dismisses one (Tauri `list_problems`, `dismiss_problem`). Each change emits
  `problems_changed` with the project. AGENTS.md tells bots when to use it, and to
  use it for an `sbot` error they can't fix. The Overview lists the open reports
  under **Problems bots reported** (`ProblemsPanel.tsx`, `useProblems.ts`): each
  quoted as plain text under its bot's handle, with its count, when it was last
  reported, the delivery it came from (a link to its task) and, for the delivery's
  own run, the step, and a **Dismiss** button; a delivery's card quotes the newest
  of its own and its parts' on one line, cut to 100 characters.

## 4. Validation rules and messages

### 4.1 Save, import and install (`Refusal`, `refusal.rs:89-138`; UI key `errors.<code>`)

| Code | Rule | English text |
|---|---|---|
| `workflowApprovalStart` | approval step is the start | A workflow cannot start with an approval. Start with the step that makes the work you will approve. |
| `workflowApprovalArrows` {step} | not exactly `approved` + `changes_requested` | Approval step {{step}} needs two arrows: Approved and Changes requested. |
| `workflowApprovalToDone` {step} | `changes_requested` → Done | Changes requested in {{step}} must go back to a step, not to Done. |
| `workflowVerdictArrow` {step, outcome} | verdict step arrow not a verdict word | The arrow {{outcome}} of step {{step}} must be Passed, Changes needed, Blocked or Failed, because the step reports a verdict. |
| `workflowReviewTarget` {step} | `maker` missing, itself, or an approval step | Step {{step}} reviews a step that is not a bot step of this workflow. |
| `workflowReviewArrows` {step, maker} | no `passed` arrow, or `changes_needed` not → maker | Review step {{step}} needs a Passed arrow and a Changes needed arrow back to {{maker}}. |
| `workflowReviewRounds` {step, max} | `max_rounds` ∉ 1..=5 | Step {{step}} can allow 1 to {{max}} review rounds. |
| `workflowIndependentTarget` {step} | unknown, self or approval step listed | Step {{step}} names a step to differ from that is not another bot step of this workflow. |
| `workflowVendorUnknown` {step, bot} | company unknown for a bot in a rule; advice only since 2026-12-07 | Sonata can't tell which AI company @{{bot}} uses (step {{step}}), so it can't tell whether this check comes from another company. The workflow runs either way. To name it, use a Claude, Codex or Grok bot, or write its model as company/model, for example anthropic/claude-sonnet-4-5. |
| `workflowSameVendor` {step, other, vendor} | same company; advice only since 2026-12-07 | {{step}} and {{other}} both use {{vendor}}. The workflow runs either way, but a check from another AI company catches more mistakes: if you have a bot from another company, choose it for one of them. |

2026-12-07: `workflowVendorUnknown` and `workflowSameVendor` (and Phase 3's
`workflowSameRole`) are advice, not refusals (§3.4), and the texts above are their
current wording. Until then they refused the save, and their texts said the two
steps "must use different AI companies".

`workflowStepNoBot` and `workflowStepInstructionsRequired` no longer apply to
approval steps. Malformed combinations the UI cannot produce (gate fields on an
approval step, a bot on an approval step) reuse `workflowBadDefinition`.

### 4.2 Submission (bridge, English, `ErrorCode::BadRequest`)

- Verdict step with `--outcome`: `Step "Review" reports a verdict, not an outcome. Use --verdict passed, changes_needed, blocked or failed.`
- No verdict: `Step "Review" needs a verdict. Add --verdict with one of: passed, changes_needed, blocked, failed.`
- Evidence missing: `Step "Implement" moves on only with an evidence receipt. Attach it with --receipt <file> and its --file attachments; its verdict is the step's verdict.`
- Disagreement: `--verdict changes_needed differs from the receipt's verdict passed. Send one verdict.`
- `--verdict` on a step without a verdict: `Step "Plan" does not report a verdict. Finish it with sbot result` + today's outcome hint (`prompts::finish_line`). Since 2026-12-09 (§3.9) the step takes `--verdict blocked`, and any other verdict reads `Step "Plan" does not report a verdict; blocked is the only one it takes.` + the finish line. Blocked with `--outcome`: `Step "Plan" stops with --verdict blocked alone. Leave out --outcome.`; against its own receipt's verdict: `--verdict blocked differs from the receipt's verdict passed. Send one verdict.`
- `--decision` outside a workflow step: `--decision is only for a workflow step. Ask the user with sbot ask instead.`
- Option errors reuse `ask_options`.
- `--lesson` (`gates::lesson`, after the step's own checks and coverage). Each but the last ends with `Hand in again without --lesson.`:
  - outside a workflow step: `--lesson is only for the review step of a workflow, and this conversation has no open step.`
  - at a step whose loop keeps no lessons, or a step without a loop: `Step "Review" keeps no lessons.`
  - with another verdict: `A lesson goes only with a passed verdict, not changes_needed.`
  - in round 1: `A lesson is what a change this review asked for taught, so it comes from round 2 on, and this is round 1.`
  - empty once on one line: `The lesson is empty.`
  - over 200 characters once on one line (`envelope::flat`): `The lesson is 201 characters long. Shorten it to one line of up to 200 characters, or hand in again without --lesson.`

  A refused result is not recorded and the run stays where it was.
- Proof of a defect (§3.2). A refused result is not recorded and the run stays where it was.
  - a `failed_as_expected` check where no step proves a defect with it: `A failed_as_expected check shows a defect, so only a step that proves one with a failing test takes it, and step "Fix" doesn't. Record a check that fails as failed, or as failed_before if the setup check saw it fail, and hand in again.` (outside a workflow step: `…, and this conversation has no open step. …`)
  - `fails_first`, no such check: `Step "Reproduce" proves the defect with a test that fails. A passed verdict here needs a receipt with a failed_as_expected check: the command that runs the new test, its exit code, a reason that names the defect, and its output.`
  - `fails_first`, more than one: `Record one failed_as_expected check, for the command that runs the new test; this receipt has 2.`
  - `fails_first`, no candidate: `Sonata could not read the delivery's copy of the code, so it can't tell which commit holds the test. Hand in blocked and say so.`
  - `fails_first`, uncommitted changes: `The copy of the code has changes that no commit holds, so its commit doesn't show what failed. Commit the test, or remove what your run left, then hand in again.`
  - `fails_first`, at the start: `The copy of the code is still at the commit this work started from, so the test isn't committed. Commit the test alone, without a fix, then hand in again.`
  - `fails_first`, a command the setup check saw fail: `` `npm test` already failed before this change, so its failure doesn't show the defect. Run only the new test and record that command. ``
  - `fails_first` at a loop's checker: `Step "Check" confirms the failing test of step "Reproduce", which handed in none. Hand in blocked and say so.` / ``Step "Check" confirms the test step "Reproduce" saw fail: run its command, `npm test -- price.test.js`, and record that command.`` / `Step "Check" confirms the test at the commit where step "Reproduce" saw it fail, 0123456789ab, but the copy of the code is at fedcba987654. A check changes no commits: hand in blocked and say why.`
  - `passes_after`, no proof: `Sonata has no test in this run that failed before the fix: no step proved the defect. Hand in blocked and say so.`
  - `passes_after`, no passed check of the command with its output attached: ``A passed verdict here needs a passed check of `npm test -- price.test.js`, the test that failed before the fix, with its output attached. Run it and record that command.``
  - `passes_after`, no candidate: `Sonata could not read the delivery's copy of the code, so it can't tell which commit the test passes at. Hand in blocked and say so.`
  - `passes_after`, uncommitted changes: `The copy of the code has changes that no commit holds, so its commit doesn't show what passes. If the fix isn't committed, hand in changes_needed; if your run left files, remove them and hand in again.`
  - `passes_after`, the failing commit: `The copy of the code is still at the commit where the test failed, 0123456789ab, so no fix is committed. Hand in changes_needed and say so.`
  - `passes_after`, not its ancestor: `The commit where the test failed, 0123456789ab, is not in the history of the copy's commit fedcba987654: the test's commit was changed or dropped. Hand in blocked and say so.` / Git failed: `Sonata could not tell whether the fix comes after the commit where the test failed: <Git's error>. Hand in blocked and say so.`

  A command a bot recorded is shown in a code span it can't leave (`envelope::code_span`); a commit by its first 12
  characters.

### 4.3 Dispatch and user actions

Dispatch failures pause the run (§3.4). They are never errors. The app's actions refuse with:
`workflowNoApproval` "This run is not waiting for your approval.",
`workflowCommentRequired` "Say what should change.",
`workflowNoDecision` "This run is not waiting for your decision.",
`workflowAnswerRequired` "Write or pick an answer.",
`workflowOwnVerdict` "This step must report its own verdict. Remind the bot or stop the run."
**Check again** on a still-invalid pair returns `workflowSameVendor`/`workflowVendorUnknown`.
(2026-12-07: no longer; Check again opens the step whatever companies the bots
use, §3.4.)

## 5. UI

PM language throughout: "AI company", "verdict", "evidence", "round", "approve".
Never "receipt", "candidate", "parent", "vendor" or "gate".

### 5.1 Workflow editor (`app/src/components/WorkflowEditor.tsx`)

Step panel (`:347-379`):
- **Who does this step:** "A bot" / "You approve". "You approve" hides the bot
  and checks, renames Instructions to "What to check (optional)", and
  labels/creates the two arrows. The canvas node shows a person icon.
- **Checks** section for bot steps (next to the automatic review checkbox at `:365`):
  - "Reports a verdict (Passed, Changes needed, Blocked, Failed)". When on,
    another checkbox appears: "Requires test evidence (for code changes)".
  - "Reviews another step: [— / step]" with "Rounds before asking you: [3]".
    Choosing a step labels the forward arrow Passed, adds the Changes needed
    arrow back to that step, and ticks the next option.
  - "Must use a different AI company than: [steps]". It shows each bot's company
    (via the TS `vendorOf` port) and warns inline when they match. (2026-12-07:
    "Ideally a different AI company than"; the warning is advice in amber, and
    the workflow saves with it, §3.4.)
- Arrow panel (`:381-391`): verdict and approval steps get a dropdown of the
  allowed words instead of free text. Edge labels show the localized words.
- Client checks in `workflowProblems` (`app/src/workflows.ts:46`) mirror §4.1,
  using the same error keys, for instant feedback. (2026-12-07: the company
  rules moved to `workflowAdvice`, which never turns Save off.)

### 5.2 Board and task dialog

`WorkflowPause.tsx` (used by `TaskCard.tsx:123` and `TaskDrawer.tsx:272`)
renders one block per pause kind:

- **approval:** "Needs your approval: Approve spec". It lists the files (open or
  reveal via the existing `api.openAttachment(request_message_id, i)`) and the
  "what to check" text, or the result text when there are no files. A "Changed
  since you approved it: spec.md" banner shows for re-approvals. Then a note
  field and **Approve** / **Request changes** (the note is required for changes).
- **decision:** "Review spec needs your decision", the question, one button per
  option, "Other answer…" text, and **Answer**. The bot's result is available
  under "Why".
- **review_rounds:** "Changes requested, round 3 of 3. The reviewer still asks
  for changes." **Allow another round**, [**Continue anyway**], **Stop the run**.
- **verdict:** "Implement reported Blocked." **Ask @writer to try again** (optional note), **Stop**.
- **not_independent:** "Review and Write both use Anthropic. They must use
  different AI companies. Change one of the bots, then check again."
  **Check again**, **Stop**. (2026-12-07: only a run an earlier version paused
  shows it, now as "An earlier version of Sonata paused Review because it and
  Write both use Anthropic. Sonata no longer waits for this: choose Check again
  to go on."; §3.4.)

The card line (`glanceLine`, `app/src/workflows.ts:553`) adds the round while a
loop runs: "Review spec (@reviewer) · round 2 of 3". `stateText`
(`TaskCard.tsx:53-58`) uses the pause text for Needs you cards. `api.ts` gains
`answerApproval`, `answerDecision`, `retryStep` (and `continueAnyway`), the new
`PauseReason` members and the `RunGlance` fields.

### 5.3 Overview and notifications

`ProjectOverview.tsx` already lists items that need attention
(`needsAttention`, `projectProgress.ts:10`). For items with `waiting`, the row
shows the pause text ("Needs your approval: Approve spec") and renders
`WorkflowPause` inline, so you can approve from the Overview. Delivery-specific
progress (`deliveryView`) is untouched until Phase 3. Native notifications
(`app/src-tauri/src/notify.rs:71-85`, an exhaustive match) get the five new kinds.

### 5.4 New locale keys (en, es, de, fr; `app/src/locales.test.ts` lists codes)

- `workflowEditor.`: `who`, `whoBot`, `whoApproval`, `approvalHint`, `whatToCheck`,
  `checks`, `reportsVerdict`, `requiresEvidence`, `reviews`, `reviewsNone`,
  `maxRounds`, `independentOf`, `companyOf`, `companyUnknown`,
  `arrowVerdictHint`, `arrowApprovalHint`.
- `verdict.`: `passed`, `changes_needed`, `blocked`, `failed`;
  `approval.`: `approved`, `changes_requested`.
- `board.`: `workflowPaused_{approval,decision,review_rounds,verdict,not_independent}`,
  `workflowApprove`, `workflowRequestChanges`, `workflowApprovalNote`,
  `workflowChangesComment`, `workflowApprovalFiles`, `workflowApprovalText`,
  `workflowApprovalChanged`, `workflowAnswer`, `workflowOtherAnswer`, `workflowWhy`,
  `workflowTryAgain`, `workflowTryAgainNote`, `workflowCheckAgain`,
  `workflowContinueAnyway`, `workflowContinueNote`, `workflowRound`.
- `notifications.workflowPaused_` + the same five kinds.
- `system.` (add to `SYSTEM_CODES`): `workflow_approval_requested`,
  `workflow_approved`, `workflow_changes_requested`, `workflow_decision_answered`.
- `errors.` (add to `ERROR_CODES`): the 10 codes of §4.1 and the 5 of §4.3.

## 6. Bridge and CLI

- `BridgeCommand::Result` (`bridge-proto/src/lib.rs:91-99`) gains
  `#[serde(default, skip_serializing_if = "Option::is_none")] verdict: Option<receipt::Verdict>`
  and `decision: Option<DecisionRequest { question: String, #[serde(default)] options: Vec<String> }>`.
  It later gained `lesson: Option<String>` (compounding.md §2.1), also left out
  when unset.
- **Protocol 3.** `GATES_PROTOCOL_VERSION = 3`. `protocol_version()` (`lib.rs:8-19`)
  returns 3 when `verdict`, `decision` or `lesson` is set, so other calls keep 1 or 2. The
  engine check (`engine/messaging.rs:120`) accepts through a new
  `SUPPORTED_PROTOCOL_VERSION = 3`. This bump is required because `BridgeCommand`
  has no `deny_unknown_fields`: 1.0.17 would otherwise drop the new fields and
  route the result as an ordinary one. Now it answers `UnsupportedVersion`
  ("this command requires 3 and the app supports through 2"). An older `sbot`
  against a newer app still works: verdict steps with evidence accept `--receipt`
  (protocol 2), and plain `--verdict` needs the bundled, matching `sbot`.
- `sbot result` (`crates/sbot/src/main.rs:60-69,426-431`) gains
  `--verdict <passed|changes_needed|blocked|failed>` (clap value enum),
  `--decision <TEXT>` and `--option <TEXT>` (repeatable, only with `--decision`).
  `--lesson <TEXT>` came with the lessons (§3.3); `sbot` sends it as written
  and the engine checks it.
- No command to approve, answer or override. Those exist only as Tauri commands.
- Receipts stay at `RECEIPT_VERSION` 1. The only change is the relaxed
  `review_round` range (§3.3). `docs/development/receipt-contract.md` gets a
  paragraph saying a verdict step's routing uses its own receipt's verdict, and
  that the engine, not the receipt, counts rounds.
- Prompts (`workflow/prompts.rs:13-46`): `finish_line` takes a
  `Finish::Outcomes(..) | Finish::Verdict{arrows, evidence, round}` and says what
  each verdict does ("passed moves on to Approve spec; changes_needed sends the
  work back to Write spec (round 2 of 3); blocked or failed stops the run for the
  user"). It also explains `--decision`. `reminder_body` and `open_step_line` use
  it, and `visit_body` gains the "Settled by the user" section.

## 7. Out of scope and later phases

- **Phase 2 (project delivery settings):** roles mapped to bots and validated
  for independence once, per project (2026-12-07: advice only, see §3.4);
  engine-managed worktrees. These make it possible to bind approvals to
  repository files (path + git blob hash) and detect on-disk edits. Also:
  evidence retention and cleanup, and warnings when editing a bot that breaks a
  workflow's rule.
- **Phase 3 (Development Delivery rebuilt):** Quick fix (implement → review
  loop), Feature (spec → review loop → approve spec → implement → review loop)
  and Large (Feature + parallel breakdown) become plain workflows. Each
  `coordinator.py` rule maps to a primitive: approve-with-hash → approval step;
  `review_slot` cap → `review.max_rounds`; `family()` → `independent_of`;
  accept-only-passed → verdict arrows + `evidence: receipt`; ask the user →
  decisions. `coordinator.py` and `state.json` retire, and the Overview reads
  approvals, visits and verdicts. A receipt v2 can make `candidate` optional
  (non-code evidence) and let the engine stamp `scope_key`/`review_round`.
- **Not in Phase 1:** several approvers or roles, approval expiry, risk-tiered
  reviewer counts (0/1/3), gates on plain (non-workflow) tasks, gates in
  onboarding proposals, and a generic (non-git) evidence format.

## 8. Implementation tasks

Land them in order. Each keeps `cargo test --workspace`, `npm --prefix app test`
and `npm --prefix app run build` green. Ship no release until task 8 has landed.

**T1. Gate model and save-time validation.** Definitions can express gates and
are validated. Nothing runs differently yet.
*Files:* `model.rs`, `workflow/mod.rs`, new `workflow/gates.rs` (`vendor`,
`Roster`, `required_format`, `follow_verdict`), `engine/workflows.rs`
(`check_runnable`, `checked_workflow`), `refusal.rs`, `errors.*` in four
locales, `locales.test.ts`, and the 18 `Step {…}` literals in tests (add a
`Step::bot(id, name, bot_id)` helper).
*Tests first:* one case per §4.1 code in `each_rule_has_its_refusal`; old step
JSON loads, a plain step serializes without new keys, and a gated step
round-trips; `required_format`; `vendor` against `tests/fixtures/vendors.json`;
in `tests/workflows.rs`, save refuses a same-company pair and start refuses
after a bot edit (2026-12-07: advice only, see §3.4).
*Verify:* `cargo test -p sonata-core --lib workflow`,
`cargo test -p sonata-core --test workflows`, `npm --prefix app test -- locales`.

**T2. Plain text, config files, import and install.**
*Files:* `workflow/text.rs`, `config_file.rs`, `engine/config_transfer.rs`,
`engine/config_transfer/workflow.rs`, `bundled/master/playbook.md`.
*Tests first:* text round-trips approval and review steps, and a gate-free
definition prints exactly as before; parse errors; a gate-free export keeps
version 1/2 and the same YAML, a gated one writes 3, and `from_yaml` refuses 4;
import keeps the gates; a provider choice that puts writer and reviewer at one
company makes the row `Invalid` with `workflowSameVendor` (2026-12-07: advice
only, see §3.4); the built-in pack preview is unchanged.
*Verify:* `cargo test -p sonata-core --test config_transfer --test workflow_transfer --test builtin_pack`,
`cargo test -p sonata-core --lib workflow::text config_file`.

**T3. Verdict routing, evidence, review rounds, independence at dispatch.**
This is the largest task; split it at the review-loop boundary if needed.
*Files:*
- storage: `store.rs` (migration 19, `VISIT_COLUMNS`, `RunThen`,
  `pause_runs_missing_a_session`, `stop_run_conn`) and new `store/gates.rs`;
- model and routing: `model.rs`, `workflow/gates.rs` (`next`),
  `workflow/prompts.rs`;
- engine: `engine/workflows.rs` (`move_on`, `run_then`, `another_round`,
  `pick_outcome`, `run_glance_of`), new `engine/gates.rs` (`retry_step`),
  `engine/asking.rs`;
- tasks: `store/work_items.rs` (held columns, `complete`) and
  `store/orchestration.rs`;
- protocol: `bridge-proto` (`verdict`, protocol 3, round range) and
  `engine/messaging.rs`;
- `notify.rs`.

*Tests first:* unit tests of `gates::next` for each row of §3.1/§3.2 and for
rounds per pass. In a new `tests/gates.rs`: each §4.2 refusal leaves the run
unmoved; `changes_needed` loops, pauses at 3/3, and another round continues;
`blocked` pauses and `retry_step` opens visit n+1; a mid-run bot edit pauses
`not_independent` (2026-12-07: advice only, see §3.4); a held result keeps its
verdict; `--verdict blocked` to Done finishes the item `blocked`; a v18 database
migrates.
*Verify:* `cargo test -p sonata-core`, `cargo test -p bridge-proto`.

**T4. Approval steps and freshness.**
*Files:* `workflow/gates.rs`, `store/gates.rs`, `engine/gates.rs`
(`answer_approval`), `engine/workflows.rs` (`visit_open`, `finished_message`,
glance), the Tauri `answer_approval` command, and `system.*` codes.
*Tests first:* the pause carries the source snapshots and their hashes; Approve
records the user, time and hashes and routes `approved`; Request changes needs a
comment, routes back and resets rounds; a later `spec.md` with another hash
outdates the approval and re-approval resumes at `resume_to`; no finish on an
outdated approval; Stop withdraws it; it survives `relaunch` and
`pause_runs_missing_a_session`; inside an orchestration the parent shows
`needs_you` and the coordinator cannot approve.
*Verify:* `cargo test -p sonata-core --test gates --test orchestration --test workflows`.

**T5. Decisions.**
*Files:* `bridge-proto` (`decision`), `engine/asking.rs`, `store/work_items.rs`,
`store/gates.rs`, `engine/gates.rs` (`answer_decision`), `workflow/prompts.rs`,
and the Tauri `answer_decision` command.
*Tests first:* a decision pauses the run; the answer routes along the verdict and
reaches the next and later prompts; blocked plus an answer re-runs the step; an
answer at 3/3 continues; a held decision pauses on release; `--decision` outside
a step is refused.
*Verify:* `cargo test -p sonata-core --test gates`, `cargo test -p bridge-proto`.

**T6. CLI and documents.**
*Files:* `crates/sbot/src/main.rs`, `crates/sbot/tests/cli.rs`,
`docs/development/receipt-contract.md`, `bundled/master/playbook.md`.
*Tests first:* `--verdict changes_needed --decision Q --option A --option B`
sends protocol 3; a plain `sbot result` stays at 1; `--option` without
`--decision` and an unknown verdict word are usage errors.
*Verify:* `cargo test -p sbot`, `cargo test --workspace`.

**T7. Workflow editor.**
*Files:* `WorkflowEditor.tsx`, `app/src/workflows.ts` (`workflowProblems`,
`vendorOf`, `applyReview`), `api.ts` types, locales.
*Tests first:* "You approve" creates both arrows; "Reviews" adds the loop arrow;
the same-company warning shows; save sends the §2.1 shape; `vendorOf` matches
the shared fixture; every §4.1 rule is mirrored.
*Verify:* `npm --prefix app test`, `npm --prefix app run build`.

**T8. Board, task dialog, Overview.**
*Files:* `WorkflowPause.tsx`, `TaskCard.tsx`, `TaskDrawer.tsx`,
`ProjectOverview.tsx`, `glanceLine`, the `api.ts` actions, the Tauri
`retry_step` command, `WorkItem.waiting`, locales.
*Tests first:* each pause kind renders its buttons; Request changes is disabled
without a note; an approval pause sits in Needs you; the Overview approves
inline; `list_work_items` fills `waiting`.
*Verify:* `npm --prefix app test`, `npm --prefix app run build`,
`cargo test --workspace`, and a manual run of write → review loop → approve with
an isolated `SONATA_DATA_DIR`.

## 9. Open questions for the product owner

The product owner confirmed all five recommendations below at the Phase 1 review;
they are decisions, no longer provisional. Q3 and Q4 continue in Phase 2
(`delivery-settings.md`).

1. **May you override a reviewer when rounds run out ("Continue anyway", with a
   required note)?** *Recommend yes, for Changes needed only.* Never for
   Blocked/Failed, which mean the work did not happen. The override is recorded
   (`workflow_decisions.kind='override'`) and shown in the run history.
2. **Do review rounds restart after you press Request changes at an approval?**
   *Recommend yes.* Your request is new work. Bot-only loops never reset.
3. **Is it enough, in Phase 1, to detect approved files that change when a bot
   hands them in again (matched by file name), and to leave on-disk watching to
   Phase 2's managed worktrees?** *Recommend yes.* Watching bot folders now would
   raise false alarms when a bot reuses a file name for another task.
4. **Should editing a bot be refused when it breaks a workflow's "different AI
   company" rule?** *Recommend no.* Allow the edit, pause affected runs with
   "Check again", and add a warning in the bot editor in Phase 2.
5. **Should Sonata recognize a bot's company from model names (claude-…, gpt-…,
   o3…, grok-…, gemini-…) and gateways (openrouter/anthropic/…), beyond the
   coordinator's rules?** *Recommend yes.* It fixes Cursor and OpenRouter bots
   that are blocked today, and unknown names still get a clear message.
