# Coordinating a development batch

The coordinator uses `sbot orchestration`, existing parent reviews and work-item
cards. It does not run Flow Next as another orchestrator. Use Define/Review spec
when requirements need agreement; optionally Break down spec for independent
jobs; then Implement, Review change and Verify completion. Use Prepare PR only
when publication preparation belongs to the user's request. Do not force stages
whose purpose is already satisfied by current accepted evidence.

Before dispatch, establish one canonical batch worktree and feature branch in
the original repository. Record base/head, original-checkout content baseline,
approved spec files and engine hashes, and the user's external-action scope.
Attach the full [development context](context.md), with its evidence directory,
local/authorized test environment, disposable output paths and stage-specific
fields, plus relevant spec snapshots to every child, including
reviewers, corrections and capability probes. Serialize access to the canonical worktree: no writer overlaps another writer,
reviewer, spec editor or QA stage. Review and QA get exclusive use until their
after-checks confirm unchanged candidate identity. Never repair a
baseline mismatch by reverting the user's main checkout.

Check all required workflow names exist, because imports can rename workflows.
Check actual writer/reviewer bot provider and model configuration at batch start
and again before each review. Use different model families. Verify completion
also reviews the implementation independently, so its QA bot must use a
different model family from the Implement change writer. Before implementation that requires special acceptance tools, schedule a real
QA probe using an authorized local fixture/environment named in its task. A probe
uses stage qa_probe and no review round. If blocked, report the missing capability
and ask the user for a configured tool/bot or a scope decision. Do not retry the
same setup or spend final-review rounds on a known unavailable tool.

Read `sbot orchestration show <id>` on notifications and after creating/updating
tasks. Check the cards, dependencies and context. Accept a child only after
checking its engine-recorded receipt, attached evidence hashes, candidate and
approved spec snapshots. A review execution with changes_needed can be accepted
as an honest completed review; it does not release implementation as approved.
Schedule corrections separately and preserve all prior findings.

Only this coordinator owns review loops. Stable scopes are batch+spec for design,
batch+original implementation task for code, and batch+final for final QA.
Count all persisted Review children in that scope, including failed/cancelled
ones. Keys are `review_<sha256(scope_key)>_r<N>`. Resume an unfinished round;
never create round four. Include scope and round in child instructions and
receipt checks. Use the current orchestration revision and stable operation keys
for retries. Corrections retain the original scope. A spec change invalidates
approval; it does not reset a scope's budget. On exhaustion, report the blocker
and ask the user for a decision without silently restarting the batch.

A failed child discards a held parent result. Inspect the same child-completion
event, address the failure, and submit a new final result; do not rely on the old
held report. Finish only after all children and existing parent reviews resolve.
Do not derive a combined pass just because all executions ended.

At final completion require every required R-ID to pass at the combined clean
candidate, with no missing mandatory checks. External publication needs standing
authorization naming the forge, remote and target. Discover an existing matching
PR/MR before creating one and reconcile uncertain responses before retrying.
Merge and release are separate actions. Local-only requests finish with local
artifacts and explicit publication limits.

A spec ID is its file stem. Record explicit user approval of the exact spec
snapshot or the existing authority to approve it. Never approve unresolved
product choices from an agent's recommended default. Scope/correctness changes
require the user's decision unless already delegated. Child execution acceptance
and spec approval are separate recorded facts; reuse existing orchestration
review records for execution acceptance, and attach the approved spec/context.

A child with missing identity may return a receipt-less blocked result rather
than inventing a candidate. Treat it as blocked, inspect the context gap and
resolve it before dispatching more work. A changes_needed spec result can carry
an open product decision; bring that decision to the user, then schedule revision.
Do not wait for messages sent to a coordinator handle; they are not this batch.

## Durable helper

Run `python3 scripts/coordinator.py --state /external/batch/state.json COMMAND`
from this skill directory. Keep this exact state path for the whole batch.
The script calls the existing `sbot orchestration` API; it does not execute agents
or maintain a replacement task graph. A non-Master coordinator reads current
project executor configuration with `sbot orchestration catalog`.

`init /external/config.json` accepts:

