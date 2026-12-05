# Development workflows for Sonata

This optional pack brings spec files, independent review and recorded evidence
into Sonata's existing orchestration. It does not run Flow Next as a second
orchestrator. Flow Next inspired the practices; see NOTICE and FLOW-NEXT-LICENSE.

## Install in Sonata

In Sonata 1.0.16 and later, open **Workflows → Install Development
Delivery**, review the four provider/model choices, and choose **Install**. The
complete pack is embedded in the application and installs offline without this
repository, Python, or a downloaded file. **Start a development task** then opens
the task dialog with **Dev: Deliver batch** selected; it does not start an agent.

Existing identical components are reused. Changed components require an explicit
**Replace listed components** action after reviewing changed fields/files and
affected projects. Replacements use the normal import backup. Skills are shared
across projects; helper bots and workflows belong to the selected project.
Reopen the installer to repair missing components or retry an interrupted import.

Sonata 1.0.15 uses manual import: download the complete
[development.sonata.yaml](https://jorgegorka.github.io/sonata/downloads/development.sonata.yaml)
and open **Settings → Configuration → Import into project**.

## Follow project progress

The project opens on **Overview**. Each development delivery has its own roadmap:
write specifications, review and approve them, optionally plan implementation,
implement, review code, verify the combined result, and optionally prepare a pull
request. The page highlights the next action, work waiting for attention, pending
tasks and their dependencies. Expand a phase to inspect its tasks and results;
the task board remains available from the sidebar and **Task board** button.

A passed specification review is separate from the user's approval. Overview
checks the recorded approval against the current spec file, and returns changed
specifications to review. Final verification must cover the approved specification
snapshots and their requirements at the current clean candidate. Task execution,
receipt verdicts and the owning parent's acceptance remain separate signals.

**Plan implementation**, **Resolve next step** and the other next actions open the
owning delivery conversation with a prepared message. The user sends the message;
opening the dashboard never starts tasks or approves a result. For standalone
stage work, the action prepares a new **Dev: Deliver batch** task with the known
results and spec attachments. Review that context before creating it.

New and resumed batches register their coordinator state using
`sbot orchestration track --state /absolute/path/to/state.json` during helper
initialization. Existing stage tasks appear automatically as separate deliveries.
Use **Connect existing work** to group related top-level tasks, name the delivery
and optionally choose its coordinator state file. The state must belong to the
selected owning task. Grouping changes dashboard metadata only. Independently
tracked coordinators retain separate roadmaps, including nested deliveries.

Previously installed copies of the helper need the updated pack installed through
the existing replacement preview. Older work can instead be connected manually.
Without a coordinator state file, the dashboard shows recorded task progress and
keeps approval separate from task completion. Connected ordinary conversations
without phase records show **Continue existing work** and **Not recorded**, rather
than sending finished specification work back to the beginning. Their human
results and attachments are available under **Existing work**. Expand the desired
phase, such as **Plan implementation**, to prepare a message with those results
and snapshots in the linked coordinator conversation (or a new delivery task if
no coordinator is available). Existing approvals are reused after verification;
choosing a phase does not itself approve or execute it. **Ready to start** means a
recorded phase can begin, not that it is already complete. Status refreshes
on app events, window focus and every 15 seconds while visible; **Refresh project
status** also rereads external spec, state and Git changes. Unavailable state or a
failed refresh is shown explicitly.

## Build or import the portable bundle

Build `development.sonata.yaml` with:

```sh
python3 workflow-packs/development/build.py --output workflow-packs/development/development.sonata.yaml
```

Import the complete file from Sonata Settings → Import. It contains eight
workflows, four prefixed helper bots and the dev-delivery skill with its scripts.
Import the complete bundle: importing only Deliver batch does not bring workflows
that it selects dynamically by name. Keep the exact `Dev: ...` workflow names.
The coordinator checks them at runtime and stops if an import renamed one.

Choose Codex for dev-writer and Claude for dev-reviewer. Claude is also a suitable
initial choice for dev-qa and dev-coordinator; configure actual QA tools before
using UI acceptance. The model-family check runs at batch start and review, after
any provider edits. An unrecognized model or a same-family reviewer blocks the
batch. The check describes configured models, not provider-side attestation.
Tool availability is established by an actual probe task, never by provider name.

The provider-free template uses config version 2, so older Sonata versions report
that the file is too new. Concrete exports remain version 1. Overrides use source
bot handles even if import renames a helper. Existing conflicting helper names
must be resolved explicitly; every packaged helper has `master: false` and import
preserves the local Master. Stage bot IDs are resolved through the imported
workflows, so renamed helpers remain usable.

Start **Dev: Deliver batch** with the request, repository, worktree/branch choices,
authorized local commit scope, and test environment. It sets up task contexts and
selects stages. Direct stage runs need the context described in the skill;
workflow steps cannot recover earlier chat history. Specs are committed under
`.sonata/specs/` and appear in the eventual diff. Each task receives copied spec
snapshots and qualified IDs such as `notes:R1`.

The coordinator creates an isolated worktree and serializes writers, reviewers
and QA there. Children receive its canonical path and branch even when their
bot's own project folder differs. The user's own checkout may change freely
during a batch: committing, switching branch or saving a file there does not
stop it, because the batch works only in its own worktree. The pack never
changes the user's checkout.

Only the coordinator loops reviews. Three persisted Review children per stable
spec/task/final scope is the maximum, including failures and cancellations.
Corrections and restarts preserve the scope and count. Exhaustion goes to the
user. Stage workflows have one unconditional end; the coordinator acts on receipt
verdicts, while Sonata's existing parent acceptance decides task completion.

Receipts show reported candidates, commands/exit codes, coverage, skips and
limitations separately from engine-recorded snapshot hashes and parent decisions.
Local evidence must be attached. URLs are not snapshotted. Engine hashes establish
file identity, not proof that a command ran. A reviewer/parent must inspect actual
evidence. Old tasks without receipts remain readable. Discarded held evidence is
retained on disk; automatic cleanup is deferred.

Evidence Open verifies its recorded hash and refuses runnable files; Reveal
remains available for inspection. The result drawer preserves each source receipt
rather than replacing differing verdicts with a combined pass. A changed spec
invalidates its approval; final verification requires all approved specs/R-IDs at
the exact combined clean candidate. UI acceptance requires actual interactions.

Publication is optional. Local-only batches set `publication: null`. The separate
helper supports authorized same-repository GitHub/GitLab draft creation with
existing-request discovery and uncertain-response reconciliation. Its config is:

```json
{
  "authorized": true,
  "approval_reference": "Actual user authorization",
  "forge": "github",
  "repository": "github.com/owner/repo",
  "remote": "origin",
  "remote_url": "git@github.com:owner/repo.git",
  "branch": "feature/notes",
  "base": "main"
}
```

Use `python3 scripts/publication.py --state /external/batch/state.json --title
'Title' --body-file /external/batch/pr.md` from the imported skill. It never merges,
releases or silently creates a new request after an uncertain response. A found
existing request is returned unchanged; its candidate still needs inspection.
Only mocked GitHub/GitLab publication has been tested in this implementation.
No live push, PR/MR, new remote, merge or release was authorized for validation.

The source tests are `python3 -m unittest discover -s
workflow-packs/development/tests -v` and `cargo test -p sonata-core --test
development_pack`. The early real Codex/Claude trial is documented in
`docs/development/early-trial.md`. Use separate SONATA_DATA_DIR and
SONATA_BOTS_ROOT for any live trial; never point the trial at the normal app DB.

See [implementation validation](../../docs/development/implementation-validation.md)
for pinned candidates, real-provider/browser evidence, recovery observations and limits.
