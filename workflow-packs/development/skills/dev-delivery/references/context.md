# Development task context

The parent supplies this context in every child task's instructions and attached
context file. A direct caller supplies it too, or uses Dev: Deliver batch for setup.

- Stage and mode: coordinated or direct; for coordinated work, batch ID and owning orchestration ID.
- Original repository, canonical working worktree, branch, base SHA and candidate head SHA.
- External evidence directory (outside the worktree), local or explicitly authorized test environment/URL, and permitted disposable output paths (an empty list means none).
- Existing external-action authorization and commit strategy; local-only is explicit.
- Define spec: new spec ID and feature request; no prior spec approval or R-IDs required.
- Review spec: attached draft spec snapshot and its R-IDs, before approval.
- Later stages: attached approved spec snapshots, qualified R-IDs and approval reference.
- Review spec, Review change and Verify completion: parent-assigned stable scope key and round.

Use the actual values supplied for this task. If repository/commit information
can be observed but differs, record the observed identity and the mismatch in a
blocked receipt. If required identity or review fields cannot be determined,
follow the receipt-less coordinated-result or direct-question path in SKILL.md.
