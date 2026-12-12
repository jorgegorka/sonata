use super::*;
use crate::plan_review::{definitions, Phase, Report, ReviewResult, Round};
use crate::receipts::{RecordedReceipt, Stamp};
use bridge_proto::receipt::Verdict;

fn board_context(conn: &Connection, run: &Orchestration) -> Result<Vec<orch::TaskSpec>> {
    let owner = work_items::owner(conn, &run.session_id)?;
    let mut stmt =
        conn.prepare("SELECT execution FROM work_items WHERE parent_id=?1 AND execution IS NOT NULL ORDER BY rowid")?;
    let rows = stmt.query_map([owner], |r| r.get::<_, String>(0))?;
    let mut board = vec![];
    for row in rows {
        let task: orch::Task = serde_json::from_str(&row?)?;
        if task.work_item_id.is_some() {
            board.push(task.spec)
        }
    }
    Ok(board)
}

impl Store {
    pub(crate) fn plan_board_context(&self, run: &Orchestration) -> Result<Vec<orch::TaskSpec>> {
        board_context(&self.conn.lock().unwrap(), run)
    }

    /// The request, reviewer session and immutable round are one commit. A second dispatcher
    /// racing this one observes a new revision and cannot start another conversation.
    pub(crate) fn begin_plan_review(
        &self,
        expected: &Orchestration,
        request: Result<(Bot, String)>,
    ) -> Result<Option<Routed>> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let mut run = read(&tx, &expected.id)?;
        if run.status != Status::Active || run.revision != expected.revision {
            return Ok(None);
        }
        let Some(review) =
            run.control.as_mut().and_then(|c| c.plan_review.as_mut()).filter(|r| r.phase == Phase::Validating)
        else {
            return Ok(None);
        };
        let routed = match request {
            Err(e) => {
                review.phase = Phase::Blocked;
                review.error = Some(e.to_string());
                None
            }
            Ok((bot, body)) => {
                let writer = open_session_conn(&tx, &run.session_id)?;
                if bot.id == writer.bot_id || bot.project_id != run.project_id {
                    return Err(invalid("An independent project reviewer is required."));
                }
                let session = create_session_conn(&tx, &bot.id, Some("Review implementation plan"), Some(&writer.id))?;
                let id = new_id();
                let message = insert_message_conn(
                    &tx,
                    &id,
                    &NewMessage {
                        sender: writer.bot_id,
                        recipient: bot.id.clone(),
                        sender_session: Some(writer.id),
                        recipient_session: Some(session.id.clone()),
                        kind: MessageKind::Text,
                        body,
                        attachments: vec![],
                        receipts: vec![],
                        system_code: Some("plan_review".into()),
                        system_params: Some(json!({"run_id": run.id})),
                        status: MessageStatus::Queued,
                        chain_id: new_id(),
                        hop: 1,
                        in_reply_to: None,
                    },
                )?;
                tx.execute("UPDATE sessions SET open_request_id=?2 WHERE id=?1", params![session.id, id])?;
                review.history.push(Round {
                    number: review.round,
                    reviewer: bot.handle,
                    bot_id: bot.id,
                    session_id: session.id.clone(),
                    request_id: id,
                    started_at: now(),
                    specs: review.specs.clone(),
                    tasks: definitions(&run.tasks),
                    board: board_context(&tx, expected)?,
                    writer_response: review.writer_response.clone(),
                    result: None,
                });
                review.phase = Phase::Reviewing;
                Some(Routed { session: open_session_conn(&tx, &session.id)?, message, created: true })
            }
        };
        run.revision += 1;
        save(&tx, &run)?;
        tx.commit()?;
        Ok(routed)
    }

    pub(crate) fn block_review_session(&self, session: &str, why: &str) -> Result<Option<Orchestration>> {
        let Some(id) = self.plan_review_owner(session)? else { return Ok(None) };
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let mut run = read(&tx, &id)?;
        let Some(review) = run.control.as_mut().and_then(|c| c.plan_review.as_mut()).filter(|r| {
            run.status == Status::Active
                && r.phase == Phase::Reviewing
                && r.history.last().is_some_and(|round| round.session_id == session)
        }) else {
            return Ok(None);
        };
        review.phase = Phase::Blocked;
        review.error = Some(why.to_owned());
        tx.execute(
            "UPDATE messages SET status='cancelled' WHERE recipient_session=?1 AND status IN ('queued','interrupted')",
            [session],
        )?;
        run.revision += 1;
        save(&tx, &run)?;
        tx.commit()?;
        Ok(Some(run))
    }

    pub(crate) fn plan_review_owner(&self, session: &str) -> Result<Option<String>> {
        let conn = self.conn.lock().unwrap();
        Ok(conn
            .query_row(
                "SELECT json_extract(system_params,'$.run_id') FROM messages
             WHERE recipient_session=?1 AND system_code='plan_review' LIMIT 1",
                [session],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub(crate) fn record_plan_review(
        &self,
        expected: &Orchestration,
        body: &str,
        files: &[Attachment],
        mut receipt: RecordedReceipt,
    ) -> Result<Message> {
        let report: Report =
            serde_json::from_str(body).map_err(|e| invalid(format!("Submit JSON with summary and findings: {e}")))?;
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let mut run = read(&tx, &expected.id)?;
        require_active(&run, expected.revision)?;
        let control = run.control.as_mut().ok_or_else(|| invalid("Not a task plan."))?;
        let review = control
            .plan_review
            .as_mut()
            .filter(|r| r.phase == Phase::Reviewing)
            .ok_or_else(|| invalid("This review is closed."))?;
        let round = review
            .history
            .last()
            .filter(|r| r.result.is_none() && review.matches(r, &run.tasks))
            .ok_or_else(|| invalid("This review is stale."))?;
        review.check_report(round, &report, &receipt)?;
        let session = open_session_conn(&tx, &receipt.session_id)?;
        if session.open_request_id.as_ref() != Some(&round.request_id)
            || !get_message_conn(&tx, &round.request_id)?.is_some_and(|m| m.status == MessageStatus::Delivered)
        {
            return Err(invalid("The review request is no longer current."));
        }
        receipt.stamp = Some(Stamp {
            run_id: review.workflow_run.clone(),
            step: "Review implementation plan".into(),
            scope_key: Some(format!("{}/plan/{}", review.workflow_run, run.id)),
            review_round: Some(round.number),
            candidate: None,
            proof: None,
        });
        let message = insert_message_conn(
            &tx,
            &new_id(),
            &NewMessage {
                sender: session.bot_id,
                recipient: USER.into(),
                sender_session: Some(session.id.clone()),
                recipient_session: None,
                kind: MessageKind::Text,
                body: report.summary.clone(),
                attachments: files.to_vec(),
                receipts: vec![receipt.clone()],
                system_code: None,
                system_params: None,
                status: MessageStatus::Delivered,
                chain_id: new_id(),
                hop: 0,
                in_reply_to: Some(round.request_id.clone()),
            },
        )?;
        acknowledge(&tx, Some(&round.request_id), &message.id)?;
        tx.execute("UPDATE sessions SET open_request_id=NULL WHERE id=?1", [&session.id])?;
        let verdict = receipt.report.verdict;
        let feedback = serde_json::to_string(&report)?;
        review.history.last_mut().unwrap().result =
            Some(ReviewResult { report, receipt, message_id: message.id.clone() });
        match verdict {
            Verdict::Passed => review.phase = Phase::AwaitingApproval,
            Verdict::Blocked => review.phase = Phase::Blocked,
            Verdict::ChangesNeeded if review.round >= review.config.max_rounds => {
                review.phase = Phase::ReviewLimitReached
            }
            Verdict::ChangesNeeded => {
                review.phase = Phase::Revising;
                review.round += 1;
                control.changes_requested = true;
                discard_owner_results(&tx, &run)?;
                let prompt = format!(
                    "Independent plan review requires changes. Revise this plan with orchestration update. \
                     Hand in with sbot result --verdict passed. Explain each blocking finding on its own \
                     line starting F1:, F2:, etc. Number all findings in list order starting at 1. \
                     Do not implement.\n{feedback}"
                );
                notice(&tx, &run, &format!("plan-feedback:{}", run.revision), &prompt)?;
            }
            Verdict::Failed => return Err(invalid("Unknown plan verdict.")),
        }
        run.revision += 1;
        save(&tx, &run)?;
        tx.commit()?;
        Ok(message)
    }

    // Only resume a durable interrupted request. Never resend a live turn, an answered
    // request, or feedback superseded while a writer was working.
    pub(crate) fn resume_plan_message(&self, id: &str, message: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute("UPDATE messages SET status='queued', delivered_at=NULL, turn_ended_at=NULL
            WHERE id=?1 AND status='interrupted' AND answered_by IS NULL AND EXISTS (
             SELECT 1 FROM orchestrations WHERE id=?2 AND status='active' AND json_extract(data,'$.control.plan_review.phase')='reviewing'
             AND json_extract(data,'$.control.plan_review.history[#-1].request_id')=?1)",params![message,id])?;
        Ok(())
    }

    pub(crate) fn resume_plan_feedback(&self, id: &str) -> Result<()> {
        self.conn.lock().unwrap().execute("UPDATE messages SET status='queued', delivered_at=NULL, turn_ended_at=NULL
            WHERE status='interrupted' AND answered_by IS NULL AND id=(SELECT m.id FROM orchestration_events e JOIN messages m ON m.id=e.message_id
             JOIN orchestrations o ON o.id=e.run_id WHERE e.run_id=?1 AND e.event_key LIKE 'plan-feedback:%' AND m.status!='cancelled'
             AND o.status='active' AND json_extract(o.data,'$.control.plan_review.phase')='revising' ORDER BY m.seq DESC LIMIT 1)",[id])?;
        Ok(())
    }
}
