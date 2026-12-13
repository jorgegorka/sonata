# Development Delivery validation · 13 December 2026

Compared the updated four-route pack against Sonata `de25fbf`. The updated distribution has SHA-256 `dbf78e13be310d3c454b494010acd1a38620a6ae25a35df5c1efae6650690e5b`. This was a local development build. No release or real forge publication took place.

## Automated checks

- Rust workspace passed 2,340 tests, with 30 ignored by default (28 opt-in live tests and two helper processes). The trial example passed another 106 tests.
- The eight delivery suites passed 419 tests on the baseline and 436 on the updated code. No failures on either revision.
- The frontend passed 1,041 tests across 70 files. The TypeScript and Vite production build and the native debug build succeeded. Vite reported a chunk size warning and the native build emitted warnings.
- Rust formatting and Git whitespace checks passed. Regeneration matched both distributed YAML files byte for byte and the SHA-256 manifest verified.

The comparison uses the same eight Rust integration suites on both revisions. These cover the built-in installer, Delivery setup, the pack, routes, gates, project overview, publication and receipts. This set is broader than the 222 tests cited in the plan. The legacy fixture contains the four unmodified workflow definitions from the baseline. Its helpers come from the installed pack.

| Scenario | Evidence |
| --- | --- |
| Low-risk wording | A one-line locale edit with permission, matching risk and passing tests skipped independent review. A permission change and an absent assessment each dispatched a reviewer. |
| Publication | Both local forge simulators displayed a skipped review between two passed reviews with the correct authors and commits. An edited description stayed intact. |
| Live verification | Missing browser proof and a changed candidate both prevented a pass. QA returned a duplicate CSV row and a missing record to the writer. A download without contents could not pass. |
| Defect | Stub bots reproduced and confirmed both browser and API failures. Omitting a surface failed the check. Both had to pass after the correction. |
| Specification | A product question paused for a user decision. The reviewed file and inferred R2 were then shown for approval. |
| Findings | Unsupported blockers, missing proof and unknown requirements were rejected. A correction required the original scenario to be rechecked. |
| Restart and escalation | A new engine opened the persistent database after two disagreements. The user decision and previous responses survived, and a new reviewer verdict was required. The override action was unavailable. |
| Upgrade | An already running Quick fix retained the old contract through replacement and completed with v2 evidence. The next run used quality rules. Export and reimport preserved them in format 4. Format 3 rejected them. |
| Large feature | After plan review, approval and explicit sequential execution, final QA could not omit R2. Both requirements had to pass. Part reviews could cite their own assignments only. |

## Native application

The macOS Tauri debug build used embedded production assets and disposable data directories. In the first project, I saved a QA journey and enabled conditional review skips. Both values persisted after leaving and reopening setup. The task form explained when review is still required.

A second native instance opened a database populated through the engine with simulated bots. The dashboard and specification detail showed inferred R2 before the files and a single approval action. Reviews & QA showed the reviewer, round 3 and the commit. I expanded the resolved F1 receipt and checked the original scenario, regression result, evidence filename and recorded SHA-256. These interactions were in English. Automated checks covered the locale catalogs. The native exercise preceded the final refusal-message and missing-result control changes.

## Live bot comparison

The trial used real Codex writers and Claude reviewers and testers on local copies of the price-list fixture. Each trial used its own Sonata state, bot folders and port. The harness supplied the planned user decisions. Times run from the task-start check to the scenario result, excluding setup. Concurrent trials and variable provider latency make these individual observations unsuitable for performance claims.

| Trial | Baseline | Updated | Result |
| --- | --- | --- | --- |
| Quick fix | 2m 35s | 3m 31s | One implementation review each, no decomposition. |
| Feature | 14m 12s | 13m 07s | Two spec submissions after the same user clarification, one implementation review and one QA round each. Baseline verified 3/3 requirements and updated verified 4/4. Neither created a task plan. |
| Large feature | 22m 56s | 32m 44s | Two useful tasks each, no extra decomposition. Spec review took one round on baseline and two on the update. Each took two plan reviews, one review per task and one final QA round. Both verified 2/2 requirements. |

Independent checks of the Quick fix commits `5b8d137e1dca` and `936a0afbf603` found no errors in 100,001 integer cent amounts from zero to €1,000. The fixture tests passed 5/5 and 6/6 respectively. Feature commits `b473f0d7d8ef` and `bba2b5d86ee4` rendered correct totals for 5,354, 5,305, 5,300, 1, 0, 9,999 and 100,001 cents. Large feature commits `c81c22917709` and `eeefefe0b2aa` passed the same seven probes and placed the shipping note between the heading and list. These supplementary checks read the HTML returned by a local server in disposable archives. The updated Feature QA receipt separately recorded two browser journeys and a runtime scenario. The Feature and Large feature requests explicitly left the original item-price bug to the Quick fix. No additional missed defects surfaced in these probes.

Both Large feature deliveries succeeded with no overlap between parts. Both original trial logs flag `lf_planner_quiet` as failed. That check expected a single draft even after a reviewer requested changes. Each trace showed one initial hand-in, one `changes_needed`, one revised hand-in and a passing review. No accepted-part reports woke the planner and it sent no additional user messages. The revised check passed on replay of both recorded submission and revision timestamps. The full live scenarios were not repeated after this harness correction. The browser instruction check also had a stale success message. Its predicate checked for the correct bot-specific instructions, and its message was corrected after the trials.

The first comparison used an eight-minute limit per route. Both versions ran out of time on Feature and Large feature. Feature was rerun with 25 minutes and Large feature with 35. The Quick fix and first comparison used an earlier development build. The longer runs included the revised receipt examples and CLI evidence handling. The Large feature retry also included the qualified requirement ID fix. The last user-facing refusal change followed these builds.

The first updated Large feature reviewer flagged a case in which 5,305 cents could display as €53.5. The writer explicitly required €53.05 in R1. The reviewer rechecked and closed SPEC-F1 in the second round. The baseline reviewer passed its spec in one round. The comparison establishes a difference in review findings. It cannot establish whether a user would have encountered a defect.

The engine verifies recorded identities, attachment references, scenario consistency and coverage. Reviewers still judge the meaning of the evidence. The use of surface keywords and a small Git diff allowlist is conservative. The guide and publication filters catch common credential formats but cannot recognize every secret.
