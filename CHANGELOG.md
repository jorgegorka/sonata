# Changelog

## 2.0.7 — 2026-12-25

Available as a signed and notarized Apple Silicon DMG and through the macOS
updater. The Omarchy package remains at 2.0.6.

**Quit Sonata and back up your data before upgrading.** Opening a database
from 2.0.4 or earlier upgrades it. Those versions can’t reopen it.

### Fixes

- When herdr drops events, Sonata reconnects and checks whether the bot is
  still running before marking it offline or its message interrupted.
- Changing a workflow step to **You approve** now updates the step’s details
  immediately, even when the same edit adds an arrow.
- On Git 2.56 and later, publishing a delivery no longer adds an unexpected
  remote-tracking branch to your checkout when you push to a matching address.

## 2.0.6 — 2026-12-14

The signed and notarized Apple Silicon DMG and macOS update feed joined the
x86_64 Omarchy package on December 23. AppImage and DEB packages are still pending.

**Quit Sonata and back up your data before upgrading.** The first launch upgrades
older databases. Sonata 2.0.4 and earlier cannot open an upgraded database.

If you’re upgrading from Sonata 2.0.0 on macOS, this release includes the Roadmap, task
plan approval and the other changes in 2.0.1 through 2.0.5 below.

### Bots

- Bots can run on Antigravity CLI (`agy`), signed in with `agy login`, with
  `--dangerously-skip-permissions`.

### Overview

- The button that starts one task is labeled **New single task**.

## 2.0.5 — 2026-12-14

x86_64 Omarchy package. The signed Apple Silicon download on the homepage
remains 2.0.0. Quit Sonata before upgrading; saved data stays in place.
The first launch upgrades the database. Sonata 2.0.4 and earlier cannot open
that upgraded database. AppImage and DEB packages are still pending.

### Workflows

- The bot that plans the parts of a **Dev: Large feature** now gets a short
  guide of its own: how to start the parts, and how to review one that is
  blocked or failed. It no longer reads the notes written for Master, which sent
  it to commands only Master may run, so the delivery's card no longer shows a
  problem report about them.
- Master gets those notes with the first message after its terminal starts,
  not with every message. Its skill holds them too.
- When a step stops blocked or failed after you approved the spec, such as
  **Make the change** or **Plan the parts**, you can send the work back to
  **Write the spec** with a note that says what should change. The new spec
  goes through its review and waits for your approval again; the spec you
  approved before no longer counts.
- A **Dev: Large feature** no longer starts its parts as soon as they are
  planned. The planner drafts the plan, and you review it on the Overview or
  the delivery's card. **Approve task plan** makes one pending card per part.
  **Request changes** sends the plan back to the planner. Then you choose
  **Work one task at a time**, where each part waits for you after its bot
  review, or **Work on all tasks**, where a result that passed its bot review
  is accepted and the next part starts. **Pause after this task** returns to
  one at a time. You can approve a part's result, or send it back with a note
  and run it again on the same card. The delivery shows **Needs you** while
  the plan waits for you. A Large feature that was already running keeps its
  cards and the work already going; the rest waits until you pick a mode.
- A review is skipped only when Delivery setup allows **No review** and both
  the writer and Sonata agree the change is low risk: documentation, wording,
  or presentation, and the writer's tests passed. A missing risk note, or any
  other kind of change, still gets a review.

### Roadmap

- **Workflows** keeps a roadmap for the project. A feature sits in **Now**,
  **Next** or **Later**, can belong to a milestone, and can name the delivery
  that covers it.

### Bots

- A bot now finishes a chat you started, and a run of a recurring task, the way
  it finishes a task from the board: it hands in its answer, and the card shows
  the task finished. Its instructions said both to answer with a plain reply and
  to hand in a result, so a card could stay running after the answer.
- Master's built-in playbook now updates with Sonata, unless you edited it.
  Before, a fix to it reached only new installs.
- A bot's **Effort** now offers the levels its model takes, as Codex and Grok
  list them on this computer. Codex models that take it offer **ultra**. A
  level the model doesn't take can't be saved, and the message names the model
  and the levels it takes. If a tool update drops the level a bot has, the bot
  starts on the tool's own setting instead of failing to start.

### Tasks

- When a task that Master coordinates fails for a reason that may not happen
  again, such as a usage limit or a network error, Master may try it once more,
  and its report names both tries. Sonata allows one more try per task, no more.

### Delivery setup

- The Model column shows **Default**, or the model you set, instead of a hint
  cut off mid-word. The full hint is the field's tooltip.

## 2.0.4 — 2026-12-10

x86_64 Omarchy package. The signed Apple Silicon download on the homepage
remains 2.0.0. Quit Sonata before upgrading; saved data stays in place.
The first launch upgrades the database. Sonata 2.0.3 and earlier cannot open
that upgraded database. AppImage and DEB packages are still pending.

