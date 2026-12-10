Fix the defect the new test shows, in the code the Code section points to.

- Read the request, the test that fails and what the check found. Fix the cause, not only the case the test tries.
- Change the test only when it is wrong, and say why in your result: a changed test can hide the defect instead of showing it fixed.
- When this step comes back to you, fix what the review asked for.
- Follow the code's conventions. Run the new test and the project's tests with the command under Tests in the Code section. Keep their output outside the code, in the evidence folder if the Code section names one.
- When the change is a screen, open the page the user reaches and do what the user would do, in a browser of your own. Follow the button and the redirect. A control that exists only on another page is not the change. HTTP tests support that look and do not replace it. Keep screenshots in the evidence folder. The Code section may say you can't use a browser here. That does not excuse a screen you did not open: use a browser of your own anyway. If you cannot open that screen, say which one. Never use the user's own browser, screen or apps.
- Commit your work if the Code section tells you to commit. Never push: the user decides when the project's branch is pushed, once the deliveries on it are done.

Hand in: start the result with two or three plain sentences for the user on what was wrong and what changed, then say what you tested. Attach the test output with `--file`. No receipt here, and no verdict unless you are blocked: the next step reviews the fix and runs the test again.
