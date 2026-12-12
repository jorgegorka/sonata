# Project management through Workflows

Overview and Workflows open the same project dashboard. The task board remains available for conversations and task-level operations. No workflow pack update is required to read recorded work.

## Review guide

Frontend paths below start in `app/src`. Core paths start in `crates/sonata-core/src`. The bridge is in `app/src-tauri/src/main.rs` and `api.ts`.

| Work | Where to review | What to check |
|---|---|---|
| W01 | `App.tsx`, `hub/WorkflowHub.tsx`, `components/WorkflowsView.tsx` | Both entry points, compact navigation, definitions, editor return, setup and per-workflow summaries |
| W02 | `store/hub.rs`, `engine/hub.rs`, `hub/types.ts` | Project ownership, saved workflow definitions, run filters and history |
| W03 | `hub/Runs.tsx`, `hub/shared.tsx` | Visit order, diagram, results, approvals, questions, retry and stop |
| W04 | `store.rs`, `store/roadmap.rs` | Migration 31, ownership, dates, ordering, milestones, archive and cycle rejection |
| W05 | `hub/Roadmap.tsx`, `hub/Graph.tsx`, `components/WorkItemForm.tsx`, `engine/work_items.rs`, `store/work_items.rs` | Advisory links, completion confirmation, atomic creation and linking |
| W06 | `hub/Specifications.tsx`, `engine/hub.rs` | Recorded versions, differences, approval decisions, assigned parts, implementation and verification |
| W07 | `hub/Plans.tsx`, `components/PartsPanel.tsx` | Dependency view, independent review, approval and separate permission to start |
| W08 | `hub/Quality.tsx`, `components/LessonsPanel.tsx` | Check outcomes, plan rounds, problems, lesson decisions and origins |
| W09 | `hub/Dashboard.tsx`, `components/ProjectOverview.tsx`, `hub/hub.css` | Current attention, coverage, recent activity, delivery controls and navigation to filtered records |
| W10 | `App.creation.test.tsx`, core tests in `store/roadmap.rs`, `tests/project_overview.rs` and `tests/development_routes.rs` | Isolation, restart, historical workflows, failed reads, live updates and approval integrity |

## Data and execution boundaries

The roadmap owns planning metadata and links to root work items. A move, a dependency or a completion decision never dispatches work. Starting a delivery uses the shared creation form. Sonata inserts the root and its feature link in one transaction. Invalid ownership rolls both back.

The dashboard derives coverage from recorded user approvals and hashed documents. An assignment identifies the exact requirement and version. All assigned parts must succeed for implementation credit. A matching implementation receipt can establish implementation outside a parts plan. Verification requires a matching QA receipt. Reopening finished work removes credit for the previous verification while keeping that evidence accessible.

Run history uses filtered SQLite queries with 25 visible rows and one lookahead row. Specifications, plan summaries and reviews use a project-wide index and filter and page it in the frontend. The index reads approved documents to calculate coverage. Selected reports, run diagrams, document previews and evidence are requested separately. Large projects can therefore still incur work proportional to their recorded history on refresh.

## Validation

Run `cargo test --workspace --no-fail-fast` at the repository root with local sockets available. Run `npm test` and `npm run build` under `app`.

The migration check used a copy of a schema 26 database. Opening it at schema 31 preserved 4 projects, 91 work items, 28 workflow runs, 854 messages, 6 orchestrations and 1 approval. SQLite integrity and foreign-key checks passed.

The isolated delivery exercised specification revision, a failed review, independent plan review, approval, two implementation parts, blocked QA, retry and successful verification. The engine fixture used stub bots and a temporary Git repository. The native debug app opened the resulting project at 1100 × 720 and 760 × 480. Checks covered dashboard links, revisions, coverage, dependencies, child runs, review history, planning without dispatch, restart persistence, explicit completion and reopening. The bot hand-ins and delivery approvals were driven by the fixture.
