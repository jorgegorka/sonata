//! Gates: approval steps, verdicts, review loops and independent AI companies.
use std::collections::HashMap;

use bridge_proto::receipt::Verdict;

use super::prompts::Finish;
use super::{decide, step, REVIEW_ROUNDS_MAX};
use crate::model::{
    Arrow, Bot, Evidence, PauseReason, Provider, ReviewLoop, Step, Visit, WorkflowDef, WorkflowRun, APPROVED,
    CHANGES_REQUESTED, DONE,
};
use crate::Refusal;

/// The AI companies Sonata recognizes, with the names the user sees.
const COMPANIES: [(&str, &str); 4] =
    [("anthropic", "Anthropic"), ("openai", "OpenAI"), ("xai", "xAI"), ("google", "Google")];

/// Model name prefixes that give their company away.
const MODEL_PREFIXES: [(&str, &str); 7] = [
    ("claude", "anthropic"),
    ("gpt", "openai"),
    ("o1", "openai"),
    ("o3", "openai"),
    ("o4", "openai"),
    ("grok", "xai"),
    ("gemini", "google"),
];

pub(crate) const VERDICTS: [Verdict; 4] = [Verdict::Passed, Verdict::ChangesNeeded, Verdict::Blocked, Verdict::Failed];

/// The bots a definition may use, keyed by the id its steps hold.
pub type Roster = HashMap<String, Member>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub handle: String,
    pub vendor: Option<&'static str>,
}

impl Member {
    pub fn of(bot: &Bot) -> Member {
        Member { handle: bot.handle.clone(), vendor: vendor(bot.provider, bot.model.as_deref()) }
    }
}

/// The AI company behind a bot, or None when Sonata can't tell. Claude, Codex and Grok bots run
/// their maker's models. Cursor and OpenCode bots are told by their model: `company/model`,
/// `gateway/company/model`, or a model name such as `gpt-5`.
pub fn vendor(provider: Provider, model: Option<&str>) -> Option<&'static str> {
    match provider {
        Provider::Claude => return Some("anthropic"),
        Provider::Codex => return Some("openai"),
        Provider::Grok => return Some("xai"),
        Provider::Cursor | Provider::Opencode => {}
    }
    let model = model?.trim().to_ascii_lowercase();
    let (path, name) = model.rsplit_once('/').unwrap_or(("", &model));
    path.split('/').find_map(company).or_else(|| by_model_name(name))
}

fn company(part: &str) -> Option<&'static str> {
    let part = if part == "x-ai" { "xai" } else { part };
    COMPANIES.iter().map(|(id, _)| *id).find(|id| *id == part)
}

fn by_model_name(name: &str) -> Option<&'static str> {
    MODEL_PREFIXES.iter().find(|(prefix, _)| name.starts_with(prefix)).map(|(_, company)| *company)
}

/// The name the user sees for a company `vendor` returned.
pub fn vendor_name(vendor: &'static str) -> &'static str {
    COMPANIES.iter().find(|(id, _)| *id == vendor).map_or(vendor, |(_, name)| name)
}

/// The word a verdict has on the wire and on a verdict step's arrows.
pub fn verdict_word(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Passed => "passed",
        Verdict::ChangesNeeded => "changes_needed",
        Verdict::Blocked => "blocked",
        Verdict::Failed => "failed",
    }
}

/// The verdict a stored word names; None for any other word.
pub fn verdict_of(word: &str) -> Option<Verdict> {
    VERDICTS.into_iter().find(|v| verdict_word(*v) == word)
}

fn label(arrow: &Arrow) -> &str {
    arrow.outcome.as_deref().unwrap_or("").trim()
}

fn labeled(arrow: &Arrow, word: &str) -> bool {
    label(arrow).eq_ignore_ascii_case(word)
}

