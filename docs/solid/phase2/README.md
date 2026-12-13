# Board and chat engineering measurements

Early and optimized snapshots of the incomplete migration (through SOL-07, 148fb92).
The optimized run includes shallow entity tables and per-message Markdown reuse.
See scripts/ui-bench for fixtures, five alternating passes on macOS arm64, units and limitations.
These are synthetic event streams in a release-mode desktop probe. They exclude real provider and storage costs.
At 200/500 tasks the optimized run reduced median typing CPU by 75%/74%, mixed CPU by 78%/65% and unrelated
card and execution computations to zero. At 500 tasks median startup increased from 110 to 128 ms.
Investigate startup again with all routes present. These results do not establish final acceptance.

The candidate test run at SOL-08 passes 610 tests including 590 original names. Terminal disposal, stale
screens and late native browser resolution are covered with mocked IPC. Native resizing and picking still
need packaged verification. Independent review is pending for these checkpoints.

## SOL-09

The board-complete run includes the task editor and drawer controls at this checkpoint.
Median CPU reductions for typing at 200 and 500 tasks were 69% and 75%, and 58% and 67% with updates.
No unrelated card or execution work occurred during typing or background events. Drawer frame p95
changed by +2/+1/-9 ms at 50/200/500 tasks. Startup increased by 1/10/24 ms. Startup remains open.
Chrome and WebKit passed the 200-card event isolation and task form interaction checks
(`node browser.mjs solid board` and `node browser.mjs solid forms`). The earlier SOL-08 screenshot
comparison with the pointer outside the card had 72/72 exact boards and 72/72 exact drawers.
The candidate build and 743 tests passed, with 314 reference cases still to migrate.