### Bots

- Bots have their own page. The left rail opens it; it no longer lists every
  bot itself. The page shows each bot's tool, model, and whether it is waiting
  for you. Create a bot from that page. Opening a bot still opens its chat.

### Effort

- Each bot can have an effort, chosen in Delivery setup and on the bot form.
  **Default** follows that tool's own settings on this computer. Claude Code,
  Codex and Grok receive the level you choose when that tool offers it.
  OpenCode has no effort setting, so its job shows none.
- The Effort and tool menus stay wide enough to read in every language.

### Problems bots reported

- A bot can report something it cannot fix, such as a missing tool, file or
  sign-in, without ending its turn. The Overview lists the project's open
  reports under **Problems bots reported**, newest first: the bot's words, the
  delivery and step they came from, and how often they were reported.
  **Dismiss** takes one off the list once you have dealt with it. A delivery's
  card quotes its newest report on one line.
- Write the spec, Make the change and Fix the defect can stop as blocked. The
  delivery then waits for you, the same way a review that cannot continue does.

## 2.0.3 — 2026-12-09

x86_64 Omarchy package. The signed Apple Silicon download on the homepage
remains 2.0.0. Quit Sonata before upgrading; saved data stays in place.
The first launch upgrades the database. Sonata 2.0.2 and earlier cannot open
that upgraded database. AppImage and DEB packages are still pending.

### One branch per project

Deliveries of a project now take turns on one branch that Sonata keeps for the
project, and each builds on the ones before it. This reverses two 2.0.0
changes: a delivery no longer gets its own copy of the code on a new branch, and
no longer opens a draft pull request of its own.

- Sonata keeps one copy of the code for each project, on a branch of its own,
  started from the branch chosen in Delivery setup. Your own folder stays as you
  left it.
- One delivery changes the code at a time, in the order you started them. The
  next one starts where the last one ended, so it sees and builds on its
  changes, and its reviews look at what it changed. A delivery that waits says
  on its card which delivery it waits for, and why.
- A delivery that fails or is cancelled after changing the code holds up the
  next ones until you choose on its card. **Keep changes** leaves its changes on
  the branch for the next delivery to build on. **Discard changes** takes them
  off; whoever set up the project can still get them back. The Overview lists it
  under **Needs you** until you choose. A delivery whose bot rewrote earlier
  deliveries' changes, or left the code on another branch, waits the same way.
- One draft pull request for the branch. When Delivery setup allows draft pull
  requests, the Overview's panel **The project's branch** offers **Open a draft
  pull request**, then **Update pull request (N new deliveries)** as more
  deliveries finish. The pull request lists every finished delivery on the
  branch. Sonata never pushes a delivery that is still working, and pushes
  nothing until you press the button.
- **Start a new branch** on the Overview puts the branch aside, typically once
  the pull request is merged; when you update a merged pull request, the panel
  says so. The next delivery then starts from the start branch as it is at that
  moment. The old branch and its
  pull request stay as they are. You can't press it while a delivery works or
  waits for Keep or Discard. Changing the code folder or the start branch in
  Delivery setup also starts a new branch, with the next delivery.
- **Give each task its own copy of the code** in Delivery setup is now **Work in
  a separate copy of the code**, and keeps its setting. With it off, deliveries
  take turns in your own folder. There is no Keep or Discard there: Sonata never
  undoes anything in your folder.
- When you update, deliveries already running finish as before, in their own
  copy or in your folder, and new deliveries start after them. Earlier
  deliveries keep their branches and pull requests, and their cards still offer
  their own pull request. Nothing moves them onto the project's branch: the
  first new delivery starts it from the start branch.

### Tasks

- A task no longer moves to **Finished** while one of its bots still works or
  waits for you. Its card stays in **Running** or **Needs you** until every bot is
  done.
- Chatting with a delivery's bot after its step no longer finishes the delivery
  while later steps still run. The bot's answer reaches you, and the delivery
  finishes when its workflow does. A delivery that an earlier version finished
  this way opens again when Sonata starts.
- The Overview's **Needs you** now shows a bot's question in any task as soon as
  it's asked, and drops it once answered. A task whose bot's turn was cut off
  shows there at once too.

### Deliveries

- When a delivery ends, Sonata now also saves the changes it left staged but
  not committed in Sonata's copy of the code. Sonata leaves the copy as it is,
  and tries again later, when a submodule in it holds uncommitted work or
  commits that aren't pushed, when another Git repository in it (one a bot
  cloned or created there, outside ignored folders) holds changes or commits
  that aren't pushed, or when it was left with unresolved merge conflicts. On
  the project's branch, the next delivery waits until then.