/// Where a verdict step goes on `verdict`: the arrow labeled with it, else the single unlabeled
/// arrow on passed, else Done on passed when the step has no arrows. None: the run stops for the user.
pub fn follow_verdict(step: &Step, verdict: Verdict) -> Option<&str> {
    if let Some(arrow) = step.arrows.iter().find(|a| labeled(a, verdict_word(verdict))) {
        return Some(&arrow.to);
    }
    match &step.arrows[..] {
        _ if verdict != Verdict::Passed => None,
        [] => Some(DONE),
        [only] if label(only).is_empty() => Some(&only.to),
        _ => None,
    }
}

/// What a step's result reports once the submission checks accepted it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StepReport {
    /// The arrow a step without a verdict picked, as the bot wrote it.
    pub outcome: Option<String>,
    pub verdict: Option<Verdict>,
}

/// Where the pipeline of `next` starts.
#[derive(Debug, Clone, Copy)]
pub enum Gate<'a> {
    /// A visit of `step` closed with `report`: every check runs.
    Result { step: &'a Step, report: &'a StepReport },
    /// A user's action chose the step to go to: only the target check runs.
    Target(&'a str),
}

/// What the run does next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Next {
    Visit { step_id: String, n: u32 },
    Pause(PauseReason),
    Finish,
}

/// The pipeline that moves a run on, check by check; each check passes or stops the run:
/// 1. decision: the report asks the user a question (added with decisions);
/// 2. verdict: the step reports a verdict that has no arrow;
/// 3. arrow: the verdict's arrow, or the outcome's for a step without a verdict;
/// 4. rounds: a review loop has used its rounds (added with review loops);
/// 5. freshness: the result changes an approved file (added with approvals);
/// 6. target: `decide`, which approvals and independence of AI companies join later.
pub fn next(run: &WorkflowRun, visits: &[Visit], roster: &Roster, from: Gate) -> Next {
    let to = match from {
        Gate::Result { step, report } => match arrow(step, report) {
            Ok(to) => to,
            Err(reason) => return Next::Pause(reason),
        },
        Gate::Target(to) => Some(to),
    };
    decide(run, visits, to, |id| roster.contains_key(id))
}

/// Checks 2 and 3: where `report` leads from `step`; None is Done.
fn arrow<'a>(step: &'a Step, report: &StepReport) -> Result<Option<&'a str>, PauseReason> {
    let no_result = || PauseReason::NoResult { step_id: step.id.clone() };
    if !reports_verdict(step) {
        let arrow = super::follow(step, report.outcome.as_deref()).map_err(|_| no_result())?;
        return Ok(arrow.map(|a| a.to.as_str()));
    }
    let verdict = report.verdict.ok_or_else(no_result)?;
    match follow_verdict(step, verdict) {
        Some(to) => Ok(Some(to)),
        None => Err(PauseReason::Verdict { step_id: step.id.clone(), verdict }),
    }
}

/// The submission checks a step's result passes before the run can hold or route it. `flag` is the
/// verdict the bot sent with `--verdict`; `receipt` is the verdict of the step's own receipt in this
/// submission. Err is the English refusal the bot fixes in its turn.
pub fn report(
    step: &Step,
    outcome: Option<String>,
    flag: Option<Verdict>,
    receipt: Option<Verdict>,
) -> Result<StepReport, String> {
    let name = step.name.trim();
    if !reports_verdict(step) {
        if flag.is_some() {
            let finish = super::prompts::finish_line(&super::outcomes(step));
            return Err(format!("Step \"{name}\" does not report a verdict. {finish}"));
        }
        super::follow(step, outcome.as_deref())?;
        return Ok(StepReport { outcome, verdict: None });
    }
    if outcome.is_some() {
        return Err(format!(
            "Step \"{name}\" reports a verdict, not an outcome. Use --verdict passed, changes_needed, blocked or failed."
        ));
    }
    if let (Some(flag), Some(receipt)) = (flag, receipt) {
        if flag != receipt {
            let (flag, receipt) = (verdict_word(flag), verdict_word(receipt));
            return Err(format!("--verdict {flag} differs from the receipt's verdict {receipt}. Send one verdict."));
        }
    }
    let Some(verdict) = receipt.or(flag) else {
        return Err(format!(
            "Step \"{name}\" needs a verdict. Add --verdict with one of: passed, changes_needed, blocked, failed."
        ));
    };
    if evidence(step) == Evidence::Receipt && receipt.is_none() && follow_verdict(step, verdict).is_some() {
        return Err(format!(
            "Step \"{name}\" moves on only with an evidence receipt. Attach it with --receipt <file> and its --file \
             attachments; its verdict is the step's verdict."
        ));
    }
    Ok(StepReport { outcome: None, verdict: Some(verdict) })
}

