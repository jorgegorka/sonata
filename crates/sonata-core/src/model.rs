use std::collections::BTreeMap;
use std::path::PathBuf;

use bridge_proto::receipt::Verdict;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ids::new_id;
pub use crate::user_mcp::McpServer;

pub const USER: &str = "user";

/// The system code of the notice that a workflow step's or a part's turn ended without its result. Its body keeps
/// the bot's terminal text, which the chat folds under the notice.
pub const NO_RESULT: &str = "step_turn_no_result";
/// The system codes of the notices about the programs bots leave running in a copy of the code: those Sonata stopped
/// before it removed the copy (`count`, `names`), those it left running there because no bot started them (`names`),
/// and those a bot left running when its step ended (`bot`, `names`). The names come quoted, as a bot's words.
pub const COPY_PROGRAMS_STOPPED: &str = "copy_programs_stopped";
pub const COPY_PROGRAMS_LEFT: &str = "copy_programs_left";
pub const BOT_PROGRAMS_RUNNING: &str = "bot_programs_running";
/// The system code of the notice that a review the task asked to skip runs after all, since the maker (`bot`) handed
/// in no test run that stands in for it; `reviewer` reviews the change.
pub const REVIEW_NOT_SKIPPED: &str = "review_not_skipped";
/// The system code of the notice that a review the task asked to skip runs after all, since the code in the copy
/// changed after the maker's (`bot`) test run that would stand in for it, as when a subtask committed while Sonata
/// held the maker's result; `reviewer` reviews the change.
pub const REVIEW_NOT_SKIPPED_CODE_CHANGED: &str = "review_not_skipped_code_changed";
/// The system code of a run's finished notice when Sonata skipped a review in it, since the task asked for none and
/// the maker's (`bot`) own test run stood in for it; with the params of `workflow_finished` (`name`, `step`,
/// `outcome`).
pub const WORKFLOW_FINISHED_REVIEW_SKIPPED: &str = "workflow_finished_review_skipped";
/// The system codes of the notices in a delivery's chat about its changes on the project's branch: it stopped after
/// changing the code, and later deliveries wait for the PM; the PM kept them; the PM discarded them. No params.
pub const DELIVERY_HELD: &str = "delivery_held";
pub const DELIVERY_KEPT: &str = "delivery_kept";
pub const DELIVERY_DISCARDED: &str = "delivery_discarded";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    Claude,
    Cursor,
    Codex,
    Grok,
    Opencode,
    Antigravity,
}

