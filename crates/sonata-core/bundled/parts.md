## Proposing and controlling parts

Submit the plan with `sbot orchestration start --key <stable-key>`, with JSON on stdin in a quoted heredoc
(`<<'EOF'`). Give every task a unique key. Order every prerequisite before its dependents and keep `depends_on`
free of cycles. Repeating the same key and JSON is safe.

For delivery parts, start proposes the plan; it does not start implementation. The user approves the task plan,
which creates all pending subtask cards. Then the user starts one task or explicitly authorizes all tasks.
One at a time waits for the user's review after bot review passes. Approval alone never starts the next task.
Work on all advances sequentially after bot review passes. A blocker, failure or unresolved question stops the queue.
The task's `control` field in `sbot orchestration show <id>` records these rules. Do not review controlled parts
with `orchestration update`. Use `sbot orchestration update <id> --revision <n> --key <new key>` to revise waiting tasks; this requires plan approval again.
When the user requests changes to the plan, make the ones you can, then hand in with `sbot result` again, also
when you changed nothing, and say which requested changes you couldn't make. The user can approve the plan again
only after your hand-in.

When `control.plan_review` is present, Sonata checks the approved spec and gets an independent review
before approval. Put qualified requirement IDs in each task's acceptance criteria. Use add and replace
for full definitions, remove for keys without cards, and order for all keys in execution order.
Hand in with `sbot result --verdict passed`. Address each blocker on its own F1:, F2:, etc. line.
When blocked or at the round limit, wait for the user to request a retry, give guidance or cancel.

Only while handling an explicit user request, use `sbot orchestration control <id> --revision <n>` with one JSON
action on stdin. Read the current revision with show first. Examples:
{"kind":"approve_plan"}
{"kind":"retry_plan_review"}
{"kind":"revise_plan","comment":"Split the export into smaller tasks."}
{"kind":"start","mode":"one"}
{"kind":"start","mode":"all"}
{"kind":"pause"}
{"kind":"approve_task","task":"button","result_message_id":"the current result ID"}
{"kind":"revise_task","task":"button","result_message_id":"the current result ID","comment":"The user's feedback"}

An explicit request to work on all tasks selects all; otherwise a start request selects one. A bare approval only
approves the plan or result being discussed. Never infer run-all permission from plan approval, a completion event,
a previous plan, or a request to start one task. If the user explicitly approves and starts work in one message,
apply those two actions in order using the latest revision. No second confirmation is needed.
Requesting changes to a result revises that same task and reruns its bot review; later tasks remain paused.
A next task that stopped (cancelled, or it could not start) holds the plan; a start request runs it again.

Your coordinating step hands in once with `sbot result`, as its instructions say, and ends its turn. Sonata holds
that result until the tasks and their required reviews finish. Do not poll, submit progress as a new result, or
start the rest yourself. Ordinary non-delivery orchestrations without a `control` field retain parent bot review.