/// The outcome a visit of `step` records for `report`: the verdict word when a labeled arrow takes the
/// verdict, else the label of the arrow a step with several arrows takes. Err: the outcome names no arrow.
pub fn visit_outcome(step: &Step, report: &StepReport) -> Result<Option<String>, String> {
    if reports_verdict(step) {
        let word = report.verdict.map(verdict_word).filter(|word| step.arrows.iter().any(|a| labeled(a, word)));
        return Ok(word.map(str::to_string));
    }
    let arrow = super::follow(step, report.outcome.as_deref())?;
    Ok(arrow.filter(|_| step.arrows.len() > 1).and_then(|a| a.outcome.as_deref()).map(|o| o.trim().to_string()))
}

/// How a visit of `step` is finished, for its prompts: what each verdict does, or its outcomes.
pub fn finish(def: &WorkflowDef, step: &Step) -> Finish {
    if !reports_verdict(step) {
        return Finish::Outcomes(super::outcomes(step));
    }
    let name = |to: &str| (to != DONE).then(|| super::step(def, to).map_or_else(|| to.to_string(), name_of));
    let arrows = VERDICTS.into_iter().filter_map(|v| follow_verdict(step, v).map(|to| (v, name(to)))).collect();
    Finish::Verdict { arrows, evidence: evidence(step) }
}

fn evidence(step: &Step) -> Evidence {
    step.verdict.as_ref().map(|rule| rule.evidence).unwrap_or_default()
}

/// A step reports a verdict when it says so or reviews another step.
pub fn reports_verdict(step: &Step) -> bool {
    step.verdict.is_some() || step.review.is_some()
}

/// The oldest definition format that holds `def`: 2 once a step has a gate, else 1, so
/// workflows without gates stay readable by Sonata versions that predate them.
pub fn required_format(def: &WorkflowDef) -> u32 {
    if def.steps.iter().any(|s| !s.kind.is_bot() || bot_gates(s)) {
        2
    } else {
        1
    }
}

fn bot_gates(s: &Step) -> bool {
    s.verdict.is_some() || s.review.is_some() || !s.independent_of.is_empty()
}

fn name_of(s: &Step) -> String {
    s.name.trim().to_string()
}

/// The gate rules of one step, after its common checks.
pub(super) fn check_step(def: &WorkflowDef, s: &Step) -> Result<(), Refusal> {
    if !s.kind.is_bot() {
        return check_approval(s);
    }
    if s.verdict.is_some() || s.review.is_some() {
        check_verdict_arrows(s)?;
    }
    if let Some(review) = &s.review {
        check_review(def, s, review)?;
    }
    if s.independent_of.iter().any(|id| other_bot_step(def, s, id).is_none()) {
        return Err(Refusal::WorkflowIndependentTarget { step: name_of(s) });
    }
    Ok(())
}

fn check_approval(s: &Step) -> Result<(), Refusal> {
    if !s.bot_id.is_empty() || bot_gates(s) {
        return Err(Refusal::WorkflowBadDefinition);
    }
    let to = |word| s.arrows.iter().find(|a| labeled(a, word)).map(|a| a.to.as_str());
    match (s.arrows.len(), to(APPROVED), to(CHANGES_REQUESTED)) {
        (2, Some(_), Some(DONE)) => Err(Refusal::WorkflowApprovalToDone { step: name_of(s) }),
        (2, Some(_), Some(_)) => Ok(()),
        _ => Err(Refusal::WorkflowApprovalArrows { step: name_of(s) }),
    }
}

