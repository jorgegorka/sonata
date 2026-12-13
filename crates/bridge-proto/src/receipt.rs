//! Agent-reported evidence. The engine separately records submitter and file hashes.
use serde::{Deserialize, Serialize};

/// The receipt version bots are taught. Version 1, which also names the candidate, the review scope and the round,
/// is still accepted.
pub const RECEIPT_VERSION: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    DefineSpec,
    ReviewSpec,
    ReviewPlan,
    BreakDownSpec,
    ImplementChange,
    ReviewChange,
    VerifyCompletion,
    PreparePr,
    DeliverBatch,
    QaProbe,
}
impl Stage {
    pub fn is_review(self) -> bool {
        matches!(self, Self::ReviewSpec | Self::ReviewPlan | Self::ReviewChange | Self::VerifyCompletion)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Passed,
    ChangesNeeded,
    Blocked,
    Failed,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Passed,
    Failed,
    Skipped,
    Blocked,
    /// The check fails, and it already failed before the change: a check only, never a requirement. A passed verdict
    /// may include it. The bot can't know the project's history, so Sonata accepts it only when the project's setup
    /// check recorded the same check failing.
    FailedBefore,
    /// The check fails, and failing is the point: a new test that shows the defect it was written for. A check only,
    /// never a requirement. A passed verdict may include it, and it backs the verdict as a passed check does. Sonata
    /// takes it only at a step that proves a defect (`VerdictRule.proves`), where it holds it against the commits.
    FailedAsExpected,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Candidate {
    pub repository: String,
    pub worktree: String,
    pub branch: String,
    pub base_sha: String,
    pub head_sha: String,
    pub dirty: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpecReference {
    pub id: String,
    pub file: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    pub name: String,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub exit_code: Option<i32>,
    pub status: CheckStatus,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub evidence: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Coverage {
    pub spec_id: String,
    pub requirement_id: String,
    pub status: CheckStatus,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub evidence: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub version: u32,
    pub stage: Stage,
    pub verdict: Verdict,
    /// Required in version 1, optional in version 2.
    #[serde(default)]
    pub candidate: Option<Candidate>,
    pub specs: Vec<SpecReference>,
    /// Version 1 only: in version 2 Sonata records the review scope and round itself.
    #[serde(default)]
    pub scope_key: Option<String>,
    #[serde(default)]
    pub review_round: Option<u8>,
    pub checks: Vec<Check>,
    pub coverage: Vec<Coverage>,
    #[serde(default)]
    pub limitations: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality: Option<Quality>,
}

mod quality;
pub use quality::*;

impl Receipt {
    pub fn validate(&self) -> Result<(), String> {
        if self.stage == Stage::ReviewPlan && (self.version != 2 || self.verdict == Verdict::Failed) {
            return Err("Use a version 2 review_plan receipt with passed, changes_needed or blocked.".into());
        }
        if self.version < 3 && self.quality.is_some() {
            return Err("Quality evidence requires receipt version 3.".into());
        }
        if self.version == 3 {
            if self.candidate.is_some() {
                return Err("Sonata records the candidate.".into());
            }
            if let Some(q) = &self.quality {
                q.validate(self)?;
            }
        }
        match self.version {
            1 => self.validate_v1()?,
            2 | 3 => {
                if self.scope_key.is_some() || self.review_round.is_some() {
                    return Err(
                        "Sonata records the review round. Leave scope_key and review_round out of a version 2 or 3 receipt."
                            .into(),
                    );
                }
                self.candidate.as_ref().map(candidate).transpose()?;
            }
            _ => return Err("Unsupported receipt version.".into()),
        }
        let mut specs = std::collections::HashSet::new();
        for spec in &self.specs {
            if spec.id.trim().is_empty() || spec.file.trim().is_empty() || !specs.insert(&spec.id) {
                return Err("Spec references require distinct nonempty IDs and attached file paths.".into());
            }
        }
        for check in &self.checks {
            if check.name.trim().is_empty() {
                return Err("Checks require a name.".into());
            }
            status(check.status, check.reason.as_deref(), &check.evidence)?;
            if check.status == CheckStatus::FailedBefore
                && (check.command.as_ref().is_none_or(|s| s.trim().is_empty())
                    || check.exit_code.is_none()
                    || check.reason.as_ref().is_none_or(|s| s.trim().is_empty())
                    || !check.evidence.iter().any(|e| !external(e)))
            {
                return Err("A failed_before check needs the command that fails, its exit code, a reason that names \
                            what fails, and an attached file with the output."
                    .into());
            }
            if check.status == CheckStatus::FailedAsExpected
                && (check.command.as_ref().is_none_or(|s| s.trim().is_empty())
                    || check.exit_code.is_none_or(|code| code == 0)
                    || check.reason.as_ref().is_none_or(|s| s.trim().is_empty())
                    || !check.evidence.iter().any(|e| !external(e)))
            {
                return Err("A failed_as_expected check needs the command that runs the test, its nonzero exit code, \
                            a reason that names the defect it shows, and an attached file with the output."
                    .into());
            }
            if check.command.is_some()
                && matches!(check.status, CheckStatus::Passed | CheckStatus::Failed)
                && check.exit_code.is_none()
            {
                return Err("Executed commands require an exit code.".into());
            }
            if check.status == CheckStatus::Passed && check.exit_code.is_some_and(|code| code != 0) {
                return Err("A passing check cannot have a nonzero exit code.".into());
            }
            if check.status == CheckStatus::Failed
                && check.exit_code == Some(0)
                && check.reason.as_ref().is_none_or(|s| s.trim().is_empty())
            {
                return Err("A failed check whose command exited 0 must explain the failure in reason.".into());
            }
        }
        let mut coverage = std::collections::HashSet::new();
        for item in &self.coverage {
            let rid = item.requirement_id.strip_prefix('R').unwrap_or("");
            if !specs.contains(&item.spec_id)
                || rid.is_empty()
                || !rid.chars().next().unwrap().is_ascii_digit()
                || !rid.chars().all(|c| c.is_ascii_alphanumeric())
                || !coverage.insert((&item.spec_id, &item.requirement_id))
            {
                return Err("Coverage requires a referenced spec and a distinct R-number requirement ID.".into());
            }
            if item.status == CheckStatus::FailedBefore {
                return Err(
                    "Requirements are never failed_before: each one passed, failed, was skipped or is blocked.".into(),
                );
            }
            if item.status == CheckStatus::FailedAsExpected {
                return Err("Requirements are never failed_as_expected: each one passed, failed, was skipped or is \
                            blocked."
                    .into());
            }
            status(item.status, item.reason.as_deref(), &item.evidence)?;
        }
        // A failed_before check may stand in a passed verdict: the engine holds it against the setup check. So may a
        // failed_as_expected check: the engine holds it against the step's proof rule and the commits.
        if self.verdict == Verdict::Passed
            && (self.checks.iter().any(|c| matches!(c.status, CheckStatus::Failed | CheckStatus::Blocked))
                || self.coverage.iter().any(|c| matches!(c.status, CheckStatus::Failed | CheckStatus::Blocked)))
        {
            return Err("A passed verdict cannot include failed or blocked checks/coverage.".into());
        }
        // A test that shows the defect, with its output attached, is the evidence a step that proves one passes on.
        let backs = |c: &Check| matches!(c.status, CheckStatus::Passed | CheckStatus::FailedAsExpected);
        if self.verdict == Verdict::Passed
            && !self.checks.iter().any(|c| backs(c) && c.evidence.iter().any(|e| !external(e)))
        {
            return Err("A passed verdict needs at least one passed check backed by an attached local file.".into());
        }
        Ok(())
    }
    /// Version 1's own rules: the candidate, and a review stage's scope and round.
    fn validate_v1(&self) -> Result<(), String> {
        let Some(c) = &self.candidate else {
            return Err("A version 1 receipt needs a candidate. Add it, or send version 2 and leave it out.".into());
        };
        candidate(c)?;
        if self.stage.is_review()
            && (self.scope_key.as_ref().is_none_or(|s| s.trim().is_empty()) || !matches!(self.review_round, Some(1..)))
        {
            return Err("Review receipts require scope_key and review_round from 1.".into());
        }
        if self.review_round.is_some()
            && (!self.stage.is_review() || self.scope_key.as_ref().is_none_or(|s| s.trim().is_empty()))
        {
            return Err("Only review stages may record a review round.".into());
        }
        Ok(())
    }
    pub fn evidence(&self) -> impl Iterator<Item = &str> {
        self.specs
            .iter()
            .map(|s| s.file.as_str())
            .chain(self.quality.iter().flat_map(Quality::evidence))
            .chain(self.checks.iter().flat_map(|c| c.evidence.iter().map(String::as_str)))
            .chain(self.coverage.iter().flat_map(|c| c.evidence.iter().map(String::as_str)))
    }
}
/// HTTP(S) evidence is kept as an unverified external link rather than an attached file.
pub fn external(reference: &str) -> bool {
    reference.starts_with("https://") || reference.starts_with("http://")
}
fn candidate(c: &Candidate) -> Result<(), String> {
    if !std::path::Path::new(&c.repository).is_absolute()
        || !std::path::Path::new(&c.worktree).is_absolute()
        || c.branch.trim().is_empty()
        || !sha(&c.base_sha)
        || !sha(&c.head_sha)
    {
        return Err(
            "Receipt candidate requires absolute repository/worktree paths, a branch and full commit hashes.".into()
        );
    }
    Ok(())
}
fn sha(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|c| c.is_ascii_hexdigit())
}
fn status(status: CheckStatus, reason: Option<&str>, evidence: &[String]) -> Result<(), String> {
    if matches!(status, CheckStatus::Skipped | CheckStatus::Blocked) && reason.is_none_or(|s| s.trim().is_empty()) {
        return Err("Skipped or blocked checks/coverage require a reason.".into());
    }
    if status == CheckStatus::Passed && evidence.is_empty() {
        return Err("Passing checks/coverage require evidence.".into());
    }
    if evidence.iter().any(|s| s.trim().is_empty()) {
        return Err("Evidence references cannot be empty.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

    fn check(status: CheckStatus, evidence: &[&str]) -> Check {
        Check {
            name: "unit tests".into(),
            command: Some("npm test".into()),
            exit_code: Some(if status == CheckStatus::Failed { 1 } else { 0 }),
            status,
            reason: None,
            evidence: evidence.iter().map(|s| s.to_string()).collect(),
        }
    }

    fn candidate() -> Candidate {
        Candidate {
            repository: "/repo".into(),
            worktree: "/repo-wt".into(),
            branch: "feature/notes".into(),
            base_sha: SHA.into(),
            head_sha: SHA.into(),
            dirty: false,
        }
    }

    /// A version 1 receipt: it gives its candidate, and a review stage its scope and round.
    fn receipt(stage: Stage, verdict: Verdict, checks: Vec<Check>) -> Receipt {
        Receipt {
            version: 1,
            stage,
            verdict,
            candidate: Some(candidate()),
            specs: vec![SpecReference { id: "notes".into(), file: "/evidence/notes.md".into() }],
            scope_key: stage.is_review().then(|| "batch:task:notes".into()),
            review_round: stage.is_review().then_some(1),
            checks,
            coverage: vec![],
            limitations: vec![],
            quality: None,
        }
    }

    fn passed() -> Receipt {
        receipt(Stage::ImplementChange, Verdict::Passed, vec![check(CheckStatus::Passed, &["/evidence/test.log"])])
    }

    #[test]
    fn passed_verdict_with_a_locally_evidenced_passing_check_is_valid() {
        assert_eq!(passed().validate(), Ok(()));
    }

    #[test]
    fn passed_verdict_requires_at_least_one_check() {
        let receipt = receipt(Stage::ImplementChange, Verdict::Passed, vec![]);
        assert!(receipt.validate().unwrap_err().contains("passed verdict needs"));
    }

    #[test]
    fn passed_verdict_cannot_rest_only_on_external_links() {
        let receipt = receipt(
            Stage::VerifyCompletion,
            Verdict::Passed,
            vec![check(CheckStatus::Passed, &["https://ci.example.com/run/1"])],
        );
        assert!(receipt.validate().unwrap_err().contains("passed verdict needs"));
    }

    #[test]
    fn passed_verdict_cannot_rest_only_on_skipped_checks() {
        let mut skipped = check(CheckStatus::Skipped, &[]);
        skipped.exit_code = None;
        skipped.reason = Some("No browser available".into());
        let receipt = receipt(Stage::ImplementChange, Verdict::Passed, vec![skipped]);
        assert!(receipt.validate().unwrap_err().contains("passed verdict needs"));
    }

    #[test]
    fn non_passing_verdicts_may_report_without_checks() {
        for verdict in [Verdict::ChangesNeeded, Verdict::Blocked, Verdict::Failed] {
            assert_eq!(receipt(Stage::ReviewChange, verdict, vec![]).validate(), Ok(()), "{verdict:?}");
        }
    }

    #[test]
    fn failed_check_whose_command_exited_zero_must_explain_the_failure() {
        let mut failed = check(CheckStatus::Failed, &["/evidence/test.log"]);
        failed.exit_code = Some(0);
        let unexplained = receipt(Stage::ReviewChange, Verdict::ChangesNeeded, vec![failed.clone()]);
        assert!(unexplained.validate().unwrap_err().contains("exited 0"));
        failed.reason = Some("The command succeeded but listed the wrong notes.".into());
        assert_eq!(receipt(Stage::ReviewChange, Verdict::ChangesNeeded, vec![failed]).validate(), Ok(()));
    }

    #[test]
    fn passing_check_cannot_have_a_nonzero_exit_code() {
        let mut receipt = passed();
        receipt.checks[0].exit_code = Some(2);
        assert!(receipt.validate().is_err());
    }

    #[test]
    fn passed_verdict_cannot_include_failed_checks() {
        let mut receipt = passed();
        receipt.checks.push(check(CheckStatus::Failed, &["/evidence/other.log"]));
        assert!(receipt.validate().is_err());
    }

    #[test]
    fn review_rounds_are_limited_to_review_stages_and_start_at_one() {
        let mut review = receipt(Stage::ReviewChange, Verdict::ChangesNeeded, vec![]);
        for round in [1, 4, 5, u8::MAX] {
            review.review_round = Some(round);
            assert_eq!(review.validate(), Ok(()), "round {round}: the engine counts rounds, not the receipt");
        }
        review.review_round = Some(0);
        assert_eq!(review.validate(), Err("Review receipts require scope_key and review_round from 1.".into()));
        review.review_round = None;
        assert!(review.validate().is_err());
        let mut implement = passed();
        implement.scope_key = Some("batch:task:notes".into());
        implement.review_round = Some(1);
        assert!(implement.validate().is_err());
    }

    /// A version 2 receipt: what the bot knows, with no candidate, scope or round.
    fn v2(stage: Stage, verdict: Verdict, checks: Vec<Check>) -> Receipt {
        Receipt { version: 2, candidate: None, scope_key: None, review_round: None, ..receipt(stage, verdict, checks) }
    }

    fn passed_v2(stage: Stage) -> Receipt {
        v2(stage, Verdict::Passed, vec![check(CheckStatus::Passed, &["/evidence/test.log"])])
    }

    const RECORDS_THE_ROUND: &str =
        "Sonata records the review round. Leave scope_key and review_round out of a version 2 or 3 receipt.";

    #[test]
    fn version_3_is_current_and_older_versions_are_accepted() {
        assert_eq!(RECEIPT_VERSION, 3);
        for version in [0, 4] {
            let receipt = Receipt { version, ..passed() };
            assert_eq!(receipt.validate(), Err("Unsupported receipt version.".into()), "version {version}");
        }
    }

    #[test]
    fn a_version_2_receipt_without_a_candidate_is_valid_at_every_stage() {
        for stage in [Stage::ImplementChange, Stage::ReviewChange, Stage::VerifyCompletion, Stage::QaProbe] {
            assert_eq!(passed_v2(stage).validate(), Ok(()), "{stage:?}");
            assert_eq!(v2(stage, Verdict::ChangesNeeded, vec![]).validate(), Ok(()), "{stage:?}");
        }
    }

    #[test]
    fn a_version_2_receipt_with_a_scope_or_a_round_is_refused() {
        for stage in [Stage::ImplementChange, Stage::ReviewChange] {
            let scoped = Receipt { scope_key: Some("batch:task:notes".into()), ..passed_v2(stage) };
            assert_eq!(scoped.validate(), Err(RECORDS_THE_ROUND.into()), "{stage:?}");
            let rounded = Receipt { review_round: Some(1), ..passed_v2(stage) };
            assert_eq!(rounded.validate(), Err(RECORDS_THE_ROUND.into()), "{stage:?}");
            let both = Receipt { scope_key: Some("s".into()), review_round: Some(2), ..passed_v2(stage) };
            assert_eq!(both.validate(), Err(RECORDS_THE_ROUND.into()), "{stage:?}");
        }
    }

    #[test]
    fn a_version_2_receipt_that_gives_a_candidate_has_it_checked_as_version_1_does() {
        let given = Receipt { candidate: Some(candidate()), ..passed_v2(Stage::ReviewChange) };
        assert_eq!(given.validate(), Ok(()));
        let bad = "Receipt candidate requires absolute repository/worktree paths, a branch and full commit hashes.";
        for broken in [
            Candidate { repository: "repo".into(), ..candidate() },
            Candidate { worktree: "wt".into(), ..candidate() },
            Candidate { branch: " ".into(), ..candidate() },
            Candidate { head_sha: "abc".into(), ..candidate() },
        ] {
            let receipt = Receipt { candidate: Some(broken.clone()), ..passed_v2(Stage::ReviewChange) };
            assert_eq!(receipt.validate(), Err(bad.into()), "{broken:?}");
        }
    }

    #[test]
    fn plan_review_uses_only_v2_and_the_three_review_verdicts() {
        let valid = passed_v2(Stage::ReviewPlan);
        assert!(valid.validate().is_ok());
        assert!(valid.stage.is_review());
        assert_eq!(serde_json::to_string(&valid.stage).unwrap(), r#""review_plan""#);
        assert!(Receipt { stage: Stage::ReviewPlan, ..passed() }.validate().is_err());
        assert!(Receipt { verdict: Verdict::Failed, ..valid }.validate().is_err());
    }

    #[test]
    fn a_version_2_receipt_keeps_the_rules_for_checks_and_verdicts() {
        let unbacked = v2(Stage::ImplementChange, Verdict::Passed, vec![]);
        assert!(unbacked.validate().unwrap_err().contains("passed verdict needs"));
        let mut failed = check(CheckStatus::Failed, &["/evidence/test.log"]);
        failed.exit_code = Some(0);
        let unexplained = v2(Stage::ReviewChange, Verdict::ChangesNeeded, vec![failed]);
        assert!(unexplained.validate().unwrap_err().contains("exited 0"));
        let mut passing = passed_v2(Stage::ImplementChange);
        passing.checks.push(check(CheckStatus::Failed, &["/evidence/other.log"]));
        assert!(passing.validate().is_err());
    }

    #[test]
    fn a_version_1_receipt_still_needs_its_candidate() {
        let missing = Receipt { candidate: None, ..passed() };
        assert_eq!(
            missing.validate(),
            Err("A version 1 receipt needs a candidate. Add it, or send version 2 and leave it out.".into())
        );
    }

    #[test]
    fn a_version_2_receipt_reads_without_a_candidate_and_still_refuses_unknown_fields() {
        let json = serde_json::json!({
            "version": 2, "stage": "qa_probe", "verdict": "blocked", "specs": [],
            "checks": [{"name": "browser", "status": "blocked", "reason": "No browser"}], "coverage": []
        });
        let read: Receipt = serde_json::from_value(json.clone()).unwrap();
        assert_eq!((read.version, read.stage, read.candidate.as_ref()), (2, Stage::QaProbe, None));
        assert_eq!(read.validate(), Ok(()));
        let mut unknown = json;
        unknown["head_sha"] = serde_json::json!("b".repeat(40));
        assert!(serde_json::from_value::<Receipt>(unknown).unwrap_err().to_string().contains("unknown field"));
    }

    const KNOWN: &str = "Fails as before: 'keeps the zero in small cents' (test/price.test.js:17).";

    /// The tests check of a change that leaves a known failing test as it was: it fails, as it did before.
    fn failed_before(reason: Option<&str>, evidence: &[&str]) -> Check {
        Check {
            name: "tests".into(),
            command: Some("npm test".into()),
            exit_code: Some(1),
            status: CheckStatus::FailedBefore,
            reason: reason.map(str::to_string),
            evidence: evidence.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn a_check_that_failed_before_the_change_is_failed_before_on_the_wire() {
        let json = serde_json::json!({"name": "tests", "command": "npm test", "exit_code": 1,
            "status": "failed_before", "reason": KNOWN, "evidence": ["/evidence/tests.log"]});
        let read: Check = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(read, failed_before(Some(KNOWN), &["/evidence/tests.log"]));
        assert_eq!(serde_json::to_value(&read).unwrap(), json);
    }

    #[test]
    fn a_passed_verdict_may_include_a_check_that_failed_before_the_change() {
        for stage in [Stage::ReviewChange, Stage::VerifyCompletion] {
            let mut receipt = passed_v2(stage);
            receipt.checks.push(failed_before(Some(KNOWN), &["/evidence/tests.log"]));
            assert_eq!(receipt.validate(), Ok(()), "{stage:?}");
        }
    }

    #[test]
    fn a_check_that_failed_before_names_what_fails_and_shows_its_output() {
        let needs = "A failed_before check needs the command that fails, its exit code, a reason that names what \
                     fails, and an attached file with the output.";
        let unexplained = [None, Some(" ")].map(|reason| failed_before(reason, &["/evidence/tests.log"]));
        let unshown = [&[][..], &["https://ci.example.com/run/1"][..]].map(|files| failed_before(Some(KNOWN), files));
        let unrun = [
            Check { command: None, ..failed_before(Some(KNOWN), &["/evidence/tests.log"]) },
            Check { exit_code: None, ..failed_before(Some(KNOWN), &["/evidence/tests.log"]) },
        ];
        for broken in unexplained.into_iter().chain(unshown).chain(unrun) {
            for verdict in [Verdict::Passed, Verdict::ChangesNeeded] {
                let mut receipt = passed_v2(Stage::ReviewChange);
                receipt.verdict = verdict;
                receipt.checks.push(broken.clone());
                assert_eq!(receipt.validate(), Err(needs.into()), "{verdict:?} {broken:?}");
            }
        }
    }

    #[test]
    fn a_requirement_is_never_failed_before() {
        let never = "Requirements are never failed_before: each one passed, failed, was skipped or is blocked.";
        for verdict in [Verdict::Passed, Verdict::ChangesNeeded] {
            let mut receipt = passed_v2(Stage::VerifyCompletion);
            receipt.verdict = verdict;
            receipt.coverage.push(Coverage {
                spec_id: "notes".into(),
                requirement_id: "R1".into(),
                status: CheckStatus::FailedBefore,
                reason: Some(KNOWN.into()),
                evidence: vec!["/evidence/tests.log".into()],
            });
            assert_eq!(receipt.validate(), Err(never.into()), "{verdict:?}");
        }
    }

    #[test]
    fn a_passed_verdict_still_cannot_include_a_failed_or_blocked_check() {
        for status in [CheckStatus::Failed, CheckStatus::Blocked] {
            let mut receipt = passed_v2(Stage::ReviewChange);
            receipt.checks.push(failed_before(Some(KNOWN), &["/evidence/tests.log"]));
            let mut other = check(status, &["/evidence/lint.log"]);
            other.reason = Some("The linter fails on the new file.".into());
            receipt.checks.push(other);
            assert_eq!(
                receipt.validate(),
                Err("A passed verdict cannot include failed or blocked checks/coverage.".into()),
                "{status:?}"
            );
        }
    }

    #[test]
    fn a_passed_verdict_cannot_rest_only_on_checks_that_failed_before() {
        let receipt =
            v2(Stage::ReviewChange, Verdict::Passed, vec![failed_before(Some(KNOWN), &["/evidence/tests.log"])]);
        assert!(receipt.validate().unwrap_err().contains("passed verdict needs"));
    }

    const DEFECT: &str = "Fails as reported: 'keeps the zero in small cents' gets 1.5 instead of 1.50.";

    /// The check of a new test that fails because of the defect it was written to show.
    fn failed_as_expected(reason: Option<&str>, evidence: &[&str]) -> Check {
        Check {
            name: "new test".into(),
            command: Some("npm test -- price.test.js".into()),
            exit_code: Some(1),
            status: CheckStatus::FailedAsExpected,
            reason: reason.map(str::to_string),
            evidence: evidence.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn a_check_that_shows_the_defect_is_failed_as_expected_on_the_wire() {
        let json = serde_json::json!({"name": "new test", "command": "npm test -- price.test.js", "exit_code": 1,
            "status": "failed_as_expected", "reason": DEFECT, "evidence": ["/evidence/new-test.log"]});
        let read: Check = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(read, failed_as_expected(Some(DEFECT), &["/evidence/new-test.log"]));
        assert_eq!(serde_json::to_value(&read).unwrap(), json);
    }

    #[test]
    fn a_passed_verdict_may_rest_on_a_check_that_fails_as_expected() {
        let alone = v2(
            Stage::ImplementChange,
            Verdict::Passed,
            vec![failed_as_expected(Some(DEFECT), &["/evidence/new-test.log"])],
        );
        assert_eq!(alone.validate(), Ok(()), "its file backs the passed verdict");
        let mut beside = passed_v2(Stage::ReviewChange);
        beside.checks.push(failed_as_expected(Some(DEFECT), &["/evidence/new-test.log"]));
        assert_eq!(beside.validate(), Ok(()));
    }

    #[test]
    fn a_check_that_fails_as_expected_needs_its_command_a_nonzero_exit_code_a_reason_and_its_output() {
        let needs = "A failed_as_expected check needs the command that runs the test, its nonzero exit code, a reason \
                     that names the defect it shows, and an attached file with the output.";
        let unexplained = [None, Some(" ")].map(|reason| failed_as_expected(reason, &["/evidence/new-test.log"]));
        let unshown =
            [&[][..], &["https://ci.example.com/run/1"][..]].map(|files| failed_as_expected(Some(DEFECT), files));
        let shown = || failed_as_expected(Some(DEFECT), &["/evidence/new-test.log"]);
        let unrun = [
            Check { command: None, ..shown() },
            Check { command: Some("  ".into()), ..shown() },
            Check { exit_code: None, ..shown() },
            Check { exit_code: Some(0), ..shown() },
        ];
        for broken in unexplained.into_iter().chain(unshown).chain(unrun) {
            for verdict in [Verdict::Passed, Verdict::ChangesNeeded] {
                let mut receipt = passed_v2(Stage::ImplementChange);
                receipt.verdict = verdict;
                receipt.checks.push(broken.clone());
                assert_eq!(receipt.validate(), Err(needs.into()), "{verdict:?} {broken:?}");
            }
        }
    }

    #[test]
    fn a_requirement_is_never_failed_as_expected() {
        let never = "Requirements are never failed_as_expected: each one passed, failed, was skipped or is blocked.";
        let mut receipt = passed_v2(Stage::VerifyCompletion);
        receipt.coverage.push(Coverage {
            spec_id: "notes".into(),
            requirement_id: "R1".into(),
            status: CheckStatus::FailedAsExpected,
            reason: Some(DEFECT.into()),
            evidence: vec!["/evidence/new-test.log".into()],
        });
        assert_eq!(receipt.validate(), Err(never.into()));
    }

    #[test]
    fn coverage_requires_a_referenced_spec_and_an_r_number() {
        for (spec, rid) in [("notes", "1"), ("notes", "Rx"), ("notes", "R1-a"), ("other", "R1")] {
            let mut receipt = receipt(Stage::ReviewChange, Verdict::ChangesNeeded, vec![]);
            receipt.coverage.push(Coverage {
                spec_id: spec.into(),
                requirement_id: rid.into(),
                status: CheckStatus::Failed,
                reason: None,
                evidence: vec![],
            });
            assert!(receipt.validate().is_err(), "{spec}:{rid}");
        }
    }
}
