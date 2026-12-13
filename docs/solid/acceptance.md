# Solid migration acceptance

**Hold the production switch.** This is an isolated candidate on `codex/solid-migration`.
The original checkout, local master and remote master were at
`de25fbffba7d55dbc7deb0d4e9f7d2ccea40809f`. Keep that revision as the rollback reference.
The app under test is `de78ba53b3c2a689cc00c60964c80b580c17fa5d`,
with Git tree `f48b58a72510b763a1f786e7f31a5e6a4e12c549` under `app/`.
Later evidence commits do not change the app. No production Rust, IPC, SQLite schema, identifier,
version or persisted configuration format changed. No update, signed release or publication was made.

## Implementation and verification

Each implementation checkpoint is local. Independent reviews remain outstanding for all 15 tasks.
The checks below are implementation and test evidence. They do not establish exhaustive equivalence.

| Task | Checkpoint | Evidence |
|---|---|---|
| SOL-01 | 991d510 | [Original screens and journeys](inventory.md), [1,037 original cases](tests.json), reference captures and release WebView probe |
| SOL-02 | 030ff56 | Parallel entry points during migration. Final strict TypeScript build includes the separate picker. Locked Solid 2.0.5 and Vite 8.4.2 with Node 22.12 minimum |
| SOL-03 | 4dcf2bb | Scoped listeners, project switches, global events, stale reads, pending updates, removed sessions, row identity and draft isolation |
| SOL-04 | 69ec52a | Markdown policies, unsafe markup and links, dialog cancellation, translations and palette changes |
| SOL-05 | 7cdedc0 | Shell switcher and project list in both browsers and four languages, desktop startup and preferences |
| SOL-06 | 8d46f58 | 500-task isolation test, dependencies and direct progress. Browser probe with 200 tasks and ten events per project |
| SOL-07 | 148fb92 | Draft restoration, messages, handoffs, attachment and failure cases. Drawer and full chat exercised with a real stored transcript |
| SOL-08 | 10eba4f | Terminal disposal and browser lifetime checks, packaged Linux picker with comment submission |
| SOL-09 | 001647a | Task and recurrence forms, review and archive behavior. [Intermediate paired benchmark](phase2/README.md) before the workflow work |
| SOL-10 | c9b38bb | Chrome and WebKit inspector typing, drag, arrow keys, add, delete, reconnect, edit outcome and reopen. Packaged run map |
| SOL-11 | 95c9cef | Definitions, imports, controls and approvals. SQLite editor restart and controlled engine execution below |
| SOL-12 | 2e15b5a | Hub search, navigation, history and roadmap, plus automated delivery, evidence and publication cases |
| SOL-13 | 068ef12 | Setup, provider, skill, bot and settings coverage. Packaged recovery with an isolated working folder |
| SOL-14 | 4cbf0a6 | Removed the legacy entry and React packages. Clean lockfile installation, dependency audit and production build |
| SOL-15 | c99db60, 3e5882f, de78ba5 | Draft and layout fixes, route splitting, native package checks, benchmark audit tools and final regression evidence |

### Automated checks

- The final frontend passed 1,059 tests in 75 files on macOS and Linux. The coverage audit matched
  all 1,037 original names with multiplicity. The mapping in [coverage.py](../../scripts/ui-bench/coverage.py)
  accounts for moved suites. This audit cannot verify assertion quality by itself.
- A clean `npm ci --engine-strict`, `npm ls --all` and `npm audit` passed. The audit found zero
  vulnerabilities. The lockfile and UI source contain no React dependencies. The final app build
  passed `tsc` and Vite. Initial JS was 725,570 bytes including preloaded chunks, down from
  1,585.72 kB. Vite still warns about the main chunk over 500 kB. Terminal, graph, secondary
  route and additional language code load on demand.
- The unchanged Rust workspace passed 2,315 tests on macOS and Linux with 31 ignored. The new
  gated SQLite execution test was also run explicitly. On Linux, two existing process-name
  assertions in `delivery_copies.rs` intermittently expected an empty name immediately after
  spawning a sleeper. A serial retry also reproduced one failure. A full serial rerun with
  `--no-fail-fast` passed. No assertion was weakened. Rust verification preceded the final
  CSS import order and Hub module split. Both desktop packages were rebuilt after it.
- Python packaging checks passed all 43 on macOS. Linux reported 43 cases with three skips.
  The checked version remained 2.0.4. All Linux validation used Ubuntu 22.04 arm64 in a
  disposable container. The test job ran serially and its debug outputs were cleared before
  packaging to fit the Docker volume. The installer rejected a previously installed test DEB
  as expected. Removing that DEB inside the test container allowed both installation paths.

