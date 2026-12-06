# Development delivery implementation and validation

Implementation lives on local branch `codex/flow-delivery`, based on
`04c6d57cb708c690cc80e41d8bdd2e4645313fa3`, in `.worktrees/flow-delivery`.
The runnable pack candidate is `509f4d92a0adc66bfa559fd7990e38a8203ac8e7`.
No push, remote, PR/MR, merge, release or notarization was performed.

## Delivered work

| Task | Change | Commit |
| --- | --- | --- |
| D02 | Discard held results after unsuccessful children, including restart recovery | `e78c91e` |
| D01 | Committed spec, receipt contract and task graph | `b2ad1f0` |
| D06 | Provider-selectable config v2 templates and conflict-safe import | `91c312f` |
| D03 | Structured receipts, submission-time snapshots and SHA-256 provenance | `66b51a9` |
| E01 | Actual early Claude review and Codex parent acceptance | `e67a754` |
| D04 | Distinct source receipts through completion, handoffs and recovery | `bcf9563` |
| D07 | Seven reusable stages with unconditional completion | `92e9d1d` |
| D05 | Receipt UI, parent decisions and checked evidence actions | `9571853` |
| D08 | Durable coordinator, worktrees, scope/round limits and publication adapters | `3f74f9f` |
| D09 | Complete eight-workflow import bundle and guide | `a272096` |
| D10 | Isolated full-pack trial harness with interruption cleanup | `509f4d9` |

The parent and eleven implementation cards were created and their dependency
graph read back. `.sonata/implementation-tasks.json` records that creation
snapshot. These normal-instance cards remain manually held Pending: implementation
was performed in this isolated checkout, not by executing those cards. This report
is not an engine parent-acceptance record for them.

## Automated checks

- Core, bridge protocol and CLI: **1,011 passed**, 42 test suites.
- Coordinator/publication helpers: **23 passed**. Both GitHub and GitLab are mocked.
- The real CLI/bridge integration test was extended and rerun for passed, blocked
  and failed receipts: only the passed case could be accepted; the other two
  remained awaiting review until an explicit rejection.
- A harness regression test covers current versus inherited review receipts.
- UI: **557 passed**, 57 files; production frontend build passed on the D05 UI.
- Desktop: 144 passed initially; the signer integration test required restoring
  the existing local Tauri CLI dependency link before its focused rerun, which passed.
  All 145 desktop tests therefore passed across the two runs.
- Rust formatting and whitespace checks passed. The imported skill validator passed.
- Local commits passed the repository's secret scanner. A public SSH URL test
  fixture initially matched its prose-credential heuristic; the fixture was
  rewritten without changing the test value, and the scanner then passed.

The first final Rust run could not bind test sockets under the filesystem
sandbox. The full run above used authorized local socket access. Evidence logs
are under `/private/tmp/sonata-flow-implementation/`.

## Independent review

Claude reviewed the implementation in the explicitly authorized review sessions.
D02, D03, D04, D05, D06, E01 and D07 reached acceptance after corrections. D08/D09
were accepted in round 3, with small follow-up fixes: disable rename detection in
the unreviewed-code diff, document held placeholder recovery, and observe engine
identity after an uncertain send before allowing restart-based abandonment.
Those follow-ups have regression coverage. The reviewer also identified harness
cleanup/assertion gaps; D10 now returns errors through shutdown, handles Ctrl-C,
checks actual execution decisions and allows a configurable timeout.

These are source reviews, not independent executions of every reported test.
Engine hashes establish copied-file identity, not proof of command execution.

## Native app checks

A locally built app ran with its own `SONATA_DATA_DIR` and `SONATA_BOTS_ROOT` at
`/private/tmp/sonata-flow-qa/native-20261201-01/`. Its database was copied from the
isolated early trial, not the user's normal database.

Actual native UI interactions verified:

- A source receipt displays agent verdict, engine submitter/session, candidate,
  spec hash, evidence hashes, command exit code, coverage and existing parent review.
- The early review's skipped browser requirements stay visibly skipped.
- Import blocks until all four provider selections are supplied.
- Add new imports the skill, four prefixed bots and all eight named workflows;
  Master remains present. Engine tests separately verify that import preserves it.

Screenshots: `receipt-details.png`, `import-result.png`, `workflow-list.png` in
that isolated directory. Native checks used the D05 UI and D06 import changes
with the in-progress D08 build; the final live engine trial uses the pinned full
candidate above. Accessibility labels were inspected; no screen reader session
was performed.

## Root browser acceptance

The root assistant independently exercised the committed Delivery Notes fixture
at the pinned candidate in `.worktrees/flow-delivery-final`, using native Google
Chrome through CUA. The browser connector host was unavailable, so actual native
browser controls were used.

- R1: both domain tests passed with recorded output.
- R2: created two notes, completed one, checked Open and Completed titles/counts,
  reopened the completed note, and confirmed both unchecked notes and total 2.
- R3: an empty submission displayed “Write a note first.” visibly and in the
  accessibility tree; the count remained 2 and both existing notes remained.

`/private/tmp/sonata-flow-qa/final-20261201-01/root-browser-verification.json`
records candidate/spec/source hashes and screenshot hashes. These root checks
are separate from the QA bot's receipts and must not be attributed to that bot.

## Live pack trial

> **Historical.** This section describes the trial of the retired Development pack (Deliver batch and its
> coordinator). `crates/sonata-core/examples/development_pack_trial.rs` no longer exists, so the replay command
> below no longer runs. The Development routes are tried with `delivery_routes_trial`: see
> [Live route trial](live-trial.md).

