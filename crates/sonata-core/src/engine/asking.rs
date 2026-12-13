use bridge_proto::receipt::Verdict;
use bridge_proto::{BridgeResponse, DecisionRequest, ErrorCode};

use super::messaging::{conversation_removed, file_error_code, internal, not_a_bot, refuse, Caller, PostKind, Target};
use super::*;
use crate::receipts::Stamp;
use crate::store::{Question, ResultStage};
use crate::workflow::gates::{self, ProposedLesson, StepReport};

const NO_STEP_FOR_OUTCOME: &str = "--outcome is only for a workflow step, and this conversation has no open step.";

const NO_STEP_FOR_DECISION: &str = "--decision is only for a workflow step. Ask the user with sbot ask instead.";

pub(super) fn result_answers(
    request: &str,
    answers: Option<&InFlight>,
    requester: Option<&str>,
) -> (Option<String>, Option<String>) {
    match answers {
        Some(f) if f.sender_session.is_some() && f.sender_session.as_deref() == requester => {
            (Some(f.message_id.clone()), None)
        }
        Some(f) => (Some(request.to_string()), Some(f.message_id.clone())),
        None => (Some(request.to_string()), None),
    }
}

pub(super) fn ask_options(options: Vec<String>) -> std::result::Result<Vec<String>, String> {
    if options.len() > 4 {
        return Err(format!("A question takes at most 4 options; you gave {}.", options.len()));
    }
    let options: Vec<String> = options.iter().map(|o| o.trim().to_string()).collect();
    if options.iter().any(|o| o.is_empty()) {
        return Err("An option is empty. Give each --option a short text.".into());
    }
    if let Some(o) = options.iter().find(|o| o.contains('\n') || o.contains('\r')) {
        return Err(format!("The option \"{o}\" has a line break; keep each option on one line."));
    }
    if let Some(o) = options.iter().find(|o| o.chars().count() > 60) {
        let n = o.chars().count();
        return Err(format!("The option \"{o}\" is {n} characters long; keep each option to 60 characters."));
    }
    for (i, o) in options.iter().enumerate() {
        if options[..i].iter().any(|p| p.to_lowercase() == o.to_lowercase()) {
            return Err(format!("The option \"{o}\" is given twice."));
        }
    }
    Ok(options)
}

/// The most characters a `--decision` question takes.
const QUESTION_MAX: usize = 300;

/// The question a step's result asks the user, trimmed and on one line, with options as `sbot ask` takes them.
fn decision_of(request: DecisionRequest) -> std::result::Result<DecisionRequest, String> {
    let question = request.question.trim();
    if question.is_empty() {
        return Err("The --decision question is empty. Write the question only the user can answer.".into());
    }
    if question.contains('\n') || question.contains('\r') {
        return Err("The --decision question has a line break; keep the question on one line.".into());
    }
    let n = question.chars().count();
    if n > QUESTION_MAX {
        return Err(format!("The --decision question is {n} characters long; keep it to {QUESTION_MAX} characters."));
    }
    Ok(DecisionRequest { question: question.to_string(), options: ask_options(request.options)? })
}

impl Engine {
    /// What Sonata records about a receipt handed in at the open visit `visit` of `run`: the run and the step; for a
    /// loop's review step, its scope and its round as the run's glance counts it; and the delivery's copy of the code
    /// as Sonata reads it (`run_candidate`).
    fn stamp(&self, run: &WorkflowRun, visit: &Visit) -> Result<Stamp> {
        let step = crate::workflow::step(&run.def, &visit.step_id);
        let (scope_key, review_round) = match step.filter(|step| step.review.is_some()) {
            Some(review) => (Some(format!("{}/{}", run.id, review.id)), self.review_round(run, review)?),
            None => (None, None),
        };
        Ok(Stamp {
            run_id: run.id.clone(),
            step: step.map_or_else(|| visit.step_id.clone(), |step| step.name.trim().to_string()),
            scope_key,
            review_round,
            candidate: self.run_candidate(&run.id)?,
            proof: None,
        })
    }

    /// The round of its loop that the review step `review` of `run` works on, as the run's glance counts it. None for
    /// a step that reviews nothing.
    fn review_round(&self, run: &WorkflowRun, review: &Step) -> Result<Option<u32>> {
        if review.review.is_none() {
            return Ok(None);
        }
        let visits = self.store.run_visits(&run.id)?;
        Ok(gates::loop_round(run, &visits).filter(|(at, _)| at.id == review.id).map(|(_, r)| r.round))
    }