### Visual and interaction checks

The [capture manifest](acceptance/screenshots.csv) contains the SHA-256 pairs. All 174 pairs
were byte-identical with Chrome 158.0.8127.108 and Playwright WebKit 27.2 on the same Mac.

- 72 boards and 72 drawers cover both engines, 760×480, 1100×720 and 1440×900, light, dark and
  an Omarchy fixture, and English, Spanish, German and French. The three stored candidate samples
  correspond to the [reference examples](inventory.md).
- 30 additional views cover 15 screens per engine in English at 1100×720. The first comparison
  found an 8 px dashboard heading margin and 10 px page gap changes. Restoring stylesheet order
  fixed both. Rebuilding the React fixture with the same settings defaults removed an unrelated
  checkbox and language mismatch.
- Both engines reproduced the fixed roadmap journey with a background refresh, title, description,
  priority, position and focus preserved. Automated tests also exercise a dashboard answer during
  refresh and reset it on the next question. Other interaction checks cover the dialog focus target,
  Escape handling, navigation, draft continuity and canvas editing. Accessibility trees were inspected
  on macOS. Full VoiceOver and Linux screen-reader sessions remain untested.

### Native checks and rollback

All scripted checks use isolated data and bot directories. During macOS testing, the automation
tool also opened a separate copy of the candidate with a default profile after a quit. A later
window lookup exposed an existing project. No UI actions were taken in that profile. The extra
worktree process was closed. Normal startup writes by that process were not audited. Subsequent
tests verified the running executable, profile lock and fixture contents before interacting.

- Packaged macOS WebKit reopened the paused test profile. The final build showed the completed
  run and edited step, loaded the run map and roadmap, saved a feature through the UI and reopened
  both title and description. Pending and Done were collapsed and Finished was visible. The preceding
  build also verified Pending expansion, drawer to full-chat draft continuity, terminal closed-session
  behavior, browser visibility and the disabled automatic-update preference.
- Linux WebKitGTK verified the AppImage installer in a path containing spaces, an extracted DEB
  and an installed DEB. It checked the bundled runtime and update preference IPC. In the AppImage,
  WebDriver typed setup answers, reloaded and recovered them, skipped personalization, restored a
  temporary checkout seeded via IPC, then completed setup and opened the board. Native selection
  checked a local page, isolated frames, scrolling, Escape, navigation and comment delivery. The
  real watcher read an isolated Omarchy palette, switched from dark to light and reverted after removal.
  This used a fixture on Ubuntu. A live Omarchy desktop remains unverified.
- [Real IPC results](acceptance/persistence.json) come from a debug Tauri process and SQLite,
  separate from all synthetic workload figures. The Solid editor changed a workflow, saved positions,
  observed change notifications and created a pending task. A second process read identical records.
  Twenty list calls per command on this small restarted profile had a median of 1 ms each
  (maxima 9 ms for workflows and 2 ms for tasks). Resolution was 1 ms.
- The real engine executed the saved definition with a fake provider. It completed one step,
  retained the definition and restored the pause. The React UI built from de25fbf then opened
  the same database, found three messages and the finished session, opened Pending and displayed
  the edited workflow in its editor. The rollback test used the unchanged Tauri backend and an
  instrumented reference frontend. It did not install or downgrade a release.

## Remaining acceptance limits

A real Omarchy session, live providers, full manual coverage of the [journey inventory](inventory.md),
external publication and signed updates were outside the verified runs. The test logs still contain
Solid development diagnostics about untracked reads. Some are initial snapshots and effect callbacks,
but the remaining sites need independent review. There were no uncommitted-input warnings in the final
Linux suite. Release approval is separate. Keep the React checkout available and repeat affected
checks if master advances.

## Full-application measurements

See the [reproduction guide](../../scripts/ui-bench/README.md). Both builds use the release macOS
WebKit probe at 1100×720 with synthetic IPC. Startup includes loading the bundle and navigating from
the dashboard to the first populated board. It excludes native process launch. CPU is WebContent
CPU time, RSS is resident memory and p95 is dispatch-to-next-frame latency pooled across five
alternating rounds per candidate and size. Lower values are better.

### 50 tasks per project, startup 67 → 79 ms (+12.0 ms)

