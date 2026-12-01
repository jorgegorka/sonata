Run verify_completion at the supplied final scope and round. Review the combined
candidate and every required R-ID across all approved specs. Verify receipt
candidate/spec identity, source evidence and remaining limitations. Run the real
acceptance paths at this candidate, including browser interactions for visible
behavior. Mark unavailable required checks blocked, skipped checks with reasons,
and failures honestly. Record each requirement exactly once in final coverage;
every required R-ID must have passed evidence produced at this exact final
candidate. Skipped, blocked or absent requirements prevent a passed verdict. Do not publish, merge,
change implementation or schedule a review loop.

List the actual in-scope checks, including failed attempts. Put unrelated activities
and untested platforms in limitations instead of inventing skipped check entries
for them. The coordinator requires every included final check to pass. If setup
fails, preserve that failure and return it to the parent for an explicit remedy
and a new review round; never relabel or erase it to obtain a passed verdict.