- Approving a file now checks that Sonata's copy of the code still holds the
  version you saw. If a bot changed or deleted it while you looked, Sonata asks
  you to approve the new version before the next step starts or the delivery
  finishes.
- Turning **Work in a separate copy of the code** on or off in Delivery setup
  now applies to new deliveries only. A delivery already working in Sonata's
  copy keeps its checks there until it finishes, such as asking again when an
  approved file changes, and Sonata still tidies up after it once it is over.
  A delivery that started in your folder keeps working there: its bots are
  still told where the code is, and its parts still run one at a time.
- A task that asked for no review is now reviewed when its code changed after
  the writer's test run, for example by a subtask. The task's chat says so.
- **Dev: Fix a defect** needs Sonata's copy of the code. With **Work in a
  separate copy of the code** off in Delivery setup, Sonata now says so before
  the delivery starts, instead of the bot finding out after doing the work.
  Inside a delivery that started without Sonata's copy, Sonata asks you to start
  it as a new task instead.
- Publishing through a remote that has its own proxy no longer fails after the
  push, and a remote set to use no proxy is respected. Sonata now checks the
  pushed branch through the same proxy as the push, and through the remote's own
  upload program when it names one.
- Publishing through a remote on a GitLab or GitHub server's own HTTPS port,
  such as https://gitlab.example:8443/group/repo.git, now goes to that port.
  The setup check asks whether `glab` or `gh` is signed in to
  gitlab.example:8443, and the draft pull request opens there instead of on the
  server's default port. If you allowed draft pull requests through such a
  remote before, **Check setup** now flags it under **Where pull requests go**:
  save Delivery setup again.
- A delivery's card on the Overview now says when Sonata couldn't tidy up the
  code after it, so later deliveries wait. The card of a delivery with its own
  copy says when Sonata kept that copy instead of removing it, where it used to
  say it was still removing it. Under **Details**, whoever set up the project
  sees why and the folder.

### Workflows

- When a tool, a file or access it needs is missing, the bot of a step that
  writes, such as **Make the change**, can now stop the run and say why, as a
  review step already could. The task waits in **Needs you**, where you ask the
  bot to try again or stop the run. Any bot can also report what is broken
  around it without stopping its work. The Overview lists these reports under
  **Problems bots reported**, in the bot's own words, with the delivery each
  came from, how often it was reported and when. A delivery's card quotes the
  newest of its own. **Dismiss** one once it's dealt with.
- Updating the built-in Development pack now backs up the earlier workflows it
  removes, such as **Dev: Review change**, in the same file as the rest of what
  it replaces, so your changes to them can be imported back.
- A bot that a review sends the work back to now sees which round it is on, and
  that the delivery waits for you if the review still asks for changes after the
  last one, as the reviewer already did. Bots are also told why their rules hold,
  such as never pushing, and **Write the spec** asks only for the sections a
  change needs. Bots are no longer told both to finish every request with
  `sbot reply` and that a task ends only with `sbot result`: a chat ends with
  a reply, a task, a step or another bot's request with a result. Update the Development pack from **Workflows** to get its new
  step texts.

### Bots

- Each bot can now have an **Effort**: how hard its model works on each answer.
  Choose it next to the bot's coding tool and model in **Delivery setup**, or in
  the bot's editor. Claude Code, Codex and Grok offer it; OpenCode has none.
  **Default**, where every bot starts, leaves it to the tool's own settings on
  this computer, as before. Master can set it too, with `--effort` on
  `sbot bot create` and `sbot bot edit`.

## 2.0.2 — 2026-12-07

x86_64 Omarchy package. The signed Apple Silicon download on the homepage
remains 2.0.0. Quit Sonata before upgrading; saved data stays in place.
AppImage and DEB packages are still pending.

One AI company is enough. A reviewer and a tester from another company than the
writer still catch more mistakes, so Sonata recommends them, but it shows this only
as advice: deliveries and workflows never stop over it.

### Delivery setup

- See each job's coding tool, model and AI company: Writes the code, Reviews the
  code and Tests the result. Change the tool or the model there, and **Save** saves
  them to that job's bot. Changing the tool picks that tool's default model.
- See the steps each job does, and under **Steps by workflow** every step with its
  bot, AI company and model. Steps with advice about their AI company are marked.
- **Check setup** reports a reviewer or a tester at the writer's AI company, or a
  bot whose company Sonata can't tell, as "Passed, with advice".

### Workflows

- Saving, importing, installing and exporting a workflow, starting a task and
  opening a step no longer stop when a review or test step uses the same AI
  company as the step it checks. The workflow editor saves and shows the advice in
  amber.
- A delivery no longer pauses at a step until the companies differ. One that an
  earlier version paused there goes on when you choose **Check again**.

## 2.0.1 — 2026-12-07