```json
{
  "batch_id": "notes-2026-12-01",
  "title": "Deliver notes",
  "goal": "Implement the approved notes behavior",
  "repository": "/absolute/original-checkout",
  "worktree": "/absolute/new-worktree",
  "branch": "feature/notes",
  "base_ref": "HEAD",
  "evidence_dir": "/external/batch/evidence",
  "test_environment": "http://127.0.0.1:4173",
  "output_paths": ["/external/batch/test-output"],
  "commit_authorized": true,
  "qa_required": true,
  "publication": null
}
```

The original checkout may be dirty. Its tracked/nonignored files, executable
bits, index and HEAD are recorded and checked without following symlinks. Ignored
build outputs and submodule contents are not audited by this baseline. Keep
unrelated work paused while the batch runs; a mismatch blocks, never resets.
The candidate must be clean between stages. Define/Implement may make authorized
local commits; read-only stages must preserve the exact candidate. Evidence and
state live outside both checkouts. Python 3.9+ and Git are required on Mac/Linux.

`dispatch /external/request.json` accepts the following shape. All path fields
are absolute in generated task contexts. Specs are IDs whose files are committed
under `.sonata/specs/<id>.md`. `requirements` are qualified IDs, never bare R1.

```json
{
  "stage": "implement_change",
  "key": "notes-search",
  "title": "Implement note search",
  "instructions": "Implement the approved search requirements.",
  "acceptance_criteria": ["notes:R1 and notes:R2 pass with recorded evidence"],
  "specs": ["notes"],
  "requirements": ["notes:R1", "notes:R2"],
  "depends_on": []
}
```

Define uses `spec_id`, no prior specs/requirements. Review spec uses `scope_id`
equal to its single spec ID. Review change uses the original implementation key
as `scope_id`. Final verification has one batch scope and includes all approved
specs/all requirements. Reviews derive their key automatically; the next round
adds `after` with the previous review key. Replaying a request returns the same
child; changing its contents under the same key is refused. Corrections use new
implementation keys, but their subsequent review keeps the original scope_id.

For a `qa_probe`, use a new ordinary key, actual interaction instructions, and
acceptance criteria that name the necessary tool and environment. It runs the
bot assigned to Verify completion, returns stage qa_probe and no scope/round,
and must attach observed evidence. Its failure consumes no review round. When
qa_required is true, implementation requires an accepted passed probe. A failed
probe requires a user capability/scope decision before another probe.

`inspect` reads the graph and catalog. `verify KEY` checks the result's source,
engine-copied inputs, attached hashes, actual Git identity, spec snapshots,
executor configuration and final coverage. Read the evidence, then
`accept KEY --explanation '...'` uses existing parent reviews. Only passed and
changes_needed executions can be accepted by this helper; a changes_needed
candidate still requires correction. Reject malformed/blocked results using the
existing orchestration review with an explanation. Do not accept them just to
advance the graph. Do not retry a failed child under a new key automatically.

`approve SPEC_ID --reference 'User approval message or standing delegation'`
records the exact committed spec hash. It is an audit reference to existing
authority, not an approval request or a second task acceptance record. Resolve
all children before recording it. A changed spec requires approval again.

Every mutating engine request is written before submission with its exact
revision, body and operation key. After interruption use `recover`, which replays
that request. A revision conflict blocks for inspection; never replace a pending
operation key blindly. The first dispatch creates a held placeholder, then
replaces it with the full context before starting. Never manually start that
placeholder. Script locks serialize local invocations. Sonata remains the source
of task status and review counts. These are cooperative workflow guardrails, not
a security sandbox preventing a bot from bypassing its instructions.

`publication.py` is separate and optional. It requires a passed accepted final
receipt at the current candidate and explicit authorization with forge, exact
push remote URL, repository (`host/owner/repo`), source/target branches and an
approval reference. It creates only drafts and never merges. Existing matching
requests are returned without mutation and `candidate_published: false`; inspect
their head before claiming they contain this candidate. An uncertain creation
queries the forge on retry and blocks if no matching request is observable.

## Recovery decisions and final gate

Resume in the **same owning Sonata conversation**. A state file does not transfer
ownership to another bot/session. `inspect` reports catalog/graph errors alongside
the stored state, so missing workflows do not hide recovery information.

