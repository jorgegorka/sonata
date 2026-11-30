Run define_spec. Read the existing code and user constraints, then write
`.sonata/specs/<id>.md` using the skill's seven-section template. Use stable R-IDs
and acceptance checks that can actually run. Include unresolved decisions with
concrete recommended defaults. Follow the question/result routing below. Commit the spec on the authorized batch branch. Attach the exact spec
and record its candidate commit. Return the spec for parent/user approval before
implementation. Do not describe drafting the spec as implementation acceptance.

Use the file stem as the spec ID. If a scope/correctness decision remains open,
return changes_needed with the decision and proposed default; do not mark the
spec approved. In a coordinated run, submit that result and end the turn. The
parent obtains the user's answer unless the decision was already delegated,
then schedules the necessary revision. In a direct invocation, use sbot ask and
end the turn, then record the answer before returning the spec for approval.
