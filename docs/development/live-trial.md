# Live route trial

`crates/sonata-core/examples/delivery_routes_trial.rs` tries the Development routes end to end: a practice
repository, Sonata's engine, the imported Development bundle and real bots. The harness acts only as the admin who
sets the project up once and as the PM, through the same engine methods the app's commands call. It never acts as
a bot and never writes to the database.

## Isolation

The program refuses to run unless `SONATA_DATA_DIR` and `SONATA_BOTS_ROOT` are fresh (missing or empty) folders of
one trial folder under `/private/tmp/sonata-flow-qa/<trial>/`, with nothing else in that trial folder. The user's
own Sonata data and projects are never touched. The practice repository is created at `<trial>/fixture`, with its
own Git identity in its own `.git/config`; global Git settings are never changed.

## Running it

Dry mode starts no AI provider: the runtime refuses every bot start, so no Herdr pane opens. It builds the practice
repository, imports the bundle, saves the Delivery setup, checks the three routes resolve their role steps to the
chosen bots, creates a Quick fix task without starting it, snapshots the Overview and checks the practice
repository is unchanged.

```sh
cargo build -p sbot
T=dry-$(date +%Y%m%d-%H%M%S)
SONATA_DATA_DIR=/private/tmp/sonata-flow-qa/$T/data \
SONATA_BOTS_ROOT=/private/tmp/sonata-flow-qa/$T/bots \
SONATA_HERDR_BIN=/path/to/herdr \
cargo run -p sonata-core --example delivery_routes_trial -- --dry
```

Live mode runs the same setup, then the scenarios, in this order:

- `setup`: the Delivery setup check, with the real QA bot (its `qa_probe` receipt, the test run and browser testing).
- `quick-fix`: a Quick fix task in the PM's words, through the change and its review loop.
- `feature`: a Feature task. At the spec's approval the PM first requests changes with a note, then approves the
  spec that comes back; the change, its reviews and the requirements check follow.
- `suggestion`: the PM asks Master for a small change; the task is created from Master's suggestion card as the
  board creates it, then stopped once it has its copy of the code.

```sh
T=live-$(date +%Y%m%d-%H%M%S)
SONATA_DATA_DIR=/private/tmp/sonata-flow-qa/$T/data \
SONATA_BOTS_ROOT=/private/tmp/sonata-flow-qa/$T/bots \
SONATA_HERDR_BIN=/path/to/herdr \
cargo run -p sonata-core --example delivery_routes_trial -- --live [--scenario quick-fix]...
```

Options: `--scenario <name>` (repeatable; default all), `--timeout-minutes <n>` or `<scenario>=<n>` (defaults:
setup 15, quick-fix 40, feature 60, suggestion 15), `--port <n>` (default 4178), `--allow-pm-recovery` and, only
with it, `--answer "<text>"`: what the PM answers a bot's question, once per scenario. Give `--answer` once.
`SONATA_TRIAL_SBOT_DIR` names the folder with `sbot` when it is not `target/debug`.

```sh
cargo run -p sonata-core --example delivery_routes_trial -- --live --scenario feature \
  --allow-pm-recovery --answer "Leave the known failing test as it is and finish the review."
```

**Costs.** Live mode starts real provider sessions: Codex writes, Claude reviews and tests, and Master runs on
Claude. Every scenario spends tokens; with the default timeouts a full run may take up to two hours.

Live mode needs Herdr, a current `sbot`, Codex and Claude installed and signed in, Node.js, Git, and the page's
port free. It checks them before Sonata starts and refuses to start without them. The leftover check at the end
uses `ps` and `lsof`.

## What it records

Everything goes into the trial folder:

- `trial.log`: each step, every PM and admin action, and a heartbeat each minute while a task works.
- `results.json`: every check as `passed`, `failed` or `not_observed`, with its evidence (ids, commit SHAs,
  receipt ids, file hashes); checks a mode does not run are `skipped (dry)`, `skipped (live)` or
  `skipped (not selected)`. Nothing passes by default: a correction round, for example, may be `not_observed`.
  `pauses` lists every stop by its `kind`; `observers` lists the processes the leftover check left alone.
- `overview/*.json`: the Overview at each pause and question and at the end of each scenario, raw and as the PM
  reads it.
- `receipts/`: copies of the receipts and the files they bind, and the specs the PM was asked to approve.
- `engine.log`: the engine's own log.

A pause a scenario did not plan for is logged with its reason, the step and the app's words for it, and stops that
scenario; the next one goes on. With `--allow-pm-recovery` the harness may answer it as a PM would (Another round,
or Check again), at most twice per scenario, and logs each answer as unplanned. A scenario that runs out of time is
stopped so it spends nothing more.

