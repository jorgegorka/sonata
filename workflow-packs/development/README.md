# Development workflows for Sonata

This optional pack adds four workflows, called routes, for changing a project's
code. Each route is a short list of steps you can follow on the board. Bots do
the steps, using the bots chosen in the project's Delivery setup, and Sonata
enforces their rules: your approval of the spec and a final check of every
requirement you approved. A reviewer and a tester from another AI company than
the bot that writes the code are recommended, since they catch more mistakes, but
not required: with bots of one company the routes run the same, and Sonata shows
it as advice.

The practices are inspired by Flow Next; see NOTICE and FLOW-NEXT-LICENSE.

## Install

Open **Workflows → Install Development Delivery**, check the AI provider and model
of each helper bot, and choose **Install**. The pack comes with Sonata: it
installs offline, without a download. It adds to the project:

- three helper bots: **dev-writer** writes specs and code, **dev-reviewer**
  reviews them, and **dev-qa** tests the result. By default the writer uses Codex
  and the other two use Claude, so another AI company checks the writer's work.
  If you can use only one AI company, choose it for all three;
- the **dev-delivery** skill: guidance for the bots on specs, reviews, parts,
  tests and evidence;
- the routes **Dev: Quick fix**, **Dev: Fix a defect**, **Dev: Feature** and
  **Dev: Large feature**.

The installer reuses what is already installed and unchanged. If you changed a
part of the pack, it lists the change and asks before replacing it, and it backs
up what it replaces. Skills are shared by every project; helper bots and
workflows belong to the project you install into. Reopen the installer to repair
anything that went missing.

## Set up delivery (once per project)

Whoever looks after the project's code opens **Manage projects → Delivery
setup** and chooses:

- the project's code folder and the branch new work starts from;
- whether the bots work in a separate copy of the code (recommended): Sonata
  keeps one copy for the project on a branch of its own, deliveries take turns
  and add their commits to it, and your own folder stays as you left it;
- the bots that write the code, review the code and test the result, with each
  bot's coding tool, model and effort. A tool, model or effort you change there is
  saved to that bot with **Save**; a new tool starts on its default model. Effort
  is how hard the bot's model works on each answer: **Default**, where the pack's
  helpers start, leaves it to the tool's own settings on this computer, and
  OpenCode has none. The pack's helpers
  are a good start. A reviewer and a tester from another AI company than the
  writer are recommended; one company works too, and the screen shows it as
  advice. Each job lists the steps it does, and **Steps by workflow** shows every
  step with its bot, AI company and model;
- the test command, anything the test environment needs, and whether tasks may
  need browser testing;
