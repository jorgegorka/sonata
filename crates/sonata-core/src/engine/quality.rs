//! Opt-in delivery rules. Use the saved definition and engine snapshots throughout.
use super::*;
use crate::{receipts::RecordedReceipt, workflow::gates};
use bridge_proto::receipt::{CheckStatus, Quality, Stage, Surface, Verdict};
use QualityRule::*;

fn stage(rule: QualityRule) -> Stage {
    match rule {
        Plan => Stage::BreakDownSpec,
        Implement | Reproduce | Fix => Stage::ImplementChange,
        Review | Confirm => Stage::ReviewChange,
        Verify => Stage::VerifyCompletion,
        Specify => Stage::DefineSpec,
        ReviewSpec => Stage::ReviewSpec,
    }
}

fn live(q: &Quality, request: &str, writer: bool) -> std::result::Result<(), String> {
    required_surfaces(q, request)?;
    if q.scenarios.is_empty() && q.no_live_reason.is_none() {
        return Err("Supply live scenarios or explain why no behavior is observable in no_live_reason.".into());
    }
    if q.scenarios.iter().any(|s| s.status != CheckStatus::Passed && !(writer && s.status == CheckStatus::Blocked)) {
        return Err("Live verification is incomplete. Report blocked or changes_needed.".into());
    }
    Ok(())
}

impl Engine {
    // A part is asked about its own task, never quoted prerequisite results or the overall goal.
    fn part_scope(&self, run: &WorkflowRun) -> Result<Option<(String, HashSet<String>)>> {
        let Some(opener) = &run.opener_session else { return Ok(None) };
        let Some((plan, _)) = self.store.orchestration_of_session(opener)? else { return Ok(None) };
        let Some(task) = plan.tasks.iter().find(|t| t.workflow_run_id.as_deref() == Some(&run.id)) else {
            return Ok(None);
        };
        let Some(review) = plan.control.as_ref().and_then(|c| c.plan_review.as_ref()) else { return Ok(None) };
        super::orchestration::unchanged("approved specification", &review.specs)?;
        let ids = review
            .assignments
            .iter()
            .filter(|(id, keys)| {
                keys.contains(&task.spec.key)
                    && review
                        .requirements
                        .get(*id)
                        .is_some_and(|sha| review.specs.iter().any(|a| a.sha256.as_ref() == Some(sha)))
            })
            .filter_map(|(id, _)| id.rsplit_once(':').map(|(_, local)| local.to_owned()))
            .collect();
        // The qualified ID itself (for example csv-export:R1) is a reference, not a journey.
        let mut scope =
            format!("{}\n{}\n{}", task.spec.title, task.spec.instructions, task.spec.acceptance_criteria.join("\n"));
        for id in review.requirements.keys() {
            scope = scope.replace(id, "");
        }
        Ok(Some((scope, ids)))
    }