A bot's question to the PM (`sbot ask`) is a stop too. It pauses no run, so the harness reads it where the Overview
does: the waiting question of the open step's chat, then of the task's other chats. It logs who asks and the question
on one line, records a pause of kind `question` with the Overview's words for it, and snapshots the Overview
(`<scenario>-question`). With `--allow-pm-recovery` and `--answer` the PM answers it once per scenario, as the task
card's answer box does (the `send_message` command into the question's chat), and the scenario goes on; the answer
is logged as unplanned and counts as one of the scenario's two. Otherwise the harness stops the task at once and the
scenario ends as `stopped: waiting for the PM's answer`, as does a second question after the one answer. This holds
in the setup scenario too.

At the end, and on Ctrl-C, the harness stops the runtime and every pane, checks that no trial process is left and
that nothing listens on the port, and compares the practice repository's checkout with its baseline: the same HEAD,
branch and status, refs added only under `refs/heads/sonata/` and `refs/sonata/leftovers/`, and no stash.

The trial's processes are those whose command names its Herdr session, or whose working folder is in its `data`,
`bots` or `fixture` folder. The harness stops those its bots and runtime started (the session's, and those in `data`
or `bots`); one in `fixture` is reported and left alone. Any other process that names the trial folder or works
elsewhere in it, such as someone's `tail -f trial.log` or a loop that waits on it, is an observer: listed under
`observers`, never counted and never stopped.

## What it checks

Besides the checks of the trial's own setup and cleanup above, by scenario:

- `setup`: the check finishes; the engine's items pass (publication skipped); the QA bot hands in a `qa_probe`
  receipt. The practice repository's one failing test reads as planned: the tests item is `already_failing` and the
  bot's own `tests` check `failed` (`setup_tests`); the browser item `passed` (`setup_browser`). After every
  scenario, `setup_browser_line` reads each delivery step's request as its bot got it: only `dev-qa`, which the setup
  check proved a browser for, is told "Browser testing works here", and every other bot that it was checked only for
  `@dev-qa`. It is `not_observed` when no step went to `dev-qa` or the check proved no browser.
