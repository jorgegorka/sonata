Check the finished work against every requirement the user approved. Change no files in the code: your verdict is on the writer's work as they left it.

1. Read the spec the user approved ("Settled by the user" names the file and its hash) in the code the Code section points to.
2. Try each requirement under `## Acceptance Criteria` (IDs look like `R1` or `R2a`) on that code, the way a user would. Save what you saw outside the code, in the folder the Code section gives you: test output, logs, screenshots.

Test in a browser only when the request changes what users see and the Code section says browser testing works here; otherwise name the gap in limitations. If you can't read the requirement bullets, hand in `blocked` and say so.

Hand in a version 2 receipt with stage `verify_completion`: `passed` when every requirement works, `changes_needed` when something must be fixed, `blocked` when a tool or access is missing. List the approved spec in `specs`, as it is in the code, and attach it. Its `id` is the file name without `.md`. Add a check for each thing you ran, and a `passed` coverage entry with its evidence for each requirement ID: Sonata refuses a `passed` receipt that leaves one out. A check that fails only where it already failed before this change is `failed_before`, with the failing tests named in its `reason`; Sonata accepts it only if its setup check saw the same command fail. A requirement is never `failed_before`. If the change broke a check, it is `failed` and the verdict is `changes_needed`.
{"version": 2, "stage": "verify_completion", "verdict": "passed", "specs": [{"id": "csv-export", "file": "/full/path/.sonata/specs/csv-export.md"}], "checks": [{"name": "export", "command": "npm test", "exit_code": 0, "status": "passed", "evidence": ["/full/path/export.log"]}], "coverage": [{"spec_id": "csv-export", "requirement_id": "R1", "status": "passed", "evidence": ["/full/path/export.log"]}, {"spec_id": "csv-export", "requirement_id": "R2", "status": "passed", "evidence": ["/full/path/export.log"]}], "limitations": []}
Leave out `candidate`, `scope_key` and `review_round`: Sonata records the code and the round. Attach the spec and every file the receipt cites with `--file`.

Start the result with two or three plain sentences for the user: does it work, how many requirements did you check, and what couldn't you test?
