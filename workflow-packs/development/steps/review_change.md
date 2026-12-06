Review the change the writer made in the code the Code section points to. Change no files in the code.

Read the request, the spec if there is one, and the change: `git log` and `git diff <base>...HEAD`, where `<base>` is the branch the Code section says the work started from, and `git status` for anything not committed. Look for bugs, missing cases, regressions, missing tests, and anything the request or the spec asks for that is not there. Run the tests with the command under Tests. Save their output and your findings, each with its file and line and what to change, outside the code: in the folder the Code section gives you. Open a browser only when the Code section says browser testing works here; otherwise name the gap in limitations.

Hand in a version 2 receipt with stage `review_change`: `passed` when the change is ready, `changes_needed` when the writer must fix something. Add a check named `tests` with the command, its exit code and its output, and a check named `review` with your findings, `passed` when nothing must change, else `failed`:
{"version": 2, "stage": "review_change", "verdict": "passed", "specs": [], "checks": [{"name": "tests", "command": "npm test", "exit_code": 0, "status": "passed", "evidence": ["/full/path/tests.log"]}, {"name": "review", "status": "passed", "evidence": ["/full/path/review.md"]}], "coverage": [], "limitations": []}
Leave out `candidate`, `scope_key` and `review_round`: Sonata records the code and the round. A check that could not run is `blocked` or `skipped` with a `reason`. Attach every file the receipt cites with `--file`.

Start the result with two or three plain sentences for the user: is the change ready, and what must change if not?
