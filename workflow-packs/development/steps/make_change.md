Make the change the request asks for, in the code the Code section points to.

- If the user approved a spec ("Settled by the user"), or the request attaches one, build what its acceptance criteria say. Do not change the spec to fit the code: it says what the user asked for. If it can't be built as written, hand in `--verdict blocked` and say why.
- When the Code section says this is one part of a larger change, build only the acceptance criteria the request names. The earlier parts are already on the branch; other parts build the rest of the spec.
- Earlier deliveries of the project may already be on the branch. Build on them, stay on the branch the Code section names, and never amend, rebase or reset commits that were there when your work started: the project's deliveries add their commits to this branch one after another.
- When this step comes back to you, fix what the review or the check asked for.
- Follow the code's conventions. Add or update tests and run them with the command under Tests in the Code section. Keep their output outside the code, in the evidence folder if the Code section names one.
- Open a browser only when the Code section says browser testing works here. Otherwise say in your result what still needs one.
- Commit your work if the Code section tells you to commit. Never push: the user decides when the project's branch is pushed, once the deliveries on it are done.

Hand in: start the result with two or three plain sentences for the user on what changed, then say what you tested. Attach the test output with `--file`. No verdict here unless you are blocked, and no receipt unless your step ends with "No review follows this step": then your receipt of the test run stands in for the review (stage `implement_change`, see the receipts reference). Otherwise the next step reviews your work.
