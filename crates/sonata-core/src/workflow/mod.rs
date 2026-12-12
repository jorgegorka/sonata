use std::collections::{HashSet, VecDeque};

use crate::model::{
    Arrow, DeliveryRoles, NewWorkflow, PauseReason, RunStatus, Step, Visit, WorkflowDef, WorkflowRun, DONE, START,
    WORKFLOW_FORMAT,
};
use crate::Refusal;
use gates::{Next, Roster};

pub mod gates;
pub mod prompts;
pub mod requirements;
pub mod text;

pub const NAME_MAX: usize = 40;
pub const WHEN_MAX: usize = 300;
pub const STEPS_MAX: usize = 30;
pub const STEP_NAME_MAX: usize = 40;
pub const ARROWS_MAX: usize = 6;
pub const OUTCOME_MAX: usize = 60;
pub const VISIT_CAP: u32 = 3;
pub const REVIEW_ROUNDS_MAX: u32 = 5;

/// `def` with each role step's bot as `roles` chose it, for showing. A role without a bot leaves the step's empty.
pub fn with_role_bots(def: &WorkflowDef, roles: &DeliveryRoles) -> WorkflowDef {
    let mut def = def.clone();
    for s in def.steps.iter_mut().filter(|s| s.kind.is_bot() && s.bot_id.is_empty()) {
        if let Some(id) = s.role.and_then(|role| roles.bot(role)) {
            s.bot_id = id.to_string();
        }
    }
    def
}

/// The rules a workflow is saved, imported, installed and started by. A step that takes its bot from a Delivery role
/// needs no bot of its own. The "different AI company" rules only advise (`gates::company_advice`): no AI company
/// stops a workflow.
pub fn check_workflow(new: &NewWorkflow, roster: &Roster) -> Result<(), Refusal> {
    let def = &new.def;
    check_ids(def)?;
    if new.name.trim().is_empty() {
        return Err(Refusal::WorkflowNameRequired);
    }
    if new.name.chars().count() > NAME_MAX {
        return Err(Refusal::WorkflowNameTooLong { max: NAME_MAX });
    }
    if new.when_to_use.chars().count() > WHEN_MAX {
        return Err(Refusal::WorkflowWhenTooLong { max: WHEN_MAX });
    }
    if def.steps.is_empty() {
        return Err(Refusal::WorkflowNoSteps);
    }
    if def.steps.len() > STEPS_MAX {
        return Err(Refusal::WorkflowTooManySteps { max: STEPS_MAX });
    }
    let mut names: HashSet<String> = HashSet::new();
    for s in &def.steps {
        check_step(def, s, &mut names, roster)?;
    }
    let Some(first) = def.start.as_deref().and_then(|id| step(def, id)) else {
        return Err(Refusal::WorkflowNoStart);
    };
    if !first.kind.is_bot() {
        return Err(Refusal::WorkflowApprovalStart);
    }
    check_reachable(def)
}

fn check_ids(def: &WorkflowDef) -> Result<(), Refusal> {
    if !(1..=WORKFLOW_FORMAT).contains(&def.version) {
        return Err(Refusal::WorkflowBadDefinition);
    }
    let mut seen: HashSet<&str> = HashSet::new();
    for s in &def.steps {
        if s.id.is_empty() || s.id == START || s.id == DONE || !seen.insert(&s.id) {
            return Err(Refusal::WorkflowBadDefinition);
        }
    }
    Ok(())
}