The final trial is described by `crates/sonata-core/examples/development_pack_trial.rs`.
It imports the complete pack with Codex writer/coordinator and Claude reviewer/QA,
uses a fresh database and bot root, and lets the coordinator create the worktree.
The original project folder deliberately points at the user's original checkout,
so each child's dedicated worktree context is exercised.

The trial runs a Node-only capability probe, inspection-only Implement change,
one independent Review change and combined Verify completion. Missing configured
browser capability must yield a blocked final receipt and rejected execution.
A successful Node probe does not claim browser capability. The fixture must stay
at the original pinned candidate throughout; publication is null. This live run
exercises an inspection-only writer; it does not demonstrate a real writer
commit or a live correction round.

The assisted live trial completed on 2026-12-01 at orchestration revision 22:
`01M8RF6SBP4VZ289JP813ZY8ZR`. All five child executions reached Succeeded through
the existing parent review. Six distinct source receipts survived into the result:

| Stage | Round | Verdict | Receipt |
| --- | --- | --- | --- |
| Node probe | — | passed | `01M8RFAZ528R9J6RNJV75H73D1` |
| Implement change (inspection only) | — | passed | `01M8RFNSD1X5G4ZNRR1V570WSA` |
| Independent Review change | 1 | passed | `01M8RG15AWF6QKAY8RPJYVV4KR` |
| Verify completion | 1 | changes_needed | `01M8RGM2M7979EY0ZCG56WV55C` |
| Verify completion | 2 | passed | `01M8RH945WJXHX3B0FGAQJWFRY` |
| Deliver batch | — | passed | `01M8RHPMHZZXM276M62TD6VZPF` |

The QA bot discovered and invoked its configured Playwright MCP tools, performed
R2/R3 through real interactions, and captured screenshots and accessibility
snapshots. R1 passed with fresh Node output. Final round 2 has nine passed checks
and no skipped requirement. The helper's `ready` check returned true at revision
21 before the parent finished the orchestration.

The first final round exposed a real environment conflict: the root assistant's
server already held port 4178, so QA's own `npm start` failed with EADDRINUSE.
Although the product/browser requirements passed against the verified existing
server, the engine rejected an attempted passed receipt containing that failed
check. QA correctly submitted changes_needed. The root operator then verified
and stopped only its own server and authorized the same-scope second final round.
The coordinator preserved the original receipt and its failure, counted round 2,
and the second QA child started/stopped its own server successfully. This was
an assisted recovery, not a claim of intervention-free operation.

Post-completion verification checked **509** engine-recorded input/evidence files
with **zero hash mismatches**, and all six receipt candidates still identify the
same pinned commit. All 14 pre-existing modified/untracked files in the original
checkout match the saved baseline. The final QA worktree is clean. The isolated
Herdr runtime reports stopped, and port 4178 has no listener.

The launch-time harness had one validation bug: it selected the first inherited
Verify receipt in the second task rather than that task's own source receipt.
Consequently the application completed correctly but the harness exited with
“Final execution/receipt decisions disagree”. The harness now selects receipts
by owning execution sessions and checks the latest final round. Its corrected
validator replayed the untouched saved engine records successfully; a regression
test covers both inherited changes-needed history and a newer rejected review.
No provider was restarted and no receipt or parent decision was rewritten.

The final bundle also clarifies that unrelated/out-of-scope activities belong in
limitations, while actual failed checks must stay in receipts. That clarification
was exercised by the explicit round-2 task instructions. The pack import test
passed after regenerating the bundle. Changes after the pinned live candidate
are limited to this guidance, validation tests/harness, and documentation.

Evidence directory: `/private/tmp/sonata-flow-qa/final-20261201-01/`:
`trial-state.json`, `final-receipts.json`, `candidate-verification.json`,
`snapshot-integrity-check.json`, `recorded-validation.json`, and
`evidence/final-ready-round2.json`. The original harness outcome is retained in
`trial.log`; corrected replay output is in `recorded-validation.log`.

Replay without starting providers:

```sh
cargo run -p sonata-core --example development_pack_trial -- --check-recorded \
  /private/tmp/sonata-flow-qa/final-20261201-01 \
  /absolute/path/to/workflow-packs/development/development.sonata.yaml \
  509f4d92a0adc66bfa559fd7990e38a8203ac8e7
```

For concurrent root/browser QA, use a different loopback port through the
fixture's `PORT` environment variable, or finish and stop that server before the
QA child starts. Do not reserve the child's documented port 4178.

## Operational limits

No forge remote was authorized for this trial. GitHub/GitLab discovery, draft
creation and uncertain-response recovery are tested with mocks only. Live
publication remains untested.

The worktree restrictions are cooperative workflow guardrails, not an OS security
sandbox. The coordinator checks the original checkout's tracked/nonignored
files; ignored files and submodule contents are outside that baseline. Providers'
global credentials, configuration, hooks and histories are not isolated by
Sonata's data/bot directories.

The evidence Open action checks its stored hash immediately before opening;
there is still a narrow filesystem change window between verification and open.
Discarded/replaced held evidence is retained; automated cleanup is deferred.

QA branches and worktrees are retained locally for inspection. To reproduce the
live harness, use fresh isolated roots, an unused QA worktree/branch, the matching
built `sbot` first on PATH, and a quiet original checkout. A concurrent edit to
the original checkout deliberately blocks the batch. The timeout defaults to
3,600 seconds and can be set with `SONATA_TRIAL_TIMEOUT_SECONDS`.
