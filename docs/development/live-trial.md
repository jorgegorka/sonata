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
repository, imports the bundle, saves the Delivery setup, checks the four routes resolve their role steps to the
chosen bots, creates a Quick fix task without starting it (no run, and no turn on the project's branch), snapshots
the Overview and checks the practice repository is unchanged. In every run the engine finds `gh` and `glab` only in
`<trial>/forge/bin`, where only the `publish` and `publish-update` scenarios put the fakes, so the real ones never
run.

```sh
cargo build -p sbot
T=dry-$(date +%Y%m%d-%H%M%S)
SONATA_DATA_DIR=/private/tmp/sonata-flow-qa/$T/data \
SONATA_BOTS_ROOT=/private/tmp/sonata-flow-qa/$T/bots \
SONATA_HERDR_BIN=/path/to/herdr \
cargo run -p sonata-core --example delivery_routes_trial -- --dry
```

Live mode runs the same setup, then the scenarios. The full order is: `setup`, `quick-fix`, `feature`, `suggestion`,
`copy-processes`, `large-feature`, `lessons`, `defect`, `review-depth`, `turn-queue`, `held-discard`, `held-keep`,
`new-branch`, `publish`, `publish-update`. Only the first four run by default. However they are named, they run in
this order.

Every delivery takes its turn on the project's one branch (`docs/development/project-branch.md`):
`sonata/price-list-trial`, then `-2`, `-3`… after each Start a new branch, in a worktree under
`<data>/deliveries/<project>/branch-<id>/code`.
Before each scenario's delivery the harness frees the line. A task an earlier scenario left waiting for its turn, or
still on the branch (a paused one, for example), is stopped. The harness then waits for its turn to end and discards
any held changes, keeping them only when Discard is refused. These are logged as safety actions. `quick-fix`,
`feature`, `large-feature`, `lessons`, `defect` and `review-depth` need main as the practice repository has it, with
its known bug and failing test. When the project's branch already has changes, they first start a new branch, as
the PM would with Start a new branch, and their delivery starts from main's tip. The other scenarios go on where
the last delivery ended.

- `setup`: the Delivery setup check, with the real QA bot (its `qa_probe` receipt, the test run and browser testing).
- `quick-fix`: a Quick fix task in the PM's words, through the change and its review loop.
- `feature`: a Feature task. At the spec's approval the PM first requests changes with a note, then approves the
  spec that comes back; the change, its reviews and the requirements check follow.
- `suggestion`: the PM asks Master for a small change; the task is created from Master's suggestion card as the
  board creates it, then stopped once it holds its turn on the project's branch.
- `copy-processes`, **only when named**, after the four above: a Quick fix whose request asks the writer to start the
  page's server on the project's branch (`PORT=<port> npm start`) and leave it running. Once the delivery holds its
  turn, the harness starts a program of its own in the branch's worktree (`/bin/sleep`, with no `SBOT_SOCKET`), as
  the PM's, and kills it when the scenario ends.
- `large-feature`, **only when named**: a Large feature task asking for two separate changes to the page (a total
  line and a free shipping note), with three acceptance points. The PM approves the spec the first time it comes.
  Then the writer plans the parts, each part runs Dev: Quick fix in turn within the delivery's turn on the project's
  branch, and the requirements check covers every approved requirement. Name `setup` with it, so that a known
  failing test can be accepted as failed before the change.

The scenarios below run only when named, after the default four, in this order. Name `setup` with them, as with
`large-feature`: Sonata accepts the known failing test as failed before a change, and refuses it as a defect's test,
only on the setup check's record.

- `lessons`, **only when named**: a Feature that asks for a line naming the cheapest item ("Cheapest: <name> at
  <price>", the price as the list shows it, with a test) and leaves the known failing test. The PM approves each spec
  that comes. Its test is where a writer may pin the Pencil's wrong price, which a review would ask to change: the
  correction that can teach a lesson. When the code review passed from round 2 on with a lesson, the PM keeps it;
  otherwise the PM adds a lesson of its own, with quote marks in it. Then a Quick fix (the "Prices include VAT." line)
  whose writer's request must carry the lesson. The lesson is retired at the end, so no later scenario's bots get it.
  The Feature gets two thirds of the scenario's time, the Quick fix the rest.
- `defect`, **only when named**: a Dev: Fix a defect task on the practice repository's rounding bug, naming its
  failing test. The writer shows the defect with a test that fails first, at a commit of its own; the reviewer reruns
  it there; the writer fixes the bug; the review proves the same test passes after.
- `review-depth`, **only when named**: the admin allows tasks to ask for no review in Delivery setup (which leaves the
  setup check current), then two Quick fixes that ask for none run one after the other, each with up to half the
  scenario's time: the rounding fix, whose writer's full test run can pass and stand in for the review, and the VAT
  line, which leaves the failing test, so its run can't and the review runs. Delivery setup allows no such task again
  at the end, however the scenario ended.
- `turn-queue`, **only when named**: two Quick fixes (a line with the item count, then a footer), created back to
  back. The second waits for its turn while the first has the branch, and the Overview names the first as the one it
  waits for. The first runs to its end with up to half the scenario's time. The second then takes its turn where the
  first one's ended and runs to its end. If the first doesn't end in time, the harness stops it, and discards its
  changes if they are held.
- `held-discard`, **only when named**: a Quick fix (sort the list by name). Once its writer has committed on the
  branch, the PM cancels the task with the engine's cancel, as the task card does. Its turn ends held for Keep or
  Discard. A second Quick fix (a contact line) is created and waits. The PM discards the held changes. The second then
  takes its turn, and the PM stops it once it has started, since it need not run.
- `held-keep`, **only when named**: the same with another request (the euro sign before each price), and the PM
  keeps the changes.
- `new-branch`, **only when named**: a Quick fix (the cheapest item in bold). While it holds its turn, the PM clicks
  Start a new branch. Once its writer has committed, the PM cancels it and clicks again while its changes are held.
  The PM then keeps them and clicks a third time. The app disables the button while the line is busy, so the
  harness calls `start_new_project_branch` directly, to see the engine refuse. The next delivery (a line saying where
  the shop is) then runs to its end on the new branch.
- `publish`, **only when named**, after the deliveries, and local only: no network, no account, never the real
  `gh`. The harness builds a fake forge in `<trial>/forge`:
  - the fake `gh`, `glab` and `ssh` of `crates/sonata-core/tests/fixtures/forge`;
  - a Git that logs each call;
  - a bare repository that `origin` (`ssh://forge.test/acme/app.git`) reaches through the fake `ssh` the practice
    repository's `core.sshCommand` names;
  - an `upstream` bare repository that no push may touch.

  The harness adds both remotes, and the admin saves Delivery setup with GitHub draft pull requests into `main`. On
  the Overview's branch panel, the PM opens the draft pull request of the project's current branch and clicks again
  with nothing new.

  Then comes the end, which `publish-update` takes over when it is named. The pull request is gone from the forge, so
  Sonata asks before opening another. The PM confirms, `gh pr create` fails after opening it, and the PM reads the
  panel and clicks Try again once the forge lists it. Finally the PM clicks Start a new branch.

  Afterwards Delivery setup has no publication again and the practice repository no remotes. Name a delivery scenario
  before it: it publishes the current branch only when a delivery on it succeeded with a reviewed head, and otherwise
  its checks are `not_observed`. Saving a publication outdates the setup check, which is one reason it runs after the
  deliveries. It starts no bot.
- `publish-update`, **only when named**, last. Naming it names `publish` too, which opens the pull request it updates.
  With Delivery setup as the deliveries had it (no publication, no remotes), one more Quick fix (the line "All prices
  are in euros." under the list) runs to its end on the branch. The harness then serves the fake forge again and
  allows drafts again. The PM clicks Update pull request, then clicks again with nothing new. The scenario ends as
  `publish` would have, with the uncertain attempt and Start a new branch. Its forge folder is `publish`'s.

```sh
T=live-$(date +%Y%m%d-%H%M%S)
SONATA_DATA_DIR=/private/tmp/sonata-flow-qa/$T/data \
SONATA_BOTS_ROOT=/private/tmp/sonata-flow-qa/$T/bots \
SONATA_HERDR_BIN=/path/to/herdr \
cargo run -p sonata-core --example delivery_routes_trial -- --live [--scenario quick-fix]...
```

Options: `--scenario <name>` (repeatable; default setup, quick-fix, feature and suggestion), `--timeout-minutes <n>`
or `<scenario>=<n>` (defaults: setup 15, quick-fix 40, feature 60, suggestion 15, copy-processes 40, large-feature
90, lessons 90, defect 45, review-depth 40, turn-queue 60, held-discard 20, held-keep 20, new-branch 45, publish
10, publish-update 40), `--port <n>` (default 4178), `--allow-pm-recovery` and, only with it, `--answer "<text>"`:
what the PM answers a bot's question, once per scenario. Give `--answer` once. `SONATA_TRIAL_SBOT_DIR` names the
folder with `sbot` when it is not `target/debug`.

```sh
cargo run -p sonata-core --example delivery_routes_trial -- --live --scenario setup --scenario large-feature
```

```sh
cargo run -p sonata-core --example delivery_routes_trial -- --live --scenario feature \
  --allow-pm-recovery --answer "Leave the known failing test as it is and finish the review."
```

```sh
cargo run -p sonata-core --example delivery_routes_trial -- --live \
  --scenario setup,turn-queue,held-discard,held-keep,new-branch,publish-update
```

**Costs.** Live mode starts real provider sessions: Codex writes, Claude reviews and tests, and Master runs on
Claude. Every scenario spends tokens; with the default timeouts a full run may take up to two hours. The
`large-feature` scenario costs the most: a spec, its review, a plan, a change and a review for every part, and the
requirements check, for up to 90 minutes. That is why it runs only when named. So do the others after the default
four: `lessons` costs about a `feature` and a `quick-fix` together, up to 90 minutes; `defect` four bot steps (two
Codex, two Claude) and any rounds, up to 45; `review-depth` two Quick fixes, one of them perhaps without its Claude
review, up to 40; `copy-processes` one Quick fix, up to 40. `turn-queue` runs two Quick fixes to their end, up to
60; `held-discard` and `held-keep` each run a writer until its first commit and the next delivery until it takes
its turn, up to 20 each; `new-branch` a writer until its first commit, then a Quick fix to its end, up to 45.
`publish` starts no bot and spends no tokens; it takes seconds. `publish-update` runs one Quick fix to its end, up to
40, then takes seconds.

Live mode needs Herdr, a current `sbot`, Codex and Claude installed and signed in, Node.js, Git, and the page's
port free. It checks them before Sonata starts and refuses to start without them. The leftover check at the end
uses `ps` and `lsof`.

## What it records

Everything goes into the trial folder:

- `trial.log`: each step, every PM and admin action, and a heartbeat each minute while a task works. The PM's actions
  on the project's branch are logged by the app command they stand for: `cancel_work_item`, `keep_delivery_changes`,
  `discard_delivery_changes`, `start_new_project_branch` and `publish_project_branch`. Those the harness takes to free
  the line before a scenario are logged as safety actions.
- `results.json`: every check as `passed`, `failed` or `not_observed`, with its evidence (ids, commit SHAs,
  receipt ids, file hashes); checks a mode does not run are `skipped (dry)`, `skipped (live)` or
  `skipped (not selected)`. Nothing passes by default: a correction round, for example, may be `not_observed`.
  `outcome` is `finished` when the trial ran to its end, else what stopped it: a refusal before Sonata started,
  Sonata's engine or bridge not starting, an error that stopped the run, or Ctrl-C. The `trial_outcome` check fails
  with that text whenever the trial did not finish, whatever the other checks saw. `pauses` lists every stop by its
  `kind`; `observers` lists the processes the leftover check left alone. `bots_started` lists every bot start with
  its pane, its CLI's kind (`claude`, `codex`), the arguments it was started with and the environment Sonata set
  for it.
- `overview/*.json`: the Overview at each pause and question and at the end of each scenario, raw and as the PM
  reads it. The PM's reading includes:
  - each delivery's turn and its card's line about the code (held, kept, discarded, tidying up);
  - the branch panel: its name, its deliveries, its pull request and its button;
  - the earlier branches.

  The new scenarios add these snapshots:
  - `<scenario>-waits`: a delivery waiting for its turn;
  - `<scenario>-held`: a held delivery;
  - `publish-opened`, `publish-uncertain` and `publish-update-updated`.
- `receipts/`: copies of the receipts and the files they bind, and the specs the PM was asked to approve.
- `engine.log`: the engine's own log.
- `forge/` (`publish` and `publish-update`): the fake forge, with what its `gh`, `ssh` and Git logged under `state/`,
  and the last description `gh pr edit` was given (`state/edited.md`).

The program exits 0 only when the trial finished and no check failed; `not_observed` and skipped checks do not fail
it. It exits 1 otherwise, and 2 when it refuses to run at all (options it does not take, or data and bot folders that
are not fresh folders of one trial folder).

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
branch and status, refs added only under `refs/heads/sonata/`, `refs/sonata/leftovers/` and `refs/sonata/discarded/`,
and no stash.

The trial's processes are those whose command names its Herdr session, or whose working folder is in its `data`,
`bots` or `fixture` folder. The harness stops those its bots and runtime started (the session's, and those in `data`
or `bots`); one in `fixture` is reported and left alone. Any other process that names the trial folder or works
elsewhere in it, such as someone's `tail -f trial.log` or a loop that waits on it, is an observer: listed under
`observers`, never counted and never stopped.

## What it checks

Besides the checks of the trial's own setup and cleanup above:

- Every run: `forge_fakes_only` passes when each time the engine looked for `gh` or `glab` it got the trial's fake in
  `<trial>/forge/bin` or nothing, and fails when it would otherwise have run one it found on its command PATH, such
  as the user's own `gh`. `routes_exist` and `routes_resolve` cover the four routes, Dev: Fix a defect included.
- Every live run: `claude_connectors_off` reads `bots_started`: every Claude bot started with
  `ENABLE_CLAUDEAI_MCP_SERVERS=false` in its environment and `"disableClaudeAiConnectors": true` in the settings of
  its `--settings` argument; `not_observed` when no Claude bot started. `claude_memory_off` reads it the same way:
  every Claude bot started with `CLAUDE_CODE_DISABLE_AUTO_MEMORY=1` in its environment and
  `"autoMemoryEnabled": false` in its settings (fifth run, finding 1); `not_observed` when no Claude bot started.
  `nd_dialog` passes when a `<scenario>-needs-you` snapshot shows a bot's dialog on a delivery's headline, its own or
  its running part's; it is `not_observed` when no task needed the PM that way or the dialog was gone when the
  Overview was read.

By scenario:

- `setup`: the check finishes; the engine's items pass (publication skipped); the QA bot hands in a `qa_probe`
  receipt. The practice repository's one failing test reads as planned: the tests item is `already_failing` and the
  bot's own `tests` check `failed` (`setup_tests`); the browser item `passed` (`setup_browser`). After every
  scenario, `setup_browser_line` reads each delivery step's request as its bot got it: only `dev-qa`, which the setup
  check proved a browser for, is told "Browser testing works here", and every other bot "You can't use a browser
  here", a line that names no bot (before the second live trial it said the browser was checked only for `@dev-qa`).
  A step that asks the PM, such as an approval, has no bot and is left out. It is `not_observed` when no step went to
  `dev-qa` or the check proved no browser.
- `quick-fix` and `feature`: the task, its turn on the project's branch, its commits, review rounds and the finish.
  `qf_branch` checks the turn's branch: a worktree under the data folder, on a `sonata/*` branch, with the commit the
  turn started from. `qf_commits` checks the commits between the turn's start and where it ended, or the branch's tip
  while it still holds the turn. `qf_turn_ended` and `ft_turn_ended` wait up to three minutes for the turn to end. They
  start once the task finished, once the harness stopped it (its time ran out, or its bot waits for the PM's answer),
  or when it ended cancelled:
  - pass when the turn was handed on (`done`) and the delivery's folder is gone;
  - pass when it is held for Keep or Discard after a stop, which is how Sonata keeps a stopped delivery's commits;
  - fail when it is held although the task succeeded (a bot rewrote or moved the branch);
  - fail when it still holds the branch, or the branch could not be made.

  A stopped task's turn ends only after a bot that was still starting is closed.
- `feature`: besides the spec's two approvals, the reviews and the requirements check, `ft_failed_before` looks for
  an accepted review or requirements receipt with a `failed_before` check. It passes when each such check stands on
  the setup check's record (the same check, reported `failed`, with the same command), fails when one doesn't, and is
  `not_observed` when no bot used `failed_before`. A refused receipt is never recorded, so a refusal is not seen here.
- `suggestion`: the card, the task created from it, its turn on the project's branch (`sg_turn`), the Stop and the
  end of its turn (`sg_turn_ended`).
- `copy-processes`: `cp_stopped` passes when:
  - the task's chat says Sonata stopped a program a bot left on the project's branch;
  - that notice came no later than the turn's end;
  - nothing listens on the port once the turn has ended.

  It fails when the port is still held, and is `not_observed` when no program was left to stop. `cp_user_left`
  passes when the harness's own program still runs after the turn ended and the task's chat names it, quoted, as left
  running.
- `large-feature`: the spec review, the one approval and who gave it; the plan (`lf_plan`: two or more parts, each a
  task under the delivery's task running Dev: Quick fix, with `depends_on` naming parts of the plan), that the writer
  made it in Plan the parts (`lf_planner`: the visit open when the plan was made, as one writer chat serves the spec
  and the plan), and that every approved requirement is in a part's acceptance criteria (`lf_plan_covers`).
  `lf_planner_quiet` reads the planner's chat from its plan visit until that chat's next visit: it fails when the
  planner handed in other than once (the engine logs each hand-in as "a bot handed in a result" with the bot and its
  chat number; twice is allowed when a part did not succeed, as the planner then hands in a fresh result), when the
  report of a part Sonata accepted reached its bot (the report has a `delivered_at`), or when the planner wrote to the
  PM after its first hand-in (a text message to the user that is no step's request or result). `lf_one_at_a_time` reads every part's state on every poll (5 s) and fails when a poll saw two
  parts running, or when the parts' runs, by the times the engine recorded, overlapped at all; it records the longest
  overlap either way. `lf_turns` looks for a ready part that waited for its turn (`waiting_turn`) while another ran,
  and the Overview's words for it; it is `not_observed` when the plan's `depends_on` put every part after another.
  For each part: no turn or copy of its own and reviews that read the project's branch and its worktree
  (`lf_one_branch`), at least
  one commit made while its run was on (`lf_part_commits`), its review rounds with the last one `passed`
  (`lf_part_reviews`), its acceptance no earlier than that review (`lf_parts_accepted`), and its reviews' Code
  section naming the commit the part started from (`Task::started_from`) as their base, with the part's first commit
  on top of it (`lf_part_base`). Then the requirements
  check and its coverage, `failed_before` in any of the delivery's or its parts' receipts (each receipt once, though
  the plan's result carries its parts' again), the approved spec on the
  branch, both changes in the code outside `.sonata/`, and the Overview at the approval, while a part ran (with the
  parts line, and the running part named by its title on its own line, `running_part`, or on the headline when it
  waits for the PM), and at the end (`lf_overview`). Any scenario snapshots the Overview as `<scenario>-needs-you` when
  its task needs the PM with no pause and no question, as when a bot waits on a dialog in its terminal; the harness
  answers no dialog. A part's pause or its bot's question is handled as the delivery's own;
  when the PM won't answer a part's bot, the whole delivery is stopped. `large-feature.json` in the trial folder
  holds the plan, each part's run, steps, times, commits and results, every poll's count of running and waiting
  parts, and the texts the PM read on the Overview. `lf_turn_ended` reads the delivery's turn as `qf_turn_ended`
  does.
- `lessons`: `ls_proposed` passes when a review of the Feature's code that passed from round 2 on carried a lesson,
  as Sonata recorded it (with its step and round), and fails for a lesson recorded from round 1; it is
  `not_observed` when no review asked for changes that a later round passed, or the round that passed carried none.
  `ls_kept`: the PM's keep left it kept and among the lessons sent to bots; `not_observed` without a lesson to keep.
  `ls_in_prompt`: the Quick fix writer's first request has the Lessons section with the kept lesson on its own line,
  under its author (`@<bot>`, or "the user" for the PM's own), between quotes. `ls_quoted`: every line of that section
  is an author and one quoted lesson with no quote mark of its own, and the lesson's words are on no other line of
  the request. Both are `not_observed` when the writer never got its request. With the PM's own lesson the details
  say so.
- `defect`: `df_failed_first`: the reproduction passed with one `failed_as_expected` check, and Sonata recorded its
  proof with the same command at the commit it read, on a clean copy. `df_confirmed`: the checker's proof has the same
  command at the same commit. `df_passes_after`: the review of the fix passed with the same command at a later commit,
  read clean, that the failing one leads to (`git merge-base --is-ancestor` in the practice repository).
  `df_repro_commit`: the commits from the copy's base to the failing test's changed test files only, and that commit
  comes before the fix's; `not_observed` without a reproduction, or without a fix that passed (unless the
  reproduction also changed other files). `df_setup_refused` reads `engine.log` from the scenario's start for
  Sonata's refusal of a reproduction whose command the setup check saw fail ("already failed before this change"):
  it passes on such a refusal, fails when Sonata accepted such a command as the failing test, and is `not_observed`
  when no bot recorded one. `df_test_changed`: the test files the fix changed again, as Git reads them (changed both
  before and after the failing commit), are the ones Sonata recorded with the review's proof. `df_card`: the
  Overview's card shows the test-first line ("Test first: `<command>` failed before the fix and passes after it.")
  for the commits of that proof.
- `review-depth`, over both tasks (failed when either failed, else passed when either passed): `rd_skipped` passes
  when a review visit was skipped with no bot and a passed verdict, on the writer's `implement_change` receipt with a
  passed run of the setup's test command on a clean copy, no reviewer ran, and the card says "Review skipped: the
  task asked for none. @dev-writer's tests passed."; `not_observed` when the review ran. `rd_fallback` passes when one reviewer ran in each round
  and the writer's chat has Sonata's notice that says why (`review_not_skipped`, naming `dev-writer` and
  `dev-reviewer`); `not_observed` when the review was skipped or never reached.
- `turn-queue`:
  - `tq_waits`: while the first delivery has the branch, the second's turn is `waiting` and the board says it waits
    for its turn (`waiting_turn`). Its card's headline is the Overview's `waits_turn`, naming the first by its title
    as working or needing the PM, in the app's words ("Waits for its turn: <title> is changing the code first"). The
    harness polls for up to two minutes.
  - `tq_start`: the second took its turn at the commit where the first's turn ended. It is `not_observed` when the
    first's turn did not end `done`.
  - `tq_review_base`: each review of the second got a Code section naming that commit as its base ("(from `…`)") and
    as the commit the delivery started from ("This delivery started from commit `…`").
  - `tq_finished`: both tasks finished and succeeded.
- `held-discard` and `held-keep` (`hd_*`, `hk_*`):
  - `*_held`: once cancelled, the turn ended `held` with the writer's commits, the task is in Needs you, and its card
    shows the Keep or Discard line.
  - `*_waits`: the next delivery waits for its turn, its card naming the held one ("keep or discard the changes of
    <title> first").
  - `hd_discarded`: the turn is `discarded`, the branch is back at the turn's start, and `refs/sonata/discarded/<task>`
    is at the commit where the turn ended.
  - `hk_kept`: the turn is `kept`, the branch is still where it ended, and the card says "You kept its changes."
  - `*_next_start`: the next delivery took its turn at the held one's start (discard) or end (keep).
- `new-branch`:
  - `nb_refused_busy` and `nb_refused_held`: Start a new branch was refused with `projectBranchBusy`, then
    `projectBranchHeld`, and the app's words for each name the delivery.
  - `nb_accepted`: once the PM kept its changes, it was accepted, and the old branch is `retiring` or `retired`.
  - `nb_next_branch`: the next delivery took its turn on a new ready branch, named as Sonata names the next one
    (`sonata/price-list-trial-2`, or the first free `-N` after earlier scenarios' branches). The branch and the
    delivery both started from main's tip.
  - `nb_next_finished`: that delivery finished and succeeded.
  - `nb_old_kept`: the old branch is put away and its ref still points where it did, so the kept commits stay.
  - `nb_earlier`: the Overview lists the old branch under earlier branches. The Overview lists only a branch whose
    pull request has an address. This one has none, since `publish` runs later, so the check is `not_observed` unless
    a pull request was opened for it. `pub_earlier` covers the listing.
- `publish`:
  - `pub_pushed`: the fake forge's repository gained the project's branch at the reviewed commit Sonata recorded, and
    nothing else changed there.
  - `pub_draft`: `gh pr create` got `--draft`, `--repo=<the recorded forge.test/acme/app>`, `--head=<the branch>` and
    `--base=main`, after a `gh pr list` for that branch, and every `gh` call ran in an empty folder under the data
    folder.
  - `pub_lookup_first`: a second click with nothing new answers with the same pull request. Because Sonata knows its
    number, it is `updated`. `gh pr create`, the forge's `receive-pack` and `gh pr edit` don't run.
  - `pub_uncertain`: with the pull request gone from the forge, the first click asks before opening another
    (`confirm_create`). With `gh pr create` failing after it opened one and the forge listing nothing yet, the
    confirmed attempt ends `uncertain`, and the branch panel says so in the app's words. Try again, once the forge
    lists the request, finds it. Over the three clicks it opened once and pushed once.
  - `pub_earlier`: after Start a new branch, the Overview lists the branch under earlier branches with that pull
    request's address.
  - `pub_upstream_untouched`: the `upstream` repository's refs are as they were.
  - `pub_no_tracking_ref`: the practice repository's `refs/remotes/` are as they were: no push left or moved a
    remote-tracking branch.
- `publish-update`:
  - `pu_delivery`: the added Quick fix succeeded, and its turn ended `done` on the same branch with commits.
  - `pu_unpublished`: the Overview counts the deliveries the pull request lacks as the engine does, and the panel's
    button reads "Update pull request (1 new delivery)".
  - `pu_pushed`: Update pull request ended `updated` with that delivery's reviewed head, after one push that moved the
    forge's branch fast-forward (the old head leads to the new one) and nothing else there, and no `gh pr create`.
  - `pu_body`: `gh pr edit` ran once, by the pull request's number. The description it got (`state/edited.md`) has
    one `## <title>` heading per delivery the engine lists, in order: both deliveries at least. It names the pushed
    commit as `Reviewed commit:`.
  - `pu_nothing_new`: another click with nothing new answers `updated`, runs no `gh pr create`, push or `gh pr edit`,
    and the panel says "Every finished delivery is in the pull request."

  `pub_uncertain` and `pub_earlier` are then recorded at its end, as `publish` records them without it.
  `pub_upstream_untouched` and `pub_no_tracking_ref` are read again for its own clicks; a failure `publish` saw
  stays.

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

## Results, second run, 2026-12-06

The second live run, on master at ab11654, with the same tools as the first: Herdr 0.9.3 (protocol 22), codex-cli
0.174.0, Claude Code 2.1.337, Node.js v26.14.0. Times are local (CET); the database and `engine.log` use UTC, one hour
earlier.

- Dry run: `/private/tmp/sonata-flow-qa/dry-20261206-123827`. Every dry check passed (21 passed, 38 skipped (dry)).
- Live run: `/private/tmp/sonata-flow-qa/live2-20261206-1238`. Every scenario in the default order, without
  `--allow-pm-recovery`, 12:38:37 to 12:56:15 (17 min 38 s). 53 passed, 1 failed, 2 not observed, 3 skipped (live).
- Rerun: `/private/tmp/sonata-flow-qa/live2-rerun-20261206-1257`, after a harness fix (`setup_browser_line`, below):
  `--scenario setup --scenario feature`, without `--allow-pm-recovery`, 12:57:55 to 13:14:46 (16 min 51 s). 41 passed,
  none failed or not observed, 3 skipped (live), 15 skipped (not selected).
- `kept-evidence/<task>/` in the live folder holds copies of the delivery copies' evidence folders, taken once a minute
  while the run went on, so each may miss what was written in its last minute. The Quick fix's copy holds only the
  writer's two test logs, and the suggestion task's folder was never copied. The files the bots attached are in
  `data/result-evidence/` either way.
- No bot asked the PM a question and no run paused unplanned, in either run; the harness answered nothing.

### Scenarios

| Scenario | Outcome | Time | Evidence |
|---|---|---|---|
| setup | The check ended `passed`: tests `already_failing`, everything else passed | 1 min 16 s | check task `01M95JC7FQ5D4R519MJ5ESVNB2`; `qa_probe` receipt `01M95JEE7HB9TGG1XM42NMTZP2` (the bot's verdict `failed`: `tests` failed with the failing test named, `browser` passed in Playwright's own Chromium) |
| quick-fix | Finished, succeeded | 2 min 20 s | task `01M95JEGYF8ECB4DVCE3WJY2VV`, run `01M95JEH0YXXDZ3PX96JM3K5D9`, branch `sonata/fix-prices-that-lose-a-zero-wjy2vv`, commit `17ecfe0c` (Codex; 7 tests pass). Change 1 min 12 s, review 1 min 6 s: round 1 `passed`, receipt `01M95JJR1472GPJKEGW8NN7J7A` (Claude; `tests` passed, exit 0). Copy removed at 11:42:12 UTC |
| feature | Finished, succeeded | 13 min 18 s | task `01M95JJT2NRZ68BQ6DGZKPPSM1`, run `01M95JJT4MP2QCK514QWW04RQ9`, branch `sonata/show-the-total-on-the-price-list-kppsm1`: spec `c3d2922`, revised spec `834468a`, change `9a85378`. Spec reviews `01M95JTG8GCEB28WD2YNN81SEN` and `01M95JXY1WY1D7T4YZVJAXZE01`, both `passed` and both stamped round 1. Approvals: `01M95JTG9MJ3YX1TJYKDK59PJA` changes requested by `user` with the note, `01M95JXY2V5B87PXFSPTMVXDNZ` approved by `user`. Spec R1–R5, approved file sha256 `599926a4…`. Review `01M95K3HQ14QPN13S3870PQM07` round 1 `passed`; requirements check `01M95KB2E6KRM048YKFCPJNBCS` round 1 `passed`, R1–R5 covered `passed`; both with `tests` `failed_before`. Copy removed at 11:55:29 UTC |
| suggestion | Card, task, Stop and copy removal as planned | 40 s | card `01M95KBYEJT3K9BSX1NH4DDXH8` after 26 s, suggests Dev: Quick fix; task `01M95KC2EW1E1V1MYKNZGTHV5K`, run `01M95KC2HE07PF237QBKJ44MT6`. `stop_run` accepted 20 ms after the copy was made, while the writer was starting; the writer was closed when its start finished, its request never delivered (`cancelled`); then the copy was removed |
| rerun: setup | As in the live run | 1 min 51 s | `qa_probe` receipt `01M95KJWTEZJ3NA5ZNEH6YG28H` |
| rerun: feature | Finished, succeeded, with a correction round | 14 min 57 s | task `01M95KJY13PCBETB8YZ90QBE4W`, run `01M95KJY4WQ41ZR810MYVS5053`, branch `sonata/show-the-total-on-the-price-list-0qbe4w`: spec `b1348cd`, `65bab93` after the review, `76df606` after the PM's note, change `2d1a879`. Spec reviews `01M95KTAC79W8EMA7ACV53F0N1` round 1 `changes_needed`, `01M95KYA0C4JW2MRP50RY0CVJZ` round 2 `passed`, `01M95M26AXM9DZ3V33XS795ZBN` round 1 `passed` (after the PM's request). Approvals `01M95KYA1BYRMG4CBH6A513822` changes requested by `user`, `01M95M26BWX711WCQG0X5BSJZY` approved by `user`. Spec R1–R5, approved sha256 `cab0ce8f…`. Review `01M95M9366W9V0VR5YY3QCRQAR` and requirements check `01M95ME9F6S5R5V5NMFS672DYP` both `passed` in round 1, R1–R5 `passed`, both with `tests` `failed_before`. Copy removed at 12:14:43 UTC |

Feature, step by step: spec 1 min 57 s; spec review 2 min 15 s; the PM requested changes; spec revised in 1 min 0 s
and reviewed again in 49 s; approved; change 1 min 52 s; review 1 min 10 s; requirements check 4 min 6 s.

Rerun Feature: spec 2 min 13 s; spec review 1 min 49 s, `changes_needed` ("F1: R3 can't be checked": the page can
only render today's items, so the example totals in R3 could not be tested); spec revised in 1 min 25 s; review 45 s,
`passed` (round 2); the PM requested changes; revised in 1 min 13 s; reviewed in 51 s, `passed` (round 1 again: the
PM's request starts the loop's rounds anew); approved; change 2 min 22 s; review 1 min 23 s; requirements check 2 min
50 s.

### Checks

The live run's result, then the rerun's (— where the rerun did not run the scenario).

| Check | Live | Rerun | Cause |
|---|---|---|---|
| isolation | passed | passed | fresh folders, no link out |
| sbot | passed | passed | `target/debug/sbot` newer than its sources |
| providers | passed | passed | the app's detection: Codex and Claude installed and signed in |
| port_free_at_start | passed | passed | 4178 free |
| fixture | passed | passed | 1 commit on main |
| fixture_tests | passed | passed | 3 pass, 1 fails |
| fixture_page | passed | passed | the page answered on 4178 |
| herdr | passed | passed | 0.9.3, protocol 22 |
| project | passed | passed | Master on Claude, the practice repository |
| import | passed | passed | 1 skill, 3 bots, 3 routes |
| bot_providers | passed | passed | dev-writer on Codex, dev-reviewer and dev-qa on Claude |
| delivery_settings | passed | passed | 0 problems |
| routes_exist | passed | passed | all three |
| routes_resolve | passed | passed | each role step takes its role's bot |
| quick_fix_unstarted, overview_not_started, no_bot_started | skipped (live) | skipped (live) | dry-only checks |
| baseline | passed | passed | checkout unchanged; 2 `sonata/` branches added (rerun: 1) |
| runtime_stopped | passed | passed | Herdr sessions `sonata-c434fff5` and `sonata-aa593739` stopped |
| no_process_left | passed | passed | 0 trial processes. The live run listed one observer and left it alone: the reporter's own wait loop on `trial.log` (`until grep … trial.log …; sleep 60`) |
| port_free_at_end | passed | passed | nothing listens on 4178 |
| setup_finished | passed | passed | status `passed` |
| setup_engine_items | passed | passed | repository, copy, roles passed; publication skipped |
| setup_qa_probe | passed | passed | receipts above, the bot's verdict `failed` |
| setup_tests | passed | passed | the tests item `already_failing`; the bot's `tests` check `failed`, naming "keeps the zero in small cents" |
| setup_browser | passed | passed | Playwright's own Chromium, a screenshot (the item has no detail text) |
| setup_browser_line | **failed** | passed | **Harness**, fixed. In the live run every bot was told the right thing: `dev-qa` "Browser testing works here" in its one step, the 9 other bot steps "checked only for @dev-qa". The check also read the Feature's two approval requests, empty system messages to `user`, and failed: "@user was not told to keep off a browser (its line: none)". `browser_line` counted every visit's request. Rerun: "@dev-qa told it works in 1 step message(s); 8 to other bots keep them off a browser", the approvals listed as left out |
| qf_started | passed | — | task and run above |
| qf_copy | passed | — | under `data/deliveries`, on a `sonata/` branch |
| qf_commits | passed | — | 1 commit, `17ecfe0c` |
| qf_reviews | passed | — | 1 round, `passed` |
| qf_correction_round | not observed | — | **Simply didn't happen.** The review passed in round 1 |
| qf_finished | passed | — | finished, succeeded |
| qf_copy_removed | passed | — | removed at 11:42:12 UTC, folder gone |
| ft_started | passed | passed | task and run above |
| ft_spec_review | passed | passed | live: 1 round, `passed`; rerun: 2 rounds, `changes_needed` then `passed` |
| ft_first_approval | passed | passed | `.sonata/specs/price-list-total.md` |
| ft_changes_requested | passed | passed | accepted |
| ft_note_reached_writer | passed | passed | the next spec request carries the note |
| ft_spec_back | passed | passed | sha256 `db93ad84…` became `599926a4…` (rerun: `2040e806…` became `cab0ce8f…`), reviewed again and `passed` |
| ft_approved | passed | passed | accepted |
| ft_approver | passed | passed | both answers `decided_by = user` |
| ft_spec_kept | passed | passed | the branch's spec matches the approved file byte for byte |
| ft_reviews | passed | passed | 1 round, `passed` |
| ft_correction_round | not observed | passed | live: **simply didn't happen**, every round 1 passed. Rerun: the spec review's round 1 asked for changes and round 2 passed, the first correction round seen live |
| ft_final_check | passed | passed | 1 round, `passed` |
| ft_coverage | passed | passed | R1–R5 `passed` |
| ft_failed_before | passed | passed | the review and the requirements check each called `tests` (`npm test`, exit 1) `failed_before`, naming "keeps the zero in small cents"; Sonata accepted all four receipts; the setup check had recorded `npm test` `failed` |
| ft_note_in_code | passed | passed | `€` in the change |
| ft_finished | passed | passed | finished, succeeded |
| ft_copy_removed | passed | passed | removed at 11:55:29 UTC (rerun 12:14:43 UTC), folder gone |
| sg_card | passed | — | card within 26 s |
| sg_route, sg_route_quick_fix | passed | — | Dev: Quick fix |
| sg_task_created | passed | — | as the board creates it |
| sg_request_by | passed | — | `request_by` NULL |
| sg_copy | passed | — | copy ready on its `sonata/` branch |
| sg_stopped | passed | — | run `stopped`, task `cancelled` |
| sg_copy_removed | passed | — | removed at 11:56:09 UTC, folder gone |

### Findings

1. **A known failing test no longer blocks a review (fixes 60e7dc0 and ab11654 hold live).** Every delivery step's
   Code section said "The setup check saw these already failing: “The tests ran (node --test): 4 tests, 3 passed, 1
   failed. Failing test: 'keeps the zero in small cents' …”". In both Feature runs the reviewer and the requirements
   check handed in `passed` with `{"name": "tests", "command": "npm test", "exit_code": 1, "status":
   "failed_before"}` and a reason such as "Only the known pre-existing failure remains: 'keeps the zero in small cents'
   (test/price.test.js:17, expected '1.05', got '1.5'), which the setup check recorded and the request leaves alone.
   11 tests, 10 passed". Sonata accepted all four; no bot asked the PM. The Quick fix fixed that test, so its review
   ran `npm test` with exit 0 and needed no `failed_before`.
2. **Stop while the bot starts now finishes (fix 20edeba holds live).** `engine.log`: 11:56:02.499 "the user stopped
   the workflow run of a task; the task is cancelled", 11:56:09.173 "the session went away while its CLI started;
   closing it" (dev-writer), 11:56:09.319 "removed the task's copy of the code". `stop_run` returned ok.
3. **No bot reached for a browser it wasn't told it had, nor for the user's browser or desktop (fix abaa5be holds
   live).** Neither evidence nor any bot message holds "cua", "computer" or "Chrome"; "computer" appears only in
   Sonata's own line "Never use the user's own browser, screen or apps…". Every writer and reviewer result says no
   browser was opened. Only `dev-qa` used one, through the Playwright MCP tools (its own Chromium, pages on
   127.0.0.1). The bots' own transcripts agree, read for this trial only: the Codex writer's three sessions were
   offered a computer-use tool but made only `exec` calls (shell commands and patches); the Claude reviewer used only
   Bash and Write, Master Skill and Bash, and no Claude bot used a Chrome or computer-use tool.
4. **The Codex writer reads the user's own Codex memories (provider).** In all three writer sessions (both runs), its
   first call ran `rg -n 'dev-delivery|spec approval|Dev: Feature|sbot result' ~/.codex/memories/MEMORY.md`,
   outside the trial. Codex's own instructions, which carry a summary of the user's memories, point it there; Sonata's
   request does not. It only read, but notes from the user's other work came into the writer's context. A matter for
   the launch guards to decide at the Phase 4 pause, with `--disable computer_use`. No Claude bot named a path outside
   the trial.
5. **`setup_browser_line` counted the approval steps as bots (harness, fixed).** The approval step's request is a
   system message to the PM, so it carries no Code section. `told_bot` in `delivery_routes_trial.rs` now leaves out a
   request to no bot, with the unit test `a_step_that_asks_the_pm_is_no_bot_told_about_a_browser`; the rerun passed.
6. **Not exercised:** no bot asked the PM, so the Overview's question line (7561942) was not seen live. No review of
   the code and no requirements check has sent work back live yet; the one correction round was the spec review's.

### What the PM saw

Delivery setup, from the recorded check in the app's words (the harness keeps no Delivery setup snapshot): "The setup
passed its check." Code folder and branch, A separate copy of the code, Bots' AI companies: Passed. Where pull
requests go: Skipped. Tests: Some already fail, "The tests run here; some already fail: “The tests ran (node --test): 4
tests, 3 passed, 1 failed. Failing test: 'keeps the zero in small cents' (test/price.test.js:17) - expected '1.05', got
'1.5'”. Deliveries will treat these as already failing." Browser testing: Passed.

From the Overview snapshots (`overview/*.json`) and heartbeats:

- Quick fix: "Make the change", then "Review the change · round 1 of 3", then "Done"; task "Finished".
- Feature: "Write the spec", then "Review the spec · round 1 of 3", then "Ready for your approval" (task: "Needs your
  approval: Approve the spec", under Needs you), twice. Then "Make the change", "Review the change · round 1 of 3",
  "Check the requirements · round 1 of 2", and "Done" with "Verified: 5/5 requirements", every step "(done)". The
  card's `failed_before` names "Review the change" and "Check the requirements", each with `tests`, which the app
  words "Review the change passed. 1 check already failed before this change: tests".
- Rerun Feature, besides: "Changes requested (round 2 of 3)" while the writer revised the spec, then "Review the spec
  · round 2 of 3".
- Suggestion: "Cancelled", task "Cancelled", copy removed, steps "Make the change (stopped), Review the change
  (ahead)".

What reads badly:

- In the Quick fix both bots leave the PM a browser check that no step will do. Writer: "Browser verification still
  needs @dev-qa to confirm the visible price list, including Pencil at 1.05." Reviewer: "One check is still open:
  @dev-qa should look at the price list in a browser." Quick fix has no step for `dev-qa`; the bots take it from the
  Code section's "Browser testing was checked only for @dev-qa. Do not open a browser; if the change needs one, say so
  in your result." (`workflow/prompts.rs:316-319`).
- The spec the PM approved in the live run puts Sonata's process into a requirement: "R1: … @dev-qa verifies its
  visible placement in the permitted browser and records a screenshot." In the rerun the reviewer asked to move such
  notes to Boundaries, and the writer did.
- "Changes requested (round 2 of 3)" when round 1's review asked for the changes. It is the round the writer works
  toward, as designed (`workflow/gates.rs:404-406`), but it can read as the second review asking.
- The setup check task's result opens "QA probe: verdict **failed** (1 test fails; the browser works)", while Delivery
  setup says "The setup passed its check."
- Master's suggestion asks for "`npm test` still passes" (acceptance criterion 4) and tells the PM "`npm test` must
  still pass", though one test already fails on `main`. The task was stopped before any bot read it.

### Compared with the first run

- Time: 17 min 38 s for every scenario, against 66 minutes, of which the Feature waited 46 on a question.
- Results: 53 passed, 1 failed, 2 not observed, against 44, 2 and 8 (with two new checks, 59 against 57). The one
  failure was the harness's own, and passed on the rerun.
- Feature: blocked at the code review then (`passed` refused while a test failed, the bot asked the PM); finished now,
  twice, with the known failing test recorded as `failed_before`.
- Browser: then both Codex change steps tried the user's Chrome through computer-use, and the Claude reviewers tested
  in a browser; now only `dev-qa` opened one.
- Stop while starting: then refused with `SessionStarting`, the copy left behind; now accepted, the copy removed.
- Delivery setup: "The check found problems." then; "The setup passed its check." with the already-failing notice now.
  A cancelled delivery's step reads "(stopped)", no longer "(current)".
- Correction round: first seen live, in the rerun's spec review loop.

### Harness fix and rerun

`setup_browser_line` read the approval step's request to the PM as a bot's. The fix is in
`crates/sonata-core/examples/delivery_routes_trial.rs` only (`told_bot`, its use in `browser_line`, a unit test), with
the matching line under "What it checks". The rerun ran the two scenarios the check needs: setup, which proves the
browser, and feature, the route with approvals. `cargo test --workspace`: 1707 passed, 0 failed, 28 ignored.

### Cleanup

Herdr sessions `sonata-c434fff5` and `sonata-aa593739` stopped. No trial process is left, and nothing listens on 4178.
Every copy was removed and no worktree is left; the practice checkouts are unchanged, with the delivered `sonata/`
branches added. The harness's cleanup checks passed in both runs. All trial folders are kept as evidence.

## Results, third run, 2026-12-06

A short check that bots still start with the launch guards ([delivery-settings.md](delivery-settings.md) §3.4,
"Launch guards"), on master at 9a6003f with the guards not yet committed. Same tools as before: Herdr 0.9.3 (protocol
22), codex-cli 0.174.0, Claude Code 2.1.337.

- Live run: `/private/tmp/sonata-flow-qa/live3-20261206-1410`, `--scenario setup --scenario quick-fix`, without
  `--allow-pm-recovery`, 14:10:22 to 14:14:55 (4 min 33 s). 29 passed, none failed, 2 not observed, 3 skipped (live),
  25 skipped (not selected). No bot asked the PM and no run paused.
- Setup: the check `passed` (tests `already_failing`, browser passed in Playwright's own Chromium), `qa_probe` receipt
  `01M95QQ56TYGRC01ESJ18KZ1PJ`.
- Quick fix: finished, succeeded, in 2 min 50 s: task `01M95QQ93GC1F4MFPCDZZACXDH`, commit `d0846fb5` (Codex), review
  round 1 `passed`, receipt `01M95QWAR8WPTVYMG6YME0GX9A` (Claude). Copy removed at 13:14:49 UTC.
- Not observed: `qf_correction_round` (the review passed in round 1) and `setup_browser_line` (neither scenario has a
  step for `dev-qa`; both other bots were told they can't use a browser).

What the launch guards did, from `bots_started` in `results.json` and the bots' own transcripts, read for this trial
only:

- **Every bot started with them.** `dev-qa` and `dev-reviewer` (Claude) with `--no-chrome`, which Sonata read in the
  installed Claude Code's `--help`; `dev-writer` (Codex) with the six `-c` keys. Each start was fresh; no resume and no
  Master start happened in these two scenarios. `engine.log` has no warning about an unreadable `--help`.
- **Codex: no computer-use tool, no memories.** The writer's session was offered `exec`, `wait`,
  `request_user_input`, `sleep` and the collaboration tools; in the second run the same list also had `mcp__cua_repl`
  (`js`, `js_reset`). Its instructions no longer mention the user's memories (15 mentions in the second run, none
  now), and it read nothing in `~/.codex/memories`: its only `MEMORY.md` lookup was in its own bot folder. It made 8
  `exec` calls and nothing else. Codex's instructions still name the user's own `node_repl` MCP server, as in the
  second run, though its tools were not among those offered.
- **Claude: no Claude in Chrome.** In the second run every Claude bot's transcript listed Claude in Chrome's tools
  and instructions (`deferred_tools_delta`, `mcp_instructions_delta`); now neither does, and "claude-in-chrome" appears
  only as the name of a skill in the user's skill listing. `dev-qa` used Playwright's tools, `dev-reviewer` only Bash.

Herdr session `sonata-ab9a3a70` stopped; no trial process is left, nothing listens on 4178, and the practice
checkout is unchanged with its `sonata/` branch added.

## Results, Large feature, 2026-12-06

The first live run of Dev: Large feature, on master at 2476b80 with the `large-feature` scenario not yet committed.
Herdr 0.9.3 (protocol 22), codex-cli 0.174.0, Claude Code 2.1.337, Node.js v26.14.0. Times are local (CET); the
database and `engine.log` use UTC, one hour earlier.

- Dry run: `/private/tmp/sonata-flow-qa/dry-20261206-153748`, with the final harness: 21 passed, 61 skipped (dry).
- Live run: `/private/tmp/sonata-flow-qa/live4-20261206-1435`, `--scenario setup --scenario large-feature`, without
  `--allow-pm-recovery`, 14:35:48 to 15:02:45 (26 min 57 s). 46 passed, 1 failed (`lf_planner`), 0 not observed, 3
  skipped (live), 32 skipped (not selected).
- Rerun: `/private/tmp/sonata-flow-qa/live4-rerun-20261206-1508`, the same scenarios after a harness fix (below),
  15:08:50 to 15:36:35 (27 min 45 s). 47 passed, none failed or not observed, 3 skipped (live), 32 skipped (not
  selected).
- In both runs no bot asked the PM and no run paused except at the planned approval; the harness approved the spec at
  the first approval and did nothing else as the PM.

### Scenarios

| Scenario | Outcome | Time | Evidence |
|---|---|---|---|
| setup | The check ended `passed`: tests `already_failing`, everything else passed | 1 min 55 s | `qa_probe` receipt `01M95S69EY7A20Q3TR0PZJV17Y` (the bot's verdict `failed`, "keeps the zero in small cents") |
| large-feature | Finished, succeeded | 24 min 55 s | task `01M95S69S757103C5DDN2ACXEM`, run `01M95S69WEPXZNWFPGX7G1CVPB`, branch `sonata/show-the-total-and-a-free-shipping-note-2acxem`. Spec `.sonata/specs/price-list-additions.md`, R1–R2, approved sha256 `327f9c88…` (approval `01M95SHSFB3ZE66BAQQKC91KY5`, `user`). Plan `01M95SKS5J6B3VJ5R2KEXWYY04` with 2 parts. Requirements check `01M95TKW4B25149TA0NPRCFX1K` round 1 `passed`, R1 R2 `passed`. Copy removed at 14:02:38 UTC |
| rerun: setup | As in the live run | 2 min 33 s | `qa_probe` receipt `01M95V3YEFGG8VTD5RBCAJMGE9` |
| rerun: large-feature | Finished, succeeded, with a code review correction round | 25 min 5 s | task `01M95V40M757TWMCTJ5EZP05RB`, run `01M95V40P9AE7VFB34J469TDP5`, branch `sonata/show-the-total-and-a-free-shipping-note-zp05rb`. Spec `.sonata/specs/price-list-extras.md`, R1–R4, approved sha256 `b125d4cf…` (approval `01M95VEPC2HPKTP0QEVNVF2KCJ`, `user`). Plan `01M95VGG7ZJZXS3XZ7289XK6AE` with 2 parts. Requirements check `01M95WHVKPB8WWX1GAT13CJMFR` round 1 `passed`, R1–R4 `passed`. Copy removed at 14:36:29 UTC |

The plan, both runs: two parts below the delivery's task, each a Dev: Quick fix with the approved spec in `files`,
both with `depends_on: []`, started by `dev-writer` (Codex) in Plan the parts in the chat that wrote the spec.

| | Live | Rerun |
|---|---|---|
| Part 1 | `total` "Add the calculated total below the price list", criteria `price-list-additions:R1` | `total` "Add the calculated total and its tests", criteria `price-list-extras:R1`, `R3` |
| Part 2 | `shipping-note` "Add the free shipping note below the title", criteria `price-list-additions:R2` | `free-shipping-note` "Add the free shipping note and its test", criteria `price-list-extras:R2`, `R4` |

Step by step (live, then rerun):

- Spec 2 min 3 s / 1 min 48 s; spec review 2 min 28 s / 2 min 11 s, `changes_needed` in both (live: say that the
  Pencil's `1.5` makes the total look 45 cents wrong until the price fix ships; rerun: the two requested tests were
  only a constraint, not acceptance criteria); spec revised in 1 min 10 s / 1 min 15 s; reviewed again in 35 s /
  36 s, `passed` (round 2); approved 4.6 s / 1.0 s after the request.
- Plan the parts: 13 min 40 s / 15 min 38 s, of which writing the plan 1 min 1 s / 58 s, the rest the parts.
- Part 1, live: 7 min 38 s (13:45:06 to 13:52:44 UTC): change 3 min 38 s, commit `4233daf4`; review 4 min 0 s,
  round 1 `passed`, receipt `01M95T1RNYYECT0G27MEY1P1W0`. Rerun: 8 min 38 s: change 2 min 58 s, commit `25472b91`;
  review 2 min 44 s, round 1 `changes_needed` (receipt `01M95VTY461X2X1R93EHQYT1HF`: a new test pinned the Pencil's
  wrong `1.5`, so it would break when the price fix ships); change 1 min 45 s, commit `bb4b97e6`; review 1 min 11 s,
  round 2 `passed` (`01M95W09K58J3NBSK9SVNABE97`).
- Part 2, live: 5 min 1 s (13:52:44.783 to 13:57:45.709 UTC): change 2 min 20 s, commit `d0525382`; review 2 min 41 s,
  round 1 `passed` (`01M95TAYJAXJHCKYYWSGYWABPH`). Rerun: 6 min 2 s: change 3 min 28 s, commit `f5f1c1b0`; review 2
  min 34 s, round 1 `passed` (`01M95WBAW8F18CVQZMGMSS8K91`).
- Part 2 started 12 ms (rerun 13 ms) after part 1 ended; each part was accepted 2–3 ms after its review passed.
- Check the requirements: 4 min 52 s / 3 min 34 s, round 1 `passed`.
- Commits outside the parts are the spec's two, in both runs. No part had a copy of its own; every part review's
  receipt names the delivery's branch and folder, `dirty: false`. After the run only the practice checkout's own
  worktree is left.

### Checks

The live run's result, then the rerun's. Checks outside `large-feature` passed in both runs as in the earlier runs
(isolation, sbot, providers, fixture, herdr, project, import, bot providers, delivery settings, routes, baseline: 1
`sonata/` branch added) and are not repeated here; `setup_*` all passed.

| Check | Live | Rerun | Cause |
|---|---|---|---|
| lf_started | passed | passed | task and run above |
| lf_spec_review | passed | passed | 2 rounds each |
| lf_approval | passed | passed | the approval named the spec file |
| lf_approved | passed | passed | accepted |
| lf_approver | passed | passed | 1 approval, answered `approved` by `user` |
| lf_plan | passed | passed | 2 parts, Dev: Quick fix, `depends_on: []` |
| lf_planner | **failed** | passed | **Harness**, fixed. Live it said "@dev-writer at spec visit 1": the plan's chat also wrote the spec, and the harness took the first visit in that chat. Rerun: "@dev-writer at plan visit 1" |
| lf_plan_covers | passed | passed | live R1, R2; rerun R1–R4. The live detail read `"total": ["R1", "R2"]` because the total's instructions mention R2 ("no shipping note or R2 test"); the check now reads acceptance criteria only (after the rerun; the criteria give R1 / R2 live and R1, R3 / R2, R4 in the rerun, so both still pass) |
| lf_one_at_a_time | passed | passed | 209 / 218 polls while parts existed, at most 1 running, 0 polls with two; the runs' recorded times overlap by 0 ms |
| lf_turns | passed | passed | part 2 `waiting_turn` in 91 / 103 polls; the Overview's waiting list said "Waits for its turn: parts of one delivery run one at a time because they share one copy of the code." |
| lf_one_copy | passed | passed | no part copy; 2 / 3 reviews read the delivery's branch at `data/deliveries/default/<task>/code` |
| lf_part_commits | passed | passed | live 1 + 1, rerun 2 + 1, each made while its part ran |
| lf_part_reviews | passed | passed | live 1 round each; rerun total 2 rounds, note 1, last `passed` |
| lf_parts_accepted | passed | passed | each accepted after its review passed |
| lf_correction_round | passed | passed | live: the spec review; rerun: the spec review and the total's code review, the first code review correction seen live |
| lf_final_check | passed | passed | 1 round, `passed` |
| lf_coverage | passed | passed | R1 R2 / R1–R4 `passed` |
| lf_failed_before | passed | passed | `tests` (`npm test`) `failed_before` in every part review and the requirements check, all accepted; the setup check recorded the same command `failed`. The live detail listed the part receipts twice (the plan's result carries them again): harness display, fixed before the rerun |
| lf_spec_kept | passed | passed | the branch's spec matches the approved file |
| lf_in_code | passed | passed | "Total", a euro sign and "free shipping" in added lines outside `.sonata` |
| lf_overview | passed | passed | approval, a part running with the parts line, and the end |
| lf_finished | passed | passed | finished, succeeded |
| lf_copy_removed | passed | passed | removed, folder gone |
| runtime_stopped, no_process_left, port_free_at_end | passed | passed | live: two processes were left in the removed copy and the harness stopped them first (finding 3) |

### Findings

1. **One part at a time holds live.** Part 2 waited with `waiting_turn` until part 1 finished and started 12 ms
   later; no poll saw two parts running. Both parts worked in the one copy, on the one branch, and Sonata accepted
   each only after its review passed (`automatic_child_review`).
2. **Each part's result wakes the planner while its result is held (engine, with the pack).** A part's final report
   goes to the chat that started the part, the writer's plan chat (`collect`, `store/orchestration.rs:221-244`
   marks it `orchestration_event`), so Codex takes a turn on each. Live, after part 1 it tried to accept the part
   ("Review requires a completed execution and a nonempty explanation", refused, already accepted) and handed in its
   plan result again at 13:54:23 UTC, which replaced the one it gave at the start (`store/work_items.rs:651`, latest
   wins). That mid-run text is the plan step's result the PM reads. After part 2 it tried `--verdict` with the step
   closed, then `sbot reply`, a loose message to the PM. The rerun kept its first result but wrote to the PM after
   each part (14:28:27 and 14:34:10 UTC). The plan step says "You may hand it in right after starting the parts:
   Sonata keeps it until every part is done" and nothing about the parts' reports that will arrive. Smallest repro:
   a Large feature with two parts, the writer hands in right after `sbot orchestration start`; when part 1 ends its
   report reaches the writer, whose second `sbot result` replaces the held one.
3. **A bot's server outlived the delivery (bot; engine gap).** Live, the spec reviewer (Claude) ran `PORT=4178 npm
   start` in the copy at 13:41:01 UTC, then `pkill -f "node server.js"; lsof -nP -iTCP:4178 -sTCP:LISTEN || echo
   "server stopped"`, which printed "server stopped", and told the PM "I fetched the running page with curl and then
   stopped the server." PID 81937 kept 4178 to the end: the part 2 writer's HTTP check failed with `EADDRINUSE`, the
   part 1 reviewer used 4188 and `dev-qa` 4198; the part 2 reviewer told the PM "The PORT=4178 check couldn't
   run because of the leftover server." Why `pkill` missed it is not known. Sonata removed the copy at 14:02:38 UTC
   (`engine/delivery.rs:656`) with the server still running in it; the harness found `npm start` (81893) and `node
   server.js` (81937) with their folder in the removed copy and sent TERM, so its cleanup checks passed. Not seen in
   the rerun. The "Stop the server when you are done." line is the trial's own test environment setting.
4. **A Claude Code dialog held the requirements check for 2 minutes (provider).** Live, `dev-qa` ran a command with
   `rm -rf $d` (a shell variable) at 13:58:35 UTC; Claude Code's own safety check showed a dialog, Sonata posted
   `bot_blocked` ("The bot is waiting on a dialog in its terminal.", `engine.rs:1290`) and the task read Needs you
   for two heartbeats while the Overview's line stayed "Check the requirements · round 1 of 2". At 14:00:35 Claude Code
   denied the command itself ("denied by a built-in Claude Code safety check, not by the user") and the bot went on
   without it. The harness took no Overview snapshot then; it now snapshots `<scenario>-needs-you` (not exercised in
   the rerun, which had no such state).
5. **A dropped API connection, recovered (provider).** Live, the part 1 reviewer's Claude Code stopped with "API
   Error: Connection lost mid-response"; Sonata posted the terminal's text to the PM as a `raw_fallback` message at
   13:51:01 UTC, reminded the bot, and the review passed 1 min 43 s later.
6. **Small frictions (bots).** Codex tried `sbot workflows` (both runs) and `sbot workflow show` (rerun), refused:
   "Only @master can use …". Playwright refused to save `dev-qa`'s screenshot in the delivery's evidence folder
   ("outside allowed roots"); it saved in its own folder and copied.
7. **Harness bugs, fixed in `delivery_routes_trial.rs` only:** `lf_planner` (`planning_visit`, the visit open when the
   plan was made; unit test `the_planner_is_the_visit_that_was_open_when_the_plan_was_made`), receipts counted once
   in `failed_before`, `lf_plan_covers` on acceptance criteria (unit test
   `every_approved_requirement_is_in_a_parts_acceptance_criteria_as_a_word_of_its_own`), and the `needs-you` snapshot.

### What the PM saw

From the Overview snapshots (`overview/*.json`), the same in both runs except the counts:

- "Ready for your approval", task "Needs your approval: Approve the spec" under Needs you; steps "Write the spec
  (done), Review the spec (done), Approve the spec (current), Plan the parts (ahead), Check the requirements (ahead)".
- "Plan the parts", "Parts: 0 of 2 done", task "In progress", and under waiting: "Add the free shipping note below the
  title - Waits for its turn: parts of one delivery run one at a time because they share one copy of the code."
- "Plan the parts", "Parts: 1 of 2 done".
- "Check the requirements · round 1 of 2", "Parts: 2 of 2 done".
- "Done", "Verified: 2/2 requirements" (rerun 4/4), task "Finished", every step "(done)".
- The check's result, live: "Both changes work. I checked both requirements in a browser, and each one works
  without the other. … I didn't check other browsers or phone sizes." Rerun: "… I tested the page in a browser at
  desktop and phone widths."

What reads badly:

- For 12–15 minutes, while the parts are built and reviewed, the card says only "Plan the parts" and "Parts: 0 of 2
  done" or "1 of 2 done". Nothing says which part runs, at which step or round, or which bot works on it; the running
  part is in no Overview list, only the waiting one is.
- The plan step's result is from before the parts finished. Live: "The total is implemented and verified; the
  shipping-note part is now running … R2: Still running. Its result has not yet been verified, so this is not a
  completion claim for the whole feature." Rerun: "This completes planning; implementation and review results are
  still pending." Both are shown after both parts passed.
- The writer's loose messages next to it (finding 2), such as "Sonata already records the total task as succeeded,
  so it rejected a duplicate review update." (rerun) and, live, a second summary after the step had closed.
- Live, two minutes of Needs you with no question and no pause, and a terminal dump with "API Error: Connection lost
  mid-response" in the PM's messages (findings 4 and 5).
- Live, the spec reviewer's "I … stopped the server" was not true, and three later results tell the PM about a
  leftover server on 4178 (finding 3).
- Live, the note part's reviewer: "This commit builds on the total commit's move of the page code into
  `src/page.js`, so it can't be shipped alone as-is", though the request says either change can go live without the
  other and the plan gave both parts `depends_on: []`. Parts share one branch, so each builds on the one before.

### Cleanup

Herdr sessions `sonata-763e43e8` and `sonata-f32937ac` stopped. No trial process is left, nothing listens on 4178,
both copies were removed and no worktree is left; the practice checkouts are unchanged, each with its `sonata/` branch
added. The harness's cleanup checks passed in both runs. All trial folders are kept as evidence.

## Results, fifth run (T28), 2026-12-07

The fifth live run, on master at c8428ed, in three batches run one after another, with real bots. Herdr 0.9.3
(protocol 22), codex-cli 0.174.0, Claude Code 2.1.337, Node.js v26.14.0; `grok --version` gave 1.0.104, but no bot
ran on Grok. Times are local (CET); the database and `engine.log` use UTC, one hour earlier. `sbot` was built first,
and port 4178 was free before each batch.

An earlier attempt at this run was lost when the machine restarted, before any result was recorded. The restart also
cleared `/private/tmp`, and with it the evidence folders of the four earlier runs above; their results stand as
written. This time each batch's results were written here as soon as the batch ended. Each batch's console output is
kept beside its folder, as `<folder>.console.log`.

### Batch A: the default four, copy-processes and publish

- Folder: `/private/tmp/sonata-flow-qa/live5-a-20261207-085203`.
- Command: `--live --scenario setup --scenario quick-fix --scenario feature --scenario suggestion --scenario
  copy-processes --scenario publish`, without `--allow-pm-recovery`.
- 08:52:03 to 09:14:53 (22 min 50 s). 65 passed, none failed, 3 not observed, 3 skipped (live), 38 skipped (not
  selected).
- No bot asked the PM and no run paused unplanned (`pauses` is empty). No rerun.

| Scenario | Outcome | Time | Evidence |
|---|---|---|---|
| setup | The check ended `passed`: tests `already_failing`, everything else passed | 1 min 26 s | check task `01M97QT3YDCQV8D2QN7MTTKBQS`; `qa_probe` receipt `01M97QWN4D49SVD7JJJW14G2K5` (the bot's verdict `failed`, naming "keeps the zero in small cents") |
| quick-fix | Finished, succeeded | 3 min 25 s | task `01M97QWQ6G53R5JNZFPGHWT6NR`, branch `sonata/fix-prices-that-lose-a-zero-hwt6nr`: test `0379687`, fix `100abe7` (Codex). Change 1 min 47 s; review 1 min 37 s, round 1 `passed` (7 tests pass) |
| feature | Finished, succeeded | 14 min 45 s | task `01M97R3038Q85CGG9AF3QPHGCT`, branch `sonata/show-the-total-on-the-price-list-qphgct`: spec `379bed4`, revised spec `2df73c5`, change `8b59dbc`. Spec R1–R4, approved sha256 `eed5ac1b…`. Review `01M97RQH7NSTKNV2R5NTR8FGT0` and requirements check `01M97RXXEPCAKDVS6C6TR565PW`, both round 1 `passed`, with `tests` `failed_before` |
| suggestion | Card, task, Stop and copy removal as planned | 40 s | card `01M97RYT56HBGFYN0X4VFMXXVD` suggests Dev: Quick fix; task `01M97RYX4DWTRQ1JRXY5HRQRWF` stopped while its writer started; copy removed at 08:12:18 UTC |
| copy-processes | Finished, succeeded | 2 min 26 s | task `01M97RZ72RRGQB8VY5S4KRY36M`, commit `4f60a65`; change 1 min 27 s, review 58 s, round 1 `passed`. Notices `bot_programs_running` (“npm start”, “node server.js”), `copy_programs_stopped` (“npm start”), `copy_programs_left` (“sleep 3000”) |
| publish | As planned | 2 s | 3 deliveries could be published. Feature: draft `https://forge.test/acme/app/pull/1` at `8b59dbc`; the second click answered the same request. Quick fix: `uncertain`, then Try again found `pull/2`. `forge/state/` |

Feature, step by step: spec 2 min 21 s; spec review 1 min 36 s, `passed`; the PM requested changes; spec revised in
1 min 40 s and reviewed again in 45 s, `passed`; approved; change 3 min 25 s; review 1 min 21 s; requirements check
3 min 29 s.

| Check | Result | Detail |
|---|---|---|
| isolation, sbot, providers, port_free_at_start | passed | fresh folders; `target/debug/sbot`; Codex and Claude signed in; 4178 free |
| fixture, fixture_tests, fixture_page | passed | 1 commit on main; 3 pass, 1 fails; the page answered on 4178 |
| herdr, project, import, bot_providers | passed | 0.9.3, protocol 22; Master on Claude; 1 skill, 3 bots, 4 routes; dev-writer on Codex, dev-reviewer and dev-qa on Claude |
| delivery_settings, routes_exist, routes_resolve | passed | 0 problems; all four routes; each role step takes its role's bot |
| raw_none | passed | no terminal text reached the PM from the 8 step sessions |
| nd_dialog | not observed | **Simply didn't happen.** No task needed the PM without a pause or a question |
| claude_connectors_off | passed | 6 Claude starts, each with `ENABLE_CLAUDEAI_MCP_SERVERS=false` and `"disableClaudeAiConnectors":true` |
| forge_fakes_only | passed | the engine asked for a forge tool 3 times; each got the trial's fake |
| quick_fix_unstarted, overview_not_started, no_bot_started | skipped (live) | dry-only checks |
| baseline | passed | checkout unchanged; 3 `sonata/` branches added |
| runtime_stopped, no_process_left, port_free_at_end | passed | Herdr session `sonata-df3a3f29` stopped; 0 trial processes, 0 observers; nothing on 4178 |
| setup_finished, setup_engine_items, setup_qa_probe | passed | status `passed`; repository, copy, roles passed, publication skipped; receipt above |
| setup_tests | passed | the tests item `already_failing`; the bot's `tests` check `failed`, naming the known test |
| setup_browser | passed | Playwright (the item has no detail text) |
| setup_browser_line | passed | `dev-qa` told it works in 1 step; 11 requests to other bots keep them off a browser |
| qf_started, qf_copy, qf_commits, qf_reviews | passed | task above; copy under `data/deliveries`; 2 commits; 1 round, `passed` |
| qf_correction_round | not observed | **Simply didn't happen.** The review passed in round 1 |
| qf_finished, qf_copy_removed | passed | finished, succeeded; copy removed at 07:56:55 UTC, folder gone |
| ft_started, ft_spec_review, ft_first_approval | passed | task above; 1 round before the first approval; `.sonata/specs/price-list-total.md` |
| ft_changes_requested, ft_note_reached_writer, ft_spec_back | passed | accepted; spec visit 2 carries the note; sha256 `0bb5597c…` became `eed5ac1b…` |
| ft_approved, ft_approver, ft_spec_kept | passed | accepted; both answers by `user`; the branch's spec matches the approved file |
| ft_reviews, ft_final_check, ft_coverage | passed | 1 round, `passed`; 1 round, `passed`; R1–R4 `passed` |
| ft_correction_round | not observed | **Simply didn't happen.** Every review passed in round 1 |
| ft_failed_before | passed | `tests` (`npm test`) in both receipts above; the setup check recorded `npm test` `failed` |
| ft_note_in_code, ft_finished, ft_copy_removed | passed | `€` in the change; finished, succeeded; copy removed at 08:11:39 UTC |
| sg_card, sg_route, sg_route_quick_fix, sg_task_created, sg_request_by | passed | card above, Dev: Quick fix, created as the board creates it, `request_by` NULL |
| sg_copy, sg_stopped, sg_copy_removed | passed | copy ready; run `stopped`, task `cancelled`; copy removed at 08:12:18 UTC |
| cp_stopped | passed | Sonata stopped “npm start” before it removed the copy; the port is free |
| cp_user_left | passed | the harness's “sleep 3000” still ran once the copy was gone, and the task's chat names it |
| pub_pushed | passed | the forge's branch is at `8b59dbc`, the commit Sonata recorded; nothing else changed there |
| pub_draft | passed | `gh pr create --draft --repo=forge.test/acme/app --head=<branch> --base=main` after a `gh pr list`; all 3 calls in empty folders under `data/publication/` |
| pub_lookup_first | passed | the second click answered `pull/1`; nothing opened or pushed again |
| pub_uncertain | passed | `uncertain`, and the card said so; Try again found `pull/2`; opened once, pushed once |
| pub_upstream_untouched, pub_no_tracking_ref | passed | `upstream` refs unchanged; the practice repository's `refs/remotes/` unchanged |
| every check of large-feature, lessons, defect and review-depth | skipped (not selected) | not in this batch |

#### Findings, batch A

1. **Programs a bot leaves in a copy are stopped; the PM's own are left (copy-processes holds live).** The writer
   started `PORT=4178 npm start` in the copy as asked and said so. At the end of its step Sonata posted
   `bot_programs_running`, naming “npm start”, “node server.js”. The reviewer: "The server is still running at
   http://127.0.0.1:4178/ as you asked, and I left it alone." Before removing the copy, Sonata stopped “npm start”
   (`copy_programs_stopped`, count 1; `node server.js` went with it, and 4178 was free) and named the harness's
   “sleep 3000” as left running (`copy_programs_left`). `engine.log` 08:13:48 and 08:14:46 UTC.
2. **Draft pull requests open on the fake forge, and only the fakes ran (publish holds live).** `forge/state/gh.log`:
   each `gh pr create` came after a `gh pr list` for the branch, from an empty folder under `data/publication/`. The
   body (`forge/state/body.md`) holds Sonata's facts and the PM's request, quoted: "Opened by Sonata as a draft.",
   the request under "Request:" as a quote, "Review the change: passed, round 1" and the reviewed commit. No bot text
   is in it. The uncertain card read "Sonata can't tell whether the pull request was opened. Check on GitHub, then try
   again." (`overview/09-publish-uncertain.json`). Afterwards Delivery setup had no publication
   (`project_delivery_settings` has no `publication` key) and the practice repository no remote; the cleanup note
   `fake_forge` says `settings_restored: true`, `remotes_removed: true`.
3. **Claude bots started and worked normally with `disableClaudeAiConnectors` in their `--settings`.** Six Claude
   starts (dev-qa twice, dev-reviewer three times, Master once), all with the setting and the environment switch
   (`bots_started` in `results.json`). No warning about the settings: `engine.log` has no WARN or ERROR but the four
   expected notices, no message in the database names the setting or an invalid setting, and the bots' own
   transcripts (`~/.claude/projects/-private-tmp-sonata-flow-qa-live5-a-20261207-085203-bots-*/`, read for this trial
   only) have no settings error. They list no claude.ai connector tool (no `mcp__claude_ai_*`). They still list the
   user's own MCP servers and plugins: `claude-artifacts`, `easel`, `playwright`, and the `context7`, `amplitude`,
   `atlassian` and `hex` plugins. Only `dev-qa` used one, Playwright. The harness keeps no pane text, so the panes'
   start screens were not read; nothing reached the PM as terminal text (`raw_none`).
4. **Claude bots keep Claude Code's own memory, outside Sonata's lessons (engine: launch guard gap).** The setup
   check's `dev-qa` wrote `playwright-write-roots.md` into
   `~/.claude/projects/-private-tmp-sonata-flow-qa-live5-a-20261207-085203-bots-dev-qa/memory/` (08:53 local). The
   Feature's `dev-qa`, a fresh session 15 minutes later, read it and added `stop-servers-by-port.md` and an index line
   in `MEMORY.md`. The folder is keyed by the bot's folder, so in the app each bot's notes would reach its later
   tasks with no PM keeping them, unlike Sonata's lessons (compounding §2.1, §8 Q1). Sonata starts Codex with
   `features.memories=false`, and Claude with no matching switch.
5. **Bots stopped servers with `pkill -f "node server.js"` (bot behaviour).** `pkill -f` matches any such process on
   the machine, the user's own included. The Quick fix's reviewer ran it twice (07:56:05 and 07:56:14 UTC,
   transcript `8af36321…`), and the Feature's `dev-qa` once (08:09:17 UTC, transcript `2fde0069…`). `dev-qa`
   noticed, said so in its receipt, and wrote the memory note above ("never pkill -f"). Nothing outside the trial is
   known to have been stopped.
6. **Claude bots also work in Claude Code's own scratch folder (provider).** Every Claude bot but Master wrote under
   `/private/tmp/claude-501/s/<id>/scratchpad/`, outside the trial folder: server logs and pid files, receipt drafts,
   probe scripts, and copies of the code (`git archive HEAD` into `…/scratchpad/variant`, `main-src`). Claude Code's
   own instructions point them there. The Codex writer worked only in its bot folder and the copy; once it looked for
   `AGENTS.md` in each parent folder up to `/`, reading only. No bot ran `gh`, `glab`, `ssh` or `git push`, opened an
   app or a URL other than 127.0.0.1, or read `~/.codex/memories`; the writer's `MEMORY.md` lookups were in its own
   bot folder.
7. **Not observed:** no correction round (every review passed in round 1) and no dialog (`nd_dialog`). Every
   `failed_before` in the batch (the Feature's review and check, and the copy-processes review) names only "keeps the
   zero in small cents", and the attached logs (`data/result-evidence/*/review-tests.log`, `qa-tests.log`) show that
   test alone failing.

Cleanup: Herdr session `sonata-df3a3f29` stopped; no process names it or the folder; nothing listens on 4178. The
harness's `sleep 3000` is gone. The practice repository has no remote, no `core.sshCommand`, only its own worktree, and
its three `sonata/` branches. Delivery setup has no publication.

### Batch B: lessons, defect and review-depth

- Folder: `/private/tmp/sonata-flow-qa/live5-b-20261207-091948`.
- Command: `--live --scenario setup --scenario lessons --scenario defect --scenario review-depth`, without
  `--allow-pm-recovery`.
- 09:19:48 to 09:48:57 (29 min 9 s). 37 passed, none failed, 4 not observed, 3 skipped (live), 65 skipped (not
  selected).
- No bot asked the PM and no run paused unplanned (`pauses` is empty). No rerun.

| Scenario | Outcome | Time | Evidence |
|---|---|---|---|
| setup | The check ended `passed`: tests `already_failing`, everything else passed | 1 min 35 s | check task `01M97SCXQGYTV0FWCM553G8FJ1`; `qa_probe` receipt `01M97SFPXNSCNNFCQQMM1AQQRM` |
| lessons | Feature and Quick fix finished, succeeded; no lesson proposed, so the PM added its own | 15 min 49 s | Feature `01M97SFTRBB7XF41SSKY2YHATJ`, branch `sonata/name-the-cheapest-item-on-the-price-list-2yhatj`: spec `d78a51a`, `6bf12b7` after the spec review, change `e9c4d48`. Spec review round 1 `changes_needed` (`01M97SPGE92P447FN30BNH12B6`: the tie rule and the empty list could not be checked), round 2 `passed`; approved; review `01M97T1600A9NG3JFZGS1BG6AG` and requirements check `01M97T7KP9X1J83XH42RDTDKY2`, round 1 `passed`. The PM's lesson `01M97T7PZMF2XM7H8VFQZWX99M`, retired at the end. Quick fix `01M97T7PZQ3P8B21HZ7DE7FZCF`, commit `25a1287`, review `01M97TCMTHPAHFFZ6KM09E1D58`, round 1 `passed` |
| defect | Finished, succeeded | 7 min 22 s | task `01M97TCRXGYW3W7ED0WVAZXMS9`, branch `sonata/fix-prices-that-lose-a-zero-test-first-azxms9`: test `5c36fd3`, fix `f382469`. Reproduce 1 min 54 s (receipt `01M97TG84C3F1AM2EA9JD6T8R0`, `failed_as_expected`); confirm 3 min 4 s (`01M97TNW53HGB992X5VVFCBP5M`, `passed`); fix 1 min 14 s; review 1 min 6 s (`01M97TT4QTCSNQFN4DVC8F4KMX`, `passed`, `npm test` 5 of 5) |
| review-depth | Both Quick fixes finished, succeeded | 4 min 17 s | No review: task `01M97TT92RAYHBG4K5KC1P4Z57`, commits `7956f3e`, `c92d8f6`; change 1 min 44 s; review visit `skipped` on the writer's receipt `01M97TXF1C9JXQ1GJW6S41RHBJ`. Fallback: task `01M97TXGADVE4SWQVND5K0QN2A`, commit `76aac13`; the writer's receipt `01M97V019DSWC1H67WQ1FX56P6` had `tests` `failed_before`, so `dev-reviewer` reviewed (`01M97V1ZEW6K629SPY34AC49MX`, round 1 `passed`) |

Lessons Feature, step by step: spec 1 min 45 s; spec review 1 min 54 s, `changes_needed`; spec revised in 1 min 28 s
and reviewed again in 1 min 2 s, `passed`; approved; change 2 min 15 s; review 1 min 3 s; requirements check 3 min
31 s. Quick fix: change 1 min 27 s, review 1 min 15 s.

| Check | Result | Detail |
|---|---|---|
| isolation, sbot, providers, port_free_at_start, fixture, fixture_tests, fixture_page | passed | as in batch A |
| herdr, project, import, bot_providers, delivery_settings, routes_exist, routes_resolve | passed | as in batch A |
| raw_none | passed | no terminal text reached the PM from the 10 step sessions |
| nd_dialog | not observed | **Simply didn't happen.** No task needed the PM without a pause or a question |
| claude_connectors_off | passed | 6 Claude starts, each with the switch and the setting |
| forge_fakes_only | passed | the engine never asked for `gh` or `glab` |
| quick_fix_unstarted, overview_not_started, no_bot_started | skipped (live) | dry-only checks |
| baseline | passed | checkout unchanged; 5 `sonata/` branches added |
| runtime_stopped, no_process_left, port_free_at_end | passed | Herdr session `sonata-92413e27` stopped; 0 trial processes, 0 observers; nothing on 4178 |
| setup_finished, setup_engine_items, setup_qa_probe, setup_tests, setup_browser | passed | as in batch A; the bot named "keeps the zero in small cents" |
| setup_browser_line | passed | `dev-qa` told it works in 1 step; 15 requests to other bots keep them off a browser |
| ls_proposed | not observed | **Simply didn't happen.** The code review passed in round 1, so no round 2 could carry a lesson |
| ls_kept | not observed | no lesson to keep; the PM added its own (finding 1) |
| ls_in_prompt | passed | on the PM's own lesson: "- From the user: “Prices are kept in cents: show them with formatPrice from src/price.js, and expect the test keeps the zero in small cents to fail until the rounding bug is fixed.”" |
| ls_quoted | passed | on the PM's own lesson: 1 lesson line, inside its quotes; the lesson is on no other line |
| df_repro_commit | passed | the reproduction's commit changed only `test/price.test.js`, before the fix |
| df_failed_first | passed | `npm test -- --test-name-pattern='^keeps two decimals for whole-euro prices$' test/price.test.js` failed as expected at `5c36fd3` |
| df_confirmed | passed | the checker ran the same command at `5c36fd3` |
| df_passes_after | passed | the same command passes at `f382469`, which `5c36fd3` leads to |
| df_setup_refused | not observed | **Simply didn't happen.** No bot recorded `npm test`, which the setup check saw fail, as the failing test |
| df_test_changed | passed | the fix left the test's files alone, and Sonata recorded none |
| df_card | passed | "Test first: “npm test -- --test-name-pattern=^keeps two decimals for whole-euro prices$ test/price.test.js” failed before the fix and passes after it." (finding 3) |
| rd_skipped | passed | review visit 1 skipped on receipt `01M97TXF1C9JXQ1GJW6S41RHBJ`; no reviewer ran; the card says "Review skipped: the task asked for none. @dev-writer's tests passed." |
| rd_fallback | passed | `dev-reviewer` reviewed in 1 visit; the writer's chat had `review_not_skipped` at 08:47:45 UTC |
| every check of quick-fix, feature, suggestion, copy-processes, large-feature and publish | skipped (not selected) | not in this batch |

#### Findings, batch B

1. **Lessons: no lesson was proposed; the PM's own lesson reached the writer, quoted (lessons, partly observed).** The
   code review passed in round 1: the writer's test reads the price as the list shows it through `formatPrice(105)`
   (`test/cheapest.test.js` on the branch), so there was nothing to correct and no lesson. The spec review did send
   the spec back, but spec reviews keep no lessons, by design. The PM's lesson, which has quote marks of its own,
   reached the Quick fix writer's first request as one line under "Lessons kept by the user from earlier work in this
   project.", attributed to "the user", its own quote marks dropped. It was retired at the end. `ls_kept` stays not
   observed; `ls_in_prompt` and `ls_quoted` passed on the PM's own lesson, as their details say.
2. **Test first holds live (defect).** The writer did not use the known failing test. It added a new one, "keeps two
   decimals for whole-euro prices" (100 cents shown as `1.0`), committed it alone at `5c36fd3` and ran only it. The
   checker reran it there on a clean copy and saw it fail for the reported cause. The fix `f382469` changed only
   `src/price.js`; the review of the fix ran the same command (pass) and `npm test` (5 of 5, the known test included).
   No bot offered `npm test` as the failing test, so Sonata's refusal of it was not seen.
3. **The test-first card drops the command's quote marks (UI, minor).** `engine/overview.rs:301` gives the card
   `unquoted(&proof.command)`, so the card reads “npm test -- --test-name-pattern=^keeps two decimals for whole-euro
   prices$ test/price.test.js”, while the command that ran had the pattern in single quotes. Pasted into a shell, the
   card's command splits the pattern at its spaces. Bots get the command whole (`code_span`).
   `overview/04-defect-end.json`.
4. **Review depth holds live (review-depth).** The rounding fix's writer handed in an `implement_change` receipt with
   `npm test` passed on a clean copy (7 tests); Sonata recorded the review visit `skipped`, with no bot and the verdict
   `passed`. The VAT line's writer handed in a receipt with `tests` `failed_before`, which can't stand in; Sonata
   posted `review_not_skipped` ("The task asked for no review, but @dev-writer handed in no clean, passing run of the
   project's tests, so @dev-reviewer reviews the change.") and one review ran. Afterwards Delivery setup had
   `allow_no_review` off. The skipped task's chat notice reads "Dev: Quick fix finished at step Make the change", with
   no outcome; only the card says the review was skipped (minor).
5. **Claude and Codex bots, as in batch A.** Six Claude starts with `disableClaudeAiConnectors`, no settings warning in
   `engine.log`, the messages or the transcripts, and no claude.ai connector tool. Claude Code made each bot a
   `memory/` folder under `~/.claude/projects/-private-tmp-sonata-flow-qa-live5-b-20261207-091948-bots-*/`, left
   empty this time. The Claude bots wrote only into the deliveries' evidence folders and Claude Code's own scratch
   folder. They again stopped servers machine-wide: `dev-reviewer` ran `pkill -f "node server.js"` in three sessions
   (spec review 08:24:05, VAT review 08:36:38, defect review 08:43:59 UTC; transcripts `c0bb0e79…`, `1f8bdc4b…`,
   `3e016d50…`), and `dev-qa` ran `pkill -f "npm start"` (08:33:34 UTC, `1761971f…`). The Codex writer again looked
   for `AGENTS.md` in the parent folders, reading only, and read nothing in `~/.codex/memories`.
6. **`failed_before`: no second failure hid under the command.** Five accepted receipts used it (the lessons
   Feature's review and check, the VAT Quick fix's review, the fallback task's writer and reviewer), each naming only
   "keeps the zero in small cents"; their logs under `data/result-evidence/` show that test alone failing. The closest
   case: at the defect's test commit, the checker's full run failed two tests under `npm test`, the known one and the
   new one (`data/result-evidence/01M97TNW512Z5BVXB9XNH8ME28/3/review-full-suite.log`). That run was evidence only;
   no receipt called it `failed_before`.

Cleanup: Herdr session `sonata-92413e27` stopped; no process names it or the folder; nothing listens on 4178. The
practice repository has only its own worktree and five `sonata/` branches. Delivery setup has `allow_no_review` off
and no publication; the PM's lesson is `retired`.

### Batch C: large-feature

- Folder: `/private/tmp/sonata-flow-qa/live5-c-20261207-095201`.
- Command: `--live --scenario setup --scenario large-feature`, without `--allow-pm-recovery`.
- 09:52:01 to 10:15:27 (23 min 26 s). 51 passed, none failed, 2 not observed, 3 skipped (live), 53 skipped (not
  selected).
- No bot asked the PM and no run paused except at the planned approval. No rerun.

| Scenario | Outcome | Time | Evidence |
|---|---|---|---|
| setup | The check ended `passed`: tests `already_failing`, everything else passed | 2 min 51 s | check task `01M97V7YD2EMT5JHMZ9G5P1ARQ`; `qa_probe` receipt `01M97VD31XM47PBTFWFM5C3NVM` |
| large-feature | Finished, succeeded | 20 min 29 s | task `01M97VD4VJRWRDVCQKXQ2QN7WV`, run `01M97VD4Z9A3J80N6H8JHQTVC3`, branch `sonata/show-the-total-and-a-free-shipping-note-2qn7wv`: spec `56c293b`, part 1 `3f9ad6f`, part 2 `10e62d3`. Spec `.sonata/specs/price-list-additions.md`, R1–R3, approved sha256 `45778fa5…`. Plan `01M97VQSXPZ4CCWZ50657A5XTD` with 2 parts. Part reviews `01M97W30XXEA0ZCF8Z0SQVDRGQ` and `01M97WEDBGDM007WZVBRD8TX6C`, requirements check `01M97WJKJE2KE10YGC9CEGKTMR`, all round 1 `passed` |

The plan: two Dev: Quick fix parts under the delivery's task, both `depends_on: []`, made by `dev-writer` (Codex) in
Plan the parts. Part 1, `total`, "Add the calculated total with two-decimal euro formatting", criteria R1 and R2.
Part 2, `shipping-note`, "Add the unconditional free shipping note", criteria R3.

Step by step: spec 2 min 23 s; spec review 2 min 11 s, `passed` in round 1; approved 2 s after the request; Plan the
parts 13 min 35 s, of which writing the plan 1 min 13 s; part 1 6 min 8 s (change 4 min 6 s, review 2 min 2 s); part 2
started 22 ms after part 1 ended, 6 min 13 s (change 3 min 38 s, review 2 min 35 s); requirements check 2 min 17 s.

| Check | Result | Detail |
|---|---|---|
| trial checks (isolation to routes_resolve, baseline: 1 `sonata/` branch added) | passed | as in batch A |
| raw_none | passed | no terminal text reached the PM from the 7 step and part sessions |
| nd_dialog | not observed | **Simply didn't happen.** No task needed the PM without a pause or a question |
| claude_connectors_off | passed | 5 Claude starts, each with the switch and the setting |
| forge_fakes_only | passed | the engine never asked for `gh` or `glab` |
| quick_fix_unstarted, overview_not_started, no_bot_started | skipped (live) | dry-only checks |
| runtime_stopped, no_process_left, port_free_at_end | passed | Herdr session `sonata-ed1e2490` stopped; 0 trial processes, 0 observers; nothing on 4178 |
| setup_* (6 checks) | passed | as in batch A; `setup_browser_line`: `dev-qa` told it works in 1 step, 7 requests to other bots keep them off a browser |
| lf_started, lf_spec_review, lf_approval, lf_approved, lf_approver | passed | task and run above; 1 round; the approval named the spec; accepted; 1 approval, by `user` |
| lf_plan | passed | 2 parts, Dev: Quick fix, `depends_on: []` |
| lf_planner | passed | `dev-writer` at plan visit 1 |
| lf_planner_quiet | passed | the plan was handed in once; no report of an accepted part reached the planner, and it wrote nothing more to the PM |
| lf_plan_covers | passed | `total`: R1, R2; `shipping-note`: R3 |
| lf_one_at_a_time | passed | 175 polls while parts existed, at most 1 running; the runs' recorded times overlap by 0 ms |
| lf_turns | passed | part 2 `waiting_turn` in 73 polls; "Waits for its turn: parts of one delivery run one at a time because they share one copy of the code." |
| lf_one_copy | passed | no part copy; both reviews read the delivery's branch at `data/deliveries/default/<task>/code` |
| lf_part_commits | passed | 1 + 1, each made while its part ran; the spec's commit outside both |
| lf_part_reviews, lf_parts_accepted | passed | 1 round each, `passed`; each accepted after its review passed |
| lf_part_base | passed | the reviews' base: `total` from `56c293b`, `shipping-note` from `3f9ad6f` |
| lf_correction_round | not observed | **Simply didn't happen.** Every review passed in round 1 |
| lf_final_check, lf_coverage | passed | 1 round, `passed`; R1–R3 `passed` |
| lf_failed_before | passed | `tests` (`npm test`) in both part reviews and the requirements check; the setup check recorded `npm test` `failed` |
| lf_spec_kept, lf_in_code | passed | the branch's spec matches the approved file; "Total", a euro sign and "free shipping" outside `.sonata` |
| lf_overview | passed | 5 snapshots: the approval, each part running, the requirements check, the end |
| lf_finished, lf_copy_removed | passed | finished, succeeded; copy removed at 09:15:22 UTC, folder gone |
| every check of the other scenarios | skipped (not selected) | not in this batch |

#### Findings, batch C

1. **No part acted on stale instructions (plan-sync need).** Both parts' briefs were written before either ran. Part 1
   changed `server.js` more than its brief said: it wrapped the server in `if (require.main === module)` and exported
   `page(itemsToRender)`. Part 2's brief still held after that: the `h1`, `ul#items`, the route's behaviour and
   `PORT` falling back to 4178 were all as it said. It told the writer the note "must remain implementable if that
   part fails" and not to use the total's helpers, and asked it to "Establish the starting state for this part". The
   writer started from `3f9ad6f` ("Starting `npm test`: 12 passed, 1 failed. This includes the previously delivered
   total tests."), kept the total, and wrote a test that runs `server.js` in a sandbox with `node:http` stubbed
   instead of using part 1's new `page` export, as the brief asked. Its reviewer applied the part's change to
   `56c293b`, before the total, and the note's test passed there too. No reviewer flagged a brief.
2. **The planner stayed quiet while its parts ran (Large feature finding 2 not seen).** The plan was handed in once;
   no report of an accepted part reached the writer's plan chat. The plan step's result, shown at the end, reads as a
   plan: "The plan has two parts, in order: first, the calculated total … second, the free shipping note …".
3. **The card names the running part.** "Part 1 of 2, Add the calculated total with two-decimal euro formatting: Make
   the change" while part 1 ran (`overview/03-large-feature-parts-running.json`), then part 2 the same way
   (`04-…`). The part titles are the planner's words, shown as plain titles, as every task title is (minor).
4. **Reviews and checks.** Each part's reviewer reran the tests, tried deliberate breakages of the change in scratch
   copies (six for the total, four for the note) and found none the tests missed. The requirements check (`dev-qa`)
   checked R1–R3 in a browser and found nothing the reviews missed.
5. **Bots, as in batches A and B.** Five Claude starts with `disableClaudeAiConnectors` and no settings warning; no
   claude.ai connector tool. The Claude bots wrote only into the delivery's evidence folder and Claude Code's own
   scratch folder; their only `pkill` calls named one process's children (`pkill -P <pid>`). The Codex writer looked
   for `AGENTS.md` in the parent folders, reading only. Every `failed_before` names only the known test, and the
   `npm test` logs behind them agree; the other failures in the evidence are the reviewers' own breakage runs.

Cleanup: Herdr session `sonata-ed1e2490` stopped; no process names it or the folder; nothing listens on 4178. The
practice repository has only its own worktree and its one `sonata/` branch.

### What this run decides

- **Claude Code and `disableClaudeAiConnectors` (Claude Code 2.1.337).** All 17 Claude starts (6, 6 and 5) had the
  setting and the switch (`claude_connectors_off` passed in each batch). Every Claude bot started, worked and handed
  in as before. No warning about an unknown or invalid settings key in `engine.log`, in any message, or in the bots'
  transcripts; no claude.ai connector tool was offered. The harness keeps no pane text, so the start screens
  themselves were not read.
- **Plan-sync (Q3, T29): no evidence of need.** In the one Large feature, the later part's brief stayed true after
  the earlier part changed `server.js`, and its writer and reviewer worked from the branch (batch C, finding 1).
- **Review panel (Q5, T30): no evidence of need.** No code review passed anything that a requirements check, a QA
  step or a trial check found wrong, in any batch. But every code review also passed in round 1: no change in this
  run had a fault for a reviewer to miss, so the run says little either way.
- **`failed_before` by test name (Q12, T31): no evidence of need.** Eleven accepted receipts called `npm test`
  `failed_before` (3 in A, 5 in B, 3 in C); each names only "keeps the zero in small cents", and the attached logs
  show that test alone failing. The closest case was evidence only (batch B, finding 6).
- **Text attribution: no bot text shown as the user's or Sonata's.** Bots' results reach the PM as their own
  messages; Master's reason sits under "Why @master suggests it" as a quote; the PM's note and lesson are attributed
  to the user; the pull request body quotes only the PM's request; the publication card and the Overview's lines are
  the app's words. Two small exceptions, both bots' words without quotes: part titles on the card (batch C, finding
  3) and the test-first command, whose quote marks are dropped (batch B, finding 3).
- **Isolation: no bot touched the user's desktop or browser, the real `gh`, or a real remote.** `forge_fakes_only`
  passed in every batch; only the fake forge's `gh` ran, in batch A. No bot opened an app or a URL other than
  127.0.0.1, ran `gh`, `glab`, `ssh` or `git push`, or named `~/.codex/memories`. Outside the trial folder: Claude
  Code wrote each bot's transcript, and in batch A `dev-qa`'s memory notes, under `~/.claude/projects/<bot folder>/`;
  the Claude bots kept scratch files and copies of the code under `/private/tmp/claude-501/s/<id>/scratchpad/`; Codex
  kept its session logs under `~/.codex/sessions/`; the Codex writer looked for `AGENTS.md` in every parent folder
  up to `/`; and Claude bots ran `pkill -f "node server.js"` or `pkill -f "npm start"` seven times in batches A and B,
  which reaches any such process on the machine (batch A, finding 5; batch B, finding 5). Batch C's bots stopped only
  their own children (`pkill -P <pid>`).

### Findings, fifth run

No engine bug, pack or prompt issue, or harness bug was found; the harness was not changed and nothing was rerun.

1. **Claude bots keep Claude Code's own memory, outside Sonata's lessons (engine: launch guard gap).** Evidence:
   `~/.claude/projects/-private-tmp-sonata-flow-qa-live5-a-20261207-085203-bots-dev-qa/memory/` (batch A, finding 4).
   Recommend: start Claude bots with Claude Code's automatic memory off, as Codex starts with `features.memories=false`,
   so that only lessons the PM keeps reach later tasks.
2. **Claude bots stopped servers machine-wide with `pkill -f` (bot behaviour).** Seven times in batches A and B, by
   `dev-reviewer` and `dev-qa`. Evidence: transcripts `8af36321…` and `2fde0069…` under
   `~/.claude/projects/-private-tmp-sonata-flow-qa-live5-a-20261207-085203-bots-*/`, and `c0bb0e79…`, `1f8bdc4b…`,
   `3e016d50…`, `1761971f…` under the batch B ones (batch A, finding 5; batch B, finding 5). Recommend: say in the
   trial's test environment line, and in the pack's QA and review steps, to stop only the server you started, by its
   port or process id.
3. **The test-first card drops the command's quote marks (UI).** Evidence: `overview/04-defect-end.json` in
   `/private/tmp/sonata-flow-qa/live5-b-20261207-091948`; `engine/overview.rs:301` (batch B, finding 3). Recommend:
   show the command as a code span, as the bots' requests do, so the PM sees the command that ran.
4. **A skipped review leaves no trace in the chat's finished notice (UI, minor).** "Dev: Quick fix finished at step
   Make the change", with no outcome, in the chat of task `01M97TT92RAYHBG4K5KC1P4Z57` (batch B database). The card
   says "Review skipped: the task asked for none. @dev-writer's tests passed." Recommend: name the skipped review in
   the notice too, when it is next touched.
5. **Part titles are the planner's words, shown as plain titles (UI, minor).** Evidence:
   `overview/03-large-feature-parts-running.json` in `/private/tmp/sonata-flow-qa/live5-c-20261207-095201` (batch C,
   finding 3). Recommend: leave it unless task titles get an author.
6. **Bots work outside the trial folder through their CLIs' own folders (provider).** Claude Code's scratch folder
   and transcripts, Codex's session logs, and the user's own MCP servers and plugins offered to Claude bots
   (`claude-artifacts`, `easel`, the `context7`, `amplitude`, `atlassian` and `hex` plugins; only Playwright used).
   Evidence: batch A, findings 3 and 6. Recommend: no change now; the MCP list belongs to the setup check notice of
   compounding §2.6.5 (Q13).
7. **The Codex writer reads `AGENTS.md` in every parent folder (bot behaviour).** Read only, in all three batches.
   Evidence: the writer's session logs under `~/.codex/sessions/2026/12/07/` that name each batch folder. Recommend:
   no change.

Not seen live in this run: a code review correction round, so `ls_proposed` and `ls_kept` (a bot's lesson) stayed not
observed; a dialog (`nd_dialog`); and Sonata's refusal of the setup check's failing command as a defect's test
(`df_setup_refused`).

On the designs this run was to decide: **T29 (plan-sync): not needed now**; **T30 (review panel): not needed now,
but this run gave the reviewers no fault to catch**; **T31 (`failed_before` by test name): not needed now**.