fn check_step(def: &WorkflowDef, s: &Step, names: &mut HashSet<String>, roster: &Roster) -> Result<(), Refusal> {
    let name = s.name.trim();
    if name.is_empty() {
        return Err(Refusal::WorkflowStepNameRequired);
    }
    if name.chars().count() > STEP_NAME_MAX {
        return Err(Refusal::WorkflowStepNameTooLong { step: name.to_string(), max: STEP_NAME_MAX });
    }
    if name.eq_ignore_ascii_case(DONE) {
        return Err(Refusal::WorkflowStepNameReserved);
    }
    if !names.insert(name.to_lowercase()) {
        return Err(Refusal::WorkflowStepNameTaken(name.to_string()));
    }
    let step_name = || name.to_string();
    if let Some(review) = &s.plan_review {
        use crate::model::DeliveryRole;
        if !s.kind.is_bot()
            || !s.automatic_child_review
            || s.role != Some(DeliveryRole::Writer)
            || review.role != DeliveryRole::Reviewer
            || review.instructions.trim().is_empty()
        {
            return Err(Refusal::WorkflowBadDefinition);
        }
        if !(1..=REVIEW_ROUNDS_MAX).contains(&review.max_rounds) {
            return Err(Refusal::WorkflowReviewRounds { step: step_name(), max: REVIEW_ROUNDS_MAX });
        }
    }
    if s.kind.is_bot() && s.role.is_some() && !s.bot_id.is_empty() {
        return Err(Refusal::WorkflowStepRoleAndBot { step: step_name() });
    }
    // A step that takes its bot from a Delivery role has none of its own.
    if s.kind.is_bot() && s.role.is_none() && !roster.contains_key(&s.bot_id) {
        return Err(Refusal::WorkflowStepNoBot { step: step_name() });
    }
    if s.kind.is_bot() && s.instructions.trim().is_empty() {
        return Err(Refusal::WorkflowStepInstructionsRequired { step: step_name() });
    }
    for a in &s.arrows {
        if a.to != DONE && step(def, &a.to).is_none() {
            return Err(Refusal::WorkflowArrowTarget { step: step_name() });
        }
    }
    if s.arrows.len() > 1 {
        let mut seen: HashSet<String> = HashSet::new();
        for a in &s.arrows {
            let outcome = a.outcome.as_deref().map(str::trim).unwrap_or("");
            if outcome.is_empty() {
                return Err(Refusal::WorkflowOutcomeRequired { step: step_name() });
            }
            if outcome.chars().count() > OUTCOME_MAX {
                return Err(Refusal::WorkflowOutcomeTooLong { step: step_name(), max: OUTCOME_MAX });
            }
            if outcome.contains(['\n', '\r']) {
                return Err(Refusal::WorkflowOutcomeLine { step: step_name() });
            }
            if !seen.insert(outcome.to_lowercase()) {
                return Err(Refusal::WorkflowOutcomeTaken { step: step_name(), outcome: outcome.to_string() });
            }
        }
    }
    if s.arrows.len() > ARROWS_MAX {
        return Err(Refusal::WorkflowTooManyArrows { step: step_name(), max: ARROWS_MAX });
    }
    gates::check_step(def, s)
}

fn check_reachable(def: &WorkflowDef) -> Result<(), Refusal> {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut queue: VecDeque<&Step> = VecDeque::new();
    if let Some(first) = def.start.as_deref().and_then(|id| step(def, id)) {
        seen.insert(&first.id);
        queue.push_back(first);
    }
    while let Some(s) = queue.pop_front() {
        for a in &s.arrows {
            if let Some(next) = step(def, &a.to) {
                if seen.insert(&next.id) {
                    queue.push_back(next);
                }
            }
        }
    }
    match def.steps.iter().find(|s| !seen.contains(s.id.as_str())) {
        Some(s) => Err(Refusal::WorkflowUnreachable { step: s.name.trim().to_string() }),
        None => Ok(()),
    }
}

pub fn step<'a>(def: &'a WorkflowDef, id: &str) -> Option<&'a Step> {
    def.steps.iter().find(|s| s.id == id)
}

/// The step a run is at: the one it waits at while paused, the one its open visit is for while it runs.
pub fn run_step<'a>(run: &'a WorkflowRun, visits: &[Visit]) -> Option<&'a Step> {
    let id = match (run.status, &run.pause) {
        (RunStatus::Paused, Some(pause)) => pause.step_id(),
        (RunStatus::Running, _) => visits.iter().rev().find(|v| v.ended_at.is_none())?.step_id.as_str(),
        _ => return None,
    };
    step(&run.def, id)
}

pub fn outcomes(step: &Step) -> Vec<String> {
    if step.arrows.len() < 2 {
        return Vec::new();
    }
    step.arrows.iter().map(|a| a.outcome.as_deref().unwrap_or("").trim().to_string()).collect()
}

pub fn follow<'a>(step: &'a Step, outcome: Option<&str>) -> Result<Option<&'a Arrow>, String> {
    match step.arrows.len() {
        0 => return Ok(None),
        1 => return Ok(step.arrows.first()),
        _ => {}
    }
    let names = outcomes(step);
    let list = names.iter().map(|o| format!("\"{o}\"")).collect::<Vec<_>>().join(", ");
    let name = step.name.trim();
    let Some(given) = outcome.map(str::trim).filter(|o| !o.is_empty()) else {
        return Err(format!("Step \"{name}\" has several outcomes. Add --outcome with one of: {list}."));
    };
    match step.arrows.iter().zip(&names).find(|(_, o)| o.eq_ignore_ascii_case(given)) {
        Some((arrow, _)) => Ok(Some(arrow)),
        None => Err(format!("\"{given}\" is not an outcome of step \"{name}\". Use one of: {list}.")),
    }
}

/// Pipeline check 6: the target an arrow or the user picked. Done finishes; a step past its visits in this
/// pass or without its bot pauses the run.
pub fn decide(run: &WorkflowRun, visits: &[Visit], to: Option<&str>, bot_exists: impl Fn(&str) -> bool) -> Next {
    let Some(to) = to.filter(|to| *to != DONE) else { return Next::Finish };
    let made = gates::pass(run, visits).iter().filter(|v| v.step_id == to).count() as u32;
    if made >= visit_cap(run, to) {
        return Next::Pause(PauseReason::VisitCap { step_id: to.to_string() });
    }
    open(run, visits, to, bot_exists)
}