| Stage | CPU ms | CPU change | RSS MB | Frame p95 ms |
|---|---:|---:|---:|---:|
| Typing | 480.6 → 203.8 | -57.6% | 127.0 → 95.8 | 19.0 → 19.0 |
| Typing with updates | 416.4 → 171.6 | -58.8% | 150.4 → 98.7 | 19.0 → 19.0 |
| Background | 63.3 → 25.4 | -59.8% | 150.5 → 99.1 | 19.0 → 19.0 |
| Drawer | 288.8 → 151.9 | -47.4% | 170.8 → 107.6 | 35.0 → 31.0 |

### 200 tasks per project, startup 82 → 95 ms (+13.0 ms)

| Stage | CPU ms | CPU change | RSS MB | Frame p95 ms |
|---|---:|---:|---:|---:|
| Typing | 662.2 → 165.9 | -75.0% | 206.3 → 120.9 | 19.0 → 19.0 |
| Typing with updates | 538.8 → 192.1 | -64.3% | 249.9 → 123.5 | 19.0 → 19.0 |
| Background | 124.2 → 38.8 | -68.7% | 254.0 → 124.1 | 19.0 → 19.0 |
| Drawer | 287.1 → 159.3 | -44.5% | 288.2 → 131.3 | 35.0 → 30.0 |

### 500 tasks per project, startup 108 → 139 ms (+31.0 ms)

| Stage | CPU ms | CPU change | RSS MB | Frame p95 ms |
|---|---:|---:|---:|---:|
| Typing | 823.1 → 191.2 | -76.8% | 328.5 → 178.7 | 18.0 → 19.0 |
| Typing with updates | 772.5 → 222.7 | -71.2% | 450.5 → 187.3 | 27.0 → 19.0 |
| Background | 194.4 → 48.3 | -75.2% | 450.9 → 190.6 | 18.0 → 19.0 |
| Drawer | 418.2 → 132.1 | -68.4% | 454.3 → 196.7 | 44.0 → 31.0 |

### Decision by criterion

- **CPU passed.** Typing exceeded the 30% reduction target and typing with bot updates exceeded
  15% at both required sizes. In every Solid pass, plain typing and background project events
  caused zero task card constructions and zero execution computations. Twenty mixed events
  caused exactly twenty execution computations. Drawer cycles required no card reconstruction.
- **Drawer and frame timing passed.** Drawer CPU and p95 improved at all sizes. The worst p95
  increase on any workload was 1 ms, within the larger of 2 ms and 10%.
- **Memory passed in the measured workloads.** Each stage median was below the reference.
  In [separate five-minute WebContent samples](acceptance/memory.jsonl), 121 readings per
  build at 200 tasks gave second-half median RSS of 320.7 MB for React and 214.0 MB for Solid.
  Peaks were 324.7 and 224.9 MB. This comparison was sequential and independent of the CPU runs.
- **Resource lifetime passed in the synthetic soak.** The [final 1,801.6-second WebKit run](acceptance/soak.jsonl)
  completed 294 cycles across two projects with two session interactions per cycle, incoming
  events, typed drafts, browser panel navigation, and 294 mounted and disposed xterm instances.
  Every settled sample had one UI event listener, eleven total bridge listeners, two intervals,
  no pending timeouts and no attached terminals. This tests disposal and listener counts,
  not heap reachability after garbage collection.
- **Startup missed the target.** The [primary measurements](acceptance/comparison.jsonl)
  show a consistent additional 12, 13 and 31 ms respectively. The 500-task Solid runs ranged
  from 138 to 140 ms. The plan does not set a numerical startup tolerance. The 29% increase
  at 500 tasks is treated as material. The smaller bundle and deferred graph, terminal,
  language and administrative modules did not eliminate this regression.

A [separate five-round startup diagnostic](acceptance/startup.jsonl) isolated most of the
difference to the interval between clicking the board and observing its complete card count.
These are independently calculated medians, so they need not add up to the primary totals.

| Tasks per project | Shell to clickable board, React → Solid | Click to populated board, React → Solid |
|---|---:|---:|
| 50 | 52 → 47 ms | 16 → 31 ms |
| 200 | 52 → 47 ms | 30 → 50 ms |
| 500 | 48 → 53 ms | 58 → 87 ms |

An experiment deferring offscreen card layout with CSS reduced part of that cost but had
unreliable offscreen interactions. It was excluded. Future work should profile initial card
mounting and layout without relaxing the populated-board check or changing keyboard navigation.

Run the following from `scripts/ui-bench` to validate the saved measurements without launching apps.

```sh
evidence=../../docs/solid/acceptance
python3 acceptance.py "$evidence/comparison.jsonl" --soak "$evidence/soak.jsonl"
python3 memory.py "$evidence/memory.jsonl" --summary
python3 startup.py "$evidence/startup.jsonl" --summary
```
