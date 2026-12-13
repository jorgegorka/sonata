Check that the test the writer committed shows the defect the request reports. Change no files in the code: your verdict is on the writer's work as they left it.

1. Read the request, then the commit your step names with `git show`: it should hold the new test and no fix.
2. Run the test with the command your step names, at that commit, and keep its output outside the code, in the folder the Code section gives you.
3. Judge whether it fails for the reason the request reports. A test that fails because of a typo, a missing setup or another defect shows nothing, and so does one that would still fail once the defect is fixed. Check that it tests what goes wrong for the user.

Hand in a version 3 receipt with stage `review_change`: `passed` when the test shows the defect, `changes_needed` when the writer must change it. Add the test's run as a check with status `failed_as_expected`, the command, its exit code, a reason that names the defect, and its output; and a check named `review` with your findings, `passed` when nothing must change, else `failed`:
{"version": 3, "stage": "review_change", "verdict": "passed", "specs": [], "checks": [{"name": "new test", "command": "npm test -- price.test.js", "exit_code": 1, "status": "failed_as_expected", "reason": "Prices under a euro show 1.5 instead of 1.50.", "evidence": ["/full/path/rerun.log"]}, {"name": "review", "status": "passed", "evidence": ["/full/path/reproduction.md"]}], "coverage": [], "limitations": [], "quality": {"diagnosis": "Formatter drops trailing zero", "scenarios": [{"id": "price", "surface": "runtime", "expected": "1.50", "observed": "1.5", "status": "failed_as_expected", "journey": "Format 150 cents", "logs": "1.5 returned", "evidence": ["/full/path/rerun.log"]}]}}
Leave out `candidate`, `scope_key` and `review_round`: Sonata records the code and the round. If the test passes at that commit, record it as `passed` and hand in `changes_needed`. If you can't run it, hand in `blocked` and say why. Attach every file the receipt cites with `--file`.

Start the result with two or three plain sentences for the user: does the test show the defect they reported, and what must change if not?


Record the runtime failure mechanism in quality.diagnosis. Before implementation, reproduce every reported scenario and surface separately (browser and API included). Independently confirm each failure at the test commit. Use failed_as_expected for each before the fix. After the fix rerun each journey with the same id, surface and expected behavior, and use passed only with fresh evidence. After two failed attempts, revisit the diagnosis and record the revised mechanism.
