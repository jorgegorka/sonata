# Development delivery in Sonata

## Goal & Context

Adopt spec files, independent review and verifiable evidence inside Sonata's
existing orchestration. Ship an optional reusable development workflow package.
This implements the approved evaluation and its corrections.

## Architecture & Data Models

Use the existing work-item graph, workflows, parent review and import/export.
Receipts are versioned agent reports bound to engine-recorded file snapshots.
The coordinator owns worktree setup, route selection and bounded review loops.
See `docs/development/receipt-contract.md` for the detailed data contract.

## API Contracts

Add optional `--receipt` to result and orchestration finish. Keep existing calls
compatible. Use config format 2 only for templates requiring provider selection;
normal exports remain version 1. Overrides identify source handles. Prefix pack
resources and mark every pack helper `master: false`, preserving the local Master.
Generic imports retain their existing explicit Master-replacement behavior.
Providers remain editable after import, so
model independence is checked at runtime, not by the generic importer.

## Edge Cases & Constraints

Held results are invalid after an unsuccessful child (failed, rejected,
cancelled, or dependency-blocked), but awaiting review is not failure. Discard
with the existing child event; cancelled parents are never awakened.
Snapshot at submission, preserve source receipts, reject unattached local
references, and back up before schema migration. Restore must preserve review
counts and not duplicate execution or publication.

## Acceptance Criteria

- **R1:** Unsuccessful children cannot strand or release stale held results; a fresh parent result can complete. Orchestration regression tests cover cancellation, rejection, failure, blocking and restart.
- **R2:** CLI receipts validate against version 1, bind evidence to copied files, and record SHA-256 before holding. Tests mutate/delete originals and reject unattached references.
- **R3:** All completion and handoff paths retain distinct receipts and existing parent decisions across restart/archive/restore. Legacy data stays readable.
- **R4:** Result UI exposes candidate claims, checks, coverage, limitations, engine hashes and parent acceptance, with accessible controls in all four locales.
- **R5:** Config v2 templates select providers by source handle, resolve name conflicts explicitly, preserve Master, and export concrete configurations as v1.
- **R6:** Eight stage/coordinator workflows import together with prefixed helper bots and skills. Stages terminate unconditionally and never bypass parent review.
- **R7:** Coordinator creates and routes every child to the batch worktree, checks candidate identity and spec hashes, and preserves the main checkout.
- **R8:** Persisted review children enforce three rounds per stable scope across corrections and restarts. Runtime workflow/model checks and a real QA probe block invalid batches.
- **R9:** Publication adapters support GitHub and GitLab, preserve authorization and resume without duplicate PR/MR creation. Merge is separate.
- **R10:** Isolated early and final trials exercise real review/evidence and browser interactions on the Delivery Notes web fixture; forge publication is mocked and explicitly not live-tested.

## Boundaries

Implementation branch: `codex/flow-delivery`, worktree:
`/Users/jorge/Sites/native/sonata/.worktrees/flow-delivery`, base:
`04c6d57cb708c690cc80e41d8bdd2e4645313fa3`. Preserve the original checkout's
uncommitted UI work. Test only local branches (`qa/flow-delivery-early` and
`qa/flow-delivery-final`) in this repository; no new repository, remote, push,
PR/MR, merge, release or notarization. Use isolated `SONATA_DATA_DIR` and
`SONATA_BOTS_ROOT` under `/private/tmp/sonata-flow-qa/<run-id>/`.

## Decision Context

Adopt Flow Next's spec/evidence practices, not a second orchestrator. Task
breakdown is optional. Specs are committed so review includes the requirements.
The core records snapshots, not proof that an agent ran a command. Parent review
judges evidence. Provider choice is an import concern; model independence and
available QA capabilities are runtime concerns. Live forge testing was explicitly
excluded by the user. Claude is the independent implementation reviewer; review
cannot be claimed while its source-transfer authorization or login is unavailable.
