Run review_change at the supplied scope and round. Verify candidate identity and
read the approved spec snapshot, diff and relevant source. Independently inspect
correctness, regressions, maintainability and evidence for the assigned R-IDs.
Run focused checks when practical, recording actual outputs and exit codes.
Rank actionable findings and provide file/line references. State validation
limits. Return changes_needed when fixes are required; an executed review is not
code approval. Do not edit code, tests, specs or candidate files, schedule corrections or choose the
next round. Never claim browser acceptance without real browser interactions.
