# Stage behavior

Use only the requested stage. Each task must be self-contained and refer to its
attached specs. If a stage is invoked directly, its caller supplies the same
candidate/spec context and acts as parent reviewer. Use Dev: Deliver batch when
worktree setup or route coordination is needed.

| Stage | Expected evidence and decision |
| --- | --- |
| Define spec | Seven-section committed spec with stable R-IDs, boundaries, concrete checks and decisions still requiring the user's answer. |
| Review spec | Inspect assumptions, code constraints, missing decisions and testable criteria. Return actionable findings; technical review is a parent decision; unresolved product choices need the user or existing delegated authority. |
| Break down spec | Optional task graph with qualified R-ID criteria, file ownership, prerequisites and validation. All required criteria must have owners. |
| Implement change | Implement the accepted scope in the batch worktree. Run relevant checks, commit within the authorized strategy and record the resulting candidate. |
| Review change | Independently inspect the exact diff and relevant code. Reproduce important checks, rank actionable findings and cite files/evidence. Do not edit code or tests during review. |
| Verify completion | Reconcile every required R-ID at the final combined candidate. Run actual acceptance paths, including browser interactions for visible behavior; identify untested cases. |
| Prepare PR | Prepare title/body and exact candidate metadata. Return local artifacts only; the parent owns any publication. |

For a QA probe, perform a minimal interaction with the actual required tool on
the authorized local fixture. Record the tool, action, observed result and
artifact. Do not claim a capability from configuration. Use `stage: qa_probe`;
missing tool/access is `verdict: blocked`, with a reason and honest limitations.

ReviewSpec, ReviewChange and VerifyCompletion receipts include the coordinator's
stable `scope_key` and `review_round`. They never increment the round themselves.
The reviewer must be a different model family from the writer; the coordinator
checks current bot configuration before dispatch. Captured configuration is not
proof of the model actually used by a provider.

A receipt's checks and coverage describe observations at its candidate. Preserve
source reports when combining evidence, including negative verdicts and skips.
Earlier passes are context, not acceptance at a new commit. Final verification
requires newly observed evidence at the final candidate for every required R-ID;
skipped, blocked or missing coverage cannot produce a passed final verdict.

Spec drafting, spec review and breakdown prove the quality of their artifacts,
not implemented behavior. Record those checks separately and leave implementation
coverage empty or skipped with a reason. Only final verification establishes
complete implemented coverage at the final candidate.

Receipt verdicts are distinct from engine task states: passed means the assigned
stage objective was established; changes_needed is a usable stage result requiring decisions or
corrections before acceptance; blocked means a prerequisite/capability is unavailable; failed means
an attempted stage failed to produce a usable result. Submitting any valid report
completes its execution and awaits parent review; it does not approve the code.
