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
and again before each review. Use different model families. Before implementation that requires special acceptance tools, schedule a real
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