x86_64 Omarchy package. The signed Apple Silicon download on the homepage
remains 2.0.0. Quit Sonata before upgrading; saved data stays in place.
AppImage and DEB packages are still pending.

### Delivery setup

- You can save the bots you chose when Sonata can't tell a bot's AI company, or
  when the reviewer or the tester uses the same company as the writer. The note
  stays on the screen as a warning. A delivery can still pause at that step
  until the companies differ.

## 2.0.0 — 2026-12-07

Signed and notarized Apple Silicon macOS app and DMG with the rebuilt Development
Delivery. The homepage download and signed update feed offer 2.0.0.
The x86_64 Omarchy package offers 2.0.0. Quit Sonata before upgrading; saved
data stays in place. AppImage and DEB packages are still pending.

A major release: the earlier pack's Dev: Deliver batch is retired, and Sonata 1.x
can't open a database that 2.0.0 has upgraded.

Development Delivery is rebuilt so that Sonata itself runs the process: approvals,
review rounds and the rule that a different AI company checks the work are enforced
by the app, not left to a bot following instructions. Product managers pick a route,
approve with a button and follow each delivery on the Overview; whoever looks after
the code sets the project up once.

### Before you update

- Finish or cancel running **Dev: Deliver batch** tasks, then update the Development
  pack from Workflows. The update preview names the tasks that still use the earlier
  workflows; they stop working after the update.
- Projects that don't update keep Dev: Deliver batch as in 1.0.17. Their Overview
  offers **Install development workflows**.
- Earlier deliveries stay on the Overview, read only. To go on with one, start a new
  delivery and attach its spec; it is approved again in the new run.
- Set up each project once: **Manage projects → Delivery setup**, then **Check setup**.
- Sonata upgrades its database on first start. The upgrade only adds data, but earlier
  releases can't open the upgraded database.
- A Master made by an earlier version keeps its earlier instructions. It still sees the
  new routes in its workflow list.

### Delivery routes

- Choose the route that fits the change. **New delivery** starts with Dev: Feature.
  - **Dev: Quick fix:** a bot makes the change and another reviews it.
  - **Dev: Feature:** a bot writes a spec, another reviews it and you approve it. Then
    the change is made, reviewed, and every requirement you approved is checked.
  - **Dev: Large feature:** a Feature split into parts, built and reviewed one at a time.
  - **Dev: Fix a defect:** a bot commits a test that fails because of the defect, a bot
    from another AI company confirms it, then the defect is fixed and the review sees
    the same test pass.
- Approve or request changes with buttons on the Overview and in the task. Sonata
  records who approved which version of each file, and asks again if an approved file
  changes.
- Reviews have a limited number of rounds. When they run out, the delivery waits for you.
- Bots ask product questions in **Needs you**, and you answer in the app.
- Master suggests a route as a card that you can edit and create. It doesn't start the
  work itself.
- Replace the coordinator helper, its state file and **Connect existing work**.

### Overview

- See each delivery's steps and where it stands, in plain words: waiting for your
  approval, which review round, the part of a large feature that is running, and
  "Verified" with the number of requirements checked.
- See when a bot waits on a prompt in its terminal, or when its turn ended without a
  result, instead of the terminal's text.
- Open a finished delivery's result under the name of the bot that wrote it, with its
  evidence.
- See when a check passed although a test already failed before the change, and when a
  defect's test failed first and passes after the fix.

### Delivery setup

- Choose the code folder, the base branch, the test command and what the tests need,
  and the bots that write, review and test. Sonata checks that the writer and its
  checkers come from different AI companies.
- Give each delivery its own copy of the code on a new branch. Your own folder stays as
  you left it, and you can keep working in it. Sonata stops any program a bot left
  running in a copy before removing it.
- **Check setup** runs the tests and tries browser testing once, and reports each item
  in plain words. Tests that already fail are noted, and deliveries treat them as
  already failing.
- Optionally let tasks skip the review of small changes. The review is skipped only
  when the writer's full test run passed; otherwise a reviewer still runs.
- Optionally allow draft pull requests on GitHub or GitLab. When a delivery is done, the
  person running it opens the draft with a button. Sonata pushes the reviewed commit,
  runs your `pre-push` hook and uses your own `gh` or `glab` sign-in. It only ever
  opens drafts and never merges.
- See which MCP servers from your own setup the bots can use.

### Lessons

- A reviewer can suggest a short lesson when a change it asked for taught something.
  Keep or delete it in the Overview's **Lessons**, or add your own. Only the lessons you
  keep reach the bots of later deliveries, as notes.

### Workflows

- Use approval steps, review loops with a round limit, routing on a step's verdict,
  required evidence, product questions, and a rule that the checker comes from a
  different AI company in any workflow. Set them in the workflow editor. The bot editor
  warns when an edit would break a company rule.

### Bots

