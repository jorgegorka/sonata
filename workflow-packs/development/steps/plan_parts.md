Split the approved spec into parts and start them. Each part runs as its own "Dev: Quick fix": a bot makes it in this delivery's code and another bot reviews it. Sonata runs the parts one at a time, in plan order, each on top of the parts before it, and a part that fails stops only the parts that depend on it.

1. Read the spec the user approved ("Settled by the user") in the code the Code section points to.
2. Split it into parts small enough to build and review in one go. Give each part instructions and acceptance criteria that name the requirements it builds, such as `csv-export:R1`. Every requirement belongs to a part.
3. Order the parts. When a part can't go on without the part before it, add that part to its `depends_on`.
4. Start them with `sbot orchestration start --key <new key>`, with the plan as JSON on stdin: one task per part, each with the executor `{"kind": "workflow", "name": "Dev: Quick fix"}` and the spec's full path in `files`. For example:
{"title": "Export notes as CSV", "goal": "Build the approved spec in two parts.", "tasks": [{"key": "button", "title": "Add the Export CSV button", "instructions": "Build csv-export:R1 of the attached spec.", "acceptance_criteria": ["csv-export:R1"], "executor": {"kind": "workflow", "name": "Dev: Quick fix"}, "depends_on": [], "files": ["/full/path/.sonata/specs/csv-export.md"]}, {"key": "rows", "title": "Write one row per note", "instructions": "Build csv-export:R2 of the attached spec.", "acceptance_criteria": ["csv-export:R2"], "executor": {"kind": "workflow", "name": "Dev: Quick fix"}, "depends_on": ["button"], "files": ["/full/path/.sonata/specs/csv-export.md"]}]}
5. Right after starting them, hand in once with `sbot result --verdict passed`, not `sbot orchestration finish`, and end your turn. Don't wait for the parts: Sonata keeps your result until every part is done, then moves on.

Sonata tells you only if a part fails or is blocked, and then drops your result. Once the other parts are done, hand in `--verdict blocked` and say what went wrong: the run stops for the user.

Don't write to the user about the parts: the chat shows each one as it ends.

When this step comes back to you after Check the requirements, plan only the parts that fix what the check found, in a new plan with a new key.

When this step comes back to you after the user changed the spec, plan only the parts the changed spec still needs, in a new plan with a new key.

The result describes the plan, never its progress: start it with two or three plain sentences for the user on how many parts there are, in what order, what each one builds and which requirements it covers. No receipt.
