use super::*;
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Surface {
    Browser,
    Api,
    Runtime,
    Download,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    pub id: String,
    pub surface: Surface,
    pub expected: String,
    pub observed: String,
    pub status: CheckStatus,
    #[serde(default)]
    pub journey: String,
    #[serde(default)]
    pub console: String,
    #[serde(default)]
    pub network: String,
    #[serde(default)]
    pub logs: String,
    #[serde(default)]
    pub contents: String,
    #[serde(default)]
    pub evidence: Vec<String>,
}

#[derive(Default, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Quality {
    #[serde(default)]
    pub responses: Vec<Response>,
    #[serde(default)]
    pub findings: Vec<Finding>,
    #[serde(default)]
    pub risk: Option<Risk>,
    #[serde(default)]
    pub question: Option<ProductQuestion>,
    #[serde(default)]
    pub diagnosis: Option<String>,
    #[serde(default)]
    pub scenarios: Vec<Scenario>,
    #[serde(default)]
    pub no_live_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProductQuestion {
    pub owner: String,
    pub question: String,
    pub recommendation: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Risk {
    pub category: RiskCategory,
    pub reason: String,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskCategory {
    Documentation,
    Wording,
    Presentation,
    Mandatory,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Critical,
    Major,
    Suggestion,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Basis {
    Regression,
    Requirement,
    Style,
    PreExisting,
    Speculation,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Finding {
    pub id: String,
    pub severity: Severity,
    pub basis: Basis,
    pub scenario: String,
    #[serde(default)]
    pub requirement: Option<String>,
    pub location: String,
    pub consequence: String,
    pub correction: String,
    pub evidence: Vec<String>,
}
impl Finding {
    pub fn blocking(&self) -> bool {
        self.severity != Severity::Suggestion
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Resolution {
    Corrected,
    Disagree,
    Resolved,
    Open,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Response {
    pub id: String,
    pub status: Resolution,
    pub reason: String,
    #[serde(default)]
    pub scenario: String,
    #[serde(default)]
    pub regressions: String,
    #[serde(default)]
    pub evidence: Vec<String>,
}

fn blank(s: &str) -> bool {
    s.trim().is_empty()
}
fn local(files: &[String]) -> bool {
    files.iter().any(|f| !blank(f) && !external(f))
}

impl Quality {
    pub(super) fn evidence(&self) -> impl Iterator<Item = &str> {
        self.responses.iter().flat_map(|x| x.evidence.iter().map(String::as_str)).chain(
            self.findings
                .iter()
                .flat_map(|f| f.evidence.iter().map(String::as_str))
                .chain(self.scenarios.iter().flat_map(|s| s.evidence.iter().map(String::as_str))),
        )
    }
    pub(super) fn validate(&self, r: &Receipt) -> Result<(), String> {
        let mut answers = HashSet::new();
        for x in &self.responses {
            if !valid_id(&x.id)
                || !answers.insert(&x.id)
                || blank(&x.reason)
                || r.verdict == Verdict::Blocked
                || (matches!(x.status, Resolution::Open | Resolution::Resolved)
                    && (blank(&x.scenario) || blank(&x.regressions) || !local(&x.evidence)))
            {
                return Err("Give one reasoned response per finding. Rechecks require the scenario, regression results and attached proof.".into());
            }
        }
        let mut findings = HashSet::new();
        for f in &self.findings {
            if !matches!(r.stage, Stage::ReviewSpec | Stage::ReviewChange | Stage::VerifyCompletion)
                || !findings.insert(&f.id)
                || !valid_id(&f.id)
                || [&f.scenario, &f.location, &f.consequence, &f.correction].iter().any(|s| blank(s))
                || !local(&f.evidence)
            {
                return Err("Each review finding needs a stable ID, scenario, location, consequence, correction and attached evidence.".into());
            }
            if f.blocking()
                && (r.verdict != Verdict::ChangesNeeded || (f.basis != Basis::Regression && f.requirement.is_none()))
            {
                return Err("A blocker needs a regression or a covered requirement and prevents passing.".into());
            }
        }
        if self.risk.as_ref().is_some_and(|r| blank(&r.reason)) {
            return Err("Explain the risk assessment.".into());
        }
        if let Some(q) = &self.question {
            if r.stage != Stage::DefineSpec
                || r.verdict != Verdict::Blocked
                || [&q.owner, &q.question, &q.recommendation].iter().any(|s| blank(s))
            {
                return Err(
                    "Open questions require a blocked define_spec receipt, owner, question and recommendation.".into(),
                );
            }
        }
        let mut ids = HashSet::new();
        if self.no_live_reason.as_ref().is_some_and(|s| blank(s) || !self.scenarios.is_empty()) {
            return Err("Explain why no live scenario applies only when there are none.".into());
        }
        for s in &self.scenarios {
            if blank(&s.id) || !ids.insert(s.id.trim()) || blank(&s.expected) || blank(&s.observed) {
                return Err("Give every scenario a distinct ID, expected and observed behavior.".into());
            }
            if s.status == CheckStatus::Blocked && (r.verdict != Verdict::Passed || r.stage == Stage::ImplementChange) {
                continue;
            }
            if !local(&s.evidence)
                || blank(&s.journey)
                || blank(&s.logs)
                || (s.surface == Surface::Browser && (blank(&s.console) || blank(&s.network)))
                || (s.surface == Surface::Download && blank(&s.contents))
            {
                return Err(format!("{} needs attached runtime evidence, the journey, logs, browser diagnostics or downloaded contents as applicable.",s.id));
            }
            if r.verdict == Verdict::Passed
                && s.status != CheckStatus::Passed
                && s.status != CheckStatus::FailedAsExpected
            {
                return Err(
                    "Required scenarios must pass, except a documented writer gap or a test-first failure.".into()
                );
            }
        }
        Ok(())
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}
