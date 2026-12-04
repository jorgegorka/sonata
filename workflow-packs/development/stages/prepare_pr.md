Run prepare_pr only after accepted final verification. Prepare a concise title,
body and local patch description that explain the final behavior, evidence and
limits. Attach them as artifacts with the exact repository/worktree/branch/head.
Default to local preparation. A parent coordinator may use the bundled publication
helper only for the specifically authorized remote, provider, branch and base,
after checking existing PR/MR state. Do not merge or release. If publication is
outside authorization, state that the artifacts are ready locally rather than
asking for permission already excluded by the user.

This child stage never publishes, even when its bot is named Dev Coordinator.
Only the parent deliver_batch execution may use the bundled publication helper;
a raw gh/glab command is not a substitute for that policy gate.
