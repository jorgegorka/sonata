# Development receipt contract (version 3)

Updated steps require version 3 over bridge protocol 5. Keep the version 2 fields below, omit candidate, scope_key and review_round and add a quality object. Old steps and independent plan review keep their saved contract.

## Live verification

Use quality.scenarios, an array of objects with stable id, surface (browser, api, runtime or download), expected, observed, journey, logs, status and evidence (attached runtime files). Describe actions, redirects and resulting state. Include console and network for browser journeys, contents for downloads. Inspect data for missing, duplicate or extra rows. State unavailable diagnostics explicitly. A writer can record blocked with expected and observed explaining the gap. A passing independent verdict must verify that same scenario against the same candidate. When there is no observable behavior, give quality.no_live_reason instead. Use --verdict blocked when evidence is unavailable.

## Responses and decisions

Use a version 3 define_spec receipt with specs and a check citing the attached specification. For an unresolved product question use --verdict blocked and a blocked receipt with quality.question containing owner, question and recommendation. Incorporate the answer before requesting review. Prefix inferred requirements with [inferred] after the bold ID.

Every implementation receipt includes quality.risk with category (documentation, wording, presentation or mandatory) and reason. A missing assessment requires independent review. Defect writers and confirmers give quality.diagnosis and one scenario per reported surface. Use failed_as_expected before the fix and passed afterward. Reproduce the same scenarios at every step.

Review steps use quality.findings. Each entry contains id, severity (critical, major or suggestion), basis (regression, requirement, style, pre_existing or speculation), scenario, location, consequence, correction, evidence and, if applicable, requirement (R ID). Only changes_needed carries blockers. Attach local evidence using --file for every cited path. In quality.responses answer every open blocker by id, status and reason. Writers use corrected or disagree. Reviewers use resolved or open, include the identical scenario, regressions and evidence, and repeat open findings. After two disagreements, wait for user guidance and independently review again. Use --verdict blocked without an arrow if required evidence is unavailable.

Example writer receipt for an isolated documentation change

{"version":3,"stage":"implement_change","verdict":"passed","specs":[],"checks":[{"name":"tests","command":"npm test","exit_code":0,"status":"passed","evidence":["/full/path/test.log"]}],"coverage":[],"quality":{"risk":{"category":"documentation","reason":"Only README prose"},"no_live_reason":"No application behavior changed"}}

## Version 2 base fields

Sonata remains the orchestrator. Its existing parent review (`awaiting_review` and
`reviews`) decides whether a child is accepted. A receipt records evidence; it is
not a second acceptance decision, and its verdict advances a workflow only at a
step that reports a verdict (see "Workflow verdict steps").
Two engine rules follow from the child's own latest receipt (never one inherited
from a prerequisite or child): a parent cannot accept a `blocked` or `failed`
result as succeeded, only reject it; and a board task or standalone workflow whose
own receipt is `blocked` or `failed` finishes with that outcome instead of success.

## Independent implementation plan review

Only the assigned review conversation submits a version 2 `review_plan` receipt.
Use `sbot result --receipt receipt.json --file inspection.md`. On stdin supply a JSON object with a nonempty
`summary` and an array of `findings`. Each finding has a severity (`critical`, `major` or `suggestion`),
arrays of task keys (`tasks`) and qualified IDs (`requirements`), and strings for `problem`,
`consequence`, `evidence` and `recommendation`. Cite the source files and lines inspected.
Use `changes_needed` for any critical or major issue, `passed` for suggestions only or no findings,
and `blocked` with a reason when access or information is missing. Attach inspection notes as check evidence
unless blocked. Leave implementation coverage empty. Sonata records the reviewer, round and exact draft.
A plan pass enables user approval only.

## Submission and identity

`sbot result --receipt receipt.json --file evidence.txt` reads the human report
from stdin. `sbot orchestration finish` accepts the same optional receipt.
Existing callers without receipts remain supported. The Development pack's review
and check steps move on only with a receipt (see "Workflow verdict steps"). A
step that cannot produce honest evidence hands in `blocked` with `--verdict`
alone and says why; the run then stops for the user.

