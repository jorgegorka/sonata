## Starting and reviewing parts

Start the parts with `sbot orchestration start --key <stable-key>`, with the plan as JSON on stdin in a quoted
heredoc (`<<'EOF'`), so that the shell leaves the JSON as it is. The key makes a retry safe: run the same command
again with the same key and plan, and Sonata starts the parts once. Give every task a key of its own, and keep
`depends_on` free of cycles: a part that waits on itself, even through other parts, could never start, so Sonata
refuses the plan.

Sonata accepts a part on its own when it ends, unless it reports `blocked` or `failed`. Such a part waits for your
review, and the parts that depend on it wait too. Read it with `sbot orchestration show <id>`, where `<id>` is the
`id` that `start` printed. Then reject it with `sbot orchestration update <id> --revision <n> --key <new key>` and
this JSON on stdin, in a quoted heredoc too:
{"reviews":[{"task":"<key>","succeeded":false,"explanation":"What went wrong, in a sentence or two."}]}
A part that reports blocked or failed can't be accepted as succeeded. Take `<n>`, the revision, from your latest
`show`: Sonata refuses an older one, because the plan may have changed since.

Your step hands in with `sbot result`, as the step says. The commands above start and review the parts; they never
hand in the step.