fn check_verdict_arrows(s: &Step) -> Result<(), Refusal> {
    if let [only] = &s.arrows[..] {
        if label(only).is_empty() {
            return Ok(());
        }
    }
    let is_verdict = |o: &&str| VERDICTS.iter().any(|v| verdict_word(*v).eq_ignore_ascii_case(o));
    match s.arrows.iter().map(label).find(|o| !is_verdict(o)) {
        Some(outcome) => Err(Refusal::WorkflowVerdictArrow { step: name_of(s), outcome: outcome.to_string() }),
        None => Ok(()),
    }
}

fn check_review(def: &WorkflowDef, s: &Step, review: &ReviewLoop) -> Result<(), Refusal> {
    let Some(maker) = other_bot_step(def, s, &review.maker) else {
        return Err(Refusal::WorkflowReviewTarget { step: name_of(s) });
    };
    if follow_verdict(s, Verdict::Passed).is_none()
        || follow_verdict(s, Verdict::ChangesNeeded) != Some(maker.id.as_str())
    {
        return Err(Refusal::WorkflowReviewArrows { step: name_of(s), maker: name_of(maker) });
    }
    if !(1..=REVIEW_ROUNDS_MAX).contains(&review.max_rounds) {
        return Err(Refusal::WorkflowReviewRounds { step: name_of(s), max: REVIEW_ROUNDS_MAX });
    }
    Ok(())
}

/// The bot step `id` names, unless it is `s` itself.
fn other_bot_step<'a>(def: &'a WorkflowDef, s: &Step, id: &str) -> Option<&'a Step> {
    step(def, id).filter(|other| other.id != s.id && other.kind.is_bot())
}

/// Each step's bot comes from a known AI company other than that of every step it must differ from.
pub(super) fn check_independence(def: &WorkflowDef, roster: &Roster) -> Result<(), Refusal> {
    for s in &def.steps {
        for other in s.independent_of.iter().filter_map(|id| step(def, id)) {
            let vendor = known_vendor(s, roster)?;
            if known_vendor(other, roster)? == vendor {
                let vendor = vendor_name(vendor).to_string();
                return Err(Refusal::WorkflowSameVendor { step: name_of(s), other: name_of(other), vendor });
            }
        }
    }
    Ok(())
}