A legacy receipt has `version: 2`, a `stage`, a `verdict`, `specs`, `checks`,
`coverage`, an optional `candidate`, and optional `limitations` (defaults to an
empty list). It gives only what the bot knows; Sonata records the rest itself (see
"What Sonata records"). A version 2 receipt leaves `scope_key` and `review_round`
out: Sonata refuses one that has either with "Sonata records the review round.
Leave scope_key and review_round out of a version 2 receipt." Stages are
`define_spec`, `review_spec`, `review_plan`, `break_down_spec`, `implement_change`,
`review_change`, `verify_completion`, `prepare_pr`, `deliver_batch`, and
`qa_probe`. Verdicts are `passed`, `changes_needed`, `blocked`, and `failed`.
Successfully reporting findings is a completed review execution; it does not mean
the reviewed code was accepted.

Candidate identity contains the original `repository`, canonical `worktree`,
`branch`, `base_sha`, `head_sha`, and reported `dirty` state. These are agent
claims. The parent checks the actual repository before acceptance and rejects a
receipt for another worktree, branch, revision, or spec snapshot. The core does
not execute receipt commands. It runs Git only to manage Sonata's copies of the
code: the project's branch that deliveries take turns on, and the copy of its
own that the setup check, or a delivery started with an earlier version of
Sonata, works in. It also runs Git to read a copy's commit for a receipt's
stamp.
When a receipt gives a candidate, both paths must be absolute and commit hashes
contain exactly 40 or 64 hexadecimal characters. The CLI uses bridge protocol 4
for a version 2 receipt, so an older app refuses it instead of silently dropping
the evidence or misreading a receipt without a candidate; calls without a
receipt remain on protocol 1.

Each spec reference contains an `id` and the attached `file` path. A check records
`name`, optional `command` and `exit_code`, `status` (`passed`, `failed`, `skipped`,
`blocked`, `failed_before`, or `failed_as_expected`), evidence references, and a
reason for a skipped or blocked check.
A coverage entry records `spec_id`, `requirement_id`, status and evidence. IDs
are qualified by spec: `delivery:R1` and `login:R1` are different requirements.
A pass must have evidence; a skipped/blocked item explains why it was not run.
An executed command (passed or failed) requires `exit_code`; a passing command
must exit with 0. A failed check whose command exited 0 explains the failure in
`reason`. A `passed` verdict cannot include failed or blocked checks or coverage,
and it needs at least one passed or `failed_as_expected` check backed by an
attached local file; links alone or skipped checks cannot make a receipt pass. Requirement IDs start with `R`, then a digit, then optional
letters or digits (for example `R1`, `R12`, `R2a`).

Local evidence references must resolve to a file supplied with `--file`. They
cannot point to an unattached file, directory, or an arbitrary path on another
bot's computer. HTTP(S) references are retained as external, unverified links.
Relative references resolve against the directory where `sbot` runs. The engine
binds source references to its copied attachments and stamps a unique
receipt ID, submission time, bot, session, and the bot's configured provider/model
at submission. This records configuration, not a provider-side model attestation.
It computes SHA-256 from the copied
bytes. Agent-provided hashes cannot become engine-recorded facts.

## A check that failed before the change

`failed_before` marks a check that fails as it already did before the change, for
example a known failing test the request leaves alone. It is for checks only: a
requirement is never `failed_before`. It needs its `command`, its `exit_code`, a
`reason` that names what fails (the failing tests), and an attached local file
with the output. A `passed` verdict may include `failed_before` checks, never
`failed` or `blocked` ones, and still needs a passed check backed by a local file.
If the change broke the check, it is `failed` and the verdict `changes_needed`;
a bot that can't tell hands in `blocked` and says why.

The bot can't know the project's history, so `sbot` accepts `failed_before` and
Sonata holds it against the project's setup check when the receipt is handed in,
at a workflow step or not. The latest setup check, finished and for the Delivery
setup saved now, must have recorded a check of the same name (case aside) as
`failed`, with the same command (spacing aside). A check the setup check saw pass,
could not run, skipped or never ran may have been broken by the change, so Sonata
refuses the receipt, for example: "Sonata has no record that `npm test` failed
before this change: the setup check recorded `tests` as passed. Record the check
as failed and hand in changes_needed if the change broke it, or blocked if you
can't tell, and say why." The setup check reports its `tests` as `failed` when the
tests ran and some failed, naming them, and as `blocked` when they could not run.
Delivery setup shows the first as a notice that deliveries rely on, the second as
a problem. Where a passed review or check is shown, the Overview and the receipt
view say plainly: "Passed. 1 check already failed before this change: tests",
with the bot's reason quoted as its own words.