- Start every bot without the tools that control your own browser, screen or apps, and
  without the AI tool's own memory of earlier sessions (Claude, Codex and Grok). Lessons
  you keep take the place of that memory. A browser tool that opens its own browser
  still works for browser testing.
- Start Claude bots without your claude.ai connectors. The MCP servers you configured
  yourself stay available.
- Tell bots to stop only the programs they started, by process or port.

### Fixes

- Show a task whose result reports blocked or failed as not succeeded.
- Stop the earlier Development pack from freezing your own checkout during a batch.
- Let Cancel finish while a task's bot is still starting, and end the task when you
  stop its run.
- Remove unused evidence copies at startup.

## 1.0.17 — 2026-12-04

Signed and notarized Apple Silicon macOS app and DMG with the project Overview
dashboard. The homepage download and signed update feed offer 1.0.17.
The x86_64 Omarchy package offers 1.0.17. Quit Sonata before upgrading; saved
data stays in place. AppImage and DEB packages are still pending.

### Project overview

- Open projects on Overview with a development roadmap, current phase, next
  action, pending work and items needing attention. Keep the task board available.
- Offer planning after specification approval. Detect changed specifications and
  outdated final evidence, keeping task completion separate from approval.
- Open the owning delivery conversation with a prepared continuation message.
  New deliveries open the task dialog with Dev: Deliver batch selected.
- Connect existing work and coordinator state. Automatically register new and
  resumed batches, preserving separate roadmaps for nested deliveries.
- Expand phases to inspect tasks, results and approval references. Refresh status
  after app events and external specification or Git changes.

## 1.0.16 — 2026-12-04

Signed and notarized Apple Silicon macOS release with the built-in Development
Delivery installer in Workflows. The Omarchy package remains 1.0.15.

- Include Development Delivery inside the app. Install it from Workflows with
  editable helper providers, without a downloaded file or source checkout.
- Preview component replacements and affected projects, preserve backups and
  existing provider choices, and repair partial installations without duplicates.
- Open a development task with Dev: Deliver batch selected after installation.

## 1.0.15 — 2026-12-04

Signed and notarized Apple Silicon macOS app and installer, with a signed updater
archive and development workflow import bundle, available from the homepage.
The macOS download and update feed now offer 1.0.15.

### Development delivery

- Add the optional Flow Next-inspired Development Delivery pack with eight workflows,
  four helper bots and the `dev-delivery` skill. Start with **Dev: Deliver batch** to
  define and review a specification, implement approved work, review the code and
  verify the finished result.
- Import provider-selectable configuration templates. Choose providers and models
  in the preview while preserving the project's Master and existing configuration.
- Coordinate batches in separate Git worktrees. Require independent writer/reviewer
  model families, probe required QA tools, serialize work in the batch, and preserve
  review counts and recovery decisions across interruptions.
- Record structured result receipts with candidate and specification identities,
  command exit codes, requirement coverage, skips and limitations. Copy local
  evidence at submission and record its SHA-256 hash.
- Preserve distinct source receipts through workflow hand-offs, nested tasks,
  retries, held results and archived history. Show receipts and evidence in task
  results alongside the existing parent acceptance decision.
- Verify every required specification criterion against the final combined candidate.
  Keep publication optional and separate from merging or releasing the change.

### Fixes and compatibility

- Discard held parent results after unsuccessful children, including recovery after
  restarting Sonata, so an earlier report cannot incorrectly finish the parent.
- Keep evidence receipts in task details while retaining the shared toolbar's task
  and conversation actions when switching sessions.
- Support the receipt database format introduced by development builds. Back up
  existing data to `sonata.db.receipts.bak` before upgrading; old tasks and results
  remain readable. Earlier releases cannot open the upgraded database.

### Distribution

- Publish the signed and notarized macOS installer, signed updater archive and
  complete development workflow import bundle for 1.0.15.
- Publish the x86_64 Omarchy package. Quit Sonata before upgrading; saved data
  stays in place. AppImage and DEB packages are still pending.
- Include README instructions for configuring the helpers and starting a supervised
  local development batch.

## 1.0.14 — 2026-12-04

Local signed and notarized Apple Silicon macOS build, superseded by 1.0.15 before
publication. These changes are included in 1.0.15.

### Tasks and conversations

- Combine task and conversation controls in the task drawer's toolbar, keeping
  task status separate from the selected session's bot, provider, and status.
  Keep task actions available while viewing sessions and hand-offs.
- Collapse workflow graphs by default. Add **Show workflow** and **Hide workflow**
  controls while keeping stop and paused-workflow actions available.
- Show full task titles on card hover. For automatically shortened titles, show
  the complete first description line while preserving custom titles.
- Open a bot's editor from its sidebar entry. Start work from the board's
  **New task** dialog.
- Rename the selected supporting conversation from its action menu. Prefill the
  rename field with the displayed title, including generated session names, and
  avoid saving unchanged names.
