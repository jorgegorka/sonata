# Development receipt contract (version 2)

Sonata remains the orchestrator. Its existing parent review (`awaiting_review` and
`reviews`) decides whether a child is accepted. A receipt records evidence; it is
not a second acceptance decision, and its verdict advances a workflow only at a
step that reports a verdict (see "Workflow verdict steps").
Two engine rules follow from the child's own latest receipt (never one inherited
from a prerequisite or child): a parent cannot accept a `blocked` or `failed`
result as succeeded, only reject it; and a board task or standalone workflow whose
own receipt is `blocked` or `failed` finishes with that outcome instead of success.

## Submission and identity

`sbot result --receipt receipt.json --file evidence.txt` reads the human report
from stdin. `sbot orchestration finish` accepts the same optional receipt.
Existing callers without receipts remain supported. The development bundle
requires them for acceptance and leaves automatic child review disabled. If
identity cannot be truthfully established, a coordinated child may return a
receipt-less blocked explanation; its parent must resolve the missing context
before accepting evidence.

A receipt has `version: 2`, a `stage`, a `verdict`, `specs`, `checks`,
`coverage`, an optional `candidate`, and optional `limitations` (defaults to an
empty list). It gives only what the bot knows; Sonata records the rest itself (see
"What Sonata records"). A version 2 receipt leaves `scope_key` and `review_round`
out: Sonata refuses one that has either with "Sonata records the review round.
Leave scope_key and review_round out of a version 2 receipt." Stages are
`define_spec`, `review_spec`, `break_down_spec`, `implement_change`,
`review_change`, `verify_completion`, `prepare_pr`, `deliver_batch`, and
`qa_probe`. Verdicts are `passed`, `changes_needed`, `blocked`, and `failed`.
Successfully reporting findings is a completed review execution; it does not mean
the reviewed code was accepted.

Version 1 is still accepted, with its own rules. A version 1 receipt must give its
`candidate`. Review stages also require `scope_key` and `review_round` (1 or
more); only `review_spec`, `review_change`, and `verify_completion` accept a
`review_round`, and other stages must omit it. The Development pack's coordinator
(`Dev: Deliver batch`) checks a child's candidate, scope and round itself, so bots
working for it keep sending version 1.

Candidate identity contains the original `repository`, canonical `worktree`,
`branch`, `base_sha`, `head_sha`, and reported `dirty` state. These are agent
claims. The parent checks the actual repository before acceptance and rejects a
receipt for another worktree, branch, revision, or spec snapshot. The core does
not execute receipt commands. It runs Git to display Overview progress, to
manage delivery copies, the separate copies of the code that delivery tasks work
in, and to read a copy's commit for a receipt's stamp.
When a receipt gives a candidate, in either version, both paths must be absolute
and commit hashes contain exactly 40 or 64 hexadecimal characters. The CLI uses
bridge protocol 2 for a version 1 receipt and protocol 4 for a version 2 receipt,
so an older app refuses them instead of silently dropping the evidence or
misreading a receipt without a candidate; calls without a receipt remain on
protocol 1.

Each spec reference contains an `id` and the attached `file` path. A check records
`name`, optional `command` and `exit_code`, `status` (`passed`, `failed`, `skipped`,
or `blocked`), evidence references, and a reason for a skipped or blocked check.
A coverage entry records `spec_id`, `requirement_id`, status and evidence. IDs
are qualified by spec: `delivery:R1` and `login:R1` are different requirements.
A pass must have evidence; a skipped/blocked item explains why it was not run.
An executed command (passed or failed) requires `exit_code`; a passing command
must exit with 0. A failed check whose command exited 0 explains the failure in
`reason`. A `passed` verdict needs at least one passed check backed by an attached
local file; links alone or skipped checks cannot make a receipt pass. Requirement IDs start with `R`, then a digit, then optional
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

## What Sonata records

On a receipt handed in at a workflow step, Sonata records a stamp beside the
receipt, never taken from the bot:

- the run and the step's name;
- for the review step of a review loop, the scope `<run id>/<review step id>` and
  the review round, counted as the run's view counts it;
- when the run's delivery works in its own copy of the code, the candidate as
  Sonata reads it there: the repository, the copy, its branch and its base from
  Sonata's record of the copy, and the copy's commit and whether it has
  uncommitted changes (`git rev-parse --verify HEAD` and
  `git --no-optional-locks status --porcelain` in the copy, with hooks off).

With separate copies off, Sonata records no candidate: it runs no Git in the
user's own checkout for this. When Git fails, Sonata records the receipt without
a candidate and logs why; the bot's result stands. A receipt handed in outside a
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
version 1 receipt's `review_round` is therefore any whole number from 1 and does
not limit the rounds; the development coordinator still caps its own review loops
(see "Coordinator policy"). A result with `--verdict` or `--decision` uses bridge
protocol 3, so an older app refuses it instead of routing it as a plain result. A
result needs the newest protocol any of its parts needs: with a version 2 receipt,
protocol 4.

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

## Coordinator policy

Commit specs at `.sonata/specs/<id>.md` on the feature branch and attach their
approved snapshots to every relevant child. Stable R-IDs map task criteria to
spec requirements. A changed spec hash invalidates earlier approval.

Create a batch worktree and branch before dispatch. Persist original repository,
canonical worktree, branch, base SHA, approved spec hashes, and publication
permission. Every child (including review, correction and capability probes)
receives that context. Explicit task worktree guidance overrides the default
project folder. This is routing and acceptance policy, not a filesystem sandbox.
The main checkout is not part of the batch. The user may commit, switch branch or
edit files there while the batch runs; the batch works only in its worktree and
never changes the user's checkout.

Only the coordinator schedules review loops. Design scope is batch + spec,
implementation scope is batch + original task key, final scope is batch + final.
Corrections preserve scope. Count all persisted Review children, including
failed/cancelled rounds. Use `review_<sha256(scope_key)>_r<N>` child keys, current
orchestration revision and operation idempotency. Resume an unfinished round;
refuse creation of round 4. No chat counter or workflow arrow implements the cap.

Before batch start and review dispatch, verify required workflow names and
writer/reviewer model-family independence. A real QA probe verifies tool
capability; it reports blocked if the needed browser/tool is unavailable.
All stage workflows have one unconditional completion; only receipt verdicts
control coordinator decisions. One code writer runs at a time. Publication
requires complete final coverage and standing authorization; merge always remains
a separate action. GitHub/GitLab commands must be resumable and idempotent.
