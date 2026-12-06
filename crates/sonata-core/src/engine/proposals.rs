//! A bot's suggestion of a board task: a card in the user's chat that they review, change and create the task from.
//! No task exists until the user creates one, so the card is all Sonata keeps.
use bridge_proto::{BridgeResponse, ErrorCode};

use super::master::on_users_turn;
use super::messaging::{file_error_code, internal, not_a_bot, refuse};
use super::*;

/// What a bot fills in for `sbot board propose`. Every word of it stays the bot's until the user creates the task.
pub(super) struct Suggestion {
    pub workflow: String,
    pub title: String,
    pub why: String,
    pub request: String,
    pub files: Vec<String>,
}

/// The most a card takes, so that a bot can't fill the user's chat. Nothing else limits a bot's text or files, so these
/// are the card's own: a title is a line, the reason a sentence or two, the request the task's description.
const TITLE_MAX: usize = 200;
const WHY_MAX: usize = 2_000;
const REQUEST_MAX: usize = 20_000;
const FILES_MAX: usize = 20;

/// The first limit the suggestion is past, in the words of its `sbot board propose` flag.
fn past_limits(title: &str, why: &str, request: &str, files: usize) -> Option<String> {
    for (field, text, max) in
        [("The --title", title, TITLE_MAX), ("The --why", why, WHY_MAX), ("The request", request, REQUEST_MAX)]
    {
        let n = text.chars().count();
        if n > max {
            return Some(format!("{field} is {n} characters long; keep it to {max}."));
        }
    }
    (files > FILES_MAX).then(|| format!("A suggestion takes at most {FILES_MAX} files; you gave {files}."))
}

impl Engine {
    pub(super) async fn bridge_propose(&self, pane: &str, suggestion: Suggestion) -> BridgeResponse {
        let Some((caller, flight)) = self.caller(pane).await else { return not_a_bot() };
        let Some(flight) = flight.filter(|f| on_users_turn(Some(f))) else {
            return refuse(ErrorCode::NotAllowed, "Suggest a task only while answering the user's own message.");
        };
        let (title, why, request) = (suggestion.title.trim(), suggestion.why.trim(), suggestion.request.trim_end());
        if title.is_empty() || why.is_empty() || request.trim().is_empty() {
            return refuse(ErrorCode::BadRequest, "A suggested task needs a title, a reason and a request.");
        }
        if let Some(past) = past_limits(title, why, request, suggestion.files.len()) {
            return refuse(ErrorCode::BadRequest, past);
        }
        let named = suggestion.workflow.trim();
        let workflow = match self.store.get_workflow_by_name(named) {
            Ok(Some(workflow)) => workflow,
            Ok(None) => {
                return refuse(
                    ErrorCode::BadRequest,
                    format!("There is no workflow named \"{named}\" in this project."),
                )
            }
            Err(e) => return internal(e),
        };
        let session = match self.store.get_session(&caller.session_id) {
            Ok(Some(session)) => session,
            Ok(None) => return not_a_bot(),
            Err(e) => return internal(e),
        };
        // Sonata's own copies, as of a result's files, so a later change to the bot's files doesn't reach the card.
        let mut files = match self.prepare_evidence(&session.id, &suggestion.files, None) {
            Ok(files) => files,
            Err(CoreError::Refused(Refusal::Attachment(e))) => return refuse(file_error_code(&e), format!("{e}.")),
            Err(e) => return internal(e),
        };
        // The code and the fields are Sonata's; only their values come from the bot.
        let params = json!({
            "title": title, "workflow": workflow.name, "why": why, "request": request, "proposed_by": caller.bot_id,
        });
        let card = NewMessage {
            attachments: files.files.clone(),
            chain_id: flight.chain_id.clone(),
            hop: flight.hop + 1,
            in_reply_to: Some(flight.message_id.clone()),
            ..NewMessage::system(&session, "delivery_proposal", params)
        };
        let message = match self.store.insert_message(&card) {
            Ok(message) => message,
            Err(CoreError::Refused(Refusal::SessionNotFound(_) | Refusal::SessionArchived(_))) => return not_a_bot(),
            Err(e) => return internal(e),
        };
        files.retained = true;
        // The card answers the user's message, so no terminal fallback follows it.
        self.set_replied(&session.id, &flight.message_id, true).await;
        let who = self.who(&session.id);
        tracing::info!(bot = %who.bot, session = who.session, workflow = %workflow.name, files = message.attachments.len(), "a bot suggested a task to the user");
        let mut response = BridgeResponse::output(
            "The user sees your suggestion as a card in this chat. Nothing runs until they review it and create the \
             task.",
        );
        response.message_id = Some(message.id.clone());
        self.emit(UiEvent::MessageAdded { message });
        response
    }
}