- Share the drawer layout with hand-off conversations while retaining read-only
  access to archived history and the separate full-chat view.

### Distribution

- Build the signed and notarized macOS app and installer for 1.0.14, with a
  matching signed automatic update archive.
- Quit Sonata before replacing the app manually; saved data stays in place.

## 1.0.13 — 2026-11-28

Signed and notarized Apple Silicon macOS DMG and signed automatic update archive.
The Omarchy package remains 1.0.7; AppImage and DEB packages are still pending.

### Interface

- Extend the task dialog's Linear-style layout throughout Sonata, with shared
  controls, icons, page headers, typography, spacing, and focus states. Keep
  Sonata's purple/navy colors and existing navigation.
- Open recurring tasks and projects in dialogs over their lists. Keep drafts
  after failed saves, confirm before discarding edits, prevent duplicate saves,
  and ignore late callbacks after changing projects.
- Give bot and skill editors visible save footers, align management-list actions,
  and arrange settings in compact rows. Stack the workflow canvas and inspector
  in narrow windows.
- Keep task questions, answer choices, dependencies, progress, and actions visible.
  Move secondary conversation controls into a keyboard-accessible action menu.
- Improve compact-window layouts and prevent new messages from scrolling the
  surrounding drawer. Strengthen accent-button text contrast in dark and Omarchy
  themes, with matching picker-window styling.

### Distribution

- Publish the signed macOS installer and updater for 1.0.13.
- Quit Sonata before replacing the app manually; saved data stays in place.

## 1.0.12 — 2026-11-28

Signed and notarized Apple Silicon macOS DMG and signed automatic update archive.
The Omarchy package remains 1.0.7; AppImage and DEB packages are still pending.

### Task creation

- Replace the task-creation drawer with a centered, Linear-style dialog: an
  optional title, open description area, compact bot/workflow and start controls,
  expandable subtask dependencies, and a fixed attachment/action bar.
- Use the same dialog from the board, bot shortcuts, workflow Run, newly created
  bots, and subtasks. Preserve file picking and drag-and-drop, automatic titles,
  manual starts, dependencies, and drafts after failed creation.
- Add Cmd/Ctrl+Enter submission, initial description focus, and confirmation
  before discarding edited drafts. Escape closes expanded options first;
  backdrop clicks preserve the draft.
- Support light, dark, and Omarchy themes and English, Spanish, French, and German.

### Distribution

- Publish the signed macOS installer and updater for 1.0.12.
- Quit Sonata before replacing the app manually; saved data stays in place.

## 1.0.11 — 2026-11-27

Signed and notarized Apple Silicon macOS DMG and signed automatic update archive.
The Omarchy package remains 1.0.7; AppImage and DEB packages are still pending.

### Fixes

- Fix the crash when creating a task that starts immediately, starting a held
  task, or adding a subtask to active work. Run these desktop commands on the
  application's async runtime so starting background work cannot panic on the
  UI thread.
- Add desktop command regression coverage for bot and workflow execution,
  attachments, manual starts, subtasks, pause/resume, validation errors, and
  recovery of a task saved immediately before the crash.
- Existing saved tasks and queued messages use normal startup recovery; no
  database migration or task recreation is required.

### Distribution

- Publish the signed macOS installer and updater for 1.0.11.
- Quit Sonata before replacing the app manually; saved data stays in place.

## 1.0.10 — 2026-11-27

Signed and notarized Apple Silicon macOS DMG and signed automatic update archive.
The Omarchy package remains 1.0.7; AppImage and DEB packages are still pending.

### Tasks

- Use the new task form everywhere: the board, bot shortcuts, workflow Run,
  newly created bots, and subtasks. Remove the old board and creation screens.
- Keep task creation available while the board loads. Show loading errors with
  Retry, keep existing cards after refresh failures, and preserve an open draft.
- Attach files with the picker or drag-and-drop. Store copies when creating the
  task so bots, workflows, and subtasks can use them after a restart or a wait
  for manual start or dependencies, even if the original files are removed.
- Keep optional titles and required descriptions. Workflow creation uses the
  shared form without the previous workflow preview.
- Preserve existing conversations, scheduled tasks, and archive/restore.

### Distribution

- Publish the signed macOS installer and update archive for 1.0.10. Existing
  1.0.8 and 1.0.9 installations can offer it through their startup update check.
- Quit Sonata before replacing the app manually; saved data stays in place.

## 1.0.9 — 2026-11-27

Signed and notarized Apple Silicon macOS DMG on the homepage, with a signed
application archive for automatic updates. The Omarchy package remains 1.0.7;
AppImage and DEB packages are still pending.

### Improvements

- Make task and subtask titles optional. When left blank, use the first nonempty
  line of the description, shortened to 60 characters. Preserve custom titles
  and the full description; continue requiring a nonblank description.
