Show the defect the request reports with a test that fails because of it, in the code the Code section points to. Fix nothing here: the next step checks your test, and the fix comes after it.

1. Read the request and find where the defect comes from. If you can't make it happen, hand in `blocked` and say what you tried.
2. Write the smallest test that fails because of the defect and will pass once it is fixed, in the style of the project's own tests. Test what goes wrong for the user, not how the code is built.
3. Run only the new test, with a command that runs it alone, such as `npm test -- price.test.js`, and keep its output outside the code, in the evidence folder if the Code section names one. Check that it fails for the reason the request reports, not because of a typo, a missing setup or another defect.
4. Commit the test alone, with no change to the code it tests. Never push: the user decides when the project's branch is pushed, once the deliveries on it are done.

When this step comes back to you, change the test as the check asked and commit it again.

Hand in a version 3 receipt with stage `implement_change` and verdict `passed`, with one check of the new test: status `failed_as_expected`, the command you ran, its exit code, a reason that names the defect it shows, and its output:
{"version": 3, "stage": "implement_change", "verdict": "passed", "specs": [], "checks": [{"name": "new test", "command": "npm test -- price.test.js", "exit_code": 1, "status": "failed_as_expected", "reason": "Prices under a euro show 1.5 instead of 1.50.", "evidence": ["/full/path/new-test.log"]}], "coverage": [], "limitations": [], "quality": {"diagnosis": "Formatter drops trailing zero", "scenarios": [{"id": "price", "surface": "runtime", "expected": "1.50", "observed": "1.5", "status": "failed_as_expected", "journey": "Format 150 cents", "logs": "1.5 returned", "evidence": ["/full/path/new-test.log"]}]}}
Leave out `candidate`, `scope_key` and `review_round`: Sonata records the code. Attach every file the receipt cites with `--file`. If the test passes, or fails for another reason you can't remove, hand in `blocked` and say why.

Start the result with two or three plain sentences for the user: what goes wrong, and which test shows it?


Record the runtime failure mechanism in quality.diagnosis. Before implementation, reproduce every reported scenario and surface separately (browser and API included). Independently confirm each failure at the test commit. Use failed_as_expected for each before the fix. After the fix rerun each journey with the same id, surface and expected behavior, and use passed only with fresh evidence. After two failed attempts, revisit the diagnosis and record the revised mechanism.
