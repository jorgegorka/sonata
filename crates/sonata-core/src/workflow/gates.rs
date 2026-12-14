//! Gates: approval steps, verdicts, review loops, and advice on the AI companies of steps that should differ.
use std::collections::HashMap;

use bridge_proto::receipt::{Check, CheckStatus, Receipt, Stage, Verdict};
use bridge_proto::DecisionRequest;

use super::prompts::{Finish, Round};
use super::{decide, step, REVIEW_ROUNDS_MAX};
use crate::envelope::{code_span, flat};
use crate::model::{
    Approval, ApprovalStatus, Arrow, Attachment, Bot, DeliveryRoles, Evidence, IndependenceNow, PauseReason, Proof,
    Provider, ReviewLoop, RunStatus, Step, Verified, Visit, WorkflowDef, WorkflowRun, APPROVED, CHANGES_REQUESTED,
    DONE, LESSON_MAX,
};
use crate::receipts::{ProofStamp, RecordedReceipt};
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

/// The AI company behind a bot, or None when Sonata can't tell. Claude, Codex, Grok and Antigravity
/// bots run their maker's models. Cursor and OpenCode bots are told by their model: `company/model`,
/// `gateway/company/model`, or a model name such as `gpt-5`.
pub fn vendor(provider: Provider, model: Option<&str>) -> Option<&'static str> {
    match provider {
        Provider::Claude => return Some("anthropic"),
        Provider::Codex => return Some("openai"),
        Provider::Grok => return Some("xai"),
        Provider::Antigravity => return Some("google"),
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
    /// A question only the user can settle: the run waits for their answer before it routes the result.
    pub decision: Option<DecisionRequest>,
    /// What the review taught, which Sonata records for the user to keep or discard as it records the result.
    pub lesson: Option<ProposedLesson>,
}

/// A lesson a review step's result proposes, as `lesson` accepted it, with the round of the loop it came in.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProposedLesson {
    pub text: String,
    pub round: u32,
}

/// Where the pipeline of `next` starts.
#[derive(Debug, Clone, Copy)]
pub enum Gate<'a> {
    /// A visit of `step` closed with `report` and the engine's snapshots of its deliverables, `files`, followed by
    /// what the delivery's copy of the code holds of the approved files: every check runs.
    Result { step: &'a Step, report: &'a StepReport, files: &'a [Attachment] },
    /// The user sends the run on to `to` after a result whose deliverables, `files`, followed by what the copy of the
    /// code holds of the approved files, still meet check 5: a re-approval checks them for other approvals they
    /// outdate, and continue anyway for those the review changed. Then check 6 runs.
    Fresh { to: &'a str, files: &'a [Attachment] },
    /// A user's action chose the step to go to: only the target check runs.
    Target(&'a str),
}

/// What the run does next. `Decide` waits for the user to answer the question the result asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Next {
    Visit { step_id: String, n: u32 },
    Approve(Ask),
    Decide(DecisionRequest),
    Pause(PauseReason),
    Finish,
}

/// The user approves at approval step `step_id`, in its visit `n`. A re-approval asks again about the files of
/// a `stale` approval; approved, the run goes on to `resume_to`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    pub step_id: String,
    pub n: u32,
    pub resume_to: Option<String>,
    pub stale: Option<Stale>,
}

/// A standing approval a result outdated: its file `by` came back with a hash the user never approved.
/// `artifacts` are the newest version of each approved file; `changed` names those that changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stale {
    pub approval_id: String,
    pub step_id: String,
    pub by: Attachment,
    pub artifacts: Vec<Attachment>,
    pub changed: Vec<String>,
}

/// A result's deliverables: its files with a hash, less those its receipts cite only as evidence of a check or
/// of coverage. A file a receipt names as a spec is a deliverable, and so is one no receipt cites.
pub fn deliverables(files: &[Attachment], receipts: &[RecordedReceipt]) -> Vec<Attachment> {
    let bindings: Vec<_> = receipts.iter().flat_map(|r| r.artifacts.iter().map(move |b| (&r.report, b))).collect();
    let evidence = |f: &Attachment| {
        let mut citing = bindings.iter().filter(|(_, b)| b.attachment.path == f.path).peekable();
        citing.peek().is_some() && !citing.any(|(report, b)| report.specs.iter().any(|s| s.file == b.reference))
    };
    files.iter().filter(|f| f.sha256.is_some() && !evidence(f)).cloned().collect()
}

/// `a` and `b` stand for the same file: by their place in the delivery's copy of the code when both have one, else by
/// name. So two approved `mod.rs` in different folders don't stand for each other.
pub fn same_file(a: &Attachment, b: &Attachment) -> bool {
    match (&a.repo_path, &b.repo_path) {
        (Some(a), Some(b)) => a == b,
        _ => a.name == b.name,
    }
}

/// A tombstone: the copy of the code no longer has the file at `repo_path`, or it is no longer a regular file there.
fn tombstone(f: &Attachment) -> bool {
    f.sha256.is_none() && f.repo_path.is_some()
}

/// The approvals that stand: each approval step's latest approved one, in step order.
pub fn standing<'a>(run: &WorkflowRun, approvals: &'a [Approval]) -> Vec<&'a Approval> {
    let latest = |s: &Step| approvals.iter().rev().find(|a| a.step_id == s.id && a.status == ApprovalStatus::Approved);
    run.def.steps.iter().filter(|s| !s.kind.is_bot()).filter_map(latest).collect()
}

/// Where the user may send back a run that a step's blocked or failed verdict paused: the approval that stands and
/// was decided last, when the user decided it before the step's last visit, with the step its changes_requested arrow
/// leads to. A request for changes there goes as it would at the approval itself. None for any other pause, or when no
/// approval stands.
pub fn send_back<'a>(
    run: &'a WorkflowRun,
    visits: &[Visit],
    approvals: &'a [Approval],
) -> Option<(&'a Approval, &'a str)> {
    let Some(PauseReason::Verdict { step_id, verdict: Verdict::Blocked | Verdict::Failed }) = &run.pause else {
        return None;
    };
    if run.status != RunStatus::Paused {
        return None;
    }
    let stopped = visits.iter().rev().find(|v| v.step_id == *step_id)?;
    let standing = standing(run, approvals);
    let approval = approvals.iter().rev().find(|a| standing.iter().any(|s| s.id == a.id))?;
    let asked = visits.iter().find(|v| v.id == approval.visit_id)?;
    if asked.ord >= stopped.ord {
        return None;
    }
    let arrow = step(&run.def, &approval.step_id)?.arrows.iter().find(|a| labeled(a, CHANGES_REQUESTED))?;
    Some((approval, arrow.to.as_str()))
}

/// Check 5: the first standing approval, in step order, that `files` outdate. One of its files comes back
/// (`same_file`) with a hash no standing approval has for that file, or as a tombstone: the last version in
/// `files` counts, so the copy on disk, listed after the handed-in files, wins. The approval asked again leaves the
/// removed files out. An approval at `to`, where the result goes next, is not asked twice: the run is on its way to
/// it.
pub fn stale(run: &WorkflowRun, approvals: &[Approval], files: &[Attachment], to: Option<&str>) -> Option<Stale> {
    let standing = standing(run, approvals);
    let approved =
        |f: &Attachment| standing.iter().flat_map(|a| &a.artifacts).any(|a| same_file(a, f) && a.sha256 == f.sha256);
    let newer = |old: &Attachment| {
        let last = files.iter().rev().find(|f| same_file(f, old));
        last.filter(|f| (f.sha256.is_some() || tombstone(f)) && !approved(f))
    };
    standing.iter().filter(|a| Some(a.step_id.as_str()) != to).find_map(|a| {
        let changed: Vec<&Attachment> = a.artifacts.iter().filter_map(newer).collect();
        Some(Stale {
            approval_id: a.id.clone(),
            step_id: a.step_id.clone(),
            by: (*changed.first()?).clone(),
            artifacts: a
                .artifacts
                .iter()
                .map(|old| newer(old).unwrap_or(old))
                .filter(|f| !tombstone(f))
                .cloned()
                .collect(),
            changed: changed.iter().map(|f| f.name.clone()).collect(),
        })
    })
}

/// The pipeline that moves a run on, check by check; each check passes or stops the run:
/// 1. decision: the report asks the user a question; once they answer, the pipeline goes on from check 2
///    (`answered`);
/// 2. verdict: the step reports a verdict that has no arrow; a passed verdict of a step that must check every
///    requirement the user approved was checked for it (`coverage`) when the bot handed the result in, and so was
///    each check its receipt calls failed before the change (`failed_before`);
/// 3. arrow: the verdict's arrow, or the outcome's for a step without a verdict;
/// 4. rounds: a review step asks for changes once its rounds are used up;
/// 5. freshness: the result hands in a new version of a file the user approved, who approves it again before
///    the run goes on; so a run never finishes on a stale approval;
/// 6. target: an approval step asks the user; else `decide` (Done, the visit cap, the bot), then the AI
///    companies the step must differ from. The loop arrow, a review step's changes_needed back to its maker,
///    has no cap.
pub fn next(run: &WorkflowRun, visits: &[Visit], approvals: &[Approval], roster: &Roster, from: Gate) -> Next {
    let (to, looped, files) = match from {
        Gate::Result { step, report, files } => {
            if let Some(decision) = &report.decision {
                return Next::Decide(decision.clone());
            }
            let to = match arrow(step, report) {
                Ok(to) => to,
                Err(reason) => return Next::Pause(reason),
            };
            let looped = loops_back(step, report.verdict);
            if let Some(reason) = looped.then(|| rounds_used(run, visits, step)).flatten() {
                return Next::Pause(reason);
            }
            (to, looped, files)
        }
        Gate::Fresh { to, files } => (Some(to), follows_loop(run, visits, to), files),
        Gate::Target(to) => (Some(to), follows_loop(run, visits, to), &[][..]),
    };
    if let Some(stale) = stale(run, approvals, files, to) {
        let resume_to = Some(to.unwrap_or(DONE).to_string());
        return Next::Approve(Ask {
            n: next_n(visits, &stale.step_id),
            step_id: stale.step_id.clone(),
            resume_to,
            stale: Some(stale),
        });
    }
    target(run, visits, roster, to, looped)
}

/// Where the run goes once the user answered the question the result of visit `asked` asked: the pipeline
/// from check 2, on the result as it was handed in with its deliverables, `files`. The answer is the human
/// input a stop would wait for, so a verdict without an arrow asks the step again, one visit past its cap, and
/// a review step that used its rounds gets one more. `run` counts that extra visit; the step it is for comes
/// back with the move.
pub fn answered(
    run: &mut WorkflowRun,
    visits: &[Visit],
    approvals: &[Approval],
    roster: &Roster,
    asked: &Visit,
    files: &[Attachment],
) -> (Next, Option<String>) {
    let Some(step) = step(&run.def, &asked.step_id).cloned() else {
        return (Next::Pause(PauseReason::NoResult { step_id: asked.step_id.clone() }), None);
    };
    let report = StepReport { outcome: asked.outcome.clone(), verdict: asked.verdict, decision: None, lesson: None };
    let handing_in: Vec<Visit> = visits
        .iter()
        .map(|v| if v.id == asked.id { Visit { result_message: None, ended_at: None, ..v.clone() } } else { v.clone() })
        .collect();
    let from = Gate::Result { step: &step, report: &report, files };
    match next(run, &handing_in, approvals, roster, from) {
        Next::Pause(PauseReason::Verdict { step_id, .. }) => {
            *run.extra_visits.entry(step_id.clone()).or_default() += 1;
            (next(run, visits, approvals, roster, Gate::Target(&step_id)), Some(step_id))
        }
        Next::Pause(PauseReason::ReviewRounds { step_id, .. }) => {
            *run.extra_visits.entry(step_id.clone()).or_default() += 1;
            (next(run, &handing_in, approvals, roster, from), Some(step_id))
        }
        next => (next, None),
    }
}

/// The number of the next visit of `step_id`, counted over the whole run.
pub fn next_n(visits: &[Visit], step_id: &str) -> u32 {
    visits.iter().filter(|v| v.step_id == step_id).count() as u32 + 1
}

/// Check 6: where `to` leads; a target reached by the loop arrow skips the visit cap.
fn target(run: &WorkflowRun, visits: &[Visit], roster: &Roster, to: Option<&str>, looped: bool) -> Next {
    if let Some(approval) = to.and_then(|to| step(&run.def, to)).filter(|s| !s.kind.is_bot()) {
        let step_id = approval.id.clone();
        return Next::Approve(Ask { n: next_n(visits, &step_id), step_id, resume_to: None, stale: None });
    }
    let has_bot = |id: &str| roster.contains_key(id);
    match to {
        Some(to) if looped => super::open(run, visits, to, has_bot),
        to => decide(run, visits, to, has_bot),
    }
}

/// A review step's changes_needed takes its loop arrow, back to its maker.
fn loops_back(step: &Step, verdict: Option<Verdict>) -> bool {
    step.review.is_some() && verdict == Some(Verdict::ChangesNeeded)
}

/// The user's action that sends the run to `to` follows the loop arrow: the run's last result is a review
/// step's changes_needed, and `to` its maker.
fn follows_loop(run: &WorkflowRun, visits: &[Visit], to: &str) -> bool {
    let Some(last) = visits.iter().rev().find(|v| v.result_message.is_some()) else { return false };
    step(&run.def, &last.step_id)
        .is_some_and(|s| loops_back(s, last.verdict) && follow_verdict(s, Verdict::ChangesNeeded) == Some(to))
}

/// Check 4: the review step handing in changes_needed has used its last round.
fn rounds_used(run: &WorkflowRun, visits: &[Visit], review: &Step) -> Option<PauseReason> {
    let Round { round, max } = round(run, visits, review)?;
    (round >= max).then(|| PauseReason::ReviewRounds { step_id: review.id.clone(), rounds: round })
}

/// The visits of the run's current pass. A pass starts at the run's start and after every ended approval
/// visit, so the user's answer gives the bots fresh rounds and visits.
pub fn pass<'a>(run: &WorkflowRun, visits: &'a [Visit]) -> &'a [Visit] {
    let approval = |v: &Visit| v.ended_at.is_some() && step(&run.def, &v.step_id).is_some_and(|s| !s.kind.is_bot());
    &visits[visits.iter().rposition(approval).map_or(0, |i| i + 1)..]
}

/// The round of a review step's open or next visit: one more than the results it handed in since its rounds
/// started. None for a step that reviews nothing.
pub(crate) fn round(run: &WorkflowRun, visits: &[Visit], review: &Step) -> Option<Round> {
    let max = max_rounds(run, review)?;
    let handed_in =
        since_start(run, visits, review).iter().filter(|v| v.step_id == review.id && v.result_message.is_some());
    Some(Round { round: handed_in.count() as u32 + 1, max })
}

/// The visits since a review step's rounds started: those of the pass after the last changes_needed that the review
/// step of a later loop of the same maker handed in. When the work comes back to a maker from a later loop, every
/// earlier loop of that maker starts its rounds afresh; a loop's own send-back, or an earlier loop's, does not.
fn since_start<'a>(run: &WorkflowRun, visits: &'a [Visit], review: &Step) -> &'a [Visit] {
    let pass = pass(run, visits);
    let later = later_loops(&run.def, review);
    let sent_back = |v: &Visit| {
        v.result_message.is_some()
            && v.verdict == Some(Verdict::ChangesNeeded)
            && later.iter().any(|s| s.id == v.step_id)
    };
    &pass[pass.iter().rposition(sent_back).map_or(0, |i| i + 1)..]
}

/// The review steps of the loops that share `review`'s maker and come after it in the definition: the later loops.
fn later_loops<'a>(def: &'a WorkflowDef, review: &Step) -> Vec<&'a Step> {
    let maker = review.review.as_ref().map(|r| r.maker.as_str());
    let at = def.steps.iter().position(|s| s.id == review.id).map_or(def.steps.len(), |i| i + 1);
    let makes_for = |s: &&Step| maker.is_some() && s.review.as_ref().map(|r| r.maker.as_str()) == maker;
    def.steps[at..].iter().filter(makes_for).collect()
}

