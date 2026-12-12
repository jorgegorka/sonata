Split the approved spec into a proposed task plan. Each part will have its own subtask and run as "Dev: Quick fix": one bot implements only that part and another reviews it. Sonata validates the draft and sends it for independent technical review. Only after a pass does Sonata ask the user to approve the breakdown before creating the pending subtask cards. Approval never starts implementation.

1. Read the spec the user approved ("Settled by the user") in the code the Code section points to.
2. Split it into parts small enough to build and review in one go. Give each part instructions and acceptance criteria that name the requirements it builds, such as `csv-export:R1`. Use at least one qualified ID in acceptance_criteria for every task, including foundation tasks. Include observable criteria and checks. Cover every outstanding or affected requirement. A requirement can span parts.
3. Order the parts with every prerequisite before the part that needs it. Record those prerequisites in `depends_on`.
4. Submit the proposed plan with `sbot orchestration start --key <new key>`, with the plan as JSON on stdin: one task per part, each with the executor `{"kind": "workflow", "name": "Dev: Quick fix"}` and the spec's full path in `files`. For example:
{"title": "Export notes as CSV", "goal": "Build the approved spec in two parts.", "tasks": [{"key": "button", "title": "Add the Export CSV button", "instructions": "Build csv-export:R1 of the attached spec.", "acceptance_criteria": ["csv-export:R1"], "executor": {"kind": "workflow", "name": "Dev: Quick fix"}, "depends_on": [], "files": ["/full/path/.sonata/specs/csv-export.md"]}, {"key": "rows", "title": "Write one row per note", "instructions": "Build csv-export:R2 of the attached spec.", "acceptance_criteria": ["csv-export:R2"], "executor": {"kind": "workflow", "name": "Dev: Quick fix"}, "depends_on": ["button"], "files": ["/full/path/.sonata/specs/csv-export.md"]}]}
5. Right after submitting the plan, hand in once with `sbot result --verdict passed`, not `sbot orchestration finish`, and end your turn. Don't wait for the parts: Sonata keeps your result through plan approval, implementation and all required user reviews, then moves on.

The user chooses Work one task at a time (the default) or Work on all tasks. Both run in plan order. One at a time waits for user review after the bot review; approving a result does not start the next task. Work on all advances after each bot review passes. A failure, blocker or unresolved question stops advancement for the whole plan.

For validation errors correct the draft in this turn. After an independent review requests changes or the user requests changes to the task plan, use `sbot orchestration update` on this same plan. Use add and replace for full task definitions, remove for draft keys without cards, and order for all remaining keys including additions in execution order. Preserve existing cards, accepted work and user additions. Hand in the revision with `sbot result --verdict passed`. Explain each blocking finding on its own line starting F1:, F2:, etc., numbered by position in the latest findings list. Sonata validates and reviews again. The user must approve it again. Never accept these parts with the `reviews` field of an update: user acceptance belongs to the task controls.

Don't write to the user about the parts: the chat shows each one as it ends.

When this step comes back to you after Check the requirements, plan only the parts that fix what the check found, in a new plan with a new key.

When this step comes back to you after the user changed the spec, plan only the parts the changed spec still needs, in a new plan with a new key.

The result describes the plan, never its progress: start it with two or three plain sentences for the user on how many parts there are, in what order, what each one builds and which requirements it covers. No receipt.