/// How often a pass may visit `to`: the visit cap, or a review step's rounds when it has more, plus the
/// visits the user allowed. A review step runs its rounds, and those the user allowed it, once each time they
/// start: again for every round of the later loops of its maker. Its maker needs nothing more, as the work comes
/// back to it along loop arrows, which skip the cap.
fn visit_cap(run: &WorkflowRun, to: &str) -> u32 {
    let extra = run.extra_visits.get(to).copied().unwrap_or(0);
    let Some(s) = step(&run.def, to) else { return VISIT_CAP + extra };
    let (rounds, starts) = (s.review.as_ref().map_or(0, |r| r.max_rounds), gates::starts(run, s));
    VISIT_CAP.max(rounds * starts) + extra * starts
}

/// The next visit of `to`, numbered over the whole run, unless its bot is gone.
fn open(run: &WorkflowRun, visits: &[Visit], to: &str, bot_exists: impl Fn(&str) -> bool) -> Next {
    match step(&run.def, to) {
        Some(s) if bot_exists(&s.bot_id) => {
            let n = visits.iter().filter(|v| v.step_id == to).count() as u32 + 1;
            Next::Visit { step_id: to.to_string(), n }
        }
        _ => Next::Pause(PauseReason::BotMissing { step_id: to.to_string() }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        Arrow, DeliveryRole, DeliveryRoles, Evidence, Proof, ReviewLoop, RunStatus, StepKind, VerdictRule, APPROVED,
        CHANGES_REQUESTED,
    };
    use gates::Member;

    fn arrow(to: &str, outcome: Option<&str>) -> Arrow {
        Arrow { to: to.into(), outcome: outcome.map(Into::into) }
    }

    fn st(id: &str, name: &str, bot: &str, arrows: Vec<Arrow>) -> Step {
        Step { instructions: "Do it.".into(), arrows, ..Step::bot(id, name, bot) }
    }

    fn ticket() -> NewWorkflow {
        NewWorkflow {
            name: "Ticket to merge request".into(),
            when_to_use: "A ticket to build.".into(),
            def: WorkflowDef {
                version: WORKFLOW_FORMAT,
                start: Some("plan".into()),
                steps: vec![
                    st("plan", "Plan", "b-plan", vec![arrow("implement", None)]),
                    st("implement", "Implement", "b-feature", vec![arrow("review", None)]),
                    st(
                        "review",
                        "Review",
                        "b-review",
                        vec![arrow("test", Some("approved")), arrow("implement", Some("changes requested"))],
                    ),
                    st(
                        "test",
                        "Test",
                        "b-testing",
                        vec![arrow(DONE, Some("passed")), arrow("implement", Some("failed"))],
                    ),
                ],
                start_pos: None,
                done_pos: None,
            },
        }
    }

    fn review(w: &mut NewWorkflow) -> &mut Step {
        &mut w.def.steps[2]
    }

    /// Plan and Implement run on Anthropic, Review on OpenAI, Test on xAI; @cursor's company is unknown.
    fn roster() -> Roster {
        [
            ("b-plan", Some("anthropic")),
            ("b-feature", Some("anthropic")),
            ("b-review", Some("openai")),
            ("b-testing", Some("xai")),
            ("b", Some("anthropic")),
            ("b-cursor", None),
        ]
        .into_iter()
        .map(|(id, vendor)| (id.to_string(), Member { handle: id.trim_start_matches("b-").to_string(), vendor }))
        .collect()
    }

    fn approval(id: &str, name: &str, arrows: Vec<Arrow>) -> Step {
        Step { kind: StepKind::Approval, arrows, ..Step::bot(id, name, "") }
    }

    /// The ticket with gates: Review checks Implement for up to 3 rounds on another AI company,
    /// and the user approves before Test.
    fn gated(w: &mut NewWorkflow) {
        let review = review(w);
        review.arrows = vec![arrow("approve", Some("passed")), arrow("implement", Some("changes_needed"))];
        review.verdict = Some(VerdictRule::default());
        review.review = Some(ReviewLoop { maker: "implement".into(), max_rounds: 3, lessons: false, scaled: false });
        review.independent_of = vec!["implement".into()];
        w.def.steps.push(approval(
            "approve",
            "Approve",
            vec![arrow("test", Some(APPROVED)), arrow("implement", Some(CHANGES_REQUESTED))],
        ));
    }

    fn approve(w: &mut NewWorkflow) -> &mut Step {
        &mut w.def.steps[4]
    }

    fn unset() -> DeliveryRoles {
        DeliveryRoles::default()
    }

    /// The ticket with gates, where Implement takes the bot that writes the code and Review the one that reviews
    /// it, from the project's Delivery setup.
    fn by_roles(w: &mut NewWorkflow) {
        gated(w);
        let implement = &mut w.def.steps[1];
        (implement.bot_id, implement.role) = (String::new(), Some(DeliveryRole::Writer));
        let review = review(w);
        (review.bot_id, review.role) = (String::new(), Some(DeliveryRole::Reviewer));
    }

    fn roles(writer: &str, reviewer: &str) -> DeliveryRoles {
        DeliveryRoles { writer: Some(writer.into()), reviewer: Some(reviewer.into()), qa: None }
    }

    #[test]
    fn a_role_step_needs_no_bot_and_a_pair_whose_role_has_none_yet_gets_no_advice() {
        let mut w = ticket();
        by_roles(&mut w);
        assert_eq!(check_workflow(&w, &roster()), Ok(()));
        let advice = |roles: &DeliveryRoles| gates::company_advice(&w.def, &roster(), roles);
        assert_eq!(advice(&unset()), [], "no Delivery setup yet");
        let writer_only = DeliveryRoles { writer: Some("b-plan".into()), ..unset() };
        assert_eq!(advice(&writer_only), [], "no bot reviews the code yet");
        assert_eq!(advice(&roles("b-plan", "b-review")), []);
    }

    #[test]
    fn a_pair_with_a_role_step_gets_advice_with_the_bot_chosen_for_the_role() {
        let mut w = ticket();
        by_roles(&mut w);
        let same = |vendor: &str| Refusal::WorkflowSameVendor {
            step: "Review".into(),
            other: "Implement".into(),
            vendor: vendor.into(),
        };
        let advice = |w: &NewWorkflow, roles: DeliveryRoles| gates::company_advice(&w.def, &roster(), &roles);
        assert_eq!(advice(&w, roles("b-plan", "b-feature")), [same("Anthropic")]);
        assert_eq!(
            advice(&w, roles("b-plan", "b-cursor")),
            [Refusal::WorkflowVendorUnknown { step: "Review".into(), bot: "cursor".into() }]
        );
        // Review keeps its own bot, at OpenAI, and Implement takes the writer.
        let mut mixed = ticket();
        gated(&mut mixed);
        let implement = &mut mixed.def.steps[1];
        (implement.bot_id, implement.role) = (String::new(), Some(DeliveryRole::Writer));
        assert_eq!(advice(&mixed, roles("b-plan", "b-plan")), []);
        assert_eq!(advice(&mixed, roles("b-review", "b-plan")), [same("OpenAI")]);
        assert_eq!(check_workflow(&mixed, &roster()), Ok(()), "advice never refuses the workflow");
    }

    #[test]
    fn role_rules_have_their_refusals() {
        type Change = Box<dyn Fn(&mut NewWorkflow)>;
        let cases: Vec<(Change, Refusal)> = vec![
            (
                Box::new(|w| {
                    gated(w);
                    approve(w).role = Some(DeliveryRole::Writer);
                }),
                Refusal::WorkflowBadDefinition,
            ),
            (
                Box::new(|w| review(w).role = Some(DeliveryRole::Reviewer)),
                Refusal::WorkflowStepRoleAndBot { step: "Review".into() },
            ),
        ];
        for (i, (change, expected)) in cases.into_iter().enumerate() {
            let mut w = ticket();
            change(&mut w);
            assert_eq!(check_workflow(&w, &roster()), Err(expected.clone()), "case {i}");
        }
    }

    #[test]
    fn two_steps_of_one_role_that_should_differ_get_advice_whatever_bot_the_role_has() {
        let mut w = ticket();
        by_roles(&mut w);
        review(&mut w).role = Some(DeliveryRole::Writer);
        assert_eq!(check_workflow(&w, &roster()), Ok(()));
        let same_role =
            Refusal::WorkflowSameRole { step: "Review".into(), other: "Implement".into(), role: DeliveryRole::Writer };
        for roles in [unset(), roles("b-plan", "b-review")] {
            assert_eq!(gates::company_advice(&w.def, &roster(), &roles), [same_role.clone()], "{roles:?}");
        }
        let delivery = |roles: &DeliveryRoles| -> Vec<(String, String, Refusal)> {
            let advice = gates::role_company_advice(&w.def, &roster(), roles);
            advice.into_iter().map(|(s, other, advice)| (s.id.clone(), other.id.clone(), advice)).collect()
        };
        assert_eq!(delivery(&unset()), [], "Delivery setup names it once the role has a bot");
        assert_eq!(delivery(&roles("b-plan", "b-review")), [("review".into(), "implement".into(), same_role)]);
    }

    #[test]
    fn every_broken_company_rule_is_advice_and_the_workflow_passes() {
        type Change = Box<dyn Fn(&mut NewWorkflow)>;
        let unknown = |step: &str| Refusal::WorkflowVendorUnknown { step: step.into(), bot: "cursor".into() };
        let same = |other: &str| Refusal::WorkflowSameVendor {
            step: "Review".into(),
            other: other.into(),
            vendor: "Anthropic".into(),
        };
        let cases: Vec<(Change, Vec<Refusal>)> = vec![
            (Box::new(|_| {}), vec![]),
            (Box::new(|w| review(w).bot_id = "b-cursor".into()), vec![unknown("Review")]),
            (Box::new(|w| w.def.steps[1].bot_id = "b-cursor".into()), vec![unknown("Implement")]),
            (Box::new(|w| review(w).bot_id = "b-plan".into()), vec![same("Implement")]),
            (
                Box::new(|w| {
                    review(w).bot_id = "b-plan".into();
                    review(w).independent_of.push("plan".into());
                }),
                vec![same("Implement"), same("Plan")],
            ),
        ];
        for (i, (change, expected)) in cases.into_iter().enumerate() {
            let mut w = ticket();
            gated(&mut w);
            change(&mut w);
            assert_eq!(check_workflow(&w, &roster()), Ok(()), "case {i}");
            assert_eq!(gates::company_advice(&w.def, &roster(), &unset()), expected, "case {i}");
        }
    }

    #[test]
    fn the_ticket_workflow_passes() {
        assert_eq!(check_workflow(&ticket(), &roster()), Ok(()));
    }

    #[test]
    fn the_ticket_with_gates_passes() {
        let mut w = ticket();
        gated(&mut w);
        assert_eq!(check_workflow(&w, &roster()), Ok(()));
        review(&mut w).verdict = None;
        assert_eq!(check_workflow(&w, &roster()), Ok(()), "a review step reports a verdict without saying so");
        w.def.steps[0].verdict = Some(VerdictRule::default());
        assert_eq!(check_workflow(&w, &roster()), Ok(()), "a single unlabeled arrow is the passed arrow");
        w.def.steps[3].verdict = Some(VerdictRule::default());
        w.def.steps[3].arrows[1].outcome = Some(" Failed ".into());
        assert_eq!(check_workflow(&w, &roster()), Ok(()), "verdict words are matched like outcomes");
        w.def.steps[3].verdict = Some(VerdictRule { evidence: Evidence::Receipt, covers_approved: true, proves: None });
        assert_eq!(check_workflow(&w, &roster()), Ok(()), "a receipt shows the approved requirements");
        for proof in [Proof::FailsFirst, Proof::PassesAfter] {
            review(&mut w).verdict =
                Some(VerdictRule { evidence: Evidence::Receipt, covers_approved: false, proves: Some(proof) });
            assert_eq!(check_workflow(&w, &roster()), Ok(()), "a receipt proves a defect: {proof:?}");
        }
    }

    #[test]
    fn both_definition_formats_pass() {
        for version in [1, 2] {
            let mut w = ticket();
            w.def.version = version;
            assert_eq!(check_workflow(&w, &roster()), Ok(()), "version {version}");
        }
    }

    #[test]
    fn each_rule_has_its_refusal() {
        type Change = Box<dyn Fn(&mut NewWorkflow)>;
        let cases: Vec<(Change, Refusal)> = vec![
            (Box::new(|w| w.name = "".into()), Refusal::WorkflowNameRequired),
            (Box::new(|w| w.name = "x".repeat(41)), Refusal::WorkflowNameTooLong { max: 40 }),
            (Box::new(|w| w.when_to_use = "x".repeat(301)), Refusal::WorkflowWhenTooLong { max: 300 }),
            (Box::new(|w| w.def.steps.clear()), Refusal::WorkflowNoSteps),
            (
                Box::new(|w| {
                    for i in 0..27 {
                        w.def.steps.push(st(&format!("x{i}"), &format!("X{i}"), "b", vec![]));
                    }
                }),
                Refusal::WorkflowTooManySteps { max: 30 },
            ),
            (Box::new(|w| w.def.steps[0].name = "".into()), Refusal::WorkflowStepNameRequired),
            (
                Box::new(|w| w.def.steps[0].name = "x".repeat(41)),
                Refusal::WorkflowStepNameTooLong { step: "x".repeat(41), max: 40 },
            ),
            (Box::new(|w| w.def.steps[0].name = "DONE".into()), Refusal::WorkflowStepNameReserved),
            (Box::new(|w| w.def.steps[1].name = "PLAN".into()), Refusal::WorkflowStepNameTaken("PLAN".into())),
            (Box::new(|w| review(w).bot_id = "missing".into()), Refusal::WorkflowStepNoBot { step: "Review".into() }),
            (
                Box::new(|w| review(w).instructions = "  ".into()),
                Refusal::WorkflowStepInstructionsRequired { step: "Review".into() },
            ),
            (Box::new(|w| w.def.start = None), Refusal::WorkflowNoStart),
            (Box::new(|w| w.def.start = Some("nope".into())), Refusal::WorkflowNoStart),
            (
                Box::new(|w| review(w).arrows[0].to = "nope".into()),
                Refusal::WorkflowArrowTarget { step: "Review".into() },
            ),
            (
                Box::new(|w| review(w).arrows[1].outcome = None),
                Refusal::WorkflowOutcomeRequired { step: "Review".into() },
            ),
            (
                Box::new(|w| review(w).arrows[0].outcome = Some("x".repeat(61))),
                Refusal::WorkflowOutcomeTooLong { step: "Review".into(), max: 60 },
            ),
            (
                Box::new(|w| review(w).arrows[0].outcome = Some("a\nb".into())),
                Refusal::WorkflowOutcomeLine { step: "Review".into() },
            ),
            (
                Box::new(|w| {
                    review(w).arrows[0].outcome = Some("Approved".into());
                    review(w).arrows[1].outcome = Some("approved".into());
                }),
                Refusal::WorkflowOutcomeTaken { step: "Review".into(), outcome: "approved".into() },
            ),
            (
                Box::new(|w| {
                    review(w).arrows = (0..7).map(|i| arrow("implement", Some(&format!("o{i}")))).collect();
                }),
                Refusal::WorkflowTooManyArrows { step: "Review".into(), max: 6 },
            ),
            (
                Box::new(|w| w.def.steps.push(st("lonely", "Lonely", "b", vec![]))),
                Refusal::WorkflowUnreachable { step: "Lonely".into() },
            ),
            (Box::new(|w| w.def.version = 0), Refusal::WorkflowBadDefinition),
            (Box::new(|w| w.def.version = 3), Refusal::WorkflowBadDefinition),
            (Box::new(|w| w.def.steps[1].id = "plan".into()), Refusal::WorkflowBadDefinition),
            (Box::new(|w| w.def.steps[1].id = "done".into()), Refusal::WorkflowBadDefinition),
            (Box::new(|w| w.def.steps[1].id = "".into()), Refusal::WorkflowBadDefinition),
            (
                Box::new(|w| {
                    gated(w);
                    w.def.start = Some("approve".into());
                }),
                Refusal::WorkflowApprovalStart,
            ),
            (
                Box::new(|w| {
                    gated(w);
                    approve(w).arrows.pop();
                }),
                Refusal::WorkflowApprovalArrows { step: "Approve".into() },
            ),
            (
                Box::new(|w| {
                    gated(w);
                    approve(w).arrows[0].outcome = Some("ok".into());
                }),
                Refusal::WorkflowApprovalArrows { step: "Approve".into() },
            ),
            (
                Box::new(|w| {
                    gated(w);
                    approve(w).arrows[1].to = DONE.into();
                }),
                Refusal::WorkflowApprovalToDone { step: "Approve".into() },
            ),
            (
                Box::new(|w| {
                    gated(w);
                    approve(w).bot_id = "b-plan".into();
                }),
                Refusal::WorkflowBadDefinition,
            ),
            (
                Box::new(|w| {
                    gated(w);
                    approve(w).verdict = Some(VerdictRule::default());
                }),
                Refusal::WorkflowBadDefinition,
            ),
            (
                Box::new(|w| {
                    gated(w);
                    approve(w).independent_of = vec!["plan".into()];
                }),
                Refusal::WorkflowBadDefinition,
            ),
            (
                Box::new(|w| {
                    gated(w);
                    review(w).arrows[0].outcome = Some("approved".into());
                }),
                Refusal::WorkflowVerdictArrow { step: "Review".into(), outcome: "approved".into() },
            ),
            (
                Box::new(|w| {
                    w.def.steps[0].verdict = Some(VerdictRule::default());
                    w.def.steps[0].arrows[0].outcome = Some("planned".into());
                }),
                Refusal::WorkflowVerdictArrow { step: "Plan".into(), outcome: "planned".into() },
            ),
            (
                Box::new(|w| {
                    gated(w);
                    review(w).review.as_mut().unwrap().maker = "nope".into();
                }),
                Refusal::WorkflowReviewTarget { step: "Review".into() },
            ),
            (
                Box::new(|w| {
                    gated(w);
                    review(w).review.as_mut().unwrap().maker = "review".into();
                }),
                Refusal::WorkflowReviewTarget { step: "Review".into() },
            ),
            (
                Box::new(|w| {
                    gated(w);
                    review(w).review.as_mut().unwrap().maker = "approve".into();
                }),
                Refusal::WorkflowReviewTarget { step: "Review".into() },
            ),
            (
                Box::new(|w| {
                    gated(w);
                    review(w).arrows[1].to = "plan".into();
                }),
                Refusal::WorkflowReviewArrows { step: "Review".into(), maker: "Implement".into() },
            ),
            (
                Box::new(|w| {
                    gated(w);
                    review(w).arrows.remove(0);
                }),
                Refusal::WorkflowReviewArrows { step: "Review".into(), maker: "Implement".into() },
            ),
            (
                Box::new(|w| {
                    gated(w);
                    review(w).review.as_mut().unwrap().max_rounds = 0;
                }),
                Refusal::WorkflowReviewRounds { step: "Review".into(), max: REVIEW_ROUNDS_MAX },
            ),
            (
                Box::new(|w| {
                    gated(w);
                    review(w).review.as_mut().unwrap().max_rounds = REVIEW_ROUNDS_MAX + 1;
                }),
                Refusal::WorkflowReviewRounds { step: "Review".into(), max: 5 },
            ),
            (
                Box::new(|w| {
                    gated(w);
                    review(w).independent_of = vec!["nope".into()];
                }),
                Refusal::WorkflowIndependentTarget { step: "Review".into() },
            ),
            (
                Box::new(|w| {
                    gated(w);
                    review(w).independent_of = vec!["review".into()];
                }),
                Refusal::WorkflowIndependentTarget { step: "Review".into() },
            ),
            (
                Box::new(|w| {
                    gated(w);
                    review(w).independent_of = vec!["approve".into()];
                }),
                Refusal::WorkflowIndependentTarget { step: "Review".into() },
            ),
            (
                Box::new(|w| {
                    gated(w);
                    review(w).verdict =
                        Some(VerdictRule { evidence: Evidence::None, covers_approved: true, proves: None });
                }),
                Refusal::WorkflowCoverageNeedsReceipt { step: "Review".into() },
            ),
            (
                Box::new(|w| {
                    w.def.steps[3].verdict = Some(VerdictRule { covers_approved: true, ..Default::default() })
                }),
                Refusal::WorkflowCoverageNeedsReceipt { step: "Test".into() },
            ),
            // A step that proves a defect holds the receipt against the commits: without one it proves nothing.
            (
                Box::new(|w| {
                    gated(w);
                    review(w).verdict = Some(VerdictRule {
                        evidence: Evidence::None,
                        covers_approved: false,
                        proves: Some(Proof::FailsFirst),
                    });
                }),
                Refusal::WorkflowProofNeedsReceipt { step: "Review".into() },
            ),
            (
                Box::new(|w| {
                    w.def.steps[3].verdict =
                        Some(VerdictRule { proves: Some(Proof::PassesAfter), ..Default::default() })
                }),
                Refusal::WorkflowProofNeedsReceipt { step: "Test".into() },
            ),
        ];
        for (i, (change, expected)) in cases.into_iter().enumerate() {
            let mut w = ticket();
            change(&mut w);
            assert_eq!(check_workflow(&w, &roster()), Err(expected), "case {i}");
        }
    }

    #[test]
    fn follow_picks_the_named_arrow() {
        let w = ticket();
        let review = step(&w.def, "review").unwrap();
        assert_eq!(follow(review, Some(" APPROVED ")).unwrap().unwrap().to, "test");
        let missing = follow(review, None).unwrap_err();
        assert_eq!(
            missing,
            "Step \"Review\" has several outcomes. Add --outcome with one of: \"approved\", \"changes requested\"."
        );
        assert_eq!(
            follow(review, Some("maybe")).unwrap_err(),
            "\"maybe\" is not an outcome of step \"Review\". Use one of: \"approved\", \"changes requested\"."
        );
        let plan = step(&w.def, "plan").unwrap();
        assert_eq!(follow(plan, Some("whatever")).unwrap().unwrap().to, "implement");
        assert_eq!(follow(&st("e", "End", "b", vec![]), None), Ok(None));
        assert_eq!(outcomes(review), vec!["approved", "changes requested"]);
        assert!(outcomes(plan).is_empty());
    }

    fn run_of(w: NewWorkflow) -> WorkflowRun {
        WorkflowRun {
            project_id: "default".into(),
            id: "run".into(),
            workflow_id: None,
            name: w.name,
            def: w.def,
            request: "TASK-1".into(),
            request_files: vec![],
            opener_session: None,
            request_by: None,
            root_session: None,
            status: RunStatus::Running,
            pause: None,
            extra_visits: Default::default(),
            created_at: String::new(),
            ended_at: None,
        }
    }

    fn visits(steps: &[&str]) -> Vec<Visit> {
        let mut n: std::collections::HashMap<&str, u32> = Default::default();
        steps
            .iter()
            .enumerate()
            .map(|(i, step)| {
                let count = n.entry(step).or_default();
                *count += 1;
                Visit {
                    id: format!("v{i}"),
                    run_id: "run".into(),
                    ord: i as i64 + 1,
                    step_id: step.to_string(),
                    n: *count,
                    session_id: None,
                    request_message: format!("m{i}"),
                    result_message: None,
                    outcome: None,
                    verdict: None,
                    reminded: false,
                    started_at: String::new(),
                    ended_at: None,
                }
            })
            .collect()
    }

    fn to_visit(step: &str, n: u32) -> Next {
        Next::Visit { step_id: step.into(), n }
    }

    #[test]
    fn decide_visits_the_target_with_its_next_number() {
        let run = run_of(ticket());
        let so_far = visits(&["plan", "implement", "review"]);
        assert_eq!(decide(&run, &so_far, Some("test"), |_| true), to_visit("test", 1));
        assert_eq!(decide(&run, &so_far, Some("implement"), |_| true), to_visit("implement", 2));
    }

    #[test]
    fn decide_finishes_at_done_or_without_an_arrow() {
        let run = run_of(ticket());
        let so_far = visits(&["plan"]);
        assert_eq!(decide(&run, &so_far, None, |_| true), Next::Finish);
        assert_eq!(decide(&run, &so_far, Some(DONE), |_| false), Next::Finish);
    }

    #[test]
    fn decide_pauses_past_the_cap_unless_another_round_was_allowed() {
        let mut run = run_of(ticket());
        let so_far = visits(&["plan", "implement", "review", "implement", "review", "implement", "review"]);
        let cap = Next::Pause(PauseReason::VisitCap { step_id: "implement".into() });
        assert_eq!(decide(&run, &so_far, Some("implement"), |_| true), cap);
        assert_eq!(decide(&run, &so_far, Some("implement"), |_| false), cap);
        run.extra_visits.insert("implement".into(), 1);
        assert_eq!(decide(&run, &so_far, Some("implement"), |_| true), to_visit("implement", 4));
        assert_eq!(
            decide(&run, &so_far, Some("review"), |_| true),
            Next::Pause(PauseReason::VisitCap { step_id: "review".into() })
        );
    }

    #[test]
    fn decide_pauses_when_the_steps_bot_is_gone() {
        let run = run_of(ticket());
        let so_far = visits(&["plan", "implement", "review"]);
        assert_eq!(
            decide(&run, &so_far, Some("test"), |id| id != "b-testing"),
            Next::Pause(PauseReason::BotMissing { step_id: "test".into() })
        );
    }

    /// Plan → Implement → Review (reviews Implement for `rounds[0]` rounds) → Test (reviews Implement for
    /// `rounds[1]` rounds) → Done, with as many more review steps of Implement as `rounds` has.
    fn loops(rounds: &[u32]) -> WorkflowRun {
        let mut w = ticket();
        let ids: Vec<String> =
            (0..rounds.len()).map(|i| ["review", "test"].get(i).map_or(format!("r{i}"), |id| id.to_string())).collect();
        w.def.steps.truncate(2);
        for (i, (id, max_rounds)) in ids.iter().zip(rounds).enumerate() {
            let next = ids.get(i + 1).map_or(DONE, String::as_str);
            let mut s = st(
                id,
                &id.to_uppercase(),
                "b-review",
                vec![arrow(next, Some("passed")), arrow("implement", Some("changes_needed"))],
            );
            s.review =
                Some(ReviewLoop { maker: "implement".into(), max_rounds: *max_rounds, lessons: false, scaled: false });
            w.def.steps.push(s);
        }
        w.def.steps[1].arrows = vec![arrow(&ids[0], None)];
        run_of(w)
    }

    #[test]
    fn a_single_loops_visit_caps_are_as_before() {
        for rounds in 1..=REVIEW_ROUNDS_MAX {
            for extra in 0..3 {
                let mut run = loops(&[rounds]);
                run.extra_visits.insert("review".into(), extra);
                run.extra_visits.insert("implement".into(), extra);
                assert_eq!(visit_cap(&run, "review"), VISIT_CAP.max(rounds) + extra, "{rounds} rounds, {extra} more");
                assert_eq!(visit_cap(&run, "implement"), VISIT_CAP + extra, "{rounds} rounds, {extra} more");
                assert_eq!(visit_cap(&run, "plan"), VISIT_CAP);
            }
        }
    }

    #[test]
    fn an_earlier_loops_review_step_may_run_its_rounds_in_each_round_of_the_later_loops() {
        let run = loops(&[3, 2]);
        assert_eq!((visit_cap(&run, "review"), visit_cap(&run, "test")), (6, VISIT_CAP));
        assert_eq!(visit_cap(&run, "implement"), VISIT_CAP, "the work comes back to the maker along loop arrows");
        let mut more = run.clone();
        more.extra_visits.insert("test".into(), 1);
        assert_eq!(visit_cap(&more, "review"), 9, "another round of Test is 3 more rounds of Review");
        let mut more = run.clone();
        more.extra_visits.insert("review".into(), 1);
        assert_eq!(visit_cap(&more, "review"), 8, "another round of Review, in each of Test's 2");
        let three = loops(&[2, 3, 2]);
        assert_eq!(
            ["review", "test", "r2"].map(|id| visit_cap(&three, id)),
            [12, 6, VISIT_CAP],
            "each loop restarts every earlier one"
        );
    }
}
