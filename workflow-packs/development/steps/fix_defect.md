Fix the defect the new test shows, in the code the Code section points to.

- Read the request, the test that fails and what the check found. Fix the cause, not only the case the test tries.
- Change the test only when it is wrong, and say why in your result: a changed test can hide the defect instead of showing it fixed.
- When this step comes back to you, fix what the review asked for.
- Follow the code's conventions. Run the new test and the project's tests with the command under Tests in the Code section. Keep their output outside the code, in the evidence folder if the Code section names one.
- Open a browser only when the Code section says browser testing works here. Otherwise say in your result what still needs one.
- Commit your work if the Code section tells you to commit. Never push: the user decides when the project's branch is pushed, once the deliveries on it are done.

Hand in: start the result with two or three plain sentences for the user on what was wrong and what changed, then say what you tested. Attach the test output with `--file`. No receipt here, and no verdict unless you are blocked: the next step reviews the fix and runs the test again.