- Explain optional titles in English, Spanish, French, and German.
- Give Finished task sections a green background that is distinct from Running,
  including dark mode and Omarchy themes.

### Distribution

- Publish the signed, notarized macOS installer and signed update archive for
  1.0.9. Sonata 1.0.8 can offer this release through its startup update check.
- Quit Sonata before replacing the app manually. Saved settings, projects, bots,
  skills, and history stay in place.

## 1.0.8 — 2026-11-27

Signed and notarized Apple Silicon macOS DMG on the homepage. The Omarchy
package remains 1.0.7; AppImage and DEB packages are still pending.

### Tasks and subtasks

- Give every task a stable identity and its own bot or workflow. Users and bots
  can create nested subtasks with the same statuses and conversation controls.
- Add a Pending column, hidden by default, for work waiting to start. Show its
  count, sibling dependencies, and optional manual start controls.
- Notify the immediate parent when a child finishes. Wait for child results and
  reviews before advancing the parent's workflow, with optional automatic
  acceptance of successful results on individual workflow steps.
- Show direct-child progress on parent cards, including Pending and Done tasks,
  and distinguish failed, blocked, and cancelled outcomes.
- Require an explicit final result. Preserve early results across restarts,
  continue independent work after failures, and cancel unfinished descendants
  when their parent is cancelled.
- Keep Finished separate from Done. Archive and restore task trees without
  rerunning work; follow-ups reopen ancestors without rerunning completed siblings.
- Back up the database before migrating existing conversations and orchestration
  history, preserving session IDs and provider context.

### Updates

- Add an **Automatic updates** setting, enabled by default, which checks once at
  startup and offers newer stable versions. Downloading and restarting each
  require confirmation.
- Install verified updates in the app on macOS, AppImage, and DEB installations;
  guide Omarchy and terminal-installer users through the matching update process.
- Publish independently versioned update feeds with signed artifacts, verified
  before deployment. Stop bot work before installing and preserve saved data.

### Distribution

- Publish the signed, notarized 1.0.8 macOS installer and a signed application
  archive for the macOS update feed. Install this first updater-enabled release
  manually; later releases can be offered at startup.
- Quit Sonata before replacing the app. Saved settings, projects, bots, skills,
  and history stay in place.

## 1.0.7 — 2026-11-25

Signed and notarized Apple Silicon macOS DMG on the homepage, plus the Omarchy
package for x86_64. AppImage and DEB packages are still pending.

### Features

- Let Master coordinate linked board tasks with independent bots or different workflows,
  parallel execution, dependencies, and one combined final report.
- Require Master's review before dependent tasks start; support follow-up tasks,
  partial results, cancellation, and recovery after restarting Sonata.
- Show process progress, task results, prerequisites, and restorable completed tasks
  on the board in English, Spanish, French, and German.

### Distribution

- Signed and notarized Apple Silicon macOS DMG for 1.0.7, including Master
  orchestration and the guided onboarding introduced in 1.0.6. Quit Sonata before
  replacing the app; saved data and settings stay in place.
- Arch package `sonata-x86_64.pkg.tar.zst` on the Omarchy GitHub release.
  Install or upgrade it with `pacman -U`. Saved settings, bots, skills and history
  stay in place. Quit Sonata before upgrading.

## 1.0.6 — 2026-11-24

Omarchy package for x86_64. The signed Apple Silicon download on the homepage
remains 1.0.5. AppImage and DEB packages are still pending.

### Features

- Add optional first-run onboarding with job and frequent-task questions, AI-generated
  workflow cards, and review of each workflow's bots and skills before creation.
- Save onboarding progress and support retrying interrupted creation without duplicates.
  Existing installations can open the same assistant from Settings → Personalize workflows.
- Translate onboarding into English, Spanish, French, and German.

### Distribution

- Arch package `sonata-x86_64.pkg.tar.zst` on the Omarchy GitHub release.
  Install or upgrade it with `pacman -U`. Saved settings, bots, skills and history
  stay in place. Quit Sonata before upgrading.

## 1.0.5 — 2026-11-24

Signed and notarized Apple Silicon macOS DMG on the homepage, plus the Omarchy
package for x86_64. AppImage and DEB packages are still pending.

- Keep Grok sessions open while background commands, monitors, loops or subagents
  are running, even when herdr reports the prompt as idle. Restore normal
  30-minute idle cleanup after the background work finishes.
- Show Grok background work on its card and prevent project archiving from
  interrupting it.

### Distribution

- Signed and notarized Apple Silicon macOS DMG for 1.0.5. Download it from the
  homepage; quit Sonata before replacing the app. Saved data and settings stay in place.