## A test that shows the defect

`failed_as_expected` marks a check that fails, where failing is the point: a new
test that shows the defect it was written for. It is for checks only: a
requirement is never `failed_as_expected`. It needs the `command` that runs the
test, its nonzero `exit_code`, a `reason` that names the defect it shows, and an
attached local file with the output. A `passed` verdict may include it, and it
backs the verdict as a passed check does. `sbot` validates it with the same code.

Sonata takes it only at a workflow step that proves a defect with a test that
fails first (`proves: fails_first`). Anywhere else, at another step or outside a
workflow step, the receipt is refused, so that no result can hide a failure
behind it: "A failed_as_expected check shows a defect, so only a step that
proves one with a failing test takes it, and step "Fix the defect" doesn't.
Record a check that fails as failed, or as failed_before if the setup check saw
it fail, and hand in again."

A passed verdict at such a step proves the defect from the receipt and the
commits. The receipt has one `failed_as_expected` check, and Sonata read the
copy of the code clean at a commit after the one the work started from: a
commit holds the test. When Sonata could not read the copy (separate
copies off, or Git failed), it can't tell the commit, and the bot hands in
`blocked`. The project's setup check must not have recorded
the same command `failed` (spacing aside): "`npm test` already failed before this
change, so its failure doesn't show the defect. Run only the new test and record
that command." A step that checks the reproduction reruns the same command at
the same commit. Later, a step that proves the test passes after the fix
(`proves: passes_after`) needs a passed check of that command with its output
attached, on a clean copy at a later commit that the failing one leads to. If
the fix also changed the test's files, Sonata records them and refuses nothing
for it.

## A change that asks for no review

Where Delivery setup allows it, a task may ask for no review of its change. The
updated pack also requires a matching low-risk diff assessment, complete proof and no unresolved review. The writer’s
receipt of the test run stands in for the review when its stage is
`implement_change`, its verdict `passed`, and it has a `passed` check whose
`command` is the Delivery setup's test command (spacing aside), with its exit
code and an attached local file with the output. Sonata must also have read the
copy of the code clean when the receipt was handed in: commit your work first.
Sonata reads the copy again when the review would start, and it must still be
clean at that commit, so run the tests once your subtasks are done: a subtask
that commits after your test run, while Sonata holds your result, brings the
review back. Sonata then records the review as skipped, with that receipt as its
evidence, and follows the same arrow while reporting the skip. Otherwise the review runs
as usual, and the task's chat says why.

## What Sonata records

On a receipt handed in at a workflow step, Sonata records a stamp beside the
receipt, never taken from the bot:

- the run and the step's name;
- for the review step of a review loop, the scope `<run id>/<review step id>` and
  the review round, counted as the run's view counts it;
- when the run's delivery works in Sonata's copy of the code, the candidate as
  Sonata reads it there: the repository, the copy and its branch, from Sonata's
  record of the copy; as its base, the commit the delivery started from on the
  project's branch, or for a delivery with a copy of its own, that copy's base;
  and the copy's commit and whether it has uncommitted changes
  (`git rev-parse --verify HEAD` and `git --no-optional-locks status --porcelain`
  in the copy, with hooks off);
- at a step that proves a defect, when its verdict passed: the proof Sonata
  checked, that is the command of the test that failed before the fix and the
  commit where it failed, and after the fix, the commit where it passes and the
  test's files that the fix changed again.

For a delivery that started with separate copies off, Sonata records no
candidate: it runs no Git in the user's own checkout for this, so no step can
prove a defect there, and Sonata starts no workflow that proves one without a
copy. A delivery that already worked in Sonata's copy when separate copies were
turned off keeps getting the candidate from that copy, and its steps prove a
defect there. When Git
fails, Sonata records the receipt without a candidate and logs why; the bot's
result stands. A receipt handed in outside a
workflow step has no stamp, and neither do receipts recorded before stamps
existed. The receipt view shows the stamp under "Recorded by Sonata" and the bot's
own candidate, scope and round, if it gave any, under "Reported by the bot".

