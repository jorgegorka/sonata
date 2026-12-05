//! Gates: approval steps, verdicts, review loops and independent AI companies.
use std::collections::HashMap;

use bridge_proto::receipt::Verdict;

use super::{step, REVIEW_ROUNDS_MAX};
use crate::model::{Arrow, Bot, Provider, ReviewLoop, Step, WorkflowDef, APPROVED, CHANGES_REQUESTED, DONE};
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

const VERDICTS: [Verdict; 4] = [Verdict::Passed, Verdict::ChangesNeeded, Verdict::Blocked, Verdict::Failed];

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
}
