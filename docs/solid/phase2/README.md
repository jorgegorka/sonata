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