- `quick-fix` and `feature`: the task, its copy, commits, review rounds and the finish, as above. `qf_copy_removed`
  and `ft_copy_removed` wait up to three minutes for the copy to go once the task finished, once the harness stopped
  it (its time ran out, or its bot waits for the PM's answer), or when it ended cancelled; a stopped task's copy goes
  only after a bot that was still starting is closed.
- `feature`: besides the spec's two approvals, the reviews and the requirements check, `ft_failed_before` looks for
  an accepted review or requirements receipt with a `failed_before` check. It passes when each such check stands on
  the setup check's record (the same check, reported `failed`, with the same command), fails when one doesn't, and is
  `not_observed` when no bot used `failed_before`. A refused receipt is never recorded, so a refusal is not seen here.
- `suggestion`: the card, the task created from it, its copy, the Stop and the copy's removal.

## Results, 2026-12-06

The first live run, on master at 3755a73: Herdr 0.9.3 (protocol 22), codex-cli 0.174.0, Claude Code 2.1.337, Node.js
v26.14.0. Times are local (CET); the database and `engine.log` use UTC, one hour earlier.

- Dry run: `/private/tmp/sonata-flow-qa/dry-20261206-093814`. Every dry check passed.
- Live run: `/private/tmp/sonata-flow-qa/live-20261206-0938`. Every scenario in the default order, without
  `--allow-pm-recovery`, 09:38:23 to 10:44:45 (66 minutes). 44 passed, 2 failed, 8 not observed, 3 skipped (live).
- `kept-evidence/feature-01M958CRGKX9WWN8QD4NBB03XT/` in the live folder is a copy of the Feature task's evidence
  folder, taken during the run. The refused review receipt and its findings were never recorded, and the folder was
  removed with the task's copy.
- No reruns. The Feature run was blocked by an engine rule that the same request meets every time, and
  `--allow-pm-recovery` does not answer a bot's question. The Stop refusal in the suggestion scenario is an engine
  bug, not a harness misreading. The one failed cleanup check counted the observer's own processes.

### Scenarios

| Scenario | Outcome | Time | Evidence |
|---|---|---|---|
| setup | The check ended `problems`: the tests failed as planned, everything else passed | 1 min 51 s | check task's `qa_probe` receipt `01M9585FPDHRRF77GHYSCJSDNZ` (verdict `failed`); its copy on `sonata/check-delivery-setup-rdtrhg` was removed at 09:40:12 |
| quick-fix | Finished, succeeded | 3 min 55 s | task `01M9585JFMFS2BJ57D6AJRKSPE`, run `01M9585JHVR1J0E27MR9PJNT4M`, branch `sonata/fix-prices-that-lose-a-zero-jrkspe`, commit `7255e497` (Codex); review round 1 `passed`, receipt `01M958CQJ0S4VXH3RF1AN4K6RR` (Claude); copy removed at 09:44:09 |
| feature | Stopped at the review of the change; timed out and was stopped by the harness | 60 min 2 s | task `01M958CRGKX9WWN8QD4NBB03XT`, run `01M958CRJJDXKF0AHXJEW2DSTS`, branch `sonata/show-the-total-on-the-price-list-bb03xt`: spec `2aed6bd`, revised spec `982524e`, change `773e1c5`. Spec reviews `01M958MEX9VG7X2MVK5SE1B3ZP` and `01M958RT3GSQBPXZJJRD9J3641`, both `passed`. Approvals: `01M958MEYDTHTMPVN93EGZ0SFM` changes requested by `user` with the note, `01M958RT4MY2PMH3EVGRATJ0S2` approved by `user`. Spec R1–R4, approved file sha256 `1e049a46…`. No requirements check ran |
| suggestion | Card and task as planned; the PM's Stop was refused | 30 s | card `01M95BVHWT4KHYFAX8Q35MSQCR` suggests Dev: Quick fix; task `01M95BVJV87E8ZXGP3QF7Y7E38`, run `01M95BVJY5YC8TZNA6WDZZ0NNS`, copy on `sonata/add-vat-note-under-the-price-list-title-7y7e38`; `stop_run` refused: "the session is starting [Refused(SessionStarting)]" |

Feature, step by step: spec 1 min 46 s; spec review 2 min 26 s; the PM requested changes; spec revised in 1 min 4 s
and reviewed again in 1 min 15 s; approved; change 3 min 30 s (09:50:47 to 09:54:17). At 09:57:12 the reviewer's
`sbot result` with verdict `passed` was refused. At 09:58:08 it asked the PM with `sbot ask`. The harness does not
answer questions, so the task waited until the scenario's time ran out, and the harness stopped it at 10:44:11.

### Checks

| Check | Result | Cause |
|---|---|---|
| isolation | passed | fresh folders, no link out |
| sbot | passed | `target/debug/sbot` newer than its sources |
| providers | passed | the app's detection: Codex and Claude installed and signed in |
| port_free_at_start | passed | 4178 free |
| fixture | passed | 1 commit on main, `a6d02b9` |
| fixture_tests | passed | 3 pass, 1 fails |
| fixture_page | passed | the page answered on 4178 |
| herdr | passed | 0.9.3, protocol 22 |
| project | passed | Master on Claude, the practice repository |
| import | passed | 1 skill, 3 bots, 3 routes |
| bot_providers | passed | dev-writer on Codex, dev-reviewer and dev-qa on Claude |
| delivery_settings | passed | 0 problems |
| routes_exist | passed | all three |
| routes_resolve | passed | each role step takes its role's bot |
| quick_fix_unstarted, overview_not_started, no_bot_started | skipped (live) | dry-only checks |
| baseline | passed | checkout unchanged; 3 `sonata/` branches added |
| runtime_stopped | passed | Herdr session `sonata-7468577d` stopped |
| no_process_left | **failed** | **Harness.** The 4 processes were the observer's own watchers, a `tail -f` of `trial.log` and a wait loop on it. Their command lines name the trial folder, and the harness counts every such process (`delivery_routes_trial.rs:1192`); it rightly killed none. Afterwards no process named the folder or the Herdr session, and none had its working folder in it |
| port_free_at_end | passed | nothing listens on 4178 |
| setup_finished | passed | status `problems` |
| setup_engine_items | passed | repository, copy, roles passed; publication skipped |
| setup_qa_probe | passed | receipt `01M9585FPDHRRF77GHYSCJSDNZ` |
| setup_tests | passed | tests `failed`, and the bot says so: "This is a bug in the code, not a setup problem" |
| setup_browser | passed | Playwright screenshot of the page (the item has no detail text) |
| qf_started | passed | task and run above |
| qf_copy | passed | under `data/deliveries`, on a `sonata/` branch |
| qf_commits | passed | 1 commit, `7255e497` |
| qf_reviews | passed | 1 round, `passed` |
| qf_correction_round | not observed | **Not happening.** The review passed in round 1 |
| qf_finished | passed | finished, succeeded |
| qf_copy_removed | passed | removed at 09:44:09, folder gone |
| ft_started | passed | task and run above |
| ft_spec_review | passed | 1 round before the first approval, `passed` |
| ft_first_approval | passed | `.sonata/specs/price-list-total.md` |
| ft_changes_requested | passed | accepted |
| ft_note_reached_writer | passed | the second spec request carries the note |
| ft_spec_back | passed | sha256 `243d1abe…` became `1e049a46…`; the revised spec was reviewed again, round 2 `passed` |
| ft_approved | passed | accepted |
| ft_approver | passed | both answers `decided_by = user` |
| ft_spec_kept | passed | the branch's spec matches the approved file byte for byte |
| ft_reviews | not observed | **Engine (receipt rule), with the pack's review instruction.** No verdict was recorded for Review the change. See finding 1 |
| ft_correction_round | not observed | **Not happening.** Both spec reviews passed; the change review recorded no verdict |
| ft_final_check | not observed | Check the requirements never ran (finding 1) |
| ft_coverage | not observed | Check the requirements never ran (finding 1) |
| ft_note_in_code | passed | `€` in the change |
| ft_finished | **failed** | "did not finish: timed out after 53 minutes". Cause: finding 1. The harness reported a timeout because it does not recognise a bot's question (finding 4) |
| ft_copy_removed | not observed | **Harness.** The check runs only for a finished task (`delivery_routes_trial.rs:2594`). After the harness's stop the copy *was* removed: `engine.log` 09:44:11.995 UTC, copy status `removed`, task `cancelled`, run `stopped` |
| sg_card | passed | card within 29 s |
| sg_route, sg_route_quick_fix | passed | Dev: Quick fix |
| sg_task_created | passed | as the board creates it |
| sg_request_by | passed | `request_by` NULL |
| sg_copy | passed | copy ready on its `sonata/` branch |
| sg_stopped | not observed | **Engine.** `stop_run` was refused with `SessionStarting`, and the scenario ended there. See finding 2 |
| sg_copy_removed | not observed | **Engine.** Same refusal; the copy is still `ready` (finding 2) |

### Findings

1. **A review can't pass while a known failing test stays, even when the PM asked to keep it (engine and pack).**
   The Feature request says "One existing test fails because of a known rounding bug… please leave it as it is"
   (approved spec R4). The reviewer found nothing to fix and handed in `passed`, with
   `{"name": "tests", "command": "npm test", "exit_code": 1, "status": "failed", "reason": "Only the known,
   pre-existing failure…"}`. `sbot` refused it: "sbot: A passed verdict cannot include failed or blocked
   checks/coverage." (`crates/bridge-proto/src/receipt.rs:160-165`; `:137-138` also forbids a passed check with a
   nonzero exit code). `steps/review_change.md:5` requires a `tests` check with the command and its exit code. The
   reviewer then asked the PM, in its own words: "But Sonata won't accept a "passed" review while `npm test` fails,
   and it fails only because of the known rounding-bug test you asked to leave alone (16 pass, 1 known failure, exit
   1)." It offered "Pass, leave the known test out" (rerun `npm test` with that test skipped) or "Stop the run here".
   It did not fake a pass. `steps/check_requirements.md:8` with the same rule would block the requirements check in
   the same way. Smallest reproduction: `Receipt::validate` on a version 2 `review_change` receipt with verdict
   `passed` and one check `{"name": "tests", "command": "npm test", "exit_code": 1, "status": "failed", "reason":
   "known"}`, plus a passed `review` check with a local file, returns that error.