- Arch package `sonata-x86_64.pkg.tar.zst` on the Omarchy GitHub release.
  Install or upgrade it with `pacman -U`. Saved settings, bots, skills and history
  stay in place. Quit Sonata before upgrading. This package also includes the
  herdr 0.9.5 runtime from 1.0.4.

## 1.0.4 — 2026-11-24

Signed and notarized Apple Silicon macOS DMG on the homepage. The Omarchy
package remains 1.0.3; AppImage and DEB packages are still pending.

- Upgrade bundled herdr to 0.9.5 for lower headless-pane memory use, more efficient
  terminal reads, improved agent-state detection, and server reliability fixes.
- Cache development runtimes by version so upgrades download the new pinned binary
  without conflicting with an older cached copy.
- Update the About page attribution to Jorge Alvarez and https://alvareznavarro.es.

## 1.0.3 — 2026-11-23

Signed and notarized Apple Silicon macOS DMG on the homepage, plus the Omarchy
package for x86_64. AppImage and DEB packages are still pending.

### Features

- Add projects with independent teams, boards, source directories, schedules, and workflows.
- Inherit the project’s default AI provider when creating bots through the UI or `sbot`.
- Add project selection, editing, archiving, and restoration while other projects continue working.
- Migrate existing installations to **Default**, preserving history and workspace paths, with a database backup.
- Scope configuration sharing to the selected project; keep skills shared and existing YAML files compatible.

### Fixes

- Archiving one project no longer pauses bots in the others while Sonata reads their terminals.
- Creating a bot no longer uses a different folder when the project's workspace cannot be read.

### Distribution

- Signed and notarized Apple Silicon macOS DMG for 1.0.3, including configuration
  sharing, completed-task restoration, and project support. Download it from the
  homepage; quit Sonata before replacing the app. Saved data and settings stay in place.
- Arch package `sonata-x86_64.pkg.tar.zst` on the Omarchy GitHub release.
  Install or upgrade it with `pacman -U`. Saved settings, bots, skills and history
  stay in place. Quit Sonata before upgrading.

## 1.0.2 — 2026-11-22

Omarchy package for x86_64. The signed Apple Silicon download on the homepage
remains 1.0.0. AppImage and DEB packages are still pending.

### Features

- Show completed tasks on the board. **Show done** reveals a Done column;
  **Hide done** puts it away.
- Restore a completed task from its card or drawer. Restoring brings back the
  sessions archived with it.

### Distribution

- Arch package `sonata-x86_64.pkg.tar.zst` on the Omarchy GitHub release.
  Install or upgrade it with `pacman -U`. Saved settings, bots, skills and history
  stay in place. Quit Sonata before upgrading.

## 1.0.1 — 2026-11-20

Omarchy package for x86_64. The signed Apple Silicon download on the homepage
remains 1.0.0. AppImage and DEB packages are still pending.

### Features

- Follow the live Omarchy theme, and repaint the window when that theme changes.
- Add **Export all…** to the Workflows page to save all workflows, bots and skills,
  including skill files, in one YAML file compatible with configuration import.

### Distribution

- Arch package `sonata-x86_64.pkg.tar.zst` on the Omarchy GitHub release.
  Install or upgrade it with `pacman -U`. Saved settings, bots, skills and history
  stay in place. Quit Sonata before upgrading.

## 1.0.0 — 2026-11-19

Initial Sonata release.

The published 1.0.0 download is the signed and notarized Apple Silicon macOS DMG.
Linux packaging is included in the source; downloadable Linux packages are pending.

### Features

- Run teams of local AI agents using Claude Code, Codex, Grok or OpenCode, with
  separate instructions, models, skills and working folders for each bot.
- Coordinate work through Master, direct chats, messages between bots and a board
  that follows requests through delegation and completion.
- Create branching workflows on a visual canvas or import them from plain text;
  schedule recurring requests while Sonata is running.
- Share skills across bots, archive and restore sessions, and import or export
  bots, skills and workflows.
- Browse pages beside a conversation, select an element and send feedback to a bot;
  inspect running CLI sessions in the live terminal.
- Limit messages between bots and detect usage limits, exited CLIs and blocked dialogs.
- Use the interface in English, Spanish, German or French.

### Distribution

- Apple Silicon macOS 11+ app and DMG packaging with Developer ID signing and
  Apple notarization.
- AppImage and DEB packaging for x86_64 and ARM64 Linux, including native menus,
  file operations and the browser element picker.
- Bundled herdr 0.9.3 and sbot helpers; users provide their preferred coding CLI.
- Terminal installer with versioned downloads, SHA-256 verification and protection
  against replacing a running app or downgrading it.
- Upgrades preserve saved settings, bots, skills and history. Quit Sonata before
  upgrading; running bot processes do not survive quitting.
- GitHub release automation and a homepage that advertises downloads after the
  complete platform release is published.
