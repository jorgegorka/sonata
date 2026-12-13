Write a spec for the request: the user approves it before any code changes.

1. Read the request and the code the Code section points to.
2. Write the spec at `.sonata/specs/<name>.md` in that code, where `<name>` is a short lowercase name such as `csv-export` that no spec in that folder has yet. Every spec has the sections Goal & Context, Acceptance Criteria and Boundaries. Add Architecture & Data Models, API Contracts, Edge Cases & Constraints or Decision Context only when the change needs them, so that a small change gets a short spec (the dev-delivery skill's `assets/spec.md` is a template with every section).
3. Under the heading `## Acceptance Criteria`, write each requirement as one bullet that a tester can check: `- **R1:** <what a user can see or do>`, then `R2`, and so on. Requirements describe what the product does for its users, never who checks it, which bot runs or how Sonata works. Sonata reads these bullets to check the finished work. Keep IDs for clarifications. Assign new IDs for materially different behavior. Prefix every inferred requirement with [inferred] after the bold ID and summarize these first.
4. For each unresolved product question use --verdict blocked and a version 3 define_spec blocked receipt with quality.question containing owner, question and recommendation. Sonata asks the user. Incorporate the answer in Decision Context before passing. Never leave an [open] question in the final spec.
5. Commit the spec if the Code section tells you to commit. Never push: the user decides when the project's branch is pushed, once the deliveries on it are done.

When this step comes back to you, read the review or the user's request for changes, edit the same file and commit it again.

Hand in: start the result with two or three plain sentences for the user on what the spec proposes, then list the requirement IDs. Attach the spec with `--file <full path of the spec>`. Submit a version 3 define_spec receipt with quality set to {}, specs referencing the attached spec and a passed check citing that file. Omit --verdict unless blocked.

Respond to all outstanding blockers in quality.responses. Writers use id, status (corrected or disagree) and reason. Two disagreements on one ID require user guidance. Reviewers repeat the original scenario, check for regressions and supply id, status (resolved or open), reason, exact original scenario, regressions and evidence files. Repeat open blockers in findings with the same IDs. Use distinct IDs across the run. Only a fresh independent verdict closes a finding.