impl Provider {
    pub fn as_str(self) -> &'static str {
        match self {
            Provider::Claude => "claude",
            Provider::Cursor => "cursor",
            Provider::Codex => "codex",
            Provider::Grok => "grok",
            Provider::Opencode => "opencode",
            Provider::Antigravity => "antigravity",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "claude" => Some(Provider::Claude),
            "cursor" => Some(Provider::Cursor),
            "codex" => Some(Provider::Codex),
            "grok" => Some(Provider::Grok),
            "opencode" => Some(Provider::Opencode),
            "antigravity" => Some(Provider::Antigravity),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub default_directory: Option<String>,
    pub default_provider: Provider,
    pub master_id: Option<String>,
    pub archived_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectInput {
    pub name: String,
    pub default_directory: Option<String>,
    pub default_provider: Provider,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bot {
    pub project_id: String,
    pub id: String,
    pub handle: String,
    pub display_name: String,
    pub color: String,
    pub provider: Provider,
    pub model: Option<String>,
    /// How hard the model works, as its CLI names the level (`provider::effort_levels`); none leaves it to the CLI's
    /// own settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    pub instructions: String,
    pub config_version: i64,
    #[serde(default)]
    pub skill_ids: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub project_id: String,
    pub id: String,
    pub bot_id: String,
    pub number: i64,
    pub title: Option<String>,
    pub provider_session_id: Option<String>,
    pub session_config_version: Option<i64>,
    pub opened_by: Option<String>,
    pub created_at: String,
    pub last_activity_at: String,
    pub archived_at: Option<String>,
    pub waiting_question_id: Option<String>,
    pub waiting_since: Option<String>,
    pub open_request_id: Option<String>,
    pub seen_at: Option<String>,
    #[serde(default)]
    pub waiting_options: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewBot {
    pub display_name: String,
    pub color: String,
    pub provider: Provider,
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    pub instructions: String,
    #[serde(default)]
    pub skill_ids: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillSource {
    Written,
    Imported,
}

impl SkillSource {
    pub fn as_str(self) -> &'static str {
        match self {
            SkillSource::Written => "written",
            SkillSource::Imported => "imported",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "written" => Some(SkillSource::Written),
            "imported" => Some(SkillSource::Imported),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Skill {
    pub id: String,
    pub slug: String,
    pub name: String,
    pub description: String,
    pub source: SkillSource,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SkillView {
    #[serde(flatten)]
    pub skill: Skill,
    pub used_by: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct NewSkill {
    pub name: String,
    pub description: String,
    pub body: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageKind {
    Text,
    RawFallback,
    System,
}

impl MessageKind {
    pub fn as_str(self) -> &'static str {
        match self {
            MessageKind::Text => "text",
            MessageKind::RawFallback => "raw_fallback",
            MessageKind::System => "system",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "text" => Some(MessageKind::Text),
            "raw_fallback" => Some(MessageKind::RawFallback),
            "system" => Some(MessageKind::System),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageStatus {
    Queued,
    Delivered,
    Cancelled,
    Interrupted,
    Failed,
    Retried,
}

impl MessageStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            MessageStatus::Queued => "queued",
            MessageStatus::Delivered => "delivered",
            MessageStatus::Cancelled => "cancelled",
            MessageStatus::Interrupted => "interrupted",
            MessageStatus::Failed => "failed",
            MessageStatus::Retried => "retried",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "queued" => Some(MessageStatus::Queued),
            "delivered" => Some(MessageStatus::Delivered),
            "cancelled" => Some(MessageStatus::Cancelled),
            "interrupted" => Some(MessageStatus::Interrupted),
            "failed" => Some(MessageStatus::Failed),
            "retried" => Some(MessageStatus::Retried),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    pub name: String,
    pub path: String,
    /// Where the file is in its delivery's copy of the code, `/`-separated: set only on the engine's snapshot of
    /// a file a bot handed in from inside that copy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    #[serde(default)]
    pub receipts: Vec<crate::receipts::RecordedReceipt>,
    pub id: String,
    pub thread_id: String,
    pub sender: String,
    pub recipient: String,
    pub sender_session: Option<String>,
    pub recipient_session: Option<String>,
    pub kind: MessageKind,
    pub body: String,
    pub attachments: Vec<Attachment>,
    pub system_code: Option<String>,
    pub system_params: Option<Value>,
    pub status: MessageStatus,
    pub chain_id: String,
    pub hop: i64,
    pub in_reply_to: Option<String>,
    pub created_at: String,
    pub delivered_at: Option<String>,
    pub task_id: Option<String>,
    pub task_name: Option<String>,
    pub task_since: Option<String>,
    pub workflow_mark: Option<WorkflowMark>,
    #[serde(default)]
    pub workflow_request: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewMessage {
    pub receipts: Vec<crate::receipts::RecordedReceipt>,
    pub sender: String,
    pub recipient: String,
    pub sender_session: Option<String>,
    pub recipient_session: Option<String>,
    pub kind: MessageKind,
    pub body: String,
    pub attachments: Vec<Attachment>,
    pub system_code: Option<String>,
    pub system_params: Option<Value>,
    pub status: MessageStatus,
    pub chain_id: String,
    pub hop: i64,
    pub in_reply_to: Option<String>,
}

impl NewMessage {
    pub fn system(session: &Session, code: &str, params: Value) -> Self {
        Self {
            sender: session.bot_id.clone(),
            recipient: USER.to_string(),
            sender_session: Some(session.id.clone()),
            recipient_session: None,
            kind: MessageKind::System,
            body: String::new(),
            attachments: Vec::new(),
            receipts: Vec::new(),
            system_code: Some(code.to_string()),
            system_params: Some(params),
            status: MessageStatus::Delivered,
            chain_id: new_id(),
            hop: 0,
            in_reply_to: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BotStatus {
    Offline,
    Starting,
    Idle,
    Working,
    NeedsAttention,
    Limited,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BotView {
    #[serde(flatten)]
    pub bot: Bot,
    pub status: BotStatus,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UsageLimitView {
    pub provider: Provider,
    pub resets_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SessionView {
    #[serde(flatten)]
    pub session: Session,
    pub status: BotStatus,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RemovedSessions {
    pub sessions: Vec<RemovedSession>,
    pub thread_ids: Vec<String>,
    pub messages: Vec<Message>,
    pub drafts: Vec<PathBuf>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RemovedSession {
    pub session: Session,
    pub thread_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ThreadSummary {
    pub id: String,
    pub participant_a: String,
    pub participant_b: String,
    pub session_a: Option<String>,
    pub session_b: Option<String>,
    pub last_message_at: String,
}

#[cfg(test)]
pub(crate) fn test_bot(instructions: &str, model: Option<&str>) -> Bot {
    Bot {
        project_id: "default".into(),
        id: "01JBOT".into(),
        handle: "researcher".into(),
        display_name: "Researcher".into(),
        color: "#3b82f6".into(),
        provider: Provider::Claude,
        model: model.map(str::to_string),
        effort: None,
        instructions: instructions.into(),
        config_version: 1,
        skill_ids: vec![],
        created_at: "t".into(),
        updated_at: "t".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn enums_round_trip_through_strings() {
        for p in
            [Provider::Claude, Provider::Cursor, Provider::Codex, Provider::Grok, Provider::Opencode, Provider::Antigravity]
        {
            assert_eq!(Provider::parse(p.as_str()), Some(p));
        }
        for k in [MessageKind::Text, MessageKind::RawFallback, MessageKind::System] {
            assert_eq!(MessageKind::parse(k.as_str()), Some(k));
        }
        for s in [
            MessageStatus::Queued,
            MessageStatus::Delivered,
            MessageStatus::Cancelled,
            MessageStatus::Interrupted,
            MessageStatus::Failed,
            MessageStatus::Retried,
        ] {
            assert_eq!(MessageStatus::parse(s.as_str()), Some(s));
        }
        for s in [SkillSource::Written, SkillSource::Imported] {
            assert_eq!(SkillSource::parse(s.as_str()), Some(s));
        }
        for s in [RunStatus::Running, RunStatus::Paused, RunStatus::Finished, RunStatus::Stopped] {
            assert_eq!(RunStatus::parse(s.as_str()), Some(s));
            assert_eq!(serde_json::to_value(s).unwrap(), s.as_str());
        }
        assert_eq!(Provider::parse("gpt"), None);
    }

    #[test]
    fn a_pause_reason_is_tagged_with_its_kind() {
        let reason = PauseReason::VisitCap { step_id: "review".into() };
        assert_eq!(serde_json::to_value(&reason).unwrap(), json!({"kind": "visit_cap", "step_id": "review"}));
        let back: PauseReason = serde_json::from_value(json!({"kind": "bot_missing", "step_id": "s2"})).unwrap();
        assert_eq!(back, PauseReason::BotMissing { step_id: "s2".into() });
        assert_eq!(serde_json::to_value(PauseReason::NoResult { step_id: "s1".into() }).unwrap()["kind"], "no_result");
    }

    #[test]
    fn a_verdict_pause_names_its_step_and_verdict() {
        let reason = PauseReason::Verdict { step_id: "impl".into(), verdict: Verdict::Blocked };
        let json = json!({"kind": "verdict", "step_id": "impl", "verdict": "blocked"});
        assert_eq!(serde_json::to_value(&reason).unwrap(), json);
        assert_eq!(serde_json::from_value::<PauseReason>(json).unwrap(), reason);
    }

    #[test]
    fn a_rounds_or_company_pause_names_its_steps() {
        let rounds = PauseReason::ReviewRounds { step_id: "review".into(), rounds: 3 };
        let json = json!({"kind": "review_rounds", "step_id": "review", "rounds": 3});
        assert_eq!(serde_json::to_value(&rounds).unwrap(), json);
        assert_eq!(serde_json::from_value::<PauseReason>(json).unwrap(), rounds);
        let pair = PauseReason::NotIndependent { step_id: "review".into(), other_step_id: "write".into() };
        let json = json!({"kind": "not_independent", "step_id": "review", "other_step_id": "write"});
        assert_eq!(serde_json::to_value(&pair).unwrap(), json);
        assert_eq!(serde_json::from_value::<PauseReason>(json).unwrap(), pair);
    }

    #[test]
    fn an_approval_pause_and_its_answers_keep_the_engines_words() {
        let reason = PauseReason::Approval { step_id: "approve".into() };
        let json = json!({"kind": "approval", "step_id": "approve"});
        assert_eq!(serde_json::to_value(&reason).unwrap(), json);
        assert_eq!(serde_json::from_value::<PauseReason>(json).unwrap(), reason);
        let statuses = [
            ApprovalStatus::Waiting,
            ApprovalStatus::Approved,
            ApprovalStatus::ChangesRequested,
            ApprovalStatus::Outdated,
            ApprovalStatus::Withdrawn,
        ];
        for status in statuses {
            assert_eq!(ApprovalStatus::parse(status.as_str()), Some(status));
            assert_eq!(serde_json::to_value(status).unwrap(), status.as_str());
        }
        for answer in [ApprovalAnswer::Approved, ApprovalAnswer::ChangesRequested] {
            assert_eq!(serde_json::to_value(answer).unwrap(), answer.word());
        }
        assert_eq!(
            (ApprovalAnswer::Approved.word(), ApprovalAnswer::ChangesRequested.word()),
            (APPROVED, CHANGES_REQUESTED)
        );
    }

    #[test]
    fn a_decision_pause_names_the_step_and_the_question_it_waits_for() {
        let reason = PauseReason::Decision { step_id: "review".into(), decision_id: "d1".into() };
        let json = json!({"kind": "decision", "step_id": "review", "decision_id": "d1"});
        assert_eq!(serde_json::to_value(&reason).unwrap(), json);
        assert_eq!(serde_json::from_value::<PauseReason>(json).unwrap(), reason);
        for status in [DecisionStatus::Open, DecisionStatus::Answered, DecisionStatus::Withdrawn] {
            assert_eq!(DecisionStatus::parse(status.as_str()), Some(status));
        }
        assert_eq!(DecisionStatus::parse("waiting"), None);
    }

    #[test]
    fn a_mark_names_its_verdict_only_when_it_has_one() {
        let mark = WorkflowMark {
            run_id: "r".into(),
            visit_id: "v".into(),
            workflow: "Flow".into(),
            step: "Review".into(),
            visit: 1,
            role: MarkRole::Result,
            outcome: None,
            verdict: None,
        };
        assert!(!serde_json::to_string(&mark).unwrap().contains("verdict"));
        let old: WorkflowMark = serde_json::from_value(json!({"run_id": "r", "visit_id": "v", "workflow": "Flow",
            "step": "Review", "visit": 1, "role": "result", "outcome": null}))
        .unwrap();
        assert_eq!(old, mark);
        let judged = WorkflowMark { verdict: Some(Verdict::ChangesNeeded), ..mark };
        assert_eq!(serde_json::to_value(&judged).unwrap()["verdict"], "changes_needed");
    }

    #[test]
    fn an_attachment_without_a_place_in_the_code_reads_and_writes_as_before() {
        for old in [r#"{"sha256":"aa","name":"spec.md","path":"/e/0/spec.md"}"#, r#"{"name":"a.md","path":"/a.md"}"#] {
            let read: Attachment = serde_json::from_str(old).unwrap();
            assert_eq!(read.repo_path, None);
            assert_eq!(serde_json::to_string(&read).unwrap(), old);
        }
        let placed = Attachment {
            sha256: Some("aa".into()),
            name: "spec.md".into(),
            path: "/e/0/spec.md".into(),
            repo_path: Some("docs/spec.md".into()),
        };
        let json = r#"{"sha256":"aa","name":"spec.md","path":"/e/0/spec.md","repo_path":"docs/spec.md"}"#;
        assert_eq!(serde_json::to_string(&placed).unwrap(), json);
        assert_eq!(serde_json::from_str::<Attachment>(json).unwrap(), placed);
    }

    #[test]
    fn an_old_step_loads_without_gates() {
        let old = json!({"id": "s1", "name": "Plan", "bot_id": "b1", "instructions": "Plan it."});
        let step: Step = serde_json::from_value(old).unwrap();
        assert_eq!(step, Step { instructions: "Plan it.".into(), ..Step::bot("s1", "Plan", "b1") });
    }

    #[test]
    fn a_step_without_gates_serializes_as_before() {
        let step = Step {
            instructions: "Plan it.".into(),
            arrows: vec![Arrow { to: DONE.into(), outcome: None }],
            ..Step::bot("s1", "Plan", "b1")
        };
        assert_eq!(
            serde_json::to_string(&step).unwrap(),
            r#"{"automatic_child_review":false,"id":"s1","name":"Plan","bot_id":"b1","instructions":"Plan it.","arrows":[{"to":"done","outcome":null}],"pos":null}"#
        );
    }

    #[test]
    fn a_review_loop_keeps_lessons_only_when_it_says_so() {
        let old: ReviewLoop = serde_json::from_value(json!({"maker": "write", "max_rounds": 3})).unwrap();
        assert_eq!(old, ReviewLoop { maker: "write".into(), max_rounds: 3, lessons: false, scaled: false });
        assert_eq!(
            serde_json::to_value(&old).unwrap(),
            json!({"maker": "write", "max_rounds": 3}),
            "a loop without lessons is written as 1.0.17 wrote it"
        );
        let keeping = ReviewLoop { lessons: true, ..old };
        let written = serde_json::to_value(&keeping).unwrap();
        assert_eq!(written, json!({"maker": "write", "max_rounds": 3, "lessons": true}));
        assert_eq!(serde_json::from_value::<ReviewLoop>(written).unwrap(), keeping);
    }

    #[test]
    fn a_review_loop_is_scaled_only_when_it_says_so() {
        let old: ReviewLoop = serde_json::from_value(json!({"maker": "write", "max_rounds": 3})).unwrap();
        assert!(!old.scaled, "a 1.0.17 loop always runs its review");
        assert_eq!(
            serde_json::to_value(&old).unwrap(),
            json!({"maker": "write", "max_rounds": 3}),
            "a loop that is not scaled is written as 1.0.17 wrote it"
        );
        let scaled = ReviewLoop { scaled: true, ..old };
        let written = serde_json::to_value(&scaled).unwrap();
        assert_eq!(written, json!({"maker": "write", "max_rounds": 3, "scaled": true}));
        assert_eq!(serde_json::from_value::<ReviewLoop>(written).unwrap(), scaled);
    }

    #[test]
    fn a_task_has_one_reviewer_unless_it_asks_for_none() {
        assert_eq!(ReviewDepth::default(), ReviewDepth::One);
        assert_eq!(serde_json::to_value(ReviewDepth::None).unwrap(), json!("none"));
        assert_eq!(serde_json::to_value(ReviewDepth::One).unwrap(), json!("one"));
        assert_eq!(ReviewDepth::of(None), ReviewDepth::One, "a task stored before review depths has one reviewer");
        assert_eq!(ReviewDepth::of(Some("none")), ReviewDepth::None);
        assert_eq!(ReviewDepth::of(Some("three")), ReviewDepth::One, "an unknown depth reviews");
        assert_eq!(ReviewDepth::None.as_str(), "none");
    }

    #[test]
    fn delivery_settings_allow_no_review_only_when_they_say_so() {
        let saved = json!({"repository": "/code", "base_branch": "main"});
        let settings: DeliverySettings = serde_json::from_value(saved.clone()).unwrap();
        assert!(!settings.allow_no_review, "off by default");
        let written = serde_json::to_value(&settings).unwrap();
        assert!(written.get("allow_no_review").is_none(), "left out when off: {written}");
        let allowing = DeliverySettings { allow_no_review: true, ..settings };
        let written = serde_json::to_value(&allowing).unwrap();
        assert_eq!(written["allow_no_review"], json!(true));
        assert_eq!(serde_json::from_value::<DeliverySettings>(written).unwrap(), allowing);
    }

    #[test]
    fn a_step_with_gates_round_trips() {
        let review = json!({
            "automatic_child_review": false, "id": "review", "name": "Review spec", "bot_id": "01J",
            "instructions": "Review it.", "arrows": [{"to": "approve", "outcome": "passed"}], "pos": null,
            "verdict": {"evidence": "receipt"}, "review": {"maker": "spec", "max_rounds": 3},
            "independent_of": ["spec"]
        });
        let step: Step = serde_json::from_value(review.clone()).unwrap();
        assert_eq!(
            step.verdict,
            Some(VerdictRule { evidence: Evidence::Receipt, covers_approved: false, proves: None })
        );
        assert_eq!(
            step.review,
            Some(ReviewLoop { maker: "spec".into(), max_rounds: 3, lessons: false, scaled: false })
        );
        assert_eq!(serde_json::to_value(&step).unwrap(), review);
        let mut covering = review.clone();
        covering["verdict"] = json!({"evidence": "receipt", "covers_approved": true});
        let step: Step = serde_json::from_value(covering.clone()).unwrap();
        assert_eq!(
            step.verdict,
            Some(VerdictRule { evidence: Evidence::Receipt, covers_approved: true, proves: None })
        );
        assert_eq!(serde_json::to_value(&step).unwrap(), covering);

        let approval: Step = serde_json::from_value(json!({
            "id": "approve", "name": "Approve spec", "kind": "approval",
            "arrows": [{"to": "impl", "outcome": APPROVED}, {"to": "spec", "outcome": CHANGES_REQUESTED}]
        }))
        .unwrap();
        assert_eq!(
            (approval.kind, approval.bot_id.as_str(), approval.instructions.as_str()),
            (StepKind::Approval, "", "")
        );
        let back: Step = serde_json::from_value(serde_json::to_value(&approval).unwrap()).unwrap();
        assert_eq!(back, approval);
        let verdict: VerdictRule = serde_json::from_value(json!({})).unwrap();
        assert_eq!(verdict.evidence, Evidence::None);
    }

    /// A step that proves a defect names how: its test fails first, or passes after the fix. A step that proves
    /// nothing is written as before, so a definition saved by 1.0.17 reads and writes the same.
    #[test]
    fn a_verdict_rule_names_the_proof_it_asks_for_and_is_written_as_before_without_one() {
        let plain = json!({"evidence": "receipt"});
        let rule: VerdictRule = serde_json::from_value(plain.clone()).unwrap();
        assert_eq!(rule.proves, None);
        assert_eq!(serde_json::to_value(&rule).unwrap(), plain, "no proves key");
        for (word, proof) in [("fails_first", Proof::FailsFirst), ("passes_after", Proof::PassesAfter)] {
            let proving = json!({"evidence": "receipt", "proves": word});
            let rule: VerdictRule = serde_json::from_value(proving.clone()).unwrap();
            assert_eq!(rule, VerdictRule { evidence: Evidence::Receipt, covers_approved: false, proves: Some(proof) });
            assert_eq!(serde_json::to_value(&rule).unwrap(), proving);
        }
        assert!(serde_json::from_value::<VerdictRule>(json!({"proves": "passes"})).is_err());
    }

    #[test]
    fn a_role_step_names_its_role_and_no_bot() {
        let write = json!({
            "automatic_child_review": false, "id": "write", "name": "Write", "bot_id": "", "instructions": "Write it.",
            "arrows": [], "pos": null, "role": "writer"
        });
        let step: Step = serde_json::from_value(write.clone()).unwrap();
        assert_eq!(
            step,
            Step {
                instructions: "Write it.".into(),
                role: Some(DeliveryRole::Writer),
                ..Step::bot("write", "Write", "")
            }
        );
        assert_eq!(serde_json::to_value(&step).unwrap(), write);
        for (role, word) in
            [(DeliveryRole::Writer, "writer"), (DeliveryRole::Reviewer, "reviewer"), (DeliveryRole::Qa, "qa")]
        {
            assert_eq!(serde_json::to_value(role).unwrap(), word);
        }
    }

    #[test]
    fn delivery_roles_name_the_bot_chosen_for_each_role() {
        let roles = DeliveryRoles { writer: Some("b-writer".into()), reviewer: None, qa: Some("b-qa".into()) };
        assert_eq!(roles.bot(DeliveryRole::Writer), Some("b-writer"));
        assert_eq!(roles.bot(DeliveryRole::Reviewer), None);
        assert_eq!(roles.bot(DeliveryRole::Qa), Some("b-qa"));
    }

    #[test]
    fn bot_view_serializes_flat_with_snake_case_status() {
        let view = BotView {
            bot: Bot {
                project_id: "default".into(),
                id: "01J".into(),
                handle: "researcher".into(),
                display_name: "Researcher".into(),
                color: "#3b82f6".into(),
                provider: Provider::Claude,
                model: None,
                effort: None,
                instructions: "Find things.".into(),
                config_version: 1,
                skill_ids: vec![],
                created_at: "t".into(),
                updated_at: "t".into(),
            },
            status: BotStatus::NeedsAttention,
        };
        let v = serde_json::to_value(&view).unwrap();
        assert_eq!(v["handle"], "researcher");
        assert_eq!(v["provider"], "claude");
        assert_eq!(v["status"], "needs_attention");
    }

    #[test]
    fn system_message_goes_to_user_and_is_delivered() {
        let session = Session {
            project_id: "default".into(),
            id: "s1".into(),
            bot_id: "bot1".into(),
            number: 1,
            title: None,
            provider_session_id: None,
            session_config_version: None,
            opened_by: None,
            created_at: "t".into(),
            last_activity_at: "t".into(),
            archived_at: None,
            waiting_question_id: None,
            waiting_since: None,
            open_request_id: None,
            seen_at: None,
            waiting_options: vec![],
        };
        let m = NewMessage::system(&session, "session_reset", json!({}));
        assert_eq!((m.sender.as_str(), m.sender_session.as_deref()), ("bot1", Some("s1")));
        assert_eq!((m.recipient.as_str(), m.recipient_session.as_deref()), (USER, None));
        assert_eq!(m.kind, MessageKind::System);
        assert_eq!(m.status, MessageStatus::Delivered);
        assert_eq!(m.system_code.as_deref(), Some("session_reset"));
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Task {
    pub project_id: String,
    pub id: String,
    pub name: String,
    pub bot_id: String,
    pub prompt: String,
    pub every_days: u32,
    pub at: String,
    pub starts_on: String,
    pub enabled: bool,
    pub next_run_at: Option<String>,
    pub last_run_at: Option<String>,
    pub last_run_session: Option<String>,
    pub skipped_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct NewTask {
    pub name: String,
    pub bot_id: String,
    pub prompt: String,
    pub every_days: u32,
    pub at: String,
    pub starts_on: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TaskRow {
    pub name: String,
    pub bot_id: String,
    pub prompt: String,
    pub every_days: u32,
    pub at: String,
    pub starts_on: String,
    pub enabled: bool,
    pub next_run_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CardLine {
    pub text: String,
    pub at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SentLine {
    pub recipient: String,
    pub text: String,
    pub at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CutOff {
    pub message_id: String,
    pub sender: String,
    pub at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Reply {
    pub message_id: String,
    pub text: String,
    pub files: Vec<String>,
    pub at: String,
    pub raw: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Glance {
    pub session_id: String,
    pub step: Option<String>,
    pub background_work: bool,
    pub tail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SessionActivity {
    pub session_id: String,
    pub working_on: Option<CardLine>,
    pub queued: u32,
    pub question: Option<String>,
    pub last_sent: Option<SentLine>,
    pub cut_off: Option<CutOff>,
    pub last_reply: Option<Reply>,
    pub last_for_user_at: Option<String>,
    pub run_of: Option<String>,
    pub workflow: Option<RunGlance>,
}

pub const WORKFLOW_FORMAT: u32 = 2;
pub const DONE: &str = "done";
pub const START: &str = "start";
pub const APPROVED: &str = "approved";
pub const CHANGES_REQUESTED: &str = "changes_requested";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pos {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Arrow {
    pub to: String,
    #[serde(default)]
    pub outcome: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    #[default]
    Bot,
    Approval,
}

impl StepKind {
    pub fn is_bot(&self) -> bool {
        *self == StepKind::Bot
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Evidence {
    #[default]
    None,
    Receipt,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerdictRule {
    #[serde(default)]
    pub evidence: Evidence,
    /// A passed verdict must cover, in its receipt, every requirement of every file the user approved in this run.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub covers_approved: bool,
    /// What a passed verdict here must prove of a defect, from its receipt and the commits (`gates::fails_first`,
    /// `gates::passes_after`, compounding.md §2.4). Left out when None, so a step that proves nothing is written as
    /// before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proves: Option<Proof>,
}

/// The test-first proof a step's passed verdict gives (`VerdictRule.proves`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Proof {
    /// A committed test fails because of the defect: the receipt's `failed_as_expected` check, on a clean copy
    /// whose commit holds the test. The only step that may hand in `failed_as_expected`.
    FailsFirst,
    /// The test that failed first now passes, at a later commit that the failing one leads to.
    PassesAfter,
}

/// The most characters a lesson takes, once on one line (`envelope::flat`).
pub const LESSON_MAX: usize = 200;

/// The most kept lessons that reach a delivery's bots: the newest, by when the user kept them.
pub const LESSONS_SENT: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewLoop {
    pub maker: String,
    pub max_rounds: u32,
    /// The review step may hand in a lesson with a passed verdict from round 2 on (`gates::lesson`): what the change
    /// it asked for taught, for the user to keep for later work. Left out when false, so a loop without lessons is
    /// written as before.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lessons: bool,
    /// The task's review depth applies to this loop (compounding.md §2.3): when the task asked for no review and the
    /// maker's own receipt shows the project's tests passing on committed work, the engine skips the review step
    /// (`gates::skip_evidence`). Left out when false, so a loop that always reviews is written as before.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub scaled: bool,
}

/// How many bots review a task's change at the scaled review loops of its workflow (`ReviewLoop.scaled`): one, as
/// every loop does, or none, which the project's Delivery setup must allow. The user sets it when creating the task;
/// it can't change once the task starts. A loop that is not scaled always reviews.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewDepth {
    None,
    #[default]
    One,
}

impl ReviewDepth {
    pub fn as_str(self) -> &'static str {
        match self {
            ReviewDepth::None => "none",
            ReviewDepth::One => "one",
        }
    }

    /// The depth a task's stored word names: one reviewer for a task stored before depths, or for any other word.
    pub fn of(word: Option<&str>) -> Self {
        match word {
            Some("none") => ReviewDepth::None,
            _ => ReviewDepth::One,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanReviewConfig {
    pub role: DeliveryRole,
    pub max_rounds: u32,
    pub instructions: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Step {
    #[serde(default)]
    pub automatic_child_review: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_review: Option<crate::model::PlanReviewConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality: Option<crate::model::QualityRule>,
    pub id: String,
    pub name: String,
    /// Empty for an approval step.
    #[serde(default)]
    pub bot_id: String,
    /// For an approval step, what the user should check.
    #[serde(default)]
    pub instructions: String,
    #[serde(default)]
    pub arrows: Vec<Arrow>,
    #[serde(default)]
    pub pos: Option<Pos>,
    #[serde(default, skip_serializing_if = "StepKind::is_bot")]
    pub kind: StepKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<VerdictRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<ReviewLoop>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub independent_of: Vec<String>,
    /// The Delivery role this step takes its bot from. Set only on bot steps, and only with an empty `bot_id` in a
    /// saved workflow.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<DeliveryRole>,
}

impl Step {
    /// A bot step with no instructions, arrows, gates or role yet.
    pub fn bot(id: impl Into<String>, name: impl Into<String>, bot_id: impl Into<String>) -> Step {
        Step {
            automatic_child_review: false,
            plan_review: None,
            quality: None,
            id: id.into(),
            name: name.into(),
            bot_id: bot_id.into(),
            instructions: String::new(),
            arrows: Vec::new(),
            pos: None,
            kind: StepKind::Bot,
            verdict: None,
            review: None,
            independent_of: Vec::new(),
            role: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowDef {
    pub version: u32,
    pub start: Option<String>,
    pub steps: Vec<Step>,
    #[serde(default)]
    pub start_pos: Option<Pos>,
    #[serde(default)]
    pub done_pos: Option<Pos>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarkRole {
    Request,
    Reminder,
    Result,
    Finished,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowMark {
    pub run_id: String,
    pub visit_id: String,
    pub workflow: String,
    pub step: String,
    pub visit: u32,
    pub role: MarkRole,
    #[serde(default)]
    pub outcome: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<Verdict>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Workflow {
    pub project_id: String,
    pub id: String,
    pub name: String,
    pub when_to_use: String,
    pub def: WorkflowDef,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewWorkflow {
    pub name: String,
    #[serde(default)]
    pub when_to_use: String,
    pub def: WorkflowDef,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Running,
    Paused,
    Finished,
    Stopped,
}

impl RunStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            RunStatus::Running => "running",
            RunStatus::Paused => "paused",
            RunStatus::Finished => "finished",
            RunStatus::Stopped => "stopped",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "running" => Some(RunStatus::Running),
            "paused" => Some(RunStatus::Paused),
            "finished" => Some(RunStatus::Finished),
            "stopped" => Some(RunStatus::Stopped),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PauseReason {
    VisitCap {
        step_id: String,
    },
    NoResult {
        step_id: String,
    },
    BotMissing {
        step_id: String,
    },
    /// The approval step waits for the user to approve or request changes, also when a later result changed a
    /// file they approved.
    Approval {
        step_id: String,
    },
    /// The result of `step_id` asked the user a question only they can settle, `decision_id`; nothing routes
    /// until they answer.
    Decision {
        step_id: String,
        decision_id: String,
    },
    /// The step reported a verdict that has no arrow.
    Verdict {
        step_id: String,
        verdict: Verdict,
    },
    /// The review step asked for changes again once its rounds were used up.
    ReviewRounds {
        step_id: String,
        rounds: u32,
    },
    /// An earlier version of Sonata did not open the step: its bot used the AI company of `other_step_id`'s bot, or one
    /// Sonata can't tell. No run pauses on it now, since that rule only advises; a run paused on it still loads, and
    /// Check again opens the step.
    NotIndependent {
        step_id: String,
        other_step_id: String,
    },
}

impl PauseReason {
    /// The step the run waits at.
    pub fn step_id(&self) -> &str {
        match self {
            PauseReason::VisitCap { step_id }
            | PauseReason::NoResult { step_id }
            | PauseReason::BotMissing { step_id }
            | PauseReason::Approval { step_id }
            | PauseReason::Decision { step_id, .. }
            | PauseReason::Verdict { step_id, .. }
            | PauseReason::ReviewRounds { step_id, .. }
            | PauseReason::NotIndependent { step_id, .. } => step_id,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowRun {
    pub project_id: String,
    pub id: String,
    pub workflow_id: Option<String>,
    pub name: String,
    pub def: WorkflowDef,
    pub request: String,
    pub request_files: Vec<String>,
    pub opener_session: Option<String>,
    /// The handle of the bot whose chat started the run, kept from the start because that chat goes when the bot
    /// is deleted; empty when the bot was already gone, none when the request is the user's own.
    #[serde(default)]
    pub request_by: Option<String>,
    pub root_session: Option<String>,
    pub status: RunStatus,
    pub pause: Option<PauseReason>,
    pub extra_visits: BTreeMap<String, u32>,
    pub created_at: String,
    pub ended_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RunGlance {
    pub mandatory_review: bool,
    pub run_id: String,
    pub name: String,
    pub status: RunStatus,
    pub step: Option<String>,
    pub handle: Option<String>,
    pub visit: u32,
    pub pause: Option<PauseReason>,
    pub outcomes: Vec<String>,
    pub holder: Option<String>,
    /// The open or held step reports a verdict, which the user cannot pick for it.
    pub gated: bool,
    /// The round of the review loop the run is in, while it works at the loop's steps or waits there for the user.
    pub round: Option<RoundView>,
    /// The two steps an earlier version paused the run on, as they stand on their AI companies now.
    pub independence: Option<IndependenceView>,
    /// What the user approves while the run waits for their approval.
    pub approval: Option<ApprovalView>,
    /// The question a step's result asked while the run waits for the user's answer.
    pub decision: Option<DecisionView>,
    /// The Delivery role the step the run is at takes its bot from. Check again gives such a step whose bot was
    /// deleted the bot its role has now.
    pub role: Option<DeliveryRole>,
    /// Where the user may send the work back while a step's blocked or failed verdict holds the run after an approval.
    pub send_back: Option<SendBackView>,
}

/// The step a request for changes at the approval that stands sends the work back to, with its bot's handle ("" for
/// a removed bot).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SendBackView {
    pub step: String,
    pub handle: String,
}

/// A question the run waits for the user to answer: the step that asked it and its bot's handle, the
/// choices it offered, and its result, whose text explains the question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DecisionView {
    pub decision_id: String,
    pub step: String,
    pub handle: String,
    pub question: String,
    pub options: Vec<String>,
    pub result_message_id: String,
}

/// An approval the run waits for: the approval step's name and what to check, the request message whose
/// attachments are `artifacts` in the same order, the files that changed since the user last approved them, those
/// removed from the code since, and the step whose result is approved and that result's message. No artifacts: the
/// user approves the result's text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ApprovalView {
    pub inferred: Vec<String>,
    pub approval_id: String,
    pub step: String,
    pub instructions: String,
    pub request_message_id: String,
    pub artifacts: Vec<ApprovedFile>,
    pub changed: Vec<String>,
    pub removed: Vec<String>,
    pub source_step: Option<String>,
    pub result_message_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ApprovedFile {
    pub name: String,
    pub sha256: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalStatus {
    Waiting,
    Approved,
    ChangesRequested,
    Outdated,
    Withdrawn,
}

impl ApprovalStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            ApprovalStatus::Waiting => "waiting",
            ApprovalStatus::Approved => APPROVED,
            ApprovalStatus::ChangesRequested => CHANGES_REQUESTED,
            ApprovalStatus::Outdated => "outdated",
            ApprovalStatus::Withdrawn => "withdrawn",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        [Self::Waiting, Self::Approved, Self::ChangesRequested, Self::Outdated, Self::Withdrawn]
            .into_iter()
            .find(|status| status.as_str() == s)
    }
}

/// The user's answer at an approval step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalAnswer {
    Approved,
    ChangesRequested,
}

impl ApprovalAnswer {
    /// The arrow the answer takes, and the outcome and status it records.
    pub fn word(self) -> &'static str {
        self.status().as_str()
    }

    pub fn status(self) -> ApprovalStatus {
        match self {
            ApprovalAnswer::Approved => ApprovalStatus::Approved,
            ApprovalAnswer::ChangesRequested => ApprovalStatus::ChangesRequested,
        }
    }
}

/// An approval a run asked the user for. `artifacts` are the engine's snapshots of the approved files, never
/// the bots' own copies. A re-approval `replaces` the approval a later result outdated and, approved, resumes
/// the run at `resume_to`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Approval {
    pub id: String,
    pub visit_id: String,
    pub step_id: String,
    pub source_visit_id: Option<String>,
    pub artifacts: Vec<Attachment>,
    pub replaces: Option<String>,
    pub resume_to: Option<String>,
    pub status: ApprovalStatus,
    pub comment: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionStatus {
    Open,
    Answered,
    Withdrawn,
}

impl DecisionStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            DecisionStatus::Open => "open",
            DecisionStatus::Answered => "answered",
            DecisionStatus::Withdrawn => "withdrawn",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        [Self::Open, Self::Answered, Self::Withdrawn].into_iter().find(|status| status.as_str() == s)
    }
}

/// A question the result of visit `visit_id` asked the user, with the choices it offered; `answer` is the
/// user's once they answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub id: String,
    pub visit_id: String,
    pub question: String,
    pub options: Vec<String>,
    pub status: DecisionStatus,
    pub answer: Option<String>,
}

/// How many requirements of the files the user approved in a run a receipt covers as passed, of how many they have.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Verified {
    pub passed: u32,
    pub total: u32,
}

/// A review loop's round: `step` is the review step's name; `max` counts the rounds the user allowed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RoundView {
    pub step: String,
    pub round: u32,
    pub max: u32,
}

/// A step that cannot open on its bot's AI company: the step and the one it must differ from, by name, their
/// bots' handles, and where the two bots stand now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IndependenceView {
    pub step: String,
    pub other: String,
    pub bot: String,
    pub other_bot: String,
    pub now: IndependenceNow,
}

/// Where two bots that should use different AI companies stand now, with the bots as they are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum IndependenceNow {
    /// Both still use `vendor`, by the name the user sees.
    SameCompany { vendor: String },
    /// Sonata can't tell the AI company of the bot with this handle; empty for a removed bot.
    Unknown { bot: String },
    /// They use different AI companies now.
    Fixed,
}

/// A run with its visits, in order, and the visits of the review steps the user let the run go on past with
/// Continue anyway, by id.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RunView {
    pub run: WorkflowRun,
    pub visits: Vec<Visit>,
    pub overrides: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Visit {
    pub id: String,
    pub run_id: String,
    pub ord: i64,
    pub step_id: String,
    pub n: u32,
    pub session_id: Option<String>,
    pub request_message: String,
    pub result_message: Option<String>,
    pub outcome: Option<String>,
    pub verdict: Option<Verdict>,
    pub reminded: bool,
    pub started_at: String,
    pub ended_at: Option<String>,
}

fn yes() -> bool {
    true
}

/// How a project delivers code, set up once by whoever looks after the project's code. Bots are told the
/// repository and branch; the engine makes each task's copy of the code from them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliverySettings {
    /// The canonical absolute path of the checkout's top folder.
    pub repository: String,
    /// The local branch new work starts from.
    pub base_branch: String,
    /// Each task gets its own copy of the code.
    #[serde(default = "yes")]
    pub separate_copies: bool,
    /// The ids of this project's workflows that change code.
    #[serde(default)]
    pub workflows: Vec<String>,
    /// One line; empty when the project has no test command.
    #[serde(default)]
    pub test_command: String,
    /// What the tests need, for bots: services, settings, setup steps.
    #[serde(default)]
    pub test_environment: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub qa_guide: BTreeMap<String, String>,
    #[serde(default)]
    pub browser_qa: bool,
    #[serde(default)]
    pub roles: DeliveryRoles,
    /// Sonata may open draft pull requests, and where. None: it may not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publication: Option<Publication>,
    /// A task may ask for no review at its workflow's scaled review loops (`ReviewDepth::None`); the writer's own test
    /// run then stands in for the review. Off by default, and left out when off.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_no_review: bool,
}

/// The bots of this project that write, review and test the code; each is optional.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliveryRoles {
    pub writer: Option<String>,
    pub reviewer: Option<String>,
    pub qa: Option<String>,
}

impl DeliveryRoles {
    /// The bot chosen for `role`, if any.
    pub fn bot(&self, role: DeliveryRole) -> Option<&str> {
        match role {
            DeliveryRole::Writer => self.writer.as_deref(),
            DeliveryRole::Reviewer => self.reviewer.as_deref(),
            DeliveryRole::Qa => self.qa.as_deref(),
        }
    }
}

/// A Delivery role: the bot that writes the code, the one that reviews it, or the one that tests the result. A
/// workflow step can name one instead of a bot, and takes the bot the project's Delivery setup chose for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryRole {
    Writer,
    Reviewer,
    Qa,
}

impl DeliveryRole {
    /// Its name in `DeliveryRoles` and in refusals, which the UI turns into the label of its picker.
    pub fn as_str(self) -> &'static str {
        match self {
            DeliveryRole::Writer => "writer",
            DeliveryRole::Reviewer => "reviewer",
            DeliveryRole::Qa => "qa",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Forge {
    Github,
    Gitlab,
}

/// Permission to open draft pull requests; Sonata opens nothing else. The engine records where the remote
/// pushes, `remote_url`, and the forge's `host/owner/repo` it names, `repository`, when the settings are saved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Publication {
    pub forge: Forge,
    pub remote: String,
    /// The branch pull requests go into.
    pub target: String,
    pub remote_url: String,
    pub repository: String,
    pub allowed_at: String,
}

/// The delivery settings as the UI sends them: the engine records the rest.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DeliverySettingsInput {
    pub repository: String,
    pub base_branch: String,
    #[serde(default = "yes")]
    pub separate_copies: bool,
    #[serde(default)]
    pub workflows: Vec<String>,
    #[serde(default)]
    pub test_command: String,
    #[serde(default)]
    pub test_environment: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub qa_guide: BTreeMap<String, String>,
    #[serde(default)]
    pub browser_qa: bool,
    #[serde(default)]
    pub roles: DeliveryRoles,
    #[serde(default)]
    pub publication: Option<PublicationInput>,
    #[serde(default)]
    pub allow_no_review: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PublicationInput {
    pub forge: Forge,
    pub remote: String,
    pub target: String,
}

/// A rule of the saved settings that a later edit broke, as a refusal's code and params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Problem {
    pub code: String,
    pub params: Value,
}

/// A project's delivery settings, None until they are saved, the rules a bot or workflow edit broke since, and
/// what the last setup check found.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DeliveryView {
    pub settings: Option<DeliverySettings>,
    pub problems: Vec<Problem>,
    pub check: SetupCheck,
    /// Tasks that have a copy of the code right now.
    pub copies: u32,
}

/// The last setup check, worked out when it is read: its bot's checks come from its task's result.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SetupCheck {
    pub status: SetupStatus,
    /// When the check started.
    pub checked_at: Option<String>,
    /// In order: repository, copy, roles, publication, forge, then tests and browser. While the check task runs,
    /// the bot's checks are not there yet.
    pub items: Vec<CheckItem>,
    /// The "Check delivery setup" task, when a bot had something to check.
    pub task_id: Option<String>,
    /// The MCP servers the user added to their own setup of the delivery bots' CLIs, which those bots can use too:
    /// a notice, not a problem. Names only; left out when there are none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub mcp_servers: Vec<McpServer>,
    /// The handle of the bot that handed in the receipt the tests' and the browser's items quote, so that the UI names
    /// it beside its words. Left out while the check runs, when no bot reported, or when that bot is gone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reported_by: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SetupStatus {
    #[default]
    NotChecked,
    /// The check task is not finished yet.
    Checking,
    /// Every item passed, maybe with a warning or a notice, or was skipped.
    Passed,
    Problems,
    /// The settings changed since the check.
    Outdated,
}

/// One thing the setup check looked at, and what it found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CheckItem {
    /// repository | copy | roles | publication | forge | tests | browser
    pub name: String,
    pub result: CheckResult,
    /// Git's or the bot's own words.
    #[serde(default)]
    pub detail: Option<String>,
    /// The rules found broken, as refusals' codes and params, for the UI to word.
    #[serde(default)]
    pub problems: Vec<Problem>,
    /// The engine's snapshots of the files the bot handed in for this check.
    #[serde(default)]
    pub evidence: Vec<Attachment>,
    /// The check task did not report this check: it failed without a word.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub missing: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckResult {
    Passed,
    Failed,
    Skipped,
    /// The tests ran here and some of them fail already. Deliveries treat these as already failing, so the check
    /// shows them as a notice, not as a problem.
    AlreadyFailing,
    /// Passes, with advice the admin may act on: the AI company rules the bots chosen for the Delivery roles break.
    Warning,
}

/// What a setup check recorded when it started: the settings it checked, by hash, the engine's own items, and
/// the task in which a bot checks the tests and the browser.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeliveryProbe {
    #[serde(default)]
    pub guide_checks: Vec<String>,
    /// SHA-256 of the settings' JSON.
    pub settings_hash: String,
    pub started_at: String,
    pub engine: Vec<CheckItem>,
    #[serde(default)]
    pub task_id: Option<String>,
    /// The user's own MCP servers the check found, by name, for the delivery bots' CLIs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mcp_servers: Vec<McpServer>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceStatus {
    Creating,
    Ready,
    Removed,
    Failed,
}

impl WorkspaceStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            WorkspaceStatus::Creating => "creating",
            WorkspaceStatus::Ready => "ready",
            WorkspaceStatus::Removed => "removed",
            WorkspaceStatus::Failed => "failed",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "creating" => Some(WorkspaceStatus::Creating),
            "ready" => Some(WorkspaceStatus::Ready),
            "removed" => Some(WorkspaceStatus::Removed),
            "failed" => Some(WorkspaceStatus::Failed),
            _ => None,
        }
    }
}

/// A delivery's own copy of the code: a worktree of the repository on a new branch, under Sonata's data folder.
/// It keeps the repository and base it was made from, so later settings changes never affect it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeliveryWorkspace {
    /// The delivery: a root task.
    pub work_item_id: String,
    pub project_id: String,
    pub repository: String,
    /// The canonical worktree path, under `<data_dir>/deliveries`.
    pub path: String,
    /// Empty until the copy's branch is chosen.
    pub branch: String,
    pub base_branch: String,
    /// Empty until the base commit is read.
    pub base_sha: String,
    pub status: WorkspaceStatus,
    /// `refs/sonata/leftovers/<id>`, when uncommitted work was saved at removal.
    pub leftovers: Option<String>,
    pub error: Option<String>,
    pub created_at: String,
    pub removed_at: Option<String>,
    /// Removals of the ready copy that failed in a row; each makes the next pass wait longer.
    pub attempts: u32,
    /// When a pass may try again to remove the ready copy, after a removal failed.
    pub retry_at: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BranchStatus {
    /// Claimed by a delivery that takes the turn; its worktree is being made.
    Creating,
    /// The project's branch.
    Ready,
    /// Being retired: a pass removes its worktree.
    Retiring,
    /// Its worktree is gone; the branch stays unless nothing is on it.
    Retired,
    /// It could not be made.
    Failed,
}

impl BranchStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            BranchStatus::Creating => "creating",
            BranchStatus::Ready => "ready",
            BranchStatus::Retiring => "retiring",
            BranchStatus::Retired => "retired",
            BranchStatus::Failed => "failed",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "creating" => Some(BranchStatus::Creating),
            "ready" => Some(BranchStatus::Ready),
            "retiring" => Some(BranchStatus::Retiring),
            "retired" => Some(BranchStatus::Retired),
            "failed" => Some(BranchStatus::Failed),
            _ => None,
        }
    }
}

/// A project's branch of Sonata's: one worktree, under Sonata's data folder, that the project's deliveries take turns
/// in. It keeps the repository and base it was made from; a delivery whose settings name others retires it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProjectBranch {
    pub id: String,
    pub project_id: String,
    pub repository: String,
    /// The canonical worktree path: `<data_dir>/deliveries/<project>/branch-<id>/code`.
    pub path: String,
    /// Empty until the name is chosen (`free_branch`).
    pub branch: String,
    pub base_branch: String,
    /// Empty until the base commit is read.
    pub base_sha: String,
    pub status: BranchStatus,
    /// `refs/sonata/leftovers/branch-<id>`, when uncommitted work was saved at retirement.
    pub leftovers: Option<String>,
    pub error: Option<String>,
    /// Failures in a row: of using a ready branch's worktree, or of removing a retiring one's.
    pub attempts: u32,
    /// When a ready branch may be used again, or a retiring one's removal tried again, after a failure.
    pub retry_at: Option<String>,
    pub created_at: String,
    pub retired_at: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnState {
    /// Started by the PM; waits for the turn, in `asked_at` order.
    Waiting,
    /// Has the turn.
    Holding,
    /// Was running when the upgrade came: counts as holding, with no branch. A project may have several.
    Adopted,
    /// Ended failed or cancelled after changing the code, or left the branch rewritten or moved, and waits for Keep
    /// or Discard. It still blocks the line.
    Held,
    /// Handed on.
    Done,
    /// The PM kept a held turn's changes.
    Kept,
    /// The PM discarded a held turn's changes.
    Discarded,
    /// The branch could not be made for it.
    Failed,
}

impl TurnState {
    pub fn as_str(self) -> &'static str {
        match self {
            TurnState::Waiting => "waiting",
            TurnState::Holding => "holding",
            TurnState::Adopted => "adopted",
            TurnState::Held => "held",
            TurnState::Done => "done",
            TurnState::Kept => "kept",
            TurnState::Discarded => "discarded",
            TurnState::Failed => "failed",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "waiting" => Some(TurnState::Waiting),
            "holding" => Some(TurnState::Holding),
            "adopted" => Some(TurnState::Adopted),
            "held" => Some(TurnState::Held),
            "done" => Some(TurnState::Done),
            "kept" => Some(TurnState::Kept),
            "discarded" => Some(TurnState::Discarded),
            "failed" => Some(TurnState::Failed),
            _ => None,
        }
    }
}

/// Why a turn is held.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnHold {
    /// Failed or cancelled after committing.
    Unfinished,
    /// The branch no longer contains the commit the delivery started from.
    Rewritten,
    /// A bot left the worktree on another branch or commit.
    Moved,
}

impl TurnHold {
    pub fn as_str(self) -> &'static str {
        match self {
            TurnHold::Unfinished => "unfinished",
            TurnHold::Rewritten => "rewritten",
            TurnHold::Moved => "moved",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "unfinished" => Some(TurnHold::Unfinished),
            "rewritten" => Some(TurnHold::Rewritten),
            "moved" => Some(TurnHold::Moved),
            _ => None,
        }
    }
}

/// A delivery's turn on its project's branch: one per root task that asked for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeliveryTurn {
    /// The delivery: a root task.
    pub work_item_id: String,
    pub project_id: String,
    /// None with copies off, and for an adopted turn.
    pub branch_id: Option<String>,
    pub state: TurnState,
    /// Why it is held. A holding turn has `moved` once a pass that ended it found HEAD off the branch and then failed.
    pub hold: Option<TurnHold>,
    /// The branch tip when the delivery took the turn.
    pub start_sha: Option<String>,
    /// The branch tip at the turn's end.
    pub end_sha: Option<String>,
    /// `rev-list --count start..end` at the turn's end.
    pub commits: Option<u32>,
    /// `refs/sonata/leftovers/<task>`, when uncommitted work was saved at the turn's end.
    pub leftovers: Option<String>,
    /// `refs/sonata/discarded/<task>`, once the PM discarded the changes. A held turn has it once a Discard began and
    /// did not finish: it may have moved the branch back.
    pub discarded_ref: Option<String>,
    pub error: Option<String>,
    /// Turn ends that failed in a row; each makes the next pass wait longer.
    pub attempts: u32,
    pub retry_at: Option<String>,
    pub asked_at: String,
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
    pub decided_at: Option<String>,
}

/// Where Sonata's attempt to open a delivery's draft pull request, or to open or update the one of a project's
/// branch, stands. A delivery's own pull request is only ever `pushing`, `creating`, `created`, `found`, `uncertain`
/// or `failed`; the four others are the branch's alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PublicationState {
    /// The branch is being pushed. Left by a crash, it reads as `failed` at the next start.
    Pushing,
    /// The pull request is being opened. Left by a crash, it reads as `uncertain` at the next start.
    Creating,
    /// Sonata opened the draft pull request, and looking again found it.
    Created,
    /// Looking first found an open pull request for the branch: Sonata pushed nothing.
    Found,
    /// Sonata pushed the branch to the pull request, and is rewriting the description of the one it opened. Left by
    /// a crash, it reads as `failed` at the next start: the push had finished.
    Editing,
    /// Sonata brought the branch's pull request up to date: it pushed the newest reviewed commit, and rewrote the
    /// description of the one it opened.
    Updated,
    /// Opening the pull request failed or was cut short, or the forge didn't list it right after: Sonata can't tell
    /// whether it was opened.
    Uncertain,
    /// The attempt stopped before it opened anything, or an update stopped.
    Failed,
    /// The forge lists the branch's pull request as closed, and none open: Sonata pushes nothing to it.
    Closed,
    /// The forge lists the branch's pull request as merged, and none open: the next deliveries go on a new branch.
    Merged,
}

impl PublicationState {
    pub fn as_str(self) -> &'static str {
        match self {
            PublicationState::Pushing => "pushing",
            PublicationState::Creating => "creating",
            PublicationState::Created => "created",
            PublicationState::Found => "found",
            PublicationState::Editing => "editing",
            PublicationState::Updated => "updated",
            PublicationState::Uncertain => "uncertain",
            PublicationState::Failed => "failed",
            PublicationState::Closed => "closed",
            PublicationState::Merged => "merged",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "pushing" => Some(PublicationState::Pushing),
            "creating" => Some(PublicationState::Creating),
            "created" => Some(PublicationState::Created),
            "found" => Some(PublicationState::Found),
            "editing" => Some(PublicationState::Editing),
            "updated" => Some(PublicationState::Updated),
            "uncertain" => Some(PublicationState::Uncertain),
            "failed" => Some(PublicationState::Failed),
            "closed" => Some(PublicationState::Closed),
            "merged" => Some(PublicationState::Merged),
            _ => None,
        }
    }
}

/// What became of a lesson: a bot proposed it, and the user kept it, discarded it, or retired it once kept. Only kept
/// lessons reach bots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LessonState {
    Proposed,
    Kept,
    Discarded,
    /// Kept out of the bots' messages, and still listed.
    Retired,
}

impl LessonState {
    pub fn as_str(self) -> &'static str {
        match self {
            LessonState::Proposed => "proposed",
            LessonState::Kept => "kept",
            LessonState::Discarded => "discarded",
            LessonState::Retired => "retired",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "proposed" => Some(LessonState::Proposed),
            "kept" => Some(LessonState::Kept),
            "discarded" => Some(LessonState::Discarded),
            "retired" => Some(LessonState::Retired),
            _ => None,
        }
    }
}

/// A short note for the bots of a project's later deliveries (compounding.md §2.1): what a change a review asked for
/// taught, proposed by the review's bot, or written by the user. The user decides what is kept; the newest
/// `LESSONS_SENT` kept lessons reach every bot visit and part of a delivery, quoted under their author.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lesson {
    pub id: String,
    pub project_id: String,
    /// On one line, at most `LESSON_MAX` characters: the bot's words, or the user's once `author` is `user`.
    pub text: String,
    /// The handle of the bot that proposed it, or `user` (`USER`) for a lesson the user wrote or edited.
    pub author: String,
    pub state: LessonState,
    /// The user changed a bot's text, so the text is the user's now.
    pub edited: bool,
    /// Where a bot's lesson came from, so that the list links to the review that wrote it: the task whose run it was,
    /// the run, the review step, the loop's round and the result it came with. None for a lesson the user added, and
    /// once the task, the run or the result is deleted.
    pub work_item_id: Option<String>,
    pub run_id: Option<String>,
    pub step_id: Option<String>,
    pub round: Option<u32>,
    pub result_message: Option<String>,
    pub created_at: String,
    /// When the user last kept, discarded or retired it; for a kept lesson, when it was kept, which orders what is sent.
    pub decided_at: Option<String>,
    /// It reaches bots now: it is kept and among the `LESSONS_SENT` newest kept. A kept lesson that is not is listed
    /// as not sent.
    pub sent: bool,
}

/// What a bot reported broken in its environment with `sbot problem`: a missing tool or file, a credential that
/// doesn't work, an `sbot` error it can't fix. Nobody answers it; the user reads the project's open reports and
/// dismisses them. The same bot reporting the same text again (trimmed, case aside) in the same run, or in the same
/// chat outside a run, counts again on the open report instead of adding one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProblemReport {
    pub id: String,
    pub project_id: String,
    /// The bot's words as it first reported them, trimmed: at most `bridge_proto::PROBLEM_MAX` characters.
    pub text: String,
    /// The bot that reported it, and its handle then. `bot_id` is None once the bot is deleted.
    pub bot_id: Option<String>,
    pub handle: String,
    /// Where the bot first reported it: its chat, and the task, the run, the step and the visit when it worked in
    /// one. Each is None outside one, and once it is deleted.
    pub session_id: Option<String>,
    pub work_item_id: Option<String>,
    pub run_id: Option<String>,
    pub step_id: Option<String>,
    pub visit_id: Option<String>,
    /// The task `work_item_id`, then each task above it up to the one with no parent: a delivery has the reports that
    /// list its task. Empty when the report has no task.
    pub work_items: Vec<String>,
    /// How often it was reported, first and last.
    pub count: u32,
    pub first_at: String,
    pub last_at: String,
}

/// A delivery's draft pull request, as Sonata's last attempt to open it left it. The engine writes every field; no
/// bot's words are in it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeliveryPublication {
    /// The delivery: a root task.
    pub work_item_id: String,
    pub project_id: String,
    pub forge: Forge,
    /// The forge's `host/owner/repo`, as Delivery setup recorded it.
    pub repository: String,
    pub remote: String,
    /// The address the branch is pushed to: the remote's push address, as Delivery setup recorded it.
    pub remote_url: String,
    pub branch: String,
    /// The branch the pull request goes into.
    pub target: String,
    /// The commit pushed: the one the delivery's last passed check saw. None when the attempt stopped before it
    /// knew it.
    pub head_sha: Option<String>,
    pub title: Option<String>,
    /// SHA-256 of the body Sonata wrote, once it wrote one.
    pub body_sha256: Option<String>,
    pub state: PublicationState,
    /// The pull request's address: the one opened or found, or the closed one that stopped the attempt.
    pub url: Option<String>,
    /// Why the attempt stopped, as a refusal's code and params for the UI to word. Git's and the forge tool's own
    /// words are in its `error` param, without credentials.
    pub error: Option<Problem>,
    /// Only for `found`: the forge names the open pull request's head, and it is not the commit Sonata's last passed
    /// check saw, so the pull request doesn't have the reviewed changes yet. Sonata pushed nothing to it.
    #[serde(default)]
    pub behind: bool,
    pub created_at: String,
    pub updated_at: String,
    /// Only in `publish_delivery`'s answer: the earlier attempt left it `uncertain`, Sonata looked again and found
    /// no pull request for the branch, and opens one only when asked again with `confirm_create`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub confirm_create: bool,
}

/// A delivery's draft pull request as its task shows it, read as the Overview's card reads it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PublicationView {
    /// The task may offer to open its draft pull request (`DeliveryGlance::publishable`).
    pub publishable: bool,
    /// What Sonata's last attempt to open it did; None when it never tried.
    pub publication: Option<DeliveryPublication>,
}

/// The draft pull request of a project's branch, as Sonata's last attempt to open or update it left it
/// (`docs/development/project-branch.md` §4). One per branch: each attempt overwrites the last, keeping when the
/// first began. The engine writes every field; no bot's words are in it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BranchPublication {
    /// The project's branch (`ProjectBranch::id`).
    pub branch_id: String,
    pub project_id: String,
    pub forge: Forge,
    /// The forge's `host/owner/repo`, as Delivery setup recorded it.
    pub repository: String,
    pub remote: String,
    /// The address the branch is pushed to: the remote's push address, as Delivery setup recorded it.
    pub remote_url: String,
    /// The branch's name (`ProjectBranch::branch`).
    pub branch: String,
    /// The branch the pull request goes into.
    pub target: String,
    /// The forge's number for the pull request, gh's `number` or glab's `iid`, as text, once Sonata saw it listed in
    /// `repository`. Sonata edits a pull request by this number, so an edit never lands on another one of the same
    /// branch. An attempt for another forge repository starts without it, and without what else Sonata knew of it.
    pub number: Option<String>,
    /// Sonata opened the pull request, so it rewrites its description on each update. Never true for one Sonata
    /// only found.
    pub opened: bool,
    /// The commit the pull request has, as Sonata pushed it or found it there: the reviewed head of `head_turn`.
    pub head_sha: Option<String>,
    /// The delivery (its turn's root task) whose reviewed head `head_sha` is.
    pub head_turn: Option<String>,
    pub title: Option<String>,
    /// SHA-256 of the description Sonata last wrote, once it wrote one.
    pub body_sha256: Option<String>,
    pub state: PublicationState,
    /// The pull request's address: the one opened or found, or the closed or merged one that stopped the attempt.
    pub url: Option<String>,
    /// Why the attempt stopped, as a refusal's code and params for the UI to word. Git's and the forge tool's own
    /// words are in its `error` param, without credentials.
    pub error: Option<Problem>,
    /// The forge names the open pull request's head, and it lacks the newest reviewed commit.
    #[serde(default)]
    pub behind: bool,
    pub created_at: String,
    pub updated_at: String,
    /// Not stored: the finished deliveries with commits on the branch, up to the newest reviewed one, that ended after
    /// `head_turn`, so that the pull request lacks them ("Update pull request (N new deliveries)").
    #[serde(default)]
    pub unpublished: u32,
    /// Only in `publish_branch`'s answer: the forge lists no pull request for the branch, though the last attempt
    /// left one uncertain or knew one, and Sonata opens another only when asked again with `confirm_create`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub confirm_create: bool,
    /// Only in `publish_branch`'s answer: the open pull request already had the newest reviewed commit and the
    /// description Sonata last wrote, so the attempt pushed and rewrote nothing. `state` stays what the last attempt
    /// that changed it said, rather than claiming an update.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unchanged: bool,
}

/// The draft pull request of a project's branch as the Overview's branch panel shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BranchPublicationView {
    /// The branch may offer to open or update its pull request: Delivery setup allows draft pull requests, the branch
    /// is the project's ready branch in Delivery setup's repository, and a delivery on it has a reviewed head.
    pub publishable: bool,
    /// What Sonata's last attempt did, with `unpublished` filled; None when it never tried.
    pub publication: Option<BranchPublication>,
}

/// Explicit opt-in on each stored workflow step. Legacy runs have no quality rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QualityRule {
    Plan,
    Implement,
    Review,
    Verify,
    Reproduce,
    Confirm,
    Fix,
    Specify,
    ReviewSpec,
}