/// How often the rounds of `step` can start in one pass: once, and again for every round of the later loops of its
/// maker, those the user allowed included. 1 for a step that reviews nothing.
pub(super) fn starts(run: &WorkflowRun, step: &Step) -> u32 {
    later_loops(&run.def, step).into_iter().filter_map(|s| max_rounds(run, s)).product()
}

/// The rounds a review step has: its own and those the user allowed.
fn max_rounds(run: &WorkflowRun, review: &Step) -> Option<u32> {
    let extra = run.extra_visits.get(&review.id).copied().unwrap_or(0);
    review.review.as_ref().map(|r| r.max_rounds + extra)
}

/// The review loop a run is in and its round, while the run works at one of the loop's steps or waits there for
/// the user, whatever it waits for: at the review step, the round of its last visit, or of its next one when the
/// run's last visit is another step's; at the maker, the round it works on once the review step's changes_needed
/// sent the work back. Any other arrow out of the loop, Continue anyway's included, leaves it.
pub fn loop_round<'a>(run: &'a WorkflowRun, visits: &[Visit]) -> Option<(&'a Step, Round)> {
    let at = super::run_step(run, visits)?;
    if at.review.is_some() {
        let before = match visits.split_last() {
            Some((last, before)) if last.step_id == at.id => before,
            _ => visits,
        };
        return Some((at, round(run, before, at)?));
    }
    rework_round(run, visits, at, None)
}

/// The review loop that sent the work back to its maker `maker`, and the round the maker works on: the round of the
/// review step's next visit, whose changes_needed the pause check (`rounds_used`) holds to it. The loop sent the work
/// back when the last result in the pass of a step other than the maker is its review step's changes_needed.
/// `handed`: the visit whose result is handed in now, as Sonata records it, which `visits` still hold as open. None
/// when another step's result, or none, led to the maker.
pub fn rework_round<'a>(
    run: &'a WorkflowRun,
    visits: &[Visit],
    maker: &Step,
    handed: Option<&Visit>,
) -> Option<(&'a Step, Round)> {
    let recorded: Vec<Visit>;
    let visits = match handed {
        Some(handed) => {
            recorded = visits.iter().map(|v| if v.id == handed.id { handed.clone() } else { v.clone() }).collect();
            &recorded[..]
        }
        None => visits,
    };
    let sent_back = pass(run, visits).iter().rev().find(|v| v.step_id != maker.id)?;
    let review = step(&run.def, &sent_back.step_id)
        .filter(|s| s.review.as_ref().is_some_and(|r| r.maker == maker.id) && loops_back(s, sent_back.verdict))?;
    Some((review, round(run, visits, review)?))
}

/// Checks 2 and 3: where `report` leads from `step`; None is Done. A step without a verdict that handed in blocked
/// (`report`) stops the run for the user, as a verdict without an arrow does.
fn arrow<'a>(step: &'a Step, report: &StepReport) -> Result<Option<&'a str>, PauseReason> {
    let no_result = || PauseReason::NoResult { step_id: step.id.clone() };
    if !reports_verdict(step) {
        if let Some(verdict) = report.verdict {
            return Err(PauseReason::Verdict { step_id: step.id.clone(), verdict });
        }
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
/// submission. A step without a verdict takes blocked alone, which stops the run for the user (`arrow`), and no
/// other verdict. Err is the English refusal the bot fixes in its turn.
pub fn report(
    step: &Step,
    outcome: Option<String>,
    flag: Option<Verdict>,
    receipt: Option<Verdict>,
) -> Result<StepReport, String> {
    let name = step.name.trim();
    if !reports_verdict(step) {
        if flag == Some(Verdict::Blocked) {
            if outcome.is_some() {
                return Err(format!("Step \"{name}\" stops with --verdict blocked alone. Leave out --outcome."));
            }
            if let Some(receipt) = receipt.filter(|v| *v != Verdict::Blocked) {
                let receipt = verdict_word(receipt);
                return Err(format!(
                    "--verdict blocked differs from the receipt's verdict {receipt}. Send one verdict."
                ));
            }
            return Ok(StepReport { outcome: None, verdict: flag, decision: None, lesson: None });
        }
        if flag.is_some() {
            let finish = super::prompts::finish_line(&super::outcomes(step));
            return Err(format!(
                "Step \"{name}\" does not report a verdict; blocked is the only one it takes. {finish}"
            ));
        }
        super::follow(step, outcome.as_deref())?;
        return Ok(StepReport { outcome, verdict: None, decision: None, lesson: None });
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
    Ok(StepReport { outcome: None, verdict: Some(verdict), decision: None, lesson: None })
}

/// The rule for a lesson a bot hands in with its result (compounding.md §2.1), run after the step's report and
/// coverage: only the review step of a loop that keeps lessons may send one, with a passed verdict, from round 2 of the
/// loop on, since a lesson is what a change the review asked for taught. `step` is the step of the caller's open visit,
/// None outside a workflow step; `round` is the loop's round of that visit (`loop_round`). Ok: the lesson as Sonata
/// records it, on one line (`envelope::flat`) and trimmed, at most `LESSON_MAX` characters. Err: the English refusal,
/// which tells the bot to hand in again without the lesson; the result is not recorded.
pub fn lesson(step: Option<&Step>, round: Option<u32>, report: &StepReport, text: &str) -> Result<String, String> {
    const AGAIN: &str = "Hand in again without --lesson.";
    let Some(step) = step else {
        return Err(format!(
            "--lesson is only for the review step of a workflow, and this conversation has no open step. {AGAIN}"
        ));
    };
    if !step.review.as_ref().is_some_and(|r| r.lessons) {
        return Err(format!("Step \"{}\" keeps no lessons. {AGAIN}", flat(&step.name).trim()));
    }
    match report.verdict {
        Some(Verdict::Passed) => {}
        Some(other) => {
            return Err(format!("A lesson goes only with a passed verdict, not {}. {AGAIN}", verdict_word(other)))
        }
        None => return Err(format!("A lesson goes only with a passed verdict. {AGAIN}")),
    }
    if round.is_none_or(|round| round < 2) {
        return Err(format!(
            "A lesson is what a change this review asked for taught, so it comes from round 2 on, and this is round \
             {}. {AGAIN}",
            round.unwrap_or(1)
        ));
    }
    let text = flat(text).trim().to_string();
    let n = text.chars().count();
    if n == 0 {
        return Err(format!("The lesson is empty. {AGAIN}"));
    }
    if n > LESSON_MAX {
        return Err(format!(
            "The lesson is {n} characters long. Shorten it to one line of up to {LESSON_MAX} characters, or hand in \
             again without --lesson."
        ));
    }
    Ok(text)
}

/// Check 2 reads the files the user approved for `verdict`: a passed verdict of a step that must check every
/// requirement the user approved.
pub fn must_cover(step: &Step, verdict: Option<Verdict>) -> bool {
    step.verdict.as_ref().is_some_and(|rule| rule.covers_approved) && verdict == Some(Verdict::Passed)
}

/// Check 2's coverage rule, run when a step hands its result in, for a verdict `must_cover` checks: `receipt`, the
/// step's own, covers every requirement of `approved`, the files of the standing approvals as the engine snapshotted
/// them, with their text. Err: the English refusal that names what is missing; the bot can then hand in
/// changes_needed or blocked.
pub fn coverage(approved: &[(Attachment, String)], receipt: Option<&RecordedReceipt>) -> Result<(), String> {
    let missing: Vec<String> =
        requirements(approved, receipt)?.into_iter().filter(|(_, covered)| !covered).map(|(name, _)| name).collect();
    if missing.is_empty() {
        return Ok(());
    }
    Err(format!(
        "A passed verdict here must cover every requirement the user approved. Missing: {}.",
        missing.join(", ")
    ))
}

/// What the project's latest setup check recorded of its bot's checks, which a receipt's `failed_before` checks are
/// held against.
#[derive(Debug, Clone, PartialEq)]
pub enum SetupRecord {
    /// The checks of the setup check's `qa_probe` receipt, once the check is over, for the Delivery setup saved now.
    Checked(Vec<Check>),
    /// Why Sonata has no such record, as the refusal says it.
    Missing(&'static str),
}

/// Whether `receipt` calls a check failed before the change, which `failed_before` holds against the setup check.
pub fn claims_failed_before(receipt: &Receipt) -> bool {
    receipt.checks.iter().any(|check| check.status == CheckStatus::FailedBefore)
}

/// The rule for a check that already failed before the change, run wherever a receipt is handed in: the bot can't
/// know the project's history, so each `failed_before` check of `receipt` must be one the setup check (`setup`)
/// recorded `failed`, by the same name and the same command. A check the setup check saw pass, could not run or
/// never ran may have been broken by the change. Err: the English refusal, which tells the bot what to hand in
/// instead.
pub fn failed_before(receipt: &Receipt, setup: &SetupRecord) -> Result<(), String> {
    for check in receipt.checks.iter().filter(|check| check.status == CheckStatus::FailedBefore) {
        let command = check.command.as_deref().unwrap_or_default().trim();
        let why = match setup {
            SetupRecord::Missing(why) => why.to_string(),
            SetupRecord::Checked(checks) => {
                let name = check.name.trim();
                let same = checks.iter().rev().find(|seen| seen.name.trim().eq_ignore_ascii_case(name));
                match same {
                    None => format!("the setup check recorded no `{name}` check"),
                    Some(seen) if seen.status != CheckStatus::Failed => {
                        format!("the setup check recorded `{name}` as {}", status_word(seen.status))
                    }
                    Some(seen) => match seen.command.as_deref().map(str::trim) {
                        Some(ran) if same_command(ran, command) => continue,
                        Some(ran) if !ran.is_empty() => format!("the setup check ran `{ran}` for `{name}`"),
                        _ => format!("the setup check recorded no command for `{name}`"),
                    },
                }
            }
        };
        return Err(format!(
            "Sonata has no record that `{command}` failed before this change: {why}. Record the check as failed and \
             hand in changes_needed if the change broke it, or blocked if you can't tell, and say why."
        ));
    }
    Ok(())
}

/// Two commands are the same when they have the same words; spacing aside, a bot reruns what the setup check ran.
fn same_command(a: &str, b: &str) -> bool {
    a.split_whitespace().eq(b.split_whitespace())
}

/// Whether `receipt` has a check that fails as expected, which only a step whose test fails first takes.
pub fn claims_failed_as_expected(receipt: &Receipt) -> bool {
    receipt.checks.iter().any(|check| check.status == CheckStatus::FailedAsExpected)
}

/// The proof a passed verdict of `step` gives of a defect (`VerdictRule.proves`); None for a step that proves none.
pub fn proves(step: &Step) -> Option<Proof> {
    step.verdict.as_ref().and_then(|rule| rule.proves)
}

/// The rule for a check that fails as expected, run wherever a receipt is handed in: failing is the point of such a
/// check only where a step proves a defect with a test that fails first (`proves: fails_first`), so that no result
/// anywhere else can hide a failure behind it. `step` is the step of the caller's open visit, None outside a workflow
/// step. Err: the English refusal, which tells the bot what to record instead.
pub fn shows_defect(step: Option<&Step>, receipt: &Receipt) -> Result<(), String> {
    if !claims_failed_as_expected(receipt) || step.and_then(proves) == Some(Proof::FailsFirst) {
        return Ok(());
    }
    let here = match step {
        Some(step) => format!("step \"{}\" doesn't", flat(&step.name).trim()),
        None => "this conversation has no open step".to_string(),
    };
    Err(format!(
        "A failed_as_expected check shows a defect, so only a step that proves one with a failing test takes it, and \
         {here}. Record a check that fails as failed, or as failed_before if the setup check saw it fail, and hand in \
         again."
    ))
}

/// The step whose proof the checker of a loop confirms (the loop's maker), with the maker's latest proof.
pub struct Confirms<'a> {
    pub maker: &'a Step,
    pub proof: Option<&'a ProofStamp>,
}

/// The rule for a passed verdict at a step whose test fails first (`proves: fails_first`, compounding.md §2.4), run
/// once Sonata stamped `receipt`, the step's own: it has one `failed_as_expected` check, and Sonata read the copy of
/// the code clean at a commit after the one the work started from (`part_start`: the part's or the delivery's start,
/// else the candidate's base), so a commit holds the test. The project's setup check (`setup`) must not have seen the command
/// fail, or its failure would show nothing new. At the checker of a loop, `confirms` names the maker, whose latest
/// proof the checker must rerun: the same command at the same commit. Ok: the proof Sonata records. Err: the English
/// refusal; the result is not recorded.
pub fn fails_first(
    step: &Step,
    receipt: Option<&RecordedReceipt>,
    setup: &SetupRecord,
    part_start: Option<&str>,
    confirms: Option<Confirms>,
) -> Result<ProofStamp, String> {
    let name = flat(&step.name).trim().to_string();
    let showing: Vec<&Check> = receipt
        .map(|r| r.report.checks.iter().filter(|c| c.status == CheckStatus::FailedAsExpected).collect())
        .unwrap_or_default();
    let check = match &showing[..] {
        [] => {
            return Err(format!(
                "Step \"{name}\" proves the defect with a test that fails. A passed verdict here needs a receipt with \
                 a failed_as_expected check: the command that runs the new test, its exit code, a reason that names \
                 the defect, and its output."
            ))
        }
        [one] => *one,
        many => {
            return Err(format!(
                "Record one failed_as_expected check, for the command that runs the new test; this receipt has {}.",
                many.len()
            ))
        }
    };
    let command = check.command.as_deref().unwrap_or_default().trim().to_string();
    let Some(code) = receipt.and_then(|r| r.stamp.as_ref()).and_then(|stamp| stamp.candidate.as_ref()) else {
        return Err("Sonata could not read the delivery's copy of the code, so it can't tell which commit holds the \
                    test. Hand in blocked and say so."
            .into());
    };
    if code.dirty {
        return Err("The copy of the code has changes that no commit holds, so its commit doesn't show what failed. \
                    Commit the test, or remove what your run left, then hand in again."
            .into());
    }
    if code.head_sha == part_start.unwrap_or(&code.base_sha) {
        return Err("The copy of the code is still at the commit this work started from, so the test isn't \
                    committed. Commit the test alone, without a fix, then hand in again."
            .into());
    }
    if let SetupRecord::Checked(checks) = setup {
        let seen = |c: &&Check| {
            c.status == CheckStatus::Failed && c.command.as_deref().is_some_and(|ran| same_command(ran, &command))
        };
        if checks.iter().any(|c| seen(&c)) {
            return Err(format!(
                "{} already failed before this change, so its failure doesn't show the defect. Run only the new test \
                 and record that command.",
                code_span(&command)
            ));
        }
    }
    if let Some(Confirms { maker, proof }) = confirms {
        let maker = flat(&maker.name).trim().to_string();
        let Some(proof) = proof else {
            return Err(format!(
                "Step \"{name}\" confirms the failing test of step \"{maker}\", which handed in none. Hand in blocked \
                 and say so."
            ));
        };
        if !same_command(&proof.command, &command) {
            return Err(format!(
                "Step \"{name}\" confirms the test step \"{maker}\" saw fail: run its command, {}, and record that \
                 command.",
                code_span(&proof.command)
            ));
        }
        if proof.failed_at != code.head_sha {
            return Err(format!(
                "Step \"{name}\" confirms the test at the commit where step \"{maker}\" saw it fail, {}, but the copy \
                 of the code is at {}. A check changes no commits: hand in blocked and say why.",
                short(&proof.failed_at),
                short(&code.head_sha)
            ));
        }
    }
    Ok(ProofStamp {
        proves: Proof::FailsFirst,
        command,
        failed_at: code.head_sha.clone(),
        passes_at: None,
        changed_again: Vec::new(),
    })
}

/// The rule for a passed verdict at a step whose test passes after the fix (`proves: passes_after`, compounding.md
/// §2.4), run once Sonata stamped `receipt`, the step's own: `proof`, the run's latest proof that the test failed
/// first, exists; the receipt has a passed check of its command (`same_command`) shown by a file the bot attached;
/// and Sonata read the copy of the code clean at another commit than the failing one, which leads to it: `ancestor`
/// answers whether its first commit is an ancestor of its second (`git merge-base --is-ancestor` in the copy). Ok:
/// the proof Sonata records, without the files the fix changed again, which the engine reads. Err: the English
/// refusal; the result is not recorded.
pub fn passes_after(
    receipt: Option<&RecordedReceipt>,
    proof: Option<&ProofStamp>,
    ancestor: impl FnOnce(&str, &str) -> Result<bool, String>,
) -> Result<ProofStamp, String> {
    let Some(proof) = proof else {
        return Err("Sonata has no test in this run that failed before the fix: no step proved the defect. Hand in \
                    blocked and say so."
            .into());
    };
    let attached = |receipt: &RecordedReceipt, shown: &String| {
        !bridge_proto::receipt::external(shown) && receipt.artifacts.iter().any(|bound| &bound.reference == shown)
    };
    let rerun = |receipt: &RecordedReceipt, check: &Check| {
        check.status == CheckStatus::Passed
            && check.command.as_deref().is_some_and(|command| same_command(command, &proof.command))
            && check.evidence.iter().any(|shown| attached(receipt, shown))
    };
    let Some(receipt) = receipt.filter(|r| r.report.checks.iter().any(|check| rerun(r, check))) else {
        return Err(format!(
            "A passed verdict here needs a passed check of {}, the test that failed before the fix, with its output \
             attached. Run it and record that command.",
            code_span(&proof.command)
        ));
    };
    let Some(code) = receipt.stamp.as_ref().and_then(|stamp| stamp.candidate.as_ref()) else {
        return Err("Sonata could not read the delivery's copy of the code, so it can't tell which commit the test \
                    passes at. Hand in blocked and say so."
            .into());
    };
    if code.dirty {
        return Err("The copy of the code has changes that no commit holds, so its commit doesn't show what passes. \
                    If the fix isn't committed, hand in changes_needed; if your run left files, remove them and hand \
                    in again."
            .into());
    }
    if code.head_sha == proof.failed_at {
        return Err(format!(
            "The copy of the code is still at the commit where the test failed, {}, so no fix is committed. Hand in \
             changes_needed and say so.",
            short(&proof.failed_at)
        ));
    }
    match ancestor(&proof.failed_at, &code.head_sha) {
        Ok(true) => {}
        Ok(false) => {
            return Err(format!(
                "The commit where the test failed, {}, is not in the history of the copy's commit {}: the test's \
                 commit was changed or dropped. Hand in blocked and say so.",
                short(&proof.failed_at),
                short(&code.head_sha)
            ))
        }
        Err(why) => {
            return Err(format!(
                "Sonata could not tell whether the fix comes after the commit where the test failed: {}. Hand in \
                 blocked and say so.",
                why.trim_end_matches('.')
            ))
        }
    }
    Ok(ProofStamp {
        proves: Proof::PassesAfter,
        command: proof.command.clone(),
        failed_at: proof.failed_at.clone(),
        passes_at: Some(code.head_sha.clone()),
        changed_again: Vec::new(),
    })
}

/// A commit as a refusal names it: its first 12 characters.
fn short(sha: &str) -> &str {
    sha.get(..12).unwrap_or(sha)
}

/// The outcome Sonata records for a review it skipped because the task asked for none (compounding.md §2.3).
pub const SKIPPED: &str = "skipped";

/// Whether Sonata skipped `visit`: a step that reports a verdict records its verdict's word as its outcome, and a
/// skipped review records `skipped`.
pub fn skipped(visit: &Visit) -> bool {
    visit.verdict.is_some() && visit.outcome.as_deref() == Some(SKIPPED)
}

/// Whether `step` is the review step of a loop whose review a task may skip.
pub fn scaled(step: &Step) -> bool {
    step.review.as_ref().is_some_and(|r| r.scaled)
}

/// Whether a task that runs `def` may ask for no review: one of its loops is scaled.
pub fn scales_review(def: &WorkflowDef) -> bool {
    def.steps.iter().any(scaled)
}

/// Whether the maker's `receipt` stands in for the review its task asked to skip: Sonata stamped it in run `run_id`
/// on a clean copy of the code, at stage implement_change with a passed verdict, and its passed check of the Delivery
/// setup's `test_command` is shown by a file the maker attached.
pub fn stands_in(receipt: &RecordedReceipt, run_id: &str, test_command: &str) -> bool {
    let Some(stamp) = &receipt.stamp else { return false };
    let report = &receipt.report;
    let clean = stamp.candidate.as_ref().is_some_and(|code| !code.dirty);
    let attached = |shown: &String| {
        !bridge_proto::receipt::external(shown) && receipt.artifacts.iter().any(|bound| &bound.reference == shown)
    };
    let tested = |check: &Check| {
        check.status == CheckStatus::Passed
            && check.command.as_deref().is_some_and(|command| same_command(command, test_command))
            && check.evidence.iter().any(attached)
    };
    !report.quality.as_ref().is_some_and(|q| q.scenarios.iter().any(|s| s.status != CheckStatus::Passed))
        && stamp.run_id == run_id
        && clean
        && report.stage == Stage::ImplementChange
        && report.verdict == Verdict::Passed
        && !test_command.trim().is_empty()
        && report.checks.iter().any(tested)
}

/// Whether the copy of the code, as Sonata reads it `now`, is still the code `receipt` was stamped on: the same
/// branch, base and commit, with no change that no commit holds. A commit that came after the stamp, such as a
/// subtask's while Sonata held the maker's result, or uncommitted work, means the receipt's test run no longer
/// covers the code.
pub fn still_covers(receipt: &RecordedReceipt, now: &bridge_proto::receipt::Candidate) -> bool {
    let Some(code) = receipt.stamp.as_ref().and_then(|stamp| stamp.candidate.as_ref()) else { return false };
    !now.dirty && now.head_sha == code.head_sha && now.branch == code.branch && now.base_sha == code.base_sha
}

/// A check's status as the receipt writes it.
fn status_word(status: CheckStatus) -> &'static str {
    match status {
        CheckStatus::Passed => "passed",
        CheckStatus::Failed => "failed",
        CheckStatus::Skipped => "skipped",
        CheckStatus::Blocked => "blocked",
        CheckStatus::FailedBefore => "failed_before",
        CheckStatus::FailedAsExpected => "failed_as_expected",
    }
}

/// How many requirements of `approved` `receipt` covers, counted as `coverage` counts them. None when an approved
/// file's requirement bullets don't parse.
pub fn verified(approved: &[(Attachment, String)], receipt: &RecordedReceipt) -> Option<Verified> {
    let all = requirements(approved, Some(receipt)).ok()?;
    let passed = all.iter().filter(|(_, covered)| *covered).count() as u32;
    Some(Verified { passed, total: all.len() as u32 })
}

/// Each requirement of `approved`, each version once, named `<spec>:<id>`, and whether `receipt` covers it: with a
/// passed entry under a spec reference the engine bound to that version. The spec is the receipt's first such
/// reference, or the file's name without its extension when the receipt cites no such version. A file without an
/// `## Acceptance Criteria` section has none. Err: the English refusal for a file whose requirement bullets don't
/// parse.
pub(crate) fn requirements(
    approved: &[(Attachment, String)],
    receipt: Option<&RecordedReceipt>,
) -> Result<Vec<(String, bool)>, String> {
    let mut seen: Vec<&str> = Vec::new();
    let mut all = Vec::new();
    for (file, text) in approved {
        let Some(sha256) = file.sha256.as_deref().filter(|sha| !seen.contains(sha)) else { continue };
        seen.push(sha256);
        let ids = super::requirements::requirement_ids(text).map_err(|why| {
            let why = why.trim_end_matches('.');
            format!(
                "The approved file {} has requirement bullets Sonata can't read: {why}. Hand in blocked and say so.",
                file.name
            )
        })?;
        let specs: Vec<&str> = receipt.map_or_else(Vec::new, |r| bound_specs(r, sha256));
        let spec = specs.first().map_or_else(|| stem(&file.name), |id| id.to_string());
        let passed = |id: &str| {
            receipt.is_some_and(|r| {
                r.report.coverage.iter().any(|c| {
                    c.requirement_id == id && c.status == CheckStatus::Passed && specs.contains(&c.spec_id.as_str())
                })
            })
        };
        all.extend(ids.into_iter().map(|id| (format!("{spec}:{id}"), passed(&id))));
    }
    Ok(all)
}

/// The IDs of the spec references in `receipt` that the engine bound to the file version `sha256`.
fn bound_specs<'a>(receipt: &'a RecordedReceipt, sha256: &str) -> Vec<&'a str> {
    let bound = |reference: &str| {
        receipt.artifacts.iter().any(|b| b.reference == reference && b.attachment.sha256.as_deref() == Some(sha256))
    };
    receipt.report.specs.iter().filter(|s| bound(&s.file)).map(|s| s.id.as_str()).collect()
}