fn known_vendor(s: &Step, roster: &Roster) -> Result<&'static str, Refusal> {
    let member = roster.get(&s.bot_id);
    member.and_then(|m| m.vendor).ok_or_else(|| Refusal::WorkflowVendorUnknown {
        step: name_of(s),
        bot: member.map_or_else(String::new, |m| m.handle.clone()),
    })
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;
    use crate::model::{StepKind, VerdictRule, WORKFLOW_FORMAT};

    #[derive(Deserialize)]
    struct Case {
        provider: Provider,
        model: Option<String>,
        vendor: Option<String>,
    }

    #[test]
    fn vendor_matches_the_shared_fixture() {
        let cases: Vec<Case> = serde_json::from_str(include_str!("../../tests/fixtures/vendors.json")).unwrap();
        for case in cases {
            assert_eq!(
                vendor(case.provider, case.model.as_deref()),
                case.vendor.as_deref(),
                "{} {:?}",
                case.provider.as_str(),
                case.model
            );
        }
    }

    #[test]
    fn a_member_carries_its_bots_handle_and_company() {
        let bot = crate::model::test_bot("Find things.", None);
        assert_eq!(Member::of(&bot), Member { handle: "researcher".into(), vendor: Some("anthropic") });
    }

    #[test]
    fn verdict_words_are_the_wire_words() {
        for v in VERDICTS {
            assert_eq!(serde_json::to_value(v).unwrap(), verdict_word(v));
        }
    }

    #[test]
    fn a_stored_word_reads_back_as_its_verdict() {
        for v in VERDICTS {
            assert_eq!(verdict_of(verdict_word(v)), Some(v));
        }
        assert_eq!(verdict_of("approved"), None);
    }

    fn arrow(to: &str, outcome: Option<&str>) -> Arrow {
        Arrow { to: to.into(), outcome: outcome.map(Into::into) }
    }

    fn with_arrows(arrows: Vec<Arrow>) -> Step {
        Step { verdict: Some(VerdictRule::default()), arrows, ..Step::bot("review", "Review", "b") }
    }

    #[test]
    fn a_verdict_follows_its_arrow_and_nothing_else() {
        let review = with_arrows(vec![arrow("approve", Some(" Passed ")), arrow("write", Some("changes_needed"))]);
        assert_eq!(follow_verdict(&review, Verdict::Passed), Some("approve"));
        assert_eq!(follow_verdict(&review, Verdict::ChangesNeeded), Some("write"));
        assert_eq!(follow_verdict(&review, Verdict::Blocked), None);
        assert_eq!(follow_verdict(&review, Verdict::Failed), None);
        let blocked = with_arrows(vec![arrow("write", Some("blocked"))]);
        assert_eq!(follow_verdict(&blocked, Verdict::Blocked), Some("write"));
        assert_eq!(follow_verdict(&blocked, Verdict::Passed), None, "a labeled arrow is not the passed arrow");
    }

    #[test]
    fn a_single_unlabeled_arrow_is_the_passed_arrow() {
        let one = with_arrows(vec![arrow("next", None)]);
        assert_eq!(follow_verdict(&one, Verdict::Passed), Some("next"));
        assert_eq!(follow_verdict(&with_arrows(vec![arrow("next", Some(" "))]), Verdict::Passed), Some("next"));
        for v in [Verdict::ChangesNeeded, Verdict::Blocked, Verdict::Failed] {
            assert_eq!(follow_verdict(&one, v), None);
        }
    }

    #[test]
    fn without_arrows_only_passed_finishes() {
        let last = with_arrows(vec![]);
        assert_eq!(follow_verdict(&last, Verdict::Passed), Some(DONE));
        for v in [Verdict::ChangesNeeded, Verdict::Blocked, Verdict::Failed] {
            assert_eq!(follow_verdict(&last, v), None);
        }
    }

    fn def(steps: Vec<Step>) -> WorkflowDef {
        WorkflowDef { version: WORKFLOW_FORMAT, start: Some("write".into()), steps, start_pos: None, done_pos: None }
    }

    #[test]
    fn only_a_definition_with_gates_needs_format_2() {
        let plain = Step { automatic_child_review: true, ..Step::bot("write", "Write", "b") };
        assert_eq!(required_format(&def(vec![plain.clone()])), 1);
        let gates = [
            Step { kind: StepKind::Approval, ..Step::bot("approve", "Approve", "") },
            Step { verdict: Some(VerdictRule::default()), ..Step::bot("review", "Review", "b") },
            Step {
                review: Some(ReviewLoop { maker: "write".into(), max_rounds: 3 }),
                ..Step::bot("review", "Review", "b")
            },
            Step { independent_of: vec!["write".into()], ..Step::bot("review", "Review", "b") },
        ];
        for gate in gates {
            assert_eq!(required_format(&def(vec![plain.clone(), gate.clone()])), 2, "{gate:?}");
        }
    }

    /// Write → Review (a verdict: passed → Ship, changes_needed → Write) → Ship → Done,
    /// and Last, a verdict step without arrows.
    fn gated_run() -> WorkflowRun {
        let write = Step { arrows: vec![arrow("review", None)], ..Step::bot("write", "Write", "b-write") };
        let review = with_arrows(vec![arrow("ship", Some("passed")), arrow("write", Some("changes_needed"))]);
        let ship = Step { arrows: vec![arrow("last", None)], ..Step::bot("ship", "Ship", "b-ship") };
        let last = Step { verdict: Some(VerdictRule::default()), ..Step::bot("last", "Last", "b-ship") };
        let review = Step { bot_id: "b-review".into(), ..review };
        WorkflowRun {
            project_id: "default".into(),
            id: "run".into(),
            workflow_id: None,
            name: "Flow".into(),
            def: def(vec![write, review, ship, last]),
            request: "Go.".into(),
            request_files: vec![],
            opener_session: None,
            root_session: None,
            status: crate::model::RunStatus::Running,
            pause: None,
            extra_visits: Default::default(),
            created_at: String::new(),
            ended_at: None,
        }
    }

    fn roster_of(bots: &[&str]) -> Roster {
        bots.iter().map(|id| (id.to_string(), Member { handle: id.to_string(), vendor: Some("anthropic") })).collect()
    }

    fn visits_of(steps: &[&str]) -> Vec<Visit> {
        steps
            .iter()
            .enumerate()
            .map(|(i, step)| Visit {
                id: format!("v{i}"),
                run_id: "run".into(),
                ord: i as i64 + 1,
                step_id: step.to_string(),
                n: steps[..=i].iter().filter(|s| *s == step).count() as u32,
                session_id: None,
                request_message: format!("m{i}"),
                result_message: None,
                outcome: None,
                verdict: None,
                reminded: false,
                started_at: String::new(),
                ended_at: None,
            })
            .collect()
    }

    fn after(run: &WorkflowRun, step_id: &str, report: StepReport, visits: &[&str], bots: &[&str]) -> Next {
        let step = step(&run.def, step_id).unwrap();
        next(run, &visits_of(visits), &roster_of(bots), Gate::Result { step, report: &report })
    }

    fn verdict(v: Verdict) -> StepReport {
        StepReport { outcome: None, verdict: Some(v) }
    }

    const ALL: [&str; 3] = ["b-write", "b-review", "b-ship"];

    fn visit(step: &str, n: u32) -> Next {
        Next::Visit { step_id: step.into(), n }
    }

    #[test]
    fn a_verdict_with_an_arrow_follows_it() {
        let run = gated_run();
        let so_far = ["write", "review"];
        assert_eq!(after(&run, "review", verdict(Verdict::Passed), &so_far, &ALL), visit("ship", 1));
        assert_eq!(after(&run, "review", verdict(Verdict::ChangesNeeded), &so_far, &ALL), visit("write", 2));
    }

    #[test]
    fn a_verdict_without_an_arrow_pauses_for_the_user() {
        let run = gated_run();
        for v in [Verdict::Blocked, Verdict::Failed] {
            assert_eq!(
                after(&run, "review", verdict(v), &["write", "review"], &ALL),
                Next::Pause(PauseReason::Verdict { step_id: "review".into(), verdict: v })
            );
        }
        let last = ["write", "review", "ship", "last"];
        assert_eq!(
            after(&run, "last", verdict(Verdict::ChangesNeeded), &last, &ALL),
            Next::Pause(PauseReason::Verdict { step_id: "last".into(), verdict: Verdict::ChangesNeeded })
        );
    }

    #[test]
    fn a_single_unlabeled_arrow_takes_passed_only() {
        let mut run = gated_run();
        run.def.steps[0].verdict = Some(VerdictRule::default());
        assert_eq!(after(&run, "write", verdict(Verdict::Passed), &["write"], &ALL), visit("review", 1));
        assert_eq!(
            after(&run, "write", verdict(Verdict::Blocked), &["write"], &ALL),
            Next::Pause(PauseReason::Verdict { step_id: "write".into(), verdict: Verdict::Blocked })
        );
    }

    #[test]
    fn passed_without_arrows_finishes() {
        let run = gated_run();
        assert_eq!(
            after(&run, "last", verdict(Verdict::Passed), &["write", "review", "ship", "last"], &[]),
            Next::Finish
        );
    }

    #[test]
    fn a_step_without_a_verdict_follows_its_outcome_as_before() {
        let mut run = gated_run();
        run.def.steps[1].verdict = None;
        let picked = |outcome: &str| StepReport { outcome: Some(outcome.into()), verdict: None };
        assert_eq!(after(&run, "review", picked(" Passed "), &["write", "review"], &ALL), visit("ship", 1));
        assert_eq!(after(&run, "write", StepReport::default(), &["write"], &ALL), visit("review", 1));
    }

    #[test]
    fn a_verdict_step_without_a_verdict_waits_for_its_result() {
        let run = gated_run();
        assert_eq!(
            after(&run, "review", StepReport::default(), &["write", "review"], &ALL),
            Next::Pause(PauseReason::NoResult { step_id: "review".into() })
        );
    }

    #[test]
    fn the_target_pauses_without_its_bot_or_past_its_visits() {
        let run = gated_run();
        assert_eq!(
            after(&run, "review", verdict(Verdict::Passed), &["write", "review"], &["b-write", "b-review"]),
            Next::Pause(PauseReason::BotMissing { step_id: "ship".into() })
        );
        let thrice = ["write", "review", "write", "review", "write", "review"];
        assert_eq!(
            after(&run, "review", verdict(Verdict::ChangesNeeded), &thrice, &ALL),
            Next::Pause(PauseReason::VisitCap { step_id: "write".into() })
        );
    }

    fn evidenced(arrows: Vec<Arrow>) -> Step {
        Step { verdict: Some(VerdictRule { evidence: Evidence::Receipt }), ..with_arrows(arrows) }
    }

    fn passed_or_back() -> Vec<Arrow> {
        vec![arrow("ship", Some("passed")), arrow("write", Some("changes_needed"))]
    }

    #[test]
    fn a_verdict_step_reports_a_verdict_and_no_outcome() {
        let review = with_arrows(passed_or_back());
        assert_eq!(
            report(&review, Some("passed".into()), None, None),
            Err("Step \"Review\" reports a verdict, not an outcome. Use --verdict passed, changes_needed, blocked or \
                 failed."
                .into())
        );
        let needs =
            "Step \"Review\" needs a verdict. Add --verdict with one of: passed, changes_needed, blocked, failed.";
        assert_eq!(report(&review, None, None, None), Err(needs.into()));
        let reviewing =
            Step { verdict: None, review: Some(ReviewLoop { maker: "write".into(), max_rounds: 2 }), ..review.clone() };
        assert_eq!(report(&reviewing, None, None, None), Err(needs.into()), "a review step reports a verdict");
        for v in VERDICTS {
            assert_eq!(
                report(&review, None, Some(v), None),
                Ok(verdict(v)),
                "a verdict without an arrow is reported too"
            );
            assert_eq!(report(&review, None, None, Some(v)), Ok(verdict(v)), "the receipt's verdict is the step's");
        }
    }

    #[test]
    fn a_flag_and_a_receipt_send_one_verdict() {
        let review = with_arrows(passed_or_back());
        assert_eq!(
            report(&review, None, Some(Verdict::ChangesNeeded), Some(Verdict::Passed)),
            Err("--verdict changes_needed differs from the receipt's verdict passed. Send one verdict.".into())
        );
        assert_eq!(report(&review, None, Some(Verdict::Passed), Some(Verdict::Passed)), Ok(verdict(Verdict::Passed)));
    }

    #[test]
    fn an_evidence_step_moves_on_only_with_its_receipt() {
        let implement = evidenced(passed_or_back());
        let missing =
            "Step \"Review\" moves on only with an evidence receipt. Attach it with --receipt <file> and its \
                       --file attachments; its verdict is the step's verdict.";
        for v in [Verdict::Passed, Verdict::ChangesNeeded] {
            assert_eq!(report(&implement, None, Some(v), None), Err(missing.into()), "{v:?} has an arrow");
            assert_eq!(report(&implement, None, None, Some(v)), Ok(verdict(v)));
        }
        for v in [Verdict::Blocked, Verdict::Failed] {
            assert_eq!(
                report(&implement, None, Some(v), None),
                Ok(verdict(v)),
                "{v:?} stops the run without a receipt"
            );
        }
    }

    #[test]
    fn a_step_without_a_verdict_checks_its_outcome_as_before_and_refuses_a_verdict() {
        let mut plan = Step::bot("plan", "Plan", "b");
        plan.arrows = vec![arrow("write", Some("ready")), arrow("ask", Some("unclear"))];
        assert_eq!(
            report(&plan, Some("ready".into()), None, None),
            Ok(StepReport { outcome: Some("ready".into()), verdict: None })
        );
        assert_eq!(
            report(&plan, Some("maybe".into()), None, None),
            Err(super::super::follow(&plan, Some("maybe")).unwrap_err())
        );
        assert_eq!(
            report(&plan, None, Some(Verdict::Passed), None),
            Err(format!(
                "Step \"Plan\" does not report a verdict. {}",
                crate::workflow::prompts::finish_line(&super::super::outcomes(&plan))
            ))
        );
        let unpicked = super::super::follow(&plan, None).unwrap_err();
        assert_eq!(report(&plan, None, None, Some(Verdict::Passed)), Err(unpicked), "a receipt is no outcome");
    }

    #[test]
    fn a_visit_records_the_verdict_word_of_a_labeled_arrow_and_an_outcome_as_before() {
        let review = with_arrows(vec![arrow("ship", Some(" Passed ")), arrow("write", Some("changes_needed"))]);
        assert_eq!(visit_outcome(&review, &verdict(Verdict::Passed)), Ok(Some("passed".into())));
        assert_eq!(visit_outcome(&review, &verdict(Verdict::ChangesNeeded)), Ok(Some("changes_needed".into())));
        assert_eq!(visit_outcome(&review, &verdict(Verdict::Blocked)), Ok(None), "no arrow takes it");
        let one = with_arrows(vec![arrow("ship", None)]);
        assert_eq!(visit_outcome(&one, &verdict(Verdict::Passed)), Ok(None), "the arrow is unlabeled");

        let mut plan = Step::bot("plan", "Plan", "b");
        plan.arrows = vec![arrow("write", Some(" Ready ")), arrow("ask", Some("unclear"))];
        let picked = |o: &str| StepReport { outcome: Some(o.into()), verdict: None };
        assert_eq!(visit_outcome(&plan, &picked("ready")), Ok(Some("Ready".into())));
        assert!(visit_outcome(&plan, &picked("maybe")).is_err());
        plan.arrows.pop();
        assert_eq!(visit_outcome(&plan, &picked("anything")), Ok(None), "one arrow has no outcome to record");
    }

    #[test]
    fn a_verdict_steps_finish_names_where_each_verdict_leads() {
        let run = gated_run();
        let finish_of = |id: &str| finish(&run.def, step(&run.def, id).unwrap());
        let ship = Some("Ship".to_string());
        assert_eq!(
            finish_of("review"),
            Finish::Verdict {
                arrows: vec![(Verdict::Passed, ship), (Verdict::ChangesNeeded, Some("Write".into()))],
                evidence: Evidence::None
            }
        );
        assert_eq!(
            finish_of("last"),
            Finish::Verdict { arrows: vec![(Verdict::Passed, None)], evidence: Evidence::None }
        );
        assert_eq!(finish_of("write"), Finish::Outcomes(vec![]));
    }

    #[test]
    fn a_users_target_runs_only_the_target_check() {
        let mut run = gated_run();
        let so_far = visits_of(&["write", "review"]);
        assert_eq!(next(&run, &so_far, &roster_of(&ALL), Gate::Target("review")), visit("review", 2));
        assert_eq!(next(&run, &so_far, &roster_of(&ALL), Gate::Target(DONE)), Next::Finish);
        run.extra_visits.insert("review".into(), 1);
        let thrice = visits_of(&["write", "review", "write", "review", "write", "review"]);
        assert_eq!(next(&run, &thrice, &roster_of(&ALL), Gate::Target("review")), visit("review", 4));
    }
}