    pub(super) async fn bridge_ask(
        &self,
        pane_id: &str,
        body: String,
        files: Vec<String>,
        options: Vec<String>,
    ) -> BridgeResponse {
        let Some((from, flight)) = self.caller(pane_id).await else { return not_a_bot() };
        let options = match ask_options(options) {
            Ok(options) => options,
            Err(text) => return refuse(ErrorCode::BadRequest, text),
        };
        self.post_from_bot(&from, Target::User, body, files, flight, PostKind::Ask { options }).await
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn bridge_result(
        &self,
        pane_id: &str,
        body: String,
        files: Vec<String>,
        outcome: Option<String>,
        verdict: Option<Verdict>,
        decision: Option<DecisionRequest>,
        receipt: Option<bridge_proto::receipt::Receipt>,
        lesson: Option<String>,
    ) -> BridgeResponse {
        let Some((from, _)) = self.caller(pane_id).await else { return not_a_bot() };
        // Every hand-in, accepted or not: the live trial counts a step's hand-ins by these lines.
        let who = self.who(&from.session_id);
        tracing::info!(bot = %who.bot, session = who.session, "a bot handed in a result");
        let mut evidence = match self.prepare_evidence(&from.session_id, &files, receipt) {
            Ok(evidence) => evidence,
            Err(CoreError::Refused(Refusal::Attachment(e))) => return refuse(file_error_code(&e), e.to_string()),
            Err(e @ (CoreError::Orchestration(_) | CoreError::Refused(_))) => {
                return refuse(ErrorCode::BadRequest, e.to_string())
            }
            Err(e) => return internal(e),
        };
        let response = self
            .bridge_result_inner(pane_id, body, &evidence.files, outcome, verdict, decision, lesson, &evidence.receipts)
            .await;
        if response.ok {
            evidence.retain_referenced(&self.store);
            if let Err(error) = self.reconcile_work_items() {
                tracing::error!(%error, "could not continue tasks after result");
            }
        }
        response
    }

    #[allow(clippy::too_many_arguments)]
    async fn bridge_result_inner(
        &self,
        pane_id: &str,
        body: String,
        files: &[Attachment],
        outcome: Option<String>,
        verdict: Option<Verdict>,
        decision: Option<DecisionRequest>,
        lesson: Option<String>,
        receipts: &[crate::receipts::RecordedReceipt],
    ) -> BridgeResponse {
        let Some((from, flight)) = self.caller(pane_id).await else { return not_a_bot() };
        if body.trim().is_empty() {
            return refuse(ErrorCode::EmptyBody, "A final result is required.");
        }
        // A check the bot calls failed before the change stands only on the setup check's record, in a workflow step
        // or not, so that no result can hide a failure behind it.
        if receipts.iter().any(|receipt| gates::claims_failed_before(&receipt.report)) {
            let setup = match self.setup_record() {
                Ok(setup) => setup,
                Err(e) => return internal(e),
            };
            if let Some(why) = receipts.iter().find_map(|r| gates::failed_before(&r.report, &setup).err()) {
                return refuse(ErrorCode::BadRequest, why);
            }
        }
        match self.store.plan_review_owner(&from.session_id) {
            Ok(Some(id)) => {
                let [receipt] = receipts else { return refuse(ErrorCode::BadRequest, "Submit a review_plan receipt.") };
                let result = self.store.get_orchestration(&id).and_then(|run| {
                    self.check_plan_inputs(&run)?;
                    self.store.record_plan_review(&run, &body, files, receipt.clone())
                });
                return match result {
                    Ok(message) => {
                        self.emit_message(message);
                        if let Some(f) = flight {
                            self.set_replied(&from.session_id, &f.message_id, true).await;
                        }
                        BridgeResponse::output("Plan review recorded. End your turn.")
                    }
                    Err(e) => refuse(ErrorCode::BadRequest, e.to_string()),
                };
            }
            Err(e) => return internal(e),
            Ok(None) if receipts.iter().any(|r| r.report.stage == bridge_proto::receipt::Stage::ReviewPlan) => {
                return refuse(
                    ErrorCode::NotAllowed,
                    "Only the independent review conversation can submit review_plan.",
                )
            }
            Ok(None) => {}
        }
        let mut stamped = receipts.to_vec();
        let report = match self.store.open_visit_of_session(&from.session_id) {
            Ok(Some((run, visit))) => {
                let step = crate::workflow::step(&run.def, &visit.step_id);
                let checked = match step {
                    Some(step) => {
                        let own = receipts.iter().rev().find(|r| r.session_id == from.session_id);
                        match gates::report(step, outcome, verdict, own.map(|r| r.report.verdict)) {
                            Ok(report) if gates::must_cover(step, report.verdict) => match self.approved_files(&run) {
                                Ok(approved) => gates::coverage(&approved, own).map(|()| report),
                                Err(e) => return internal(e),
                            },
                            checked => checked,
                        }
                    }
                    None => Ok(StepReport { outcome, verdict, decision: None, lesson: None }),
                };
                let mut decision = decision;
                if step.is_some_and(|s| s.quality == Some(QualityRule::Specify)) {
                    if let Some(q) = receipts.iter().find_map(|r| r.report.quality.as_ref()?.question.as_ref()) {
                        if verdict != Some(Verdict::Blocked) || decision.is_some() {
                            return refuse(ErrorCode::BadRequest, "Use --verdict blocked with quality.question alone.");
                        }
                        decision = Some(DecisionRequest {
                            question: format!("{} — {} (recommended: {})", q.owner, q.question, q.recommendation),
                            options: (q.recommendation.chars().count() <= 60)
                                .then(|| q.recommendation.clone())
                                .into_iter()
                                .collect(),
                        });
                    } else if decision.is_some() {
                        return refuse(ErrorCode::BadRequest, "Use quality.question with owner and recommendation.");
                    }
                }
                if step.is_some_and(|s| s.quality.is_some()) {
                    if decision.is_some() && verdict != Some(Verdict::Blocked) {
                        return refuse(ErrorCode::BadRequest, "Request a decision with a blocked verdict.");
                    }
                    if let Some(q) = receipts.iter().find_map(|r| r.report.quality.as_ref()) {
                        match self.dispute(&run, q) {
                            Ok(Some(request)) => decision = Some(request),
                            Err(e) => return internal(e),
                            _ => {}
                        }
                    }
                }
                let asked = decision.map(decision_of).transpose();
                let mut report = match checked.and_then(|report| Ok(StepReport { decision: asked?, ..report })) {
                    Ok(report) => report,
                    Err(error) => return refuse(ErrorCode::BadRequest, error),
                };
                if step.is_some_and(|s| s.plan_review.is_some()) {
                    let plan = match self.store.own_orchestration(&from.session_id) {
                        Ok(plan) => plan,
                        Err(e) => return internal(e),
                    };
                    let reviewing =
                        plan.as_ref().and_then(|p| p.control.as_ref()).is_some_and(|c| c.plan_review.is_some());
                    if report.verdict == Some(Verdict::Passed) && !reviewing {
                        return refuse(
                            ErrorCode::BadRequest,
                            "Submit an implementation plan with sbot orchestration start before handing in passed.",
                        );
                    }
                    if reviewing && report.verdict != Some(Verdict::Passed) {
                        return refuse(ErrorCode::BadRequest,
                            "Only hand in a complete proposed plan with --verdict passed. Ask for help if you cannot finish it.");
                    }
                }
                // A check that fails as expected stands only where the step proves a defect with it.
                if let Some(why) = receipts.iter().find_map(|r| gates::shows_defect(step, &r.report).err()) {
                    return refuse(ErrorCode::BadRequest, why);
                }
                if let Some(text) = lesson.as_deref() {
                    let round = match step.map(|step| self.review_round(&run, step)).transpose() {
                        Ok(round) => round.flatten(),
                        Err(e) => return internal(e),
                    };
                    match gates::lesson(step, round, &report, text) {
                        Ok(text) => report.lesson = round.map(|round| ProposedLesson { text, round }),
                        Err(error) => return refuse(ErrorCode::BadRequest, error),
                    }
                }
                if !stamped.is_empty() {
                    match self.stamp(&run, &visit) {
                        Ok(stamp) => stamped.iter_mut().for_each(|receipt| receipt.stamp = Some(stamp.clone())),
                        Err(e) => return internal(e),
                    }
                }
                if let Some(step) = step.filter(|s| s.quality.is_some()) {
                    let own = stamped.iter().find(|r| r.session_id == from.session_id);
                    if matches!(step.quality, Some(QualityRule::Specify | QualityRule::ReviewSpec))
                        && report.verdict != Some(Verdict::Blocked)
                        && gates::deliverables(files, &stamped).len() != 1
                    {
                        return refuse(ErrorCode::BadRequest, "Attach only the specification and cited evidence.");
                    }
                    if let Err(why) = self.quality_gate(&run, step, report.verdict, own) {
                        return refuse(ErrorCode::BadRequest, why);
                    }
                }
                // A passed verdict at a step that proves a defect proves it from its own stamped receipt and the
                // commits, and Sonata records the proof beside the stamp.
                if let Some(step) = step.filter(|_| report.verdict == Some(Verdict::Passed)) {
                    let own = stamped.iter().rposition(|r| r.session_id == from.session_id);
                    match self.proof(&run, step, own.map(|i| &stamped[i])) {
                        Ok(Ok(proof)) => {
                            if let Some(stamp) = own.and_then(|i| stamped[i].stamp.as_mut()) {
                                stamp.proof = proof;
                            }
                        }
                        Ok(Err(refusal)) => return refuse(ErrorCode::BadRequest, refusal),
                        Err(e) => return internal(e),
                    }
                }
                report
            }
            _ if decision.is_some() => return refuse(ErrorCode::BadRequest, NO_STEP_FOR_DECISION),
            _ if outcome.is_some() => return refuse(ErrorCode::BadRequest, NO_STEP_FOR_OUTCOME),
            _ if verdict.is_some() => {
                return refuse(
                    ErrorCode::BadRequest,
                    "--verdict is only for a workflow step, and this conversation has no open step.",
                )
            }
            _ if lesson.is_some() => {
                let outside = gates::lesson(None, None, &StepReport::default(), "");
                return refuse(ErrorCode::BadRequest, outside.err().unwrap_or_default());
            }
            _ if receipts.iter().any(|r| gates::claims_failed_as_expected(&r.report)) => {
                let outside = receipts.iter().find_map(|r| gates::shows_defect(None, &r.report).err());
                return refuse(ErrorCode::BadRequest, outside.unwrap_or_default());
            }
            _ => StepReport::default(),
        };
        let receipts = &stamped[..];
        let staged = self.store.stage_result(&from.session_id, &body, files, Some(&report), receipts);
        match staged {
            Ok(ResultStage::Immediate) => {}
            Ok(stage) => {
                if let Some(f) = flight {
                    self.set_replied(&from.session_id, &f.message_id, true).await;
                }
                if matches!(stage, ResultStage::PlanRevised) {
                    return BridgeResponse::output(
                        "Revised plan submitted. A part stopped, so hand in a fresh result when every part is accepted. End your turn.",
                    );
                }
                let who = self.who(&from.session_id);
                tracing::info!(bot = %who.bot, session = who.session, "Sonata holds the result until the subtasks are done");
                return BridgeResponse::output(
                    "Final result saved. Waiting for subtasks and required reviews. End your turn.",
                );
            }
            Err(e) => {
                if matches!(&e, CoreError::Orchestration(m) if m == crate::store::RESULT_HELD) {
                    let who = self.who(&from.session_id);
                    tracing::info!(bot = %who.bot, session = who.session, "Sonata keeps the result it already holds");
                }
                return refuse(ErrorCode::BadRequest, e.to_string());
            }
        }
        match self.store.own_orchestration(&from.session_id) {
            Ok(own) if own.is_some() || self.store.session_is_task_followup(&from.session_id).unwrap_or(false) => {
                return match self.finish_waiting_task(&from.session_id, &body, files, report, receipts) {
                    Ok(message) => {
                        if let Some(f) = flight {
                            self.set_replied(&from.session_id, &f.message_id, true).await;
                        }
                        self.emit_message(message.clone());
                        let mut response = BridgeResponse::output("Task result recorded. End your turn.");
                        response.message_id = Some(message.id);
                        response
                    }
                    Err(e) => refuse(ErrorCode::BadRequest, e.to_string()),
                }
            }
            Err(e) => return internal(e),
            _ => {}
        }
        match self.store.open_visit_of_session(&from.session_id) {
            Ok(Some((run, visit))) => {
                return self
                    .step_result(&from, flight, run, visit, body, files.to_vec(), report, receipts.to_vec())
                    .await;
            }
            Ok(None) => {}
            Err(e) => return internal(e),
        }
        if report.outcome.is_some() {
            return refuse(ErrorCode::BadRequest, NO_STEP_FOR_OUTCOME);
        }
        let session = match self.store.get_session(&from.session_id) {
            Ok(Some(session)) => session,
            Ok(None) => return not_a_bot(),
            Err(e) => return internal(e),
        };
        let Some(request) = session.open_request_id.clone() else {
            let followup = flight
                .as_ref()
                .and_then(|f| self.store.get_message(&f.message_id).ok().flatten())
                .is_some_and(|m| m.sender == USER && m.workflow_mark.is_none() && m.system_code.is_none());
            if !self.store.session_is_primary_task(&session.id).unwrap_or(false)
                || (self.store.session_has_workflow(&session.id).unwrap_or(true) && !followup)
            {
                return match self.opener_handle(&session) {
                    Ok(Some(handle)) => refuse(
                        ErrorCode::NoOpenRequest,
                        format!(
                            "No bot is waiting for a result from this conversation. Send your result to @{handle}, \
                         who opened this conversation, with `sbot send @{handle}`."
                        ),
                    ),
                    Ok(None) => refuse(
                        ErrorCode::NoOpenRequest,
                        "No bot is waiting for a result from this conversation. Answer with `sbot reply`, or message \
                     someone with `sbot send`.",
                    ),
                    Err(e) => internal(e),
                };
            }
            if body.trim().is_empty() {
                return refuse(ErrorCode::EmptyBody, "A final result is required.");
            }
            let result = self.store.finish_standalone_task(&session.id, &body, files, receipts);
            let stays_open = match result.as_ref().map(|_| self.store.task_run_open(&session.id)) {
                Ok(Err(e)) => return internal(e),
                Ok(Ok(open)) => open,
                Err(_) => false,
            };
            return match result {
                Ok(message) => {
                    if let Some(flight) = flight {
                        self.set_replied(&session.id, &flight.message_id, true).await;
                    }
                    self.emit_message(message.clone());
                    let mut response = BridgeResponse::output(if stays_open {
                        crate::store::TASK_STAYS_OPEN
                    } else {
                        "Task finished. End your turn."
                    });
                    response.message_id = Some(message.id);
                    response
                }
                Err(e) => refuse(ErrorCode::BadRequest, e.to_string()),
            };
        };
        let request = match self.store.get_message(&request) {
            Ok(Some(request)) => request,
            Ok(None) => return conversation_removed(),
            Err(e) => return internal(e),
        };
        let bot = match self.store.get_bot(&request.sender) {
            Ok(Some(bot)) => bot,
            Ok(None) => {
                return refuse(
                    ErrorCode::UnknownRecipient,
                    "The bot that asked no longer exists, so the result was not sent. If the user should know, \
                     use `sbot send user`.",
                )
            }
            Err(e) => return internal(e),
        };
        let handle = bot.handle.clone();
        let to = Target::Bot { bot: Box::new(bot), session: request.sender_session };
        let response = self
            .post_from_bot(
                &from,
                to,
                body,
                files.iter().map(|a| a.path.clone()).collect(),
                flight,
                PostKind::Result { request: request.id, receipts: receipts.to_vec(), evidence: files.to_vec() },
            )
            .await;
        if let (true, Some(id)) = (response.ok, &response.message_id) {
            let who = self.who(&from.session_id);
            tracing::info!(bot = %who.bot, session = who.session, message_id = %id, to = %handle, "sent the result of the open request, which closes it");
        }
        response
    }

    pub(super) fn store_question(
        &self,
        from: &Caller,
        asker: &Bot,
        id: &str,
        question: &NewMessage,
        options: &[String],
        answers: Option<&InFlight>,
    ) -> Result<Question> {
        let Some(flight) = answers.filter(|f| f.sender != USER) else {
            return self.store.insert_question(id, question, options, None, None, None);
        };
        let request = match flight.in_reply_to {
            None => Some(flight.message_id.clone()),
            Some(_) => self.exchange_request(&from.session_id, flight)?,
        };
        let Some(request) = request else {
            return self.store.insert_question(id, question, options, None, None, None);
        };
        let who = self.who(&from.session_id);
        if self.is_master(&asker.id)? {
            tracing::info!(bot = %who.bot, session = who.session, message_id = %flight.message_id, "Master asked the user on a bot's message; Master's sessions open no request");
            return self.store.insert_question(id, question, options, None, None, Some(&flight.message_id));
        }
        let requester = match flight.sender_session.as_deref() {
            Some(session) => self.store.get_session(session)?.filter(|s| s.archived_at.is_none()),
            None => None,
        };
        let Some(requester) = requester else {
            tracing::info!(bot = %who.bot, session = who.session, message_id = %flight.message_id, "the requesting session is archived or removed; the question opens no request");
            return self.store.insert_question(id, question, options, None, None, Some(&flight.message_id));
        };
        if request != flight.message_id {
            tracing::info!(bot = %who.bot, session = who.session, message_id = %flight.message_id, request = %request, "asked the user on a bot's answer; the question opens the request their exchange began with");
        }
        let notice = NewMessage::system(&requester, "session_waiting", json!({"handle": asker.handle}));
        self.store.insert_question(id, question, options, Some(&request), Some(&notice), Some(&flight.message_id))
    }

    fn exchange_request(&self, session_id: &str, flight: &InFlight) -> Result<Option<String>> {
        let mut next = flight.in_reply_to.clone();
        let mut first = None;
        while let Some(id) = next {
            let Some(message) = self.store.get_message(&id)? else { return Ok(None) };
            next = message.in_reply_to.clone();
            first = Some(message);
        }
        Ok(first
            .filter(|m| {
                m.sender != USER
                    && m.sender_session.is_some()
                    && m.sender_session == flight.sender_session
                    && m.recipient_session.as_deref() == Some(session_id)
            })
            .map(|m| m.id))
    }

    fn opener_handle(&self, session: &Session) -> Result<Option<String>> {
        let Some(opener) = session.opened_by.as_deref() else { return Ok(None) };
        if self.store.session_of_users_run(&session.id)? {
            return Ok(None);
        }
        let Some(opener) = self.store.get_session(opener)?.filter(|s| s.archived_at.is_none()) else {
            return Ok(None);
        };
        Ok(self.store.get_bot(&opener.bot_id)?.map(|bot| bot.handle))
    }

    pub(super) fn question_asked(&self, from: &Caller, question: Question) -> BridgeResponse {
        let response = BridgeResponse::sent(&question.message.id, USER);
        let who = self.who(&from.session_id);
        if question.notice.is_some() {
            tracing::info!(bot = %who.bot, session = who.session, message_id = %question.message.id, "asked the user on another bot's request, which stays open until its result");
        } else {
            tracing::info!(bot = %who.bot, session = who.session, message_id = %question.message.id, "asked the user; the session waits for the answer");
        }
        self.emit(UiEvent::SessionUpdated { session: self.session_view(question.session) });
        self.emit(UiEvent::MessageAdded { message: question.message });
        if let Some(notice) = question.notice {
            self.emit(UiEvent::MessageAdded { message: notice });
        }
        response
    }

    pub(super) fn requester_handle(&self, request_id: &str) -> Result<Option<String>> {
        let Some(request) = self.store.get_message(request_id)? else { return Ok(None) };
        Ok(self.store.get_bot(&request.sender)?.map(|bot| bot.handle))
    }

    pub(super) fn opened_session_waits(&self, bot_id: &str, opener: &str) -> Result<bool> {
        let sessions = self.store.sessions_of(bot_id)?;
        Ok(sessions.iter().any(|s| s.opened_by.as_deref() == Some(opener) && s.waiting_question_id.is_some()))
    }

    pub fn answered_by(&self, message_id: &str) -> Result<Option<String>> {
        self.store.answered_by(message_id)
    }
}

#[cfg(test)]
mod tests {
    use super::ask_options;

    #[test]
    fn ask_options_trims_each_option() {
        assert_eq!(ask_options(vec![" Approve ".into()]), Ok(vec!["Approve".into()]));
    }
}
