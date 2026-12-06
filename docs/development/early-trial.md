# Early receipt trial (E01)

> **Historical.** This records a trial of the retired Development pack (Deliver batch and its coordinator). The
> program it names, `crates/sonata-core/examples/development_trial.rs`, no longer exists. The Development routes
> are tried with `delivery_routes_trial`: see [Live route trial](live-trial.md).

Passed on 2026-11-30 using the actual Herdr runtime, Claude review child and Codex
parent through the Sonata bridge. Engine candidate: `66b51a913636a7eccb9294b3dbd96e5f1c10216c`.
Local QA branch: `qa/flow-delivery-early`. No remote or forge operation was used.

The Delivery Notes fixture and its spec were untracked for this early schema
trial. The reviewer reported `dirty: true` and recorded all six candidate file
hashes in its test log. This trial accepted the review execution for `notes:R1`;
it did not approve publication or establish browser acceptance. The fixture and
spec are committed with E01 for the final trial.

## Observed result

- One Review-change workflow child, one unconditional completion, parent review required.
- Claude submitted protocol-2 `sbot result --receipt` with three attached artifacts.
- Engine receipt `01M8PNN8H4312YTHS8H5NBHRPY` reached `awaiting_review` with independent engine hashes.
- The Codex parent checked seven copied input/artifact/inbox hashes, the launch
  spec hash, repository/worktree/branch/head, and six untracked candidate hashes.
- The fixture's two tests passed; Claude's supplemental four tests passed. The
  parent reran the fixture tests successfully. Reviewer runtime: Node v26.13.1; the parent log did not record its Node version.
- Parent acceptance used the existing orchestration `reviews` decision, then
  `orchestration finish` completed the batch. No duplicate task was created.
- Browser requirements R2 and R3 were explicitly skipped as outside E01.

The parent caught an incorrect abbreviated receipt hash in the review prose and
verified that the source JSON matched the engine report. That prose typo was
not treated as authoritative evidence.

The reviewer suggested strengthening the fixture's immutability, all-filter and
blank-input tests. Those cases are now in the committed fixture and pass. Its
minimum Node version is declared; Node 20 compatibility has not been tested. Unknown filter/non-string input behavior is
outside the fixture's controlled form inputs.

## Reproduction and evidence

`crates/sonata-core/examples/development_trial.rs` runs only with a fresh isolated
`SONATA_DATA_DIR` and `SONATA_BOTS_ROOT` below `/private/tmp/sonata-flow-qa/`, and a
`qa/flow-delivery-*` worktree. Set `SONATA_TRIAL_SBOT_DIR` to the built sbot directory
and `SONATA_HERDR_BIN` to the Herdr binary. It never uses the normal app database.

Local artifacts: `/private/tmp/sonata-flow-qa/early-20261130-01/`, including
`trial.log`, `data/trial-state.json`, the isolated database, copied evidence and
`data/evidence/parent-verification.json`. The original checkout's 14 pre-existing
modified/untracked files still match the saved baseline.

Full source-receipt propagation and result UI are D04/D05; the complete pack and
browser/negative acceptance cases are D07–D10. Live GitHub/GitLab publication is
NOT TESTED and was explicitly excluded from this implementation trial.

## Independent review and reproducibility limits

Claude accepted E01 without blocking findings. Subsequent harness fixes guarantee
shutdown on error, reject path traversal and nonempty bot directories, separate
agent evidence from engine storage, and verify the single accepted child's
candidate and review identity. These changes compile; the live trial above ran
the earlier untracked harness, which was not part of engine commit `66b51a9`.
The launch spec hash in E01 was a local baseline, not a prior design approval.
Final acceptance must use the committed spec and explicitly approved snapshot.

Sonata state is isolated. Provider credentials, global configuration, hooks,
connectors, session histories and Herdr's user-level files are not isolated by
this harness. The trial uses the explicitly authorized existing provider setup.

After review, `notes.test.js` and `package.json` changed, and the HTML gained an
explicit input type, accessible invalid state and empty favicon. The early hashes
therefore do not attest these later files. `notes.js`, `server.js` and the spec
remain byte-identical. Post-review test output (2/2 pass, Node v26.13.1), hashes
of all seven source files and a successful 14-file main-checkout comparison are
saved in `/private/tmp/sonata-flow-implementation/e01-post-review-verification.json`.
The original comparison baseline is
`/private/tmp/sonata-flow-implementation/main-checkout-baseline.json`.
