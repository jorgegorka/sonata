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
setup 15, quick-fix 40, feature 60, suggestion 15), `--port <n>` (default 4178) and `--allow-pm-recovery`.
`SONATA_TRIAL_SBOT_DIR` names the folder with `sbot` when it is not `target/debug`.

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
- `overview/*.json`: the Overview at each pause and at the end of each scenario, raw and as the PM reads it.
- `receipts/`: copies of the receipts and the files they bind, and the specs the PM was asked to approve.
- `engine.log`: the engine's own log.

A pause a scenario did not plan for is logged with its reason, the step and the app's words for it, and stops that
scenario; the next one goes on. With `--allow-pm-recovery` the harness may answer it as a PM would (Another round,
or Check again), at most twice per scenario, and logs each answer as unplanned. A scenario that runs out of time is
stopped so it spends nothing more.

At the end, and on Ctrl-C, the harness stops the runtime and every pane, checks that no trial process is left and
that nothing listens on the port, and compares the practice repository's checkout with its baseline: the same HEAD,
branch and status, refs added only under `refs/heads/sonata/` and `refs/sonata/leftovers/`, and no stash.