/// A file's name without its extension.
fn stem(name: &str) -> String {
    std::path::Path::new(name).file_stem().map_or_else(|| name.to_string(), |s| s.to_string_lossy().into_owned())
}

/// The outcome a visit of `step` records for `report`: the verdict word when a labeled arrow takes the
/// verdict, else the label of the arrow a step with several arrows takes. A step without a verdict that handed in
/// blocked takes no arrow, so it records none. Err: the outcome names no arrow.
pub fn visit_outcome(step: &Step, report: &StepReport) -> Result<Option<String>, String> {
    if reports_verdict(step) {
        let word = report.verdict.map(verdict_word).filter(|word| step.arrows.iter().any(|a| labeled(a, word)));
        return Ok(word.map(str::to_string));
    }
    if report.verdict.is_some() {
        return Ok(None);
    }
    let arrow = super::follow(step, report.outcome.as_deref())?;
    Ok(arrow.filter(|_| step.arrows.len() > 1).and_then(|a| a.outcome.as_deref()).map(|o| o.trim().to_string()))
}

/// How the open or next visit of `step` is finished, for its prompts: what each verdict does, or its outcomes.
pub fn finish(run: &WorkflowRun, visits: &[Visit], step: &Step) -> Finish {
    if step.quality == Some(crate::model::QualityRule::Specify) {
        return Finish::Specification;
    }
    if !reports_verdict(step) {
        return Finish::Outcomes(super::outcomes(step));
    }
    let def = &run.def;
    let name = |to: &str| (to != DONE).then(|| super::step(def, to).map_or_else(|| to.to_string(), name_of));
    let arrows = VERDICTS.into_iter().filter_map(|v| follow_verdict(step, v).map(|to| (v, name(to)))).collect();
    let lessons = step.review.as_ref().is_some_and(|r| r.lessons);
    Finish::Verdict { arrows, evidence: evidence(step), round: round(run, visits, step), lessons }
}

fn evidence(step: &Step) -> Evidence {
    step.verdict.as_ref().map(|rule| rule.evidence).unwrap_or_default()
}

/// A step reports a verdict when it says so or reviews another step.
pub fn reports_verdict(step: &Step) -> bool {
    step.verdict.is_some() || step.review.is_some()
}

/// The oldest definition format that holds `def`: 2 once a step has a gate or a Delivery role, else 1, so
/// workflows without them stay readable by Sonata versions that predate them.
pub fn required_format(def: &WorkflowDef) -> u32 {
    if def.steps.iter().any(|s| !s.kind.is_bot() || bot_gates(s)) {
        2
    } else {
        1
    }
}

/// What only a bot step has besides its bot: a gate, or the Delivery role it takes its bot from.
fn bot_gates(s: &Step) -> bool {
    s.verdict.is_some() || s.review.is_some() || !s.independent_of.is_empty() || s.role.is_some()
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
    if s.verdict.as_ref().is_some_and(|rule| rule.covers_approved && rule.evidence != Evidence::Receipt) {
        return Err(Refusal::WorkflowCoverageNeedsReceipt { step: name_of(s) });
    }
    // A proof of a defect is held against the step's own receipt and the commits (`fails_first`, `passes_after`).
    if s.verdict.as_ref().is_some_and(|rule| rule.proves.is_some() && rule.evidence != Evidence::Receipt) {
        return Err(Refusal::WorkflowProofNeedsReceipt { step: name_of(s) });
    }
    if let Some(review) = &s.review {
        check_review(def, s, review)?;
    }
    // The step it must differ from is another bot step. Which AI companies their bots use is advice only
    // (`company_advice`).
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

/// Advice on every "different AI company" rule of `def` its bots break, with the bots `roles` gives the steps that
/// take theirs from a Delivery role: two steps of one role, which always share its bot; a bot whose company Sonata
/// can't tell; or one company both bots use. Any other pair with a role that has no bot yet waits. The rule only
/// advises: nothing refuses a workflow, a task or a step on it, so a team with bots of one AI company can work.
pub fn company_advice(def: &WorkflowDef, roster: &Roster, roles: &DeliveryRoles) -> Vec<Refusal> {
    pairs(def).filter_map(|(s, other)| advice(s, other, roster, roles)).collect()
}

/// The advice of `company_advice` on the rules that name a step taking its bot from a Delivery role, with the bots
/// `roles` chose: what a Delivery setup can break. A pair with a bot no longer in `roster` is the workflow's to fix,
/// so it waits. Each comes with the step and the step it should differ from.
pub fn role_company_advice<'a>(
    def: &'a WorkflowDef,
    roster: &Roster,
    roles: &DeliveryRoles,
) -> Vec<(&'a Step, &'a Step, Refusal)> {
    let here = |s: &Step| bot_of(s, roster, roles).is_some_and(|id| roster.contains_key(id));
    pairs(def)
        .filter(|(s, other)| (s.role.is_some() || other.role.is_some()) && here(s) && here(other))
        .filter_map(|(s, other)| advice(s, other, roster, roles).map(|advice| (s, other, advice)))
        .collect()
}

/// Each step with each step it should use another AI company than.
fn pairs(def: &WorkflowDef) -> impl Iterator<Item = (&Step, &Step)> {
    def.steps
        .iter()
        .flat_map(move |s| s.independent_of.iter().filter_map(move |id| step(def, id)).map(move |other| (s, other)))
}

/// The advice on `s` and the step it should differ from, `other`: none while their bots differ.
fn advice(s: &Step, other: &Step, roster: &Roster, roles: &DeliveryRoles) -> Option<Refusal> {
    match (s.role, other.role) {
        (Some(role), Some(theirs)) if role == theirs => {
            Some(Refusal::WorkflowSameRole { step: name_of(s), other: name_of(other), role })
        }
        _ => check_pair(s, other, roster, roles).err(),
    }
}

fn check_pair(s: &Step, other: &Step, roster: &Roster, roles: &DeliveryRoles) -> Result<(), Refusal> {
    let (Some(mine), Some(theirs)) = (bot_of(s, roster, roles), bot_of(other, roster, roles)) else {
        return Ok(());
    };
    let vendor = known_vendor(s, mine, roster)?;
    if known_vendor(other, theirs, roster)? == vendor {
        let vendor = vendor_name(vendor).to_string();
        return Err(Refusal::WorkflowSameVendor { step: name_of(s), other: name_of(other), vendor });
    }
    Ok(())
}

/// The `roster` key of the bot `s` works with: its own, or for a step that takes its bot from a Delivery role, the
/// bot `roles` chose for that role. None while the role has no bot in `roster`.
fn bot_of<'a>(s: &'a Step, roster: &Roster, roles: &'a DeliveryRoles) -> Option<&'a str> {
    match s.role {
        Some(role) if s.bot_id.is_empty() => roles.bot(role).filter(|id| roster.contains_key(*id)),
        _ => Some(&s.bot_id),
    }
}

/// Where the bots of `s` and `other` stand on their AI companies, with the bots as `roster` has them now, in the
/// order `check_pair` checks them: a bot whose company Sonata can't tell, the company both use, or Fixed.
pub fn companies_now(roster: &Roster, s: &Step, other: &Step) -> IndependenceNow {
    let member = |s: &Step| roster.get(&s.bot_id);
    let vendor = |s: &Step| member(s).and_then(|m| m.vendor);
    match (vendor(s), vendor(other)) {
        (Some(mine), Some(theirs)) if mine == theirs => {
            IndependenceNow::SameCompany { vendor: vendor_name(mine).to_string() }
        }
        (Some(_), Some(_)) => IndependenceNow::Fixed,
        (mine, _) => {
            let unknown = if mine.is_none() { s } else { other };
            IndependenceNow::Unknown { bot: member(unknown).map_or_else(String::new, |m| m.handle.clone()) }
        }
    }
}