- whether tasks may skip the review of small changes (off at first; see "No
  review" below);
- whether Sonata may open draft pull requests (off at first): the service, GitHub
  or GitLab, the remote to push to and the branch to merge into.

Then choose **Check setup**. A bot runs the tests and, if you asked for it, opens
a page in a browser. Only the bot that attempted that check learns verified or unavailable. Other bots have unknown capability and must try their own isolated browser when needed.

Enter startup, shutdown, sign-in instructions without credentials, important journeys, logs and documentation in **Project QA guide**. Sonata stores this with the project settings. Check setup exercises each section and dates the results. Editing instructions makes previous results outdated.

A change to a screen is checked on the page the user reaches, by following the
button and the redirect. A control that exists only on another page does not
count, and an HTTP test of that other page does not either. The writer, the
review and the requirement check open that screen in a browser of their own.
A review or a requirement check that did not open it does not pass. If the
writer cannot open the browser, record the gap. A reviewer must complete it against the same candidate or report blocked.
They never use your own browser.

The routes always work on the project's code, so they need this setup before
they can start. The bots commit their work on the project's branch in Sonata's
copy and never push. Deliveries of a project run one at a time, in the order you
started them, and each starts where the last one ended. With separate copies
off, they take turns in your own folder.

## The four routes

| Route | Steps | Use it for |
|---|---|---|
| Dev: Quick fix | Make the change → Review the change | A small, clear, reversible change with no open product decisions. |
| Dev: Fix a defect | Reproduce the defect → Check the reproduction → Fix the defect → Review the fix | A defect: something that worked, or should work, and doesn't. Choose this when existing behavior is demonstrably wrong and can be reproduced. |
| Dev: Feature | Write the spec → Review the spec → **Approve the spec** → Make the change → Review the change → Check the requirements | One cohesive outcome that can be delivered from a single approved specification. |
| Dev: Large feature | Write the spec → Review the spec → **Approve the spec** → Plan the parts → Check the requirements | Meaningful dependencies, independently verifiable outcomes or deliberate staged supervision justify a reviewed task plan. Prefer Feature for a single cohesive outcome. |

Start one from the project's **Overview** with **New delivery**, which selects
Dev: Feature, or from the board: **New task**, then pick the route under "Change
the code". Describe what you need. Master can also suggest a route as a card,
which you can change and create; it doesn't start the work itself.

- **The spec** lists requirements as R1, R2 and so on, each something a person
  can check. The reviewing bot can send it back to the writer up to three times
  before you see it.
- **Approve the spec** waits for you. Approve it, or request changes and say what
  should change: the writer revises it and it is reviewed again. Only you can
  approve. If the spec changes after you approved it, Sonata asks you again.
- **Reviews** can send the work back to the writer: up to three rounds for a
  review, two for the final check. When the rounds run out, the task waits for
  you to decide.
- **Check the requirements** must show evidence for every requirement you
  approved; Sonata refuses a "passed" that leaves one out.
- **Fix a defect** proves the fix with a test. A bot first writes a test that
  shows the defect and commits it on its own, before anything is fixed. Another
  bot runs that test and checks that it fails for the reason you reported, not
  because of a typo or another defect; it can send the test back twice. Then a
  bot fixes the defect, and another bot reviews the fix and runs the same test
  again: Sonata accepts the review only when that test now passes.
- **Plan the parts** (Large feature) checks each proposed breakdown against the
  approved spec. A separate Reviewer bot inspects the code, dependencies and
  acceptance criteria. The Writer and Reviewer may use the same provider.
  Critical and major findings go back to the Writer. After three unsuccessful
  rounds you can give guidance, request another round or cancel. A blocked
  review can be retried. Suggestions stay visible when you approve the plan.
  Every revision and follow-up plan goes through these checks again.
  Updating the installed pack applies this to new deliveries. Active deliveries
  keep the workflow they started with.
  Approving the task plan creates one pending subtask per part. **Work one task
  at a time** starts one part, runs its Quick fix and bot review, then waits for
  your approval. Approving its result leaves the next task pending until you
  start it. **Work on all tasks** explicitly authorizes the approved list and
  advances after each bot review passes. Both modes stop on a blocker or failure.
  **Request changes** revises the same subtask and runs its review again; later
  tasks stay paused. These controls are also available through explicit chat
  requests. A bare approval never means start the next task.
  Existing deliveries retain their current work and hold their remaining parts
  until you choose how to continue.
- **No review.** When Delivery setup lets tasks skip the review of small changes,
  the task form's **Review** offers **No review** for Quick fix and Feature. The
  writer and the engine must agree on low risk for isolated documentation, wording or verified presentation. The review can only be skipped if the writer’s run of the test
  command passed on committed work, and the code hasn't changed since, for
  example by a subtask; otherwise the reviewer still runs, and the task's chat
  says why. Feature still checks the requirements.
- **Lessons.** When Review the change or Review the fix passes work it first sent
  back, the reviewing bot may suggest a lesson: one line about your project that
  later work should know. It waits for you; only the lessons you keep go to the
  bots of later deliveries.
- Each step's result starts with a few plain sentences that say where things
  stand.

## The Overview

The project's **Overview** lists each delivery with its route, the step it has
reached and anything it needs from you, such as "Ready for your approval" or
"Verified: 5/5 requirements". A fixed defect's card says which test failed before
the fix and passes after it, and names the test's files if the fix changed them
too. A delivery's card shows the lessons its reviews suggested, to keep or
discard. Under **Lessons** you see every lesson, whether
it is sent, and can edit, retire or delete one, or add your own.

A finished delivery's **View result** opens its final report under the name of
the bot that wrote it, with its evidence.

A delivery that waits for its turn says on its card which delivery it waits for,
and why. If a delivery fails or is cancelled after changing the code, the next
one waits, and the Overview lists the delivery under **Needs you**. On its card,
**Keep changes** leaves its changes on the project's branch for the next
delivery to build on, and **Discard changes** takes them off. With separate
copies off there is no Keep or Discard: Sonata never undoes anything in your
own folder.

## Draft pull requests

When Delivery setup allows them, the Overview's panel **The project's branch**
offers **Open a draft pull request** once a delivery on the branch succeeded.
There is one draft pull request for the branch, and it lists every finished
delivery on it. As more deliveries finish, the button reads **Update pull
request (N new deliveries)**. The person running deliveries chooses it; nothing
opens or updates one on its own. Sonata pushes up to the newest eligible
delivery, never one still working, to the remote chosen in Delivery setup, which
runs your `pre-push` hook, and opens or updates the draft with your own `gh` or
`glab` sign-in. Sonata only ever opens drafts and never merges.

Once the pull request is merged, choose **Start a new branch** on the Overview:
the next delivery then starts a new branch from the one chosen in Delivery
setup, as it is at that moment. The old branch and its pull request stay as they
are. A delivery that started before Sonata kept one branch per project still
offers its own pull request on its card.

## Deliveries made with the earlier pack

Sonata 1.0.15 to 1.0.17 shipped an earlier version of this pack, whose work ran
through the **Dev: Deliver batch** workflow. Those deliveries stay on the board,
with their tasks, chats and results, to read. Sonata no longer follows their
progress.

Updating the pack removes the earlier workflows, so batches still running stop
working: finish or cancel them first. To carry on with earlier work, create a new
task with a route and attach the earlier spec. You approve it again in the new
task.

## For maintainers

The routes are defined in `routes.json`, with each step's instructions in
`steps/`. Build the bundle Sonata compiles in with:

```sh
python3 workflow-packs/development/build.py --output workflow-packs/development/development.sonata.yaml
```

`cargo test -p sonata-core --test development_pack --test development_routes`
checks the bundle and runs each route with stub bots.
The build also writes `skills/dev-delivery/references/receipts.md` from
`docs/development/receipt-contract.md`, without its "Snapshot and storage" and
"Earlier Deliver batches" sections: edit the doc, not the reference.
