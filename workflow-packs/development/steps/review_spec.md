Review the spec before the user is asked to approve it. Change no files in the code: your verdict is on the writer's work as they left it.

Check that the spec asks for what the request asks, fits the code, leaves no product question open, and has acceptance criteria under `## Acceptance Criteria` written as `- **R1:** ...` bullets that a tester can check. Write your findings, each with what to change, in a file outside the code: in the folder the Code section gives you, or any folder outside the code when it gives none.

Hand in a version 2 receipt with stage `review_spec`: `passed` when the spec is ready for the user, `changes_needed` when the writer must change it. List the spec in `specs` and attach it: the user approves the file this review names. Its `id` is the file name without `.md`. Add a check named `review` with your findings file as evidence, `passed` when nothing must change, else `failed`:
{"version": 2, "stage": "review_spec", "verdict": "passed", "specs": [{"id": "csv-export", "file": "/full/path/.sonata/specs/csv-export.md"}], "checks": [{"name": "review", "status": "passed", "evidence": ["/full/path/spec-review.md"]}], "coverage": [], "limitations": []}
Leave out `candidate`, `scope_key` and `review_round`: Sonata records the code and the round. Attach the spec and your findings, and no other file: `sbot result --receipt <receipt> --file <spec> --file <findings>`.

Start the result with two or three plain sentences for the user: is the spec ready, and what would it change?
