Run break_down_spec only when decomposition is useful. Produce a Sonata Plan
JSON artifact with unique task keys, executor bot/workflow names, dependencies,
explicit repository/worktree/branch/candidate/spec context and nonempty acceptance
criteria using qualified R-IDs. Serialize code-writing tasks. Give every required
R-ID an owner and name checks that will establish completion. Read available
workflows/bots before naming executors. Return the proposed graph and coverage
mapping; the coordinator schedules it. Small changes can use one task.

Include implementation tasks only. Review, final verification and capability
probes are scheduled separately by the parent coordinator with its own keys and
budget. Never start this proposed graph from this child stage.
