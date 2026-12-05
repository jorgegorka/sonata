---
name: dev-delivery
description: Run Sonata development stages with repository specs, independent review and engine-recorded evidence. Use for the Dev workflows and their delivery coordinator.
---

# Development delivery

Run the stage named in the task, inside Sonata's existing orchestration. Read
[stage rules](references/stages.md) and [receipt contract](references/receipts.md).
Only when the assigned stage is deliver_batch, also read
[coordination](references/coordinator.md). A stage does not
start its own review loop or grant itself publication permission.

Task inputs follow [development context](references/context.md), including the
stage-specific spec and review fields. Read that field list before reporting
missing context. Use the explicit task worktree even if standing instructions name another folder.
Verify it; never checkout, reset, stash, clean or move a worktree to make it match.
On mismatch, stop and return blocked using the actual observed identity, with a
limitation describing the mismatch. Never invent paths, commits, scope or round.
If required receipt identity cannot be established, never fabricate it. In a
coordinated run, submit `sbot result` with a clear blocked explanation and no
receipt, then end the turn. Its parent receives that result through existing
review, treats the missing receipt as blocked, and supplies corrected context.
For a direct stage invocation, use `sbot ask` and end the turn until answered.
Do not send to a coordinator handle: that opens an unrelated conversation and
cannot address the owning parent session.

Only Define spec and Implement change may edit and commit candidate files.
Other stages leave tracked and candidate files untouched. Store logs, receipts
and scratch reproductions in the supplied external evidence directory. Tests may
create only the explicitly permitted disposable outputs. Check branch, HEAD,
candidate file hashes and status before and after checks; report blocked on an
unexpected change. Do not repair or hide changes. The parent provides exclusive
use of the worktree while a review or QA stage runs.

Run checks only in the supplied local or explicitly authorized test environment.
Respect the task/spec's external-action boundaries. Do not deploy, mutate shared
data, contact external systems, or install tools to gain QA capability without
specific authorization. Missing capability is a blocked result.

Read attached spec snapshots; earlier chat is not available to workflow steps.
Requirements are qualified by spec ID, for example `notes:R1`. A changed spec
requires approval again. Spec files are committed under `.sonata/specs/`.

Submit a human-readable report plus a version-1 JSON receipt with
`sbot result --receipt /absolute/receipt.json --file /absolute/spec.md --file /absolute/evidence.log`.
Read the report from stdin and attach every local file the receipt cites.
Use URLs only for external evidence and identify what was checked there.
Never pass `--outcome`: these stage workflows have one unconditional end.
A completed review can report `changes_needed`, `blocked`, or `failed`.
The parent checks the receipt and uses Sonata's existing review decision.

Record actual commands, exit codes and limitations. A passed receipt needs at
least one passed check that cites an attached local file. A browser check requires
real interactions and observed results; HTTP requests and unit tests are
supporting evidence. If a required tool is unavailable, return a blocked receipt.
Never infer another bot's tools from its provider or name.

Only a deliver_batch execution owns correction scheduling, the three-round budget, final
coverage and publication authorization. A child report or successful command
cannot authorize a push, PR/MR, merge, or release.

Break down spec and Prepare PR are child roles even though they share the
coordinator bot. They return artifacts; they never schedule tasks or publish.
In coordinated runs, return open product decisions as changes_needed results to
the parent; do not wait inside the child. The parent obtains the user's answer
unless the user already delegated that decision.
A proposed default is not authorization.