## Workflow verdict steps

A workflow step that reports a verdict (`Verdict: required`, `Verdict: with
evidence`, or a `Reviews:` step) routes on the verdict of its own receipt in
this result (never one inherited from a prerequisite or child), else on
`sbot result --verdict <verdict>`.
When both are given they must agree. The step follows the arrow named by the
verdict; a verdict without an arrow stops the run for the user.

`--verdict` without a receipt is accepted on a step that does not require
evidence, and for a verdict that has no arrow, typically `blocked` or `failed`
with the explanation in the result text. A step that requires evidence refuses
it for a verdict that has an arrow: that verdict moves the work on only with a
valid receipt.

The engine, not the receipt, counts review rounds, from the run's history. A
result with `--verdict`, `--decision` or `--lesson` uses bridge protocol 3, so an
older app refuses it instead of routing it as a plain result. A result needs the
newest protocol any of its parts needs: with a version 2 receipt, protocol 4, or version 3, protocol 5.

## Snapshot and storage

Copy evidence before storing or holding a result. Every copied attachment and
spec/task input gets its own SHA-256. A later edit or deletion of the source file
must not affect a held result, parent review, prerequisite handoff, or restored
history. Copy/validation/storage failure must leave no accepted partial result.

Keep each source receipt independently, including its original submission and
artifact identity. Workflow and aggregate results carry source receipts without
synthesizing a collective pass. Propagation covers standalone task results,
workflow steps, aggregate completion, held results, parent review, prerequisite
handoffs, restart, and archive/restore. Legacy attachments with no hash and
legacy results with no receipt remain readable and visibly unverified. Reopening
a task clears its current result and receipts while retaining historical messages.
Discarded/replaced held snapshots remain on disk until a later startup. Only at
startup, before any result can be handed in, the engine removes the snapshot
folders that no stored record names, once they are older than the running engine
and a seven-day grace period. A database or read error removes nothing.

Before upgrading an existing database, create `sonata.db.receipts.bak` using the
existing SQLite backup convention. A backup failure aborts migration.
The migration also removes legacy held results left behind by completed or
cancelled owners with no active batch. This repair runs once, independently of
wall-clock timestamps; active batches retain their evidence.

## Development routes

The Development pack's routes, `Dev: Quick fix`, `Dev: Fix a defect`,
`Dev: Feature` and `Dev: Large feature`, are plain workflows. Their steps take
their bots from the project's Delivery setup, and Sonata enforces their rules:
review rounds, the user's approval of the spec, and at Check the requirements a
passed receipt that covers every requirement the user approved. Sonata
recommends, but doesn't require, a reviewer and a tester from another AI company
than the writer; with bots of one company the routes run the same. A spec is a
file a receipt lists in `specs`; the approval step asks the user about the spec
the review named. Writers commit in Sonata's copy of the code and never
push; reviewers and testers change no files in it.

In `Dev: Fix a defect`, Reproduce the defect hands in a receipt at stage
`implement_change` with the new test's run as a `failed_as_expected` check, and
Check the reproduction one at stage `review_change` with the same command rerun
at the commit Sonata names, plus a `review` check. Review the fix hands in its
`review_change` receipt with a passed check of that command. Fix the defect hands
in no receipt.

## Earlier Deliver batches

Batches started with `Dev: Deliver batch` from the Development pack of Sonata
1.0.15 to 1.0.17 follow their coordinator's own rules. It makes its own worktree
and branch, schedules review loops with its own scope keys and at most three
rounds, checks that the writer and the reviewer use different model families,
and requires complete final coverage before it reports success. Their receipts
read as before.

Version 1 is still accepted, with its own rules. A version 1 receipt must give its
`candidate`. Review stages also require `scope_key` and `review_round` (1 or
more); only `review_spec`, `review_change`, and `verify_completion` accept a
`review_round`, and other stages must omit it. These batches keep sending
version 1: their coordinator checks a child's candidate, scope and round itself.
Since the engine counts review rounds from the run's history (see "Workflow
verdict steps"), a version 1 receipt's `review_round` is any whole number from 1
and does not limit the rounds; the coordinator caps its own review loops. The
CLI uses bridge protocol 2 for a version 1 receipt, so an older app refuses it
instead of silently dropping the evidence.