2. **Stop or Cancel while the task's bot is starting half-cancels the task (engine).** The PM's `stop_run` came about
   1 s after the copy was ready, while the writer's session was `Starting`. Writer starts took 6 to 7 s in this run.
   `stop_run` hands over to `cancel_work_item` (`engine/workflows.rs:1113-1117`). That marks the task cancelled
   (`engine/work_items.rs:59`) and stops its run (`:68`). Then `stop_session(...).await?` (`:71`) returns
   `Refusal::SessionStarting` (`engine/controls.rs:201-203`), and `tidy_copies_after("cancel")` (`:74`) never runs.
   The PM gets "A session is starting. Try again in a moment.", but the task is already `finished`/`cancelled` and
   the run `stopped`. The copy stays `ready`, and the fixture still lists it as a worktree. A second Cancel returns
   at `:28-30` without tidying, so the copy stays until some other change tidies copies. The board's Cancel
   (`WorkBoard.tsx:53,58`) calls the same `cancel_work_item` for a `working` task. Smallest reproduction: start a
   Dev: Quick fix task, then call `stop_run` (or `cancel_work_item`) while its writer session is still `Starting`.
   The call is refused, yet the task ends `cancelled` and `delivery_workspaces.status` stays `ready`.
3. **The Overview hides a bot's question (engine).** From 09:58 to 10:44 the task was `needs_you`, waiting for the
   PM's answer, but the delivery card read "Review the change · round 1 of 3" in every heartbeat.
   `DeliveryNow` for a `Running` run (`engine/overview.rs:110-125`) does not look at the task's state. The harness
   took no Overview snapshot during the question, so the "Needs you" list is not recorded.
