Fix the defect the new test shows, in the code the Code section points to.

- Read the request, the test that fails and what the check found. Fix the cause, not only the case the test tries.
- Change the test only when it is wrong, and say why in your result: a changed test can hide the defect instead of showing it fixed.
- When this step comes back to you, fix what the review asked for.
- Follow the code's conventions. Run the new test and the project's tests with the command under Tests in the Code section. Keep their output outside the code, in the evidence folder if the Code section names one.
- When the change is a screen, open the page the user reaches and do what the user would do, in a browser of your own. Follow the button and the redirect. A control that exists only on another page is not the change. HTTP tests support that look and do not replace it. Keep screenshots in the evidence folder. Browser capability is specific to you. If unknown, try your own isolated browser. If unavailable, record the gap. If you cannot open that screen, say which one. Never use the user's own browser, screen or apps.
- Commit your work if the Code section tells you to commit. Never push: the user decides when the project's branch is pushed, once the deliveries on it are done.

Hand in: start the result with two or three plain sentences for the user on what was wrong and what changed, then say what you tested. Attach the test output with `--file`. Submit a version 3 implement_change receipt with passed scenarios and test output. Omit --verdict unless blocked.

Record the runtime failure mechanism in quality.diagnosis. Before implementation, reproduce every reported scenario and surface separately (browser and API included). Independently confirm each failure at the test commit. Use failed_as_expected for each before the fix. After the fix rerun each journey with the same id, surface and expected behavior, and use passed only with fresh evidence. After two failed attempts, revisit the diagnosis and record the revised mechanism.

Record quality.risk with category (documentation, wording, presentation or mandatory) and reason. Use mandatory for authentication, permissions, security, stored data, migrations, shared state, concurrency, background jobs, APIs, integrations, mixed or uncertain work. Sonata checks the actual diff and evidence independently. Missing assessments require review.

Respond to all outstanding blockers in quality.responses. Writers use id, status (corrected or disagree) and reason. Two disagreements on one ID require user guidance. Reviewers repeat the original scenario, check for regressions and supply id, status (resolved or open), reason, exact original scenario, regressions and evidence files. Repeat open blockers in findings with the same IDs. Use distinct IDs across the run. Only a fresh independent verdict closes a finding.