`recover --abandon --reference 'Actual recovery decision'` clears a refused
pending request only after `sbot orchestration lookup --key OPERATION` proves the
operation was never applied. A failed lookup or an applied operation blocks
abandonment. Normal `recover` replays the exact request. Start keys also replay
across later turns in the same conversation; changed input remains refused.
Acceptance advances the helper's head only after the engine records its review,
with the pending transition saved atomically before submission. A dispatch's
context likewise joins the batch state only when the engine applies it.

Use `reject KEY --explanation '...'` for a result awaiting parent review. Rejection
uses the existing engine review and the same durable operation mechanism. If a
failed/cancelled/rejected writer left committed partial work, inspect it and use
`adopt-head KEY --reference 'Explicit decision to retain these changes'` to record
a clean, forward-only candidate for correction. This never accepts the failed
execution and never resets or deletes files. A dirty worktree needs an explicit
recovery decision first: preserve its diff/evidence and, if already authorized,
commit the retained changes on the dedicated branch before adoption. Discarding
changes needs the user's specific decision; there is no automatic reset command.
Never change the original checkout to resolve a mismatch.

Correction implementation requests must set `correction_of` to the original root
implementation key. Reviews must scope to that root, never a correction key. A
new independent implementation cannot bypass an existing scope needing review or
correction. All rounds remain in the engine graph.

`approve` normally requires a passed, accepted Review spec of the exact snapshot.
Use `--unreviewed` only with a reference to the user's existing authority to use
an already approved spec without a new review. It is not an implicit default.
Requirement IDs are read from the template's Acceptance Criteria bullets, such
as `- **R2a:** ...`, using the same ID alphabet as the receipt contract.
Requirement-like bullets in any other form (`* **R1:**`, `1. **R1:**`,
`- **R1**:`, indented) or a differently cased heading are refused, not skipped.

Run `ready` immediately before any successful local-only `orchestration finish`
and before publication. It requires resolved children, an accepted passed review
for each root implementation covering all its corrections, and an accepted
passed latest final verification at the exact clean candidate, covering the
current approved spec set. A passing probe/final verification must include an
observed passed check with attached local evidence. Empty checks or URL-only
claims cannot unlock implementation or completion.

If publication is authorized after initialization, record the actual authorization
with `authorize-publication /external/authorization.json`; it does not modify the
original batch config. A publication attempt pins its inputs. For a definitively
failed/uncertain create, `publication.py --reconciled-absent 'Actual explicit
confirmation reference' ...` queries the forge again, requires zero matching
requests, records that decision, then permits one attempt. Do not invoke it
without an actual decision confirming absence; a temporary lack of API visibility
is not proof. GitLab uses a full https repository URL and the installed CLI's
`--description-file` flag. Both providers read a prepared body file literally.

A lookup is an observation, not a cancellation barrier. `sbot` exit 3 means a
received application refusal; exit 1 includes transport/local errors. The helper
records the last failure and observes the engine instance after any uncertain send. Abandonment requires a definitive
refusal plus an absent operation. If any request had an uncertain transport
outcome, abandonment additionally requires an observed engine restart so the old
request cannot still be executing. Prefer normal recovery; do not restart the
user's app automatically. On a refused dispatch, abandonment archives its context
and retries use a new immutable context-file version. Abandoned, never-dispatched
contexts do not reserve an implementation scope or consume a new review child.

When an execution was accepted through the existing parent UI/API, `accept` can
observe that acceptance, verify its receipt, and reconcile local head metadata
without sending a duplicate review. This is an observation of the existing
acceptance, not a second decision. Failed writers that made no changes still need
an explicit adopt-head decision to close their candidate accounting; retaining
the unchanged head is valid. Adoption is restricted to writer stages. Unexpected
changes by read-only stages require explicit investigation/recovery.

`ready` also rejects non-spec changes after the newest accepted independent code
review. Define spec may not introduce unreviewed code. Spec-only requests stop
with a limited spec/design report and its approval evidence; they do not claim
implementation completion, final QA, or a passed development-delivery result.

If the first dispatch replacement was refused and abandoned, its manual-start
placeholder remains in Sonata. Retry that same task key with corrected inputs,
or explicitly cancel the placeholder through Sonata before choosing other work.
The helper never silently cancels it. A restart observation used to abandon a
transport-uncertain operation must follow that uncertain send; if observation is
unavailable, abandonment stays blocked until a later observation and restart.