4. **Harness gaps, for the next trial (harness; not fixed here):**
   - `drive` treats only run pauses as stops (`delivery_routes_trial.rs:2012`). A bot's `sbot ask` leaves the task
     `needs_you` with no pause, so the question went unlogged (`pauses` is empty). The scenario ran to its timeout
     and reported "timed out".
   - `no_process_left` counts any process whose command line names the trial folder, observers included (`:1192`).
   - `ft_copy_removed` and `qf_copy_removed` are checked only for a finished task, not after a stop.
5. **"Browser testing works here" is told to every bot (by design, `workflow/prompts.rs:258-260,293-296`).** The
   setup check proved it for dev-qa on Claude (Playwright). Both Codex change steps then failed to open a browser.
   Quick fix: "Browser verification is blocked: the browser access host was unavailable, and two native Chrome
   attempts timed out." Feature: "**Browser verification BLOCKED:** the browser access host was unavailable. Native
   Chrome access also timed out twice." Their attached logs (`data/result-evidence/01M9589HYBQMW11NX7HJB9CEYF/3/` and
   `01M958Z8WSVNVA1GW8EGZB2D3W/2/`) show a "Native Chrome fallback" through Codex's computer-use tool, aimed at the
   user's own running Google Chrome (`cua.getApp("Google Chrome")`, "Computer Use server error -10005:
   timeoutReached"), outside the trial. Nothing was opened. The Claude reviewers did the browser checks.

The bots otherwise did what the steps asked. The spec followed the template, with R1–R4 under Acceptance Criteria and
a recommended answer for every question. The reviewer reran the tests, tried 10 deliberate breakages of the change
and checked the page in a browser. The writer applied the PM's note everywhere and kept the IDs. Master chose Dev:
Quick fix with a clear request and acceptance criteria.

### What the PM saw

From the Overview snapshots (`overview/*.json`) and heartbeats:

- Setup: the check's status `problems`, which Delivery setup words as "The check found problems.". Tests: Failed,
  with the bot's detail. Browser testing: Passed.
- Quick fix: "Make the change", then "Review the change · round 1 of 3", then "Done"; task "Finished".
- Feature: "Write the spec", then "Review the spec · round 1 of 3", then "Ready for your approval" (task: "Needs your
  approval: Approve the spec"), twice. Then "Make the change" and "Review the change · round 1 of 3". At the end:
  "Cancelled", with the steps "Write the spec (done) … Make the change (done), Review the change (current), Check the
  requirements (ahead)".
- Suggestion: "Cancelled", task "Cancelled", copy `ready`, steps "Make the change (current), Review the change
  (ahead)".

What reads badly:

- For 46 minutes the card said "Review the change · round 1 of 3" while the reviewer waited for the PM's answer
  (finding 3).
- The reviewer's question makes the PM settle a Sonata rule, not a product question. It asks how to fill in a check:
  "I record the test check as `npm test` with only "keeps the zero in small cents" skipped (16 of 16 pass, exit 0)".
- "The check found problems." when the only failure is the planned failing test, which the bot's own detail calls
  "a bug in the code, not a setup problem".
- Cancelled deliveries still mark a step "(current)".
- The cancelled suggestion task shows its copy as `ready` (finding 2).
- Both Codex change results tell the PM the browser check was blocked: "No browser screenshot was obtained" (Quick
  fix), and "visual acceptance remains unverified" (Feature). This came right after Sonata told the writer
  "Browser testing works here" (finding 5).

### Cleanup

Herdr session `sonata-7468577d` stopped, and nothing listens on 4178. After the observer's watchers stopped, no
process names the trial folder or the session. The practice checkout is unchanged, with three `sonata/` branches
added. The suggestion task's copy remains at
`data/deliveries/default/01M95BVJV87E8ZXGP3QF7Y7E38/code`, registered as a worktree of the practice repository
(finding 2). Both trial folders are kept as evidence.