    pub(super) fn quality_gate(
        &self,
        run: &WorkflowRun,
        step: &Step,
        verdict: Option<Verdict>,
        own: Option<&RecordedReceipt>,
    ) -> std::result::Result<(), String> {
        let Some(rule) = step.quality else { return Ok(()) };
        if verdict == Some(Verdict::Blocked) {
            if own.and_then(|r| r.report.quality.as_ref()).is_some_and(|q| !q.findings.is_empty()) {
                return Err("Use blocked for missing evidence only. Report blockers with changes_needed.".into());
            }
            return Ok(());
        }
        if verdict == Some(Verdict::Failed) {
            return Err("Use changes_needed for defects or blocked when proof is unavailable.".into());
        }
        if rule == Plan && own.is_none() {
            let history = self.store.run_visits(&run.id).map_err(|e| e.to_string())?;
            if !gates::pass(run, &history).iter().any(|v| {
                v.verdict == Some(Verdict::ChangesNeeded)
                    && crate::workflow::step(&run.def, &v.step_id).is_some_and(|s| s.quality == Some(Verify))
            }) {
                return Ok(());
            }
        }
        let r = own
            .filter(|r| {
                r.report.version == 3
                    && r.report.stage == stage(rule)
                    && r.report.verdict == verdict.unwrap_or(Verdict::Passed)
            })
            .ok_or_else(|| format!("Submit your own version 3 {:?} receipt, or report blocked.", stage(rule)))?;
        let q = r.report.quality.as_ref().ok_or("Include quality in the receipt.")?;
        let passed = r.report.verdict == Verdict::Passed;
        let stamp = r.stamp.as_ref().filter(|s| s.run_id == run.id).ok_or("Missing workflow stamp.")?;
        let history = self.store.run_visits(&run.id).map_err(|e| e.to_string())?;
        let mut prior = Vec::new();
        for v in gates::pass(run, &history).iter().filter(|v| v.result_message.is_some() && !gates::skipped(v)) {
            let Some(kind) = crate::workflow::step(&run.def, &v.step_id).and_then(|s| s.quality) else { continue };
            if let Some(record) = self.own_receipt(v).map_err(|e| e.to_string())? {
                prior.push((kind, record));
            }
        }
        if rule == Confirm && !q.findings.is_empty() {
            return Err("Use the reproduction check and reason to request a corrected test.".into());
        }
        convergence(rule, q, &prior)?;
        if q.responses.iter().any(|x| x.status == Resolution::Resolved) && rule != ReviewSpec {
            let now = self.run_candidate(&run.id).map_err(|e| e.to_string())?;
            if stamp.candidate != now || now.as_ref().is_none_or(|c| c.dirty) {
                return Err("A resolution needs a verified clean commit.".into());
            }
            if let Some((_, writer)) =
                prior.iter().rev().find(|(k, r)| matches!(k, Implement | Fix) && r.report.verdict == Verdict::Passed)
            {
                if writer.stamp.as_ref().and_then(|s| s.candidate.as_ref()) != now.as_ref() {
                    return Err("Repeat the recheck on the writer's commit.".into());
                }
            }
        }
        if matches!(rule, ReviewSpec | Review | Verify) {
            if verdict == Some(Verdict::ChangesNeeded) && !q.findings.iter().any(|f| f.blocking()) {
                return Err("Identify each critical or major blocker with attached evidence.".into());
            }
            let mut ids = self.part_scope(run).map_err(|e| e.to_string())?.map(|(_, ids)| ids).unwrap_or_default();
            for (_, text) in self.approved_files(run).map_err(|e| e.to_string())? {
                ids.extend(crate::workflow::requirements::requirement_ids(&text)?);
            }
            if rule == ReviewSpec {
                let (_, writer) = prior
                    .iter()
                    .rev()
                    .find(|(k, r)| *k == Specify && r.report.verdict == Verdict::Passed)
                    .ok_or("Missing specification.")?;
                if spec_hash(r)? != spec_hash(writer)? {
                    return Err("Use the submitted specification.".into());
                }
                let reference = &writer.report.specs[0].file;
                if let Some(text) = writer
                    .artifacts
                    .iter()
                    .find(|b| &b.reference == reference)
                    .and_then(|b| super::hub::snapshot(&b.attachment))
                {
                    ids.extend(crate::workflow::requirements::requirement_ids(&text)?);
                }
            }
            for f in &q.findings {
                if f.requirement.as_ref().is_some_and(|id| !ids.contains(id)) {
                    return Err(format!("Finding {} references an unknown requirement.", f.id));
                }
                if f.blocking()
                    && rule == ReviewSpec
                    && matches!(
                        f.basis,
                        bridge_proto::receipt::Basis::Style
                            | bridge_proto::receipt::Basis::PreExisting
                            | bridge_proto::receipt::Basis::Speculation
                    )
                {
                    return Err("An unapproved preference cannot block the specification.".into());
                }
            }
        }
        if passed && matches!(rule, Specify | ReviewSpec) {
            let hash = spec_hash(r)?;
            if rule == ReviewSpec {
                let writer = prior
                    .iter()
                    .rev()
                    .find(|(k, r)| *k == Specify && r.report.verdict == Verdict::Passed)
                    .ok_or("Missing specification.")?;
                if hash != spec_hash(&writer.1)? {
                    return Err("Review the exact writer specification.".into());
                }
            }
        }
        if passed && !matches!(rule, Specify | ReviewSpec | Plan) {
            let now = self.run_candidate(&run.id).map_err(|e| e.to_string())?;
            if stamp.candidate != now || now.as_ref().is_some_and(|c| c.dirty) {
                return Err("Candidate changed or dirty. Repeat verification on a clean commit.".into());
            }
            let defect = run.def.steps.iter().any(|s| s.quality == Some(Reproduce));
            if defect {
                let before = matches!(rule, Reproduce | Confirm);
                let expected = if before { CheckStatus::FailedAsExpected } else { CheckStatus::Passed };
                if q.scenarios.is_empty() || q.scenarios.iter().any(|s| s.status != expected) {
                    return Err(format!("Every reported scenario must be {expected:?} with runtime evidence."));
                }
                required_surfaces(q, &run.request)?;
                for (_, earlier) in prior.iter().filter(|(k, _)| matches!(k, Reproduce | Confirm)) {
                    if let Some(old) = &earlier.report.quality {
                        preserve(old, q)?;
                    }
                }
                if rule != Review {
                    let diagnosis = q
                        .diagnosis
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .ok_or("Record the failure mechanism in quality.diagnosis.")?;
                    let attempts = prior
                        .iter()
                        .filter(|(k, r)| *k == Fix && r.report.verdict == Verdict::Passed)
                        .filter_map(|(_, r)| r.report.quality.as_ref()?.diagnosis.as_deref())
                        .collect::<Vec<_>>();
                    if rule == Fix && repeated(&attempts, diagnosis) {
                        return Err(
                            "Two attempts used this diagnosis. Reproduce again and reconsider the mechanism.".into()
                        );
                    }
                }
            }
            if matches!(rule, Implement | Review | Verify | Fix) {
                let mut scope = self
                    .part_scope(run)
                    .map_err(|e| e.to_string())?
                    .map(|(scope, _)| scope)
                    .unwrap_or_else(|| run.request.clone());
                for (_, spec) in self.approved_files(run).map_err(|e| e.to_string())? {
                    for line in spec.lines().filter(|l| l.starts_with("- **R")) {
                        scope.push('\n');
                        scope.push_str(line);
                    }
                }
                live(q, &scope, matches!(rule, Implement | Fix))?;
                for (_, earlier) in prior.iter().filter(|(k, _)| matches!(k, Implement | Fix | Review | Verify)) {
                    if let Some(old) = &earlier.report.quality {
                        preserve(old, q)?;
                    }
                }
            }
            if matches!(rule, Review | Verify) {
                if let Some((_, writer)) = prior.iter().rev().find(|(kind, _)| matches!(kind, Implement | Fix)) {
                    if writer.stamp.as_ref().and_then(|s| s.candidate.as_ref()) != now.as_ref() {
                        return Err("Writer evidence is stale. Request changes and repeat verification.".into());
                    }
                    let made = writer.report.quality.as_ref().ok_or("Missing writer evidence.")?;
                    for s in &made.scenarios {
                        if now.is_none() && s.status == CheckStatus::Blocked {
                            return Err("Cannot transfer an unverified candidate.".into());
                        }
                        if !q.scenarios.iter().any(|x| {
                            x.id == s.id
                                && x.surface == s.surface
                                && x.expected == s.expected
                                && x.status == CheckStatus::Passed
                        }) {
                            return Err(format!("Repeat scenario {} on this candidate.", s.id));
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

fn preserve(old: &Quality, q: &Quality) -> std::result::Result<(), String> {
    for s in &old.scenarios {
        if !q.scenarios.iter().any(|x| x.id == s.id && x.surface == s.surface && x.expected == s.expected) {
            return Err(format!("Repeat scenario {} with its original surface and expectation.", s.id));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn export_requires_inspection_and_gaps_survive_revisions() {
        let none = Quality { no_live_reason: Some("HTTP OK".into()), ..Default::default() };
        assert!(live(&none, "Export notes as CSV", false).is_err());
        let blocked:Quality=serde_json::from_value(json!({"scenarios":[{"id":"export","surface":"download","status":"blocked","expected":"3 rows","observed":"no browser"}]})).unwrap();
        assert!(preserve(&blocked, &none).is_err());
        assert!(live(&blocked, "Export notes as CSV", true).is_ok());
        assert!(live(&blocked, "Export notes as CSV", false).is_err());
    }
}

fn required_surfaces(q: &Quality, request: &str) -> std::result::Result<(), String> {
    let words = request.to_lowercase();
    let word = |terms: &[&str]| words.split(|c: char| !c.is_alphanumeric()).any(|w| terms.contains(&w));
    let explicit = |terms: &[&str]| terms.iter().any(|term| words.contains(term));
    for (surface, required) in [
        (
            Surface::Browser,
            word(&[
                "browser",
                "screen",
                "page",
                "button",
                "ui",
                "navegador",
                "navigateur",
                "botón",
                "bouton",
                "schaltfläche",
                "pantalla",
                "écran",
                "bildschirm",
            ]) || explicit(&["redirect", "click ", "anklicken"]),
        ),
        (Surface::Api, words.split(|c: char| !c.is_alphanumeric()).any(|w| matches!(w, "api" | "endpoint"))),
        (
            Surface::Download,
            (words.contains("export") && words.contains("csv"))
                || explicit(&["download", "descargar", "télécharger", "herunterladen"]),
        ),
    ] {
        if required && !q.scenarios.iter().any(|s| s.surface == surface) {
            return Err(format!("Record a {surface:?} scenario for the requested journey."));
        }
    }
    Ok(())
}

fn repeated(attempts: &[&str], diagnosis: &str) -> bool {
    attempts.iter().rev().take_while(|d| d.trim().eq_ignore_ascii_case(diagnosis)).count() >= 2
}

#[test]
fn diagnose_again_and_include_download_before_fix() {
    assert!(repeated(&["precision", "precision"], "precision"));
    assert!(!repeated(&["precision", "precision"], "rounding"));
    let api:Quality=serde_json::from_value(json!({"scenarios":[{"id":"price","surface":"api","status":"failed_as_expected","expected":"1.50","observed":"1.5"}]})).unwrap();
    assert!(required_surfaces(&api, "Wrong price in API and CSV export").is_err());
}

fn spec_hash(r: &RecordedReceipt) -> std::result::Result<&str, String> {
    let [spec] = r.report.specs.as_slice() else { return Err("Attach exactly one specification.".into()) };
    let file = &r.artifacts.iter().find(|a| a.reference == spec.file).ok_or("Attach the specification.")?.attachment;
    let text = super::hub::snapshot(file).ok_or("Specification snapshot unavailable.")?;
    if crate::workflow::requirements::requirement_ids(&text)?.is_empty() || text.to_lowercase().contains("[open]") {
        return Err("Include acceptance criteria and resolve [open] questions before approval.".into());
    }
    file.sha256.as_deref().ok_or("Missing specification hash.".into())
}

use bridge_proto::receipt::Resolution;

fn convergence(
    rule: QualityRule,
    q: &Quality,
    history: &[(QualityRule, RecordedReceipt)],
) -> std::result::Result<(), String> {
    let writer = matches!(rule, Implement | Fix | Specify | Plan);
    let relevant = |k: QualityRule| match rule {
        Specify => k == ReviewSpec,
        Implement | Fix => matches!(k, Review | Verify),
        Plan => k == Verify,
        _ => k == rule,
    };
    let mut open = HashMap::new();
    let mut known = HashMap::new();
    for (kind, r) in history {
        if let Some(old) = &r.report.quality {
            for f in &old.findings {
                known.insert(&f.id, (*kind, f));
                if relevant(*kind) && f.blocking() {
                    open.insert(&f.id, f);
                }
            }
            for x in &old.responses {
                if x.status == Resolution::Resolved && relevant(*kind) {
                    open.remove(&x.id);
                }
            }
        }
    }
    for f in &q.findings {
        if let Some((kind, old)) = known.get(&f.id) {
            if *kind != rule
                || old.scenario != f.scenario
                || old.requirement != f.requirement
                || old.blocking() != f.blocking()
            {
                return Err(format!("Finding {} changed identity.", f.id));
            }
        }
    }
    for x in &q.responses {
        let f = open.remove(&x.id).ok_or_else(|| format!("Unknown or closed finding {}.", x.id))?;
        let valid = if writer {
            matches!(x.status, Resolution::Corrected | Resolution::Disagree)
        } else {
            matches!(x.status, Resolution::Resolved | Resolution::Open)
                && f.scenario == x.scenario
                && (x.status == Resolution::Open) == q.findings.iter().any(|new| new.id == x.id && new.blocking())
        };
        if !valid {
            return Err(format!("Respond to {} in your role and recheck the original scenario.", x.id));
        }
    }
    if let Some(id) = open.keys().next() {
        return Err(format!("Missing response to {id}."));
    }
    Ok(())
}

impl Engine {
    pub(super) fn dispute(&self, run: &WorkflowRun, q: &Quality) -> Result<Option<bridge_proto::DecisionRequest>> {
        let mut disputed = q
            .responses
            .iter()
            .filter(|x| x.status == Resolution::Disagree)
            .map(|x| x.id.clone())
            .collect::<HashSet<_>>();
        if disputed.is_empty() {
            return Ok(None);
        }
        for v in gates::pass(run, &self.store.run_visits(&run.id)?).iter().rev().filter(|v| !gates::skipped(v)) {
            let Some(old) = self.own_receipt(v)?.and_then(|r| r.report.quality) else { continue };
            for x in old.responses {
                if x.status == Resolution::Resolved {
                    disputed.remove(&x.id);
                }
                if x.status == Resolution::Disagree && disputed.contains(&x.id) {
                    return Ok(Some(bridge_proto::DecisionRequest {
                        question: format!(
                            "Two disagreements on {}. What should the reviewer check before a fresh verdict?",
                            x.id
                        ),
                        options: vec![],
                    }));
                }
            }
        }
        Ok(None)
    }
}