fn known_vendor(s: &Step, bot: &str, roster: &Roster) -> Result<&'static str, Refusal> {
    let member = roster.get(bot);
    member.and_then(|m| m.vendor).ok_or_else(|| Refusal::WorkflowVendorUnknown {
        step: name_of(s),
        bot: member.map_or_else(String::new, |m| m.handle.clone()),
    })
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;
    use crate::model::{RunStatus, StepKind, VerdictRule, WORKFLOW_FORMAT};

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

    /// Review, reviewing Write for up to 3 rounds, keeping lessons or not.
    fn keeping(lessons: bool) -> Step {
        Step {
            review: Some(ReviewLoop { maker: "write".into(), max_rounds: 3, lessons, scaled: false }),
            ..with_arrows(vec![arrow("ship", Some("passed")), arrow("write", Some("changes_needed"))])
        }
    }

    #[test]
    fn a_lesson_comes_on_one_line_from_a_passed_review_from_round_2_of_a_loop_that_keeps_lessons() {
        let (review, passed) = (keeping(true), verdict(Verdict::Passed));
        assert_eq!(
            lesson(Some(&review), Some(2), &passed, "  Use formatCents,\r\nnever toFixed. "),
            Ok("Use formatCents, never toFixed.".into())
        );
        assert_eq!(lesson(Some(&review), Some(4), &passed, "Check /legacy too."), Ok("Check /legacy too.".into()));
        let again = "Hand in again without --lesson.";
        let refused = |step: Option<&Step>, round: Option<u32>, report: &StepReport, text: &str| {
            let why = lesson(step, round, report, text).expect_err("a refusal");
            assert!(why.ends_with(again), "{why}");
            why
        };
        assert_eq!(
            refused(None, None, &passed, "Use formatCents."),
            format!(
                "--lesson is only for the review step of a workflow, and this conversation has no open step. {again}"
            )
        );
        let write = Step { arrows: vec![arrow("review", None)], ..Step::bot("write", "Write", "b") };
        for step in [&keeping(false), &write] {
            let name = &step.name;
            assert_eq!(
                refused(Some(step), Some(2), &passed, "Use formatCents."),
                format!("Step \"{name}\" keeps no lessons. {again}")
            );
        }
        for v in [Verdict::ChangesNeeded, Verdict::Blocked, Verdict::Failed] {
            assert_eq!(
                refused(Some(&review), Some(2), &verdict(v), "Use formatCents."),
                format!("A lesson goes only with a passed verdict, not {}. {again}", verdict_word(v))
            );
        }
        for round in [Some(1), None] {
            assert_eq!(
                refused(Some(&review), round, &passed, "Use formatCents."),
                format!(
                    "A lesson is what a change this review asked for taught, so it comes from round 2 on, and this \
                     is round 1. {again}"
                )
            );
        }
        for empty in ["", "  ", "\n\u{2028}\r\n"] {
            assert_eq!(refused(Some(&review), Some(2), &passed, empty), format!("The lesson is empty. {again}"));
        }
    }

    #[test]
    fn a_lesson_is_at_most_200_characters_once_on_one_line() {
        let (review, passed) = (keeping(true), verdict(Verdict::Passed));
        let longest = format!("{}\n{}", "é".repeat(100), "ü".repeat(99));
        assert_eq!(lesson(Some(&review), Some(2), &passed, &longest).map(|l| l.chars().count()), Ok(200));
        let over = format!("{longest}!");
        assert_eq!(
            lesson(Some(&review), Some(2), &passed, &over),
            Err("The lesson is 201 characters long. Shorten it to one line of up to 200 characters, or hand in \
                 again without --lesson."
                .into())
        );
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
                review: Some(ReviewLoop { maker: "write".into(), max_rounds: 3, lessons: false, scaled: false }),
                ..Step::bot("review", "Review", "b")
            },
            Step { independent_of: vec!["write".into()], ..Step::bot("review", "Review", "b") },
            Step { role: Some(crate::model::DeliveryRole::Reviewer), ..Step::bot("review", "Review", "") },
            Step {
                verdict: Some(VerdictRule { evidence: Evidence::Receipt, covers_approved: true, proves: None }),
                ..Step::bot("check", "Check", "b")
            },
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
            request_by: None,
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
        next(run, &visits_of(visits), &[], &roster_of(bots), Gate::Result { step, report: &report, files: &[] })
    }

    fn verdict(v: Verdict) -> StepReport {
        StepReport { outcome: None, verdict: Some(v), decision: None, lesson: None }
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
        let picked =
            |outcome: &str| StepReport { outcome: Some(outcome.into()), verdict: None, decision: None, lesson: None };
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
        Step {
            verdict: Some(VerdictRule { evidence: Evidence::Receipt, covers_approved: false, proves: None }),
            ..with_arrows(arrows)
        }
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
        let reviewing = Step {
            verdict: None,
            review: Some(ReviewLoop { maker: "write".into(), max_rounds: 2, lessons: false, scaled: false }),
            ..review.clone()
        };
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
            Ok(StepReport { outcome: Some("ready".into()), verdict: None, decision: None, lesson: None })
        );
        assert_eq!(
            report(&plan, Some("maybe".into()), None, None),
            Err(super::super::follow(&plan, Some("maybe")).unwrap_err())
        );
        for v in [Verdict::Passed, Verdict::ChangesNeeded, Verdict::Failed] {
            assert_eq!(
                report(&plan, None, Some(v), None),
                Err(format!(
                    "Step \"Plan\" does not report a verdict; blocked is the only one it takes. {}",
                    crate::workflow::prompts::finish_line(&super::super::outcomes(&plan))
                )),
                "{v:?}"
            );
        }
        let unpicked = super::super::follow(&plan, None).unwrap_err();
        assert_eq!(report(&plan, None, None, Some(Verdict::Passed)), Err(unpicked), "a receipt is no outcome");
    }

    #[test]
    fn a_step_without_a_verdict_takes_blocked_alone_and_stops_the_run_for_the_user() {
        let mut plan = Step::bot("plan", "Plan", "b");
        plan.arrows = vec![arrow("write", Some("ready")), arrow("ask", Some("unclear"))];
        let blocked = verdict(Verdict::Blocked);
        assert_eq!(report(&plan, None, Some(Verdict::Blocked), None), Ok(blocked.clone()));
        assert_eq!(report(&plan, None, Some(Verdict::Blocked), Some(Verdict::Blocked)), Ok(blocked.clone()));
        assert_eq!(
            report(&plan, Some("ready".into()), Some(Verdict::Blocked), None),
            Err("Step \"Plan\" stops with --verdict blocked alone. Leave out --outcome.".into())
        );
        assert_eq!(
            report(&plan, None, Some(Verdict::Blocked), Some(Verdict::Passed)),
            Err("--verdict blocked differs from the receipt's verdict passed. Send one verdict.".into())
        );
        assert_eq!(visit_outcome(&plan, &blocked), Ok(None), "no arrow takes it");

        let run = gated_run();
        assert_eq!(
            after(&run, "write", blocked.clone(), &["write"], &ALL),
            Next::Pause(PauseReason::Verdict { step_id: "write".into(), verdict: Verdict::Blocked })
        );
        assert_eq!(
            after(&run, "ship", blocked, &["write", "review", "ship"], &ALL),
            Next::Pause(PauseReason::Verdict { step_id: "ship".into(), verdict: Verdict::Blocked }),
            "wherever its arrow leads"
        );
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
        let picked = |o: &str| StepReport { outcome: Some(o.into()), verdict: None, decision: None, lesson: None };
        assert_eq!(visit_outcome(&plan, &picked("ready")), Ok(Some("Ready".into())));
        assert!(visit_outcome(&plan, &picked("maybe")).is_err());
        plan.arrows.pop();
        assert_eq!(visit_outcome(&plan, &picked("anything")), Ok(None), "one arrow has no outcome to record");
    }

    #[test]
    fn a_verdict_steps_finish_names_where_each_verdict_leads() {
        let run = gated_run();
        let finish_of = |id: &str| finish(&run, &[], step(&run.def, id).unwrap());
        let ship = Some("Ship".to_string());
        assert_eq!(
            finish_of("review"),
            Finish::Verdict {
                arrows: vec![(Verdict::Passed, ship), (Verdict::ChangesNeeded, Some("Write".into()))],
                evidence: Evidence::None,
                round: None,
                lessons: false,
            }
        );
        assert_eq!(
            finish_of("last"),
            Finish::Verdict {
                arrows: vec![(Verdict::Passed, None)],
                evidence: Evidence::None,
                round: None,
                lessons: false
            }
        );
        assert_eq!(finish_of("write"), Finish::Outcomes(vec![]));
    }

    #[test]
    fn a_users_target_runs_only_the_target_check() {
        let mut run = gated_run();
        let so_far = visits_of(&["write", "review"]);
        assert_eq!(next(&run, &so_far, &[], &roster_of(&ALL), Gate::Target("review")), visit("review", 2));
        assert_eq!(next(&run, &so_far, &[], &roster_of(&ALL), Gate::Target(DONE)), Next::Finish);
        run.extra_visits.insert("review".into(), 1);
        let thrice = visits_of(&["write", "review", "write", "review", "write", "review"]);
        assert_eq!(next(&run, &thrice, &[], &roster_of(&ALL), Gate::Target("review")), visit("review", 4));
    }

    /// The gated run where Review reviews Write for up to 3 rounds, with Approve, an approval step:
    /// approved → Ship, changes_requested → Write.
    fn loop_run() -> WorkflowRun {
        let mut run = gated_run();
        run.def.steps[1].review =
            Some(ReviewLoop { maker: "write".into(), max_rounds: 3, lessons: false, scaled: false });
        run.def.steps.push(Step {
            kind: StepKind::Approval,
            arrows: vec![arrow("ship", Some(APPROVED)), arrow("write", Some(CHANGES_REQUESTED))],
            ..Step::bot("approve", "Approve", "")
        });
        run
    }

    /// Visits of `steps` that each handed in a result.
    fn history(steps: &[&str]) -> Vec<Visit> {
        let mut visits = visits_of(steps);
        for v in &mut visits {
            v.result_message = Some(format!("r{}", v.ord));
            v.ended_at = Some("t".into());
        }
        visits
    }

    /// Visits of `steps` that handed in their results, but the last, which is handing its result in.
    fn handing_in(steps: &[&str]) -> Vec<Visit> {
        let mut visits = history(steps);
        if let Some(open) = visits.last_mut() {
            (open.result_message, open.ended_at) = (None, None);
        }
        visits
    }

    fn reported(run: &WorkflowRun, step_id: &str, report: StepReport, visits: &[Visit]) -> Next {
        let step = step(&run.def, step_id).unwrap();
        next(run, visits, &[], &roster_of(&ALL), Gate::Result { step, report: &report, files: &[] })
    }

    fn changes() -> StepReport {
        verdict(Verdict::ChangesNeeded)
    }

    fn rounds_used(rounds: u32) -> Next {
        Next::Pause(PauseReason::ReviewRounds { step_id: "review".into(), rounds })
    }

    fn capped(step_id: &str) -> Next {
        Next::Pause(PauseReason::VisitCap { step_id: step_id.into() })
    }

    const THREE_ROUNDS: [&str; 6] = ["write", "review", "write", "review", "write", "review"];

    #[test]
    fn a_round_is_each_result_the_review_step_hands_in() {
        let run = loop_run();
        assert_eq!(reported(&run, "review", changes(), &handing_in(&["write", "review"])), visit("write", 2));
        let second = handing_in(&["write", "review", "write", "review"]);
        assert_eq!(reported(&run, "review", changes(), &second), visit("write", 3));
        let third = handing_in(&THREE_ROUNDS);
        assert_eq!(reported(&run, "review", changes(), &third), rounds_used(3));
        assert_eq!(reported(&run, "review", verdict(Verdict::Passed), &third), visit("ship", 1), "passed moves on");
    }

    #[test]
    fn rounds_and_visit_caps_start_afresh_after_an_ended_approval() {
        let run = loop_run();
        let mut steps = THREE_ROUNDS.to_vec();
        steps.extend(["approve", "write", "review"]);
        assert_eq!(reported(&run, "review", changes(), &handing_in(&steps)), visit("write", 5), "round 1 of the pass");
        steps.extend(["write", "review", "write", "review"]);
        assert_eq!(reported(&run, "review", changes(), &handing_in(&steps)), rounds_used(3));

        let mut approved = history(&[&THREE_ROUNDS[..], &["approve"]].concat());
        assert_eq!(next(&run, &approved, &[], &roster_of(&ALL), Gate::Target("write")), visit("write", 4));
        assert_eq!(next(&run, &approved[..6], &[], &roster_of(&ALL), Gate::Target("write")), capped("write"));
        approved.last_mut().unwrap().ended_at = None;
        assert_eq!(
            next(&run, &approved, &[], &roster_of(&ALL), Gate::Target("write")),
            capped("write"),
            "an approval still waiting has not ended its pass"
        );
    }

    #[test]
    fn the_rounds_stop_the_run_at_their_max_and_another_round_allows_one_more() {
        let mut run = loop_run();
        let third = handing_in(&THREE_ROUNDS);
        assert_eq!(reported(&run, "review", changes(), &third), rounds_used(3));
        run.extra_visits.insert("review".into(), 1);
        assert_eq!(reported(&run, "review", changes(), &third), visit("write", 4));
        assert_eq!(
            reported(&run, "write", StepReport::default(), &handing_in(&[&THREE_ROUNDS[..], &["write"]].concat())),
            visit("review", 4)
        );
        let fourth = handing_in(&[&THREE_ROUNDS[..], &["write", "review"]].concat());
        assert_eq!(reported(&run, "review", changes(), &fourth), rounds_used(4));
    }

    #[test]
    fn the_loop_arrow_is_exempt_from_the_visit_cap_and_other_arrows_are_not() {
        let mut run = loop_run();
        run.def.steps[1].review.as_mut().unwrap().max_rounds = 5;
        assert_eq!(reported(&run, "review", changes(), &handing_in(&THREE_ROUNDS)), visit("write", 4), "the loop");
        let rewritten = handing_in(&[&THREE_ROUNDS[..], &["write"]].concat());
        assert_eq!(
            reported(&run, "write", StepReport::default(), &rewritten),
            visit("review", 4),
            "a review step may run as many rounds as it allows"
        );
        run.def.steps[2].arrows = vec![arrow("write", None)];
        let shipped = handing_in(&[&THREE_ROUNDS[..], &["ship"]].concat());
        assert_eq!(reported(&run, "ship", StepReport::default(), &shipped), capped("write"), "another arrow");

        let mut asked = history(&THREE_ROUNDS);
        asked.last_mut().unwrap().verdict = Some(Verdict::ChangesNeeded);
        let target = |visits: &[Visit]| next(&run, visits, &[], &roster_of(&ALL), Gate::Target("write"));
        assert_eq!(target(&asked), visit("write", 4), "the user's another round takes the loop arrow");
        asked.last_mut().unwrap().verdict = Some(Verdict::Passed);
        assert_eq!(target(&asked), capped("write"), "after passed, Write is no longer looped back to");
    }

    fn roster_with(bot: &str, vendor: Option<&'static str>) -> Roster {
        let mut roster = roster_of(&ALL);
        roster.insert(bot.into(), Member { handle: bot.into(), vendor });
        roster
    }

    #[test]
    fn a_step_opens_whatever_ai_company_the_step_it_should_differ_from_uses() {
        let mut run = loop_run();
        run.def.steps[1].independent_of = vec!["write".into()];
        let written = handing_in(&["write"]);
        let write = step(&run.def, "write").unwrap();
        let report = StepReport::default();
        let from_write = |roster: &Roster| {
            next(&run, &written, &[], roster, Gate::Result { step: write, report: &report, files: &[] })
        };
        assert_eq!(from_write(&roster_of(&ALL)), visit("review", 1), "both bots use Anthropic");
        assert_eq!(from_write(&roster_with("b-review", None)), visit("review", 1), "Sonata can't tell one company");
        assert_eq!(from_write(&roster_with("b-review", Some("openai"))), visit("review", 1));
        assert_eq!(
            from_write(&roster_of(&["b-write", "b-ship"])),
            Next::Pause(PauseReason::BotMissing { step_id: "review".into() }),
            "a missing bot still holds the run"
        );
        let target = |roster: &Roster| next(&run, &written, &[], roster, Gate::Target("review"));
        assert_eq!(target(&roster_of(&ALL)), visit("review", 1), "the user's target too");
    }

    fn round_of(run: &WorkflowRun, visits: &[Visit], step_id: &str) -> Option<Round> {
        match finish(run, visits, step(&run.def, step_id).unwrap()) {
            Finish::Verdict { round, .. } => round,
            Finish::Outcomes(_) | Finish::Specification => None,
        }
    }

    #[test]
    fn a_review_steps_prompt_knows_whether_its_loop_keeps_lessons() {
        let lessons_of = |run: &WorkflowRun, id: &str| match finish(run, &[], step(&run.def, id).unwrap()) {
            Finish::Verdict { lessons, .. } => lessons,
            Finish::Outcomes(_) | Finish::Specification => panic!("{id} reports a verdict"),
        };
        let mut run = loop_run();
        assert!(!lessons_of(&run, "review"));
        run.def.steps[1].review.as_mut().unwrap().lessons = true;
        assert!(lessons_of(&run, "review"));
        assert!(!lessons_of(&run, "last"), "a verdict step that reviews nothing keeps none");
    }

    #[test]
    fn a_review_steps_prompt_has_the_round_of_its_open_or_next_visit() {
        let mut run = loop_run();
        assert_eq!(round_of(&run, &history(&["write"]), "review"), Some(Round { round: 1, max: 3 }));
        let open = handing_in(&["write", "review", "write", "review"]);
        assert_eq!(round_of(&run, &open, "review"), Some(Round { round: 2, max: 3 }));
        run.extra_visits.insert("review".into(), 1);
        let more = history(&[&THREE_ROUNDS[..], &["write"]].concat());
        assert_eq!(round_of(&run, &more, "review"), Some(Round { round: 4, max: 4 }));
        assert_eq!(round_of(&run, &more, "last"), None, "a verdict step that reviews nothing");
    }

    fn file(name: &str, sha256: &str, path: &str) -> Attachment {
        Attachment { sha256: Some(sha256.into()), name: name.into(), path: path.into(), repo_path: None }
    }

    /// An approval of `files` (name, hash) at `step_id`, its snapshots under /approved/<id>/.
    /// A receipt handed in with its files: it names `specs` as its specs and cites `logs` as its check's evidence.
    fn citing(specs: &[&Attachment], logs: &[&Attachment]) -> RecordedReceipt {
        let names = |files: &[&Attachment]| files.iter().map(|f| f.name.clone()).collect::<Vec<_>>();
        let report = serde_json::from_value(serde_json::json!({
            "version": 1, "stage": "implement_change", "verdict": "passed",
            "candidate": { "repository": "/repo", "worktree": "/repo/worktree", "branch": "feature",
                "base_sha": "a".repeat(40), "head_sha": "b".repeat(40), "dirty": false },
            "specs": names(specs).into_iter().map(|file| serde_json::json!({"id": file, "file": file})).collect::<Vec<_>>(),
            "checks": [{"name": "Tests", "command": "cargo test", "exit_code": 0, "status": "passed", "evidence": names(logs)}],
            "coverage": []
        }))
        .unwrap();
        let bound = specs.iter().chain(logs);
        RecordedReceipt {
            id: "receipt".into(),
            submitted_at: "2026-01-01T00:00:00Z".into(),
            bot_id: "bot".into(),
            session_id: "session".into(),
            provider: Provider::Claude,
            model: None,
            report,
            artifacts: bound
                .map(|f| crate::receipts::EvidenceBinding { reference: f.name.clone(), attachment: (*f).clone() })
                .collect(),
            stamp: None,
        }
    }

    #[test]
    fn a_results_deliverables_leave_out_the_files_its_receipt_cites_only_as_evidence() {
        let spec = file("spec.md", "s1", "/e/0/spec.md");
        let log = file("checks.log", "l1", "/e/1/checks.log");
        let notes = file("notes.md", "n1", "/e/2/notes.md");
        let bare = Attachment { sha256: None, name: "old.md".into(), path: "/inbox/old.md".into(), repo_path: None };
        let files = [spec.clone(), log.clone(), notes.clone(), bare];
        assert_eq!(deliverables(&files, &[citing(&[&spec], &[&log])]), [spec.clone(), notes.clone()]);
        assert_eq!(
            deliverables(&files, &[citing(&[&spec], &[&spec, &log])]),
            [spec.clone(), notes.clone()],
            "a spec stays"
        );
        assert_eq!(deliverables(&files, &[]), [spec, log, notes], "no receipt cites anything");
    }

    fn approval(id: &str, step_id: &str, status: ApprovalStatus, files: &[(&str, &str)]) -> Approval {
        Approval {
            id: id.into(),
            visit_id: format!("visit-{id}"),
            step_id: step_id.into(),
            source_visit_id: None,
            artifacts: files.iter().map(|(name, sha)| file(name, sha, &format!("/approved/{id}/{name}"))).collect(),
            replaces: None,
            resume_to: None,
            status,
            comment: None,
        }
    }

    /// The loop run with a second approval step, Approve API, after Approve in step order.
    fn approving_run() -> WorkflowRun {
        let mut run = loop_run();
        run.def.steps.push(Step {
            kind: StepKind::Approval,
            arrows: vec![arrow("ship", Some(APPROVED)), arrow("write", Some(CHANGES_REQUESTED))],
            ..Step::bot("approve_api", "Approve API", "")
        });
        run
    }

    fn ids(approvals: Vec<&Approval>) -> Vec<&str> {
        approvals.into_iter().map(|a| a.id.as_str()).collect()
    }

    #[test]
    fn each_approval_steps_latest_approved_one_stands_in_step_order() {
        let run = approving_run();
        let approvals = [
            approval("api-1", "approve_api", ApprovalStatus::Approved, &[("api.md", "a1")]),
            approval("spec-1", "approve", ApprovalStatus::Approved, &[("spec.md", "s1")]),
            approval("api-2", "approve_api", ApprovalStatus::Approved, &[("api.md", "a2")]),
            approval("spec-2", "approve", ApprovalStatus::ChangesRequested, &[("spec.md", "s2")]),
            approval("spec-3", "approve", ApprovalStatus::Waiting, &[("spec.md", "s3")]),
        ];
        assert_eq!(ids(standing(&run, &approvals)), vec!["spec-1", "api-2"]);
        let outdated = [
            approval("spec-1", "approve", ApprovalStatus::Outdated, &[("spec.md", "s1")]),
            approval("api-1", "approve_api", ApprovalStatus::Withdrawn, &[("api.md", "a1")]),
        ];
        assert!(standing(&run, &outdated).is_empty());
    }

    #[test]
    fn a_file_back_with_another_hash_outdates_its_approval_with_the_newest_version_of_each_file() {
        let run = approving_run();
        let approvals =
            [approval("spec-1", "approve", ApprovalStatus::Approved, &[("spec.md", "s1"), ("api.md", "a1")])];
        let changed = file("spec.md", "s9", "/evidence/9/spec.md");
        let files = [file("notes.md", "n1", "/evidence/9/notes.md"), changed.clone()];
        assert_eq!(
            stale(&run, &approvals, &files, Some("last")),
            Some(Stale {
                approval_id: "spec-1".into(),
                step_id: "approve".into(),
                by: changed.clone(),
                artifacts: vec![changed, approvals[0].artifacts[1].clone()],
                changed: vec!["spec.md".into()],
            })
        );
    }

    #[test]
    fn the_same_hash_another_name_or_no_hash_outdates_nothing() {
        let run = approving_run();
        let approvals = [approval("spec-1", "approve", ApprovalStatus::Approved, &[("spec.md", "s1")])];
        let none = |files: &[Attachment]| stale(&run, &approvals, files, Some("last"));
        assert_eq!(none(&[file("spec.md", "s1", "/evidence/2/spec.md")]), None, "the same version, copied again");
        assert_eq!(none(&[file("SPEC.md", "s9", "/evidence/2/SPEC.md")]), None, "another name");
        assert_eq!(
            none(&[Attachment { sha256: None, name: "spec.md".into(), path: "/spec.md".into(), repo_path: None }]),
            None
        );
        assert_eq!(none(&[]), None);
        let unapproved = [approval("spec-1", "approve", ApprovalStatus::ChangesRequested, &[("spec.md", "s1")])];
        assert_eq!(stale(&run, &unapproved, &[file("spec.md", "s9", "/e/spec.md")], None), None, "nothing stands");
    }

    #[test]
    fn a_version_any_standing_approval_has_is_approved() {
        let run = approving_run();
        let approvals = [
            approval("spec-1", "approve", ApprovalStatus::Approved, &[("spec.md", "s1")]),
            approval("api-1", "approve_api", ApprovalStatus::Approved, &[("spec.md", "s5")]),
        ];
        assert_eq!(stale(&run, &approvals, &[file("spec.md", "s5", "/e/spec.md")], None), None);
        let other = stale(&run, &approvals, &[file("spec.md", "s7", "/e/spec.md")], None);
        assert_eq!(other.map(|s| s.approval_id), Some("spec-1".into()), "both are stale; Approve comes first");
    }

    #[test]
    fn stale_approvals_come_one_at_a_time_in_step_order_and_one_at_the_target_is_not_asked_twice() {
        let run = approving_run();
        let mut approvals = vec![
            approval("api-1", "approve_api", ApprovalStatus::Approved, &[("api.md", "a1")]),
            approval("spec-1", "approve", ApprovalStatus::Approved, &[("spec.md", "s1")]),
        ];
        let files = [file("api.md", "a9", "/e/api.md"), file("spec.md", "s9", "/e/spec.md")];
        let first = |approvals: &[Approval], to| stale(&run, approvals, &files, to).map(|s| s.approval_id);
        assert_eq!(first(&approvals, None), Some("spec-1".into()));
        assert_eq!(first(&approvals, Some("approve")), Some("api-1".into()), "the run goes on to Approve anyway");
        approvals[1].status = ApprovalStatus::Outdated;
        approvals.push(approval("spec-2", "approve", ApprovalStatus::Approved, &[("spec.md", "s9")]));
        assert_eq!(first(&approvals, None), Some("api-1".into()), "the user approved the new spec.md");
    }

    /// `name` with hash `sha256`, snapshotted from `repo_path` in the delivery's copy of the code.
    fn placed(name: &str, sha256: &str, repo_path: &str) -> Attachment {
        Attachment { repo_path: Some(repo_path.into()), ..file(name, sha256, &format!("/e/{repo_path}")) }
    }

    /// The file at `repo_path` is gone from the copy, or is no longer a plain file there.
    fn removed(name: &str, repo_path: &str) -> Attachment {
        Attachment { sha256: None, name: name.into(), path: String::new(), repo_path: Some(repo_path.into()) }
    }

    /// One standing approval, at Approve, of `files`.
    fn approved_files(files: Vec<Attachment>) -> [Approval; 1] {
        [Approval { artifacts: files, ..approval("spec-1", "approve", ApprovalStatus::Approved, &[]) }]
    }

    fn stale_by(by: &Attachment, artifacts: Vec<Attachment>) -> Option<Stale> {
        Some(Stale {
            approval_id: "spec-1".into(),
            step_id: "approve".into(),
            by: by.clone(),
            artifacts,
            changed: vec![by.name.clone()],
        })
    }

    #[test]
    fn a_files_place_in_the_code_tells_it_apart_before_its_name() {
        let spec = placed("spec.md", "s1", "docs/spec.md");
        assert!(same_file(&spec, &placed("Spec.md", "s9", "docs/spec.md")), "the same place");
        assert!(!same_file(&spec, &placed("spec.md", "s1", "api/spec.md")), "another place");
        assert!(same_file(&spec, &file("spec.md", "s9", "/bot/spec.md")), "no place: by name");
        assert!(!same_file(&file("spec.md", "s1", "/a/spec.md"), &file("api.md", "s1", "/a/api.md")));
        let run = approving_run();
        let approvals = approved_files(vec![spec]);
        let elsewhere = [placed("spec.md", "s9", "api/spec.md")];
        assert_eq!(stale(&run, &approvals, &elsewhere, None), None, "another file of that name");
        let edited = placed("spec.md", "s9", "docs/spec.md");
        assert_eq!(stale(&run, &approvals, &[edited.clone()], None), stale_by(&edited, vec![edited.clone()]));
    }

    #[test]
    fn two_approved_files_of_one_name_in_different_folders_do_not_stand_for_each_other() {
        let run = approving_run();
        let (a, b) = (placed("mod.rs", "m1", "src/a/mod.rs"), placed("mod.rs", "m2", "src/b/mod.rs"));
        let approvals = approved_files(vec![a.clone(), b.clone()]);
        let b_as_a = placed("mod.rs", "m1", "src/b/mod.rs");
        assert_eq!(
            stale(&run, &approvals, &[b_as_a.clone()], None),
            stale_by(&b_as_a, vec![a.clone(), b_as_a.clone()]),
            "src/a's version is not approved for src/b, and src/a is not changed"
        );
        assert_eq!(stale(&run, &approvals, &[a, b], None), None);
    }

    #[test]
    fn a_removed_file_is_stale_and_left_out_of_what_the_user_approves_again() {
        let run = approving_run();
        let (spec, api) = (placed("spec.md", "s1", "docs/spec.md"), placed("api.md", "a1", "docs/api.md"));
        let approvals = approved_files(vec![spec, api.clone()]);
        let gone = removed("spec.md", "docs/spec.md");
        assert_eq!(stale(&run, &approvals, &[gone.clone()], Some("last")), stale_by(&gone, vec![api.clone()]));
        let handed_in = placed("spec.md", "s2", "docs/spec.md");
        assert_eq!(
            stale(&run, &approvals, &[handed_in, gone.clone()], None),
            stale_by(&gone, vec![api]),
            "the copy on disk comes last and wins"
        );
        assert_eq!(stale(&run, &approvals, &[removed("notes.md", "docs/notes.md")], None), None, "never approved");
    }

    fn checked(
        run: &WorkflowRun,
        step_id: &str,
        report: StepReport,
        approvals: &[Approval],
        files: &[Attachment],
    ) -> Next {
        let step = step(&run.def, step_id).unwrap();
        let visits = handing_in(
            &["write", "approve", "ship"][..=["write", "approve", "ship"].iter().position(|s| *s == step_id).unwrap()],
        );
        next(run, &visits, approvals, &roster_of(&ALL), Gate::Result { step, report: &report, files })
    }

    fn approve_at(step_id: &str, n: u32) -> Next {
        Next::Approve(Ask { step_id: step_id.into(), n, resume_to: None, stale: None })
    }

    #[test]
    fn a_route_to_an_approval_step_asks_the_user_whatever_the_bots() {
        let mut run = loop_run();
        run.def.steps[0].arrows = vec![arrow("approve", None)];
        assert_eq!(checked(&run, "write", StepReport::default(), &[], &[]), approve_at("approve", 1));
        let again = history(&["write", "approve", "write"]);
        assert_eq!(next(&run, &again, &[], &Roster::new(), Gate::Target("approve")), approve_at("approve", 2));
    }

    #[test]
    fn a_result_that_changes_an_approved_file_asks_again_before_the_run_goes_on() {
        let run = loop_run();
        let approvals = [approval("spec-1", "approve", ApprovalStatus::Approved, &[("spec.md", "s1")])];
        let changed = [file("spec.md", "s9", "/e/spec.md")];
        let expected = |resume_to: &str| {
            Next::Approve(Ask {
                step_id: "approve".into(),
                n: 2,
                resume_to: Some(resume_to.into()),
                stale: stale(&run, &approvals, &changed, None),
            })
        };
        assert!(stale(&run, &approvals, &changed, None).is_some());
        assert_eq!(checked(&run, "ship", StepReport::default(), &approvals, &changed), expected("last"));
        let mut last = run.clone();
        last.def.steps[2].arrows.clear();
        assert_eq!(
            checked(&last, "ship", StepReport::default(), &approvals, &changed),
            expected(DONE),
            "never finishes"
        );
        let same = [file("spec.md", "s1", "/e/spec.md")];
        assert_eq!(checked(&run, "ship", StepReport::default(), &approvals, &same), visit("last", 1));
    }

    #[test]
    fn freshness_comes_after_the_verdict_and_the_rounds() {
        let run = loop_run();
        let approvals = [approval("spec-1", "approve", ApprovalStatus::Approved, &[("spec.md", "s1")])];
        let changed = [file("spec.md", "s9", "/e/spec.md")];
        let review = step(&run.def, "review").unwrap();
        let blocked = verdict(Verdict::Blocked);
        let from = Gate::Result { step: review, report: &blocked, files: &changed };
        let visits = handing_in(&["write", "review"]);
        assert_eq!(
            next(&run, &visits, &approvals, &roster_of(&ALL), from),
            Next::Pause(PauseReason::Verdict { step_id: "review".into(), verdict: Verdict::Blocked })
        );
        let asked = changes();
        let third = handing_in(&THREE_ROUNDS);
        let from = Gate::Result { step: review, report: &asked, files: &changed };
        assert_eq!(next(&run, &third, &approvals, &roster_of(&ALL), from), rounds_used(3));
    }

    #[test]
    fn an_approved_change_checks_the_results_files_again_then_goes_on() {
        let run = approving_run();
        let files = [file("spec.md", "s9", "/e/spec.md"), file("api.md", "a9", "/e/api.md")];
        let mut approvals = vec![
            approval("spec-1", "approve", ApprovalStatus::Outdated, &[("spec.md", "s1")]),
            approval("api-1", "approve_api", ApprovalStatus::Approved, &[("api.md", "a1")]),
            approval("spec-2", "approve", ApprovalStatus::Approved, &[("spec.md", "s9")]),
        ];
        let visits = history(&["write", "approve", "ship", "approve"]);
        let fresh = |approvals: &[Approval]| {
            next(&run, &visits, approvals, &roster_of(&ALL), Gate::Fresh { to: "last", files: &files })
        };
        assert_eq!(
            fresh(&approvals),
            Next::Approve(Ask {
                step_id: "approve_api".into(),
                n: 1,
                resume_to: Some("last".into()),
                stale: stale(&run, &approvals, &files, Some("last")),
            })
        );
        approvals[1].status = ApprovalStatus::Outdated;
        approvals.push(approval("api-2", "approve_api", ApprovalStatus::Approved, &[("api.md", "a9")]));
        assert_eq!(fresh(&approvals), visit("last", 1));
    }

    fn recoverable() -> DecisionRequest {
        DecisionRequest { question: "Should deleted notes be recoverable?".into(), options: vec!["Yes".into()] }
    }

    #[test]
    fn a_question_stops_the_run_before_any_other_check() {
        let run = loop_run();
        let approvals = [approval("spec-1", "approve", ApprovalStatus::Approved, &[("spec.md", "s1")])];
        let changed = [file("spec.md", "s9", "/e/spec.md")];
        let review = step(&run.def, "review").unwrap();
        let cases = [
            (verdict(Verdict::Passed), handing_in(&["write", "review"])),
            (verdict(Verdict::Blocked), handing_in(&["write", "review"])),
            (changes(), handing_in(&THREE_ROUNDS)),
        ];
        for (report, visits) in cases {
            let report = StepReport { decision: Some(recoverable()), ..report };
            let from = Gate::Result { step: review, report: &report, files: &changed };
            assert_eq!(
                next(&run, &visits, &approvals, &roster_of(&ALL), from),
                Next::Decide(recoverable()),
                "{:?}",
                report.verdict
            );
        }
    }

    /// Visits of `steps` that each handed in a result; the last reported `v` and asked the user.
    fn asked(run: &WorkflowRun, steps: &[&str], v: Verdict) -> (Vec<Visit>, Visit) {
        let mut visits = history(steps);
        let last = visits.last_mut().unwrap();
        last.verdict = Some(v);
        last.outcome = visit_outcome(step(&run.def, &last.step_id).unwrap(), &verdict(v)).unwrap();
        let last = last.clone();
        (visits, last)
    }

    fn answer(run: &mut WorkflowRun, asked: (Vec<Visit>, Visit), approvals: &[Approval]) -> (Next, Option<String>) {
        answered(run, &asked.0, approvals, &roster_of(&ALL), &asked.1, &[file("spec.md", "s9", "/e/spec.md")])
    }

    #[test]
    fn an_answer_routes_the_result_along_its_verdict() {
        let mut run = loop_run();
        let passed = asked(&run, &["write", "review"], Verdict::Passed);
        assert_eq!(answer(&mut run, passed, &[]), (visit("ship", 1), None));
        let second = asked(&run, &["write", "review", "write", "review"], Verdict::ChangesNeeded);
        assert_eq!(answer(&mut run, second, &[]), (visit("write", 3), None), "round 2 of 3 needs no other round");
        assert!(run.extra_visits.is_empty(), "{:?}", run.extra_visits);
    }

    #[test]
    fn an_answer_to_a_verdict_without_an_arrow_asks_the_step_again() {
        let mut run = loop_run();
        let blocked = asked(&run, &["write", "review"], Verdict::Blocked);
        assert_eq!(answer(&mut run, blocked, &[]), (visit("review", 2), Some("review".into())));
        assert_eq!(run.extra_visits.get("review"), Some(&1));
        let mut capped = loop_run();
        let thrice = asked(&capped, &["write", "review", "write", "review", "write", "review"], Verdict::Failed);
        assert_eq!(answer(&mut capped, thrice, &[]), (visit("review", 4), Some("review".into())), "past its cap");
    }

    #[test]
    fn an_answer_at_the_last_round_allows_one_more() {
        let mut run = loop_run();
        let third = asked(&run, &THREE_ROUNDS, Verdict::ChangesNeeded);
        assert_eq!(answer(&mut run, third, &[]), (visit("write", 4), Some("review".into())));
        assert_eq!(run.extra_visits.get("review"), Some(&1));
    }

    #[test]
    fn an_answered_result_still_meets_the_approvals_it_outdates() {
        let mut run = loop_run();
        let approvals = [approval("spec-1", "approve", ApprovalStatus::Approved, &[("spec.md", "s1")])];
        let changed = [file("spec.md", "s9", "/e/spec.md")];
        let passed = asked(&run, &["write", "review"], Verdict::Passed);
        assert_eq!(
            answer(&mut run, passed, &approvals),
            (
                Next::Approve(Ask {
                    step_id: "approve".into(),
                    n: 1,
                    resume_to: Some("ship".into()),
                    stale: stale(&run, &approvals, &changed, Some("ship")),
                }),
                None
            )
        );
    }

    fn shown(run: &WorkflowRun, visits: &[Visit]) -> Option<(String, u32, u32)> {
        loop_round(run, visits).map(|(step, round)| (step.id.clone(), round.round, round.max))
    }

    const CN: Verdict = Verdict::ChangesNeeded;

    /// Visits of `steps` that each handed in a result, those of Review and Check with `verdicts` in order.
    fn judged(steps: &[&str], verdicts: &[Verdict]) -> Vec<Visit> {
        let mut visits = history(steps);
        let reviews = visits.iter_mut().filter(|v| v.step_id == "review" || v.step_id == "check");
        for (v, verdict) in reviews.zip(verdicts) {
            v.verdict = Some(*verdict);
        }
        visits
    }

    /// `visits` with the last one open, handing its result in.
    fn opened(mut visits: Vec<Visit>) -> Vec<Visit> {
        if let Some(open) = visits.last_mut() {
            (open.result_message, open.ended_at, open.verdict) = (None, None, None);
        }
        visits
    }

    fn paused_at(run: &WorkflowRun, pause: PauseReason) -> WorkflowRun {
        WorkflowRun { status: RunStatus::Paused, pause: Some(pause), ..run.clone() }
    }

    #[test]
    fn a_run_shows_its_round_while_the_loop_runs_or_waits_on_its_rounds() {
        let mut run = loop_run();
        let review = |round, max| Some(("review".to_string(), round, max));
        assert_eq!(shown(&run, &handing_in(&["write"])), None, "no round before the first review");
        assert_eq!(shown(&run, &handing_in(&["write", "review"])), review(1, 3));
        let sent_back = opened(judged(&["write", "review", "write"], &[CN]));
        assert_eq!(shown(&run, &sent_back), review(2, 3), "the maker works on round 2");
        let passed = opened(judged(&["write", "review", "ship"], &[Verdict::Passed]));
        assert_eq!(shown(&run, &passed), None, "the loop is over");
        run.status = RunStatus::Paused;
        run.pause = Some(PauseReason::ReviewRounds { step_id: "review".into(), rounds: 3 });
        assert_eq!(shown(&run, &history(&THREE_ROUNDS)), review(3, 3));
        run.extra_visits.insert("review".into(), 2);
        assert_eq!(shown(&run, &history(&THREE_ROUNDS)), review(3, 5), "max counts the rounds the user allowed");
        run.pause = Some(PauseReason::NoResult { step_id: "review".into() });
        assert_eq!(shown(&run, &handing_in(&["write", "review"])), review(1, 5), "Review ended without its result");
    }

    /// The loop that sent the work back to Write, and the round Write works on.
    fn reworked(run: &WorkflowRun, visits: &[Visit], handed: Option<&Visit>) -> Option<(String, u32, u32)> {
        let write = step(&run.def, "write").unwrap();
        rework_round(run, visits, write, handed).map(|(step, round)| (step.id.clone(), round.round, round.max))
    }

    /// The last of `visits`, handing its result in, as Sonata records it with `verdict`.
    fn recorded(visits: &[Visit], verdict: Verdict) -> Visit {
        let open = visits.last().unwrap().clone();
        Visit { result_message: Some("now".into()), ended_at: Some("t".into()), verdict: Some(verdict), ..open }
    }

    #[test]
    fn the_maker_works_on_the_round_whose_changes_needed_the_pause_check_stops_the_run_on() {
        let mut run = loop_run();
        let review = |round, max| Some(("review".to_string(), round, max));
        for (steps, round) in [(&THREE_ROUNDS[..2], 2), (&THREE_ROUNDS[..4], 3)] {
            // As Review hands its changes_needed in, its visit is still open.
            let visits = handing_in(steps);
            assert_eq!(reported(&run, "review", changes(), &visits), visit("write", round), "the work goes back");
            assert_eq!(reworked(&run, &visits, Some(&recorded(&visits, CN))), review(round, 3));
            assert_eq!(reworked(&run, &visits, None), None, "Review's open visit sent nothing back yet");
            let sent_back = judged(steps, &[CN, CN][..steps.len() / 2]);
            assert_eq!(reworked(&run, &sent_back, None), review(round, 3), "the same, once recorded");
            assert_eq!(shown(&run, &opened(judged(&[steps, &["write"][..]].concat(), &[CN, CN]))), review(round, 3));
        }
        assert_eq!(reported(&run, "review", changes(), &handing_in(&THREE_ROUNDS)), rounds_used(3), "after round 3");
        run.extra_visits.insert("review".into(), 1);
        let another = judged(&THREE_ROUNDS, &[CN; 3]);
        assert_eq!(reworked(&run, &another, None), review(4, 4), "the round the user allowed");

        let run = loop_run();
        assert_eq!(reworked(&run, &[], None), None, "the first visit");
        let passed = handing_in(&["write", "review"]);
        assert_eq!(reworked(&run, &passed, Some(&recorded(&passed, Verdict::Passed))), None, "Review passed it");
        let requested = judged(&["write", "review", "approve"], &[Verdict::Passed]);
        assert_eq!(reworked(&run, &requested, None), None, "the user's request for changes has no rounds");
        let run = two_loops();
        let check = handing_in(&["write", "review", "check"]);
        let sent_back = Some(("check".to_string(), 2, 2));
        assert_eq!(reworked(&run, &check, Some(&recorded(&check, CN))), sent_back, "Check's loop, not Review's");
    }

    #[test]
    fn a_run_waiting_at_a_review_step_shows_the_round_of_its_visit_whatever_it_waits_for() {
        let run = loop_run();
        let review = |round| Some(("review".to_string(), round, 3));
        let twice = ["write", "review", "write", "review"];
        let blocked = paused_at(&run, PauseReason::Verdict { step_id: "review".into(), verdict: Verdict::Blocked });
        assert_eq!(shown(&blocked, &judged(&twice, &[CN, Verdict::Blocked])), review(2), "a verdict without an arrow");
        let asked = paused_at(&run, PauseReason::Decision { step_id: "review".into(), decision_id: "d1".into() });
        assert_eq!(shown(&asked, &judged(&twice, &[CN, CN])), review(2), "a question");
        let pair = PauseReason::NotIndependent { step_id: "review".into(), other_step_id: "write".into() };
        let not_independent = paused_at(&run, pair);
        assert_eq!(shown(&not_independent, &history(&["write"])), review(1), "before its first visit opens");
        let rewritten = judged(&["write", "review", "write"], &[CN]);
        assert_eq!(shown(&not_independent, &rewritten), review(2), "before its next visit opens");
        let missing = paused_at(&run, PauseReason::BotMissing { step_id: "review".into() });
        assert_eq!(shown(&missing, &opened(judged(&twice, &[CN]))), review(2), "its visit still open");
    }

    #[test]
    fn a_run_waiting_at_the_maker_shows_the_round_it_works_on_once_the_review_sent_the_work_back() {
        let run = loop_run();
        let review = |round| Some(("review".to_string(), round, 3));
        let no_result = paused_at(&run, PauseReason::NoResult { step_id: "write".into() });
        assert_eq!(shown(&no_result, &opened(judged(&["write", "review", "write"], &[CN]))), review(2));
        assert_eq!(shown(&no_result, &handing_in(&["write"])), None, "before the first review");
        let asked = paused_at(&run, PauseReason::Decision { step_id: "write".into(), decision_id: "d1".into() });
        assert_eq!(shown(&asked, &judged(&["write", "review", "write"], &[CN])), review(2), "the maker's question");
        let pair = PauseReason::NotIndependent { step_id: "write".into(), other_step_id: "review".into() };
        assert_eq!(shown(&paused_at(&run, pair), &judged(&["write", "review"], &[CN])), review(2), "before it opens");
        let capped = paused_at(&run, PauseReason::VisitCap { step_id: "write".into() });
        let shipped = judged(&["write", "review", "ship"], &[Verdict::Passed]);
        assert_eq!(shown(&capped, &shipped), None, "Ship sent the work back, not Review");
        let approval = paused_at(&run, PauseReason::Approval { step_id: "approve".into() });
        assert_eq!(shown(&approval, &opened(judged(&["write", "review", "approve"], &[Verdict::Passed]))), None);
        let finished = WorkflowRun { status: RunStatus::Finished, ..run.clone() };
        assert_eq!(shown(&finished, &judged(&["write", "review"], &[CN])), None);
    }

    /// The loop run where Review's passed goes to Check, which reviews Write again for up to 2 rounds: passed → Ship.
    fn two_loops() -> WorkflowRun {
        let mut run = loop_run();
        run.def.steps[1].arrows = vec![arrow("check", Some("passed")), arrow("write", Some("changes_needed"))];
        let check = with_arrows(vec![arrow("ship", Some("passed")), arrow("write", Some("changes_needed"))]);
        run.def.steps.push(Step {
            id: "check".into(),
            name: "Check".into(),
            bot_id: "b-review".into(),
            review: Some(ReviewLoop { maker: "write".into(), max_rounds: 2, lessons: false, scaled: false }),
            ..check
        });
        run
    }

    #[test]
    fn after_continue_anyway_a_run_shows_a_round_only_while_it_is_in_a_loop() {
        // Review's third changes_needed was overridden: the run went on along its passed arrow.
        let steps = |more: &[&'static str]| [&THREE_ROUNDS[..], more].concat();
        let run = two_loops();
        let check = |round| Some(("check".to_string(), round, 2));
        assert_eq!(shown(&run, &opened(judged(&steps(&["check"]), &[CN; 3]))), check(1));
        let pair = PauseReason::NotIndependent { step_id: "check".into(), other_step_id: "write".into() };
        assert_eq!(shown(&paused_at(&run, pair), &judged(&THREE_ROUNDS, &[CN; 3])), check(1), "Check can't open yet");
        let sent_back = opened(judged(&steps(&["check", "write"]), &[CN; 4]));
        assert_eq!(shown(&run, &sent_back), check(2), "Write works on Check's changes, not Review's");
        assert_eq!(shown(&run, &opened(judged(&steps(&["check", "write", "check"]), &[CN; 4]))), check(2));
        let passed = [CN, CN, CN, CN, Verdict::Passed];
        let shipped = opened(judged(&steps(&["check", "write", "check", "ship"]), &passed));
        assert_eq!(shown(&run, &shipped), None, "the run left the loops");

        let mut run = loop_run();
        run.def.steps[2].arrows = vec![arrow("write", None)];
        assert_eq!(shown(&run, &opened(judged(&steps(&["ship"]), &[CN; 3]))), None, "the run left the loop for Ship");
        let rewritten = opened(judged(&steps(&["ship", "write"]), &[CN; 3]));
        assert_eq!(shown(&run, &rewritten), None, "Ship sent the work back, not Review");
    }

    #[test]
    fn the_companies_now_name_a_bot_sonata_cant_tell_before_a_company_both_use() {
        let run = gated_run();
        let (write, review) = (&run.def.steps[0], &run.def.steps[1]);
        let now = |roster: &Roster| companies_now(roster, review, write);
        assert_eq!(now(&roster_of(&ALL)), IndependenceNow::SameCompany { vendor: "Anthropic".into() });
        assert_eq!(now(&roster_with("b-review", Some("openai"))), IndependenceNow::Fixed);
        assert_eq!(now(&roster_with("b-write", None)), IndependenceNow::Unknown { bot: "b-write".into() });
        let mut neither = roster_with("b-write", None);
        neither.insert("b-review".into(), Member { handle: "b-review".into(), vendor: None });
        assert_eq!(now(&neither), IndependenceNow::Unknown { bot: "b-review".into() }, "the step's own bot first");
        assert_eq!(now(&Roster::new()), IndependenceNow::Unknown { bot: String::new() }, "a removed bot");
    }

    /// A receipt handed in with `spec` as spec reference `id` and `log` as its check's evidence, covering the
    /// requirements `passed` of `id` as passed and `failed` as failed.
    fn covering(id: &str, spec: &Attachment, log: &Attachment, passed: &[&str], failed: &[&str]) -> RecordedReceipt {
        let mut receipt = citing(&[spec], &[log]);
        receipt.report.specs[0].id = id.into();
        let entry = |requirement: &&str, status: &str| {
            serde_json::from_value(serde_json::json!({
                "spec_id": id, "requirement_id": requirement, "status": status, "evidence": [log.name],
                "reason": "It does not."
            }))
            .unwrap()
        };
        let passed = passed.iter().map(|r| entry(r, "passed"));
        receipt.report.coverage = passed.chain(failed.iter().map(|r| entry(r, "failed"))).collect();
        receipt
    }

    const NOTES: &str = "# Notes\n\n## Acceptance Criteria\n\n- **R1:** Notes save.\n- **R2:** Notes sync.\n\
                         - **R3:** Notes export.\n";

    fn approved_notes() -> Vec<(Attachment, String)> {
        vec![(file("notes.md", "n1", "/approved/a1/notes.md"), NOTES.to_string())]
    }

    fn checker(covers_approved: bool) -> Step {
        let rule = VerdictRule { evidence: Evidence::Receipt, covers_approved, proves: None };
        Step {
            verdict: Some(rule),
            ..with_arrows(vec![arrow(DONE, Some("passed")), arrow("write", Some("changes_needed"))])
        }
    }

    #[test]
    fn only_a_passed_verdict_of_a_step_that_covers_the_approved_requirements_is_checked() {
        assert!(must_cover(&checker(true), Some(Verdict::Passed)));
        for v in [Verdict::ChangesNeeded, Verdict::Blocked, Verdict::Failed] {
            assert!(!must_cover(&checker(true), Some(v)), "{v:?}");
        }
        assert!(!must_cover(&checker(true), None));
        assert!(!must_cover(&checker(false), Some(Verdict::Passed)));
        assert!(!must_cover(&with_arrows(vec![]), Some(Verdict::Passed)));
    }

    #[test]
    fn a_passed_verdict_covers_every_approved_requirement_under_the_spec_bound_to_its_approved_version() {
        let (spec, log) = (file("notes.md", "n1", "/e/1/notes.md"), file("checks.log", "l1", "/e/1/checks.log"));
        let all = covering("notes", &spec, &log, &["R1", "R2", "R3"], &[]);
        assert_eq!(coverage(&approved_notes(), Some(&all)), Ok(()));
        let missing = "A passed verdict here must cover every requirement the user approved. Missing:";
        let some = covering("notes", &spec, &log, &["R1"], &["R3"]);
        assert_eq!(coverage(&approved_notes(), Some(&some)), Err(format!("{missing} notes:R2, notes:R3.")));
        let named = covering("delivery", &spec, &log, &["R2"], &[]);
        assert_eq!(
            coverage(&approved_notes(), Some(&named)),
            Err(format!("{missing} delivery:R1, delivery:R3.")),
            "named by the receipt's spec ID"
        );
        assert_eq!(coverage(&approved_notes(), None), Err(format!("{missing} notes:R1, notes:R2, notes:R3.")));
        let twice = [approved_notes(), approved_notes()].concat();
        assert_eq!(coverage(&twice, Some(&all)), Ok(()), "one version approved twice is counted once");
    }

    #[test]
    fn a_spec_cited_at_another_version_covers_nothing() {
        let (newer, log) = (file("notes.md", "n2", "/e/1/notes.md"), file("checks.log", "l1", "/e/1/checks.log"));
        let other = covering("notes", &newer, &log, &["R1", "R2", "R3"], &[]);
        assert_eq!(
            coverage(&approved_notes(), Some(&other)),
            Err("A passed verdict here must cover every requirement the user approved. Missing: notes:R1, notes:R2, \
                 notes:R3."
                .into())
        );
    }

    #[test]
    fn unreadable_requirement_bullets_refuse_with_the_parsers_message() {
        let broken = "## Acceptance Criteria\n- **R1:** Notes save.\n- R2: Notes sync.\n";
        let approved = [(file("notes.md", "n1", "/approved/a1/notes.md"), broken.to_string())];
        let (spec, log) = (file("notes.md", "n1", "/e/1/notes.md"), file("checks.log", "l1", "/e/1/checks.log"));
        let receipt = covering("notes", &spec, &log, &["R1"], &[]);
        assert_eq!(
            coverage(&approved, Some(&receipt)),
            Err("The approved file notes.md has requirement bullets Sonata can't read: Write each requirement as \
                 `- **R1:** ...`; found `- R2: Notes sync.`. Hand in blocked and say so."
                .into())
        );
        assert_eq!(verified(&approved, &receipt), None);
    }

    #[test]
    fn an_approved_file_without_criteria_has_nothing_to_cover() {
        let approved = [(file("scope.md", "s1", "/approved/a1/scope.md"), "# Scope\n\nThe API only.\n".to_string())];
        let log = file("checks.log", "l1", "/e/1/checks.log");
        let receipt = citing(&[], &[&log]);
        assert_eq!(coverage(&approved, Some(&receipt)), Ok(()));
        assert_eq!(coverage(&[], None), Ok(()), "nothing approved");
        assert_eq!(verified(&approved, &receipt), Some(Verified { passed: 0, total: 0 }));
    }

    #[test]
    fn verified_counts_the_approved_requirements_a_receipt_covers_as_check_2_does() {
        let (spec, log) = (file("notes.md", "n1", "/e/1/notes.md"), file("checks.log", "l1", "/e/1/checks.log"));
        let all = covering("notes", &spec, &log, &["R1", "R2", "R3"], &[]);
        assert_eq!(verified(&approved_notes(), &all), Some(Verified { passed: 3, total: 3 }));
        let some = covering("notes", &spec, &log, &["R2", "R9"], &["R3"]);
        assert_eq!(verified(&approved_notes(), &some), Some(Verified { passed: 1, total: 3 }));
        let newer = file("notes.md", "n2", "/e/1/notes.md");
        let other = covering("notes", &newer, &log, &["R1", "R2", "R3"], &[]);
        assert_eq!(verified(&approved_notes(), &other), Some(Verified { passed: 0, total: 3 }));
    }

    const PASSED: Verdict = Verdict::Passed;

    /// Review's three rounds, its last passed, then Check's changes_needed: the work is back at Write.
    const FIRST_CHECK: [&str; 7] = ["write", "review", "write", "review", "write", "review", "check"];
    const FIRST_VERDICTS: [Verdict; 4] = [CN, CN, PASSED, CN];

    /// `FIRST_CHECK`, then `more`, Review and Check judging `verdicts` after the first four.
    fn after_first_check(more: &[&str], verdicts: &[Verdict]) -> Vec<Visit> {
        judged(&[&FIRST_CHECK[..], more].concat(), &[&FIRST_VERDICTS[..], verdicts].concat())
    }

    #[test]
    fn a_later_loops_send_back_gives_the_earlier_loop_fresh_rounds() {
        let run = two_loops();
        let rewritten = opened(after_first_check(&["write", "review"], &[]));
        assert_eq!(reported(&run, "review", changes(), &rewritten), visit("write", 5), "round 1 of 3 again");
        let third = opened(after_first_check(&["write", "review", "write", "review", "write", "review"], &[CN, CN]));
        assert_eq!(reported(&run, "review", changes(), &third), rounds_used(3), "Review's own rounds still count");
        assert_eq!(reported(&run, "review", verdict(PASSED), &third), visit("check", 2));
    }

    #[test]
    fn an_earlier_loops_send_back_does_not_restart_the_later_loop() {
        let run = two_loops();
        let second = opened(after_first_check(&["write", "review", "write", "review", "check"], &[CN, PASSED]));
        assert_eq!(
            reported(&run, "check", changes(), &second),
            Next::Pause(PauseReason::ReviewRounds { step_id: "check".into(), rounds: 2 }),
            "Check's second round is its last"
        );
        assert_eq!(round_of(&run, &second, "check"), Some(Round { round: 2, max: 2 }));
    }

    #[test]
    fn a_review_step_shows_its_round_within_the_current_restart() {
        let run = two_loops();
        let shown_at = |more: &[&str], verdicts: &[Verdict]| shown(&run, &opened(after_first_check(more, verdicts)));
        let at = |step: &str, round, max| Some((step.to_string(), round, max));
        assert_eq!(shown_at(&["write"], &[]), at("check", 2, 2), "Write works on Check's changes");
        assert_eq!(shown_at(&["write", "review"], &[]), at("review", 1, 3), "Review starts its rounds afresh");
        assert_eq!(shown_at(&["write", "review", "write"], &[CN]), at("review", 2, 3));
        let rewritten = after_first_check(&["write"], &[]);
        assert_eq!(round_of(&run, &rewritten, "review"), Some(Round { round: 1, max: 3 }), "in Review's prompt");
        assert_eq!(round_of(&run, &rewritten, "check"), Some(Round { round: 2, max: 2 }), "in Check's prompt");
    }

    #[test]
    fn the_worst_path_of_two_loops_on_one_maker_meets_no_visit_cap() {
        let run = two_loops();
        let sixth = ["write", "review", "write", "review", "write"];
        let rewritten = opened(after_first_check(&sixth, &[CN, CN]));
        assert_eq!(
            reported(&run, "write", StepReport::default(), &rewritten),
            visit("review", 6),
            "Review's 3 rounds in each of Check's 2"
        );
        let mut more = run.clone();
        more.extra_visits.insert("check".into(), 1);
        let seventh = [&sixth[..], &["review", "check", "write"]].concat();
        let rewritten = opened(after_first_check(&seventh, &[CN, CN, PASSED, CN]));
        assert_eq!(
            reported(&more, "write", StepReport::default(), &rewritten),
            visit("review", 7),
            "the round the user gave Check gives Review its rounds again"
        );
        assert_eq!(reported(&run, "write", StepReport::default(), &rewritten), capped("review"));
    }

    fn tests(status: CheckStatus, command: Option<&str>) -> Check {
        let exit_code = Some(if status == CheckStatus::Passed { 0 } else { 1 });
        let reason = (status != CheckStatus::Passed).then(|| "keeps the zero in small cents fails".to_string());
        Check {
            name: "tests".into(),
            command: command.map(str::to_string),
            exit_code,
            status,
            reason,
            evidence: vec![],
        }
    }

    fn claiming(name: &str, command: &str) -> Receipt {
        let check = Check { name: name.into(), ..tests(CheckStatus::FailedBefore, Some(command)) };
        serde_json::from_value(serde_json::json!({"version": 2, "stage": "review_change", "verdict": "passed",
            "specs": [], "checks": [check], "coverage": []}))
        .unwrap()
    }

    fn why(receipt: &Receipt, setup: &SetupRecord) -> Option<String> {
        let refused = failed_before(receipt, setup).err()?;
        let (_, why) = refused.split_once("failed before this change: ")?;
        Some(why.split_once(". Record the check as failed").map_or(why, |(why, _)| why).to_string())
    }

    #[test]
    fn a_check_failed_before_the_change_is_one_the_setup_check_saw_fail_by_its_name_and_command() {
        let failing = SetupRecord::Checked(vec![tests(CheckStatus::Failed, Some("npm  test "))]);
        assert_eq!(failed_before(&claiming("Tests", "npm test"), &failing), Ok(()), "case and spacing aside");
        let none = Receipt { checks: vec![], ..claiming("tests", "npm test") };
        assert!(!claims_failed_before(&none) && claims_failed_before(&claiming("tests", "npm test")));
        assert_eq!(failed_before(&none, &SetupRecord::Missing("never")), Ok(()), "no claim, nothing to hold");

        let cases = [
            (SetupRecord::Missing("the setup check is still running"), "the setup check is still running"),
            (SetupRecord::Checked(vec![]), "the setup check recorded no `tests` check"),
            (
                SetupRecord::Checked(vec![tests(CheckStatus::Skipped, Some("npm test"))]),
                "the setup check recorded `tests` as skipped",
            ),
            (
                SetupRecord::Checked(vec![tests(CheckStatus::Failed, None)]),
                "the setup check recorded no command for `tests`",
            ),
            (
                SetupRecord::Checked(vec![tests(CheckStatus::Failed, Some("npm test -- --grep total"))]),
                "the setup check ran `npm test -- --grep total` for `tests`",
            ),
        ];
        for (setup, expected) in cases {
            assert_eq!(why(&claiming("tests", "npm test"), &setup).as_deref(), Some(expected), "{setup:?}");
        }
        let later = SetupRecord::Checked(vec![
            tests(CheckStatus::Failed, Some("npm test")),
            tests(CheckStatus::Passed, Some("npm test")),
        ]);
        assert_eq!(
            why(&claiming("tests", "npm test"), &later).as_deref(),
            Some("the setup check recorded `tests` as passed"),
            "the last report of a check counts"
        );
    }

    // Proof of a defect (compounding.md §2.4): the commit the work started from, the test's and the fix's.
    const BASE: &str = "a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0";
    const TESTED: &str = "b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1";
    const FIXED: &str = "c2c2c2c2c2c2c2c2c2c2c2c2c2c2c2c2c2c2c2c2";
    const NEW_TEST: &str = "npm test -- price.test.js";

    /// A step that proves a defect as `proof` says, or proves nothing.
    fn proving(proof: Option<Proof>) -> Step {
        let rule = VerdictRule { evidence: Evidence::Receipt, covers_approved: false, proves: proof };
        Step { verdict: Some(rule), ..Step::bot("repro", "Reproduce the defect", "b") }
    }

    /// The check of the new test, as `status`, run with `command` and shown by `log`.
    fn new_test(status: CheckStatus, command: &str) -> serde_json::Value {
        let exit_code = if status == CheckStatus::Passed { 0 } else { 1 };
        serde_json::json!({"name": "new test", "command": command, "exit_code": exit_code, "status": status,
                           "reason": "Shows 1.5 instead of 1.50.", "evidence": ["test.log"]})
    }

    /// A passed receipt with `checks`, stamped on a copy of the code at `head`, clean or not; no candidate for None.
    fn handed(checks: Vec<serde_json::Value>, head: Option<(&str, bool)>) -> RecordedReceipt {
        let log = file("test.log", "t1", "/e/1/test.log");
        let mut receipt = citing(&[], &[&log]);
        receipt.report.version = 2;
        receipt.report.candidate = None;
        receipt.report.checks = serde_json::from_value(serde_json::Value::Array(checks)).unwrap();
        let candidate = head.map(|(head, dirty)| bridge_proto::receipt::Candidate {
            repository: "/repo".into(),
            worktree: "/copy/code".into(),
            branch: "sonata/fix-the-cents".into(),
            base_sha: BASE.into(),
            head_sha: head.into(),
            dirty,
        });
        receipt.stamp = Some(crate::receipts::Stamp {
            run_id: "run".into(),
            step: "Reproduce the defect".into(),
            scope_key: None,
            review_round: None,
            candidate,
            proof: None,
        });
        receipt
    }

    /// The proof that the test failed first, at commit `at`.
    fn failed_at(at: &str) -> ProofStamp {
        ProofStamp {
            proves: Proof::FailsFirst,
            command: NEW_TEST.into(),
            failed_at: at.into(),
            passes_at: None,
            changed_again: vec![],
        }
    }

    const NOTHING_FAILED: SetupRecord = SetupRecord::Missing("no setup check has run for the current Delivery setup");

    #[test]
    fn a_check_that_fails_as_expected_stands_only_at_a_step_whose_test_fails_first() {
        let showing = handed(vec![new_test(CheckStatus::FailedAsExpected, NEW_TEST)], Some((TESTED, false))).report;
        assert!(claims_failed_as_expected(&showing));
        assert_eq!(shows_defect(Some(&proving(Some(Proof::FailsFirst))), &showing), Ok(()));
        let again =
            "Record a check that fails as failed, or as failed_before if the setup check saw it fail, and hand \
                     in again.";
        assert_eq!(
            shows_defect(None, &showing),
            Err(format!(
                "A failed_as_expected check shows a defect, so only a step that proves one with a failing test takes \
                 it, and this conversation has no open step. {again}"
            ))
        );
        for step in [proving(None), proving(Some(Proof::PassesAfter)), Step::bot("repro", "Reproduce the defect", "b")]
        {
            assert_eq!(
                shows_defect(Some(&step), &showing),
                Err(format!(
                    "A failed_as_expected check shows a defect, so only a step that proves one with a failing test \
                     takes it, and step \"Reproduce the defect\" doesn't. {again}"
                )),
                "{:?}",
                step.verdict
            );
        }
        let passing = handed(vec![new_test(CheckStatus::Passed, NEW_TEST)], Some((TESTED, false))).report;
        assert!(!claims_failed_as_expected(&passing));
        assert_eq!(shows_defect(None, &passing), Ok(()), "nothing to hold");
        assert_eq!(proves(&proving(Some(Proof::PassesAfter))), Some(Proof::PassesAfter));
        assert_eq!(proves(&Step::bot("fix", "Fix", "b")), None);
    }

    #[test]
    fn a_test_fails_first_when_a_clean_commit_after_the_start_holds_it_and_the_setup_check_never_saw_it_fail() {
        let repro = proving(Some(Proof::FailsFirst));
        let shown = handed(vec![new_test(CheckStatus::FailedAsExpected, NEW_TEST)], Some((TESTED, false)));
        assert_eq!(fails_first(&repro, Some(&shown), &NOTHING_FAILED, None, None), Ok(failed_at(TESTED)));
        let suite = SetupRecord::Checked(vec![tests(CheckStatus::Failed, Some("npm test"))]);
        assert_eq!(fails_first(&repro, Some(&shown), &suite, None, None), Ok(failed_at(TESTED)), "another command");
        let spaced = handed(vec![new_test(CheckStatus::FailedAsExpected, " npm  test -- price.test.js ")], None);
        let spaced = RecordedReceipt { stamp: shown.stamp.clone(), ..spaced };
        assert_eq!(
            fails_first(&repro, Some(&spaced), &NOTHING_FAILED, None, None).map(|p| p.command),
            Ok("npm  test -- price.test.js".into()),
            "as recorded, trimmed: spacing inside a quoted argument matters to the test runner"
        );
    }

    #[test]
    fn each_way_a_test_does_not_fail_first_is_refused() {
        let repro = proving(Some(Proof::FailsFirst));
        let refused = |receipt: &RecordedReceipt, setup: &SetupRecord, part_start: Option<&str>| {
            fails_first(&repro, Some(receipt), setup, part_start, None).expect_err("a refusal")
        };
        let shown = |head| handed(vec![new_test(CheckStatus::FailedAsExpected, NEW_TEST)], head);
        let none =
            "Step \"Reproduce the defect\" proves the defect with a test that fails. A passed verdict here needs \
                    a receipt with a failed_as_expected check: the command that runs the new test, its exit code, a \
                    reason that names the defect, and its output.";
        assert_eq!(fails_first(&repro, None, &NOTHING_FAILED, None, None), Err(none.into()), "no receipt");
        let passing = handed(vec![new_test(CheckStatus::Passed, NEW_TEST)], Some((TESTED, false)));
        assert_eq!(refused(&passing, &NOTHING_FAILED, None), none, "the test passes");
        let two = handed(
            vec![new_test(CheckStatus::FailedAsExpected, NEW_TEST), new_test(CheckStatus::FailedAsExpected, "npm t")],
            Some((TESTED, false)),
        );
        assert_eq!(
            refused(&two, &NOTHING_FAILED, None),
            "Record one failed_as_expected check, for the command that runs the new test; this receipt has 2."
        );
        assert_eq!(
            refused(&shown(None), &NOTHING_FAILED, None),
            "Sonata could not read the delivery's copy of the code, so it can't tell which commit holds the test. \
             Hand in blocked and say so."
        );
        assert_eq!(
            refused(&shown(Some((TESTED, true))), &NOTHING_FAILED, None),
            "The copy of the code has changes that no commit holds, so its commit doesn't show what failed. Commit \
             the test, or remove what your run left, then hand in again."
        );
        let uncommitted = "The copy of the code is still at the commit this work started from, so the test isn't \
                           committed. Commit the test alone, without a fix, then hand in again.";
        assert_eq!(refused(&shown(Some((BASE, false))), &NOTHING_FAILED, None), uncommitted, "the copy's base");
        assert_eq!(
            refused(&shown(Some((TESTED, false))), &NOTHING_FAILED, Some(TESTED)),
            uncommitted,
            "a part's start"
        );
        assert_eq!(
            fails_first(&repro, Some(&shown(Some((TESTED, false)))), &NOTHING_FAILED, Some(BASE), None),
            Ok(failed_at(TESTED)),
            "a part that started at the base"
        );
    }

    /// On the project's branch, earlier deliveries' commits lie between the base and the commit this delivery started
    /// from. Sonata reads that start as the candidate's base, and its caller passes it as the start too: a copy still
    /// there holds no test of this delivery's, though it is past the base.
    #[test]
    fn fails_first_reads_from_the_delivery_start_on_the_project_branch() {
        const STARTED: &str = "d3d3d3d3d3d3d3d3d3d3d3d3d3d3d3d3d3d3d3d3";
        let repro = proving(Some(Proof::FailsFirst));
        let at = |head| {
            let mut receipt = handed(vec![new_test(CheckStatus::FailedAsExpected, NEW_TEST)], Some((head, false)));
            receipt.stamp.as_mut().and_then(|s| s.candidate.as_mut()).expect("a candidate").base_sha = STARTED.into();
            receipt
        };
        let uncommitted = "The copy of the code is still at the commit this work started from, so the test isn't \
                           committed. Commit the test alone, without a fix, then hand in again.";
        for start in [Some(STARTED), None] {
            assert_eq!(
                fails_first(&repro, Some(&at(STARTED)), &NOTHING_FAILED, start, None),
                Err(uncommitted.into()),
                "the earlier deliveries' commits are not the test: {start:?}"
            );
            assert_eq!(fails_first(&repro, Some(&at(TESTED)), &NOTHING_FAILED, start, None), Ok(failed_at(TESTED)));
        }
    }

    #[test]
    fn a_command_the_setup_check_saw_fail_shows_no_defect() {
        let repro = proving(Some(Proof::FailsFirst));
        let suite = handed(vec![new_test(CheckStatus::FailedAsExpected, "npm test")], Some((TESTED, false)));
        let failing = |status, command| SetupRecord::Checked(vec![tests(status, Some(command))]);
        assert_eq!(
            fails_first(&repro, Some(&suite), &failing(CheckStatus::Failed, " npm   test"), None, None),
            Err("`npm test` already failed before this change, so its failure doesn't show the defect. Run only the \
                 new test and record that command."
                .into()),
            "spacing aside"
        );
        let named =
            SetupRecord::Checked(vec![Check { name: "unit".into(), ..tests(CheckStatus::Failed, Some("npm test")) }]);
        assert!(fails_first(&repro, Some(&suite), &named, None, None).is_err(), "whatever the check's name");
        for status in [CheckStatus::Passed, CheckStatus::Blocked, CheckStatus::Skipped] {
            assert_eq!(
                fails_first(&repro, Some(&suite), &failing(status, "npm test"), None, None).map(|p| p.command),
                Ok("npm test".into()),
                "{status:?}: the setup check didn't see it fail"
            );
        }
    }

    #[test]
    fn the_checker_of_a_reproduction_confirms_the_makers_command_at_the_makers_commit() {
        let maker = proving(Some(Proof::FailsFirst));
        let check =
            Step { name: "Check the reproduction".into(), id: "check".into(), ..proving(Some(Proof::FailsFirst)) };
        let made = failed_at(TESTED);
        let confirms = |proof| Some(Confirms { maker: &maker, proof });
        let rerun = |command, head| handed(vec![new_test(CheckStatus::FailedAsExpected, command)], Some((head, false)));
        let same = rerun("npm  test --  price.test.js", TESTED);
        assert_eq!(
            fails_first(&check, Some(&same), &NOTHING_FAILED, None, confirms(Some(&made))),
            Ok(ProofStamp { command: "npm  test --  price.test.js".into(), ..failed_at(TESTED) }),
            "spacing aside"
        );
        assert_eq!(
            fails_first(&check, Some(&same), &NOTHING_FAILED, None, confirms(None)),
            Err("Step \"Check the reproduction\" confirms the failing test of step \"Reproduce the defect\", which \
                 handed in none. Hand in blocked and say so."
                .into())
        );
        assert_eq!(
            fails_first(&check, Some(&rerun("npm test", TESTED)), &NOTHING_FAILED, None, confirms(Some(&made))),
            Err("Step \"Check the reproduction\" confirms the test step \"Reproduce the defect\" saw fail: run its \
                 command, `npm test -- price.test.js`, and record that command."
                .into())
        );
        assert_eq!(
            fails_first(&check, Some(&rerun(NEW_TEST, FIXED)), &NOTHING_FAILED, None, confirms(Some(&made))),
            Err("Step \"Check the reproduction\" confirms the test at the commit where step \"Reproduce the defect\" \
                 saw it fail, b1b1b1b1b1b1, but the copy of the code is at c2c2c2c2c2c2. A check changes no commits: \
                 hand in blocked and say why."
                .into())
        );
    }

    /// Whether `ancestor` leads to `head`, as Git would answer in a copy where the test's commit leads to the fix's.
    fn leads_to(ancestor: &str, head: &str) -> Result<bool, String> {
        Ok((ancestor, head) == (TESTED, FIXED))
    }

    #[test]
    fn a_test_passes_after_the_fix_at_a_clean_commit_its_failing_commit_leads_to() {
        let fixed = handed(vec![new_test(CheckStatus::Passed, "npm test --  price.test.js ")], Some((FIXED, false)));
        let proved = passes_after(Some(&fixed), Some(&failed_at(TESTED)), leads_to);
        assert_eq!(
            proved,
            Ok(ProofStamp {
                proves: Proof::PassesAfter,
                command: NEW_TEST.into(),
                failed_at: TESTED.into(),
                passes_at: Some(FIXED.into()),
                changed_again: vec![],
            })
        );
    }

    #[test]
    fn each_way_a_test_does_not_pass_after_the_fix_is_refused() {
        let proof = failed_at(TESTED);
        let refused =
            |receipt: &RecordedReceipt| passes_after(Some(receipt), Some(&proof), leads_to).expect_err("refused");
        let fixed = |head| handed(vec![new_test(CheckStatus::Passed, NEW_TEST)], head);
        assert_eq!(
            passes_after(Some(&fixed(Some((FIXED, false)))), None, leads_to),
            Err("Sonata has no test in this run that failed before the fix: no step proved the defect. Hand in \
                 blocked and say so."
                .into())
        );
        let unrun = "A passed verdict here needs a passed check of `npm test -- price.test.js`, the test that failed \
                     before the fix, with its output attached. Run it and record that command.";
        assert_eq!(passes_after(None, Some(&proof), leads_to), Err(unrun.into()), "no receipt");
        let other = handed(vec![new_test(CheckStatus::Passed, "npm test")], Some((FIXED, false)));
        assert_eq!(refused(&other), unrun, "another command");
        let mut linked = fixed(Some((FIXED, false)));
        linked.report.checks[0].evidence = vec!["https://ci.example.com/run/1".into()];
        assert_eq!(refused(&linked), unrun, "its output only linked");
        let mut unbound = fixed(Some((FIXED, false)));
        unbound.artifacts.clear();
        assert_eq!(refused(&unbound), unrun, "its output not attached");
        assert_eq!(
            refused(&fixed(None)),
            "Sonata could not read the delivery's copy of the code, so it can't tell which commit the test passes \
             at. Hand in blocked and say so."
        );
        assert_eq!(
            refused(&fixed(Some((FIXED, true)))),
            "The copy of the code has changes that no commit holds, so its commit doesn't show what passes. If the \
             fix isn't committed, hand in changes_needed; if your run left files, remove them and hand in again."
        );
        assert_eq!(
            refused(&fixed(Some((TESTED, false)))),
            "The copy of the code is still at the commit where the test failed, b1b1b1b1b1b1, so no fix is \
             committed. Hand in changes_needed and say so."
        );
        assert_eq!(
            refused(&fixed(Some((BASE, false)))),
            "The commit where the test failed, b1b1b1b1b1b1, is not in the history of the copy's commit \
             a0a0a0a0a0a0: the test's commit was changed or dropped. Hand in blocked and say so."
        );
        let broken = |_: &str, _: &str| Err("git merge-base failed: fatal: Not a valid commit name".to_string());
        assert_eq!(
            passes_after(Some(&fixed(Some((FIXED, false)))), Some(&proof), broken),
            Err("Sonata could not tell whether the fix comes after the commit where the test failed: git merge-base \
                 failed: fatal: Not a valid commit name. Hand in blocked and say so."
                .into())
        );
    }

    #[test]
    fn a_receipt_still_covers_the_copy_only_on_its_commit_with_nothing_uncommitted() {
        let receipt = handed(vec![], Some((TESTED, false)));
        let stamped = receipt.stamp.clone().and_then(|stamp| stamp.candidate).unwrap();
        assert!(still_covers(&receipt, &stamped));
        let moved = bridge_proto::receipt::Candidate { head_sha: FIXED.into(), ..stamped.clone() };
        assert!(!still_covers(&receipt, &moved), "a commit came after the stamp");
        let dirty = bridge_proto::receipt::Candidate { dirty: true, ..stamped.clone() };
        assert!(!still_covers(&receipt, &dirty), "work no commit holds");
        let branch = bridge_proto::receipt::Candidate { branch: "sonata/another".into(), ..stamped.clone() };
        assert!(!still_covers(&receipt, &branch), "another branch");
        let base = bridge_proto::receipt::Candidate { base_sha: FIXED.into(), ..stamped.clone() };
        assert!(!still_covers(&receipt, &base), "another base");
        assert!(!still_covers(&handed(vec![], None), &stamped), "a receipt stamped without the copy covers nothing");
    }
}
